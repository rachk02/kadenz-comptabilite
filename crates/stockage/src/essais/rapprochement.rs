//! J8 : lettrage et rapprochement sans toucher aux écritures.

use compta_domaine::lettrage::IdLigne;
use compta_domaine::rapprochement::{IdElement, LigneReleve, Releve};
use rusqlite::Connection;

use super::*;

/// Encaissement de la banque sur le client.
fn regler(e: &mut Essai, piece: &str, montant: i64) -> EcritureValidee {
    let mut s = e.saisie(piece, montant);
    s.lignes = vec![
        Ligne::new(e.banque.clone(), Sens::Debit, Montant::new(montant)),
        Ligne::new(e.client.clone(), Sens::Credit, Montant::new(montant)),
    ];
    e.dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .unwrap()
        .remove(0)
}

/// Ordre de la ligne d'un compte dans une écriture.
fn ligne_de(e: &Essai, ecriture: &EcritureValidee, compte: &NumeroCompte) -> IdLigne {
    let l = e.dossier.lignes_a_lettrer(&e.admin, compte).unwrap();
    l.iter()
        .find(|l| l.ligne.id.rang == ecriture.rang())
        .unwrap()
        .ligne
        .id
}

/// Lettrée ou pointée après la question : refus. Confirmée à jour : la
/// correction défait les deux.
#[test]
fn corriger_une_ecriture_lettree_et_pointee() {
    let mut e = Essai::neuf();
    let facture = e.valider("F-1", 1_000);
    let paiement = regler(&mut e, "F-1", 1_000);
    let (client, banque) = (e.client.clone(), e.banque.clone());
    let releve = Releve {
        ouverture: Montant::new(0),
        cloture: Montant::new(1_000),
        lignes: vec![LigneReleve {
            date: jour(3, 6),
            libelle: "Virement".into(),
            reference: String::new(),
            montant: Montant::new(1_000),
        }],
    };
    let importe = e
        .dossier
        .importer_releve(&e.admin, &banque, "r.csv", b"r", &releve)
        .unwrap();
    let cible = paiement.reference();
    let plan = |e: &Essai| {
        e.dossier
            .plan_de_correction(&e.admin, &cible)
            .unwrap()
            .unwrap()
    };
    let perime = plan(&e);
    assert!(!perime.rapprochee);
    let groupe = [
        ligne_de(&e, &facture, &client),
        ligne_de(&e, &paiement, &client),
    ];
    let lettrage = e.dossier.lettrer(&e.admin, &client, &groupe).unwrap();
    let element = IdElement::Banque {
        releve: importe,
        ordre: 1,
    };
    let livres = IdElement::Livres(ligne_de(&e, &paiement, &banque));
    let pointage = e
        .dossier
        .pointer(&e.admin, &banque, &[livres, element])
        .unwrap();
    let refus = e
        .dossier
        .corriger_et_reprendre(&e.admin, &cible, &perime)
        .unwrap_err();
    assert!(refus.to_string().contains("a changé"), "{refus}");
    assert_eq!(e.verifier(), 2);
    assert_eq!(e.dossier.brouillons(&e.admin, 0, 10).unwrap().total, 0);
    let vu = plan(&e);
    assert!(vu.rapprochee);
    e.dossier
        .corriger_et_reprendre(&e.admin, &cible, &vu)
        .unwrap();
    assert!(e.dossier.delettrer(&e.admin, lettrage).is_err());
    assert!(e.dossier.depointer(&e.admin, pointage).is_err());
}

