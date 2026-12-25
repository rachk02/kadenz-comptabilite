//! Pannes provoquées (J13) : coupures, disque plein, base tenue par un autre
//! programme, date du poste changée, chemins. Chaque panne écrit sa ligne :
//! `cargo test -p compta-stockage robustesse -- --nocapture`.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Duration;

use super::*;

fn constat(panne: &str, resultat: &str) {
    println!("PANNE | {panne} | {resultat}");
}

/// Base de plus de 256 pages : la copie se fait en plusieurs pas.
fn grossir(e: &mut Essai) {
    e.dossier
        .regler_parametre(&e.admin, "volume", &"x".repeat(2_000_000).into())
        .unwrap();
}

fn regler(e: &mut Essai, ou: &str) -> PathBuf {
    let emplacement = e.racine.0.join(ou);
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap()
}

fn noms(dossier: &Path) -> Vec<String> {
    let mut noms: Vec<String> = fs::read_dir(dossier)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    noms.sort();
    noms
}

fn rang(depot: &Depot, identifiant: &str) -> u64 {
    let mut d = depot.ouvrir(identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    d.verifier(&admin, &Suivi::default()).unwrap().rang
}

fn commande_enfant(scenario: &str, racine: &Path, identifiant: &str) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "essais::robustesse::enfant",
        "--exact",
        "--ignored",
        "--nocapture",
    ])
    .env("COMPTA_SCENARIO", scenario)
    .env("COMPTA_RACINE", racine)
    .env("COMPTA_DOSSIER", identifiant);
    c
}

/// Lance l'enfant et vérifie qu'il est bien mort à la coupure.
fn couper(c: &mut Command, ou: &str) {
    let sortie = c.output().unwrap();
    let erreurs = String::from_utf8_lossy(&sortie.stderr);
    assert!(!sortie.status.success(), "{ou} : pas de coupure");
    assert!(!erreurs.contains("panicked"), "{ou} : {erreurs}");
}

/// Arrête le processus au milieu d'une copie.
fn au_milieu(fait: u64, total: u64) {
    if fait > 0 && fait < total {
        std::process::abort();
    }
}

#[test]
#[ignore = "processus enfant des essais de coupure"]
fn enfant() {
    let (Ok(scenario), Ok(racine), Ok(identifiant)) = (
        std::env::var("COMPTA_SCENARIO"),
        std::env::var("COMPTA_RACINE"),
        std::env::var("COMPTA_DOSSIER"),
    ) else {
        return;
    };
    let depot = Depot::new(racine);
    let milieu = Suivi {
        arret: None,
        avancement: Some(&au_milieu),
    };
    let copie = std::env::var("COMPTA_COPIE").unwrap_or_default();
    if scenario == "restauration" {
        let suivi = if std::env::var_os("COMPTA_COUPURE").is_some() {
            ARMEE.store(true, Ordering::Relaxed);
            Suivi::default()
        } else {
            milieu
        };
        depot
            .restaurer(Path::new(&copie), MDP_SAUVEGARDE, None, &suivi)
            .unwrap();
        return;
    }
    let mut d = depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    if scenario == "sauvegarde" {
        let suivi = if std::env::var_os("COMPTA_COUPURE").is_some() {
            ARMEE.store(true, Ordering::Relaxed);
            Suivi::default()
        } else {
            milieu
        };
        d.sauvegarder(&admin, &suivi).unwrap();
        return;
    }
    // Saisie sans fin, tuée de l'extérieur.
    let gabarit = d.ecritures_apres(&admin, 0, 1).unwrap().remove(0);
    let saisie = Brouillard {
        journal: "VT".into(),
        date_valeur: Some(jour(3, 6)),
        reference_piece: "TUÉ".into(),
        libelle: "Saisie interrompue".into(),
        origine: "essai".into(),
        auteur: String::new(),
        lignes: gabarit.lignes().to_vec(),
    };
    loop {
        d.valider(&admin, std::slice::from_ref(&saisie), &Suivi::default())
            .unwrap();
        println!("validée");
    }
}

