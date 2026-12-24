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
    fn ajouter(&mut self, sens: Sens, montant: Montant) -> Result<(), Erreur> {
        let total = match sens {
            Sens::Debit => &mut self.debit,
            Sens::Credit => &mut self.credit,
        };
        *total = total.plus(montant)?;
        Ok(())
    }

    /// Débit moins crédit : positif si le solde est débiteur.
    pub fn solde(self) -> Result<Montant, Erreur> {
        self.debit.moins(self.credit)
    }
}

/// Totaux du livre-journal, additionnés écriture par écriture.
pub fn totaux_journal<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Result<Cumuls, Erreur> {
    let mut totaux = Cumuls::default();
    for e in ecritures {
        let (debit, credit) = totaux_lignes(e.lignes())?;
        totaux.debit = totaux.debit.plus(debit)?;
        totaux.credit = totaux.credit.plus(credit)?;
    }
    Ok(totaux)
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
    let mut livre: BTreeMap<NumeroCompte, CompteGrandLivre> = BTreeMap::new();
    for e in livre_journal(ecritures) {
        let d = e.donnees();
        for l in e.lignes() {
            let compte = livre.entry(l.compte.clone()).or_default();
            compte.cumuls.ajouter(l.sens, l.montant)?;
            compte.mouvements.push(Mouvement {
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
    Ok(livre)
}

/// Balance générale. Le solde d'ouverture est la balance des écritures
/// antérieures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Balance(pub BTreeMap<NumeroCompte, Cumuls>);

impl Balance {
    pub fn de<'a>(
        ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
    ) -> Result<Self, Erreur> {
        let mut balance = Balance::default();
        for l in ecritures.into_iter().flat_map(EcritureValidee::lignes) {
            balance
                .0
                .entry(l.compte.clone())
                .or_default()
                .ajouter(l.sens, l.montant)?;
        }
        Ok(balance)
    }

    /// Cumuls d'un compte, nuls s'il est absent.
    pub fn compte(&self, numero: &NumeroCompte) -> Cumuls {
        self.0.get(numero).copied().unwrap_or_default()
    }

    pub fn totaux(&self) -> Result<Cumuls, Erreur> {
        Ok(Cumuls {
            debit: Montant::somme(self.0.values().map(|c| c.debit))?,
            credit: Montant::somme(self.0.values().map(|c| c.credit))?,
        })
    }

    pub fn somme_des_soldes(&self) -> Result<Montant, Erreur> {
        self.0
            .values()
            .try_fold(Montant::ZERO, |somme, c| somme.plus(c.solde()?))
    }
}
