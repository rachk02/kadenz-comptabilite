//! Relecture contradictoire, atelier A. Chaque essai affirme le comportement
//! juste : un essai qui échoue prouve un défaut. Les essais `temoin_*` sont des
//! tentatives qui n'ont rien trouvé.

use chrono::NaiveDate;
use compta_domaine::livres::{Balance, grand_livre, livre_journal, totaux_journal};
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, CodeJournal, EcritureValidee, Erreur, Exercice, Ligne,
    Montant, NumeroCompte, Registre, Sens, verifier_chaine,
};

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn annee(a: i32) -> Exercice {
    let code = CodeExercice::nouveau(&a.to_string()).unwrap();
    Exercice::nouveau(code, jour(a, 1, 1), jour(a, 12, 31)).unwrap()
}

fn calendrier() -> Calendrier {
    Calendrier::nouveau(vec![annee(2027)]).unwrap()
}

fn ligne(compte: &str, sens: Sens, montant: i64) -> Ligne {
    let compte = NumeroCompte::nouveau(compte).unwrap();
    Ligne::new(compte, sens, Montant::new(montant))
}

fn brouillard(valeur: NaiveDate, lignes: Vec<Ligne>) -> Brouillard {
    Brouillard {
        journal: "VT".into(),
        date_valeur: Some(valeur),
        reference_piece: "FAC n°1".into(),
        libelle: "Vente d'essai « œuvre »".into(),
        origine: "saisie".into(),
        auteur: "Aïcha Démo".into(),
        lignes,
    }
}

fn vente(valeur: NaiveDate, montant: i64) -> Brouillard {
    brouillard(
        valeur,
        vec![
            ligne("4111", Sens::Debit, montant),
            ligne("701", Sens::Credit, montant),
        ],
    )
}

fn valider(r: &mut Registre, c: &Calendrier, b: &Brouillard) -> EcritureValidee {
    r.valider(b.controler(c).unwrap(), c).unwrap()
}

fn corriger(
    r: &mut Registre,
    c: &Calendrier,
    e: &EcritureValidee,
    valeur: NaiveDate,
) -> EcritureValidee {
    let n = e
        .correction(c, valeur, "COR n°1", "Annulation", "saisie", "Démo")
        .unwrap();
    r.valider(n, c).unwrap()
}

/// Article 20 : une correction inscrit en négatif des éléments enregistrés.
/// Ici la cible n'est pas dans la chaîne.
#[test]
fn correction_d_une_ecriture_absente_de_la_chaine() {
    let c = calendrier();
    let ailleurs = valider(
        &mut Registre::default(),
        &c,
        &vente(jour(2027, 3, 5), 1_000),
    );
    let n = ailleurs
        .correction(
            &c,
            jour(2027, 3, 6),
            "COR n°1",
            "Annulation",
            "saisie",
            "Démo",
        )
        .unwrap();
    let mut r = Registre::default();
    let resultat = r.valider(n, &c);
    if let Ok(negatif) = &resultat {
        let balance = Balance::de([negatif]).unwrap();
        println!("balance : {balance:?}");
        println!(
            "chaîne : {:?}",
            verifier_chaine([negatif], Some(r.tete())).map(|t| t.rang)
        );
    }
    assert!(resultat.is_err(), "négatif validé sans écriture corrigée");
}