#[test]
fn processus_tue_pendant_la_saisie() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let identifiant = e.dossier.identifiant().to_owned();
    let racine = e.racine;
    let depot = e.depot;
    e.dossier.fermer().unwrap();
    for attente in [0, 1, 3, 7, 15, 40, 90, 200] {
        let avant = rang(&depot, &identifiant);
        let mut fils = commande_enfant("boucle", &racine.0, &identifiant)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut confirmees = 0;
        let mut lignes = BufReader::new(fils.stdout.take().unwrap()).lines();
        assert!(lignes.any(|l| l.unwrap().ends_with("validée")));
        confirmees += 1;
        std::thread::sleep(Duration::from_millis(attente));
        fils.kill().unwrap();
        confirmees += lignes
            .map_while(Result::ok)
            .filter(|l| l.ends_with("validée"))
            .count() as u64;
        fils.wait().unwrap();
        let apres = rang(&depot, &identifiant);
        // Tout ce qui a été confirmé est là ; au plus une validée non dite.
        assert!(
            apres >= avant + confirmees && apres <= avant + confirmees + 1,
            "{avant} + {confirmees} -> {apres}"
        );
        constat(
            &format!("processus tué {attente} ms après une validation"),
            &format!(
                "chaîne intacte, {confirmees} confirmées, {} présentes",
                apres - avant
            ),
        );
    }
}

#[test]
fn processus_tue_pendant_une_sauvegarde() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    grossir(&mut e);
    let dossier = regler(&mut e, "Sauvegardes coupées");
    let identifiant = e.dossier.identifiant().to_owned();
    let racine = e.racine;
    let depot = e.depot;
    e.dossier.fermer().unwrap();
    for (etape, completes) in [
        (None, 0),
        (Some("sauvegarde_avant_renommage"), 0),
        (Some("sauvegarde_apres_renommage"), 1),
    ] {
        let mut c = commande_enfant("sauvegarde", &racine.0, &identifiant);
        if let Some(etape) = etape {
            c.env("COMPTA_COUPURE", etape);
        }
        let nom = etape.unwrap_or("au milieu de la copie");
        couper(&mut c, nom);
        let liste = liste_sauvegardes(&dossier, &identifiant).unwrap();
        assert_eq!(liste.len(), completes, "{nom} : {:?}", noms(&dossier));
        assert_eq!(rang(&depot, &identifiant), 1);
        // La suivante réussit et ne laisse aucune copie à moitié écrite.
        let mut d = depot.ouvrir(&identifiant).unwrap();
        let admin = d.connecter("aïcha", MDP).unwrap();
        d.sauvegarder(&admin, &Suivi::default()).unwrap();
        let restes = noms(&dossier);
        assert!(restes.iter().all(|n| n.ends_with(".kcs")), "{restes:?}");
        for copie in liste_sauvegardes(&dossier, &identifiant).unwrap() {
            depot
                .apercu_restauration(&copie.chemin, MDP_SAUVEGARDE, None)
                .unwrap();
            fs::remove_file(copie.chemin).unwrap();
        }
        constat(
            &format!("coupure d'une sauvegarde : {nom}"),
            "base intacte, aucune copie tronquée proposée, restes retirés",
        );
    }
}

