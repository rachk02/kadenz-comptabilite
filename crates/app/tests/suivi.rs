//! Lettrage et banque joués par le pilote sur un dossier fictif, puis la base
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

fn jouer(donnees: &Path, pilote: &Path, ordres: &[String]) {
    std::fs::write(pilote.join("ordres.txt"), ordres.join("\n") + "\n").unwrap();
    let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
        .env("COMPTA_DONNEES", donnees)
        .env("COMPTA_ESSAI_PILOTE", pilote)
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
    std::fs::write(
        donnees.join("affichage.json"),
        format!(r#"{{"mode":{mode},"animations":false,"couleur":0,"navigation":1}}"#),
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
        "Date;Libellé;Montant\n20/03/2027;Virement reçu;150 000\n",
    )
    .unwrap();

    let mut ordres: Vec<String> = vec![
        "taille 1200 791".into(),
        "attendre 3000".into(),
        "texte essai".into(),
        "touche Tab".into(),
        format!("texte {MDP}"),
        "touche Entree".into(),
        "attendre 5000".into(),
    ];
    let suite = std::env::var("COMPTA_ORDRES").unwrap_or_else(|_| "image accueil".into());
    ordres.extend(
        suite
            .split('|')
            .map(|o| o.replace("{releve}", &releve.to_string_lossy())),
    );
    ordres.push("fin".into());
    jouer(&donnees, &pilote, &ordres);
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
    let _ = std::fs::remove_dir_all(&racine);
}
