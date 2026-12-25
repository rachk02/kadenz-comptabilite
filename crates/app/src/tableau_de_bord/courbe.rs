//! Géométrie de la courbe, reprise de Kadenz (`graphiques.rs`), dans un repère de
//! 300 sur 100. Écart : un solde négatif passe sous la ligne du zéro au lieu d'y
//! être ramené.

use std::fmt::Write;

const LARGEUR: f64 = 300.0;
const HAUTEUR: f64 = 100.0;

#[derive(Debug, Default, PartialEq)]
pub(super) struct Courbe {
    /// Trait et surface jusqu'au zéro ; vides s'il y a moins de deux points.
    pub trace: String,
    pub aire: String,
    /// Les mêmes retournés, pour l'affichage de droite à gauche.
    pub trace_miroir: String,
    pub aire_miroir: String,
    /// Position de chaque point, en fraction de la largeur et de la hauteur.
    pub points: Vec<(f32, f32)>,
    /// Hauteur du zéro, en fraction.
    pub zero: f32,
}

/// Le plus haut touche le bord supérieur, le plus bas le bord inférieur ; le
/// zéro est toujours dans le repère.
pub(super) fn courbe(valeurs: &[i64]) -> Courbe {
    let n = valeurs.len();
    let max = valeurs.iter().copied().max().unwrap_or(0).max(0) as f64;
    let min = valeurs.iter().copied().min().unwrap_or(0).min(0) as f64;
    let etendue = max - min;
    let hauteur = |v: f64| {
        if etendue == 0.0 {
            HAUTEUR
        } else {
            HAUTEUR * (max - v) / etendue
        }
    };
    let zero = hauteur(0.0);
    let points: Vec<(f64, f64)> = valeurs
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = if n == 1 {
                LARGEUR / 2.0
            } else {
                LARGEUR * i as f64 / (n - 1) as f64
            };
            (x, hauteur(*v as f64))
        })
        .collect();
    let (trace, aire) = chemins(&points, zero);
    let miroir: Vec<(f64, f64)> = points
        .iter()
        .rev()
        .map(|(x, y)| (LARGEUR - x, *y))
        .collect();
    let (trace_miroir, aire_miroir) = chemins(&miroir, zero);
    Courbe {
        trace,
        aire,
        trace_miroir,
        aire_miroir,
        points: points
            .iter()
            .map(|(x, y)| ((x / LARGEUR) as f32, (y / HAUTEUR) as f32))
            .collect(),
        zero: (zero / HAUTEUR) as f32,
    }
}

fn chemins(points: &[(f64, f64)], zero: f64) -> (String, String) {
    let mut trace = String::new();
    let mut aire = String::new();
    if points.len() >= 2 {
        for (i, (x, y)) in points.iter().enumerate() {
            let lettre = if i == 0 { 'M' } else { 'L' };
            let _ = write!(trace, "{lettre} {x:.3} {y:.3} ");
        }
        let _ = write!(aire, "M 0 {zero:.3} ");
        for (x, y) in points {
            let _ = write!(aire, "L {x:.3} {y:.3} ");
        }
        let _ = write!(aire, "L {LARGEUR} {zero:.3} Z");
    }
    (trace.trim_end().to_string(), aire)
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn un_decouvert_passe_sous_le_zero() {
        let c = courbe(&[100, -100, 0]);
        assert_eq!(c.zero, 0.5);
        assert_eq!(c.points, [(0.0, 0.0), (0.5, 1.0), (1.0, 0.5)]);
        assert_eq!(c.trace, "M 0.000 0.000 L 150.000 100.000 L 300.000 50.000");
    }

    #[test]
    fn serie_vide_nulle_ou_point_seul() {
        assert!(courbe(&[]).points.is_empty());
        assert_eq!(courbe(&[0, 0]).points, [(0.0, 1.0), (1.0, 1.0)]);
        let seul = courbe(&[42]);
        assert!(seul.trace.is_empty() && seul.aire.is_empty());
        assert_eq!(seul.points, [(0.5, 0.0)]);
    }
}
