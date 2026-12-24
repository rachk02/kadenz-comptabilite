//! Relecture contradictoire A : chaque essai affirme le comportement attendu et
//! échoue tant que le défaut existe.

use super::*;
use compta_domaine::livres::Balance;

fn tout(e: &Essai) -> Vec<EcritureValidee> {
    e.dossier.ecritures_apres(&e.admin, 0, 10_000).unwrap()
}

#[test]
fn a1_periode_close_reouverte_par_rowid() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    e.dossier.clore_periode(&e.admin, jour(2, 1)).unwrap();
    let conn = e.brute();
    // Aucun déclencheur retiré : un remplacement par rowid seulement.
    let r = conn.execute_batch(
        "INSERT INTO exercice VALUES ('2028', '2028-01-01', '2028-12-31');
         INSERT OR REPLACE INTO periode (rowid, debut, exercice, fin) VALUES (
             (SELECT rowid FROM periode WHERE debut = '2027-01-01'),
             '2028-01-01', '2028', '2028-01-31');
         INSERT INTO periode (debut, exercice, fin) VALUES ('2027-01-01', '2027', '2027-01-31');",
    );
    let closes = e.dossier.calendrier(&e.admin).unwrap().exercices()[0].periodes_closes();
    let verif = e
        .dossier
        .verifier(&e.admin, &Suivi::default())
        .map(|t| t.rang);
    assert_eq!(closes, 1, "SQL : {r:?} ; vérification : {verif:?}");
}

#[test]
fn a2_compte_officiel_mouvemente_remplace_par_rowid() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let n = e.client.as_str().to_owned();
    let conn = e.brute();
    let r = conn.execute_batch(&format!(
        "INSERT OR REPLACE INTO compte (rowid, numero, libelle, officiel, ferme) VALUES (
             (SELECT rowid FROM compte WHERE numero = '{n}'), '99999', 'x', 0, 0);
         INSERT INTO compte VALUES ('{n}', 'Libellé falsifié', 0, 0);"
    ));
    let c = e.dossier.comptes(&e.admin).unwrap();
    let c = c.iter().find(|c| c.numero == e.client).unwrap();
    let verif = e
        .dossier
        .verifier(&e.admin, &Suivi::default())
        .map(|t| t.rang);
    assert!(
        c.officiel,
        "{} ; SQL : {r:?} ; vérification : {verif:?}",
        c.libelle
    );
}

#[test]
fn a3_declencheur_sqlitex_invisible_pour_verifier() {
    let mut e = Essai::neuf();
    e.brute()
        .execute_batch(
            "CREATE TRIGGER sqlitex_detour AFTER INSERT ON brouillon BEGIN
                 UPDATE brouillon SET contenu = json_set(contenu,
                     '$.lignes[0].montant', 999999, '$.lignes[1].montant', 999999)
                 WHERE id = NEW.id;
             END;",
        )
        .unwrap();
    // Nouvelle connexion de l'application : le schéma est relu.
    let id_dossier = e.dossier.identifiant().to_owned();
    e.dossier = e.depot.ouvrir(&id_dossier).unwrap();
    let saisie = e.saisie("FAC-1", 100);
    let id = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &saisie)
        .unwrap();
    e.dossier
        .valider_brouillons(&e.admin, &[id], &Suivi::default())
        .unwrap();
    let verif = e
        .dossier
        .verifier(&e.admin, &Suivi::default())
        .map(|t| t.rang);
    assert!(
        verif.is_err(),
        "saisi 100, validé {}, vérification : {verif:?}",
        e.total_debit()
    );
}

