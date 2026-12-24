//! Dossier des données de l'application sur ce poste, et journal des erreurs.
//!
//! `COMPTA_DONNEES` le remplace par un autre dossier : essais et captures ne
//! touchent jamais les données réelles.

use std::io::Write;
use std::path::PathBuf;

use crate::produit;

/// Taille au-delà de laquelle erreurs.log repart de zéro.
const TAILLE_MAX: u64 = 1_048_576;

pub(crate) fn dossier() -> PathBuf {
    if let Some(chemin) = std::env::var_os("COMPTA_DONNEES").filter(|v| !v.is_empty()) {
        return PathBuf::from(chemin);
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(produit::DOSSIER)
}

/// Détail technique d'une erreur, gardé hors de l'écran dans erreurs.log. Les
/// erreurs d'écriture sont ignorées.
pub(crate) fn consigner_erreur(detail: &str) {
    if cfg!(test) {
        return;
    }
    let dossier = dossier();
    if std::fs::create_dir_all(&dossier).is_err() {
        return;
    }
    let chemin = dossier.join("erreurs.log");
    let trop_gros = std::fs::metadata(&chemin).is_ok_and(|m| m.len() > TAILLE_MAX);
    let ouverture = std::fs::OpenOptions::new()
        .create(true)
        .append(!trop_gros)
        .write(true)
        .truncate(trop_gros)
        .open(&chemin);
    if let Ok(mut fichier) = ouverture {
        let horodatage = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(fichier, "[{horodatage}] {detail}");
    }
}
