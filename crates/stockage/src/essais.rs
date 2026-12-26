//! Essais du stockage, sur des dossiers chiffrés réels et des données fictives.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use chrono::NaiveDate;
use compta_domaine::livres::Balance;
use compta_domaine::{
    Brouillard, CodeExercice, CodeJournal, EcritureValidee, Ligne, Montant, NumeroCompte,
    RefEcriture, Sens,
};
use rusqlite::Connection;

use crate::chiffrement::{appliquer_cle, chemin_cle, cle};
use crate::demonstration::{self, nouveau_dossier};
use crate::{
    Depot, Dossier, Erreur, Filtre, Genre, NouvelUtilisateur, Pertes, Reprise, Resultat, Role,
    Suivi, Utilisateur, chercher_sauvegardes, liste_sauvegardes,
};

const MDP: &str = "mot de passe d'essai é€";
const MDP_SAUVEGARDE: &str = "sauvegarde « à l'abri » n°1";

static ARMEE: AtomicBool = AtomicBool::new(false);

pub(crate) fn coupure_armee() -> bool {
    ARMEE.load(Ordering::Relaxed)
}

thread_local! {
    /// Disque plein simulé : pages permises à la cible d'une copie.
    static PAGES_MAX: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// Date du poste simulée pour le nom d'une sauvegarde.
    static DATE_FAUSSE: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn date_fausse() -> Option<&'static str> {
    DATE_FAUSSE.get()
}

pub(crate) fn limiter(cible: &Connection) {
    let pages = PAGES_MAX.get();
    if pages > 0 {
        cible.pragma_update(None, "max_page_count", pages).unwrap();
    }
}

/// Racine d'essai au chemin accentué, effacée à la fin.
struct Racine(PathBuf);

impl Racine {
    fn neuve() -> Racine {
        static SUITE: AtomicU32 = AtomicU32::new(0);
        let n = SUITE.fetch_add(1, Ordering::Relaxed);
        let chemin = std::env::temp_dir().join(format!(
            "compta essai é à ç œ n° {} {n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&chemin);
        fs::create_dir_all(&chemin).unwrap();
        Racine(chemin)
    }
}

impl Drop for Racine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn jour(m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, j).unwrap()
}

fn compte(n: &str) -> NumeroCompte {
    NumeroCompte::nouveau(n).unwrap()
}

fn journal(code: &str) -> CodeJournal {
    CodeJournal::nouveau(code).unwrap()
}

struct Essai {
    dossier: Dossier,
    admin: Utilisateur,
    depot: Depot,
    racine: Racine,
    /// Comptes de détail du plan : client, vente, banque.
    client: NumeroCompte,
    vente: NumeroCompte,
    banque: NumeroCompte,
}

fn detail(d: &Dossier, a: &Utilisateur, prefixe: &str) -> NumeroCompte {
    d.comptes(a)
        .unwrap()
        .into_iter()
        .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
        .unwrap()
        .numero
}

impl Essai {
    fn neuf() -> Essai {
        let racine = Racine::neuve();
        let depot = Depot::new(&racine.0);
        let mut dossier = depot
            .creer(&nouveau_dossier("aïcha", MDP).unwrap())
            .unwrap();
        let admin = dossier.connecter("aïcha", MDP).unwrap();
        dossier
            .enregistrer_journal(&admin, &journal("VT"), "Ventes")
            .unwrap();
        let client = detail(&dossier, &admin, "411");
        let vente = detail(&dossier, &admin, "701");
        let banque = detail(&dossier, &admin, "521");
        Essai {
            dossier,
            admin,
            depot,
            racine,
            client,
            vente,
            banque,
        }
    }

    fn saisie(&self, piece: &str, montant: i64) -> Brouillard {
        Brouillard {
            journal: "VT".into(),
            date_valeur: Some(jour(3, 5)),
            reference_piece: piece.into(),
            libelle: "Câblage de l'école, « Sœur Élisabeth » n°7 €".into(),
            origine: "saisie".into(),
            auteur: String::new(),
            lignes: vec![
                Ligne::new(self.client.clone(), Sens::Debit, Montant::new(montant)),
                Ligne::new(self.vente.clone(), Sens::Credit, Montant::new(montant)),
            ],
        }
    }

    fn valider(&mut self, piece: &str, montant: i64) -> EcritureValidee {
        let saisie = self.saisie(piece, montant);
        self.dossier
            .valider(&self.admin, &[saisie], &Suivi::default())
            .unwrap()
            .remove(0)
    }

    fn verifier(&self) -> u64 {
        self.dossier
            .verifier(&self.admin, &Suivi::default())
            .unwrap()
            .rang
    }

    /// Connexion directe à la base, avec la clé seule, protections de
    /// connexion coupées.
    fn brute(&self) -> Connection {
        brute(self.dossier.chemin())
    }

