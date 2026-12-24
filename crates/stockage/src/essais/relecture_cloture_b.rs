//! Relecture contradictoire de la clôture (J9), angle B.

use super::*;

fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn code(a: i32) -> CodeExercice {
    CodeExercice::nouveau(&a.to_string()).unwrap()
}

fn exercice(e: &mut Essai, a: i32) {
    e.dossier
        .creer_exercice(&e.admin, &code(a), le(a, 1, 1), le(a, 12, 31))
        .unwrap();
}

fn passer(e: &mut Essai, j: &str, date: NaiveDate, montant: i64) -> EcritureValidee {
    let mut s = e.saisie("Pièce n° 1 « été »", montant);
    s.journal = j.into();
    s.date_valeur = Some(date);
    e.dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .unwrap()
        .remove(0)
}

/// Une écriture ajoutée dans un exercice antérieur ne doit pas faire prendre
/// l'ouverture saisie pour un report : la créance resterait hors des tiers.
#[test]
fn exercice_anterieur_au_net_nul_efface_l_ouverture() {
    let mut e = Essai::neuf();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    passer(&mut e, "AN", le(2027, 1, 1), 500);
    exercice(&mut e, 2026);
    passer(&mut e, "VT", le(2026, 3, 1), 1);
    let client = e.client.clone();
    let lignes = e.dossier.lignes_a_lettrer(&e.admin, &client).unwrap();
    let soldes: Vec<i64> = lignes.iter().map(|l| l.ligne.solde.unites()).collect();
    let balance = e.dossier.balance(&e.admin, &Filtre::default()).unwrap();
    let solde = balance.0[&client].solde().unwrap().unites();
    assert_eq!(
        (soldes.contains(&500), solde),
        (true, 501),
        "tiers : {soldes:?}"
    );
}

/// Même cas : l'exercice 2026, au net nul, ne se clôt plus tant que l'ouverture
/// de 2027 n'est pas annulée en négatif, et 2027 attend que 2026 soit clos.
#[test]
fn exercice_anterieur_au_net_nul_bloque_la_cloture() {
    let mut e = Essai::neuf();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    passer(&mut e, "AN", le(2027, 1, 1), 500);
    exercice(&mut e, 2026);
    let erreur = passer(&mut e, "VT", le(2026, 3, 1), 1).reference();
    e.dossier
        .corriger(
            &e.admin,
            &erreur,
            le(2026, 3, 2),
            "AV-1",
            "Annulation",
            "saisie",
        )
        .unwrap();
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, le(2031, 1, 15)).unwrap();
    }
    let cloture =
        e.dossier
            .cloturer_exercice(&e.admin, &code(2026), le(2031, 1, 15), &Suivi::default());
    assert!(
        cloture.is_ok(),
        "{:?}",
        cloture.err().map(|e| e.to_string())
    );
}