#[test]
fn processus_tue_pendant_une_restauration() {
    for (cle_lisible, etape) in [
        (true, None),
        (true, Some("echange_0")),
        (true, Some("echange_fait")),
        (false, Some("echange_0")),
        (false, Some("echange_3")),
        (false, Some("echange_cle")),
        (false, Some("echange_fait")),
    ] {
        let mut e = Essai::neuf();
        e.valider("FAC-1", 100);
        grossir(&mut e);
        regler(&mut e, "Sauvegardes");
        let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
        e.valider("FAC-2", 200);
        let chemin = e.dossier.chemin().to_owned();
        let identifiant = e.dossier.identifiant().to_owned();
        let (racine, depot) = (e.racine, e.depot);
        e.dossier.fermer().unwrap();
        if !cle_lisible {
            fs::write(chemin_cle(&chemin), b"protegee ailleurs").unwrap();
        }
        // Mise de côté datée d'après, comme après un recul de la date du poste.
        let leurre = PathBuf::from(format!(
            "{}.avant-restauration-29990101-000000",
            chemin.display()
        ));
        fs::write(&leurre, "pas une base").unwrap();
        let mut c = commande_enfant("restauration", &racine.0, &identifiant);
        c.env("COMPTA_COPIE", &copie);
        if let Some(etape) = etape {
            c.env("COMPTA_COUPURE", etape);
        }
        let nom = format!(
            "{}, clé {}",
            etape.unwrap_or("au milieu de la copie"),
            if cle_lisible { "lisible" } else { "illisible" }
        );
        couper(&mut c, &nom);
        let faite = etape == Some("echange_fait");
        let ouvert = depot.ouvrir(&identifiant);
        if cle_lisible || faite {
            drop(ouvert.unwrap());
            assert_eq!(
                rang(&depot, &identifiant),
                if faite { 1 } else { 2 },
                "{nom}"
            );
        } else {
            assert!(matches!(ouvert, Err(Erreur::CleAutreCompte)), "{nom}");
        }
        assert_eq!(depot.dossiers().unwrap().len(), 1, "{nom}");
        depot
            .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
            .unwrap();
        assert_eq!(rang(&depot, &identifiant), 1, "{nom}");
        let restes = noms(chemin.parent().unwrap());
        assert!(
            !restes
                .iter()
                .any(|n| n.starts_with("compta.sqlite.restauration")),
            "{nom} : {restes:?}"
        );
        constat(
            &format!("coupure d'une restauration : {nom}"),
            if faite {
                "base restaurée en place"
            } else {
                "base d'avant retrouvée, restauration refaite"
            },
        );
    }
}

fn limiter_le_dossier(d: &Dossier) {
    let pages: i64 = d
        .conn
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    d.conn
        .pragma_update_and_check(None, "max_page_count", pages, |_| Ok(()))
        .unwrap();
}

fn liberer_le_dossier(d: &Dossier) {
    d.conn
        .pragma_update_and_check(None, "max_page_count", 1_000_000, |_| Ok(()))
        .unwrap();
}

fn disque_plein(erreur: Erreur) {
    let message = erreur.to_string();
    assert!(message.contains("disque est plein"), "{message}");
}

#[test]
fn disque_plein_pendant_la_saisie() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let lot: Vec<Brouillard> = (0..500).map(|_| e.saisie("LOT", 5)).collect();
    limiter_le_dossier(&e.dossier);
    disque_plein(
        e.dossier
            .valider(&e.admin, &lot, &Suivi::default())
            .unwrap_err(),
    );
    assert_eq!(e.verifier(), 1);
    constat(
        "disque plein pendant une validation de 500",
        "rien d'écrit, message",
    );

    liberer_le_dossier(&e.dossier);
    let ids: Vec<i64> = lot
        .iter()
        .take(200)
        .map(|b| e.dossier.enregistrer_brouillon(&e.admin, None, b).unwrap())
        .collect();
    limiter_le_dossier(&e.dossier);
    disque_plein(
        e.dossier
            .valider_brouillons(&e.admin, &ids, &Suivi::default())
            .unwrap_err(),
    );
    assert_eq!(e.verifier(), 1);
    assert_eq!(e.dossier.brouillons(&e.admin, 0, 1).unwrap().total, 200);
    constat(
        "disque plein pendant la validation d'un lot de brouillards",
        "aucun validé, aucun perdu",
    );
    liberer_le_dossier(&e.dossier);
    assert_eq!(e.valider("FAC-2", 7).numero(), 2);
    constat("saisie après la place libérée", "numéro suivant, sans trou");
}