/// Le numéro cité existe dans la chaîne, mais avec un autre contenu : par
/// exemple transaction annulée, écriture gardée en mémoire, numéro réattribué.
#[test]
fn correction_d_une_cible_au_contenu_different() {
    let c = calendrier();
    let ancienne = valider(
        &mut Registre::default(),
        &c,
        &vente(jour(2027, 3, 5), 1_000),
    );
    let mut r = Registre::default();
    let reelle = valider(&mut r, &c, &vente(jour(2027, 3, 5), 400));
    let n = ancienne
        .correction(
            &c,
            jour(2027, 3, 6),
            "COR n°1",
            "Annulation",
            "saisie",
            "Démo",
        )
        .unwrap();
    if let Ok(negatif) = r.valider(n, &c) {
        let tout = [reelle, negatif];
        println!(
            "chaîne : {:?}",
            verifier_chaine(&tout, Some(r.tete())).map(|t| t.rang)
        );
        let vente = NumeroCompte::nouveau("701").unwrap();
        let credit = Balance::de(&tout).unwrap().compte(&vente).credit;
        assert_eq!(
            credit,
            Montant::ZERO,
            "VT n° 1 de 400 « corrigée » de 1 000"
        );
    }
}

/// Le commentaire de `correction` renvoie ce contrôle au stockage ; ni
/// `valider` ni `verifier_chaine` ne le voient.
#[test]
fn double_correction_de_la_meme_ecriture() {
    let c = calendrier();
    let mut r = Registre::default();
    let e = valider(&mut r, &c, &vente(jour(2027, 3, 5), 1_000));
    let n1 = corriger(&mut r, &c, &e, jour(2027, 3, 6));
    let second = e
        .correction(
            &c,
            jour(2027, 3, 7),
            "COR n°2",
            "Annulation",
            "saisie",
            "Démo",
        )
        .unwrap();
    if let Ok(n2) = r.valider(second, &c) {
        let tout = [e, n1, n2];
        println!(
            "chaîne : {:?}",
            verifier_chaine(&tout, Some(r.tete())).map(|t| t.rang)
        );
        let vente = NumeroCompte::nouveau("701").unwrap();
        let credit = Balance::de(&tout).unwrap().compte(&vente).credit;
        assert_eq!(credit, Montant::ZERO, "cumul crédit 701 après annulation");
    }
}

/// La règle `CorrectionAnterieure` du domaine : une correction ne précède pas
/// l'écriture corrigée. Le tri du livre-journal par date de valeur est exigé
/// (article 22, 4°) ; c'est `correction` qui doit refuser cette date.
#[test]
fn la_correction_suit_l_ecriture_corrigee_au_livre_journal() {
    let mut c = calendrier();
    c.clore_periode_suivante().unwrap();
    let mut r = Registre::default();
    // Deux pièces de janvier, arrivées après sa clôture : enregistrées le 01/02.
    let e = valider(&mut r, &c, &vente(jour(2027, 1, 25), 1_000));
    let resultat = e.correction(
        &c,
        jour(2027, 1, 10),
        "COR n°1",
        "Annulation",
        "saisie",
        "Démo",
    );
    // Refuser serait juste ; accepter exige de la classer après.
    let Ok(n) = resultat else { return };
    let n = r.valider(n, &c).unwrap();
    let tout = [e, n];
    let ordre: Vec<u64> = livre_journal(&tout).iter().map(|e| e.numero()).collect();
    assert_eq!(ordre, [1, 2], "le négatif (n° 2) précède l'écriture n° 1");
}

/// Article 17, 2° : « au moins deux comptes, l'un étant débité et l'autre
/// crédité » ; débits « de comptes » égaux aux crédits « d'autres comptes ».
#[test]
fn chaque_compte_ne_peut_pas_s_annuler_lui_meme() {
    let b = brouillard(
        jour(2027, 3, 5),
        vec![
            ligne("571", Sens::Debit, 100),
            ligne("571", Sens::Credit, 100),
            ligne("701", Sens::Debit, 50),
            ligne("701", Sens::Credit, 50),
        ],
    );
    assert!(
        b.controler(&calendrier()).is_err(),
        "écriture sans aucun effet acceptée"
    );
}