    fn total_debit(&self) -> i64 {
        self.dossier
            .balance(&self.admin, &Filtre::default())
            .unwrap()
            .totaux()
            .unwrap()
            .debit
            .unites()
    }
}

fn brute(chemin: &Path) -> Connection {
    let conn = Connection::open(chemin).unwrap();
    appliquer_cle(&conn, &cle(&chemin_cle(chemin), false).unwrap()).unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn.pragma_update(None, "recursive_triggers", "OFF")
        .unwrap();
    conn
}

#[test]
fn base_chiffree_et_plusieurs_dossiers() {
    let e = Essai::neuf();
    let octets = fs::read(e.dossier.chemin()).unwrap();
    assert!(!octets.starts_with(b"SQLite format 3"));
    assert!(!octets.windows(8).any(|f| f == b"Voltania"));

    let autre = e
        .depot
        .creer(&nouveau_dossier("aïcha", MDP).unwrap())
        .unwrap();
    assert_ne!(autre.identifiant(), e.dossier.identifiant());
    let dossiers = e.depot.dossiers().unwrap();
    assert_eq!(dossiers.len(), 2);
    for d in dossiers {
        assert_eq!(d.raison_sociale.unwrap(), demonstration::RAISON_SOCIALE);
    }
    assert!(e.depot.ouvrir("..\\..\\ailleurs").is_err());

    let mut ferme = e.depot.ouvrir(autre.identifiant()).unwrap();
    assert!(matches!(
        ferme.connecter("aïcha", "mauvais mot de passe"),
        Err(Erreur::ConnexionRefusee)
    ));
}

#[test]
fn validation_numeros_et_audit() {
    let mut e = Essai::neuf();
    let a = e.valider("FAC-é1", 1_000);
    let b = e.valider("FAC-é2", 2_500);
    assert_eq!((a.numero(), a.rang(), b.numero(), b.rang()), (1, 1, 2, 2));
    assert_eq!(b.donnees().auteur, "aïcha");
    assert_eq!(e.verifier(), 2);
    let relue = e.dossier.ecriture(&e.admin, &b.reference()).unwrap();
    assert_eq!(relue, Some(b));
    let audit = e.dossier.audit(&e.admin, 0, 100).unwrap();
    assert!(audit.iter().any(|x| x.action == "validation"));

    // Refus : rien n'est consommé.
    let mut fausse = e.saisie("FAC-3", 10);
    fausse.lignes[1].montant = Montant::new(9);
    let lot = [e.saisie("FAC-3", 10), fausse];
    assert!(
        e.dossier
            .valider(&e.admin, &lot, &Suivi::default())
            .is_err()
    );
    assert_eq!(e.verifier(), 2);
    assert_eq!(e.valider("FAC-3", 10).numero(), 3);
}

#[test]
fn comptes_verifies_avant_imputation() {
    let mut e = Essai::neuf();
    let refuser = |e: &mut Essai, numero: &str, mot: &str| {
        let mut saisie = e.saisie("FAC", 100);
        saisie.lignes[0].compte = compte(numero);
        let refus = e
            .dossier
            .valider(&e.admin, &[saisie], &Suivi::default())
            .unwrap_err()
            .to_string();
        assert!(refus.contains(mot), "{refus}");
    };
    refuser(&mut e, "99999999", "absent");
    refuser(&mut e, "41", "subdivisions");
    let ferme = e.banque.clone();
    e.dossier.fermer_compte(&e.admin, &ferme, true).unwrap();
    refuser(&mut e, ferme.as_str(), "fermé");

    // Subdivision : sous un compte sans mouvement seulement.
    let sous = compte(&format!("{}01", e.client.as_str()));
    e.dossier
        .ajouter_compte(&e.admin, &sous, "Clients d'essai à Bobo-Dioulasso")
        .unwrap();
    let client = e.client.clone();
    refuser(&mut e, client.as_str(), "subdivisions");
    e.dossier.supprimer_compte(&e.admin, &sous).unwrap();
    e.valider("FAC-1", 100);
    let refus = e.dossier.ajouter_compte(&e.admin, &sous, "Trop tard");
    assert!(
        refus
            .unwrap_err()
            .to_string()
            .contains("ne se subdivise plus")
    );
    let officiel = e.client.clone();
    assert!(e.dossier.supprimer_compte(&e.admin, &officiel).is_err());
}

#[test]
fn correction_en_negatif_meme_compte_ferme() {
    let mut e = Essai::neuf();
    let vente = e.valider("FAC-1", 700);
    let compte_vente = e.vente.clone();
    e.dossier
        .fermer_compte(&e.admin, &compte_vente, true)
        .unwrap();
    let cible = vente.reference();
    let corriger = |e: &mut Essai, cible: &RefEcriture| {
        e.dossier
            .corriger(&e.admin, cible, jour(3, 9), "AV-1", "Annulation", "saisie")
    };
    let correction = corriger(&mut e, &cible).unwrap();
    assert!(correction.est_correction());
    assert_eq!(e.total_debit(), 0);
    assert!(corriger(&mut e, &cible).is_err());
    assert!(corriger(&mut e, &correction.reference()).is_err());
    assert_eq!(e.verifier(), 2);
}

#[test]
fn brouillons_par_lot_un_refus_n_arrete_pas_les_autres() {
    let mut e = Essai::neuf();
    let mut incomplet = e.saisie("FAC-2", 5);
    incomplet.lignes.pop();
    let saisies = [e.saisie("FAC-1", 5), incomplet, e.saisie("FAC-3", 5)];
    let ids: Vec<i64> = saisies
        .iter()
        .map(|b| e.dossier.enregistrer_brouillon(&e.admin, None, b).unwrap())
        .collect();

    // Annulé au deuxième : rien n'est validé, rien n'est retiré.
    let arret = AtomicBool::new(false);
    let avancement = |fait: u64, _| {
        if fait == 1 {
            arret.store(true, Ordering::Relaxed);
        }
    };
    let suivi = Suivi {
        arret: Some(&arret),
        avancement: Some(&avancement),
    };
    assert!(matches!(
        e.dossier.valider_brouillons(&e.admin, &ids, &suivi),
        Err(Erreur::Annule)
    ));
    assert_eq!(e.verifier(), 0);
    assert_eq!(e.dossier.brouillons(&e.admin, 0, 10).unwrap().total, 3);

    let sorts = e
        .dossier
        .valider_brouillons(&e.admin, &ids, &Suivi::default())
        .unwrap();
    let numeros: Vec<_> = sorts
        .iter()
        .map(|(_, s)| s.as_ref().ok().map(EcritureValidee::numero))
        .collect();
    assert_eq!(numeros, [Some(1), None, Some(2)]);
    let restants = e.dossier.brouillons(&e.admin, 0, 10).unwrap();
    assert_eq!((restants.total, restants.lignes[0].0), (1, ids[1]));
}

#[test]
fn periodes_closes() {
    let mut e = Essai::neuf();
    let trop_tot = e.dossier.clore_periode(&e.admin, jour(1, 31));
    assert!(trop_tot.unwrap_err().to_string().contains("pas terminée"));
    let janvier = e.dossier.clore_periode(&e.admin, jour(2, 1)).unwrap();
    assert_eq!(janvier.fin, jour(1, 31));
    let calendrier = e.dossier.calendrier(&e.admin).unwrap();
    assert_eq!(calendrier.exercices()[0].periodes_closes(), 1);

    let mut tardive = e.saisie("FAC-J", 40);
    tardive.date_valeur = Some(jour(1, 12));
    let v = e
        .dossier
        .valider(&e.admin, &[tardive], &Suivi::default())
        .unwrap()
        .remove(0);
    assert_eq!(v.donnees().date_enregistrement, jour(2, 1));
    assert_eq!(v.donnees().date_valeur, jour(1, 12));
    assert_eq!(e.verifier(), 1);
}

#[test]
fn le_sql_direct_ne_contourne_rien() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    e.dossier.clore_periode(&e.admin, jour(2, 1)).unwrap();
    let conn = e.brute();
    // Qui connaît la fonction du service passe ce premier barrage : les autres
    // protections doivent tenir seules.
    conn.create_scalar_function(
        "compta_service",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        |_| Ok(1),
    )
    .unwrap();
    let client = e.client.as_str().to_owned();
    let essais = [
        "UPDATE ecriture SET libelle = 'x'".into(),
        "DELETE FROM ecriture".into(),
        "INSERT OR REPLACE INTO ecriture SELECT rang, exercice, journal, numero, date_valeur, \
         date_enregistrement, reference_piece, 'x', origine, auteur, nombre_lignes, total_debit, \
         total_credit, empreinte FROM ecriture"
            .into(),
        "UPDATE OR REPLACE ecriture SET numero = 9".into(),
        "UPDATE ligne SET montant = 5".into(),
        "UPDATE OR REPLACE ligne SET ordre = 1".into(),
        "DELETE FROM ligne".into(),
        "INSERT OR REPLACE INTO ligne SELECT ecriture, ordre, compte, sens, 5, corrige_numero \
         FROM ligne"
            .into(),
        format!("INSERT INTO ligne VALUES (1, 3, '{client}', 1, 5, NULL)"),
        format!(
            "BEGIN; INSERT INTO ligne VALUES (2, 1, '{client}', 1, 5, NULL); \
                 INSERT INTO ecriture VALUES (2, '2027', 'VT', 2, '2027-03-05', '2027-03-05', \
                 'p', 'l', 'o', 'a', 2, 5, 5, zeroblob(32))"
        ),
        "UPDATE chaine SET rang = 0".into(),
        "DELETE FROM chaine".into(),
        "INSERT OR REPLACE INTO chaine VALUES (1, 0, zeroblob(32))".into(),
        "UPDATE periode SET close_le = NULL, close_par = NULL".into(),
        "UPDATE periode SET fin = '2027-01-15' WHERE debut = '2027-01-01'".into(),
        "DELETE FROM periode".into(),
        "INSERT OR REPLACE INTO periode (debut, exercice, fin) \
         VALUES ('2027-01-01', '2027', '2027-01-31')"
            .into(),
        "UPDATE periode SET close_le = '2028-01-01T00:00:00', close_par = 'x' \
         WHERE debut = '2027-05-01'"
            .into(),
        // Seconde période ouverte par-dessus le mois clos, ou à cheval.
        "INSERT INTO periode (debut, exercice, fin) VALUES ('2027-01-02', '2027', '2027-01-31')"
            .into(),
        "INSERT INTO periode (debut, exercice, fin) VALUES ('2028-01-01', '2027', '2028-01-31')"
            .into(),
        "INSERT INTO exercice VALUES ('bis', '2027-01-01', '2027-12-31')".into(),
        "UPDATE exercice SET fin = '2028-12-31'".into(),
        "DELETE FROM exercice".into(),
        "INSERT OR REPLACE INTO exercice VALUES ('2027', '2027-06-01', '2027-12-31')".into(),
        "UPDATE audit SET action = 'x'".into(),
        "DELETE FROM audit".into(),
        "INSERT OR REPLACE INTO audit SELECT id, date, utilisateur, entite, entite_id, 'x', \
         avant, apres FROM audit"
            .into(),
        format!("DELETE FROM compte WHERE numero = '{client}'"),
        format!("UPDATE compte SET libelle = 'x' WHERE numero = '{client}'"),
        "INSERT OR REPLACE INTO compte VALUES ('41', 'x', 0, 0)".into(),
        "DELETE FROM journal".into(),
        "UPDATE journal SET code = 'XX'".into(),
        "INSERT OR REPLACE INTO journal VALUES ('VT', 'x')".into(),
        "DELETE FROM dossier".into(),
        "UPDATE dossier SET monnaie_code = 'EUR'".into(),
    ];
    for sql in &essais {
        let refus = conn
            .execute_batch(sql)
            .expect_err(&format!("accepté : {sql}"));
        // Refusé par une protection, pas par une faute dans l'instruction.
        let rusqlite::Error::SqliteFailure(cause, _) = &refus else {
            panic!("{sql} : {refus}");
        };
        assert!(
            [
                rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER,
                rusqlite::ffi::SQLITE_CONSTRAINT_CHECK,
            ]
            .contains(&cause.extended_code),
            "{sql} : {refus}"
        );
        let _ = conn.execute_batch("ROLLBACK");
    }
    assert_eq!(e.verifier(), 1);
    assert_eq!(e.total_debit(), 100);

