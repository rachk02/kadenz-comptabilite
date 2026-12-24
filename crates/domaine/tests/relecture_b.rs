//! Relecture contradictoire B : chaque essai énonce la règle attendue et échoue
//! tant que le domaine ne la tient pas.

use chrono::NaiveDate;
use compta_domaine::chaine::MotifRupture;
use compta_domaine::livres::{Balance, livre_journal};
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, EcritureValidee, Empreinte, Erreur, Exercice, Ligne,
    Montant, NumeroCompte, Registre, Sens, verifier_chaine,
};

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn exercice(code: &str, debut: NaiveDate, fin: NaiveDate) -> Exercice {
    Exercice::nouveau(CodeExercice::nouveau(code).unwrap(), debut, fin).unwrap()
}

fn calendrier() -> Calendrier {
    Calendrier::nouveau(vec![exercice("2027", jour(2027, 1, 1), jour(2027, 12, 31))]).unwrap()
}

fn ligne(compte: &str, sens: Sens, montant: i64) -> Ligne {
    let compte = NumeroCompte::nouveau(compte).unwrap();
    Ligne::new(compte, sens, Montant::new(montant))
}

fn brouillard(date: NaiveDate, montant: i64) -> Brouillard {
    Brouillard {
        journal: "VT".into(),
        date_valeur: Some(date),
        reference_piece: "FAC n°1".into(),
        libelle: "Vente « essai » à 1 500 € œuvre".into(),
        origine: "saisie".into(),
        auteur: "Aïcha".into(),
        lignes: vec![
            ligne("4111", Sens::Debit, montant),
            ligne("701", Sens::Credit, montant),
        ],
    }
}

fn valider(r: &mut Registre, c: &Calendrier, b: &Brouillard) -> EcritureValidee {
    r.valider(b.controler(c).unwrap(), c).unwrap()
}

fn solde(ecritures: &[EcritureValidee], compte: &str) -> i64 {
    Balance::de(ecritures)
        .unwrap()
        .compte(&NumeroCompte::nouveau(compte).unwrap())
        .solde()
        .unwrap()
        .unites()
}

/// Article 20 : on corrige une erreur découverte, donc après elle.
#[test]
fn correction_datee_avant_l_ecriture_reportee() {
    let mut c = calendrier();
    for _ in 0..3 {
        c.clore_periode_suivante().unwrap();
    }
    let mut r = Registre::default();
    let e = valider(&mut r, &c, &brouillard(jour(2027, 3, 20), 1_000));
    let cor = e.correction(&c, jour(2027, 1, 5), "COR", "Annulation", "saisie", "Démo");
    if let Ok(cor) = cor {
        let cor = r.valider(cor, &c).unwrap();
        let tout = [e.clone(), cor];
        let ordre: Vec<u64> = livre_journal(&tout).iter().map(|e| e.numero()).collect();
        panic!(
            "correction de valeur 05/01 acceptée pour une écriture de valeur 20/03 ; ordre au livre-journal {ordre:?}"
        );
    }
}

/// Une écriture relue avec une empreinte quelconque, jamais validée, ne doit pas
/// permettre d'inscrire des montants négatifs dans une chaîne.
#[test]
fn correction_d_une_ecriture_qui_n_existe_pas() {
    let c = calendrier();
    let donnees = brouillard(jour(2027, 3, 5), 9_999_999)
        .controler(&c)
        .unwrap()
        .donnees()
        .clone();
    let Ok(fantome) = EcritureValidee::reconstruire(donnees, 99, 99, Empreinte::default()) else {
        return;
    };
    let Ok(cor) = fantome.correction(&c, jour(2027, 3, 6), "COR", "Annulation", "saisie", "Démo")
    else {
        return;
    };
    let mut r = Registre::default();
    let Ok(cor) = r.valider(cor, &c) else { return };
    let chaine = [cor];
    let verification = verifier_chaine(&chaine, Some(r.tete()));
    assert!(
        verification.is_err(),
        "chaîne déclarée saine ({verification:?}) avec une seule écriture, qui annule VT n°99 inexistante ; solde 701 = {}",
        solde(&chaine, "701")
    );
}

