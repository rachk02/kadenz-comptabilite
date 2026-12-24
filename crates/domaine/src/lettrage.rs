//! Lettrage des comptes de tiers : contrôle d'un groupe et propositions.
//! Aucun texte officiel relevé ne le règle : règles de prudence du logiciel
//! (un groupe se solde exactement ; une proposition ambiguë n'est pas choisie).

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;

use crate::{Erreur, Montant, Sens};

/// Une ligne d'écriture validée : rang de l'écriture dans la chaîne, ordre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct IdLigne {
    pub rang: u64,
    pub ordre: u32,
}

/// Une ligne d'un compte, vue par le lettrage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneTiers {
    pub id: IdLigne,
    pub date_enregistrement: NaiveDate,
    pub date_valeur: NaiveDate,
    pub reference: String,
    pub libelle: String,
    /// Débit positif, crédit négatif ; une correction (article 20) garde son
    /// sens et porte un montant négatif.
    pub solde: Montant,
}

/// Montant signé d'une ligne : débit positif.
pub fn signe(sens: Sens, montant: Montant) -> Result<Montant, Erreur> {
    match sens {
        Sens::Debit => Ok(montant),
        Sens::Credit => montant
            .unites()
            .checked_neg()
            .map(Montant::new)
            .ok_or(Erreur::Depassement),
    }
}

/// Au moins deux lignes, sans répétition, dont le total est nul. L'appelant
/// garantit qu'elles sont du même compte.
pub fn solde_exact(lignes: &[&LigneTiers]) -> Result<bool, Erreur> {
    let distinctes: BTreeSet<IdLigne> = lignes.iter().map(|l| l.id).collect();
    Ok(lignes.len() >= 2
        && distinctes.len() == lignes.len()
        && Montant::somme(lignes.iter().map(|l| l.solde))? == Montant::ZERO)
}

/// Propositions à confirmer par l'utilisateur ; rien ne s'applique seul.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Propositions {
    pub groupes: Vec<Vec<IdLigne>>,
    /// Plusieurs appariements possibles pour un même montant : à choisir à la
    /// main.
    pub ambigues: Vec<Vec<IdLigne>>,
}

/// Lignes non lettrées d'un seul compte. La référence de pièce prime : dans une
/// référence, les montants opposés s'apparient du plus ancien au plus récent,
/// puis le reste se groupe s'il se solde. Ensuite les montants opposés présents
/// une seule fois de chaque côté, hors lignes qu'une référence rattache déjà à
/// une ligne de sens contraire.
pub fn proposer(lignes: &[LigneTiers]) -> Result<Propositions, Erreur> {
    let mut p = Propositions::default();
    let mut references: BTreeMap<&str, Vec<&LigneTiers>> = BTreeMap::new();
    for l in lignes {
        references.entry(&l.reference).or_default().push(l);
    }
    let mut prises = BTreeSet::new();
    for groupe in references.values_mut() {
        groupe.sort_by_key(|l| (l.date_valeur, l.id));
        let rattachee = groupe.iter().any(|l| l.solde.unites() > 0)
            && groupe.iter().any(|l| l.solde.unites() < 0);
        let mut libres = groupe.clone();
        let mut i = 0;
        while i < libres.len() {
            let solde = libres[i].solde.unites();
            let oppose = (i + 1..libres.len())
                .find(|&j| libres[j].solde.unites().checked_neg() == Some(solde));
            match oppose {
                Some(j) => {
                    let mut ids = vec![libres[i].id, libres.remove(j).id];
                    libres.remove(i);
                    ids.sort();
                    prises.extend(ids.iter().copied());
                    p.groupes.push(ids);
                }
                None => i += 1,
            }
        }
        if solde_exact(&libres)? {
            let mut ids: Vec<IdLigne> = libres.iter().map(|l| l.id).collect();
            ids.sort();
            prises.extend(ids.iter().copied());
            p.groupes.push(ids);
        }
        if rattachee {
            prises.extend(groupe.iter().map(|l| l.id));
        }
    }
    let mut montants: BTreeMap<u64, (Vec<IdLigne>, Vec<IdLigne>)> = BTreeMap::new();
    for l in lignes.iter().filter(|l| !prises.contains(&l.id)) {
        let cotes = montants.entry(l.solde.unites().unsigned_abs()).or_default();
        if l.solde.unites() > 0 {
            cotes.0.push(l.id);
        } else {
            cotes.1.push(l.id);
        }
    }
    for (positives, negatives) in montants.into_values() {
        if positives.is_empty() || negatives.is_empty() {
            continue;
        }
        let un_contre_un = positives.len() == 1 && negatives.len() == 1;
        let mut ids = [positives, negatives].concat();
        ids.sort();
        if un_contre_un {
            p.groupes.push(ids);
        } else {
            p.ambigues.push(ids);
        }
    }
    p.groupes.sort();
    Ok(p)
}
