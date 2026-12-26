use super::*;
use crate::{PIECES_MAX, TAILLE_MAX_PIECE};

/// Contenu reconnaissable, pour le chercher en clair sur le disque.
const CLAIR: &[u8] = "FACTURE-EN-CLAIR « électricité » n°9 €".as_bytes();

fn brouillon(e: &mut Essai, piece: &str) -> i64 {
    let saisie = e.saisie(piece, 1_000);
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &saisie)
        .unwrap()
}

fn contient(chemin: &Path, motif: &[u8]) -> bool {
    fs::read(chemin)
        .unwrap()
        .windows(motif.len())
        .any(|f| f == motif)
}

#[test]
fn les_formats_la_taille_et_le_nombre_sont_bornes() {
    let mut e = Essai::neuf();
    let b = brouillon(&mut e, "F-1");
    let joindre = |e: &mut Essai, nom: &str, contenu: &[u8]| {
        e.dossier.joindre_piece(&e.admin, b, nom, contenu)
    };
    for faux in [
        "virus.exe",
        "script.bat",
        "lien.lnk",
        "sans-extension",
        "a.xlsm",
    ] {
        assert!(joindre(&mut e, faux, CLAIR).is_err(), "{faux}");
    }
    assert!(joindre(&mut e, "vide.pdf", b"").is_err());
    assert!(joindre(&mut e, "gros.pdf", &vec![7; TAILLE_MAX_PIECE + 1]).is_err());
    joindre(&mut e, "juste.pdf", &vec![7; TAILLE_MAX_PIECE]).unwrap();
    joindre(&mut e, r"..\..\Reçu « Œuvre » n°2.PDF", CLAIR).unwrap();
    let lues = e.dossier.pieces_du_brouillon(&e.admin, b).unwrap();
    assert_eq!(lues[1].nom, "Reçu « Œuvre » n°2.pdf");
    assert_eq!(lues[1].taille, CLAIR.len() as u64);
    for _ in 2..PIECES_MAX {
        joindre(&mut e, "autre.png", CLAIR).unwrap();
    }
    assert!(joindre(&mut e, "onzieme.png", CLAIR).is_err());
    assert!(
        e.dossier
            .joindre_piece(&e.admin, 999, "a.pdf", CLAIR)
            .is_err()
    );
    // Retirée, puis le brouillard supprimé : rien ne reste.
    e.dossier.retirer_piece(&e.admin, lues[0].id).unwrap();
    e.dossier.supprimer_brouillon(&e.admin, b).unwrap();
    let restantes: i64 = e
        .dossier
        .conn
        .query_row("SELECT count(*) FROM piece_jointe", [], |r| r.get(0))
        .unwrap();
    assert_eq!(restantes, 0);
    assert_eq!(e.verifier(), 0);
}

#[test]
fn la_validation_fige_la_piece_et_un_refus_la_laisse_au_brouillard() {
    let mut e = Essai::neuf();
    let bonne = brouillon(&mut e, "F-1");
    let mut incomplete = e.saisie("F-2", 500);
    incomplete.lignes.pop();
    let refusee = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &incomplete)
        .unwrap();
    let id = e
        .dossier
        .joindre_piece(&e.admin, bonne, "f1.pdf", CLAIR)
        .unwrap();
    e.dossier
        .joindre_piece(&e.admin, refusee, "f2.pdf", CLAIR)
        .unwrap();
    let sorts = e
        .dossier
        .valider_brouillons(&e.admin, &[bonne, refusee], &Suivi::default())
        .unwrap();
    let ecriture = sorts[0].1.as_ref().unwrap();
    assert!(sorts[1].1.is_err());
    let cible = RefEcriture {
        exercice: ecriture.donnees().exercice.clone(),
        journal: ecriture.donnees().journal.clone(),
        numero: ecriture.numero(),
    };
    let de_l_ecriture = e.dossier.pieces_de_l_ecriture(&e.admin, &cible).unwrap();
    assert_eq!(de_l_ecriture.len(), 1);
    assert_eq!(
        e.dossier.contenu_piece(&e.admin, id).unwrap(),
        ("f1.pdf".to_string(), CLAIR.to_vec())
    );
    assert_eq!(
        e.dossier
            .pieces_du_brouillon(&e.admin, refusee)
            .unwrap()
            .len(),
        1
    );
    assert!(e.dossier.retirer_piece(&e.admin, id).is_err());
    assert_eq!(e.verifier(), 1);

    // Ni le logiciel ni un autre outil ne la touchent par SQL.
    let sql = [
        format!("UPDATE piece_jointe SET nom = 'x.pdf' WHERE id = {id}"),
        format!("UPDATE piece_jointe SET contenu = x'00', taille = 1 WHERE id = {id}"),
        format!("DELETE FROM piece_jointe WHERE id = {id}"),
        format!("INSERT OR REPLACE INTO piece_jointe SELECT * FROM piece_jointe WHERE id = {id}"),
        "INSERT INTO piece_jointe (ecriture, nom, empreinte, taille, ajoutee_le, ajoutee_par,
             contenu) VALUES (1, 'x.pdf', zeroblob(32), 1, 'x', 'x', x'00')"
            .into(),
    ];
    let brute = e.brute();
    for requete in &sql {
        assert!(e.dossier.conn.execute(requete, []).is_err(), "{requete}");
        assert!(brute.execute(requete, []).is_err(), "{requete}");
    }
    assert_eq!(e.verifier(), 1);
}

