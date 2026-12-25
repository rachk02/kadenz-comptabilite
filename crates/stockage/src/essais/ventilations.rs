//! Ventilations du Système minimal de trésorerie : droits, réouverture, audit,
//! base d'un schéma antérieur.

use super::*;

#[test]
fn les_ventilations_se_gardent_avec_droits_et_audit() {
    let mut e = Essai::neuf();
    let cible = {
        let v = e.valider("P-1", 800);
        RefEcriture {
            exercice: v.donnees().exercice.clone(),
            journal: v.donnees().journal.clone(),
            numero: v.numero(),
        }
    };
    let nouveau = NouvelUtilisateur {
        nom_complet: "Lecture".into(),
        identifiant: "lecture".into(),
        mot_de_passe: MDP.into(),
        role: Role::Consultation,
    };
    e.dossier.creer_utilisateur(&e.admin, &nouveau).unwrap();
    let lecture = e.dossier.connecter("lecture", MDP).unwrap();
    let parts = [(2, Montant::new(700)), (0, Montant::new(100))];
    assert!(
        e.dossier
            .regler_ventilation_smt(&lecture, &cible, &parts)
            .is_err()
    );
    assert!(e.dossier.ventilations_smt(&lecture).unwrap().is_empty());
    e.dossier
        .regler_ventilation_smt(&e.admin, &cible, &parts)
        .unwrap();
    let inconnue = RefEcriture {
        numero: 99,
        ..cible.clone()
    };
    assert!(
        e.dossier
            .regler_ventilation_smt(&e.admin, &inconnue, &parts)
            .is_err()
    );

    let identifiant = e.dossier.identifiant().to_string();
    let autre = e.depot.ouvrir(&identifiant).unwrap();
    assert_eq!(
        autre.ventilations_smt(&e.admin).unwrap()[&cible],
        [(0, Montant::new(100)), (2, Montant::new(700))]
    );
    drop(autre);
    e.dossier
        .regler_ventilation_smt(&e.admin, &cible, &[])
        .unwrap();
    assert!(e.dossier.ventilations_smt(&e.admin).unwrap().is_empty());
    let traces = e.dossier.audit(&e.admin, 0, 100).unwrap();
    assert_eq!(
        traces
            .iter()
            .filter(|t| format!("{t:?}").contains("ventilation_smt"))
            .count(),
        2
    );
}

#[test]
fn une_base_du_schema_6_recoit_la_table_des_ventilations() {
    let e = Essai::neuf();
    let identifiant = e.dossier.identifiant().to_string();
    let Essai {
        dossier,
        admin,
        depot,
        racine: _racine,
        ..
    } = e;
    let conn = brute(dossier.chemin());
    dossier.fermer().unwrap();
    conn.execute_batch("DROP TABLE ventilation_smt; PRAGMA user_version = 6;")
        .unwrap();
    drop(conn);
    let relu = depot.ouvrir(&identifiant).unwrap();
    assert!(relu.ventilations_smt(&admin).unwrap().is_empty());
}
