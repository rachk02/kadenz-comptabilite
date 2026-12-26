//! Stockage chiffré des dossiers : une base par entreprise, écritures validées
//! irréversibles, chaîne vérifiable (`docs/spec-donnees.md`).

mod audit;
mod base;
mod chiffrement;
mod cloture;
mod comptes;
pub mod demonstration;
mod dossier;
mod droits;
mod ecritures;
mod erreur;
mod import;
mod lecture;
mod modeles;
mod pieces;
mod rapprochement;
mod sauvegarde;
mod structure;
mod suivi;
mod tableau_de_bord;
mod tiers;
mod tva;
mod ventilations;

#[cfg(test)]
mod essais;

pub use audit::{EntreeAudit, FiltreAudit, LigneAudit, PageAudit};
pub use base::version_schema_application;
pub use cloture::{Cloture, Controle, ENTREPRISE_INDIVIDUELLE, Nature};
pub use comptes::{LONGUEUR_MIN_MOT_DE_PASSE, NouvelUtilisateur, Utilisateur};
pub use dossier::{Depot, Dossier, Fiche, Interrupteur, NouveauDossier, ResumeDossier, Systeme};
pub use droits::{Droit, Role, acces_ecriture};
pub use ecritures::{PlanCorrection, Reprise, SortBrouillon};
pub use erreur::{Erreur, Resultat};
pub use import::{ControleImport, empreinte_fichier, est_un_reglement};
pub use lecture::{Filtre, LigneLivre, Tranche};
pub use modeles::Modele;
pub use pieces::{EXTENSIONS_PIECES, PIECES_MAX, PieceJointe, TAILLE_MAX_PIECE, nom_de_piece};
pub use rapprochement::JOURNAL_A_NOUVEAUX;
pub use sauvegarde::{
    AUTOMATIQUES_GARDEES, ApercuRestauration, Genre, InfoSauvegarde, Pertes, Reglage,
    SauvegardeTrouvee, chercher_sauvegardes, liste_sauvegardes,
};
pub use structure::{Compte, EcartHorloge, JOURNAUX_PAR_DEFAUT, Journal};
pub use suivi::Suivi;
pub use tableau_de_bord::{DerniereSauvegarde, TableauDeBord};
pub use tiers::{FicheTiers, SoldeTiers, Tiers, TypeTiers};
pub use tva::TvaDossier;
pub use ventilations::VentilationsSmt;

/// Point de coupure des essais : arrête le processus net à l'étape nommée par
/// `COMPTA_COUPURE`, une fois armé. N'existe pas hors des essais.
#[cfg(test)]
fn coupure(etape: &str) {
    if essais::coupure_armee() && std::env::var("COMPTA_COUPURE").is_ok_and(|v| v == etape) {
        std::process::abort();
    }
}

#[cfg(not(test))]
fn coupure(_etape: &str) {}
