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
fn une_ventilation_ne_bouge_plus_une_fois_l_exercice_clos() {
    let mut e = Essai::neuf();
    let cibles: Vec<RefEcriture> = ["P-1", "P-2"]
        .into_iter()
        .map(|piece| {
            let v = e.valider(piece, 800);
            RefEcriture {
                exercice: v.donnees().exercice.clone(),
                journal: v.donnees().journal.clone(),
                numero: v.numero(),
            }
        })
        .collect();
    let parts = [(2, Montant::new(800))];
    e.dossier
        .regler_ventilation_smt(&e.admin, &cibles[0], &parts)
        .unwrap();
    let apres = chrono::NaiveDate::from_ymd_opt(2031, 1, 15).unwrap();
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, apres).unwrap();
    }
    e.dossier.clore_exercice(&e.admin, apres).unwrap();
    let avant = e.dossier.ventilations_smt(&e.admin).unwrap();

    // Ni changer ni effacer.
    let autres = [(3, Montant::new(800))];
    for (cible, nouvelles) in [(&cibles[0], &autres[..]), (&cibles[0], &[][..])] {
        let refus = e
            .dossier
            .regler_ventilation_smt(&e.admin, cible, nouvelles)
            .unwrap_err();
        assert!(refus.to_string().contains("est clos"), "{refus}");
    }
    assert_eq!(e.dossier.ventilations_smt(&e.admin).unwrap(), avant);

    // La base elle-même refuse, quel que soit le chemin.
    let conn = brute(e.dossier.chemin());
    for sql in [
        "DELETE FROM ventilation_smt",
        "UPDATE ventilation_smt SET montant = 1",
        "INSERT INTO ventilation_smt SELECT exercice, journal, numero, 3, 1, nombre FROM ventilation_smt",
    ] {
        let refus = conn.execute_batch(sql).unwrap_err();
        assert!(refus.to_string().contains("exercice clos"), "{refus}");
    }

    // Restée sans ventilation : une première, en deux parts, puis plus rien.
    let deux = [(2, Montant::new(900)), (10, Montant::new(100))];
    e.dossier
        .regler_ventilation_smt(&e.admin, &cibles[1], &deux)
        .unwrap();
    for nouvelles in [&parts[..], &[][..]] {
        assert!(
            e.dossier
                .regler_ventilation_smt(&e.admin, &cibles[1], nouvelles)
                .is_err()
        );
    }
    assert_eq!(
        e.dossier.ventilations_smt(&e.admin).unwrap()[&cibles[1]],
        deux
    );
    let traces = e.dossier.audit(&e.admin, 0, 100).unwrap();
    assert!(format!("{traces:?}").contains("ajout sur exercice clos"));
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

/// Relecture SMT 1 : dossier clos avant le schéma 7, sa trésorerie
/// ne peut plus jamais être ventilée.
#[test]
fn relecture_exercice_clos_avant_schema_7_ventilable() {
    let mut e = Essai::neuf();
    let v = e.valider("P-1", 800);
    let cible = RefEcriture {
        exercice: v.donnees().exercice.clone(),
        journal: v.donnees().journal.clone(),
        numero: v.numero(),
    };
    let apres = chrono::NaiveDate::from_ymd_opt(2031, 1, 15).unwrap();
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, apres).unwrap();
    }
    e.dossier.clore_exercice(&e.admin, apres).unwrap();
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
    let mut relu = depot.ouvrir(&identifiant).unwrap();
    relu.regler_ventilation_smt(&admin, &cible, &[(2, Montant::new(800))])
        .unwrap();
}
