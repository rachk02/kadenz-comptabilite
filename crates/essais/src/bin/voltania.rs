//! `cargo run -p compta-essais --bin voltania -- <dossier à créer>`

use std::path::PathBuf;
use std::process::ExitCode;

use chrono as _;
use compta_domaine as _;
use compta_editions as _;
use compta_etats as _;
use compta_import as _;
use compta_plan as _;
use compta_stockage as _;
use serde_json as _;

use compta_essais::voltania;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let (Some(cible), None) = (arguments.next(), arguments.next()) else {
        eprintln!("Usage : voltania <dossier à créer>");
        return ExitCode::FAILURE;
    };
    match voltania::creer_dans(&PathBuf::from(cible)) {
        Ok(racine) => {
            println!("Dossier « {} » créé.", voltania::RAISON_SOCIALE);
            println!("Identifiant : {}", voltania::IDENTIFIANT);
            println!("Mot de passe : {}", voltania::MOT_DE_PASSE);
            println!("Pour l'ouvrir (PowerShell), avant de lancer l'application :");
            println!("  $env:COMPTA_DONNEES = '{}'", racine.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