    // Protections de connexion coupées, des lignes sans en-tête s'écrivent :
    // elles ne comptent dans aucun solde et la vérification les voit.
    conn.execute("INSERT INTO ligne VALUES (9, 1, ?1, 1, 5, NULL)", [&client])
        .unwrap();
    assert_eq!(e.total_debit(), 100);
    assert!(e.dossier.verifier(&e.admin, &Suivi::default()).is_err());
}

#[test]
fn les_falsifications_sont_vues() {
    // Déclencheur retiré puis contenu modifié.
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    e.valider("FAC-2", 200);
    let sql: String = e
        .brute()
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'ecriture_modification'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let conn = e.brute();
    conn.execute_batch("DROP TRIGGER ecriture_modification")
        .unwrap();
    let refus = e.dossier.verifier(&e.admin, &Suivi::default()).unwrap_err();
    assert!(
        refus.to_string().contains("ecriture_modification"),
        "{refus}"
    );
    conn.execute("UPDATE ecriture SET libelle = 'Autre' WHERE rang = 1", [])
        .unwrap();
    conn.execute_batch(&sql).unwrap();
    let refus = e.dossier.verifier(&e.admin, &Suivi::default()).unwrap_err();
    assert!(refus.to_string().contains("rang 1"), "{refus}");

    // Fin de chaîne coupée : la tête conservée la révèle.
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    e.valider("FAC-2", 200);
    let conn = e.brute();
    let retires: Vec<String> = conn
        .prepare(
            "SELECT sql FROM sqlite_master
             WHERE name IN ('ecriture_suppression', 'ligne_suppression') ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    conn.execute_batch(
        "DROP TRIGGER ecriture_suppression; DROP TRIGGER ligne_suppression;
         DELETE FROM ligne WHERE ecriture = 2; DELETE FROM ecriture WHERE rang = 2;",
    )
    .unwrap();
    for sql in retires {
        conn.execute_batch(&sql).unwrap();
    }
    let refus = e.dossier.verifier(&e.admin, &Suivi::default()).unwrap_err();
    assert!(refus.to_string().contains("tête"), "{refus}");
}

#[test]
fn le_droit_d_exporter_se_relit_en_base() {
    let mut e = Essai::neuf();
    let creer = |e: &mut Essai, identifiant: &str, role| {
        let nouveau = NouvelUtilisateur {
            nom_complet: "Compte d'essai".into(),
            identifiant: identifiant.into(),
            mot_de_passe: MDP.into(),
            role,
        };
        e.dossier.creer_utilisateur(&e.admin, &nouveau).unwrap();
        e.dossier.connecter(identifiant, MDP).unwrap()
    };
    let saisie = creer(&mut e, "saisie", Role::Saisie);
    let lecture = creer(&mut e, "lecture", Role::Consultation);
    let comptable = creer(&mut e, "comptable", Role::Comptable);
    let interdit = |r: Result<(), Erreur>| {
        assert!(
            matches!(r, Err(Erreur::Interdit(crate::Droit::Exporter))),
            "{r:?}"
        );
    };

    for u in [&e.admin, &comptable, &lecture] {
        e.dossier.exiger_export(u).unwrap();
    }
    interdit(e.dossier.exiger_export(&saisie));
    interdit(
        e.dossier
            .noter_edition(&saisie, 1, "Balance générale", "PDF"),
    );
    assert_eq!(e.dossier.derniere_edition().unwrap(), 0);

    // Saisie relit les pièces jointes : c'est consulter, pas exporter.
    let s = e.saisie("FAC-1", 10);
    let id = e.dossier.enregistrer_brouillon(&saisie, None, &s).unwrap();
    let piece = e
        .dossier
        .joindre_piece(&saisie, id, "reçu.pdf", b"fictif")
        .unwrap();
    e.dossier.contenu_piece(&saisie, piece).unwrap();

    // Rétrogradé en cours de session : l'ancien compte en mémoire ne suffit plus.
    e.dossier
        .modifier_utilisateur(&e.admin, comptable.id, Role::Saisie, true)
        .unwrap();
    assert_eq!(comptable.role, Role::Comptable);
    interdit(e.dossier.exiger_export(&comptable));
}

#[test]
fn roles_et_droits() {
    let mut e = Essai::neuf();
    let creer = |e: &mut Essai, identifiant: &str, role| {
        let nouveau = NouvelUtilisateur {
            nom_complet: "Compte d'essai".into(),
            identifiant: identifiant.into(),
            mot_de_passe: MDP.into(),
            role,
        };
        e.dossier.creer_utilisateur(&e.admin, &nouveau).unwrap();
        e.dossier.connecter(identifiant, MDP).unwrap()
    };
    let saisie = creer(&mut e, "saisie", Role::Saisie);
    let lecture = creer(&mut e, "lecture", Role::Consultation);
    let comptable = creer(&mut e, "comptable", Role::Comptable);
    let s = e.saisie("FAC-1", 10);
    let interdit = |r: Result<(), Erreur>| assert!(matches!(r, Err(Erreur::Interdit(_))), "{r:?}");

    let id = e.dossier.enregistrer_brouillon(&saisie, None, &s).unwrap();
    interdit(
        e.dossier
            .valider_brouillons(&saisie, &[id], &Suivi::default())
            .map(|_| ()),
    );
    interdit(
        e.dossier
            .enregistrer_brouillon(&lecture, None, &s)
            .map(|_| ()),
    );
    interdit(e.dossier.clore_periode(&saisie, jour(2, 1)).map(|_| ()));
    interdit(
        e.dossier
            .modifier_utilisateur(&comptable, lecture.id, Role::Saisie, true),
    );
    let v = e
        .dossier
        .valider_brouillons(&comptable, &[id], &Suivi::default())
        .unwrap();
    assert_eq!(v[0].1.as_ref().unwrap().donnees().auteur, "comptable");

    // Le rôle se relit en base : un compte désactivé perd tout aussitôt.
    e.dossier
        .modifier_utilisateur(&e.admin, saisie.id, Role::Saisie, false)
        .unwrap();
    interdit(
        e.dossier
            .enregistrer_brouillon(&saisie, None, &s)
            .map(|_| ()),
    );
    assert!(matches!(
        e.dossier
            .modifier_utilisateur(&e.admin, e.admin.id, Role::Comptable, true),
        Err(Erreur::DernierAdmin)
    ));
}

/// Processus enfant des essais de coupure : valide puis s'arrête net.
#[test]
#[ignore = "lancé par une_coupure_ne_laisse_ni_trou_ni_demi_ecriture"]
fn enfant_coupure() {
    let (Ok(racine), Ok(identifiant)) = (
        std::env::var("COMPTA_RACINE"),
        std::env::var("COMPTA_DOSSIER"),
    ) else {
        return;
    };
    let mut dossier = Depot::new(racine).ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("aïcha", MDP).unwrap();
    let gabarit = dossier.ecritures_apres(&admin, 0, 1).unwrap().remove(0);
    let saisies: Vec<Brouillard> = (0..300)
        .map(|i| Brouillard {
            journal: "VT".into(),
            date_valeur: Some(jour(3, 6)),
            reference_piece: format!("COUPE-{i}"),
            libelle: "Écriture coupée".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: gabarit.lignes().to_vec(),
        })
        .collect();
    // Petit cache : des pages partent sur disque avant la confirmation.
    dossier.conn.pragma_update(None, "cache_size", 1).unwrap();
    // La coupure attend la moitié du lot.
    let armer = |fait: u64, _| ARMEE.store(fait >= 150, Ordering::Relaxed);
    let suivi = Suivi {
        arret: None,
        avancement: Some(&armer),
    };
    dossier.valider(&admin, &saisies, &suivi).unwrap();
}

#[test]
fn une_coupure_ne_laisse_ni_trou_ni_demi_ecriture() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let Essai {
        dossier,
        depot,
        racine,
        ..
    } = e;
    let identifiant = dossier.identifiant().to_owned();
    // Fermé : le journal WAL laissé par la coupure est repris à froid.
    dossier.fermer().unwrap();
    let rouvrir = || {
        let mut d = depot.ouvrir(&identifiant).unwrap();
        let admin = d.connecter("aïcha", MDP).unwrap();
        (d, admin)
    };
    for (etape, attendues) in [
        ("avant_lignes", 1),
        ("apres_lignes", 1),
        ("apres_entete", 1),
        ("avant_commit", 1),
        ("apres_commit", 301),
    ] {
        let sortie = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["essais::enfant_coupure", "--exact", "--ignored"])
            .env("COMPTA_COUPURE", etape)
            .env("COMPTA_RACINE", &racine.0)
            .env("COMPTA_DOSSIER", &identifiant)
            .output()
            .unwrap();
        let erreurs = String::from_utf8_lossy(&sortie.stderr);
        assert!(!sortie.status.success(), "{etape} : pas de coupure");
        assert!(!erreurs.contains("panicked"), "{etape} : {erreurs}");
        let (d, admin) = rouvrir();
        let tete = d.verifier(&admin, &Suivi::default()).unwrap();
        assert_eq!(tete.rang, attendues, "{etape}");
        let orphelines: i64 = brute(d.chemin())
            .query_row(
                "SELECT count(*) FROM ligne WHERE ecriture > (SELECT rang FROM chaine)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphelines, 0, "{etape}");
    }
    let (mut d, admin) = rouvrir();
    let gabarit = d.ecritures_apres(&admin, 0, 1).unwrap().remove(0);
    let suivante = Brouillard {
        journal: "VT".into(),
        date_valeur: Some(jour(3, 7)),
        reference_piece: "FAC-APRÈS".into(),
        libelle: "Après la coupure".into(),
        origine: "essai".into(),
        auteur: String::new(),
        lignes: gabarit.lignes().to_vec(),
    };
    let v = d.valider(&admin, &[suivante], &Suivi::default()).unwrap();
    assert_eq!(v[0].numero(), 302);
}

