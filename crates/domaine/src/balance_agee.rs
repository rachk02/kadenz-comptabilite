//! Balance âgée des comptes de tiers à une date d'arrêté. Aucun texte officiel
//! relevé ne fixe les tranches : elles sont un paramètre. Le schéma ne porte
//! pas d'échéance : l'âge se compte depuis la date de valeur.

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::lettrage::LigneTiers;
use crate::message::MessageCompose;
use crate::{Erreur, Montant, NumeroCompte};

/// Une ligne, son compte et son lettrage actif.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneAgee {
    pub compte: NumeroCompte,
    pub ligne: LigneTiers,
    pub lettrage: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoldeAge {
    pub compte: NumeroCompte,
    /// Une case par borne, plus une au-delà de la dernière. Débit positif.
    pub tranches: Vec<Montant>,
    pub total: Montant,
    /// Ce qui rend le solde douteux, à montrer avec lui.
    pub anomalie: Option<MessageCompose>,
}

/// `bornes` : âges en jours, croissants, compris (30, 60, 90 donne 0 à 30, 31 à
/// 60, 61 à 90, plus de 90). Une ligne entre dans l'arrêté par sa date
/// d'enregistrement, comme dans la balance. Un lettrage ne solde que si toutes
/// ses lignes y sont : un règlement postérieur laisse la facture ouverte.
pub fn balance_agee(
    lignes: &[LigneAgee],
    arrete: NaiveDate,
    bornes: &[u32],
) -> Result<Vec<SoldeAge>, Erreur> {
    let mut lettrages: BTreeMap<i64, (bool, Vec<Montant>)> = BTreeMap::new();
    for l in lignes {
        if let Some(id) = l.lettrage {
            let etat = lettrages.entry(id).or_insert((true, Vec::new()));
            etat.0 &= l.ligne.date_enregistrement <= arrete;
            etat.1.push(l.ligne.solde);
        }
    }
    let mut soldes = BTreeMap::new();
    for (id, (complet, montants)) in lettrages {
        soldes.insert(id, complet && Montant::somme(montants)? == Montant::ZERO);
    }
    let mut comptes: BTreeMap<&NumeroCompte, SoldeAge> = BTreeMap::new();
    for l in lignes {
        if l.ligne.date_enregistrement > arrete || l.lettrage.is_some_and(|id| soldes[&id]) {
            continue;
        }
        let age = (arrete - l.ligne.date_valeur).num_days().max(0);
        let case = bornes.iter().take_while(|&&b| age > i64::from(b)).count();
        let s = comptes.entry(&l.compte).or_insert_with(|| SoldeAge {
            compte: l.compte.clone(),
            tranches: vec![Montant::ZERO; bornes.len() + 1],
            total: Montant::ZERO,
            anomalie: None,
        });
        s.tranches[case] = s.tranches[case].plus(l.ligne.solde)?;
        s.total = s.total.plus(l.ligne.solde)?;
    }
    Ok(comptes.into_values().collect())
}
