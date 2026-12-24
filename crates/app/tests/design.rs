//! Contrôles du design : celui de Kadenz 0.5.0 (docs/origine-kadenz.md).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

mod commun;
use commun::{code, ecrans, ui};

/// Fichiers identiques à ceux de Kadenz (commit 8afeb41) et leur empreinte, fins de
/// ligne ramenées à LF. Un changement voulu change l'empreinte et une ligne de
/// docs/origine-kadenz.md.
const FIGES: [(&str, u64); 3] = [
    ("barre-fenetre.slint", 0x52f0_9cea_2fa8_8467),
    ("reglage.slint", 0x12c6_5b55_dab9_e3f0),
    ("vignettes.slint", 0x6010_736a_5d7a_eb15),
];

/// Le thème et les composants : seuls à porter des couleurs et des tailles.
const THEME: &str = "composants.slint";

/// FNV-1a sur 64 bits, sans les retours chariot.
fn empreinte(texte: &str) -> u64 {
    texte
        .bytes()
        .filter(|&o| o != b'\r')
        .fold(0xcbf2_9ce4_8422_2325, |h, o| {
            (h ^ u64::from(o)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn couleur_en_dur(code: &str) -> bool {
    code.split('#').skip(1).any(|suite| {
        let mot: String = suite
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        matches!(mot.len(), 3 | 4 | 6 | 8) && mot.chars().all(|c| c.is_ascii_hexdigit())
    })
}

fn taille_en_dur(code: &str) -> bool {
    code.split("font-size:").skip(1).any(|suite| {
        suite
            .split(';')
            .next()
            .unwrap_or_default()
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'))
            .any(|mot| mot.starts_with(|c: char| c.is_ascii_digit()))
    })
}

#[test]
fn les_fichiers_figes_sont_ceux_de_kadenz() {
    for (nom, attendue) in FIGES {
        let texte = std::fs::read_to_string(ui().join(nom)).unwrap();
        assert_eq!(
            empreinte(&texte),
            attendue,
            "{nom} : différent de Kadenz (empreinte {:#018x})",
            empreinte(&texte)
        );
    }
}

#[test]
fn ni_couleur_ni_taille_de_texte_en_dur_hors_du_theme() {
    let mut fautes = Vec::new();
    for (nom, texte) in ecrans() {
        if nom == THEME || FIGES.iter().any(|(f, _)| *f == nom) {
            continue;
        }
        for (rang, ligne) in texte.lines().enumerate() {
            let code = code(ligne);
            if couleur_en_dur(&code) || taille_en_dur(&code) {
                fautes.push(format!("{nom}:{} {}", rang + 1, ligne.trim()));
            }
        }
    }
    assert!(fautes.is_empty(), "{}", fautes.join("\n"));
}

#[test]
fn le_controle_reconnait_les_valeurs_en_dur() {
    assert!(couleur_en_dur(&code("color: #fff;")));
    assert!(couleur_en_dur(&code("c: a ? #0f172a38 : b;")));
    assert!(!couleur_en_dur(&code(
        "text: \"n° #123 « é »\"; // #000000"
    )));
    assert!(taille_en_dur(&code("font-size: 12px;")));
    assert!(taille_en_dur(&code(
        "font-size: a ? Theme.taille-menu : 14px;"
    )));
    assert!(!taille_en_dur(&code("font-size: Theme.taille-menu;")));
}

/// Images de ui/icones, chemins relatifs à ui/.
fn icones(dossier: &Path, sortie: &mut BTreeSet<String>) {
    for entree in std::fs::read_dir(dossier).unwrap() {
        let chemin: PathBuf = entree.unwrap().path();
        if chemin.is_dir() {
            icones(&chemin, sortie);
        } else if chemin.extension().is_some_and(|x| x == "svg" || x == "png") {
            let relatif = chemin.strip_prefix(ui()).unwrap();
            sortie.insert(relatif.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn les_icones_citees_existent_et_toutes_sont_utilisees() {
    let mut presentes = BTreeSet::new();
    icones(&ui().join("icones"), &mut presentes);
    let citees: BTreeSet<String> = ecrans()
        .iter()
        .flat_map(|(_, t)| t.split("@image-url(\"").skip(1))
        .filter_map(|suite| suite.split('"').next())
        .filter(|chemin| chemin.starts_with("icones/"))
        .map(String::from)
        .collect();
    let absentes: Vec<_> = citees.difference(&presentes).collect();
    let inutiles: Vec<_> = presentes.difference(&citees).collect();
    assert!(absentes.is_empty(), "icônes citées absentes : {absentes:?}");
    assert!(inutiles.is_empty(), "icônes inutilisées : {inutiles:?}");
}

#[test]
fn un_mot_de_passe_ne_sort_pas_par_l_accessibilite() {
    let texte = std::fs::read_to_string(ui().join(THEME)).unwrap();
    // Le seul champ à pouvoir être secret.
    let champ = texte
        .split("component ChampLigne ")
        .nth(1)
        .unwrap_or_default();
    let champ = champ.split("export component ").next().unwrap_or_default();
    assert!(!champ.contains("accessible-value: self.text;"));
    assert!(
        champ.contains(
            "accessible-value: self.input-type == InputType.password ? \"\" : self.text;"
        )
    );
}