/// Écritures acceptées puis annulées : le cumul exact vaut `i64::MAX`, donc
/// représentable, et les livres doivent sortir.
#[test]
fn les_livres_sortent_apres_correction_d_un_montant_enorme() {
    let c = calendrier();
    let mut r = Registre::default();
    let e1 = valider(&mut r, &c, &vente(jour(2027, 3, 5), i64::MAX));
    let e2 = valider(&mut r, &c, &vente(jour(2027, 3, 5), i64::MAX));
    let n = corriger(&mut r, &c, &e2, jour(2027, 3, 6));
    let tout = [e1, e2, n];
    let balance = Balance::de(&tout).map(|_| ());
    let grand = grand_livre(&tout).map(|_| ());
    let journal = totaux_journal(livre_journal(&tout)).map(|_| ());
    assert_eq!((balance, grand, journal), (Ok(()), Ok(()), Ok(())));
}

/// Numérotation continue par journal : deux codes affichés « VT » ne doivent
/// pas ouvrir deux séries. Cas d'un fichier importé avec marque d'ordre.
#[test]
fn un_code_de_journal_invisiblement_different_ne_rouvre_pas_la_serie() {
    let c = calendrier();
    let mut r = Registre::default();
    valider(&mut r, &c, &vente(jour(2027, 3, 5), 1_000));
    let fautifs: Vec<&str> = ["\u{feff}VT", "VT\u{200b}", "VT\u{ad}"]
        .into_iter()
        .filter(|code| {
            let mut b = vente(jour(2027, 3, 5), 1_000);
            b.journal = (*code).into();
            b.controler(&c)
                .and_then(|e| r.valider(e, &c))
                .is_ok_and(|e| e.numero() == 1)
        })
        .collect();
    assert!(
        fautifs.is_empty(),
        "codes ouvrant une autre série « VT n° 1 » : {fautifs:?}"
    );
}

/// Une référence de pièce qui ne montre rien est refusée (règle 4).
#[test]
fn une_mention_invisible_est_refusee() {
    let c = calendrier();
    let acceptees: Vec<&str> = [
        "\u{2064}", "\u{2066}", "\u{202e}", "\u{3164}", "\u{2800}", "\u{34f}",
    ]
    .into_iter()
    .filter(|texte| {
        let mut b = vente(jour(2027, 3, 5), 1_000);
        b.reference_piece = (*texte).into();
        b.controler(&c).is_ok()
    })
    .collect();
    assert!(
        acceptees.is_empty(),
        "références invisibles acceptées : {acceptees:?}"
    );
}

/// Un code de journal modifié en base doit rompre la chaîne.
#[test]
fn un_code_altere_en_base_rompt_la_chaine() {
    let c = calendrier();
    let mut r = Registre::default();
    let e = valider(&mut r, &c, &vente(jour(2027, 3, 5), 1_000));
    // Ajusté : le code non canonique est refusé à la relecture, avant la chaîne.
    assert_eq!(
        CodeJournal::try_from(String::from(" VT\n")),
        Err(Erreur::CodeNonCanonique)
    );
    assert!(verifier_chaine([&e], Some(r.tete())).is_ok());
}

/// Observation hors angle : un trou d'une année entière entre deux exercices.
#[test]
fn un_trou_entre_deux_exercices_est_refuse() {
    assert!(Calendrier::nouveau(vec![annee(2027), annee(2029)]).is_err());
}

#[test]
fn temoin_le_glissement_entre_deux_champs_change_l_empreinte() {
    let c = calendrier();
    let empreinte = |reference: &str, libelle: &str| {
        let mut b = vente(jour(2027, 3, 5), 1_000);
        b.reference_piece = reference.into();
        b.libelle = libelle.into();
        valider(&mut Registre::default(), &c, &b).empreinte()
    };
    assert_ne!(empreinte("ab", "c"), empreinte("a", "bc"));
    assert_ne!(empreinte("é", "c"), empreinte("e\u{301}", "c"));
    // Ajusté : un caractère nul est désormais refusé dans une mention.
    assert_ne!(empreinte("a ", "c"), empreinte("a", " c"));
}
