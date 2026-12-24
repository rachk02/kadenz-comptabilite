//! Montant entier en unités de la monnaie. Aucune opération sans contrôle.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::erreur::Erreur;

/// Montant en unités de la monnaie du dossier. Négatif seulement pour une
/// correction (article 20) et pour un solde créditeur.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Montant(i64);

impl Montant {
    pub const ZERO: Montant = Montant(0);

    pub const fn new(unites: i64) -> Self {
        Montant(unites)
    }

    pub const fn unites(self) -> i64 {
        self.0
    }

    pub fn plus(self, autre: Montant) -> Result<Montant, Erreur> {
        self.0
            .checked_add(autre.0)
            .map(Montant)
            .ok_or(Erreur::Depassement)
    }

    pub fn moins(self, autre: Montant) -> Result<Montant, Erreur> {
        self.0
            .checked_sub(autre.0)
            .map(Montant)
            .ok_or(Erreur::Depassement)
    }

    pub fn oppose(self) -> Result<Montant, Erreur> {
        self.0.checked_neg().map(Montant).ok_or(Erreur::Depassement)
    }

    pub fn somme(montants: impl IntoIterator<Item = Montant>) -> Result<Montant, Erreur> {
        montants.into_iter().try_fold(Montant::ZERO, Montant::plus)
    }
}

impl fmt::Display for Montant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn tout_depassement_est_une_erreur() {
        let max = Montant::new(i64::MAX);
        let min = Montant::new(i64::MIN);
        assert_eq!(max.plus(Montant::new(1)), Err(Erreur::Depassement));
        assert_eq!(min.moins(Montant::new(1)), Err(Erreur::Depassement));
        assert_eq!(min.oppose(), Err(Erreur::Depassement));
        assert_eq!(
            Montant::somme([max, Montant::new(1)]),
            Err(Erreur::Depassement)
        );
        assert_eq!(max.oppose(), Ok(Montant::new(-i64::MAX)));
    }
}