/// Répète `action`, un autre fil interrompant sans relâche, jusqu'à la voir
/// annulée ; toute autre erreur fait échouer l'essai.
fn jusqu_a_interrompre<T>(
    interrupteur: crate::Interrupteur,
    mut action: impl FnMut() -> Result<T, Erreur>,
) {
    let fini = AtomicBool::new(false);
    std::thread::scope(|fils| {
        fils.spawn(|| {
            while !fini.load(Ordering::Relaxed) {
                interrupteur.interrompre();
                std::thread::yield_now();
            }
        });
        let annulee = (0..200).any(|_| match action() {
            Ok(_) => false,
            Err(Erreur::Annule) => true,
            Err(autre) => {
                fini.store(true, Ordering::Relaxed);
                panic!("{autre}");
            }
        });
        fini.store(true, Ordering::Relaxed);
        assert!(annulee, "jamais interrompu");
    });
}

#[test]
fn lecture_et_validation_interrompues() {
    let racine = Racine::neuve();
    let depot = Depot::new(&racine.0);
    let (mut d, admin) =
        demonstration::creer(&depot, "aïcha", MDP, 4_000, &Suivi::default()).unwrap();
    let avant = d.verifier(&admin, &Suivi::default()).unwrap();
    jusqu_a_interrompre(d.interrupteur(), || {
        d.grand_livre(&admin, &Filtre::default(), 0, 10_000)
    });
    let saisies: Vec<Brouillard> = d
        .ecritures_apres(&admin, 0, 200)
        .unwrap()
        .iter()
        .map(|e| Brouillard {
            journal: e.donnees().journal.to_string(),
            date_valeur: Some(jour(12, 30)),
            reference_piece: "INT".into(),
            libelle: "Interrompue".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: e.lignes().to_vec(),
        })
        .collect();
    let mut validees = 0;
    jusqu_a_interrompre(d.interrupteur(), || {
        let r = d.valider(&admin, &saisies, &Suivi::default());
        if r.is_ok() {
            validees += saisies.len() as u64;
        }
        r
    });
    // Rien d'à moitié écrit, et le dossier sert encore.
    let apres = d.verifier(&admin, &Suivi::default()).unwrap();
    assert_eq!(apres.rang, avant.rang + validees);
    d.valider(&admin, &saisies, &Suivi::default()).unwrap();
}

