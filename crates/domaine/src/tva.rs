//! État préparatoire de TVA à partir des comptes 443 (facturée), 445
//! (récupérable) et 444 (due ou crédit), pages 243 et 244 du scan officiel.
//!
//! Ce n'est pas une déclaration : aucun formulaire, aucune échéance ni règle
//! d'exigibilité (décision 12). Aucun taux n'est écrit ici, et aucune base hors
//! taxes n'est déduite d'un taux.
//!
//! La liquidation ne se devine pas : elle est ce qui est passé dans un journal
//! de liquidation désigné par l'utilisateur. Ses lignes 443 et 445 sont mises à
//! part ; tout le reste est mouvement. Une écriture d'un autre journal qui
//! ressemble à une liquidation est seulement signalée.

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::chiffre::{Chiffre, LigneSource, Orientation, en_montant};
use crate::compte::NumeroCompte;
use crate::ecriture::{CodeJournal, RefEcriture};
use crate::erreur::Erreur;
use crate::montant::Montant;

pub const COMPTE_COLLECTEE: &str = "443";
pub const COMPTE_DEDUCTIBLE: &str = "445";
pub const COMPTE_DUE: &str = "444";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NatureTva {
    Collectee,
    Deductible,
    /// Compte 444 : positif si la TVA est due, négatif pour un crédit.
    Due,
}

impl NatureTva {
    pub fn de(compte: &NumeroCompte) -> Option<Self> {
        let n = compte.as_str();
        [
            (COMPTE_COLLECTEE, NatureTva::Collectee),
            (COMPTE_DEDUCTIBLE, NatureTva::Deductible),
            (COMPTE_DUE, NatureTva::Due),
        ]
        .into_iter()
        .find_map(|(prefixe, nature)| n.starts_with(prefixe).then_some(nature))
    }

    fn orientation(self) -> Orientation {
        match self {
            NatureTva::Deductible => Orientation::Debit,
            NatureTva::Collectee | NatureTva::Due => Orientation::Credit,
        }
    }
}

