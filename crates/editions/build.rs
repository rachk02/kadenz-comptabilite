//! Polices des PDF, comme `compta-app` : ABC Diatype (licence commerciale, hors
//! dépôt) prise dans `KADENZ_POLICES` ou une copie voisine de Kadenz ; absente
//! (CI), Inter (licence OFL, `app/ui/polices`).

use std::path::PathBuf;

/// La copie de Kadenz voisine du dépôt : à côté de lui, ou dans le dossier `dev`
/// à côté de son dossier parent. Chemins relatifs au crate.
const DOSSIERS_VOISINS: [&str; 2] = [
    "../../../kadenz-interface/crates/app/ui/polices",
    "../../../../dev/kadenz-interface/crates/app/ui/polices",
];
const DIATYPE: [&str; 2] = ["ABCDiatype-Regular.otf", "ABCDiatype-Bold.otf"];
const INTER: [&str; 2] = ["Inter-Regular.ttf", "Inter-Bold.ttf"];

fn main() {
    println!("cargo:rerun-if-env-changed=KADENZ_POLICES");
    println!("cargo:rerun-if-changed=build.rs");
    let sortie = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dossier = std::env::var_os("KADENZ_POLICES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let [a_cote, dans_dev] = DOSSIERS_VOISINS.map(PathBuf::from);
            if a_cote.is_dir() { a_cote } else { dans_dev }
        });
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
