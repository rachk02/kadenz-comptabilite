//! Contrôle du mouvement : les durées de Kadenz (`Affichage.duree` et
//! `Affichage.duree-longue`), et aucune boucle hors des attentes.

mod commun;
use commun::{code, ecrans};

/// Composants d'attente, seuls à pouvoir boucler.
const ATTENTES: [&str; 1] = ["TraitAttente"];

fn duree_admise(valeur: &str) -> bool {
    let mots: Vec<&str> = valeur.split_whitespace().collect();
    let base = |m: &str| m == "Affichage.duree" || m == "Affichage.duree-longue";
    match mots.as_slice() {
        [d] => base(d),
        [d, "*" | "/", n] => base(d) && n.parse::<f32>().is_ok(),
        _ => false,
    }
}

/// Écrans sans chaînes ni commentaires.
fn codes() -> Vec<(String, String)> {
    ecrans()
        .into_iter()
        .map(|(nom, t)| (nom, t.lines().map(code).collect::<Vec<_>>().join("\n")))
        .collect()
}

#[test]
fn toute_animation_a_les_durees_de_kadenz() {
    let mut fautes = Vec::new();
    for (nom, texte) in codes() {
        for suite in texte.split("animate ").skip(1) {
            let bloc = suite.split('}').next().unwrap_or_default();
            let duree = bloc
                .split_once("duration:")
                .and_then(|(_, v)| v.split(';').next())
                .map(str::trim);
            if !duree.is_some_and(duree_admise) {
                fautes.push(format!("{nom} : animate {}", bloc.trim()));
            }
        }
    }
    assert!(fautes.is_empty(), "{}", fautes.join("\n"));
}

#[test]
fn aucune_boucle_hors_des_attentes() {
    let mut fautes = Vec::new();
    for (nom, texte) in codes() {
        // Un morceau par composant : son nom ouvre le morceau.
        for composant in texte.split("component ") {
            let attente = ATTENTES.iter().any(|a| composant.starts_with(a));
            if !attente
                && (composant.contains("animation-tick") || composant.contains("iteration-count"))
            {
                let titre = composant.split('{').next().unwrap_or_default();
                fautes.push(format!("{nom} : {}", titre.trim()));
            }
        }
    }
    assert!(fautes.is_empty(), "{}", fautes.join("\n"));
}

#[test]
fn le_controle_refuse_une_duree_chiffree() {
    assert!(duree_admise("Affichage.duree / 2"));
    assert!(duree_admise("Affichage.duree-longue"));
    assert!(!duree_admise("160ms"));
    assert!(!duree_admise("Affichage.duree + 40ms"));
}
