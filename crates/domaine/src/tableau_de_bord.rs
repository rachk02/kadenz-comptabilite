//! Indicateurs du tableau de bord, tirés des seules écritures validées d'un
//! exercice.

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, Months, NaiveDate};

use crate::chiffre::{Chiffre, LigneSource, Orientation};
use crate::compte::NumeroCompte;
use crate::ecriture::CodeJournal;
use crate::erreur::Erreur;
use crate::exercice::Calendrier;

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
/// Dépréciations retranchées des créances, comme aux postes BH et BI du bilan
/// (correspondance, page 1071).
pub const COMPTES_DEPRECIATION_TIERS: &[&str] = &["490", "491"];
pub const LIBELLE_CREANCES: &str =
    "Créances fournisseurs et clients (comptes 40 et 41), nettes des dépréciations";
pub const LIBELLE_DETTES: &str = "Dettes fournisseurs et clients (comptes 40 et 41)";
/// Charges et produits (classes 6, 7 et 8).
pub const COMPTES_RESULTAT: &[&str] = &["6", "7", "8"];
/// Une écriture faite uniquement de ce compte et des classes 6 à 8 solde la
/// gestion : elle ne compte pas dans le résultat.
const COMPTE_RESULTAT_NET: &str = "13";
/// Délai avant l'échéance à partir duquel elle est annoncée. Choix du
/// logiciel, sans source.
const PREAVIS_JOURS: i64 = 30;

/// Où en est la clôture informatique de la plus ancienne période ouverte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EtatEcheance {
    Lointaine,
    Approche,
    /// Passée si le délai se compte de date à date, pas encore s'il suit les
    /// trimestres civils.
    DepasseeSelonUneLecture,
    Depassee,
}

/// Article 22, 3° de l'Acte uniforme : la clôture informatique est « au moins
/// trimestrielle et mise en œuvre au plus tard à la fin du trimestre qui suit
/// la fin de chaque période considérée ». Le texte ne dit pas si ce trimestre
/// est civil ou compté depuis la fin de la période : les deux dates sont
/// données, sans trancher. Information seulement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcheanceCloture {
    pub debut_periode: NaiveDate,
    pub fin_periode: NaiveDate,
    /// Dernier jour du troisième mois après celui où finit la période.
    pub limite_de_date_a_date: NaiveDate,
    /// Dernier jour du trimestre civil qui suit celui où finit la période.
    pub limite_trimestre_civil: NaiveDate,
    pub etat: EtatEcheance,
}

/// Échéance de la plus ancienne période non close ; aucune si tout est clos.
pub fn echeance_cloture(
    calendrier: &Calendrier,
    aujourd_hui: NaiveDate,
) -> Option<EcheanceCloture> {
    let periode = calendrier
        .exercices()
        .iter()
        .flat_map(|e| e.periodes())
        .find(|p| !p.close)?;
    let fin = periode.fin;
    // Dernier jour du mois qui précède le 1er du mois `mois` décalé de `n`.
    let veille = |mois: u32, n: u32| {
        NaiveDate::from_ymd_opt(fin.year(), mois, 1)?
            .checked_add_months(Months::new(n))?
            .pred_opt()
    };
    let de_date_a_date = veille(fin.month(), 4)?;
    let civil = veille(fin.month0() / 3 * 3 + 1, 6)?;
    let etat = if aujourd_hui > civil {
        EtatEcheance::Depassee
    } else if aujourd_hui > de_date_a_date {
        EtatEcheance::DepasseeSelonUneLecture
    } else if (de_date_a_date - aujourd_hui).num_days() <= PREAVIS_JOURS {
        EtatEcheance::Approche
    } else {
        EtatEcheance::Lointaine
    };
    Some(EcheanceCloture {
        debut_periode: periode.debut,
        fin_periode: fin,
        limite_de_date_a_date: de_date_a_date,
        limite_trimestre_civil: civil,
        etat,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indicateurs {
    pub du: NaiveDate,
    pub au: NaiveDate,
    /// Trésorerie nette à la date `au` : négative en cas de découvert.
    pub tresorerie: Chiffre,
    /// Soldes débiteurs des comptes 40 et 41 à la date `au`.
    pub creances_brutes: Chiffre,
    /// Comptes 490 et 491, en positif.
    pub depreciations: Chiffre,
    /// Créances brutes moins dépréciations.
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
    let mixtes: HashSet<_> = lignes
        .iter()
        .filter(|l| {
            !commence(&l.compte, COMPTES_RESULTAT) && !commence(&l.compte, &[COMPTE_RESULTAT_NET])
        })
        .map(|l| &l.ecriture)
        .collect();
    let soldes_de_gestion: HashSet<_> = lignes
        .iter()
        .filter(|l| commence(&l.compte, &[COMPTE_RESULTAT_NET]) && !mixtes.contains(&l.ecriture))
        .map(|l| &l.ecriture)
        .collect();
    let mut tresorerie = Vec::new();
    let mut resultat = Vec::new();
    let mut depreciations = Vec::new();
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
        } else if commence(&l.compte, COMPTES_DEPRECIATION_TIERS) {
            depreciations.push(l.clone());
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
    let nettes = creances.iter().chain(&depreciations).cloned().collect();
    Ok(Indicateurs {
        du,
        au,
        tresorerie: Chiffre::de(Orientation::Debit, tresorerie)?,
        creances_brutes: Chiffre::de(Orientation::Debit, creances)?,
        depreciations: Chiffre::de(Orientation::Credit, depreciations)?,
        creances: Chiffre::de(Orientation::Debit, nettes)?,
        dettes: Chiffre::de(Orientation::Credit, dettes)?,
        resultat: Chiffre::de(Orientation::Credit, resultat)?,
    })
}
