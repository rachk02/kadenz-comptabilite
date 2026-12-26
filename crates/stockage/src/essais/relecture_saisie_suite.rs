//! Essais de la relecture contradictoire de la suite de la saisie.
use super::*;
use crate::nom_de_piece;

fn brouillon(e: &mut Essai, piece: &str, montant: i64) -> i64 {
    let saisie = e.saisie(piece, montant);
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &saisie)
        .unwrap()
}

/// Une pièce validée avec sa pièce jointe.
fn validee() -> Essai {
    let mut e = Essai::neuf();
    let b = brouillon(&mut e, "F-1", 1_000);
    e.dossier
        .joindre_piece(&e.admin, b, "f.pdf", b"facture")
        .unwrap();
    e.dossier
        .valider_brouillons(&e.admin, &[b], &Suivi::default())
        .unwrap();
    e
}

/// Sabote comme l'essai en place : déclencheurs retirés puis remis.
fn saboter(e: &Essai, requete: &str) {
    let brute = e.brute();
    let declencheurs: Vec<(String, String)> = brute
        .prepare(
            "SELECT name, sql FROM sqlite_master WHERE type='trigger' AND tbl_name='piece_jointe'",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (nom, _) in &declencheurs {
        brute.execute_batch(&format!("DROP TRIGGER {nom}")).unwrap();
    }
    brute.execute(requete, []).unwrap();
    for (_, sql) in &declencheurs {
        brute.execute_batch(sql).unwrap();
    }
}

#[test]
fn recherche_d_un_montant_ne_rend_que_ce_montant() {
    let mut e = Essai::neuf();
    brouillon(&mut e, "F-1", 10);
    let n = |t: &str| {
        e.dossier
            .brouillons_cherches(&e.admin, t, 0, 50)
            .unwrap()
            .total
    };
    let comptes = format!("{} {}", e.client.as_str(), e.vente.as_str());
    let trouves: Vec<(&str, usize)> = ["2 027", "20 000", "5 000", "3 000"]
        .into_iter()
        .map(|t| (t, n(t)))
        .filter(|(_, n)| *n > 0)
        .collect();
    assert!(
        trouves.is_empty(),
        "brouillard de 10 F (comptes {comptes}) rendu pour les montants {trouves:?}"
    );
}

#[test]
fn recherche_date_courte_et_accents_decomposes() {
    let mut e = Essai::neuf();
    brouillon(&mut e, "F-1", 10);
    let n = |t: &str| {
        e.dossier
            .brouillons_cherches(&e.admin, t, 0, 50)
            .unwrap()
            .total
    };
    assert_eq!((n("5/3/2027"), n("e\u{301}cole")), (1, 1));
}

#[test]
fn le_verificateur_voit_une_piece_renommee() {
    for requete in [
        "UPDATE piece_jointe SET nom = 'autre.pdf'",
        "UPDATE piece_jointe SET ajoutee_par = 'x', ajoutee_le = 'x'",
    ] {
        let e = validee();
        saboter(&e, requete);
        assert!(
            e.dossier.verifier(&e.admin, &Suivi::default()).is_err(),
            "non vu : {requete}"
        );
    }
}

const GLISSER: [&str; 2] = [
    "INSERT INTO piece_jointe (id, brouillon, nom, empreinte, taille, ajoutee_le, ajoutee_par, contenu)
     VALUES (50, 999, 'apres.pdf', x'0000000000000000000000000000000000000000000000000000000000000000', 1, 'x', 'x', x'00')",
    "UPDATE piece_jointe SET brouillon = NULL, ecriture = 1 WHERE id = 50",
];

#[test]
fn aucune_piece_ne_s_ajoute_apres_coup_declencheurs_en_place() {
    let e = validee();
    let brute = e.brute();
    brute.execute(GLISSER[0], []).unwrap();
    assert!(
        brute.execute(GLISSER[1], []).is_err(),
        "pièce ajoutée à l'écriture validée, déclencheurs en place"
    );
}

/// Restaurer une sauvegarde dont une pièce validée a été altérée.
#[test]
fn la_restauration_refuse_une_piece_alteree() {
    let mut e = validee();
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    saboter(&e, "UPDATE piece_jointe SET contenu = zeroblob(taille)");
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let identifiant = e.dossier.identifiant().to_owned();
    e.dossier.fermer().unwrap();
    let r = e.depot.restaurer(
        &copie,
        MDP_SAUVEGARDE,
        Some(&identifiant),
        &Suivi::default(),
    );
    assert!(r.is_err(), "restaurée sans rien dire");
}

#[test]
fn la_verification_reste_rapide_avec_des_pieces_et_un_long_audit() {
    let mut e = Essai::neuf();
    for i in 0..100 {
        let b = brouillon(&mut e, &format!("F-{i}"), 1_000);
        for _ in 0..10 {
            e.dossier.joindre_piece(&e.admin, b, "f.pdf", b"x").unwrap();
        }
        e.dossier
            .valider_brouillons(&e.admin, &[b], &Suivi::default())
            .unwrap();
    }
    let tx = e.dossier.conn.unchecked_transaction().unwrap();
    for _ in 0..50_000 {
        crate::audit::journaliser(&tx, "aïcha", ("essai", "1", "essai"), None, None).unwrap();
    }
    tx.commit().unwrap();
    let depart = Instant::now();
    e.verifier();
    let duree = depart.elapsed();
    assert!(duree.as_secs() < 10, "vérification en {duree:?}");
}

#[test]
fn migration_directe_du_schema_4_et_pertes_annoncees() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let identifiant = e.dossier.identifiant().to_owned();
    e.dossier
        .conn
        .execute_batch(
            "DROP TABLE ventilation_smt; DROP TABLE piece_jointe; DROP TABLE modele_ligne; DROP TABLE modele_ecriture;
             PRAGMA user_version = 4;",
        )
        .unwrap();
    e.dossier.fermer().unwrap();
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert!(d.modeles(&admin).unwrap().is_empty());
    assert_eq!(d.verifier(&admin, &Suivi::default()).unwrap().rang, 1);
}

