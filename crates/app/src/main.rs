//! Application Kadenz Comptabilité : la coque (fenêtre, menu, thème, Paramètres
//! d'apparence et À propos).

// Pas de console derrière la fenêtre dans la version publiée.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod barre_fenetre;
mod diagnostic;
mod donnees;
#[cfg(debug_assertions)]
mod essai_ecran;
mod instance;
mod produit;
mod theme;

use std::time::Duration;

slint::include_modules!();

/// Coupe un message de confirmation après son point d'interrogation : la
/// question, puis ce qu'elle entraîne.
fn couper_question(message: &str) -> (&str, &str) {
    match message.find('?') {
        Some(i) => (&message[..=i], message[i + 1..].trim_start()),
        None => ("", message),
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let dossier = donnees::dossier();
    // Déjà ouverte sur ce dossier : la fenêtre existante revient au premier plan.
    if !instance::prendre(&dossier) {
        return Ok(());
    }
    // Le pilote d'essai d'abord : il remplace la fenêtre de Windows.
    #[cfg(debug_assertions)]
    let essai = essai_ecran::installer();
    #[cfg(not(debug_assertions))]
    let essai = false;
    // Le pilote apporte son propre rendu : pas de choix de rendu pendant un essai.
    if !essai {
        diagnostic::installer(&dossier);
    }

    let fenetre = FenetrePrincipale::new()?;
    fenetre.set_version_logiciel(env!("CARGO_PKG_VERSION").into());
    let produit = fenetre.global::<Produit>();
    produit.set_nom(produit::NOM.into());
    produit.set_mention_comptable(produit::MENTION_COMPTABLE.into());
    let confirmation = fenetre.global::<Confirmation>();
    confirmation.on_question(|m| couper_question(&m).0.into());
    confirmation.on_suite(|m| couper_question(&m).1.into());

    #[cfg(debug_assertions)]
    if essai {
        essai_ecran::preparer(&fenetre);
    }

    barre_fenetre::installer(&fenetre);
    theme::installer(&fenetre);
    let _suivi_windows = theme::suivre_windows(&fenetre);

    // Fenêtre tenue trois secondes : le démarrage a abouti (garde du démarrage).
    let marque = dossier.clone();
    slint::Timer::single_shot(Duration::from_secs(3), move || {
        diagnostic::demarrage_reussi(&marque);
    });
    let resultat = fenetre.run();
    diagnostic::demarrage_reussi(&dossier);
    resultat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_question_est_coupee_apres_son_point_d_interrogation() {
        assert_eq!(
            couper_question("Clôturer l'année ? Rien ne se modifiera."),
            ("Clôturer l'année ?", "Rien ne se modifiera.")
        );
        assert_eq!(
            couper_question("À noter : œuvre n° 1."),
            ("", "À noter : œuvre n° 1.")
        );
    }
}
