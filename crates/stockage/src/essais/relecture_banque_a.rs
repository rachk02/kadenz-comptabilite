//! Relecture contradictoire du lettrage et de la balance âgée : chaque essai
//! affirme le comportement attendu et échoue tant que le défaut existe.

use compta_domaine::lettrage::IdLigne;

use super::*;

fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

/// Facture (débit client) si `montant` est positif, règlement sinon.
fn passer(
    e: &mut Essai,
    journal: &str,
    piece: &str,
    date: NaiveDate,
    montant: i64,
) -> EcritureValidee {
    let mut s = e.saisie(piece, montant.abs());
    s.journal = journal.into();
    s.date_valeur = Some(date);
    if montant < 0 {
        s.lignes = vec![
            Ligne::new(e.banque.clone(), Sens::Debit, Montant::new(-montant)),
            Ligne::new(e.client.clone(), Sens::Credit, Montant::new(-montant)),
        ];
    }
    e.dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .unwrap()
        .remove(0)
}

fn ligne_client(e: &Essai, ecriture: &EcritureValidee) -> IdLigne {
    e.dossier
        .lignes_a_lettrer(&e.admin, &e.client)
        .unwrap()
        .iter()
        .find(|l| l.ligne.id.rang == ecriture.rang())
        .unwrap()
        .ligne
        .id
}

/// Tranches 0-30, 31-60, 61-90, plus de 90, puis total du compte client.
fn agee(e: &Essai, arrete: NaiveDate) -> (Vec<i64>, i64) {
    let soldes = e
        .dossier
        .balance_agee(&e.admin, "41", arrete, &[30, 60, 90])
        .unwrap();
    match soldes.iter().find(|s| s.compte == e.client) {
        Some(s) => (
            s.tranches.iter().map(|m| m.unites()).collect(),
            s.total.unites(),
        ),
        None => (vec![0; 4], 0),
    }
}

/// Facture 2027 impayée, 2027 clos, à-nouveau du même montant en 2028.
fn reporter(e: &mut Essai) -> (EcritureValidee, EcritureValidee) {
    let facture = passer(e, "VT", "F-1", jour(11, 15), 1_000);
    let code = CodeExercice::nouveau("2028").unwrap();
    e.dossier
        .creer_exercice(&e.admin, &code, le(2028, 1, 1), le(2028, 12, 31))
        .unwrap();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, le(2028, 1, 15)).unwrap();
    }
    e.dossier.clore_exercice(&e.admin, le(2028, 1, 15)).unwrap();
    let report = e
        .dossier
        .reporter_a_nouveaux(
            &e.admin,
            &CodeExercice::nouveau("2027").unwrap(),
            &Suivi::default(),
        )
        .unwrap()
        .a_nouveaux
        .unwrap();
    (facture, report)
}

fn solde_general(e: &Essai, au: NaiveDate) -> i64 {
    e.dossier
        .balance_generale(
            &e.admin,
            &CodeExercice::nouveau("2028").unwrap(),
            Some(au),
            &[journal("AN")],
        )
        .unwrap()
        .0[&e.client]
        .solde
        .unites()
}

#[test]
fn a1_a_nouveaux_comptes_deux_fois() {
    let mut e = Essai::neuf();
    reporter(&mut e);
    let au = le(2028, 1, 31);
    assert_eq!(solde_general(&e, au), 1_000);
    let (tranches, total) = agee(&e, au);
    assert_eq!(total, 1_000, "balance âgée {tranches:?}");
}

#[test]
fn a2_facture_reportee_puis_reglee_reste_due() {
    let mut e = Essai::neuf();
    let (facture, _) = reporter(&mut e);
    let paiement = passer(&mut e, "VT", "F-1", le(2028, 1, 10), -1_000);
    let ids = [ligne_client(&e, &facture), ligne_client(&e, &paiement)];
    let client = e.client.clone();
    e.dossier.lettrer(&e.admin, &client, &ids).unwrap();
    let au = le(2028, 1, 31);
    assert_eq!(solde_general(&e, au), 0);
    let (tranches, total) = agee(&e, au);
    assert_eq!(total, 0, "créance réglée encore ouverte : {tranches:?}");
}

