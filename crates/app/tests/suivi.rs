//! Lettrage, tiers et banque joués par le pilote sur un dossier fictif, puis la base
//! relue. Le pilote n'existe qu'en mode debug.
#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use compta_domaine::{Brouillard, Ligne, Montant, NumeroCompte, Sens};
use compta_stockage::{Depot, Dossier, Suivi, Utilisateur, demonstration};

const MDP: &str = "essai-voltania-2027";

fn jour(m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, j).unwrap()
}

fn compte(d: &Dossier, u: &Utilisateur, prefixe: &str) -> NumeroCompte {
    d.comptes(u)
        .unwrap()
        .into_iter()
        .find(|c| c.detail && !c.ferme && c.numero.as_str().starts_with(prefixe))
        .unwrap()
        .numero
}

fn piece(
    journal: &str,
    date: NaiveDate,
    reference: &str,
    libelle: &str,
    montant: i64,
    debit: &NumeroCompte,
    credit: &NumeroCompte,
) -> Brouillard {
    let ligne = |c: &NumeroCompte, sens| Ligne::new(c.clone(), sens, Montant::new(montant));
    Brouillard {
        journal: journal.into(),
        date_valeur: Some(date),
        reference_piece: reference.into(),
        libelle: libelle.into(),
        origine: "Essai".into(),
        lignes: vec![ligne(debit, Sens::Debit), ligne(credit, Sens::Credit)],
        ..Brouillard::default()
    }
}

fn jouer(donnees: &Path, pilote: &Path, releve: &Path, ordres: &[String]) {
    std::fs::write(pilote.join("ordres.txt"), ordres.join("\n") + "\n").unwrap();
    let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
        .env("COMPTA_DONNEES", donnees)
        .env("COMPTA_ESSAI_PILOTE", pilote)
        .env("COMPTA_ESSAI_FICHIER", releve)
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
}

