//! Journal, grand-livre et balance (article 19, pages 22 et 23), recalculés des écritures
//! validées données par l'appelant, qui choisit exercice et dates.

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};

use crate::compte::{NumeroCompte, Sens};
use crate::ecriture::{CodeJournal, EcritureValidee, RefEcriture, totaux_lignes};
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

/// Journaux auxiliaires (article 19) : les écritures de chaque journal, dans
/// l'ordre du livre-journal.
pub fn journaux_auxiliaires<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> BTreeMap<CodeJournal, Vec<&'a EcritureValidee>> {
    let mut journaux: BTreeMap<CodeJournal, Vec<_>> = BTreeMap::new();
    for e in livre_journal(ecritures) {
        journaux
            .entry(e.donnees().journal.clone())
            .or_default()
            .push(e);
    }
    journaux
}

/// Un mois d'un journal auxiliaire, sur la date d'enregistrement.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CleCentralisation {
    pub annee: i32,
    pub mois: u32,
    pub journal: CodeJournal,
}

/// Centralisation mensuelle des journaux auxiliaires (article 19) : cumuls par
/// compte de chaque journal, mois par mois.
pub fn centralisation<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Result<BTreeMap<CleCentralisation, Balance>, Erreur> {
    let mut mois: BTreeMap<CleCentralisation, Vec<&EcritureValidee>> = BTreeMap::new();
    for e in ecritures {
        let d = e.donnees();
        mois.entry(CleCentralisation {
            annee: d.date_enregistrement.year(),
            mois: d.date_enregistrement.month(),
            journal: d.journal.clone(),
        })
        .or_default()
        .push(e);
    }
    mois.into_iter()
        .map(|(cle, e)| Ok((cle, Balance::de(e)?)))
        .collect()
}

/// Une ligne de la balance générale. Les soldes sont signés : positifs s'ils
/// sont débiteurs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LigneBalance {
    pub ouverture: Montant,
    pub mouvements: Cumuls,
    pub solde: Montant,
}

/// Totaux d'une balance générale, soldes débiteurs et créditeurs à part (les
/// créditeurs en valeur positive).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TotauxBalance {
    pub ouverture: Cumuls,
    pub mouvements: Cumuls,
    pub soldes: Cumuls,
}

/// Balance générale (article 19) : solde à l'ouverture de l'exercice, cumuls
/// des mouvements depuis l'ouverture, solde à la date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BalanceGenerale(pub BTreeMap<NumeroCompte, LigneBalance>);

fn ranger(soldes: &mut Somme, solde: Montant) -> Result<(), Erreur> {
    if solde < Montant::ZERO {
        soldes.ajouter(Sens::Credit, solde.oppose()?);
    } else {
        soldes.ajouter(Sens::Debit, solde);
    }
    Ok(())
}

impl BalanceGenerale {
    /// `ouverture` : cumuls des écritures d'à-nouveaux ; `mouvements` : ceux
    /// des autres écritures, de l'ouverture à la date voulue.
    pub fn nouvelle(ouverture: &Balance, mouvements: &Balance) -> Result<Self, Erreur> {
        let mut lignes: BTreeMap<NumeroCompte, LigneBalance> = BTreeMap::new();
        for (numero, c) in &ouverture.0 {
            lignes.entry(numero.clone()).or_default().ouverture = c.solde()?;
        }
        for (numero, c) in &mouvements.0 {
            lignes.entry(numero.clone()).or_default().mouvements = *c;
        }
        for l in lignes.values_mut() {
            l.solde = montant(
                i128::from(l.ouverture.unites()) + i128::from(l.mouvements.debit.unites())
                    - i128::from(l.mouvements.credit.unites()),
            )?;
        }
        Ok(BalanceGenerale(lignes))
    }

    /// Les comptes dont le numéro commence par l'un des préfixes.
    pub fn des_comptes(&self, prefixes: &[&str]) -> Self {
        BalanceGenerale(
            self.0
                .iter()
                .filter(|(n, _)| prefixes.iter().any(|p| n.as_str().starts_with(p)))
                .map(|(n, l)| (n.clone(), *l))
                .collect(),
        )
    }

    /// Comptes 40 (fournisseurs) et 41 (clients), subdivisions comprises. Ce
    /// n'est pas une balance par tiers : une ligne d'écriture ne nomme pas de
    /// tiers.
    pub fn des_comptes_de_tiers(&self) -> Self {
        self.des_comptes(&["40", "41"])
    }

    pub fn totaux(&self) -> Result<TotauxBalance, Erreur> {
        let (mut ouverture, mut mouvements, mut soldes) =
            (Somme::default(), Somme::default(), Somme::default());
        for l in self.0.values() {
            ranger(&mut ouverture, l.ouverture)?;
            ranger(&mut soldes, l.solde)?;
            mouvements.ajouter(Sens::Debit, l.mouvements.debit);
            mouvements.ajouter(Sens::Credit, l.mouvements.credit);
        }
        Ok(TotauxBalance {
            ouverture: ouverture.cumuls()?,
            mouvements: mouvements.cumuls()?,
            soldes: soldes.cumuls()?,
        })
    }
}
