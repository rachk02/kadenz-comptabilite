//! Modèles, recherche au brouillard et pièces jointes, joués au pilote : la base
//! est relue après la fermeture. Dossier fictif. Le pilote n'existe qu'en mode
//! debug.
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use compta_domaine::{CodeExercice, Monnaie, Pays};
use compta_stockage::{Depot, Fiche, NouveauDossier, NouvelUtilisateur, Role, Suivi, Systeme};

const MDP: &str = "essai-voltania-2027";
const SAISIR: &str = "clic 120 130";
const BROUILLARD: &str = "clic 120 164";

#[test]
fn modele_recherche_et_piece_jointe_au_pilote() {
    let racine: PathBuf =
        std::env::temp_dir().join(format!("compta modèles é {}", std::process::id()));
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
    o("texte Loyer de l'atelier « Sœur » n°1");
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
    o("ctrl j");
    o("attendre 800");
    o("image piece-choisie");
    // Menu « … » puis « Enregistrer comme modèle ».
    o("clic @MENU");
    o("attendre 400");
    o("image menu");
    o("clic @ENTREE");
    o("attendre 500");
    o("image nom");
    o("texte ");
    o("touche Entree");
    o("attendre 1000");
    o("image modele-garde");
    o("ctrl s");
    o("attendre 1500");
    o("image enregistree");
    o("clic @ONGLET");
    o("attendre 1000");
    o("image modeles");
    o("touche Entree");
    o("attendre 1000");
    o("image applique");
    o("texte F-2");
    o("ctrl s");
    o("attendre 1500");
    // La première pièce se reprend : sa pièce jointe est là et s'ouvre.
    o(BROUILLARD);
    o("attendre 1500");
    o("ctrl f");
    o("texte f-2");
    o("attendre 800");
    o("image recherche");
    // Sous la recherche, « tout choisir » ne prend que les réponses.
    o("touche Entree");
    o("ctrl a");
    o("attendre 800");
    o("image recherche-choisie");
    o("ctrl f");
    o("touche Echap");
    o("attendre 800");
    o("touche Haut");
    o("touche Entree");
    o("attendre 1500");
    o("image reprise");
    o("clic @PIECE");
    o("attendre 3000");
    o(BROUILLARD);
    o("attendre 1500");
    o("ctrl a");
    o("attendre 800");
    o("ctrl s");
    o("attendre 500");
    o("image confirmation");
    o("touche Tab");
    o("touche Entree");
    o("attendre 3000");
    o("image validees");
    o("fin");
    let place = |nom: &str, defaut: &str| std::env::var(nom).unwrap_or_else(|_| defaut.into());
    let ordres = (ordres.join("\n") + "\n")
        .replace("@MENU", &place("P_MENU", "1150 117"))
        .replace("@ENTREE", &place("P_ENTREE", "1020 163"))
        .replace("@ONGLET", &place("P_ONGLET", "376 159"))
        .replace("@PIECE", &place("P_PIECE", "472 420"));
    std::fs::write(pilote.join("ordres.txt"), ordres).unwrap();

    let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
        .env("COMPTA_DONNEES", &donnees)
        .env("COMPTA_ESSAI_PILOTE", &pilote)
        .env("COMPTA_ESSAI_FICHIER", &joint)
        .env_remove("COMPTA_ESSAI_PAGE")
        .spawn()
        .unwrap();
    let ouverte = donnees
        .join("pieces-ouvertes")
        .join("1")
        .join(joint.file_name().unwrap());
    let mut copie_vue = false;
    let depart = Instant::now();
    while enfant.try_wait().unwrap().is_none() {
        copie_vue |= std::fs::read(&ouverte).is_ok_and(|lu| lu == contenu);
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

    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let modeles = dossier.modeles(&admin).unwrap();
    assert_eq!(modeles.len(), 1, "un modèle");
    assert_eq!(modeles[0].lignes.len(), 2);
    let ecritures = dossier.ecritures_apres(&admin, 0, 10).unwrap();
    assert_eq!(ecritures.len(), 2, "deux écritures validées");
    let references: Vec<&str> = ecritures
        .iter()
        .map(|e| e.donnees().reference_piece.as_str())
        .collect();
    assert_eq!(references, ["F-1", "F-2"]);
    assert_eq!(ecritures[0].donnees().lignes, ecritures[1].donnees().lignes);
    assert_eq!(ecritures[1].donnees().libelle, modeles[0].libelle);
    let (nom, lu) = dossier.contenu_piece(&admin, 1).unwrap();
    assert_eq!(nom, "Reçu « Œuvre » n°1.pdf");
    assert_eq!(lu, contenu);
    dossier.verifier(&admin, &Suivi::default()).unwrap();
    drop(dossier);
    assert!(copie_vue, "la pièce ouverte est copiée le temps de la lire");
    assert!(
        !donnees.join("pieces-ouvertes").exists(),
        "aucune copie ne reste"
    );
    let _ = std::fs::remove_dir_all(&racine);
}