#[test]
fn annuler_un_lot_ne_deplace_aucune_piece() {
    let mut e = Essai::neuf();
    let ids: Vec<i64> = (0..3)
        .map(|i| {
            let b = brouillon(&mut e, &format!("F-{i}"), 10);
            e.dossier.joindre_piece(&e.admin, b, "f.pdf", b"x").unwrap();
            b
        })
        .collect();
    let arret = AtomicBool::new(false);
    let armer = |fait: u64, _| arret.store(fait >= 1, Ordering::Relaxed);
    let suivi = Suivi {
        arret: Some(&arret),
        avancement: Some(&armer),
    };
    assert!(
        e.dossier
            .valider_brouillons(&e.admin, &ids, &suivi)
            .is_err()
    );
    for &b in &ids {
        assert_eq!(e.dossier.pieces_du_brouillon(&e.admin, b).unwrap().len(), 1);
    }
    assert_eq!(e.verifier(), 0);
}

#[test]
fn noms_malveillants() {
    for nom in [
        "NUL.pdf",
        "CON.pdf",
        "a\u{202e}fdp.pdf",
        "x.exe:f.pdf",
        "..\\..\\x.pdf",
        "virus.exe .pdf",
        "virus.pdf.exe",
        "a.pdf. . ",
    ] {
        println!("{nom:?} -> {:?}", nom_de_piece(nom));
    }
    let e = Essai::neuf();
    for nom in ["NUL.pdf", "CON.pdf", "COM1.pdf"] {
        let n = nom_de_piece(nom).unwrap();
        let chemin = e.racine.0.join(&n);
        fs::write(&chemin, b"contenu").unwrap();
        assert_eq!(fs::read(&chemin).unwrap(), b"contenu", "{nom}");
    }
}

#[test]
#[ignore = "enfant de la coupure"]
fn enfant_coupure_pieces() {
    let (Ok(racine), Ok(identifiant)) = (
        std::env::var("COMPTA_RACINE"),
        std::env::var("COMPTA_DOSSIER"),
    ) else {
        return;
    };
    let mut d = Depot::new(racine).ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    let ids: Vec<i64> = d
        .brouillons(&admin, 0, 100)
        .unwrap()
        .lignes
        .iter()
        .map(|l| l.0)
        .collect();
    let armer = |fait: u64, _| ARMEE.store(fait >= 2, Ordering::Relaxed);
    let suivi = Suivi {
        arret: None,
        avancement: Some(&armer),
    };
    d.valider_brouillons(&admin, &ids, &suivi).unwrap();
}