/// Sous Windows, une base ouverte ailleurs ne se renomme pas : la restauration
/// échoue et ne doit pas toucher à la clé en place.
#[cfg(windows)]
#[test]
fn une_restauration_manquee_garde_la_cle() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let chemin = e.dossier.chemin().to_owned();
    e.dossier.fermer().unwrap();
    let ouverte = brute(&chemin);
    // Clé illisible pour ce compte : la restauration en prépare une autre.
    fs::write(chemin_cle(&chemin), b"protegee ailleurs").unwrap();
    let refus = e
        .depot
        .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default());
    assert!(refus.is_err());
    assert_eq!(fs::read(chemin_cle(&chemin)).unwrap(), b"protegee ailleurs");
    drop(ouverte);
}

#[test]
fn brouillard_en_attente_bloque_la_cloture_de_sa_periode() {
    let mut e = Essai::neuf();
    let mut s = e.saisie("FAC-1", 100);
    s.date_valeur = Some(jour(1, 20));
    let janvier = e.dossier.enregistrer_brouillon(&e.admin, None, &s).unwrap();
    s.date_valeur = Some(jour(2, 10));
    e.dossier.enregistrer_brouillon(&e.admin, None, &s).unwrap();
    let refus = e.dossier.clore_periode(&e.admin, jour(3, 1)).unwrap_err();
    assert!(refus.to_string().contains("brouillards"), "{refus}");
    e.dossier.supprimer_brouillon(&e.admin, janvier).unwrap();
    // Celui de février n'empêche pas de clore janvier.
    e.dossier.clore_periode(&e.admin, jour(3, 1)).unwrap();
    assert!(e.dossier.clore_periode(&e.admin, jour(3, 1)).is_err());
}

#[test]
fn reglage_abime_se_repare() {
    let mut e = Essai::neuf();
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    fs::write(e.dossier.chemin().with_file_name("sauvegarde.reglage"), b"").unwrap();
    assert!(e.dossier.reglage_sauvegarde().is_err());
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    assert!(e.dossier.reglage_sauvegarde().is_ok());
}

/// Clé illisible : rien ne se replie, le WAL restant doit suivre la base mise
/// de côté sous son nom.
#[test]
fn wal_mis_de_cote_sous_le_nom_de_la_base() {
    let mut e = Essai::neuf();
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    e.valider("FAC-1", 100);
    let chemin = e.dossier.chemin().to_owned();
    let wal = PathBuf::from(format!("{}-wal", chemin.display()));
    let (base_figee, wal_fige) = (fs::read(&chemin).unwrap(), fs::read(&wal).unwrap());
    e.dossier.fermer().unwrap();
    fs::write(&chemin, base_figee).unwrap();
    fs::write(&wal, wal_fige).unwrap();
    fs::write(chemin_cle(&chemin), b"protegee ailleurs").unwrap();
    e.depot
        .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
        .unwrap();
    let noms: Vec<String> = fs::read_dir(chemin.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        noms.iter()
            .any(|n| n.starts_with("compta.sqlite.avant-restauration") && n.ends_with("-wal")),
        "{noms:?}"
    );
}

#[test]
fn sauvegarde_et_restauration_chaine_intacte() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Sauvegardes à côté");
    let dossier = e
        .dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let identifiant = e.dossier.identifiant().to_owned();
    assert!(dossier.to_str().unwrap().contains(&identifiant));

    // Une annulation ne laisse aucun fichier.
    let arret = AtomicBool::new(true);
    let suivi = Suivi {
        arret: Some(&arret),
        avancement: None,
    };
    assert!(matches!(
        e.dossier.sauvegarder(&e.admin, &suivi),
        Err(Erreur::Annule)
    ));
    assert_eq!(fs::read_dir(&dossier).unwrap().count(), 0);

    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    for _ in 0..12 {
        e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    }
    let liste = liste_sauvegardes(&dossier, &identifiant).unwrap();
    let auto = liste.iter().filter(|s| s.genre == Genre::Automatique);
    assert_eq!((liste.len(), auto.count()), (11, 10));

    // Une autre entreprise au même nom a son propre dossier de sauvegarde.
    let mut autre = e
        .depot
        .creer(&nouveau_dossier("aïcha", MDP).unwrap())
        .unwrap();
    let admin = autre.connecter("aïcha", MDP).unwrap();
    let a_part = autre
        .regler_sauvegarde(&admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    assert_ne!(a_part, dossier);
    let refus = e.depot.restaurer(
        &copie,
        MDP_SAUVEGARDE,
        Some(autre.identifiant()),
        &Suivi::default(),
    );
    assert!(refus.unwrap_err().to_string().contains("autre dossier"));

    e.valider("FAC-2", 200);
    let chemin = e.dossier.chemin().to_owned();
    e.dossier.fermer().unwrap();
    assert!(
        e.depot
            .restaurer(&copie, "mauvais mot de passe", None, &Suivi::default())
            .is_err()
    );
    // Clé en place : elle est gardée.
    let cle_avant = fs::read(chemin_cle(&chemin)).unwrap();
    e.depot
        .restaurer(
            &copie,
            MDP_SAUVEGARDE,
            Some(&identifiant),
            &Suivi::default(),
        )
        .unwrap();
    assert_eq!(fs::read(chemin_cle(&chemin)).unwrap(), cle_avant);
    assert!(e.depot.ouvrir(&identifiant).is_ok());

    // La clé perdue : la sauvegarde suffit.
    fs::remove_file(chemin_cle(&chemin)).unwrap();
    let rendu = e
        .depot
        .restaurer(
            &copie,
            MDP_SAUVEGARDE,
            Some(&identifiant),
            &Suivi::default(),
        )
        .unwrap();
    assert_eq!(rendu, identifiant);
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert_eq!(d.verifier(&admin, &Suivi::default()).unwrap().rang, 1);
    let ecartee = fs::read_dir(chemin.parent().unwrap())
        .unwrap()
        .filter(|f| {
            let nom = f.as_ref().unwrap().file_name();
            nom.to_string_lossy().contains(".avant-restauration-")
        })
        .count();
    assert!(ecartee >= 1);
}

/// L'aperçu compte ce que la restauration retirera ; la recherche trouve les
/// sauvegardes sans connaître le dossier.
#[test]
fn apercu_et_recherche_des_sauvegardes() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Copies à côté");
    let range = e
        .dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    fs::write(range.join("notes.txt"), "autre chose").unwrap();
    fs::write(range.join("compta-é.kcs"), "autre chose").unwrap();
    for dossier in [&emplacement, &range] {
        let trouvees = chercher_sauvegardes(dossier).unwrap();
        assert_eq!(trouvees.len(), 1);
        assert_eq!(trouvees[0].identifiant, e.dossier.identifiant());
        assert_eq!(trouvees[0].entreprise, demonstration::RAISON_SOCIALE);
        assert_eq!(trouvees[0].info.chemin, copie);
    }

    e.valider("FAC-2", 200);
    let brouillard = e.saisie("FAC-3", 300);
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &brouillard)
        .unwrap();
    let apercu = |depot: &Depot| {
        depot
            .apercu_restauration(&copie, MDP_SAUVEGARDE, None)
            .unwrap()
    };
    let comptees = Pertes::Comptees {
        ecritures: 1,
        brouillards: 1,
    };
    assert_eq!(apercu(&e.depot).pertes, comptees);
    let ailleurs = Racine::neuve();
    assert_eq!(
        apercu(&Depot::new(&ailleurs.0)).pertes,
        Pertes::DossierAbsent
    );
    for (mdp, attendu) in [
        ("mauvais mot de passe", None),
        (MDP_SAUVEGARDE, Some("0000000000000000")),
    ] {
        assert!(e.depot.apercu_restauration(&copie, mdp, attendu).is_err());
    }
    let resume = &e.depot.dossiers().unwrap()[0];
    assert_eq!(resume.exercice.as_ref().unwrap().0, "2027");
    assert!(resume.derniere_ouverture.is_some());

    let chemin = e.dossier.chemin().to_owned();
    e.dossier.fermer().unwrap();
    fs::write(chemin_cle(&chemin), b"protegee ailleurs").unwrap();
    assert_eq!(apercu(&e.depot).pertes, Pertes::Illisibles);
}