#[test]
fn une_piece_modifiee_ou_retiree_hors_du_logiciel_se_voit() {
    for sabotage in [
        "UPDATE piece_jointe SET contenu = zeroblob(taille)",
        "DELETE FROM piece_jointe",
    ] {
        let mut e = Essai::neuf();
        let b = brouillon(&mut e, "F-1");
        e.dossier
            .joindre_piece(&e.admin, b, "f.pdf", CLAIR)
            .unwrap();
        e.dossier
            .valider_brouillons(&e.admin, &[b], &Suivi::default())
            .unwrap();
        let brute = e.brute();
        let declencheurs: Vec<(String, String)> = brute
            .prepare(
                "SELECT name, sql FROM sqlite_master
                 WHERE type = 'trigger' AND tbl_name = 'piece_jointe'",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for (nom, _) in &declencheurs {
            brute.execute_batch(&format!("DROP TRIGGER {nom}")).unwrap();
        }
        brute.execute(sabotage, []).unwrap();
        for (_, sql) in &declencheurs {
            brute.execute_batch(sql).unwrap();
        }
        let erreur = e.dossier.verifier(&e.admin, &Suivi::default()).unwrap_err();
        assert!(erreur.to_string().contains("pièce jointe"), "{erreur}");
    }
}

#[test]
fn sauvegarde_et_restauration_rendent_les_pieces_sans_clair_sur_le_disque() {
    let mut e = Essai::neuf();
    let valide = brouillon(&mut e, "F-1");
    let en_cours = brouillon(&mut e, "F-2");
    let gros: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
    let id = e
        .dossier
        .joindre_piece(&e.admin, valide, "f1.pdf", CLAIR)
        .unwrap();
    let autre = e
        .dossier
        .joindre_piece(&e.admin, en_cours, "plan.png", &gros)
        .unwrap();
    e.dossier
        .valider_brouillons(&e.admin, &[valide], &Suivi::default())
        .unwrap();
    let emplacement = e.racine.0.join("Sauvegardes à côté");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let chemin = e.dossier.chemin().to_owned();
    let identifiant = e.dossier.identifiant().to_owned();
    assert!(!contient(&chemin, CLAIR));
    let wal = chemin.with_file_name("compta.sqlite-wal");
    assert!(!wal.exists() || !contient(&wal, CLAIR));
    assert!(!contient(&copie, CLAIR));
    e.dossier.fermer().unwrap();
    // La clé perdue : la sauvegarde suffit, pièces comprises.
    fs::remove_file(chemin_cle(&chemin)).unwrap();
    e.depot
        .restaurer(
            &copie,
            MDP_SAUVEGARDE,
            Some(&identifiant),
            &Suivi::default(),
        )
        .unwrap();
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert_eq!(d.contenu_piece(&admin, id).unwrap().1, CLAIR);
    assert_eq!(d.contenu_piece(&admin, autre).unwrap().1, gros);
    assert_eq!(d.verifier(&admin, &Suivi::default()).unwrap().rang, 1);
}

/// Une sauvegarde faite au schéma 4 se restaure et reçoit les nouvelles tables.
#[test]
fn une_sauvegarde_au_schema_4_se_restaure() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    e.dossier
        .conn
        .execute_batch(
            "DROP TABLE ventilation_smt; DROP TABLE piece_jointe; DROP TABLE modele_ligne; DROP TABLE modele_ecriture;
             PRAGMA user_version = 4;",
        )
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let identifiant = e.dossier.identifiant().to_owned();
    e.dossier.fermer().unwrap();
    e.depot
        .restaurer(
            &copie,
            MDP_SAUVEGARDE,
            Some(&identifiant),
            &Suivi::default(),
        )
        .unwrap();
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert!(d.modeles(&admin).unwrap().is_empty());
    assert_eq!(d.verifier(&admin, &Suivi::default()).unwrap().rang, 1);
}
