//! Droit d'exporter à l'écran : le même parcours joué par le pilote pour Saisie
//! puis pour Consultation. Le pilote n'existe qu'en mode debug.
#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use compta_stockage::{Depot, NouvelUtilisateur, Role, Suivi, demonstration};

const MDP: &str = "essai-voltania-2027";

/// Ouvre la balance puis le bilan et clique où « Exporter » se trouve, format
/// PDF compris ; rend les fichiers PDF produits.
fn parcours(racine: &Path, identifiant: &str) -> Vec<PathBuf> {
    let (donnees, pilote) = (racine.join("donnees"), racine.join(identifiant));
    std::fs::create_dir_all(&pilote).unwrap();
    let ordres = [
        "taille 1200 791",
        "attendre 3000",
        &format!("texte {identifiant}"),
        "touche Tab",
        &format!("texte {MDP}"),
        "touche Entree",
        "attendre 5000",
        "image accueil",
        "clic 73 338",
        "attendre 1500",
        "image livre",
        "fin",
    ]
    .join("\n");
    std::fs::write(pilote.join("ordres.txt"), ordres + "\n").unwrap();
    let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
        .env("COMPTA_DONNEES", &donnees)
        .env("COMPTA_ESSAI_PILOTE", &pilote)
        .env_remove("COMPTA_ESSAI_PAGE")
        .spawn()
        .unwrap();
    // Borne large : la CI Windows est lente par moments.
    let depart = Instant::now();
    while enfant.try_wait().unwrap().is_none() {
        if depart.elapsed() > Duration::from_secs(600) {
            let _ = enfant.kill();
            panic!("le pilote n'a pas fini en 10 minutes");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let fichiers: Vec<PathBuf> = std::fs::read_dir(&pilote)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    if let Some(sortie) = std::env::var_os("COMPTA_PLANCHE") {
        for chemin in fichiers.iter().filter(|c| c.extension().is_some_and(|x| x == "png")) {
            let nom = format!("{identifiant}-{}", chemin.file_name().unwrap().to_string_lossy());
            std::fs::copy(chemin, Path::new(&sortie).join(nom)).unwrap();
        }
    }
    fichiers
        .into_iter()
        .filter(|c| c.extension().is_some_and(|x| x == "pdf"))
        .collect()
}

#[test]
fn saisie_n_a_pas_de_bouton_exporter() {
    let racine = std::env::temp_dir().join(format!("compta droit é {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&racine);
    let donnees = racine.join("donnees");
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::write(
        donnees.join("affichage.json"),
        r#"{"mode":1,"animations":false,"couleur":0,"navigation":1}"#,
    )
    .unwrap();
    let depot = Depot::new(&donnees);
    let (mut dossier, admin) =
        demonstration::creer(&depot, "demonstration", MDP, 60, &Suivi::default()).unwrap();
    for (identifiant, role) in [("saisie", Role::Saisie), ("lecture", Role::Consultation)] {
        let nouveau = NouvelUtilisateur {
            nom_complet: "Compte d'essai".into(),
            identifiant: identifiant.into(),
            mot_de_passe: MDP.into(),
            role,
        };
        dossier.creer_utilisateur(&admin, &nouveau).unwrap();
    }
    drop(dossier);

    parcours(&racine, "saisie");
    parcours(&racine, "lecture");
    let _ = std::fs::remove_dir_all(&racine);
}