#[test]
fn tranches_filtres_et_balance() {
    let racine = Racine::neuve();
    let (d, admin) =
        demonstration::creer(&Depot::new(&racine.0), "aïcha", MDP, 400, &Suivi::default()).unwrap();
    let total = d.journal(&admin, &Filtre::default(), 0, 0).unwrap().total;
    assert!(total >= 400);
    let mut lues = Vec::new();
    while lues.len() < total {
        let tranche = d
            .journal(&admin, &Filtre::default(), lues.len(), 97)
            .unwrap();
        assert_eq!(tranche.total, total);
        lues.extend(tranche.lignes);
    }
    assert!(
        lues.windows(2)
            .all(|p| p[0].date_enregistrement <= p[1].date_enregistrement)
    );

    // Accents et casse ignorés.
    let filtre = |texte: &str, journal_code: Option<&str>| Filtre {
        texte: texte.into(),
        journal: journal_code.map(journal),
        ..Filtre::default()
    };
    let ventes = d.journal(&admin, &filtre("", Some("VT")), 0, 5).unwrap();
    let cablage = d
        .journal(&admin, &filtre("CABLAGE électrique", None), 0, 5)
        .unwrap();
    assert_eq!(ventes.total, cablage.total);
    assert!(ventes.total > 0 && ventes.total < total);

    // La balance du stockage égale celle du domaine.
    let toutes = d.ecritures_apres(&admin, 0, u32::MAX).unwrap();
    let attendue = Balance::de(&toutes).unwrap();
    assert_eq!(d.balance(&admin, &Filtre::default()).unwrap(), attendue);
    let exercice = Filtre {
        exercice: Some(CodeExercice::nouveau("2027").unwrap()),
        ..Filtre::default()
    };
    assert_eq!(d.balance(&admin, &exercice).unwrap(), attendue);
    let classe_4 = Filtre {
        compte: "4".into(),
        ..Filtre::default()
    };
    let livre = d
        .grand_livre(&admin, &classe_4, 0, usize::MAX >> 1)
        .unwrap();
    assert!(
        livre
            .lignes
            .iter()
            .all(|l| l.compte.as_str().starts_with('4'))
    );
    assert!(livre.lignes.windows(2).all(|p| p[0].compte <= p[1].compte));
}

/// Mesures en version publiée :
/// `cargo test --release -p compta-stockage -- --ignored mesures --nocapture`.
#[test]
#[ignore = "longue : mesures de performance"]
fn mesures() {
    for lignes in [50_000, 200_000] {
        let racine = Racine::neuve();
        let depot = Depot::new(&racine.0);
        let debut = Instant::now();
        let (mut d, admin) =
            demonstration::creer(&depot, "aïcha", MDP, lignes, &Suivi::default()).unwrap();
        println!("--- {lignes} lignes, générées en {:?}", debut.elapsed());
        let identifiant = d.identifiant().to_owned();
        d.fermer().unwrap();
        d = depot.ouvrir(&identifiant).unwrap();

        let exercice = Filtre {
            exercice: Some(CodeExercice::nouveau("2027").unwrap()),
            ..Filtre::default()
        };
        let filtre = Filtre {
            journal: Some(journal("VT")),
            texte: "facture n° 41".into(),
            ..exercice.clone()
        };
        let mesurer = |nom: &str, action: &dyn Fn()| {
            let pire = (0..3)
                .map(|_| {
                    let debut = Instant::now();
                    action();
                    debut.elapsed()
                })
                .max()
                .unwrap_or_default();
            println!("{nom} : {pire:?}");
            // Bornes larges : environ dix fois le relevé à 200 000 lignes.
            assert!(pire.as_secs() < 20, "{nom} : {pire:?}");
        };
        mesurer("balance entière", &|| {
            d.balance(&admin, &Filtre::default()).unwrap();
        });
        mesurer("balance d'un exercice", &|| {
            d.balance(&admin, &exercice).unwrap();
        });
        mesurer("filtre d'un journal (texte)", &|| {
            d.journal(&admin, &filtre, 0, 100).unwrap();
        });
        mesurer("journal, dernière tranche", &|| {
            let f = Filtre {
                journal: Some(journal("VT")),
                ..exercice.clone()
            };
            let total = d.journal(&admin, &f, 0, 0).unwrap().total;
            d.journal(&admin, &f, total - 100, 100).unwrap();
        });
        mesurer("grand-livre d'un exercice, une tranche", &|| {
            d.grand_livre(&admin, &exercice, lignes / 2, 100).unwrap();
        });
        mesurer("grand-livre d'un exercice, entier", &|| {
            d.grand_livre(&admin, &exercice, 0, lignes * 2).unwrap();
        });
        let compte = Filtre {
            compte: detail(&d, &admin, "411").as_str().into(),
            ..exercice.clone()
        };
        mesurer("grand-livre d'un compte", &|| {
            d.grand_livre(&admin, &compte, 0, 100).unwrap();
        });
        let debut = Instant::now();
        let tete = d.verifier(&admin, &Suivi::default()).unwrap();
        println!(
            "vérification complète ({} écritures) : {:?}",
            tete.rang,
            debut.elapsed()
        );
        assert!(debut.elapsed().as_secs() < 60);
        let piece = d.ecritures_apres(&admin, 0, 1).unwrap().remove(0);
        let saisie = |date| Brouillard {
            journal: "VT".into(),
            date_valeur: Some(date),
            reference_piece: "MESURE".into(),
            libelle: "Mesure".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: piece.lignes().to_vec(),
        };
        for nom in ["première validation (reprise)", "validation suivante"] {
            let debut = Instant::now();
            d.valider(&admin, &[saisie(jour(12, 31))], &Suivi::default())
                .unwrap();
            println!("{nom} : {:?}", debut.elapsed());
        }
        d.regler_sauvegarde(&admin, &racine.0.join("Sauvegardes"), MDP_SAUVEGARDE)
            .unwrap();
        let debut = Instant::now();
        let copie = d.sauvegarder(&admin, &Suivi::default()).unwrap();
        let taille = fs::metadata(&copie).unwrap().len() / (1 << 20);
        println!("sauvegarde ({taille} Mo) : {:?}", debut.elapsed());
        assert!(debut.elapsed().as_secs() < 60);
        d.fermer().unwrap();
        let debut = Instant::now();
        depot
            .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
            .unwrap();
        println!("restauration : {:?}", debut.elapsed());
        assert!(debut.elapsed().as_secs() < 60);
        let debut = Instant::now();
        depot.ouvrir(&identifiant).unwrap();
        println!("ouverture : {:?}", debut.elapsed());
        assert!(debut.elapsed().as_secs() < 5);
        println!("mémoire de pointe : {} Mo", memoire_de_pointe() / (1 << 20));
    }
}

