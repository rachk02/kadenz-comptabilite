//! Journal, grand-livre et balance (article 19, pages 22 et 23), recalculés des écritures
//! validées données par l'appelant, qui choisit exercice et dates.

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::compte::{NumeroCompte, Sens};
use crate::ecriture::{EcritureValidee, RefEcriture, totaux_lignes};
use crate::erreur::Erreur;
use crate::montant::Montant;

/// Cumuls d'un compte ou d'un livre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cumuls {
    pub debit: Montant,
    pub credit: Montant,
}

impl Cumuls {
    /// Débit moins crédit : positif si le solde est débiteur.
    pub fn solde(self) -> Result<Montant, Erreur> {
        self.debit.moins(self.credit)
    }
}

fn montant(unites: i128) -> Result<Montant, Erreur> {
    i64::try_from(unites)
        .map(Montant::new)
        .map_err(|_| Erreur::Depassement)
}

/// Cumuls en cours d'addition, en i128 : une correction peut ramener dans les
/// bornes un total qui en est sorti, seul le résultat doit tenir.
#[derive(Debug, Clone, Copy, Default)]
struct Somme {
    debit: i128,
    credit: i128,
}

impl Somme {
    fn ajouter(&mut self, sens: Sens, ajout: Montant) {
        let total = match sens {
            Sens::Debit => &mut self.debit,
            Sens::Credit => &mut self.credit,
        };
        *total += i128::from(ajout.unites());
    }

    fn cumuls(self) -> Result<Cumuls, Erreur> {
        Ok(Cumuls {
            debit: montant(self.debit)?,
            credit: montant(self.credit)?,
        })
    }
}

/// Totaux du livre-journal, additionnés écriture par écriture.
pub fn totaux_journal<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Result<Cumuls, Erreur> {
    let mut totaux = Somme::default();
    for e in ecritures {
        let (debit, credit) = totaux_lignes(e.lignes())?;
        totaux.ajouter(Sens::Debit, debit);
        totaux.ajouter(Sens::Credit, credit);
    }
    totaux.cumuls()
}

/// Livre-journal : dans l'ordre d'enregistrement puis de date de valeur
/// (article 22, 4°).
pub fn livre_journal<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Vec<&'a EcritureValidee> {
    let mut livre: Vec<_> = ecritures.into_iter().collect();
    livre.sort_by_key(|e| {
        let d = e.donnees();
        (d.date_enregistrement, d.date_valeur, e.rang())
    });
    livre
}

/// Une ligne du grand-livre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mouvement {
    pub date_enregistrement: NaiveDate,
    pub date_valeur: NaiveDate,
    pub ecriture: RefEcriture,
    pub reference_piece: String,
    pub libelle: String,
    pub sens: Sens,
    pub montant: Montant,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompteGrandLivre {
    pub mouvements: Vec<Mouvement>,
    pub cumuls: Cumuls,
}

/// Mouvements de chaque compte, dans l'ordre du livre-journal.
pub fn grand_livre<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Result<BTreeMap<NumeroCompte, CompteGrandLivre>, Erreur> {
    let mut comptes: BTreeMap<NumeroCompte, (Somme, Vec<Mouvement>)> = BTreeMap::new();
    for e in livre_journal(ecritures) {
        let d = e.donnees();
        for l in e.lignes() {
            let (somme, mouvements) = comptes.entry(l.compte.clone()).or_default();
            somme.ajouter(l.sens, l.montant);
            mouvements.push(Mouvement {
                date_enregistrement: d.date_enregistrement,
                date_valeur: d.date_valeur,
                ecriture: e.reference(),
                reference_piece: d.reference_piece.clone(),
                libelle: d.libelle.clone(),
                sens: l.sens,
                montant: l.montant,
            });
        }
    }
    comptes
        .into_iter()
        .map(|(numero, (somme, mouvements))| {
            let cumuls = somme.cumuls()?;
            Ok((numero, CompteGrandLivre { mouvements, cumuls }))
        })
        .collect()
}

/// Balance générale. Le solde d'ouverture est la balance des écritures
/// antérieures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Balance(pub BTreeMap<NumeroCompte, Cumuls>);

impl Balance {
    pub fn de<'a>(
        ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
    ) -> Result<Self, Erreur> {
        let mut sommes: BTreeMap<NumeroCompte, Somme> = BTreeMap::new();
        for l in ecritures.into_iter().flat_map(EcritureValidee::lignes) {
            sommes
                .entry(l.compte.clone())
                .or_default()
                .ajouter(l.sens, l.montant);
        }
        sommes
            .into_iter()
            .map(|(numero, somme)| Ok((numero, somme.cumuls()?)))
            .collect::<Result<_, Erreur>>()
            .map(Balance)
    }

    /// Cumuls d'un compte, nuls s'il est absent.
    pub fn compte(&self, numero: &NumeroCompte) -> Cumuls {
        self.0.get(numero).copied().unwrap_or_default()
    }

    pub fn totaux(&self) -> Result<Cumuls, Erreur> {
        let mut totaux = Somme::default();
        for c in self.0.values() {
            totaux.ajouter(Sens::Debit, c.debit);
            totaux.ajouter(Sens::Credit, c.credit);
        }
        totaux.cumuls()
    }

    pub fn somme_des_soldes(&self) -> Result<Montant, Erreur> {
        montant(
            self.0
                .values()
                .map(|c| i128::from(c.debit.unites()) - i128::from(c.credit.unites()))
                .sum(),
        )
    }
}