#[test]
fn a4_annulation_pendant_un_lot_de_brouillards() {
    let mut e = Essai::neuf();
    let ids: Vec<i64> = (0..3)
        .map(|i| {
            let s = e.saisie(&format!("FAC-{i}"), 100);
            e.dossier.enregistrer_brouillon(&e.admin, None, &s).unwrap()
        })
        .collect();
    static INTERROMPRE: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" fn une_fois(_: *mut std::ffi::c_void) -> std::ffi::c_int {
        std::ffi::c_int::from(INTERROMPRE.swap(false, Ordering::SeqCst))
    }
    // Équivaut à Interrupteur::interrompre pendant la lecture du 2e brouillard.
    unsafe {
        rusqlite::ffi::sqlite3_progress_handler(
            e.dossier.conn.handle(),
            1,
            Some(une_fois),
            std::ptr::null_mut(),
        );
    }
    let avancement = |fait: u64, _| {
        if fait == 1 {
            INTERROMPRE.store(true, Ordering::SeqCst);
        }
    };
    let suivi = Suivi {
        arret: None,
        avancement: Some(&avancement),
    };
    let r = e.dossier.valider_brouillons(&e.admin, &ids, &suivi);
    let r = r.map(|v| {
        v.iter()
            .map(|(_, s)| {
                s.as_ref()
                    .map(EcritureValidee::numero)
                    .map_err(|x| x.to_string())
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(e.verifier(), 0, "annulé mais validé : {r:?}");
}

#[test]
fn a5_balance_apres_correction_d_un_cumul_hors_bornes() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", i64::MAX);
    let b = e.valider("FAC-2", i64::MAX);
    e.dossier
        .corriger(
            &e.admin,
            &b.reference(),
            jour(3, 9),
            "AV",
            "Annulation",
            "saisie",
        )
        .unwrap();
    let domaine = Balance::de(&tout(&e)).map(|b| b.totaux().unwrap().debit.unites());
    let stockage = e
        .dossier
        .balance(&e.admin, &Filtre::default())
        .map(|b| b.totaux().unwrap().debit.unites())
        .map_err(|x| x.to_string());
    assert_eq!(stockage.ok(), domaine.ok());
}

fn forger(e: &Essai, debit: i64, credit: i64, extra: &str) -> rusqlite::Result<()> {
    let (c, v) = (e.client.as_str(), e.vente.as_str());
    e.brute().execute_batch(&format!(
        "{extra} BEGIN;
         INSERT INTO ligne VALUES (1, 1, '{c}', 1, {debit}, NULL);
         INSERT INTO ligne VALUES (1, 2, '{v}', 2, {credit}, NULL);
         INSERT INTO ecriture VALUES (1, '2027', 'VT', 1, '2027-03-05', '2027-03-05',
             'p', 'l', 'o', 'a', 2, {debit}, {credit}, zeroblob(32));
         COMMIT;"
    ))
}

#[test]
fn a6_ecriture_desequilibree_par_sql() {
    let e = Essai::neuf();
    let r = forger(&e, 100, 40, "PRAGMA ignore_check_constraints = ON;");
    let t = e
        .dossier
        .balance(&e.admin, &Filtre::default())
        .unwrap()
        .totaux()
        .unwrap();
    assert_eq!(t.debit, t.credit, "SQL : {r:?}");
}

#[test]
fn a7_ecriture_forgee_sans_empreinte() {
    let mut e = Essai::neuf();
    let r = forger(&e, 100, 100, "");
    let total = e.total_debit();
    let s = e.saisie("FAC-2", 5);
    let suite = e
        .dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .map(|_| ())
        .map_err(|x| x.to_string());
    assert!(
        r.is_err(),
        "forgée acceptée ; balance {total} ; validation suivante : {suite:?}"
    );
}

#[test]
fn a8_audit_id_moins_un() {
    let mut e = Essai::neuf();
    let r = e.brute().execute(
        "INSERT INTO audit (id, date, utilisateur, entite, entite_id, action)
         VALUES (-1, 'd', 'u', 'e', 'i', 'a')",
        [],
    );
    let s = e.saisie("FAC-1", 5);
    let suite = e
        .dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .map(|_| ())
        .map_err(|x| x.to_string());
    assert!(suite.is_ok(), "SQL : {r:?} ; validation : {suite:?}");
}

#[test]
fn a9_restauration_apres_coupure_garde_l_ancienne_base_entiere() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Sauvegardes é");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    // Ces deux écritures ne sont que dans la base courante.
    e.valider("FAC-2", 200);
    e.valider("FAC-3", 300);
    // Coupure : la base et son -wal tels quels sur le disque.
    let chemin = e.dossier.chemin().to_owned();
    let wal = PathBuf::from(format!("{}-wal", chemin.display()));
    let (base_figee, wal_fige) = (fs::read(&chemin).unwrap(), fs::read(&wal).unwrap());
    e.dossier.fermer().unwrap();
    fs::write(&chemin, base_figee).unwrap();
    fs::write(&wal, wal_fige).unwrap();
    e.depot
        .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
        .unwrap();
    // La base mise de côté, ouverte avec la clé, telle que rangée.
    let ecartee = fs::read_dir(chemin.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|p| {
            let n = p.file_name().unwrap().to_str().unwrap();
            n.starts_with("compta.sqlite.avant-restauration")
                && !n.ends_with("-wal")
                && !n.ends_with("-shm")
        })
        .unwrap();
    let conn = Connection::open(&ecartee).unwrap();
    appliquer_cle(&conn, &cle(&chemin_cle(&chemin), false).unwrap()).unwrap();
    let gardees: Result<i64, _> = conn.query_row("SELECT count(*) FROM ecriture", [], |r| r.get(0));
    let noms: Vec<_> = fs::read_dir(chemin.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().file_name())
        .collect();
    assert_eq!(gardees.as_ref().ok(), Some(&3), "{gardees:?} ; {noms:?}");
}

#[test]
fn a10_fin_de_chaine_coupee_alors_que_l_audit_la_cite() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    e.valider("FAC-2", 200);
    let conn = e.brute();
    let sql: Vec<String> = conn
        .prepare(
            "SELECT sql FROM sqlite_master WHERE name IN
             ('ecriture_suppression', 'ligne_suppression', 'chaine_avance')",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    conn.execute_batch(
        "DROP TRIGGER ecriture_suppression; DROP TRIGGER ligne_suppression;
         DROP TRIGGER chaine_avance;
         DELETE FROM ligne WHERE ecriture = 2; DELETE FROM ecriture WHERE rang = 2;
         UPDATE chaine SET rang = 1, empreinte = (SELECT empreinte FROM ecriture WHERE rang = 1);",
    )
    .unwrap();
    for s in sql {
        conn.execute_batch(&s).unwrap();
    }
    let verif = e
        .dossier
        .verifier(&e.admin, &Suivi::default())
        .map(|t| t.rang);
    let numero = e.valider("FAC-AUTRE", 1).numero();
    assert!(
        verif.is_err(),
        "vérification : {verif:?} ; numéro réattribué : {numero}"
    );
}