#[test]
fn disque_plein_pendant_une_cloture() {
    let mut e = Essai::neuf();
    e.dossier
        .creer_exercice(
            &e.admin,
            &CodeExercice::nouveau("2028").unwrap(),
            NaiveDate::from_ymd_opt(2028, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2028, 12, 31).unwrap(),
        )
        .unwrap();
    e.valider("FAC-1", 800);
    let apres = NaiveDate::from_ymd_opt(2031, 1, 15).unwrap();
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, apres).unwrap();
    }
    // La place manque à la toute dernière étape, les à-nouveaux déjà écrits.
    e.dossier
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER plein AFTER UPDATE ON periode BEGIN
                 INSERT INTO parametre VALUES ('plein', printf('\"%.*c\"', 9000000, 'x'));
             END",
        )
        .unwrap();
    limiter_le_dossier(&e.dossier);
    let code = CodeExercice::nouveau("2027").unwrap();
    disque_plein(
        e.dossier
            .cloturer_exercice(&e.admin, &code, apres, &Suivi::default())
            .unwrap_err(),
    );
    assert_eq!(e.verifier(), 1);
    let calendrier = e.dossier.calendrier(&e.admin).unwrap();
    assert_eq!(calendrier.exercices()[0].periodes_closes(), 11);
    constat(
        "disque plein à la fin d'une clôture",
        "ni à-nouveaux ni mois clos",
    );
    e.dossier.conn.execute_batch("DROP TRIGGER plein").unwrap();
    liberer_le_dossier(&e.dossier);
    e.dossier
        .cloturer_exercice(&e.admin, &code, apres, &Suivi::default())
        .unwrap();
    assert_eq!(e.verifier(), 2);
}

#[test]
fn disque_plein_pendant_sauvegarde_et_restauration() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let dossier = regler(&mut e, "Sauvegardes");
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    e.valider("FAC-2", 100);
    PAGES_MAX.set(4);
    disque_plein(
        e.dossier
            .sauvegarder(&e.admin, &Suivi::default())
            .unwrap_err(),
    );
    assert_eq!(noms(&dossier).len(), 1);
    constat(
        "disque plein pendant une sauvegarde",
        "aucun fichier laissé, l'ancienne reste",
    );
    let identifiant = e.dossier.identifiant().to_owned();
    let chemin = e.dossier.chemin().to_owned();
    e.dossier.fermer().unwrap();
    disque_plein(
        e.depot
            .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
            .unwrap_err(),
    );
    PAGES_MAX.set(0);
    assert_eq!(rang(&e.depot, &identifiant), 2);
    let restes = noms(chemin.parent().unwrap());
    assert!(
        !restes.iter().any(|n| n.contains("restauration")),
        "{restes:?}"
    );
    constat(
        "disque plein pendant une restauration",
        "base en place intacte, aucun reste",
    );
}

/// Une autre connexion garde la base pour elle seule.
fn accaparer(chemin: &Path) -> Connection {
    let conn = brute(chemin);
    conn.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE; COMMIT")
        .unwrap();
    conn
}

fn occupee(erreur: &Erreur) {
    let message = erreur.to_string();
    assert!(message.contains("autre programme"), "{message}");
}

