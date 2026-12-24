//! Relecture contradictoire des livres et de la clôture : chaque essai affirme
//! le comportement attendu et échoue tant que le défaut existe.

use super::*;

fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn exercice_2028(e: &mut Essai) {
    let code = CodeExercice::nouveau("2028").unwrap();
    e.dossier
        .creer_exercice(&e.admin, &code, le(2028, 1, 1), le(2028, 12, 31))
        .unwrap();
}

fn clore_2027(e: &mut Essai) {
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, le(2028, 1, 15)).unwrap();
    }
    e.dossier.clore_exercice(&e.admin, le(2028, 1, 15)).unwrap();
}

/// Un brouillard de janvier (clos) s'enregistrera en février : il est dans la
/// période qu'on ferme (article 22, 4°).
#[test]
fn la1_brouillard_tardif_ignore_par_la_cloture_mensuelle() {
    let mut e = Essai::neuf();
    e.dossier.clore_periode(&e.admin, jour(2, 1)).unwrap();
    let mut tardif = e.saisie("FAC-JANVIER", 100);
    tardif.date_valeur = Some(jour(1, 12));
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &tardif)
        .unwrap();
    let cloture = e.dossier.clore_periode(&e.admin, jour(3, 1));
    let apres = cloture.as_ref().ok().map(|_| {
        e.dossier
            .valider(&e.admin, &[tardif.clone()], &Suivi::default())
            .unwrap()[0]
            .donnees()
            .date_enregistrement
    });
    assert!(
        cloture.is_err(),
        "février clos malgré le brouillard ; il s'enregistre ensuite au {apres:?}"
    );
}

/// Même trou à la clôture d'exercice, pour une date de valeur de l'exercice
/// précédent.
#[test]
fn la2_brouillard_de_n_moins_1_ignore_par_la_cloture_d_exercice() {
    let mut e = Essai::neuf();
    exercice_2028(&mut e);
    clore_2027(&mut e);
    let tardif = e.saisie("FAC-2027", 100); // valeur au 05/03/2027
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &tardif)
        .unwrap();
    // Décision de la direction : ce brouillard bloque toute clôture, dès le
    // premier mois de 2028.
    let cloture = e.dossier.clore_periode(&e.admin, le(2029, 1, 15));
    assert!(cloture.is_err(), "janvier 2028 clos : {cloture:?}");
}

/// Janvier 2028 clos avant la saisie des à-nouveaux : la balance au 31/01 doit
/// quand même porter le solde d'ouverture (articles 19 et 34).
#[test]
fn la4_ouverture_absente_quand_les_a_nouveaux_sont_enregistres_apres() {
    let mut e = Essai::neuf();
    exercice_2028(&mut e);
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    clore_2027(&mut e);
    e.dossier.clore_periode(&e.admin, le(2028, 2, 1)).unwrap();
    let mut an = e.saisie("AN-2028", 5_000);
    an.journal = "AN".into();
    an.date_valeur = Some(le(2028, 1, 1));
    e.dossier
        .valider(&e.admin, &[an], &Suivi::default())
        .unwrap();
    let balance = e
        .dossier
        .balance_generale(
            &e.admin,
            &CodeExercice::nouveau("2028").unwrap(),
            Some(le(2028, 1, 31)),
            &[journal("AN")],
        )
        .unwrap();
    assert!(
        balance.0.contains_key(&e.client),
        "balance au 31/01/2028 sans solde d'ouverture : {balance:?}"
    );
}
