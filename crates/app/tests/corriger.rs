//! « Corriger » une écriture validée, joué au pilote : fiche, confirmation,
//! saisie de l'écriture exacte, liens. La base est relue après la fermeture.
//! Dossier fictif. Le pilote n'existe qu'en mode debug.
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use compta_domaine::{Brouillard, CodeExercice, Ligne, Monnaie, Montant, Pays, Sens};
use compta_stockage::{Depot, Fiche, NouveauDossier, NouvelUtilisateur, Role, Suivi, Systeme};

const MDP: &str = "essai-voltania-2027";

#[test]
fn corriger_une_ecriture_au_pilote() {
    let racine: PathBuf =
        std::env::temp_dir().join(format!("compta corriger é {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&racine);
    let (donnees, pilote) = (racine.join("donnees"), racine.join("pilote"));
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::create_dir_all(&pilote).unwrap();
    std::fs::write(
        donnees.join("affichage.json"),
        r#"{"mode":1,"animations":false,"couleur":0,"navigation":1}"#,
    )
    .unwrap();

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
    let comptes: Vec<_> = dossier
        .comptes(&admin)
        .unwrap()
        .into_iter()
        .filter(|c| c.detail && !c.ferme)
        .map(|c| c.numero)
        .step_by(97)
        .collect();
    let lignes = vec![
        Ligne::new(comptes[0].clone(), Sens::Debit, Montant::new(1_500_000)),
        Ligne::new(comptes[1].clone(), Sens::Credit, Montant::new(1_500_000)),
    ];
    let saisie = Brouillard {
        journal: "VT".into(),
        date_valeur: NaiveDate::from_ymd_opt(2027, 3, 5),
        reference_piece: "F-1".into(),
        libelle: "Câblage de l'atelier « Sœur », tableau général n° 1".into(),
        origine: "Saisie manuelle".into(),
        auteur: String::new(),
        lignes: lignes.clone(),
    };
    let id = dossier
        .enregistrer_brouillon(&admin, None, &saisie)
        .unwrap();
    dossier
        .joindre_piece(&admin, id, "Reçu « Œuvre » n°1.pdf", b"piece")
        .unwrap();
    let sorts = dossier
        .valider_brouillons(&admin, &[id], &Suivi::default())
        .unwrap();
    assert!(sorts[0].1.is_ok());
    drop(dossier);

    let mut ordres: Vec<String> = Vec::new();
    let mut o = |t: &str| ordres.push(t.into());
    let deux_tailles = |o: &mut dyn FnMut(&str), nom: &str| {
        for (l, h) in [(1024, 700), (1600, 900)] {
            o(&format!("taille {l} {h}"));
            o("attendre 700");
            o(&format!("image {nom}-{l}x{h}"));
        }
        o("taille 1200 791");
        o("attendre 700");
    };
    o("taille 1200 791");
    o("attendre 3000");
    o("texte essai");
    o("touche Tab");
    o(&format!("texte {MDP}"));
    o("touche Entree");
    o("attendre 5000");
    o("clic @JOURNAUX");
    o("attendre 2000");
    o("image journal");
    o("clic @ORIGINE");
    o("attendre 1500");
    deux_tailles(&mut o, "fiche");
    o("clic @CORRIGER");
    o("attendre 500");
    deux_tailles(&mut o, "confirmation");
    // Le clavier commence sur « Revenir ».
    o("touche Tab");
    o("double-entree");
    o("attendre 3000");
    deux_tailles(&mut o, "exacte");
    // Une origine trop longue se lit entière, au clavier puis au survol.
    o("taille 1024 700");
    o("attendre 700");
    o("clic 917 220");
    o("ctrl a");
    o("texte Rectifie la facture de l'atelier « Sœur »");
    o("attendre 500");
    o("image origine-focus");
    o("touche Tab");
    o("attendre 500");
    o("survol 917 220");
    o("attendre 500");
    o("image origine-survol");
    o("clic 917 220");
    o("ctrl a");
    o("texte Rectifie VT n° 1");
    o("touche Tab");
    o("survol 500 600");
    o("taille 1200 791");
    o("attendre 700");
    // L'écriture exacte se valide depuis le brouillard.
    o("clic @BROUILLARD");
    o("attendre 1500");
    o("ctrl a");
    o("attendre 800");
    o("ctrl s");
    o("attendre 500");
    o("touche Tab");
    o("touche Entree");
    o("attendre 3000");
    o("clic @JOURNAUX");
    o("attendre 2000");
    o("clic @ORIGINE");
    o("attendre 1500");
    deux_tailles(&mut o, "corrigee");
    o("survol @CORRIGER");
    o("attendre 500");
    o("image refus");
    o("clic @NEGATIF");
    o("attendre 1500");
    deux_tailles(&mut o, "negatif");
    o("clic @EXACTE");
    o("attendre 1500");
    deux_tailles(&mut o, "remplacante");
    o("fin");
    let place = |nom: &str, defaut: &str| std::env::var(nom).unwrap_or_else(|_| defaut.into());
    let ordres = (ordres.join("\n") + "\n")
        .replace("@JOURNAUX", &place("P_JOURNAUX", "80 268"))
        .replace("@BROUILLARD", &place("P_BROUILLARD", "80 164"))
        .replace("@EXACTE", &place("P_EXACTE", "500 465"))
        .replace("@ORIGINE", &place("P_ORIGINE", "500 305"))
        .replace("@NEGATIF", &place("P_NEGATIF", "500 385"))
        .replace("@CORRIGER", &place("P_CORRIGER", "885 319"));
    std::fs::write(pilote.join("ordres.txt"), ordres).unwrap();

    let mut enfant = Command::new(place("COMPTA_EXE", env!("CARGO_BIN_EXE_compta-app")))
        .env("COMPTA_DONNEES", &donnees)
        .env("COMPTA_ESSAI_PILOTE", &pilote)
        .env_remove("COMPTA_ESSAI_PAGE")
        .spawn()
        .unwrap();
    let depart = Instant::now();
    while enfant.try_wait().unwrap().is_none() {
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
    let ecritures = dossier.ecritures_apres(&admin, 0, 10).unwrap();
    assert_eq!(ecritures.len(), 3, "l'originale, une correction, l'exacte");
    assert!(ecritures[1].est_correction());
    assert_eq!(ecritures[2].donnees().lignes, lignes);
    assert_eq!(ecritures[2].donnees().origine, "Rectifie VT n° 1");
    assert_eq!(dossier.brouillons(&admin, 0, 10).unwrap().total, 0);
    // La pièce reste à l'originale et suit l'écriture exacte.
    for e in [&ecritures[0], &ecritures[2]] {
        let pieces = dossier.pieces_de_l_ecriture(&admin, &e.reference());
        assert_eq!(pieces.unwrap().len(), 1);
    }
    dossier.verifier(&admin, &Suivi::default()).unwrap();
    drop(dossier);
    let _ = std::fs::remove_dir_all(&racine);
}