/// Un taux réglé par l'utilisateur. Une ligne d'écriture ne porte pas de taux :
/// il se reconnaît au compte mouvementé, ou à ses subdivisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TauxTva {
    pub libelle: String,
    /// En centièmes de pour cent. Indicatif : aucun calcul ne s'en sert.
    pub centiemes: u32,
    pub comptes: Vec<NumeroCompte>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompteTva {
    pub compte: NumeroCompte,
    pub nature: NatureTva,
    /// Solde au début de la période, à-nouveaux compris.
    pub ouverture: Chiffre,
    pub mouvements: Chiffre,
    /// Lignes 443 et 445 des journaux de liquidation ; toujours vide pour 444.
    pub liquidation: Chiffre,
    /// Solde à la fin de la période.
    pub solde: Montant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoisTva {
    pub annee: i32,
    pub mois: u32,
    pub collectee: Chiffre,
    pub deductible: Chiffre,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvaParTaux {
    pub nature: NatureTva,
    /// Absent : comptes qu'aucun taux réglé ne couvre.
    pub taux: Option<TauxTva>,
    pub montant: Chiffre,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EtatTva {
    pub du: NaiveDate,
    pub au: NaiveDate,
    pub comptes: Vec<CompteTva>,
    /// Les mois mouvementés, sur la date d'enregistrement.
    pub mois: Vec<MoisTva>,
    pub taux: Vec<TvaParTaux>,
    /// TVA facturée de la période, hors liquidation.
    pub collectee: Montant,
    /// TVA récupérable de la période, hors liquidation.
    pub deductible: Montant,
    /// Collectée moins déductible de la période ; négatif : crédit.
    pub ecart: Montant,
    /// Solde créditeur du compte 444 à la fin de la période.
    pub a_payer: Montant,
    /// Écritures de la période hors des journaux de liquidation qui soldent à
    /// la fois 443 et 445, ou l'un des deux par 444. Comptées en mouvements.
    pub ressemblent_a_une_liquidation: Vec<RefEcriture>,
}

#[derive(Default)]
struct Tas {
    ouverture: Vec<LigneSource>,
    mouvements: Vec<LigneSource>,
    liquidation: Vec<LigneSource>,
}

/// État de la période `du`..`au`. `lignes` : celles d'un seul exercice, au
/// moins tous ses comptes 44. Les lignes des `journaux_d_ouverture` donnent
/// l'ouverture, selon leur date de valeur, comme à la balance générale.
pub fn etat_tva(
    lignes: &[LigneSource],
    du: NaiveDate,
    au: NaiveDate,
    journaux_d_ouverture: &[CodeJournal],
    journaux_de_liquidation: &[CodeJournal],
    taux: &[TauxTva],
) -> Result<EtatTva, Erreur> {
    // Par écriture : débit net du 443, crédit net du 445, présence du 444.
    let mut formes: BTreeMap<&RefEcriture, (i128, i128, bool)> = BTreeMap::new();
    let mut tas: BTreeMap<NumeroCompte, (NatureTva, Tas)> = BTreeMap::new();
    let mut mois: BTreeMap<(i32, u32), [Vec<LigneSource>; 2]> = BTreeMap::new();
    let mut par_taux: BTreeMap<(NatureTva, Option<usize>), Vec<LigneSource>> = BTreeMap::new();
    for l in lignes {
        let Some(nature) = NatureTva::de(&l.compte) else {
            continue;
        };
        let a_nouveau = journaux_d_ouverture.contains(&l.ecriture.journal);
        let date = if a_nouveau {
            l.date_valeur
        } else {
            l.date_enregistrement
        };
        if date > au {
            continue;
        }
        let (_, t) = tas
            .entry(l.compte.clone())
            .or_insert_with(|| (nature, Tas::default()));
        if a_nouveau || date < du {
            t.ouverture.push(l.clone());
        } else if nature != NatureTva::Due && journaux_de_liquidation.contains(&l.ecriture.journal)
        {
            t.liquidation.push(l.clone());
        } else {
            t.mouvements.push(l.clone());
            if !journaux_de_liquidation.contains(&l.ecriture.journal) {
                let forme = formes.entry(&l.ecriture).or_default();
                match nature {
                    NatureTva::Collectee => forme.0 += Orientation::Debit.valeur(l),
                    NatureTva::Deductible => forme.1 += Orientation::Credit.valeur(l),
                    NatureTva::Due => forme.2 = true,
                }
            }
            if nature != NatureTva::Due {
                let m = mois.entry((date.year(), date.month())).or_default();
                m[usize::from(nature == NatureTva::Deductible)].push(l.clone());
                // Le préfixe le plus long l'emporte.
                let rang = taux
                    .iter()
                    .enumerate()
                    .flat_map(|(i, t)| t.comptes.iter().map(move |c| (c.as_str(), i)))
                    .filter(|(c, _)| l.compte.as_str().starts_with(c))
                    .max_by_key(|(c, _)| c.len())
                    .map(|(_, i)| i);
                par_taux.entry((nature, rang)).or_default().push(l.clone());
            }
        }
    }

    let (mut collectee, mut deductible, mut a_payer) = (0_i128, 0_i128, 0_i128);
    let comptes = tas
        .into_iter()
        .map(|(compte, (nature, t))| {
            let orientation = nature.orientation();
            let ouverture = Chiffre::de(orientation, t.ouverture)?;
            let mouvements = Chiffre::de(orientation, t.mouvements)?;
            let liquidation = Chiffre::de(orientation, t.liquidation)?;
            let solde = en_montant(
                i128::from(ouverture.montant.unites())
                    + i128::from(mouvements.montant.unites())
                    + i128::from(liquidation.montant.unites()),
            )?;
            match nature {
                NatureTva::Collectee => collectee += i128::from(mouvements.montant.unites()),
                NatureTva::Deductible => deductible += i128::from(mouvements.montant.unites()),
                NatureTva::Due => a_payer += i128::from(solde.unites()),
            }
            Ok(CompteTva {
                compte,
                nature,
                ouverture,
                mouvements,
                liquidation,
                solde,
            })
        })
        .collect::<Result<Vec<_>, Erreur>>()?;
    let mois = mois
        .into_iter()
        .map(|((annee, mois), [c, d])| {
            Ok(MoisTva {
                annee,
                mois,
                collectee: Chiffre::de(Orientation::Credit, c)?,
                deductible: Chiffre::de(Orientation::Debit, d)?,
            })
        })
        .collect::<Result<_, Erreur>>()?;
    let taux = par_taux
        .into_iter()
        .map(|((nature, rang), lignes)| {
            Ok(TvaParTaux {
                nature,
                taux: rang.map(|i| taux[i].clone()),
                montant: Chiffre::de(nature.orientation(), lignes)?,
            })
        })
        .collect::<Result<_, Erreur>>()?;
    Ok(EtatTva {
        du,
        au,
        comptes,
        mois,
        taux,
        collectee: en_montant(collectee)?,
        deductible: en_montant(deductible)?,
        ecart: en_montant(collectee - deductible)?,
        a_payer: en_montant(a_payer)?,
        ressemblent_a_une_liquidation: formes
            .into_iter()
            .filter(|(_, (collectee, deductible, due))| {
                let (c, d) = (*collectee > 0, *deductible > 0);
                (c && d) || (*due && (c || d))
            })
            .map(|(ecriture, _)| ecriture.clone())
            .collect(),
    })
}