#[test]
fn base_tenue_par_un_autre_programme() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let dossier = regler(&mut e, "Sauvegardes");
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let chemin = e.dossier.chemin().to_owned();
    let identifiant = e.dossier.identifiant().to_owned();

    let autre = brute(&chemin);
    autre.execute_batch("BEGIN IMMEDIATE").unwrap();
    let saisie = e.saisie("FAC-2", 5);
    let refus = e
        .dossier
        .valider(&e.admin, &[saisie], &Suivi::default())
        .unwrap_err();
    occupee(&refus);
    constat(
        "validation pendant qu'un autre programme écrit",
        &refus.to_string(),
    );
    assert_eq!(e.total_debit(), 100);
    constat(
        "lecture pendant qu'un autre programme écrit",
        "la balance s'affiche",
    );
    e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    constat(
        "sauvegarde pendant qu'un autre programme écrit",
        "copie faite",
    );
    let refus = e
        .depot
        .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
        .unwrap_err();
    constat(
        "restauration d'un dossier ouvert ailleurs",
        &refus.to_string(),
    );
    // La copie est écrite, mais sa trace au journal d'audit ne passe pas.
    let avant = liste_sauvegardes(&dossier, &identifiant).unwrap().len();
    let refus = e
        .dossier
        .sauvegarder(&e.admin, &Suivi::default())
        .unwrap_err();
    occupee(&refus);
    assert_eq!(
        liste_sauvegardes(&dossier, &identifiant).unwrap().len(),
        avant + 1
    );
    constat(
        "sauvegarde manuelle pendant qu'un autre programme écrit",
        "copie faite, mais annoncée en échec : la trace d'audit n'a pas pu s'écrire",
    );
    drop(autre);
    assert_eq!(e.valider("FAC-2", 5).numero(), 2);
    constat("saisie après la base rendue", "numéro suivant");

    e.dossier.fermer().unwrap();
    let autre = accaparer(&chemin);
    let refus = e.depot.ouvrir(&identifiant).unwrap_err();
    assert!(!matches!(refus, Erreur::BaseIndechiffrable), "{refus}");
    occupee(&refus);
    constat("ouverture d'une base verrouillée", &refus.to_string());
    let refus = e
        .depot
        .apercu_restauration(&copie, MDP_SAUVEGARDE, None)
        .unwrap_err();
    occupee(&refus);
    constat(
        "aperçu de restauration, base verrouillée",
        &refus.to_string(),
    );
    let resume = e.depot.dossiers().unwrap().remove(0);
    occupee(&resume.raison_sociale.unwrap_err());
    constat(
        "liste des dossiers, base verrouillée",
        "le dossier figure avec la raison",
    );
    drop(autre);
    assert_eq!(rang(&e.depot, &identifiant), 2);
}

#[cfg(windows)]
#[test]
fn fichiers_tenus_sans_partage() {
    use std::os::windows::fs::OpenOptionsExt;
    let tenir = |f: &Path| {
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(f)
            .unwrap()
    };
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let dossier = regler(&mut e, "Sauvegardes");
    let identifiant = e.dossier.identifiant().to_owned();
    let chemin = e.dossier.chemin().to_owned();
    e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    let vieille = dossier.join(&noms(&dossier)[0]);
    let tenue = tenir(&vieille);
    for _ in 0..11 {
        e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    }
    assert!(vieille.exists());
    constat(
        "ancienne sauvegarde tenue pendant la rotation",
        "la nouvelle reste réussie",
    );
    drop(tenue);
    e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    assert_eq!(liste_sauvegardes(&dossier, &identifiant).unwrap().len(), 10);

    e.dossier.fermer().unwrap();
    for (fichier, nom) in [(chemin.clone(), "base"), (chemin_cle(&chemin), "clé")] {
        let tenu = tenir(&fichier);
        let refus = e.depot.ouvrir(&identifiant).unwrap_err();
        occupee(&refus);
        let copie = liste_sauvegardes(&dossier, &identifiant).unwrap().remove(0);
        let apercu = e
            .depot
            .apercu_restauration(&copie.chemin, MDP_SAUVEGARDE, None);
        occupee(&apercu.expect_err("tenue n'est pas illisible"));
        constat(
            &format!("aperçu de restauration, {nom} tenue sans partage"),
            "refusé, pas dit illisible",
        );
        constat(
            &format!("{nom} tenue sans partage à l'ouverture"),
            &refus.to_string(),
        );
        drop(tenu);
    }
    let copie = liste_sauvegardes(&dossier, &identifiant).unwrap().remove(0);
    let tenue = tenir(&chemin);
    let refus = e
        .depot
        .restaurer(&copie.chemin, MDP_SAUVEGARDE, None, &Suivi::default())
        .unwrap_err();
    constat(
        "restauration sur une base tenue sans partage",
        &refus.to_string(),
    );
    drop(tenue);
    assert_eq!(rang(&e.depot, &identifiant), 1);
}