/// Même voie, contre une écriture réelle : le montant annulé n'est pas le sien.
#[test]
fn correction_d_un_montant_different_de_l_original() {
    let c = calendrier();
    let mut r = Registre::default();
    let vraie = valider(&mut r, &c, &brouillard(jour(2027, 3, 5), 1_000));
    let autre = brouillard(jour(2027, 3, 5), 5_000)
        .controler(&c)
        .unwrap()
        .donnees()
        .clone();
    let Ok(fausse) = EcritureValidee::reconstruire(autre, 1, 1, vraie.empreinte()) else {
        return;
    };
    let Ok(cor) = fausse.correction(&c, jour(2027, 3, 6), "COR", "Annulation", "saisie", "Démo")
    else {
        return;
    };
    let Ok(cor) = r.valider(cor, &c) else { return };
    let chaine = [vraie, cor];
    let verification = verifier_chaine(&chaine, Some(r.tete()));
    assert!(
        verification.is_err(),
        "chaîne saine ({verification:?}) : VT n°1 vaut 1000, sa correction retire 5000 ; solde 701 = {}",
        solde(&chaine, "701")
    );
}

/// Article 20 : les éléments erronés s'inscrivent en négatif une fois.
#[test]
fn double_correction_de_la_meme_ecriture() {
    let c = calendrier();
    let mut r = Registre::default();
    let e = valider(&mut r, &c, &brouillard(jour(2027, 3, 5), 1_000));
    let mut chaine = vec![e.clone()];
    for _ in 0..2 {
        let cor = e
            .correction(&c, jour(2027, 3, 6), "COR", "Annulation", "saisie", "Démo")
            .unwrap();
        if let Ok(v) = r.valider(cor, &c) {
            chaine.push(v);
        }
    }
    assert_eq!(
        solde(&chaine, "4111"),
        0,
        "deux corrections acceptées, vérification de chaîne : {:?}",
        verifier_chaine(&chaine, Some(r.tete()))
    );
}

/// Numérotation sans trou ni doublon. Ajusté : la reprise relit les écritures,
/// et non plus une table de derniers numéros.
#[test]
fn reprise_avec_des_numeros_perdus() {
    let c = calendrier();
    let mut r = Registre::default();
    let b = brouillard(jour(2027, 3, 5), 1_000);
    let premiere = valider(&mut r, &c, &b);
    assert!(Registre::reprendre([], Some(r.tete())).is_err());
    let mut reprise = Registre::reprendre([&premiere], Some(r.tete())).unwrap();
    let seconde = valider(&mut reprise, &c, &b);
    assert_eq!((premiere.numero(), seconde.numero()), (1, 2));
}

#[test]
fn reprise_avec_un_numero_en_double_ou_a_trou() {
    let c = calendrier();
    let mut r = Registre::default();
    let b = brouillard(jour(2027, 3, 5), 1_000);
    let premiere = valider(&mut r, &c, &b);
    let seconde = valider(&mut r, &c, &b);
    for numero in [1, 40] {
        let fausse = EcritureValidee::reconstruire(
            seconde.donnees().clone(),
            numero,
            2,
            seconde.empreinte(),
        )
        .unwrap();
        let rupture = Registre::reprendre([&premiere, &fausse], None).unwrap_err();
        assert_eq!((rupture.rang, rupture.motif), (2, MotifRupture::Numero));
    }
}

/// Article 17, 2° : « au crédit d'autres comptes ».
#[test]
fn memes_comptes_au_debit_et_au_credit() {
    let mut b = brouillard(jour(2027, 3, 5), 100);
    b.lignes = vec![
        ligne("4111", Sens::Debit, 100),
        ligne("4111", Sens::Credit, 100),
        ligne("701", Sens::Debit, 50),
        ligne("701", Sens::Credit, 50),
    ];
    let r = b.controler(&calendrier());
    assert!(r.is_err(), "écriture sans aucun effet, acceptée");
}

