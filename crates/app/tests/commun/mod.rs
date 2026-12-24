//! Lecture des écrans Slint, commune aux essais de design et de mouvement.

use std::path::{Path, PathBuf};

pub fn ui() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ui")
}

/// Fichiers .slint de ui/ : nom et contenu.
pub fn ecrans() -> Vec<(String, String)> {
    std::fs::read_dir(ui())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "slint"))
        .map(|p| {
            let nom = p.file_name().unwrap().to_string_lossy().into_owned();
            (nom, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

/// La ligne sans ses chaînes ni son commentaire.
pub fn code(ligne: &str) -> String {
    let mut sortie = String::new();
    let mut chaine = false;
    let mut c = ligne.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '\\' if chaine => {
                c.next();
            }
            '"' => chaine = !chaine,
            '/' if !chaine && c.peek() == Some(&'/') => break,
            _ if !chaine => sortie.push(x),
            _ => {}
        }
    }
    sortie
}
