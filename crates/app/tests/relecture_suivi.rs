//! Relecture contradictoire : captures du Suivi avec noms longs et grands montants,
//! et retrait d'un relevé après un nouveau choix du compte.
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
fn captures_de_relecture() {
    let Some(sortie) = std::env::var_os("COMPTA_PLANCHE") else {
        return;
    };
    let racine: PathBuf =
        std::env::temp_dir().join(format!("compta relu é {}", std::process::id()));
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
    let dossier = depot
        .creer(&demonstration::nouveau_dossier("essai", MDP).unwrap())
        .unwrap();
    let identifiant = dossier.identifiant().to_string();
    drop(dossier);
    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let client = compte(&dossier, &admin, "411");
    let vente = compte(&dossier, &admin, "701");
    let comptes: Vec<NumeroCompte> = (1..=4)
        .map(|i| NumeroCompte::nouveau(&format!("{}{i}", client.as_str())).unwrap())
        .collect();
    for c in &comptes {
        dossier.ajouter_compte(&admin, c, "Client fictif").unwrap();
    }
    let fiche = compta_stockage::FicheTiers {
        nom: "Société Voltanienne d'Électrification Rurale et de Maintenance Industrielle".into(),
        actif: true,
        ..Default::default()
    };
    dossier
        .enregistrer_tiers(&admin, None, &fiche, &comptes)
        .unwrap();
    let pieces: Vec<Brouillard> = [(1, 5), (2, 5), (3, 5), (4, 15)]
        .iter()
        .zip(&comptes)
        .map(|(&(m, j), c)| {
            piece(
                "OD",
                jour(m, j),
                "FACTURE-2027-000123456",
                "Fourniture et pose d'un tableau général basse tension, atelier de Voltania",
                1_234_567_890,
                c,
                &vente,
            )
        })
        .collect();
    dossier.valider(&admin, &pieces, &Suivi::default()).unwrap();
    drop(dossier);

    let releve = racine.join("relevé avril.csv");
    std::fs::write(
        &releve,
        "Date;Libellé;Référence;Montant\n20/04/2027;Virement reçu de la société voltanienne d'électrification rurale;VIR-2027-000987654321;1 234 567 890\n",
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
        // Banque : import puis nouveau choix du même compte.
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
        "clic 373 287",
        "texte 0",
        "clic 601 287",
        "texte 1 234 567 890",
        "attendre 1500",
        "image r-apercu",
        "clic 1128 117",
        "attendre 800",
        "touche Entree",
        "attendre 2500",
        "image r-importe",
        "clic 450 159",
        "attendre 800",
        "image r-retirer-present",
        "clic 500 201",
        "ctrl a",
        "texte 521",
        "touche Entree",
        "attendre 1500",
        "image r-retirer-disparu",
        // Tiers : liste et fiche.
        "clic 74 440",
        "attendre 1200",
        "image r-tiers",
        "clic 350 290",
        "attendre 1500",
        "image r-tiers-fiche",
        "clic 826 171",
        "attendre 1000",
        "image r-tiers-ecritures",
        "clic 758 171",
        "attendre 500",
        "taille 1000 680",
        "attendre 800",
        "image r-tiers-petit",
        "taille 1200 791",
        "attendre 800",
        // Balance âgée.
        "clic 73 474",
        "attendre 1000",
        "clic 448 159",
        "attendre 1500",
        "clic 567 226",
        "ctrl a",
        "texte 30/04/2027",
        "attendre 1500",
        "clic 797 226",
        "ctrl a",
        "texte 30, 60, 90, 120",
        "touche Entree",
        "attendre 1500",
        "image r-agee",
        "taille 1000 680",
        "attendre 800",
        "image r-agee-petit",
        "fin",
    ]
    .iter()
    .map(|o| o.replace("{mdp}", MDP))
    .collect();
    jouer(&donnees, &pilote, &releve, &ordres);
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
    drop(depot);
    let _ = std::fs::remove_dir_all(&racine);
}