/// Mémoire de pointe du processus depuis son début, en octets.
#[cfg(windows)]
fn memoire_de_pointe() -> usize {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut compteurs = PROCESS_MEMORY_COUNTERS::default();
    let taille = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY : pointeur et taille d'une structure locale.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut compteurs, taille) };
    if ok == 0 {
        0
    } else {
        compteurs.PeakWorkingSetSize
    }
}

#[cfg(not(windows))]
fn memoire_de_pointe() -> usize {
    0
}

mod audit;
mod cloture;
mod livres;
mod modeles;
mod pieces;
mod rapprochement;
mod recherche;
mod relecture_a;
mod relecture_banque_a;
mod relecture_cloture_a;
mod relecture_cloture_b;
mod relecture_saisie_suite;
mod relecture_suivi;

mod relecture2;
mod relecture_livres_a;
mod relecture_livres_b;
mod relecture_tva_a;
mod relecture_tva_b;
mod robustesse;
mod tiers;
mod tva;

#[test]
fn le_sommeil_d_un_compte_du_plan() {
    let mut e = Essai::neuf();
    let vente = e.vente.clone();
    let sous = compte(&format!("{}01", vente.as_str()));
    let libelle = "Œuvres « çà et là » n° 1 à 2 € l'unité";
    e.dossier.ajouter_compte(&e.admin, &sous, libelle).unwrap();

    // Subdivisé : le sous-compte actif retient le sommeil.
    let refus = e.dossier.fermer_compte(&e.admin, &vente, true);
    assert!(
        refus
            .unwrap_err()
            .to_string()
            .contains("sous-comptes actifs")
    );
    e.dossier.fermer_compte(&e.admin, &sous, true).unwrap();
    e.dossier.fermer_compte(&e.admin, &vente, true).unwrap();
    let entrees = |e: &Essai| e.dossier.audit(&e.admin, 0, 100).unwrap().len();
    let avant = entrees(&e);
    assert!(e.dossier.fermer_compte(&e.admin, &vente, true).is_err());
    assert_eq!(entrees(&e), avant, "un second envoi ne s'inscrit pas");

    // Ni réveil ni ajout sous un compte en sommeil.
    for refus in [
        e.dossier.fermer_compte(&e.admin, &sous, false),
        e.dossier
            .ajouter_compte(&e.admin, &compte(&format!("{}02", vente.as_str())), "Autre"),
    ] {
        assert!(
            refus
                .unwrap_err()
                .to_string()
                .contains("réveillez-le d'abord")
        );
    }
    e.dossier.fermer_compte(&e.admin, &vente, false).unwrap();
    e.dossier.fermer_compte(&e.admin, &sous, false).unwrap();
    let c = e.dossier.comptes(&e.admin).unwrap();
    let c = c.iter().find(|c| c.numero == sous).unwrap();
    assert_eq!(
        (c.libelle.as_str(), c.ferme, c.detail, c.officiel),
        (libelle, false, true, false)
    );
}

#[test]
fn le_plan_se_modifie_avec_le_droit_de_parametrer() {
    let mut e = Essai::neuf();
    let sous = compte(&format!("{}01", e.vente.as_str()));
    let creer = |e: &mut Essai, identifiant: &str, role| {
        let nouveau = NouvelUtilisateur {
            nom_complet: "Compte d'essai".into(),
            identifiant: identifiant.into(),
            mot_de_passe: MDP.into(),
            role,
        };
        e.dossier.creer_utilisateur(&e.admin, &nouveau).unwrap();
        e.dossier.connecter(identifiant, MDP).unwrap()
    };
    for (identifiant, role) in [("saisie", Role::Saisie), ("lecture", Role::Consultation)] {
        let u = creer(&mut e, identifiant, role);
        assert!(e.dossier.ajouter_compte(&u, &sous, "Refusé").is_err());
        assert!(
            e.dossier
                .fermer_compte(&u, &e.banque.clone(), true)
                .is_err()
        );
        assert!(!e.dossier.comptes(&u).unwrap().is_empty());
    }
    let comptable = creer(&mut e, "comptable", Role::Comptable);
    e.dossier
        .ajouter_compte(&comptable, &sous, "Accepté")
        .unwrap();
    e.dossier.fermer_compte(&comptable, &sous, true).unwrap();
    let entree = &e.dossier.audit(&e.admin, 0, 1).unwrap()[0];
    assert_eq!(
        (
            entree.entite.as_str(),
            entree.action.as_str(),
            entree.utilisateur.as_str()
        ),
        ("compte", "fermeture", "comptable")
    );
    assert_eq!(entree.avant.as_ref().unwrap()["ferme"], false);
    assert_eq!(entree.apres.as_ref().unwrap()["ferme"], true);
}

#[test]
fn un_compte_cite_ne_se_supprime_pas() {
    let mut e = Essai::neuf();
    let parent = detail(&e.dossier, &e.admin, "443");
    let sous = compte(&format!("{}01", parent.as_str()));
    e.dossier
        .ajouter_compte(&e.admin, &sous, "TVA d'essai « œuvre »")
        .unwrap();
    let refuse = |e: &mut Essai, usage: &str| {
        let refus = e.dossier.supprimer_compte(&e.admin, &sous).unwrap_err();
        assert!(refus.to_string().contains(usage), "{refus}");
    };

    let mut saisie = e.saisie("B-1", 100);
    saisie.lignes[0].compte = sous.clone();
    let brouillard = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &saisie)
        .unwrap();
    refuse(&mut e, "à un brouillard");
    e.dossier
        .conn
        .execute("DELETE FROM brouillon WHERE id = ?1", [brouillard])
        .unwrap();

    e.dossier
        .conn
        .execute_batch(&format!(
            "INSERT INTO modele_ecriture VALUES (1, 'Essai', 'VT', '', '');
             INSERT INTO modele_ligne VALUES (1, 1, '{}', 1, 100);",
            sous.as_str()
        ))
        .unwrap();
    refuse(&mut e, "à un modèle");
    e.dossier
        .conn
        .execute_batch("DELETE FROM modele_ligne; DELETE FROM modele_ecriture;")
        .unwrap();

    let taux = compta_domaine::tva::TauxTva {
        libelle: "Normal".into(),
        centiemes: 1800,
        comptes: vec![sous.clone()],
    };
    e.dossier.regler_taux_tva(&e.admin, &[taux]).unwrap();
    refuse(&mut e, "à un taux de TVA");
    e.dossier.regler_taux_tva(&e.admin, &[]).unwrap();
    e.dossier.supprimer_compte(&e.admin, &sous).unwrap();
}

#[test]
fn les_comptes_du_resultat_ne_se_subdivisent_pas() {
    let mut e = Essai::neuf();
    for numero in ["1311", "13901"] {
        let refus = e
            .dossier
            .ajouter_compte(&e.admin, &compte(numero), "Résultat d'essai")
            .unwrap_err();
        assert!(refus.to_string().contains("résultat"), "{refus}");
    }
}

mod ventilations;

/// « Corriger » comme l'écran : avec le plan qui vient d'être montré.
fn corriger_vu(e: &mut Essai, qui: &Utilisateur, cible: &RefEcriture) -> Resultat<Reprise> {
    let plan = e.dossier.plan_de_correction(qui, cible)?.unwrap();
    e.dossier.corriger_et_reprendre(qui, cible, &plan)
}

