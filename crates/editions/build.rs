//! Polices des PDF, comme `compta-app` : ABC Diatype (licence commerciale, hors
//! dépôt) prise dans `KADENZ_POLICES` ou la copie de Kadenz de ce PC ; absente
//! (CI), Inter (licence OFL, `app/ui/polices`).

use std::path::PathBuf;

const DOSSIER_PAR_DEFAUT: &str = r"C:\Users\rachk\dev\kadenz-interface\crates\app\ui\polices";
const DIATYPE: [&str; 2] = ["ABCDiatype-Regular.otf", "ABCDiatype-Bold.otf"];
const INTER: [&str; 2] = ["Inter-Regular.ttf", "Inter-Bold.ttf"];

fn main() {
    println!("cargo:rerun-if-env-changed=KADENZ_POLICES");
    println!("cargo:rerun-if-changed=build.rs");
    let sortie = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dossier = std::env::var_os("KADENZ_POLICES")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DOSSIER_PAR_DEFAUT));
    let diatype = DIATYPE.iter().all(|nom| dossier.join(nom).is_file());
    let (source, fichiers) = if diatype {
        (dossier, DIATYPE)
    } else {
        (PathBuf::from("../app/ui/polices"), INTER)
    };
    for (nom, cible) in fichiers.iter().zip(["texte.police", "gras.police"]) {
        let chemin = source.join(nom);
        println!("cargo:rerun-if-changed={}", chemin.display());
        std::fs::copy(&chemin, sortie.join(cible)).expect("copie d'une police");
    }
}
