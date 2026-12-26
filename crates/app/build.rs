//! Interface Slint, polices et ressource Windows.
//!
//! Polices : ABC Diatype est sous licence commerciale, aucun de ses fichiers
//! n'est dans le dépôt. Ils sont pris à la compilation dans le dossier donné par
//! `KADENZ_POLICES`, sinon dans une copie voisine de Kadenz ; absents (CI),
//! l'interface est compilée avec Inter (licence OFL, ui/polices).

use std::path::{Path, PathBuf};

#[allow(dead_code)]
mod produit {
    include!("src/produit.rs");
}

/// La copie de Kadenz voisine du dépôt : à côté de lui, ou dans le dossier `dev`
/// à côté de son dossier parent. Chemins relatifs au crate.
const DOSSIERS_VOISINS: [&str; 2] = [
    "../../../kadenz-interface/crates/app/ui/polices",
    "../../../../dev/kadenz-interface/crates/app/ui/polices",
];
const DIATYPE: [&str; 3] = [
    "ABCDiatype-Regular.otf",
    "ABCDiatype-Medium.otf",
    "ABCDiatype-Bold.otf",
];
const INTER: [&str; 3] = ["Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-Bold.ttf"];

/// Écrit `polices.slint` et ses fichiers dans le dossier de sortie.
fn preparer_polices(sortie: &Path) {
    println!("cargo:rerun-if-env-changed=KADENZ_POLICES");
    let dossier = std::env::var_os("KADENZ_POLICES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let [a_cote, dans_dev] = DOSSIERS_VOISINS.map(PathBuf::from);
            if a_cote.is_dir() { a_cote } else { dans_dev }
        });
    for nom in DIATYPE {
        let chemin = dossier.join(nom);
        // Un chemin absent déclencherait une recompilation à chaque fois.
        if chemin.exists() {
            println!("cargo:rerun-if-changed={}", chemin.display());
        }
    }
    println!("cargo:rerun-if-changed=ui/polices");

    let diatype = DIATYPE.iter().all(|nom| dossier.join(nom).is_file());
    let (famille, source, fichiers) = if diatype {
        ("ABC Diatype", dossier, DIATYPE)
    } else {
        ("Inter", PathBuf::from("ui/polices"), INTER)
    };
    let mut slint = String::new();
    for nom in fichiers {
        std::fs::copy(source.join(nom), sortie.join(nom)).expect("copie d'une police");
        slint.push_str(&format!("import \"{nom}\";\n"));
    }
    slint.push_str(&format!(
        "export global Polices {{\n    out property <string> famille: \"{famille}\";\n}}\n"
    ));
    std::fs::write(sortie.join("polices.slint"), slint).expect("écriture de polices.slint");
}

fn main() {
    let sortie = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    preparer_polices(&sortie);
    // Français seul en version 1 : textes marqués par @tr, sans traduction embarquée
    // et sans contexte, comme dans Kadenz.
    let configuration = slint_build::CompilerConfiguration::new()
        .with_include_paths(vec![sortie])
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/fenetre-principale.slint", configuration)
        .expect("compilation de l'interface Slint");

    println!("cargo:rerun-if-changed=compta.ico");
    println!("cargo:rerun-if-changed=src/produit.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut ressource = winresource::WindowsResource::new();
        ressource.set_icon("compta.ico");
        ressource.set("ProductName", produit::NOM);
        ressource.set("FileDescription", produit::NOM);
        ressource
            .compile()
            .expect("compilation de la ressource Windows (icône)");
    }
}
