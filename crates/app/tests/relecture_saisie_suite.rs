//! Relecture : modèles, recherche au brouillard et pièces jointes, joués au pilote : la base
//! est relue après la fermeture. Dossier fictif. Le pilote n'existe qu'en mode
//! debug.
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use compta_domaine::{CodeExercice, Monnaie, Pays};
use compta_stockage::{Depot, Fiche, NouveauDossier, NouvelUtilisateur, Role, Systeme};

const MDP: &str = "essai-voltania-2027";
const SAISIR: &str = "clic 120 130";
const BROUILLARD: &str = "clic 120 164";

#[test]
fn un_fichier_non_joint_ne_laisse_pas_valider_sans_lui() {
    let racine: PathBuf =
        std::env::temp_dir().join(format!("compta relecture é {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&racine);
    let (donnees, pilote) = (racine.join("donnees"), racine.join("pilote"));
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::create_dir_all(&pilote).unwrap();
    std::fs::write(
        donnees.join("affichage.json"),
        r#"{"mode":1,"animations":false,"couleur":0,"navigation":1}"#,
    )
    .unwrap();
    // Une copie laissée par un arrêt brutal : effacée au démarrage.
    let reste = donnees.join("pieces-ouvertes").join("9");
    std::fs::create_dir_all(&reste).unwrap();
    std::fs::write(reste.join("ancien.pdf"), b"ancien").unwrap();
    let joint = racine.join("Reçu « Œuvre » n°1.pdf");
    let contenu = "pièce d'essai : électricité, 150 000 F".as_bytes();
    std::fs::write(&joint, contenu).unwrap();

    let depot = Depot::new(&donnees);
    let monnaie = Monnaie::nouvelle("XOF", "F CFA").unwrap();
    let dossier = depot
        .creer(&NouveauDossier {
            fiche: Fiche {
                raison_sociale: "Voltania Génie Électrique SARL".into(),
                forme_juridique: "SARL".into(),
                adresse: String::new(),
                immatriculation: String::new(),
                numero_fiscal: String::new(),
            },
            pays: Pays::nouveau("BF", "Burkina Faso", monnaie).unwrap(),
            systeme: Systeme::Normal,
            exercice: CodeExercice::nouveau("2027").unwrap(),
            debut: NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
            fin: NaiveDate::from_ymd_opt(2027, 12, 31).unwrap(),
            administrateur: NouvelUtilisateur {
                nom_complet: "Administratrice d'essai".into(),
                identifiant: "essai".into(),
                mot_de_passe: MDP.into(),
                role: Role::Administrateur,
            },
        })
        .unwrap();
    let identifiant = dossier.identifiant().to_string();
    drop(dossier);
    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let comptes: Vec<String> = dossier
        .comptes(&admin)
        .unwrap()
        .into_iter()
        .filter(|c| c.detail && !c.ferme)
        .map(|c| c.numero.as_str().to_string())
        .step_by(97)
        .collect();
    drop(dossier);

    let mut ordres: Vec<String> = Vec::new();
    let mut o = |t: &str| ordres.push(t.into());
    o("taille 1200 791");
    o("attendre 3000");
    o("texte essai");
    o("touche Tab");
    o(&format!("texte {MDP}"));
    o("touche Entree");
    o("attendre 5000");
    o(SAISIR);
    o("attendre 1500");
    o("texte VT");
    o("touche Entree");
    o("attendre 200");
    o("texte 05032027");
    o("touche Entree");
    o("texte F-1");
    o("touche Entree");
    o("texte Loyer");
    o("touche Entree");
    o("touche Entree");
    o(&format!("texte {}", comptes[0]));
    o("touche Entree");
    o("texte 150 000");
    o("touche Entree");
    o(&format!("texte {}", comptes[1]));
    o("touche Entree");
    o("attendre 200");
    o("touche Entree");
    o("attendre 200");
    o("ctrl s");
    o("attendre 1500");
    o(BROUILLARD);
    o("attendre 1500");
    o("touche Entree");
    o("attendre 1500");
    o("ctrl j");
    o("attendre 1000");
    o("image choisie");
    o("attendre 4000");
    o(BROUILLARD);
    o("attendre 1500");
    o("ctrl a");
    o("attendre 800");
    o("ctrl s");
    o("attendre 600");
    o("touche Tab");
    o("touche Entree");
    o("attendre 3000");
    o("image premier-refus");
    // Second essai, comme le ferait quelqu'un qui relance.
    o("clic 1089 117");
    o("attendre 600");
    o("touche Tab");
    o("touche Entree");
    o("attendre 3000");
    o("image second");
    o("fin");
    std::fs::write(pilote.join("ordres.txt"), ordres.join("\n") + "\n").unwrap();

    let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
        .env("COMPTA_DONNEES", &donnees)
        .env("COMPTA_ESSAI_PILOTE", &pilote)
        .env("COMPTA_ESSAI_FICHIER", &joint)
        .env_remove("COMPTA_ESSAI_PAGE")
        .spawn()
        .unwrap();
    let depart = Instant::now();
    while enfant.try_wait().unwrap().is_none() {
        // Le fichier choisi disparaît avant la validation (clé retirée, déplacé).
        if pilote.join("choisie.png").exists() {
            let _ = std::fs::remove_file(&joint);
        }
        if depart.elapsed() > Duration::from_secs(600) {
            let _ = enfant.kill();
            panic!("le pilote n'a pas fini en 10 minutes");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if let Some(sortie) = std::env::var_os("COMPTA_PLANCHE") {
        for entree in std::fs::read_dir(&pilote).unwrap().flatten() {
            if entree.path().extension().is_some_and(|x| x == "png") {
                std::fs::copy(
                    entree.path(),
                    PathBuf::from(&sortie).join(entree.file_name()),
                )
                .unwrap();
            }
        }
    }
    assert!(!joint.exists(), "le fichier devait être effacé par l'essai");
    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let ecritures = dossier.ecritures_apres(&admin, 0, 10).unwrap();
    assert!(
        ecritures.is_empty(),
        "validée sans la pièce choisie : {} écriture(s), pièce 1 = {:?}",
        ecritures.len(),
        dossier.contenu_piece(&admin, 1).map(|p| p.0)
    );
}