#[test]
fn lettrage_et_banque_au_pilote() {
    let racine: PathBuf =
        std::env::temp_dir().join(format!("compta suivi é {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&racine);
    let (donnees, pilote) = (racine.join("donnees"), racine.join("pilote"));
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::create_dir_all(&pilote).unwrap();
    let mode = std::env::var("COMPTA_MODE").unwrap_or_else(|_| "1".into());
    let couleur = std::env::var("COMPTA_COULEUR").unwrap_or_else(|_| "0".into());
    std::fs::write(
        donnees.join("affichage.json"),
        format!(r#"{{"mode":{mode},"animations":false,"couleur":{couleur},"navigation":1}}"#),
    )
    .unwrap();

    let depot = Depot::new(&donnees);
    let dossier = depot
        .creer(&demonstration::nouveau_dossier("essai", MDP).unwrap())
        .unwrap();
    let identifiant = dossier.identifiant().to_string();
    drop(dossier);
    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let client = compte(&dossier, &admin, "411");
    let vente = compte(&dossier, &admin, "701");
    let banque = compte(&dossier, &admin, "521");
    let pieces = [
        piece(
            "OD",
            jour(3, 5),
            "FA-001",
            "Câblage « atelier » n° 1",
            150_000,
            &client,
            &vente,
        ),
        piece(
            "OD",
            jour(3, 20),
            "FA-001",
            "Règlement reçu à l'œuvre",
            150_000,
            &banque,
            &client,
        ),
        piece(
            "OD",
            jour(4, 2),
            "FA-002",
            "Dépannage électrique",
            80_000,
            &client,
            &vente,
        ),
    ];
    dossier.valider(&admin, &pieces, &Suivi::default()).unwrap();
    drop(dossier);

    let releve = racine.join("relevé mars.csv");
    std::fs::write(
        &releve,
        "Date;Libellé;Montant\n05/04/2027;Virement reçu;150 000\n",
    )
    .unwrap();

    let ordres: Vec<String> = [
        "taille 1200 791",
        "attendre 3000",
        "texte essai",
        "touche Tab",
        "texte {mdp}",
        "touche Entree",
        "attendre 5000",
        "clic 73 474",
        "attendre 1500",
        "clic 500 226",
        "texte 411",
        "touche Entree",
        "attendre 1500",
        "clic 1040 117",
        "attendre 1500",
        "image proposition",
        "clic 1031 359",
        "attendre 500",
        "touche Entree",
        "attendre 2000",
        "image lettre",
        "clic 277 359",
        "attendre 500",
        "image coche",
        "clic 400 292",
        "attendre 800",
        "image lettrees",
        "clic 1031 359",
        "attendre 500",
        "image delettrer",
        "touche Tab",
        "touche Entree",
        "attendre 2000",
        "image delettre",
        "clic 1040 117",
        "attendre 1500",
        "clic 672 292",
        "attendre 500",
        "image tout",
        "touche Entree",
        "attendre 2000",
        "image accepte",
        "clic 73 440",
        "attendre 1000",
        "clic 1113 117",
        "attendre 800",
        "clic 930 235",
        "texte Sœur Élisabeth Électricité",
        "clic 850 343",
        "texte 411",
        "touche Entree",
        "attendre 500",
        "image fiche",
        "clic 1104 171",
        "attendre 2000",
        "image enregistree",
        "clic 823 171",
        "attendre 800",
        "image ecritures",
        "clic 740 171",
        "attendre 500",
        "clic 930 542",
        "texte x",
        "clic 637 117",
        "attendre 500",
        "image abandon",
        "touche Echap",
        "attendre 500",
        "clic 1127 127",
        "attendre 500",
        "image fermer",
        "touche Echap",
        "attendre 500",
        "clic 383 159",
        "attendre 500",
        "touche Tab",
        "touche Entree",
        "attendre 800",
        "image abandonnee",
        "clic 300 159",
        "attendre 500",
        "clic 73 474",
        "attendre 1000",
        "clic 448 159",
        "attendre 500",
        "clic 567 226",
        "ctrl a",
        "texte 30/04/2027",
        "attendre 1500",
        "image agee",
        "clic 73 508",
        "attendre 1000",
        "clic 500 201",
        "texte 521",
        "touche Entree",
        "attendre 1000",
        "clic 450 159",
        "attendre 500",
        "clic 1040 117",
        "attendre 2500",
        "clic 783 287",
        "attendre 800",
        "image ajuster",
        "clic 783 287",
        "attendre 500",
        "clic 391 375",
        "attendre 1500",
        "clic 373 287",
        "texte 0",
        "clic 601 287",
        "texte 150 000",
        "attendre 1500",
        "image apercu",
        "clic 1128 117",
        "attendre 800",
        "image confirme",
        "touche Entree",
        "attendre 2500",
        "image rapprochement",
        "clic 276 401",
        "clic 276 481",
        "attendre 300",
        "image selection",
        "clic 1131 117",
        "attendre 500",
        "touche Entree",
        "attendre 2500",
        "image pointe",
        "clic 74 440",
        "attendre 1200",
        "clic 350 290",
        "attendre 1200",
        "taille 1000 680",
        "attendre 800",
        "image petit-tiers",
        "taille 1200 791",
        "attendre 800",
        "clic 74 508",
        "attendre 1200",
        "clic 450 159",
        "attendre 800",
        "taille 1000 680",
        "attendre 800",
        "clic 840 117",
        "attendre 2500",
        "image petit-releve",
        "clic 551 287",
        "attendre 800",
        "image petit-ajuster",
        "fin",
    ]
    .iter()
    .map(|o| {
        o.replace("{mdp}", MDP)
            .replace("{releve}", &releve.to_string_lossy())
    })
    .collect();
    jouer(&donnees, &pilote, &releve, &ordres);
    if let Some(sortie) = std::env::var_os("COMPTA_PLANCHE") {
        for e in std::fs::read_dir(&pilote).unwrap() {
            let chemin = e.unwrap().path();
            if chemin.extension().is_some_and(|x| x == "png") {
                std::fs::copy(
                    &chemin,
                    Path::new(&sortie).join(chemin.file_name().unwrap()),
                )
                .unwrap();
            }
        }
    }

    // La base, pas seulement l'écran.
    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let lignes = dossier.lignes_a_lettrer(&admin, &client).unwrap();
    let lettrages: Vec<bool> = lignes.iter().map(|l| l.lettrage.is_some()).collect();
    assert_eq!(lettrages, [true, true, false]);
    assert_eq!(lignes[0].lettrage, lignes[1].lettrage);
    let etat = dossier
        .etat_rapprochement(&admin, &banque, jour(4, 5))
        .unwrap();
    // La réponse JJ/MM a été appliquée : le 5 avril, pas le 4 mai.
    assert_eq!(etat.dernier_mouvement_banque, Some(jour(4, 5)));
    assert!(dossier.lecture_releve(&banque).unwrap().is_some());
    assert!(etat.livres_en_suspens.is_empty(), "pointage absent");
    assert!(etat.banque_en_suspens.is_empty());
    assert_eq!(etat.ecart, Montant::ZERO);
    let fiches = dossier.tiers(&admin).unwrap();
    assert_eq!(fiches.len(), 1, "fiche absente");
    assert_eq!(fiches[0].fiche.nom, "Sœur Élisabeth Électricité");
    assert_eq!(fiches[0].comptes, std::slice::from_ref(&client));
    // La saisie abandonnée à demi n'a rien écrit.
    assert_eq!(fiches[0].fiche.adresse, "");
    drop(dossier);
    let _ = std::fs::remove_dir_all(&racine);
}
