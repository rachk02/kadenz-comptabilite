//! Rapprochement bancaire : relevé, pointage et état qui explique le solde
//! ligne par ligne. Signes : dans les livres le débit est positif, à la banque
//! le crédit est positif ; un même mouvement a donc le même signe des deux
//! côtés.

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::lettrage::IdLigne;
use crate::message::MessageCompose;
use crate::{Erreur, Montant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneReleve {
    pub date: NaiveDate,
    pub libelle: String,
    pub reference: String,
    /// Positif : au crédit du relevé (argent reçu).
    pub montant: Montant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Releve {
    pub ouverture: Montant,
    pub cloture: Montant,
    pub lignes: Vec<LigneReleve>,
}

impl Releve {
    /// Ouverture plus mouvements égale clôture.
    pub fn ecart(&self) -> Result<Montant, Erreur> {
        let attendu = self
            .ouverture
            .plus(Montant::somme(self.lignes.iter().map(|l| l.montant))?)?;
        difference(self.cloture, attendu)
    }
}

pub(crate) fn difference(a: Montant, b: Montant) -> Result<Montant, Erreur> {
    a.unites()
        .checked_sub(b.unites())
        .map(Montant::new)
        .ok_or(Erreur::Depassement)
}

/// Une ligne des livres ou du relevé. La ligne d'ordre 0 d'un relevé est son
/// solde d'ouverture, gardé pour le premier relevé du compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IdElement {
    Livres(IdLigne),
    Banque { releve: i64, ordre: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub id: IdElement,
    pub date: NaiveDate,
    pub libelle: String,
    pub reference: String,
    pub montant: Montant,
    pub pointage: Option<i64>,
}

fn totaux<'a>(e: impl IntoIterator<Item = &'a Element>) -> Result<(Montant, Montant), Erreur> {
    let (mut livres, mut banque) = (Montant::ZERO, Montant::ZERO);
    for e in e {
        let cote = match e.id {
            IdElement::Livres(_) => &mut livres,
            IdElement::Banque { .. } => &mut banque,
        };
        *cote = cote.plus(e.montant)?;
    }
    Ok((livres, banque))
}

/// Un pointage réunit au moins deux éléments dont le total des livres égale
/// celui de la banque (une ligne et sa correction se pointent sans relevé). Des
/// lignes de banque seules restent en suspens, même si elles s'annulent.
pub fn pointable(elements: &[&Element]) -> Result<bool, Erreur> {
    let (livres, banque) = totaux(elements.iter().copied())?;
    let livres_presents = elements
        .iter()
        .any(|e| matches!(e.id, IdElement::Livres(_)));
    Ok(elements.len() >= 2 && livres_presents && livres == banque)
}

/// `solde_livres + banque en suspens = solde_banque + livres en suspens`, à
/// l'écart près, qui doit être nul.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EtatRapprochement {
    pub arrete: NaiveDate,
    pub solde_livres: Montant,
    pub solde_banque: Montant,
    /// Le solde de la banque n'est connu que jusqu'à ce mouvement : à montrer
    /// avec l'état.
    pub dernier_mouvement_banque: Option<NaiveDate>,
    /// Au relevé, pas encore dans les livres.
    pub banque_en_suspens: Vec<Element>,
    /// Dans les livres, pas encore au relevé.
    pub livres_en_suspens: Vec<Element>,
    pub ecart: Montant,
    /// Ce qui rend le solde des livres douteux, à montrer avec l'état.
    pub anomalie: Option<MessageCompose>,
}

/// `elements` : toute l'histoire du compte, des deux côtés (date
/// d'enregistrement pour les livres). Un pointage ne compte que si tous ses
/// éléments sont à la date d'arrêté.
pub fn etat(elements: &[Element], arrete: NaiveDate) -> Result<EtatRapprochement, Erreur> {
    let mut groupes: BTreeMap<i64, Vec<&Element>> = BTreeMap::new();
    for e in elements {
        if let Some(id) = e.pointage {
            groupes.entry(id).or_default().push(e);
        }
    }
    let mut soldes = BTreeMap::new();
    for (id, g) in groupes {
        soldes.insert(id, g.iter().all(|e| e.date <= arrete) && pointable(&g)?);
    }
    let presents = || elements.iter().filter(|e| e.date <= arrete);
    let (solde_livres, solde_banque) = totaux(presents())?;
    let mut suspens: Vec<Element> = presents()
        .filter(|e| !e.pointage.is_some_and(|id| soldes[&id]))
        .cloned()
        .collect();
    suspens.sort_by_key(|e| (e.date, e.id));
    let (susp_livres, susp_banque) = totaux(&suspens)?;
    let ecart = difference(
        solde_livres.plus(susp_banque)?,
        solde_banque.plus(susp_livres)?,
    )?;
    let (livres_en_suspens, banque_en_suspens) = suspens
        .into_iter()
        .partition(|e| matches!(e.id, IdElement::Livres(_)));
    let dernier_mouvement_banque = presents()
        .filter(|e| matches!(e.id, IdElement::Banque { .. }))
        .map(|e| e.date)
        .max();
    Ok(EtatRapprochement {
        arrete,
        dernier_mouvement_banque,
        solde_livres,
        solde_banque,
        banque_en_suspens,
        livres_en_suspens,
        ecart,
        anomalie: None,
    })
}