#[test]
fn date_du_poste_changee() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let dossier = regler(&mut e, "Sauvegardes");
    let identifiant = e.dossier.identifiant().to_owned();
    let fausse = |annee: u32, i: u32| {
        dossier.join(format!(
            "compta-{identifiant}-auto-{annee}0101-0000{i:02}.kcs"
        ))
    };
    // Faites date avancée, puis la date est corrigée (ou date reculée depuis).
    for i in 0..10 {
        fs::write(fausse(2999, i), "x").unwrap();
    }
    fs::write(fausse(2001, 0), "x").unwrap();
    let mut faites = Vec::new();
    for _ in 0..12 {
        faites.push(
            e.dossier
                .sauvegarde_automatique(&Suivi::default())
                .unwrap()
                .unwrap(),
        );
    }
    assert!(
        faites[2..].iter().all(|f| f.exists()),
        "{:?}",
        noms(&dossier)
    );
    assert!((0..10).all(|i| fausse(2999, i).exists()));
    assert!(!fausse(2001, 0).exists());
    constat(
        "dix sauvegardes datées après aujourd'hui",
        "les dix dernières vraies restent, les datées d'après aussi",
    );

    let trop_tot = e
        .dossier
        .clore_periode(&e.admin, NaiveDate::from_ymd_opt(2000, 1, 1).unwrap());
    assert!(trop_tot.is_err());
    constat(
        "clôture, date du poste reculée",
        "refusée : période non terminée",
    );
    assert_eq!(e.valider("FAC-2", 1).numero(), 2);
    assert_eq!(e.verifier(), 2);
    constat(
        "saisie après changement de date",
        "numérotation et chaîne intactes",
    );
}

#[test]
fn accents_symboles_et_chemins_longs() {
    for ou in [
        "Copies % # ' & (été) œ € n°\u{a0}1",
        "Cle\u{301}s d\u{2019}archives «\u{202f}2027\u{202f}»",
    ] {
        let mut e = Essai::neuf();
        e.valider("FAC-é", 100);
        let emplacement = e.racine.0.join(ou);
        let longueur = emplacement.as_os_str().len();
        let fait = e
            .dossier
            .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
            .and_then(|_| e.dossier.sauvegarder(&e.admin, &Suivi::default()));
        let identifiant = e.dossier.identifiant().to_owned();
        e.dossier.fermer().unwrap();
        let resultat = match fait {
            Ok(copie) => e
                .depot
                .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default()),
            Err(refus) => Err(refus),
        };
        let nom = format!("sauvegarde et restauration, {longueur} octets : {ou}");
        match resultat {
            Ok(_) => constat(&nom, "faites"),
            Err(refus) => {
                constat(&nom, &format!("REFUS {refus}"));
                panic!("{nom} : {refus}");
            }
        }
        assert_eq!(rang(&e.depot, &identifiant), 1);
    }
}