#[test]
fn une_coupure_ne_separe_pas_la_piece_de_son_ecriture() {
    for (etape, valides) in [
        ("apres_entete", 0i64),
        ("avant_commit", 0),
        ("apres_commit", 4),
    ] {
        let mut e = Essai::neuf();
        for i in 0..4 {
            let b = brouillon(&mut e, &format!("F-{i}"), 10);
            e.dossier.joindre_piece(&e.admin, b, "f.pdf", b"x").unwrap();
        }
        let Essai {
            dossier,
            depot,
            racine,
            ..
        } = e;
        let identifiant = dossier.identifiant().to_owned();
        dossier.fermer().unwrap();
        let sortie = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "essais::relecture_saisie_suite::enfant_coupure_pieces",
                "--exact",
                "--ignored",
            ])
            .env("COMPTA_COUPURE", etape)
            .env("COMPTA_RACINE", &racine.0)
            .env("COMPTA_DOSSIER", &identifiant)
            .output()
            .unwrap();
        assert!(!sortie.status.success(), "{etape} : pas de coupure");
        let mut d = depot.ouvrir(&identifiant).unwrap();
        let admin = d.connecter("aïcha", MDP).unwrap();
        let compter = |sql: &str| -> i64 { d.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let lu = (
            compter("SELECT count(*) FROM piece_jointe WHERE ecriture IS NOT NULL"),
            compter(
                "SELECT count(*) FROM piece_jointe WHERE brouillon IN (SELECT id FROM brouillon)",
            ),
        );
        assert_eq!(lu, (valides, 4 - valides), "{etape}");
        d.verifier(&admin, &Suivi::default()).unwrap();
    }
}

#[test]
fn les_droits_sur_pieces_et_modeles() {
    let mut e = Essai::neuf();
    let b = brouillon(&mut e, "F-1", 10);
    let piece = e.dossier.joindre_piece(&e.admin, b, "f.pdf", b"x").unwrap();
    let mut comptes = Vec::new();
    for (nom, role) in [("lecteur", Role::Consultation), ("saisie", Role::Saisie)] {
        e.dossier
            .creer_utilisateur(
                &e.admin,
                &NouvelUtilisateur {
                    nom_complet: nom.into(),
                    identifiant: nom.into(),
                    mot_de_passe: MDP.into(),
                    role,
                },
            )
            .unwrap();
        comptes.push(e.dossier.connecter(nom, MDP).unwrap());
    }
    let modele = crate::Modele {
        id: 0,
        nom: "Loyer".into(),
        journal: "VT".into(),
        libelle: "Loyer".into(),
        origine: "saisie".into(),
        lignes: e.saisie("x", 10).lignes,
    };
    let id = e.dossier.creer_modele(&e.admin, &modele).unwrap();
    let lecteur = &comptes[0];
    assert!(e.dossier.joindre_piece(lecteur, b, "g.pdf", b"x").is_err());
    assert!(e.dossier.retirer_piece(lecteur, piece).is_err());
    assert!(e.dossier.creer_modele(lecteur, &modele).is_err());
    assert!(e.dossier.renommer_modele(lecteur, id, "Autre").is_err());
    assert!(e.dossier.supprimer_modele(lecteur, id).is_err());
    assert!(
        e.dossier
            .valider_brouillons(&comptes[1], &[b], &Suivi::default())
            .is_err()
    );
}

#[test]
fn un_modele_au_compte_ferme_est_refuse_a_la_validation() {
    let mut e = Essai::neuf();
    let modele = crate::Modele {
        id: 0,
        nom: "Vente".into(),
        journal: "VT".into(),
        libelle: "Vente".into(),
        origine: "saisie".into(),
        lignes: e.saisie("x", 10).lignes,
    };
    e.dossier.creer_modele(&e.admin, &modele).unwrap();
    e.dossier.fermer_compte(&e.admin, &e.vente, true).unwrap();
    let lu = e.dossier.modeles(&e.admin).unwrap().remove(0);
    let mut saisie = e.saisie("F-1", 10);
    saisie.lignes = lu.lignes;
    let b = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &saisie)
        .unwrap();
    e.dossier.joindre_piece(&e.admin, b, "f.pdf", b"x").unwrap();
    let sorts = e
        .dossier
        .valider_brouillons(&e.admin, &[b], &Suivi::default())
        .unwrap();
    assert!(sorts[0].1.is_err());
    assert_eq!(e.dossier.pieces_du_brouillon(&e.admin, b).unwrap().len(), 1);
}

#[test]
fn la_piece_glissee_apres_coup_est_vue_par_le_verificateur() {
    let e = validee();
    let brute = e.brute();
    // SHA-256 de l'unique octet « a ».
    brute
        .execute(
            "INSERT INTO piece_jointe (id, brouillon, nom, empreinte, taille, ajoutee_le, ajoutee_par, contenu)
             VALUES (50, 999, 'apres.pdf', x'ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb', 1, 'x', 'x', x'61')",
            [],
        )
        .unwrap();
    // Déclencheurs en place, le glissement est désormais refusé : forcé ici.
    saboter(&e, GLISSER[1]);
    let erreur = e
        .dossier
        .verifier(&e.admin, &Suivi::default())
        .unwrap_err()
        .to_string();
    assert!(erreur.contains("audit"), "{erreur}");
}