/// Règlement imputé au mauvais client, lettré, puis inscrit en négatif
/// (article 20) : le lettrage reste actif et cache la facture impayée.
#[test]
fn a3_reglement_corrige_reste_lettre_et_rajeunit_la_creance() {
    let mut e = Essai::neuf();
    let facture = passer(&mut e, "VT", "F-1", jour(1, 5), 1_000);
    let paiement = passer(&mut e, "VT", "R-1", jour(1, 20), -1_000);
    let ids = [ligne_client(&e, &facture), ligne_client(&e, &paiement)];
    let client = e.client.clone();
    e.dossier.lettrer(&e.admin, &client, &ids).unwrap();
    let cible = RefEcriture {
        exercice: paiement.donnees().exercice.clone(),
        journal: paiement.donnees().journal.clone(),
        numero: paiement.numero(),
    };
    e.dossier
        .corriger(
            &e.admin,
            &cible,
            jour(6, 25),
            "C-1",
            "Règlement d'un autre client",
            "saisie",
        )
        .unwrap();
    let (tranches, total) = agee(&e, jour(6, 30));
    assert_eq!(total, 1_000);
    assert_eq!(
        tranches,
        [0, 0, 0, 1_000],
        "facture du 05/01 impayée présentée comme récente"
    );
}

/// Même référence chaque mois : un seul groupe proposé, et à un arrêté
/// intermédiaire la facture déjà payée redevient la créance ouverte.
#[test]
fn a4_groupe_par_reference_rouvre_une_facture_payee() {
    let mut e = Essai::neuf();
    passer(&mut e, "VT", "LOYER", jour(1, 5), 1_000);
    passer(&mut e, "VT", "LOYER", jour(3, 1), -1_000);
    passer(&mut e, "VT", "LOYER", jour(3, 5), 1_000);
    passer(&mut e, "VT", "LOYER", jour(4, 20), -1_000);
    let client = e.client.clone();
    let p = e.dossier.proposer_lettrages(&e.admin, &client).unwrap();
    for groupe in &p.groupes {
        e.dossier.lettrer(&e.admin, &client, groupe).unwrap();
    }
    let (tranches, _) = agee(&e, jour(3, 31));
    assert_eq!(
        tranches,
        [1_000, 0, 0, 0],
        "{} groupe(s) proposé(s)",
        p.groupes.len()
    );
}

#[test]
fn a5_proposition_contraire_aux_references() {
    let mut e = Essai::neuf();
    let f1 = passer(&mut e, "VT", "F-1", jour(1, 5), 1_000);
    passer(&mut e, "VT", "F-2", jour(2, 5), 1_500);
    let acompte = passer(&mut e, "VT", "F-2", jour(2, 10), -1_000);
    let faux = vec![ligne_client(&e, &f1), ligne_client(&e, &acompte)];
    let client = e.client.clone();
    let p = e.dossier.proposer_lettrages(&e.admin, &client).unwrap();
    assert!(
        !p.groupes.contains(&faux),
        "l'acompte référencé F-2 est proposé sur F-1"
    );
}

#[test]
fn a6_bornes_non_croissantes_acceptees() {
    let mut e = Essai::neuf();
    passer(&mut e, "VT", "F-1", jour(3, 5), 1_000);
    for bornes in [[90, 30, 60], [30, 30, 30]] {
        let r = e.dossier.balance_agee(&e.admin, "41", jour(4, 19), &bornes);
        assert!(r.is_err(), "{bornes:?} accepté : {r:?}");
    }
}

/// Dossier repris : le solde du client ne vient que de l'à-nouveau, saisi après
/// la clôture de janvier. La balance générale au 31/01 le porte, pas l'âgée.
#[test]
fn a7_a_nouveau_tardif_absent_de_la_balance_agee() {
    let mut e = Essai::neuf();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    e.dossier.clore_periode(&e.admin, jour(2, 1)).unwrap();
    passer(&mut e, "AN", "AN-2027", jour(1, 1), 5_000);
    let generale = e
        .dossier
        .balance_generale(
            &e.admin,
            &CodeExercice::nouveau("2027").unwrap(),
            Some(jour(1, 31)),
            &[journal("AN")],
        )
        .unwrap();
    assert_eq!(generale.0[&e.client].solde, Montant::new(5_000));
    assert_eq!(agee(&e, jour(1, 31)).1, 5_000);
}
