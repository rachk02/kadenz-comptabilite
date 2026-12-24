//! Report des à-nouveaux et contre-passation, sans base ni écran.
//!
//! Article 34 : le bilan d'ouverture correspond au bilan de clôture précédent.
//! Les comptes de bilan (classes 1 à 5) sont repris solde par solde ; les
//! classes 6, 7 et 8 repartent de zéro et leur solde net va au compte 131
//! (bénéfice) ou 139 (perte), pages 221 du scan officiel (plan) et
//! fonctionnement du compte 13. Aucune affectation n'est faite ici.

use crate::compte::{NumeroCompte, Sens};
use crate::ecriture::Ligne;
use crate::erreur::Erreur;
use crate::livres::Balance;
use crate::montant::Montant;

pub const COMPTE_BENEFICE: &str = "131";
pub const COMPTE_PERTE: &str = "139";

/// Ce que l'exercice clos apporte au suivant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Lignes de l'à-nouveau, une par compte non soldé, dans l'ordre des
    /// numéros ; vide si tout est soldé.
    pub lignes: Vec<Ligne>,
    /// Résultat des classes 6, 7 et 8 : positif pour un bénéfice.
    pub resultat: Montant,
    /// Comptes de classe 9 non soldés : ils ne sont pas repris.
    pub non_repris: Vec<NumeroCompte>,
    /// La classe 9 ne s'équilibre pas seule : le report serait faux.
    pub classe_9_desequilibree: bool,
}

fn ligne(compte: NumeroCompte, solde: i128) -> Result<Ligne, Erreur> {
    let unites = i64::try_from(solde.unsigned_abs()).map_err(|_| Erreur::Depassement)?;
    let sens = if solde > 0 { Sens::Debit } else { Sens::Credit };
    Ok(Ligne::new(compte, sens, Montant::new(unites)))
}

/// `balance` : les cumuls du seul exercice clos, ses à-nouveaux compris.
pub fn report_a_nouveaux(balance: &Balance) -> Result<Report, Erreur> {
    let mut soldes = std::collections::BTreeMap::new();
    let (mut gestion, mut neuf) = (0_i128, 0_i128);
    let mut non_repris = Vec::new();
    for (compte, c) in &balance.0 {
        let solde = i128::from(c.debit.unites()) - i128::from(c.credit.unites());
        if solde == 0 {
            continue;
        }
        match compte.as_str().as_bytes().first() {
            Some(b'1'..=b'5') => {
                soldes.insert(compte.clone(), solde);
            }
            Some(b'6'..=b'8') => gestion += solde,
            _ => {
                neuf += solde;
                non_repris.push(compte.clone());
            }
        }
    }
    let resultat = Montant::new(i64::try_from(-gestion).map_err(|_| Erreur::Depassement)?);
    if gestion != 0 {
        let numero = if gestion < 0 {
            COMPTE_BENEFICE
        } else {
            COMPTE_PERTE
        };
        *soldes.entry(NumeroCompte::nouveau(numero)?).or_insert(0) += gestion;
    }
    Ok(Report {
        lignes: soldes
            .into_iter()
            .filter(|(_, s)| *s != 0)
            .map(|(compte, s)| ligne(compte, s))
            .collect::<Result<_, _>>()?,
        resultat,
        non_repris,
        classe_9_desequilibree: neuf != 0,
    })
}

/// Lignes de la contre-passation : mêmes comptes et montants, sens inversés.
pub fn contre_passation(lignes: &[Ligne]) -> Vec<Ligne> {
    lignes
        .iter()
        .map(|l| {
            let sens = match l.sens {
                Sens::Debit => Sens::Credit,
                Sens::Credit => Sens::Debit,
            };
            Ligne::new(l.compte.clone(), sens, l.montant)
        })
        .collect()
}

#[cfg(test)]
mod essais {
    use super::*;
    use crate::livres::Cumuls;

    fn balance(comptes: &[(&str, i64, i64)]) -> Balance {
        Balance(
            comptes
                .iter()
                .map(|&(n, debit, credit)| {
                    let c = Cumuls {
                        debit: Montant::new(debit),
                        credit: Montant::new(credit),
                    };
                    (NumeroCompte::nouveau(n).unwrap(), c)
                })
                .collect(),
        )
    }

    fn lu(r: &Report) -> Vec<(&str, Sens, i64)> {
        r.lignes
            .iter()
            .map(|l| (l.compte.as_str(), l.sens, l.montant.unites()))
            .collect()
    }

    #[test]
    fn benefice_perte_et_comptes_soldes() {
        let r = report_a_nouveaux(&balance(&[
            ("101", 0, 500),
            ("4111", 800, 800),
            ("5211", 800, 0),
            ("6011", 100, 0),
            ("7011", 0, 400),
        ]))
        .unwrap();
        assert_eq!(r.resultat, Montant::new(300));
        assert_eq!(
            lu(&r),
            [
                ("101", Sens::Credit, 500),
                ("131", Sens::Credit, 300),
                ("5211", Sens::Debit, 800)
            ]
        );
        let r = report_a_nouveaux(&balance(&[("5211", 0, 70), ("6011", 70, 0)])).unwrap();
        assert_eq!(r.resultat, Montant::new(-70));
        assert_eq!(lu(&r)[0], ("139", Sens::Debit, 70));
        assert!(report_a_nouveaux(&balance(&[])).unwrap().lignes.is_empty());
    }

    #[test]
    fn classe_9_ecartee_et_controlee() {
        let r = report_a_nouveaux(&balance(&[("901", 5, 0), ("905", 0, 5)])).unwrap();
        assert!(r.lignes.is_empty() && !r.classe_9_desequilibree);
        assert_eq!(r.non_repris.len(), 2);
        let r = report_a_nouveaux(&balance(&[("901", 5, 0)])).unwrap();
        assert!(r.classe_9_desequilibree);
    }
}