/// « Corriger » (article 20) : l'inscription en négatif et le brouillard de
/// l'écriture exacte, liés, une seule fois.
#[test]
fn corriger_inscrit_en_negatif_et_prepare_l_ecriture_exacte() {
    let mut e = Essai::neuf();
    let mut saisie = e.saisie("FAC-1", 700);
    saisie.libelle = "Vente à l'Élysée « été » n° 1".into();
    let id = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &saisie)
        .unwrap();
    e.dossier
        .joindre_piece(&e.admin, id, "Reçu n°1.pdf", b"piece")
        .unwrap();
    let (_, vente) = e
        .dossier
        .valider_brouillons(&e.admin, &[id], &Suivi::default())
        .unwrap()
        .remove(0);
    let cible = vente.unwrap().reference();
    let plan =
        |e: &Essai, c: &RefEcriture| e.dossier.plan_de_correction(&e.admin, c).unwrap().unwrap();
    let avant = plan(&e, &cible);
    assert_eq!((avant.refus, avant.date), (None, Some(jour(3, 5))));

    let admin = e.admin.clone();
    let reprise = corriger_vu(&mut e, &admin, &cible).unwrap();
    assert!(reprise.correction.est_correction());
    assert_eq!(e.total_debit(), 0);
    assert_eq!(
        reprise.correction.donnees().libelle,
        "Correction de VT n° 1 : Vente à l'Élysée « été » n° 1"
    );
    assert_eq!(
        reprise.saisie,
        e.dossier.brouillon(&e.admin, reprise.brouillon).unwrap()
    );
    assert_eq!(
        e.dossier
            .pieces_du_brouillon(&e.admin, reprise.brouillon)
            .unwrap()
            .len(),
        1
    );
    let apres = plan(&e, &cible);
    assert_eq!(apres.corrigee_par, Some(reprise.correction.reference()));
    assert!(apres.exacte.is_none() && apres.refus.unwrap().contains("Déjà corrigée"));
    assert!(corriger_vu(&mut e, &admin, &cible).is_err());
    let negative = reprise.correction.reference();
    assert!(plan(&e, &negative).refus.is_some());
    assert!(corriger_vu(&mut e, &admin, &negative).is_err());
    assert_eq!(e.dossier.brouillons(&e.admin, 0, 10).unwrap().total, 1);

    // Chaque pièce reprise est à l'audit comme un ajout.
    let ajouts: (i64, i64) = e
        .dossier
        .conn
        .query_row(
            "SELECT count(*), count(DISTINCT json_extract(apres, '$.empreinte')) FROM audit
             WHERE entite = 'piece_jointe' AND action = 'ajout'
                 AND json_extract(apres, '$.nom') = 'Reçu n°1.pdf'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(ajouts, (2, 1));
    // Le lien ne dépend pas de l'origine, qui se retape.
    let mut rectifiee = reprise.saisie.clone();
    rectifiee.origine = "Facture rectifiée".into();
    e.dossier
        .enregistrer_brouillon(&e.admin, Some(reprise.brouillon), &rectifiee)
        .unwrap();
    let (_, exacte) = e
        .dossier
        .valider_brouillons(&e.admin, &[reprise.brouillon], &Suivi::default())
        .unwrap()
        .remove(0);
    let exacte = exacte.unwrap().reference();
    assert_eq!(plan(&e, &cible).exacte, Some(exacte.clone()));
    assert_eq!(plan(&e, &exacte).remplace, Some(cible.clone()));
    // Une origine tapée à la main ne fait aucun lien.
    let mut libre = e.saisie("FAC-9", 10);
    libre.origine = "Rectifie VT n° 1".into();
    let libre = e
        .dossier
        .valider(&e.admin, &[libre], &Suivi::default())
        .unwrap()
        .remove(0);
    assert_eq!(plan(&e, &libre.reference()).remplace, None);
    assert_eq!(e.total_debit(), 710);
    assert_eq!(e.verifier(), 4);
}

/// Le brouillard de l'écriture exacte se supprime : l'écriture reste annulée,
/// et son plan le dit.
#[test]
fn corriger_puis_supprimer_le_brouillard_laisse_sans_remplacante() {
    let mut e = Essai::neuf();
    let cible = e.valider("FAC-1", 700).reference();
    let admin = e.admin.clone();
    let reprise = corriger_vu(&mut e, &admin, &cible).unwrap();
    let sans = |e: &Essai| {
        e.dossier
            .plan_de_correction(&e.admin, &cible)
            .unwrap()
            .unwrap()
            .sans_remplacante
    };
    assert!(!sans(&e));
    assert_eq!(
        e.dossier.brouillons_de_correction(&e.admin).unwrap(),
        [(reprise.brouillon, cible.clone())]
    );
    e.dossier
        .supprimer_brouillon(&e.admin, reprise.brouillon)
        .unwrap();
    assert!(sans(&e));
    assert!(
        e.dossier
            .brouillons_de_correction(&e.admin)
            .unwrap()
            .is_empty()
    );
}

/// Période close : au premier jour ouvert. Exercice clos : refusé, sans rien écrire.
#[test]
fn corriger_en_periode_close_puis_en_exercice_clos() {
    let mut e = Essai::neuf();
    let cible = e.valider("FAC-1", 700).reference();
    for _ in 0..3 {
        e.dossier.clore_periode(&e.admin, jour(12, 31)).unwrap();
    }
    let plan = e.dossier.plan_de_correction(&e.admin, &cible).unwrap();
    let vu = plan.unwrap();
    assert_eq!(vu.date, Some(jour(4, 1)));
    // Une période close depuis la question : rien n'est écrit.
    e.dossier.clore_periode(&e.admin, jour(12, 31)).unwrap();
    let audit = |e: &Essai| -> i64 {
        e.dossier
            .conn
            .query_row("SELECT count(*) FROM audit", [], |r| r.get(0))
            .unwrap()
    };
    let avant = audit(&e);
    let refus = e
        .dossier
        .corriger_et_reprendre(&e.admin, &cible, &vu)
        .unwrap_err();
    assert!(refus.to_string().contains("a changé"), "{refus}");
    assert_eq!((audit(&e), e.verifier()), (avant, 1));
    assert_eq!(e.dossier.brouillons(&e.admin, 0, 10).unwrap().total, 0);
    let admin = e.admin.clone();
    let reprise = corriger_vu(&mut e, &admin, &cible).unwrap();
    let d = reprise.correction.donnees();
    assert_eq!(
        (d.date_valeur, d.date_enregistrement),
        (jour(3, 5), jour(5, 1))
    );
}

/// Les droits : la saisie et la consultation ne corrigent pas.
#[test]
fn corriger_demande_le_droit_de_valider() {
    let mut e = Essai::neuf();
    let cible = e.valider("FAC-1", 700).reference();
    for (identifiant, role) in [("saisie", Role::Saisie), ("lecture", Role::Consultation)] {
        e.dossier
            .creer_utilisateur(
                &e.admin,
                &NouvelUtilisateur {
                    nom_complet: identifiant.into(),
                    identifiant: identifiant.into(),
                    mot_de_passe: "Mot-de-passe d'essai é1".into(),
                    role,
                },
            )
            .unwrap();
        let qui = e
            .dossier
            .connecter(identifiant, "Mot-de-passe d'essai é1")
            .unwrap();
        assert!(corriger_vu(&mut e, &qui, &cible).is_err());
    }
    assert_eq!(e.verifier(), 1);
}