/// Article 7 : l'exercice coïncide avec l'année civile.
#[test]
fn calendrier_contraire_a_l_article_7() {
    let mal = [
        (
            "24 mois hors premier exercice",
            vec![
                exercice("2026", jour(2026, 1, 1), jour(2026, 12, 31)),
                exercice("2027", jour(2027, 1, 1), jour(2028, 12, 31)),
            ],
        ),
        (
            "avril à mars",
            vec![
                exercice("a", jour(2026, 1, 1), jour(2026, 12, 31)),
                exercice("b", jour(2027, 4, 1), jour(2028, 3, 31)),
            ],
        ),
    ];
    let acceptes: Vec<&str> = mal
        .into_iter()
        .filter_map(|(nom, e)| Calendrier::nouveau(e).is_ok().then_some(nom))
        .collect();
    assert!(acceptes.is_empty(), "calendriers acceptés : {acceptes:?}");
}

/// Article 7 : une année entière manque, et chaque exercice présent est conforme.
#[test]
fn annee_sautee_entre_deux_exercices() {
    let a = exercice("2027", jour(2027, 1, 1), jour(2027, 12, 31));
    let b = exercice("2029", jour(2029, 1, 1), jour(2029, 12, 31));
    assert_eq!(a.verifier_article_7(false), Ok(()));
    assert_eq!(b.verifier_article_7(false), Ok(()));
    let c = Calendrier::nouveau(vec![a, b]);
    assert!(
        c.is_err(),
        "calendrier sans 2028 accepté ; opération du 01/06/2028 : {:?}",
        c.unwrap().date_enregistrement(jour(2028, 6, 1))
    );
}

/// Mentions obligatoires : un texte qui n'affiche rien est une mention absente.
#[test]
fn reference_de_piece_invisible() {
    let acceptes: Vec<String> = [
        '\u{202a}',
        '\u{2061}',
        '\u{2063}',
        '\u{2066}',
        '\u{180e}',
        '\u{034f}',
        '\u{2800}',
        '\u{3164}',
        '\u{115f}',
        '\u{fe0f}',
        '\u{e0020}',
    ]
    .into_iter()
    .filter(|invisible| {
        let mut b = brouillard(jour(2027, 3, 5), 100);
        b.reference_piece = invisible.to_string();
        b.controler(&calendrier()).is_ok()
    })
    .map(|c| format!("U+{:04X}", u32::from(c)))
    .collect();
    assert!(acceptes.is_empty(), "références acceptées : {acceptes:?}");
}

/// Deux journaux d'apparence identique ouvrent deux suites de numéros.
#[test]
fn code_de_journal_avec_caractere_invisible() {
    let c = calendrier();
    let mut r = Registre::default();
    let mut b = brouillard(jour(2027, 3, 5), 100);
    let a = valider(&mut r, &c, &b);
    b.journal = "VT\u{200b}".into();
    let Ok(z) = b.controler(&c) else { return };
    let z = r.valider(z, &c).unwrap();
    assert_eq!(
        (a.numero(), z.numero()),
        (1, 2),
        "journaux {:?} et {:?}",
        a.donnees().journal.as_str(),
        z.donnees().journal.as_str()
    );
}

/// Article 22. Ajusté : le registre ne garde pas les clôtures ; le stockage
/// présente le calendrier qu'il conserve (voir `Calendrier`). Avec lui, une
/// écriture contrôlée avant la clôture est refusée, puis reportée.
#[test]
fn validation_dans_une_periode_close_avec_le_calendrier_conserve() {
    let mut r = Registre::default();
    let b = brouillard(jour(2027, 3, 5), 100);
    let avant = b.controler(&calendrier()).unwrap();
    let code = CodeExercice::nouveau("2027").unwrap();
    let conserve = Exercice::reprendre(code, jour(2027, 1, 1), jour(2027, 12, 31), 3).unwrap();
    let conserve = Calendrier::nouveau(vec![conserve]).unwrap();
    assert_eq!(r.valider(avant, &conserve), Err(Erreur::PeriodeChangee));
    let reportee = valider(&mut r, &conserve, &b);
    assert_eq!(reportee.donnees().date_enregistrement, jour(2027, 4, 1));
}
