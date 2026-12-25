//! Droit d'exporter à l'écran : le même parcours joué par le pilote pour Saisie
//! puis pour Consultation. Le pilote n'existe qu'en mode debug.
#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use compta_stockage::{Depot, NouvelUtilisateur, Role, Suivi, demonstration};

const MDP: &str = "essai-voltania-2027";

/// Ouvre la balance puis le bilan, clique où « Exporter » se trouve puis où le
/// menu propose PDF ; rend le dossier du pilote.
fn parcours(racine: &Path, identifiant: &str) -> PathBuf {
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
        // Balance.
        "clic 73 336",
        "attendre 2000",
        "image livres",
        "clic 1127 117",
        "attendre 800",
        "image livres-clic",
        "clic 1090 157",
        "attendre 3000",
        // États financiers, sur le bilan.
        "clic 81 612",
        "attendre 2500",
        "image etats",
        "clic 1127 117",
        "attendre 800",
        "image etats-clic",
        "clic 1090 157",
        "attendre 3000",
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
    // Pour relire les images.
    if let Some(sortie) = std::env::var_os("COMPTA_PLANCHE") {
        for chemin in fichiers(&pilote, "png") {
            let nom = chemin.file_name().unwrap().to_string_lossy();
            let nom = format!("{identifiant}-{nom}");
            std::fs::copy(&chemin, Path::new(&sortie).join(nom)).unwrap();
        }
    }
    pilote
}

fn fichiers(dossier: &Path, extension: &str) -> Vec<PathBuf> {
    std::fs::read_dir(dossier)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|c| c.extension().is_some_and(|x| x == extension))
        .collect()
}

/// Le bouton « Exporter » est plein, de la couleur principale (un bleu) : on la
/// lit dans son coin, à gauche du mot.
fn bouton_montre(dossier: &Path, image: &str) -> bool {
    let fichier = std::fs::File::open(dossier.join(format!("{image}.png"))).unwrap();
    let mut lecteur = png::Decoder::new(std::io::BufReader::new(fichier))
        .read_info()
        .unwrap();
    let mut octets = vec![0; lecteur.output_buffer_size().unwrap()];
    let largeur = lecteur.next_frame(&mut octets).unwrap().width as usize;
    let rang = (108 * largeur + 1097) * 3;
    let (rouge, bleu) = (octets[rang], octets[rang + 2]);
    bleu > rouge.saturating_add(50)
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

    let saisie = parcours(&racine, "saisie");
    let lecture = parcours(&racine, "lecture");
    // Consultation : le menu s'ouvre, et chaque écran produit son PDF.
    let mut produits: Vec<String> = fichiers(&lecture, "pdf")
        .iter()
        .map(|c| c.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    produits.sort();
    assert_eq!(produits.len(), 2, "{produits:?}");
    assert!(produits[0].starts_with("balance"), "{produits:?}");
    assert!(produits[1].starts_with("bilan"), "{produits:?}");

    // Saisie : aucun fichier, et pas de bouton là où Consultation a le sien.
    assert_eq!(fichiers(&saisie, "pdf"), Vec::<PathBuf>::new());
    for ecran in ["livres", "etats"] {
        assert!(bouton_montre(&lecture, ecran), "{ecran}");
        assert!(!bouton_montre(&saisie, ecran), "{ecran}");
    }
    let _ = std::fs::remove_dir_all(&racine);
}
