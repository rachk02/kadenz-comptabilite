//! Seconde relecture de b540deb : essais non commités.

use std::process::Command;

use super::*;

#[test]
fn coupure_apres_cle_neuve_puis_restauration_directe() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let chemin = e.dossier.chemin().to_owned();
    let identifiant = e.dossier.identifiant().to_owned();
    let (racine, depot) = (e.racine, e.depot);
    e.dossier.fermer().unwrap();
    fs::write(chemin_cle(&chemin), b"protegee ailleurs").unwrap();
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args([
        "essais::robustesse::enfant",
        "--exact",
        "--ignored",
        "--nocapture",
    ])
    .env("COMPTA_SCENARIO", "restauration")
    .env("COMPTA_RACINE", &racine.0)
    .env("COMPTA_DOSSIER", &identifiant)
    .env("COMPTA_COPIE", &copie)
    .env("COMPTA_COUPURE", "echange_cle");
    assert!(!c.output().unwrap().status.success());
    assert!(!chemin.exists());
    depot
        .restaurer(&copie, MDP_SAUVEGARDE, None, &Suivi::default())
        .unwrap();
    depot
        .ouvrir(&identifiant)
        .map(|_| ())
        .expect("restauré mais illisible");
}

#[test]
fn ordre_abime_la_rotation_reprend() {
    let mut e = Essai::neuf();
    let emplacement = e.racine.0.join("Sauvegardes");
    let dossier = e
        .dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    fs::write(
        e.dossier.chemin().with_file_name("sauvegarde.ordre"),
        [0xff, 0xfe, 0x80],
    )
    .unwrap();
    for _ in 0..14 {
        e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    }
    assert_eq!(fs::read_dir(dossier).unwrap().count(), 10);
}

#[test]
fn sauvegarde_recente_d_un_autre_poste_gardee() {
    let mut e = Essai::neuf();
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let mut faites = Vec::new();
    for _ in 0..10 {
        faites.push(
            e.dossier
                .sauvegarde_automatique(&Suivi::default())
                .unwrap()
                .unwrap(),
        );
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
    // Faite à l'instant par un autre poste : absente de l'ordre local.
    let autre = faites[0].with_file_name(format!(
        "compta-{}-auto-{}.kcs",
        e.dossier.identifiant(),
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    fs::copy(&faites[9], &autre).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    e.dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
    assert!(
        autre.exists(),
        "la plus récente après la neuve est partie, {} anciennes restent",
        faites.iter().filter(|f| f.exists()).count()
    );
}

#[test]
fn apercu_d_une_base_abimee_reste_possible() {
    let mut e = Essai::neuf();
    for i in 0..40 {
        e.valider(&format!("FAC-{i}"), 100);
    }
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let chemin = e.dossier.chemin().to_owned();
    let (_racine, depot) = (e.racine, e.depot);
    e.dossier.fermer().unwrap();
    let saine = fs::read(&chemin).unwrap();
    let mut refus = std::collections::BTreeMap::<String, Vec<String>>::new();
    let mut essayer = |nom: String, octets: &[u8]| {
        for s in ["-wal", "-shm", "-journal"] {
            let mut f = chemin.clone().into_os_string();
            f.push(s);
            let _ = fs::remove_file(f);
        }
        fs::write(&chemin, octets).unwrap();
        if let Err(err) = depot.apercu_restauration(&copie, MDP_SAUVEGARDE, None) {
            refus
                .entry(format!("{err} / {err:?}"))
                .or_default()
                .push(nom);
        }
    };
    let pages = saine.len() / 4096;
    for p in 0..pages {
        let mut o = saine.clone();
        o[p * 4096 + 100..p * 4096 + 200].fill(0x5a);
        essayer(format!("page {p}"), &o);
        essayer(format!("tronquée à {p} pages"), &saine[..p * 4096]);
        essayer(
            format!("tronquée à {p} pages et demie"),
            &saine[..p * 4096 + 2000],
        );
    }
    println!("pages {pages}");
    for (e, qui) in &refus {
        println!(
            "REFUS {e} : {} cas, ex. {:?}",
            qui.len(),
            &qui[..qui.len().min(5)]
        );
    }
    assert!(refus.is_empty());
}
