//! Import du journal CSV exporté par Kadenz
//! (`docs/reference-kadenz/spec-export-syscohada.md`, section 4.8) : lecture
//! stricte, correspondance des journaux, comptes et tiers, aperçu puis
//! écriture.

mod devine;
mod dossier;
mod lecture;
mod releve;

pub use devine::{Analyse, Choix, Doute, analyser};
pub use dossier::{Apercu, Correspondances, PieceApercue, apercu, importer};
pub use lecture::{ClePiece, LigneCsv, PieceCsv, lire};
pub use releve::{ColonnesMontant, FormatReleve, lire_releve};

use std::fmt;

use compta_domaine::message::MessageCompose;

/// Refus d'un fichier : la ligne fautive quand il y en a une.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refus {
    pub ligne: Option<u64>,
    pub message: MessageCompose,
}

impl Refus {
    pub(crate) fn a_la_ligne(
        ligne: u64,
        modele: &'static str,
        valeurs: &[&dyn fmt::Display],
    ) -> Self {
        Refus {
            ligne: Some(ligne),
            message: MessageCompose::new(modele, valeurs),
        }
    }
}

impl fmt::Display for Refus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(ligne) = self.ligne {
            write!(f, "Ligne {ligne} : ")?;
        }
        self.message.fmt(f)
    }
}

impl std::error::Error for Refus {}

#[derive(Debug)]
pub enum ErreurImport {
    /// Le fichier ou sa correspondance est refusé : rien n'a été écrit.
    Refus(Vec<Refus>),
    Stockage(compta_stockage::Erreur),
}

impl fmt::Display for ErreurImport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErreurImport::Refus(refus) => refus.iter().try_for_each(|r| writeln!(f, "{r}")),
            ErreurImport::Stockage(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ErreurImport {}

impl From<Refus> for ErreurImport {
    fn from(r: Refus) -> Self {
        ErreurImport::Refus(vec![r])
    }
}

impl From<compta_stockage::Erreur> for ErreurImport {
    fn from(e: compta_stockage::Erreur) -> Self {
        ErreurImport::Stockage(e)
    }
}
