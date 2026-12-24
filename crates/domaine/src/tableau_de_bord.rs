//! Indicateurs du tableau de bord, tirés des seules écritures validées d'un
//! exercice.

use std::collections::{BTreeMap, HashSet};

use chrono::NaiveDate;

use crate::chiffre::{Chiffre, LigneSource, Orientation};
use crate::compte::NumeroCompte;
use crate::ecriture::CodeJournal;
use crate::erreur::Erreur;

/// Comptes des postes de trésorerie du bilan, actif (BQ, BR, BS et leurs
/// dépréciations) et passif (DQ, DR) : correspondance postes et comptes, pages
/// 1049 et 1071 (`compta-plan`, `donnees/etats/correspondance.csv`).
pub const COMPTES_TRESORERIE: &[&str] = &[
    "50", "51", "52", "53", "54", "55", "57", "581", "582", "590", "591", "592", "593", "594",
    "561", "564", "565", "566",
];
/// Fournisseurs et clients : un compte va aux créances ou aux dettes selon le
/// signe de son solde.
pub const COMPTES_TIERS: &[&str] = &["40", "41"];
/// Charges et produits (classes 6, 7 et 8).
pub const COMPTES_RESULTAT: &[&str] = &["6", "7", "8"];
/// Une écriture qui porte à la fois sur ce compte et sur les classes 6 à 8
/// solde la gestion : elle ne compte pas dans le résultat.
const COMPTE_RESULTAT_NET: &str = "13";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indicateurs {
    pub du: NaiveDate,
    pub au: NaiveDate,
    /// Trésorerie nette à la date `au` : négative en cas de découvert.
    pub tresorerie: Chiffre,
    /// Soldes débiteurs des comptes 40 et 41 à la date `au`.
    pub creances: Chiffre,
    /// Soldes créditeurs des comptes 40 et 41 à la date `au`, en positif.
    pub dettes: Chiffre,
    /// Résultat provisoire de la période : positif pour un bénéfice.
    pub resultat: Chiffre,
}

fn commence(compte: &NumeroCompte, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| compte.as_str().starts_with(p))
}

/// `lignes` : toutes celles d'un seul exercice. Les soldes se lisent à la date
/// `au`, comme à la balance générale ; le résultat porte sur `du`..`au`.
pub fn indicateurs(
    lignes: &[LigneSource],
    du: NaiveDate,
    au: NaiveDate,
    journaux_d_ouverture: &[CodeJournal],
) -> Result<Indicateurs, Erreur> {
    let soldes_de_gestion: HashSet<_> = lignes
        .iter()
        .filter(|l| commence(&l.compte, &[COMPTE_RESULTAT_NET]))
        .map(|l| &l.ecriture)
        .collect();
    let mut tresorerie = Vec::new();
    let mut resultat = Vec::new();
    let mut tiers: BTreeMap<&NumeroCompte, (i128, Vec<&LigneSource>)> = BTreeMap::new();
    for l in lignes {
        let a_nouveau = journaux_d_ouverture.contains(&l.ecriture.journal);
        let date = if a_nouveau {
            l.date_valeur
        } else {
            l.date_enregistrement
        };
        if date > au {
            continue;
        }
        if commence(&l.compte, COMPTES_TRESORERIE) {
            tresorerie.push(l.clone());
        } else if commence(&l.compte, COMPTES_TIERS) {
            let (solde, mouvements) = tiers.entry(&l.compte).or_default();
            *solde += Orientation::Debit.valeur(l);
            mouvements.push(l);
        } else if commence(&l.compte, COMPTES_RESULTAT)
            && !a_nouveau
            && date >= du
            && !soldes_de_gestion.contains(&l.ecriture)
        {
            resultat.push(l.clone());
        }
    }
    let (mut creances, mut dettes) = (Vec::new(), Vec::new());
    for (solde, mouvements) in tiers.into_values() {
        let cote = match solde.signum() {
            1 => &mut creances,
            -1 => &mut dettes,
            _ => continue,
        };
        cote.extend(mouvements.into_iter().cloned());
    }
    Ok(Indicateurs {
        du,
        au,
        tresorerie: Chiffre::de(Orientation::Debit, tresorerie)?,
        creances: Chiffre::de(Orientation::Debit, creances)?,
        dettes: Chiffre::de(Orientation::Credit, dettes)?,
        resultat: Chiffre::de(Orientation::Credit, resultat)?,
    })
}
