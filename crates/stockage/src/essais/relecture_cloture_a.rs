//! Relecture contradictoire de la clôture (J9), angle A.

use super::*;

fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn aujourd_hui() -> NaiveDate {
    le(2031, 1, 15)
}

fn code(a: i32) -> CodeExercice {
    CodeExercice::nouveau(&a.to_string()).unwrap()
}

fn avec_exercices(jusqu_a: i32) -> Essai {
    let mut e = Essai::neuf();
    for a in 2028..=jusqu_a {
        e.dossier
            .creer_exercice(&e.admin, &code(a), le(a, 1, 1), le(a, 12, 31))
            .unwrap();
    }
    e
}

fn clore_les_mois(e: &mut Essai) {
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, aujourd_hui()).unwrap();
    }
}

/// Article 34 : un exercice sans bilan d'ouverture ne doit pas se clore.
#[test]
fn clore_exercice_scelle_un_exercice_sans_ouverture() {
    let mut e = avec_exercices(2029);
    e.valider("F-1", 800);
    clore_les_mois(&mut e);
    e.dossier.clore_exercice(&e.admin, aujourd_hui()).unwrap();
    clore_les_mois(&mut e);
    let second = e.dossier.clore_exercice(&e.admin, aujourd_hui());
    let report = e
        .dossier
        .reporter_a_nouveaux(&e.admin, &code(2027), &Suivi::default());
    assert!(
        second.is_err() || report.is_ok(),
        "2028 clos sans ouverture, à-nouveaux de 2027 perdus : {:?}",
        report.err().map(|e| e.to_string())
    );
}

/// Résultat antérieur non affecté dans un exercice clos par clore_exercice :
/// le report est refusé et plus aucune affectation n'y est saisissable.
#[test]
fn report_impossible_a_jamais_apres_clore_exercice() {
    let mut e = avec_exercices(2029);
    e.valider("F-1", 800);
    clore_les_mois(&mut e);
    e.dossier
        .cloturer_exercice(&e.admin, &code(2027), aujourd_hui(), &Suivi::default())
        .unwrap();
    clore_les_mois(&mut e);
    e.dossier.clore_exercice(&e.admin, aujourd_hui()).unwrap();
    let report = e
        .dossier
        .reporter_a_nouveaux(&e.admin, &code(2028), &Suivi::default());
    assert!(report.is_ok(), "{:?}", report.err().map(|e| e.to_string()));
}

/// Après la clôture, la balance sans filtre d'exercice compte le bilan deux fois.
#[test]
fn balance_sans_exercice_double_le_bilan() {
    let mut e = avec_exercices(2028);
    e.valider("F-1", 800);
    clore_les_mois(&mut e);
    e.dossier
        .cloturer_exercice(&e.admin, &code(2027), aujourd_hui(), &Suivi::default())
        .unwrap();
    let balance = e.dossier.balance(&e.admin, &Filtre::default()).unwrap();
    let client = balance.0.get(&e.client).unwrap();
    assert_eq!(client.solde().unwrap().unites(), 800);
}

/// Un exercice antérieur ajouté après coup fait disparaître de la balance âgée
/// l'ouverture saisie au journal AN de l'ancien premier exercice.
#[test]
fn exercice_anterieur_ajoute_efface_les_tiers_d_ouverture() {
    let mut e = Essai::neuf();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    let mut ouverture = e.saisie("OUV-1", 500);
    ouverture.journal = "AN".into();
    ouverture.date_valeur = Some(le(2027, 1, 1));
    e.dossier
        .valider(&e.admin, &[ouverture], &Suivi::default())
        .unwrap();
    let client = e.client.clone();
    let avant = e.dossier.lignes_a_lettrer(&e.admin, &client).unwrap();
    assert_eq!(avant.len(), 1);
    e.dossier
        .creer_exercice(&e.admin, &code(2026), le(2026, 1, 1), le(2026, 12, 31))
        .unwrap();
    let apres = e.dossier.lignes_a_lettrer(&e.admin, &client).unwrap();
    assert_eq!(apres.len(), 1, "créance d'ouverture disparue");
}
