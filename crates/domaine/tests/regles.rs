//! Mentions, numérotation, chaîne et correction.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use compta_domaine::chaine::MotifRupture;
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, CodeJournal, EcritureValidee, Empreinte, Erreur,
    Exercice, Ligne, Montant, NumeroCompte, Registre, Sens, TeteChaine, verifier_chaine,
};

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn calendrier() -> Calendrier {
    let annee = |a: i32| {
        let code = CodeExercice::nouveau(&a.to_string()).unwrap();
        Exercice::nouveau(code, jour(a, 1, 1), jour(a, 12, 31)).unwrap()
    };
    Calendrier::nouveau(vec![annee(2027), annee(2028)]).unwrap()
}

fn brouillard(journal: &str) -> Brouillard {
    let ligne = |compte, sens| {
        let compte = NumeroCompte::nouveau(compte).unwrap();
        Ligne::new(compte, sens, Montant::new(1_500))
    };
    Brouillard {
        journal: journal.into(),
        date_valeur: Some(jour(2027, 3, 5)),
        reference_piece: "FAC n°12".into(),
        libelle: "Câbles « Voltania », 1 500 € œuvre".into(),
        origine: "saisie".into(),
        auteur: "Aïcha".into(),
        lignes: vec![ligne("4111", Sens::Debit), ligne("701", Sens::Credit)],
    }
}

fn valider(registre: &mut Registre, journal: &str) -> EcritureValidee {
    let c = calendrier();
    let controlee = brouillard(journal).controler(&c).unwrap();
    registre.valider(controlee, &c).unwrap()
}

#[test]
fn mentions_obligatoires() {
    let c = calendrier();
    let refus = |f: fn(&mut Brouillard), champ| {
        let mut b = brouillard("VT");
        f(&mut b);
        assert_eq!(b.controler(&c), Err(Erreur::MentionManquante(champ)));
    };
    refus(|b| b.journal = " ".into(), "journal");
    refus(|b| b.date_valeur = None, "date de valeur");
    refus(
        |b| b.reference_piece = "\u{a0}\u{202f}\u{200b}".into(),
        "référence de la pièce",
    );
    refus(|b| b.libelle.clear(), "libellé");
    refus(|b| b.origine.clear(), "origine");
    refus(|b| b.auteur.clear(), "auteur");
    assert_eq!(
        Erreur::MentionManquante("libellé").to_string(),
        "Mention obligatoire absente : libellé."
    );
}

#[test]
fn deux_comptes_au_moins() {
    let mut b = brouillard("OD");
    b.lignes[1].compte = b.lignes[0].compte.clone();
    assert_eq!(b.controler(&calendrier()), Err(Erreur::UnSeulCompte));
}

#[test]
fn numeros_continus_par_journal_et_refus_sans_trou() {
    let mut r = Registre::default();
    let numeros: Vec<u64> = ["VT", "AC", "VT", "VT", "AC"]
        .iter()
        .map(|j| valider(&mut r, j).numero())
        .collect();
    assert_eq!(numeros, [1, 1, 2, 3, 2]);

    // Période close entre le contrôle et la validation : refus, aucun numéro pris.
    let mut c = calendrier();
    let controlee = brouillard("VT").controler(&c).unwrap();
    for _ in 0..3 {
        c.clore_periode_suivante().unwrap();
    }
    let avant = r.clone();
    assert_eq!(r.valider(controlee, &c), Err(Erreur::PeriodeChangee));
    assert_eq!(r, avant);
    let reportee = brouillard("VT").controler(&c).unwrap();
    let e = r.valider(reportee, &c).unwrap();
    assert_eq!(e.numero(), 4);
    assert_eq!(e.donnees().date_valeur, jour(2027, 3, 5));
    assert_eq!(e.donnees().date_enregistrement, jour(2027, 4, 1));
}

#[test]
fn correction_limitee_a_l_exercice_et_jamais_deux_niveaux() {
    let c = calendrier();
    let mut r = Registre::default();
    let e = valider(&mut r, "VT");
    let corriger =
        |e: &EcritureValidee, date| e.correction(&c, date, "COR", "Annulation", "saisie", "Démo");
    assert_eq!(
        corriger(&e, jour(2028, 1, 2)),
        Err(Erreur::CorrectionAutreExercice)
    );
    assert_eq!(
        corriger(&e, jour(2027, 3, 4)),
        Err(Erreur::CorrectionAnterieure)
    );
    let negatif = corriger(&e, jour(2027, 3, 6)).unwrap();
    let negatif = r.valider(negatif, &c).unwrap();
    assert_eq!(
        corriger(&negatif, jour(2027, 3, 7)),
        Err(Erreur::CorrectionDUneCorrection)
    );
    let mut b = brouillard("VT");
    b.lignes = negatif.lignes().to_vec();
    assert_eq!(b.controler(&c), Err(Erreur::MontantNegatif));
}

fn relire(e: &EcritureValidee) -> EcritureValidee {
    EcritureValidee::reconstruire(e.donnees().clone(), e.numero(), e.rang(), e.empreinte()).unwrap()
}