#[cfg(windows)]
#[test]
fn chemins_trop_longs_refuses_avec_un_message() {
    let mut e = Essai::neuf();
    let loin = e
        .racine
        .0
        .join(["Dossier très long des archives comptables numéro un"; 6].join("\\"));
    let refus = e
        .dossier
        .regler_sauvegarde(&e.admin, &loin, MDP_SAUVEGARDE)
        .unwrap_err()
        .to_string();
    assert!(refus.contains("trop long"), "{refus}");
    assert_eq!(e.dossier.reglage_sauvegarde().unwrap(), None);
    constat(
        "emplacement des sauvegardes de plus de 259 caractères",
        &refus,
    );

    // Le plus long emplacement admis, compté comme Windows (UTF-16).
    let longueur = |p: &Path| p.to_str().unwrap().encode_utf16().count();
    let base = e.racine.0.join("x");
    let nom = format!(
        "{} ({})",
        demonstration::RAISON_SOCIALE,
        e.dossier.identifiant()
    );
    // 259 moins le nom le plus long (71), les deux séparateurs et le dossier créé.
    let libre = 259 - 71 - 2 - nom.encode_utf16().count() - longueur(&base);
    let trop = e.racine.0.join("x".repeat(libre + 2));
    assert!(
        e.dossier
            .regler_sauvegarde(&e.admin, &trop, MDP_SAUVEGARDE)
            .is_err()
    );
    let juste = e.racine.0.join("x".repeat(libre + 1));
    e.dossier
        .regler_sauvegarde(&e.admin, &juste, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    constat(
        "emplacement à la limite",
        &format!("sauvegarde faite, {} caractères", longueur(&copie)),
    );
}

#[cfg(windows)]
#[test]
fn racine_des_donnees_tres_longue() {
    let racine = Racine::neuve();
    let longue = racine
        .0
        .join(["Données comptables d'une très grande société"; 6].join("\\"));
    let depot = Depot::new(&longue);
    let refus = depot
        .creer(&nouveau_dossier("aïcha", MDP).unwrap())
        .unwrap_err()
        .to_string();
    assert!(refus.contains("ne s'ouvre pas"), "{refus}");
    assert!(depot.dossiers().unwrap().is_empty());
    constat(
        "données sous un chemin de plus de 260 caractères",
        "refusé avec message, rien de créé",
    );
}

fn cles_et_bases(dossier: &Path) -> Vec<(String, Vec<u8>)> {
    noms(dossier)
        .into_iter()
        .filter(|n| n.starts_with("compta."))
        .map(|n| {
            let octets = fs::read(dossier.join(&n)).unwrap();
            (n, octets)
        })
        .collect()
}

#[test]
fn restauration_achevee_puis_base_perdue_rien_ne_revient() {
    for (cle_lisible, coupee) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut e = Essai::neuf();
        e.valider("FAC-1", 100);
        grossir(&mut e);
        regler(&mut e, "Sauvegardes");
        let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
        let chemin = e.dossier.chemin().to_owned();
        let repertoire = chemin.parent().unwrap().to_owned();
        let identifiant = e.dossier.identifiant().to_owned();
        let (racine, depot) = (e.racine, e.depot);
        e.dossier.fermer().unwrap();
        if !cle_lisible {
            fs::write(chemin_cle(&chemin), b"protegee ailleurs").unwrap();
        }
        if coupee {
            // Arrêt après le dernier renommage : le témoin reste.
            let mut c = commande_enfant("restauration", &racine.0, &identifiant);
            c.env("COMPTA_COPIE", &copie)
                .env("COMPTA_COUPURE", "echange_fait");
            couper(&mut c, "echange_fait");
        } else {
            depot
                .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
                .unwrap();
        }
        fs::remove_file(&chemin).unwrap();
        let avant = cles_et_bases(&repertoire);
        assert!(depot.ouvrir(&identifiant).is_err());
        assert!(depot.dossiers().unwrap().is_empty());
        assert!(cles_et_bases(&repertoire) == avant);
        // Une nouvelle restauration coupée ne réveille pas le vieux témoin.
        let mut c = commande_enfant("restauration", &racine.0, &identifiant);
        c.env("COMPTA_COPIE", &copie);
        couper(&mut c, "pendant la copie");
        assert!(depot.ouvrir(&identifiant).is_err());
        assert!(!chemin.exists());
        constat(
            &format!("base perdue après une restauration achevée ({cle_lisible}, {coupee})"),
            "aucune mise de côté ni clé déplacée",
        );
    }
}

#[test]
fn rotation_apres_date_reculee_puis_corrigee() {
    let mut e = Essai::neuf();
    let dossier = regler(&mut e, "Sauvegardes");
    let faire = |e: &Essai| {
        e.dossier
            .sauvegarde_automatique(&Suivi::default())
            .unwrap()
            .unwrap()
    };
    let avant: Vec<PathBuf> = (0..8).map(|_| faire(&e)).collect();
    DATE_FAUSSE.set(Some("20010101-000000"));
    let recul: Vec<PathBuf> = (0..5).map(|_| faire(&e)).collect();
    DATE_FAUSSE.set(None);
    let apres = faire(&e);
    assert!(
        recul.iter().chain([&apres]).all(|f| f.exists()),
        "{:?}",
        noms(&dossier)
    );
    assert_eq!(avant.iter().filter(|f| f.exists()).count(), 4);
    assert!(avant[4..].iter().all(|f| f.exists()));
    constat(
        "date reculée puis corrigée, rotation",
        "les plus anciennes en vrai partent, pas celles du recul",
    );
}
