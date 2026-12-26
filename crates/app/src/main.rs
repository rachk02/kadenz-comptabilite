//! Application Kadenz Comptabilité : la coque (fenêtre, menu, thème, premier
//! lancement, connexion et Paramètres).

// Pas de console derrière la fenêtre dans la version publiée.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audit;
mod banque;
mod barre_fenetre;
mod cloture;
mod diagnostic;
mod donnees;
#[cfg(debug_assertions)]
mod essai_ecran;
mod etats;
mod exercice;
mod import_kadenz;
mod instance;
mod lettrage;
mod livres;
mod plan_comptes;
mod produit;
mod saisie;
mod session;
mod tableau_de_bord;
mod theme;
mod tiers;
mod tva;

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

    // Essai d'une page seule : l'application sans dossier.
    #[cfg(debug_assertions)]
    let page_seule = essai && essai_ecran::preparer(&fenetre);
    #[cfg(not(debug_assertions))]
    let page_seule = false;

    barre_fenetre::installer(&fenetre);
    theme::installer(&fenetre);
    exercice::installer(&fenetre);
    let _suivi_windows = theme::suivre_windows(&fenetre);
    let fil = (!page_seule).then(|| session::installer(&fenetre, dossier.clone()));
    if let Some(fil) = &fil {
        livres::installer(&fenetre, session::Lecteur::new(fil.envoi()));
    }

    if let Some(fil) = &fil {
        saisie::installer(&fenetre, fil.envoi());
        lettrage::installer(&fenetre, fil.envoi());
        banque::installer(&fenetre, fil.envoi());
        etats::installer(&fenetre, fil.envoi());
        cloture::installer(&fenetre, fil.envoi());
        tva::installer(&fenetre, fil.envoi());
        import_kadenz::installer(&fenetre, fil.envoi());
        tableau_de_bord::installer(&fenetre, fil.envoi());
        tiers::installer(&fenetre, fil.envoi());
        audit::installer(&fenetre, fil.envoi());
        plan_comptes::installer(&fenetre, fil.envoi());
        // Une ligne illisible retient la fermeture et dit pourquoi.
        let faible = fenetre.as_weak();
        fenetre.window().on_close_requested(move || {
            if let Some(f) = faible.upgrade()
                && let Some(raison) = saisie::empechement(&f)
            {
                saisie::retenir(&f, &raison);
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            if faible.upgrade().is_some_and(|f| import_kadenz::retenir(&f)) {
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            if faible.upgrade().is_some_and(|f| plan_comptes::retenir(&f)) {
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            if faible.upgrade().is_some_and(|f| tiers::retenir(&f)) {
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            slint::CloseRequestResponse::HideWindow
        });
    }

    // Fenêtre tenue trois secondes : le démarrage a abouti (garde du démarrage).
    let marque = dossier.clone();
    slint::Timer::single_shot(Duration::from_secs(3), move || {
        diagnostic::demarrage_reussi(&marque);
    });
    let resultat = fenetre.run();
    // Une création en cours va jusqu'au bout.
    if let Some(fil) = fil {
        // Une pièce commencée reste au brouillard.
        match saisie::garder(&fenetre) {
            Ok(Some(travail)) => {
                let _ = fil.envoi().send(session::Ordre::Travail(travail));
            }
            Ok(None) => {}
            Err(e) => donnees::consigner_erreur(&format!("Pièce non gardée : {e}")),
        }
        fil.finir();
        // Les copies des pièces ouvertes ne restent pas.
        saisie::purger_copies();
    }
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
