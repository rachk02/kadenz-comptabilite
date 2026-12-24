//! Un montant affiché et les lignes validées qui le composent (jalon J11 :
//! chaque chiffre s'ouvre sur ses écritures).

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::compte::{NumeroCompte, Sens};
use crate::ecriture::{EcritureValidee, RefEcriture};
use crate::erreur::Erreur;
use crate::montant::Montant;

/// Une ligne d'écriture validée, avec ce qu'il faut de son en-tête.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneSource {
    pub ecriture: RefEcriture,
    pub date_enregistrement: NaiveDate,
    pub date_valeur: NaiveDate,
    pub compte: NumeroCompte,
    pub sens: Sens,
    pub montant: Montant,
}

/// Les lignes d'écritures validées.
pub fn lignes_sources<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Vec<LigneSource> {
    ecritures
        .into_iter()
        .flat_map(|e| {
            let d = e.donnees();
            e.lignes().iter().map(|l| LigneSource {
                ecriture: e.reference(),
                date_enregistrement: d.date_enregistrement,
                date_valeur: d.date_valeur,
                compte: l.compte.clone(),
                sens: l.sens,
                montant: l.montant,
            })
        })
        .collect()
}

/// Sens dans lequel un chiffre se lit positivement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Orientation {
    /// Débit moins crédit.
    #[default]
    Debit,
    /// Crédit moins débit.
    Credit,
}

impl Orientation {
    pub fn valeur(self, ligne: &LigneSource) -> i128 {
        let montant = i128::from(ligne.montant.unites());
        match (self, ligne.sens) {
            (Orientation::Debit, Sens::Debit) | (Orientation::Credit, Sens::Credit) => montant,
            _ => -montant,
        }
    }
}

pub(crate) fn en_montant(unites: i128) -> Result<Montant, Erreur> {
    i64::try_from(unites)
        .map(Montant::new)
        .map_err(|_| Erreur::Depassement)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chiffre {
    pub montant: Montant,
    pub orientation: Orientation,
    pub lignes: Vec<LigneSource>,
}

impl Chiffre {
    pub fn de(orientation: Orientation, lignes: Vec<LigneSource>) -> Result<Self, Erreur> {
        let montant = en_montant(lignes.iter().map(|l| orientation.valeur(l)).sum())?;
        Ok(Chiffre {
            montant,
            orientation,
            lignes,
        })
    }

    /// Le détail par compte, dont la somme est le montant.
    pub fn comptes(&self) -> Result<BTreeMap<NumeroCompte, Montant>, Erreur> {
        let mut sommes: BTreeMap<NumeroCompte, i128> = BTreeMap::new();
        for l in &self.lignes {
            *sommes.entry(l.compte.clone()).or_default() += self.orientation.valeur(l);
        }
        sommes
            .into_iter()
            .map(|(compte, s)| Ok((compte, en_montant(s)?)))
            .collect()
    }
}