#[test]
fn lettrage_et_rapprochement_sans_toucher_aux_ecritures() {
    let mut e = Essai::neuf();
    let facture = e.valider("F-1", 1_000);
    let paiement = regler(&mut e, "F-1", 1_000);
    let autre = regler(&mut e, "F-2", 300);
    let avant = e.dossier.ecritures_apres(&e.admin, 0, 100).unwrap();
    let (client, banque) = (e.client.clone(), e.banque.clone());

    let p = e.dossier.proposer_lettrages(&e.admin, &client).unwrap();
    let groupe = vec![
        ligne_de(&e, &facture, &client),
        ligne_de(&e, &paiement, &client),
    ];
    assert_eq!(p.groupes, std::slice::from_ref(&groupe));
    let seul = ligne_de(&e, &autre, &client);
    assert!(
        e.dossier
            .lettrer(&e.admin, &client, &[groupe[0], seul])
            .is_err()
    );
    let lettrage = e.dossier.lettrer(&e.admin, &client, &groupe).unwrap();
    assert!(e.dossier.lettrer(&e.admin, &client, &groupe).is_err());
    let balance = e
        .dossier
        .balance_agee(&e.admin, "41", jour(12, 31), &[30, 60, 90])
        .unwrap();
    assert_eq!(balance[0].total, Montant::new(-300));

    let (r, o) = (groupe[0].rang, groupe[0].ordre);
    for sql in [
        format!("INSERT INTO lettrage_ligne VALUES ({lettrage}, {r}, {o}, 1)"),
        format!("INSERT OR REPLACE INTO lettrage_ligne VALUES ({lettrage}, {r}, {o}, 1)"),
        "UPDATE lettrage_ligne SET actif = 0".into(),
        "DELETE FROM lettrage_ligne".into(),
        "DELETE FROM lettrage".into(),
    ] {
        assert!(e.dossier.conn.execute(&sql, []).is_err(), "{sql}");
    }

    e.dossier.delettrer(&e.admin, lettrage).unwrap();
    assert!(e.dossier.delettrer(&e.admin, lettrage).is_err());
    e.dossier.lettrer(&e.admin, &client, &groupe).unwrap();
    let traces: i64 = e
        .dossier
        .conn
        .query_row("SELECT count(*) FROM lettrage", [], |r| r.get(0))
        .unwrap();
    assert_eq!(traces, 2);

    let releve = Releve {
        ouverture: Montant::new(500),
        cloture: Montant::new(1_300),
        lignes: [(1_000, "Virement Kaboré n°7"), (-200, "Frais « tenue » €")]
            .map(|(m, libelle)| LigneReleve {
                date: jour(3, 6),
                libelle: libelle.into(),
                reference: String::new(),
                montant: Montant::new(m),
            })
            .into(),
    };
    let importe = e
        .dossier
        .importer_releve(&e.admin, &banque, "relevé é.csv", b"mars", &releve)
        .unwrap();
    // Même fichier, puis un relevé qui ne prend pas la suite.
    for contenu in [b"mars".as_slice(), b"avril"] {
        assert!(
            e.dossier
                .importer_releve(&e.admin, &banque, "r.csv", contenu, &releve)
                .is_err()
        );
    }
    let livres = IdElement::Livres(ligne_de(&e, &paiement, &banque));
    let virement = IdElement::Banque {
        releve: importe,
        ordre: 1,
    };
    let frais = IdElement::Banque {
        releve: importe,
        ordre: 2,
    };
    assert!(
        e.dossier
            .pointer(&e.admin, &banque, &[livres, frais])
            .is_err()
    );
    let pointage = e
        .dossier
        .pointer(&e.admin, &banque, &[livres, virement])
        .unwrap();
    assert!(e.dossier.annuler_releve(&e.admin, importe).is_err());

    let etat = e
        .dossier
        .etat_rapprochement(&e.admin, &banque, jour(3, 31))
        .unwrap();
    assert_eq!(etat.solde_livres, Montant::new(1_300));
    assert_eq!(etat.solde_banque, Montant::new(1_300));
    let montants = |v: &[compta_domaine::rapprochement::Element]| {
        v.iter().map(|x| x.montant.unites()).collect::<Vec<_>>()
    };
    assert_eq!(montants(&etat.banque_en_suspens), [500, -200]);
    assert_eq!(montants(&etat.livres_en_suspens), [300]);
    assert_eq!(etat.ecart, Montant::ZERO);
    assert_eq!(etat.dernier_mouvement_banque, Some(jour(3, 6)));
    // Avant le premier relevé, le solde de la banque est inconnu.
    assert!(
        e.dossier
            .etat_rapprochement(&e.admin, &banque, jour(3, 5))
            .is_err()
    );

    let sql = format!("INSERT INTO pointage_element VALUES ({pointage}, 2, {importe}, 1, 1)");
    for sql in [
        sql.as_str(),
        "DELETE FROM releve_ligne",
        "DELETE FROM pointage",
    ] {
        assert!(e.dossier.conn.execute(sql, []).is_err(), "{sql}");
    }
    // Des lignes restent en suspens : le pointage est quand même à voir.
    assert!(e.dossier.a_des_pointages(&e.admin, &banque).unwrap());
    let vus = e.dossier.pointages(&e.admin, &banque).unwrap();
    assert_eq!(vus.len(), 1);
    assert_eq!(vus[0].0, chrono::Local::now().date_naive());
    assert!(!vus[0].1.is_empty());
    assert!(vus[0].1.iter().all(|x| x.pointage == Some(pointage)));
    let touches = |e: &Essai| {
        e.dossier
            .pointages_en_exercice_clos(&e.admin, &banque)
            .unwrap()
    };
    assert!(touches(&e).is_empty());
    let apres = NaiveDate::from_ymd_opt(2031, 1, 15).unwrap();
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, apres).unwrap();
    }
    e.dossier.clore_exercice(&e.admin, apres).unwrap();
    let codes: Vec<_> = touches(&e).remove(&pointage).unwrap().into_iter().collect();
    assert_eq!(codes, ["2027"]);
    // Exercice clos : défaire reste permis et s'inscrit, pointer aussi.
    let annulations = |e: &Essai| -> i64 {
        e.dossier
            .conn
            .query_row(
                "SELECT count(*) FROM audit
                 WHERE entite = 'pointage' AND action = 'annulation'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    let avant_annulation = annulations(&e);
    let ids: Vec<IdElement> = vus[0].1.iter().map(|x| x.id).collect();
    e.dossier.depointer(&e.admin, pointage).unwrap();
    assert_eq!(annulations(&e), avant_annulation + 1);
    let pointage = e.dossier.pointer(&e.admin, &banque, &ids).unwrap();
    assert!(touches(&e).contains_key(&pointage));
    e.dossier.depointer(&e.admin, pointage).unwrap();
    assert!(e.dossier.pointages(&e.admin, &banque).unwrap().is_empty());
    assert!(!e.dossier.a_des_pointages(&e.admin, &banque).unwrap());
    e.dossier.annuler_releve(&e.admin, importe).unwrap();

    assert_eq!(e.dossier.ecritures_apres(&e.admin, 0, 100).unwrap(), avant);
    assert_eq!(e.verifier(), 3);
}

#[test]
fn migration_depuis_le_schema_2() {
    let mut conn = Connection::open_in_memory().unwrap();
    for sql in &crate::base::MIGRATIONS[..2] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 2).unwrap();
    conn.execute("INSERT INTO journal VALUES ('BQ', 'Banque « locale »')", [])
        .unwrap();
    crate::base::migrer(&mut conn).unwrap();
    crate::base::verifier_schema(&conn).unwrap();
    let libelle: String = conn
        .query_row("SELECT libelle FROM journal", [], |r| r.get(0))
        .unwrap();
    assert_eq!(libelle, "Banque « locale »");
}