#[test]
fn la_chaine_voit_la_premiere_rupture() {
    let mut r = Registre::default();
    let chaine: Vec<_> = ["VT", "AC", "VT", "AC"]
        .iter()
        .map(|j| valider(&mut r, j))
        .collect();
    let tete = r.tete();
    let relue: Vec<_> = chaine.iter().map(relire).collect();
    assert_eq!(verifier_chaine(&relue, Some(tete)), Ok(tete));

    let rupture = |v: &[EcritureValidee], attendue: Option<TeteChaine>| {
        let r = verifier_chaine(v, attendue).unwrap_err();
        (r.rang, r.motif)
    };
    // Chaque champ modifié seul.
    let modifications: [fn(&mut compta_domaine::DonneesEcriture); 11] = [
        |d| d.lignes[0].compte = NumeroCompte::nouveau("571").unwrap(),
        |d| {
            d.lignes[0].sens = Sens::Credit;
            d.lignes[1].sens = Sens::Debit;
        },
        |d| d.journal = CodeJournal::nouveau("OD").unwrap(),
        |d| d.exercice = CodeExercice::nouveau("2028").unwrap(),
        |d| d.date_valeur = jour(2027, 3, 4),
        |d| d.date_enregistrement = jour(2027, 3, 6),
        |d| d.reference_piece = "FAC n°13".into(),
        |d| d.libelle = "Cables".into(),
        |d| d.origine = "import".into(),
        |d| d.auteur = "Aicha".into(),
        |d| {
            d.lignes[0].montant = Montant::new(1);
            d.lignes[1].montant = Montant::new(1);
        },
    ];
    for modifier in modifications {
        let mut v = relue.clone();
        let mut d = v[2].donnees().clone();
        modifier(&mut d);
        v[2] = EcritureValidee::reconstruire(d, v[2].numero(), 3, v[2].empreinte()).unwrap();
        let (rang, motif) = rupture(&v, Some(tete));
        assert_eq!(rang, 3);
        assert!(matches!(
            motif,
            MotifRupture::Empreinte | MotifRupture::Numero
        ));
    }
    // La citation d'une correction est aussi couverte.
    let c = calendrier();
    let negatif = chaine[0]
        .correction(&c, jour(2027, 3, 6), "COR", "Annulation", "saisie", "Démo")
        .unwrap();
    let negatif = r.valider(negatif, &c).unwrap();
    let mut d = negatif.donnees().clone();
    for l in &mut d.lignes {
        l.corrige.as_mut().unwrap().numero = 2;
    }
    let mut v = relue.clone();
    v.push(EcritureValidee::reconstruire(d, negatif.numero(), 5, negatif.empreinte()).unwrap());
    assert_eq!(rupture(&v, None), (5, MotifRupture::Empreinte));

    let mut retiree = relue.clone();
    retiree.remove(1);
    assert_eq!(rupture(&retiree, None), (2, MotifRupture::Rang));
    let mut echangees = relue.clone();
    echangees.swap(1, 2);
    assert_eq!(rupture(&echangees, None), (2, MotifRupture::Rang));
    assert_eq!(rupture(&relue[..3], Some(tete)), (4, MotifRupture::Fin));

    // La reprise continue la même chaîne.
    let numeros = BTreeMap::from([(key("2027", "VT"), 2), (key("2027", "AC"), 2)]);
    let mut reprise = Registre::reprendre(tete, numeros);
    let mut suite = relue.clone();
    suite.push(valider(&mut reprise, "VT"));
    assert_eq!(
        verifier_chaine(&suite, Some(reprise.tete())),
        Ok(reprise.tete())
    );
}

fn key(exercice: &str, journal: &str) -> (CodeExercice, CodeJournal) {
    (
        CodeExercice::nouveau(exercice).unwrap(),
        CodeJournal::nouveau(journal).unwrap(),
    )
}

/// Vecteur calculé hors du code Rust (Python, hashlib) d'après la forme
/// canonique décrite dans `chaine.rs`. S'il change, les dossiers existants ne se
/// vérifient plus.
#[test]
fn vecteur_de_la_forme_canonique() {
    let e = valider(&mut Registre::default(), "VT");
    assert_eq!(
        e.empreinte().to_string(),
        "fd403754a72757b61489cc1bbed9709cec8212b3a98f7f4166d95184f93f8800"
    );
    // Correction au rang 2 : empreinte précédente, montants négatifs, citation.
    let c = calendrier();
    let mut r = Registre::default();
    let premiere = valider(&mut r, "VT");
    let negatif = premiere
        .correction(
            &c,
            jour(2027, 3, 6),
            "COR n°1",
            "Annulation « œuvre »",
            "saisie",
            "Démo",
        )
        .unwrap();
    let negatif = r.valider(negatif, &c).unwrap();
    assert_eq!(
        negatif.empreinte().to_string(),
        "3f7194806b7a41d903f73051278e383b7b3309dec0769f5780748ed0b47828bf"
    );
    assert_eq!(
        Empreinte::depuis_hexa(&e.empreinte().to_string()),
        Some(e.empreinte())
    );
    assert_eq!(Empreinte::depuis_hexa("é"), None);
}