#[test]
fn premier_exercice_borne_meme_ajoute_apres_coup() {
    let mut e = Essai::neuf();
    let mut creer = |annee: i32| {
        let date = |m, j| NaiveDate::from_ymd_opt(annee, m, j).unwrap();
        let code = CodeExercice::nouveau(&annee.to_string()).unwrap();
        e.dossier
            .creer_exercice(&e.admin, &code, date(1, 1), date(12, 31))
    };
    for annee in (2018..=2026).rev() {
        creer(annee).unwrap();
    }
    assert!(creer(2017).is_err());
}

/// Une base au schéma 2 qui porte déjà des écritures monte au dernier schéma.
#[test]
fn base_du_schema_2_avec_ecritures() {
    let mut e = Essai::neuf();
    let facture = e.valider("F-1", 1_000);
    let paiement = regler(&mut e, "F-1", 1_000);
    e.dossier
        .conn
        .execute_batch(
            "DROP TABLE tiers_compte; DROP TABLE tiers;
             DROP TABLE pointage_element; DROP TABLE pointage; DROP TABLE releve_ligne;
             DROP TABLE releve; DROP TABLE lettrage_ligne; DROP TABLE lettrage; DROP TABLE ventilation_smt; DROP TABLE piece_jointe; DROP TABLE modele_ligne; DROP TABLE modele_ecriture;
             PRAGMA user_version = 2;",
        )
        .unwrap();
    crate::base::migrer(&mut e.dossier.conn).unwrap();
    assert_eq!(e.verifier(), 2);
    let client = e.client.clone();
    let ids = [
        ligne_de(&e, &facture, &client),
        ligne_de(&e, &paiement, &client),
    ];
    e.dossier.lettrer(&e.admin, &client, &ids).unwrap();
}

/// Une correction défait aussi le pointage, et des lignes de banque seules
/// restent en suspens ; un relevé importé ne reçoit plus de ligne.
#[test]
fn correction_pointee_banque_seule_et_releve_scelle() {
    let mut e = Essai::neuf();
    let banque = e.banque.clone();
    let paiement = regler(&mut e, "F-1", 1_000);
    let releve = Releve {
        ouverture: Montant::ZERO,
        cloture: Montant::new(1_000),
        lignes: [1_000, 50, -50]
            .map(|m| LigneReleve {
                date: jour(3, 5),
                libelle: "Virement".into(),
                reference: String::new(),
                montant: Montant::new(m),
            })
            .into(),
    };
    let id = e
        .dossier
        .importer_releve(&e.admin, &banque, "r.csv", b"r", &releve)
        .unwrap();
    let element = |ordre| IdElement::Banque { releve: id, ordre };
    assert!(
        e.dossier
            .pointer(&e.admin, &banque, &[element(2), element(3)])
            .is_err()
    );
    let livres = IdElement::Livres(ligne_de(&e, &paiement, &banque));
    let pointage = e
        .dossier
        .pointer(&e.admin, &banque, &[livres, element(1)])
        .unwrap();
    let sql = format!("INSERT INTO releve_ligne VALUES ({id}, 9, '2027-03-05', 'x', '', 1)");
    assert!(e.dossier.conn.execute(&sql, []).is_err());
    let cible = RefEcriture {
        exercice: paiement.donnees().exercice.clone(),
        journal: paiement.donnees().journal.clone(),
        numero: paiement.numero(),
    };
    e.dossier
        .corriger(&e.admin, &cible, jour(3, 6), "C-1", "Erreur", "saisie")
        .unwrap();
    assert!(e.dossier.depointer(&e.admin, pointage).is_err());
}

#[test]
fn un_compte_a_releve_ne_se_subdivise_ni_ne_se_supprime() {
    let mut e = Essai::neuf();
    let banque = compte(&format!("{}01", e.banque.as_str()));
    e.dossier
        .ajouter_compte(&e.admin, &banque, "Banque d'essai à Bobo-Dioulasso")
        .unwrap();
    let releve = Releve {
        ouverture: Montant::new(0),
        cloture: Montant::new(100),
        lignes: vec![LigneReleve {
            date: jour(3, 6),
            libelle: "Dépôt n° 1".into(),
            reference: String::new(),
            montant: Montant::new(100),
        }],
    };
    let id = e
        .dossier
        .importer_releve(&e.admin, &banque, "r.csv", b"r", &releve)
        .unwrap();
    let sous = compte(&format!("{}1", banque.as_str()));
    let refus = e.dossier.ajouter_compte(&e.admin, &sous, "Refusé");
    assert!(refus.unwrap_err().to_string().contains("relevé de banque"));
    // Même annulé, le relevé garde son compte.
    e.dossier.annuler_releve(&e.admin, id).unwrap();
    let refus = e.dossier.supprimer_compte(&e.admin, &banque);
    assert!(refus.unwrap_err().to_string().contains("relevé de banque"));
}
