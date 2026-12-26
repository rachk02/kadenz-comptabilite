//! États du Système minimal de trésorerie : bilan et compte de résultat (modèle
//! p. 1081 du scan officiel) et journal de trésorerie (note 4, p. 1086).
//!
//! Le texte officiel ne donne aucune correspondance entre ces lignes et les
//! comptes : toute la table `etats/smt-choix.csv` est un choix du logiciel, à
//! montrer comme tel sous les états.
//!
//! La formule imprimée `G = C-D+E-F` cite D et E qu'aucune ligne ne porte : le
//! résultat, et donc le total du passif, ne se calculent pas.
//!
//! Les recettes et les dépenses viennent des écritures qui mouvementent la
//! trésorerie, ventilées par leurs contreparties.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use chrono::{Datelike, NaiveDate};
use compta_domaine::{EcritureValidee, Montant, NumeroCompte, RefEcriture, Sens};

use crate::{Anomalie, ErreurEtat, Raison, Selection, Soldes, lignes};

/// Journal des à-nouveaux (`compta_stockage::JOURNAL_A_NOUVEAUX`) : ses
/// écritures ne sont ni des recettes ni des dépenses.
const A_NOUVEAUX: &str = "AN";

const ACTIF: &str = "BILAN SMT - ACTIF";
const PASSIF: &str = "BILAN SMT - PASSIF";
const RESULTAT: &str = "COMPTE DE RESULTAT SMT";

/// Pourquoi un montant n'est pas montré. Jamais remplacé par zéro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motif {
    /// Lignes D et E de la formule du résultat.
    ResultatNonElucide,
    SansExercicePrecedent,
    /// Écritures dont la part payée ne se déduit pas des comptes.
    EcrituresAVentiler(usize),
    /// Rien dans les écritures ne le donne.
    ASaisir,
}

impl fmt::Display for Motif {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Motif::ASaisir => f.write_str("À saisir."),
            Motif::ResultatNonElucide => f.write_str(
                "Non calculé : la formule officielle G = C-D+E-F (p. 1081) cite des lignes D \
                 et E que le modèle ne porte pas.",
            ),
            Motif::SansExercicePrecedent => f.write_str("Non calculé : pas d'exercice précédent."),
            Motif::EcrituresAVentiler(n) => write!(
                f,
                "Non calculé : {n} écriture(s) de trésorerie à ventiler entre recettes et dépenses."
            ),
        }
    }
}

pub type Case = Result<Montant, Motif>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneSmt {
    /// Rang de la ligne dans son état, tel que dans `notes/smt.csv`.
    pub ordre: u8,
    /// Colonne « NOTE » imprimée (numéro de note ou lettre).
    pub note: String,
    pub libelle: String,
    pub page_pdf: u16,
    pub montant: Case,
    pub precedent: Case,
    /// Comptes du montant de l'exercice.
    pub comptes: Vec<(NumeroCompte, Montant)>,
}

/// Colonne du compte de résultat qui reçoit une part d'écriture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rubrique {
    /// Lignes 2 ou 3 (recettes), 5 à 10 (dépenses).
    Ligne(u8),
    /// Achats de matières et fournitures : ligne 5 du compte de résultat, colonne
    /// propre à la note 4 (`Ligne(5)` saisie vaut achats de marchandises).
    Matieres,
    /// Emprunt, exploitant, immobilisation : hors du compte de résultat.
    /// Montant positif pour une entrée, négatif pour une sortie.
    Hors,
}

/// Ventilations données par l'utilisateur. Une ventilation vaut si recettes
/// moins dépenses plus hors résultat égale le mouvement de trésorerie.
pub type Ventilations = BTreeMap<RefEcriture, Vec<(Rubrique, Montant)>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AVentiler {
    pub ecriture: RefEcriture,
    /// Entrée (positive) ou sortie (négative) de trésorerie.
    pub mouvement: Montant,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Smt {
    pub actif: Vec<LigneSmt>,
    pub total_actif: Option<(Montant, Option<Montant>)>,
    pub passif: Vec<LigneSmt>,
    /// Toujours non calculé : il contient le résultat.
    pub total_passif: Option<Motif>,
    pub resultat: Vec<LigneSmt>,
    /// Comptes de bilan sans ligne dans le modèle.
    pub anomalies: Vec<Anomalie>,
    /// Résultat d'exercices antérieurs resté au compte 13 (débit moins crédit).
    pub resultat_anterieur: Montant,
    /// Entrées et sorties hors compte de résultat de l'exercice, par compte.
    pub hors_resultat: Vec<(NumeroCompte, Montant)>,
    /// Part hors compte de résultat donnée par les ventilations saisies.
    pub hors_resultat_saisi: Montant,
    /// Paiements dont la rubrique ne se déduit pas du compte (fournisseurs,
    /// TVA) : comptés en « autres », à préciser par une ventilation.
    pub a_preciser: Vec<RefEcriture>,
    /// Les écritures qui bloquent l'exercice ou le précédent (leur référence
    /// porte l'exercice).
    pub a_ventiler: Vec<AVentiler>,
    /// À montrer sous les états : le renvoi (1) des immobilisations (p. 1081),
    /// et que les montants sont toutes taxes comprises s'il y a de la TVA.
    pub mentions: Vec<String>,
}

struct Choix {
    etat: String,
    ordre: u8,
    comptes: Selection,
}

struct Table(Vec<Choix>);

impl Table {
    fn lire() -> Result<Self, ErreurEtat> {
        lignes(include_str!("../../plan/donnees/etats/smt-choix.csv"))?
            .iter()
            .map(|l| {
                let champ = |i| l.get(i).unwrap_or_default();
                let refus = || ErreurEtat::Table(format!("SMT : {l:?}"));
                Ok(Choix {
                    etat: champ(0).into(),
                    ordre: champ(1).parse().map_err(|_| refus())?,
                    comptes: Selection::lire(champ(2)).ok_or_else(refus)?,
                })
            })
            .collect::<Result<_, _>>()
            .map(Table)
    }

    /// La ligne de l'état `etat` qui prend le compte, au préfixe le plus précis.
    fn placer(&self, etat: &str, compte: &str, solde: Montant) -> Option<u8> {
        self.0
            .iter()
            .filter(|c| c.etat == etat)
            .filter_map(|c| {
                let prise = c.comptes.prend(compte, solde.unites())?;
                Some((prise.precision, c.ordre))
            })
            .max_by_key(|p| p.0)
            .map(|p| p.1)
    }

    fn prend(&self, etat: &str, compte: &str) -> bool {
        self.placer(etat, compte, Montant::ZERO).is_some()
    }

    fn tresorerie(&self, compte: &NumeroCompte) -> bool {
        self.prend("TRESORERIE", compte.as_str())
    }
}

/// Lignes d'un état du modèle, sans les en-têtes ni le renvoi de bas de tableau.
fn modele(etat: &str) -> Result<Vec<LigneSmt>, ErreurEtat> {
    Ok(lignes(include_str!("../../plan/donnees/notes/smt.csv"))?
        .iter()
        .filter(|l| l.get(0) == Some(etat))
        .filter_map(|l| {
            let champ = |i| l.get(i).unwrap_or_default().to_string();
            let libelle = champ(3);
            let en_tete = libelle.starts_with("COLONNES") || libelle.starts_with("(1)");
            (!en_tete).then(|| LigneSmt {
                ordre: champ(1).parse().unwrap_or(0),
                note: champ(2),
                libelle,
                page_pdf: champ(5).parse().unwrap_or(0),
                montant: Ok(Montant::ZERO),
                precedent: Err(Motif::SansExercicePrecedent),
                comptes: Vec::new(),
            })
        })
        .collect())
}

/// Débit moins crédit d'une ligne.
fn signe(sens: Sens, montant: Montant) -> Result<Montant, ErreurEtat> {
    Ok(match sens {
        Sens::Debit => montant,
        Sens::Credit => montant.oppose()?,
    })
}

fn ajouter(
    cumul: &mut BTreeMap<NumeroCompte, Montant>,
    compte: &NumeroCompte,
    montant: Montant,
) -> Result<(), ErreurEtat> {
    let case = cumul.entry(compte.clone()).or_default();
    *case = case.plus(montant)?;
    Ok(())
}

fn soldes(ecritures: &[EcritureValidee]) -> Result<Soldes, ErreurEtat> {
    let mut soldes = Soldes::new();
    for l in ecritures.iter().flat_map(EcritureValidee::lignes) {
        ajouter(&mut soldes, &l.compte, signe(l.sens, l.montant)?)?;
    }
    Ok(soldes)
}

fn reference(e: &EcritureValidee) -> RefEcriture {
    let d = e.donnees();
    RefEcriture {
        exercice: d.exercice.clone(),
        journal: d.journal.clone(),
        numero: e.numero(),
    }
}

/// Une écriture vue de la trésorerie.
struct Mouvement<'a> {
    /// Entrée (positive) ou sortie (négative).
    total: Montant,
    /// Contreparties hors trésorerie, en entrée positive ou sortie négative ;
    /// absentes si elles sont des deux côtés (une part n'a pas été payée ou
    /// encaissée, et rien ne dit laquelle).
    contreparties: Option<Vec<(&'a NumeroCompte, Montant)>>,
}

fn mouvement<'a>(
    table: &Table,
    e: &'a EcritureValidee,
) -> Result<Option<Mouvement<'a>>, ErreurEtat> {
    let mut total = Montant::ZERO;
    let mut autres = Vec::new();
    let mut sens = BTreeSet::new();
    for l in e.lignes() {
        if table.tresorerie(&l.compte) {
            total = total.plus(signe(l.sens, l.montant)?)?;
        } else {
            sens.insert(l.sens == Sens::Credit);
            autres.push((&l.compte, signe(l.sens, l.montant)?.oppose()?));
        }
    }
    // Sans trésorerie, ou un virement entre comptes de trésorerie. Un total nul
    // avec des contreparties est une recette et une dépense compensées : elles ne
    // s'effacent pas, elles se ventilent.
    let tresorerie = e.lignes().iter().any(|l| table.tresorerie(&l.compte));
    if total == Montant::ZERO && (!tresorerie || autres.is_empty()) {
        return Ok(None);
    }
    Ok(Some(Mouvement {
        total,
        contreparties: (sens.len() == 1 && total != Montant::ZERO).then_some(autres),
    }))
}

#[derive(Default)]
struct Flux {
    /// Par ligne du compte de résultat, puis par compte, en montants positifs.
    rubriques: BTreeMap<u8, BTreeMap<NumeroCompte, Montant>>,
    hors: BTreeMap<NumeroCompte, Montant>,
    /// Parts données par les ventilations : sans compte de contrepartie.
    saisies: BTreeMap<u8, Montant>,
    hors_saisi: Montant,
    a_preciser: Vec<RefEcriture>,
    a_ventiler: Vec<AVentiler>,
}

/// Une écriture de correction en négatif.
fn correction(e: &EcritureValidee) -> bool {
    e.lignes().iter().any(|l| l.corrige.is_some())
}

/// Le net des parts égale le mouvement. Une part de sens contraire n'est admise
/// que sur la ligne de recettes ou de dépenses, et dans la limite des charges et
/// produits (classes 6 et 7) que l'écriture porte de ce côté : frais, agios,
/// escomptes, avec leur TVA (montants toutes taxes comprises). Jamais de recette
/// ni de dépense inventée. Les montants d'une correction en négatif sont
/// négatifs. Total nul (recette et dépense compensées) : voir [`compensee`].
fn ventilation_valide(
    table: &Table,
    parts: &[(Rubrique, Montant)],
    total: Montant,
    e: &EcritureValidee,
) -> Result<bool, ErreurEtat> {
    let correction = correction(e);
    let nul = total == Montant::ZERO;
    let contraire = |m: Montant| {
        if nul {
            m.unites() < 0
        } else {
            m.unites().signum() != total.unites().signum()
        }
    };
    let (mut frais, mut taxes) = (Montant::ZERO, Montant::ZERO);
    for l in e.lignes() {
        let effet = signe(l.sens, l.montant)?.oppose()?;
        if !contraire(effet) {
            continue;
        }
        if l.compte.as_str().starts_with(['6', '7']) {
            frais = frais.moins(effet)?;
        } else if table.prend("TVA", l.compte.as_str()) {
            taxes = taxes.moins(effet)?;
        }
    }
    if frais != Montant::ZERO {
        frais = frais.plus(taxes)?;
    }
    let (mut somme, mut contre) = (Montant::ZERO, Montant::ZERO);
    let (mut entrees, mut sorties) = (0u64, 0u64);
    for (rubrique, montant) in parts {
        let effet = match rubrique {
            Rubrique::Ligne(2 | 3) | Rubrique::Hors => *montant,
            Rubrique::Ligne(5..=10) | Rubrique::Matieres => montant.oppose()?,
            Rubrique::Ligne(_) => return Ok(false),
        };
        if *rubrique != Rubrique::Hors && (montant.unites() < 0) != correction {
            return Ok(false);
        }
        // Le côté (recette ou dépense) : une correction reste du même côté.
        if (effet.unites() > 0) != correction {
            entrees = entrees.saturating_add(effet.unites().unsigned_abs());
        } else {
            sorties = sorties.saturating_add(effet.unites().unsigned_abs());
        }
        if !nul && contraire(effet) {
            if *rubrique == Rubrique::Hors {
                return Ok(false);
            }
            contre = contre.moins(effet)?;
        }
        somme = somme.plus(effet)?;
    }
    if nul {
        let (entree, sortie) = compensee(table, e);
        return Ok(!parts.is_empty() && somme == total && entrees <= entree && sorties <= sortie);
    }
    Ok(somme == total && contre.unites().unsigned_abs() <= frais.unites().unsigned_abs())
}

/// Plafonds d'une écriture compensée, côté recettes puis dépenses : le plus petit
/// de ce qui est passé par la trésorerie et de ce que les contreparties portent.
fn compensee(table: &Table, e: &EcritureValidee) -> (u64, u64) {
    let mut tresorerie = [0u64; 2];
    let mut autres = [0u64; 2];
    for l in e.lignes() {
        let m = l.montant.unites().unsigned_abs();
        let debit = l.sens == Sens::Debit;
        let (cumul, entre) = if table.tresorerie(&l.compte) {
            (&mut tresorerie, debit)
        } else {
            (&mut autres, !debit)
        };
        let cote = usize::from(!entre);
        cumul[cote] = cumul[cote].saturating_add(m);
    }
    (tresorerie[0].min(autres[0]), tresorerie[1].min(autres[1]))
}

/// Ce que l'utilisateur a dit d'une écriture.
enum Dit {
    /// Sa ventilation, ou celle qu'elle corrige, en négatif.
    Parts(Vec<(Rubrique, Montant)>),
    /// Rien qui vaille : les comptes décident.
    Rien,
}

fn dit(
    table: &Table,
    e: &EcritureValidee,
    total: Montant,
    ventilations: &Ventilations,
) -> Result<Dit, ErreurEtat> {
    if let Some(parts) = ventilations.get(&reference(e))
        && ventilation_valide(table, parts, total, e)?
    {
        return Ok(Dit::Parts(parts.clone()));
    }
    // Une correction en négatif d'une écriture ventilée annule sa ventilation.
    let mut cibles = e.lignes().iter().map(|l| l.corrige.as_ref());
    let premiere = cibles.next().flatten();
    if let Some(cible) = premiere
        && cibles.all(|c| c == premiere)
        && let Some(parts) = ventilations.get(cible)
    {
        let inverses = parts
            .iter()
            .map(|&(r, m)| Ok((r, m.oppose()?)))
            .collect::<Result<Vec<_>, ErreurEtat>>()?;
        if ventilation_valide(table, &inverses, total, e)? {
            return Ok(Dit::Parts(inverses));
        }
    }
    Ok(Dit::Rien)
}

/// Entrée (positive) ou sortie (négative) de trésorerie d'une écriture ; `None`
/// sans mouvement d'ensemble (à-nouveaux, virement, écriture hors trésorerie) :
/// rien à ventiler.
pub fn mouvement_tresorerie(e: &EcritureValidee) -> Result<Option<Montant>, ErreurEtat> {
    if e.donnees().journal.as_str() == A_NOUVEAUX {
        return Ok(None);
    }
    Ok(mouvement(&Table::lire()?, e)?.map(|m| m.total))
}

/// La règle que [`calculer`] applique avant de retenir une ventilation saisie.
pub fn ventilation_acceptee(
    e: &EcritureValidee,
    parts: &[(Rubrique, Montant)],
) -> Result<bool, ErreurEtat> {
    match mouvement_tresorerie(e)? {
        Some(total) => ventilation_valide(&Table::lire()?, parts, total, e),
        None => Ok(false),
    }
}

/// Le côté des contreparties dit recette ou dépense : une correction en
/// négatif reste du même côté, avec un montant négatif.
fn cote_recette(table: &Table, e: &EcritureValidee) -> bool {
    e.lignes()
        .iter()
        .any(|l| !table.tresorerie(&l.compte) && l.sens == Sens::Credit)
}

/// Place chaque contrepartie : sa rubrique du compte de résultat et sa colonne
/// de la note 4, décidées ensemble pour que les deux se recoupent. La TVA (443,
/// 445) suit les autres quand elles vont toutes au même endroit, comme un
/// règlement à terme toutes taxes comprises ; sinon elle reste en « autres » des
/// deux côtés.
fn places<'a>(
    table: &Table,
    contreparties: &[(&'a NumeroCompte, Montant)],
    recette: bool,
) -> Vec<(&'a NumeroCompte, Rubrique, u8, Montant)> {
    let (etat, ligne_autre, colonne_autre) = if recette {
        ("RECETTE", 3, 2)
    } else {
        ("DEPENSE", 10, 9)
    };
    let place = |n: &str| {
        // Une colonne de l'autre sens ne reçoit pas le compte.
        let colonne = table
            .placer("NOTE 4", n, Montant::ZERO)
            .filter(|c| (*c <= 2) == recette);
        if table.prend("HORS RESULTAT", n) {
            // Le matériel payé a sa colonne imprimée.
            let colonne = colonne.filter(|c| *c == 3);
            (Rubrique::Hors, colonne.unwrap_or(HORS_RESULTAT_NOTE_4))
        } else {
            let ligne = table.placer(etat, n, Montant::ZERO);
            (
                Rubrique::Ligne(ligne.unwrap_or(ligne_autre)),
                colonne.unwrap_or(colonne_autre),
            )
        }
    };
    let tva = |n: &NumeroCompte| table.prend("TVA", n.as_str());
    let autres: Vec<(Rubrique, u8)> = contreparties
        .iter()
        .filter(|c| !tva(c.0))
        .map(|c| place(c.0.as_str()))
        .collect();
    let suivie = match autres.first() {
        Some(p) if autres.iter().all(|a| a == p) => *p,
        Some(_) if autres.iter().all(|a| a.0 == Rubrique::Hors) => {
            (Rubrique::Hors, HORS_RESULTAT_NOTE_4)
        }
        _ => (Rubrique::Ligne(ligne_autre), colonne_autre),
    };
    contreparties
        .iter()
        .map(|&(n, montant)| {
            let (rubrique, colonne) = if tva(n) { suivie } else { place(n.as_str()) };
            (n, rubrique, colonne, montant)
        })
        .collect()
}

/// Colonnes de la note 4 pour une écriture : sa ventilation saisie si elle
/// vaut, sinon ses contreparties.
fn colonnes_note_4(
    table: &Table,
    e: &EcritureValidee,
    m: &Mouvement<'_>,
    ventilations: &Ventilations,
) -> Result<Vec<(u8, Montant)>, ErreurEtat> {
    let note_4 = |n: &str| table.placer("NOTE 4", n, Montant::ZERO);
    if let Dit::Parts(parts) = dit(table, e, m.total, ventilations)? {
        // Les achats se partagent entre deux colonnes : celle des comptes.
        let achats: BTreeSet<u8> = e
            .lignes()
            .iter()
            .filter_map(|l| note_4(l.compte.as_str()))
            .filter(|c| matches!(c, 4 | 5))
            .collect();
        // Les comptes de l'écriture priment ; sinon le champ choisi.
        let achats = match achats.first() {
            Some(5) if achats.len() == 1 => 5,
            _ => 4,
        };
        let recette = (m.total > Montant::ZERO) != correction(e);
        return parts
            .into_iter()
            .map(|(rubrique, montant)| {
                Ok(match rubrique {
                    Rubrique::Hors if recette => (HORS_RESULTAT_NOTE_4, montant),
                    Rubrique::Hors => (HORS_RESULTAT_NOTE_4, montant.oppose()?),
                    Rubrique::Ligne(2) => (1, montant),
                    Rubrique::Ligne(3) => (2, montant),
                    Rubrique::Ligne(5) => (achats, montant),
                    Rubrique::Matieres => (5, montant),
                    Rubrique::Ligne(l @ 6..=8) => (l, montant),
                    Rubrique::Ligne(_) => (9, montant),
                })
            })
            .collect();
    }
    let Some(contreparties) = &m.contreparties else {
        return Ok(Vec::new());
    };
    let recette = cote_recette(table, e);
    places(table, contreparties, recette)
        .into_iter()
        .map(|(_, _, colonne, montant)| {
            let montant = if recette { montant } else { montant.oppose()? };
            Ok((colonne, montant))
        })
        .collect()
}

fn flux(
    table: &Table,
    ecritures: &[EcritureValidee],
    ventilations: &Ventilations,
) -> Result<Flux, ErreurEtat> {
    let mut f = Flux::default();
    for e in ecritures {
        if e.donnees().journal.as_str() == A_NOUVEAUX {
            continue;
        }
        let Some(m) = mouvement(table, e)? else {
            continue;
        };
        let cible = reference(e);
        if let Dit::Parts(parts) = dit(table, e, m.total, ventilations)? {
            for (rubrique, montant) in parts {
                let n = match rubrique {
                    Rubrique::Ligne(n) => n,
                    Rubrique::Matieres => 5,
                    Rubrique::Hors => {
                        f.hors_saisi = f.hors_saisi.plus(montant)?;
                        continue;
                    }
                };
                let case = f.saisies.entry(n).or_default();
                *case = case.plus(montant)?;
            }
            continue;
        }
        let Some(contreparties) = m.contreparties else {
            f.a_ventiler.push(AVentiler {
                ecriture: cible,
                mouvement: m.total,
            });
            continue;
        };
        let recette = cote_recette(table, e);
        let places = places(table, &contreparties, recette);
        let mut a_preciser = false;
        for (compte, rubrique, _, montant) in places {
            // Les comptes ne désignent jamais `Matieres` : c'est un champ saisi.
            let ligne = match rubrique {
                Rubrique::Hors => None,
                Rubrique::Ligne(ligne) => Some(ligne),
                Rubrique::Matieres => Some(5),
            };
            match ligne {
                None => ajouter(&mut f.hors, compte, montant)?,
                Some(ligne) => {
                    a_preciser |= table.prend("A PRECISER", compte.as_str());
                    let montant = if recette { montant } else { montant.oppose()? };
                    ajouter(f.rubriques.entry(ligne).or_default(), compte, montant)?;
                }
            }
        }
        if a_preciser {
            f.a_preciser.push(cible);
        }
    }
    Ok(f)
}

/// Lignes d'un côté du bilan : le montant et ses comptes, dans le signe du côté.
fn cote(
    table: &Table,
    etat: &str,
    soldes: &Soldes,
) -> Result<BTreeMap<u8, Vec<(NumeroCompte, Montant)>>, ErreurEtat> {
    let mut lignes: BTreeMap<u8, Vec<_>> = BTreeMap::new();
    for (compte, solde) in soldes.iter().filter(|(_, s)| **s != Montant::ZERO) {
        if let Some(n) = table.placer(etat, compte.as_str(), *solde) {
            let montant = if etat == PASSIF {
                solde.oppose()?
            } else {
                *solde
            };
            lignes.entry(n).or_default().push((compte.clone(), montant));
        }
    }
    Ok(lignes)
}

fn total(comptes: &[(NumeroCompte, Montant)]) -> Result<Montant, ErreurEtat> {
    Ok(Montant::somme(comptes.iter().map(|c| c.1))?)
}

fn bilan(
    table: &Table,
    etat: &str,
    n: &Soldes,
    n1: Option<&Soldes>,
) -> Result<Vec<LigneSmt>, ErreurEtat> {
    let mut courant = cote(table, etat, n)?;
    let precedent = n1.map(|s| cote(table, etat, s)).transpose()?;
    let mut sortie = modele(etat)?;
    // La ligne « Total » est rendue à part.
    sortie.retain(|l| !l.libelle.starts_with("Total"));
    for l in &mut sortie {
        if etat == PASSIF && l.ordre == 3 {
            l.montant = Err(Motif::ResultatNonElucide);
            l.precedent = Err(Motif::ResultatNonElucide);
            continue;
        }
        l.comptes = courant.remove(&l.ordre).unwrap_or_default();
        l.montant = Ok(total(&l.comptes)?);
        if let Some(p) = &precedent {
            l.precedent = Ok(total(p.get(&l.ordre).map_or(&[], Vec::as_slice))?);
        }
    }
    Ok(sortie)
}

/// Solde des comptes d'une variation (lignes 13 à 15), en montant positif.
fn encours(table: &Table, ligne: u8, soldes: &Soldes) -> Result<Montant, ErreurEtat> {
    let mut somme = Montant::ZERO;
    for (compte, solde) in soldes {
        if table.placer("VARIATION", compte.as_str(), *solde) == Some(ligne) {
            somme = somme.plus(*solde)?;
        }
    }
    Ok(if ligne == 15 { somme.oppose()? } else { somme })
}

type Colonne = (Case, Vec<(NumeroCompte, Montant)>);

/// Les écritures sans aucune ligne que `touche` retient : de quoi écarter les
/// écritures de solde passées par l'utilisateur.
fn sans(
    ecritures: &[EcritureValidee],
    touche: fn(&str) -> bool,
) -> impl Iterator<Item = &EcritureValidee> {
    ecritures
        .iter()
        .filter(move |e| !e.lignes().iter().any(|l| touche(l.compte.as_str())))
}

/// Colonne d'un exercice du compte de résultat, par ligne.
fn colonne(
    table: &Table,
    f: &Flux,
    ecritures: &[EcritureValidee],
    n: &Soldes,
    n1: Option<&Soldes>,
) -> Result<BTreeMap<u8, Colonne>, ErreurEtat> {
    let mut c = BTreeMap::new();
    let bloque =
        (!f.a_ventiler.is_empty()).then_some(Motif::EcrituresAVentiler(f.a_ventiler.len()));
    let mut totaux = [Montant::ZERO; 2];
    for ligne in [2, 3, 5, 6, 7, 8, 9, 10] {
        let comptes: Vec<_> = f
            .rubriques
            .get(&ligne)
            .into_iter()
            .flatten()
            .map(|(n, m)| (n.clone(), *m))
            .collect();
        let montant = total(&comptes)?.plus(f.saisies.get(&ligne).copied().unwrap_or_default())?;
        let t = usize::from(ligne > 4);
        totaux[t] = totaux[t].plus(montant)?;
        c.insert(ligne, (bloque.map_or(Ok(montant), Err), comptes));
    }
    let [a, b] = totaux;
    for (ligne, montant) in [(4, a), (11, b), (12, a.moins(b)?)] {
        c.insert(ligne, (bloque.map_or(Ok(montant), Err), Vec::new()));
    }
    for ligne in [13, 14, 15] {
        let montant = match n1 {
            Some(n1) => Ok(encours(table, ligne, n)?.moins(encours(table, ligne, n1)?)?),
            None => Err(Motif::SansExercicePrecedent),
        };
        c.insert(ligne, (montant, Vec::new()));
    }
    // Une dotation soldée au 13 reste une dotation de l'exercice.
    let mut dotees = Soldes::new();
    for l in sans(ecritures, |n| n.starts_with("13")).flat_map(EcritureValidee::lignes) {
        ajouter(&mut dotees, &l.compte, signe(l.sens, l.montant)?)?;
    }
    let dotations: Vec<_> = dotees
        .iter()
        .filter(|(compte, s)| **s != Montant::ZERO && table.prend(RESULTAT, compte.as_str()))
        .map(|(compte, s)| (compte.clone(), *s))
        .collect();
    c.insert(16, (Ok(total(&dotations)?), dotations));
    c.insert(17, (Err(Motif::ResultatNonElucide), Vec::new()));
    Ok(c)
}

/// Les états de l'exercice dont `n` donne toutes les écritures validées,
/// à-nouveaux compris ; `n1` et `n2` celles des deux exercices précédents.
pub fn calculer(
    n: &[EcritureValidee],
    n1: Option<&[EcritureValidee]>,
    n2: Option<&[EcritureValidee]>,
    ventilations: &Ventilations,
) -> Result<Smt, ErreurEtat> {
    let table = Table::lire()?;
    let s = soldes(n)?;
    let s1 = n1.map(soldes).transpose()?;
    let s2 = n2.map(soldes).transpose()?;

    let actif = bilan(&table, ACTIF, &s, s1.as_ref())?;
    let somme = |colonne: fn(&LigneSmt) -> &Case| -> Result<Option<Montant>, ErreurEtat> {
        let montants: Vec<Montant> = actif.iter().filter_map(|l| colonne(l).ok()).collect();
        Ok(if montants.len() == actif.len() {
            Some(Montant::somme(montants)?)
        } else {
            None
        })
    };
    let total_actif = somme(|l| &l.montant)?
        .map(|t| Ok::<_, ErreurEtat>((t, somme(|l| &l.precedent)?)))
        .transpose()?;
    let passif = bilan(&table, PASSIF, &s, s1.as_ref())?;

    let mut courant = flux(&table, n, ventilations)?;
    let mut c = colonne(&table, &courant, n, &s, s1.as_ref())?;
    let p = match (n1, &s1) {
        (Some(n1), Some(s1)) => {
            let avant = flux(&table, n1, ventilations)?;
            let colonne = colonne(&table, &avant, n1, s1, s2.as_ref())?;
            courant.a_ventiler.extend(avant.a_ventiler);
            Some(colonne)
        }
        _ => None,
    };
    let mut resultat = modele(RESULTAT)?;
    for l in &mut resultat {
        if let Some((montant, comptes)) = c.remove(&l.ordre) {
            l.montant = montant;
            l.comptes = comptes;
        }
        if let Some((montant, _)) = p.as_ref().and_then(|p| p.get(&l.ordre)) {
            l.precedent = *montant;
        }
        if l.ordre == 17 {
            l.precedent = Err(Motif::ResultatNonElucide);
        }
    }

    let mut anomalies = Vec::new();
    let mut resultat_anterieur = Montant::ZERO;
    let comptes: BTreeSet<&NumeroCompte> =
        s.keys().chain(s1.iter().flat_map(|s| s.keys())).collect();
    for compte in comptes {
        let solde = s.get(compte).copied().unwrap_or_default();
        let avant = s1
            .as_ref()
            .and_then(|s| s.get(compte))
            .copied()
            .unwrap_or_default();
        // La classe 9 est hors états.
        let sans_ligne = |m: Montant| {
            m != Montant::ZERO
                && table.placer(ACTIF, compte.as_str(), m).is_none()
                && table.placer(PASSIF, compte.as_str(), m).is_none()
        };
        if !compte.as_str().starts_with('9') && (sans_ligne(solde) || sans_ligne(avant)) {
            anomalies.push(Anomalie {
                compte: compte.clone(),
                solde,
                solde_precedent: avant,
                raison: Raison::SansPoste,
            });
        }
    }

    // Sans les écritures qui soldent les classes 6 à 8 : elles portent le
    // résultat de l'exercice.
    let soldes_de_gestion = |n: &str| n.starts_with(['6', '7', '8']);
    for l in sans(n, soldes_de_gestion).flat_map(EcritureValidee::lignes) {
        if l.compte.as_str().starts_with("13") {
            resultat_anterieur = resultat_anterieur.plus(signe(l.sens, l.montant)?)?;
        }
    }

    let mentions = lignes(include_str!("../../plan/donnees/notes/smt.csv"))?
        .iter()
        .filter(|l| l.get(0) == Some(ACTIF))
        .filter_map(|l| l.get(3))
        .filter(|libelle| libelle.starts_with("(1)"))
        .map(String::from)
        .collect::<Vec<_>>();
    let mut mentions = mentions;
    if n.iter()
        .chain(n1.into_iter().flatten())
        .flat_map(EcritureValidee::lignes)
        .any(|l| table.prend("TVA", l.compte.as_str()))
    {
        mentions.push("Recettes et dépenses montrées toutes taxes comprises.".into());
    }

    Ok(Smt {
        mentions,
        actif,
        total_actif,
        passif,
        total_passif: Some(Motif::ResultatNonElucide),
        resultat,
        anomalies,
        resultat_anterieur,
        hors_resultat: courant.hors.into_iter().collect(),
        hors_resultat_saisi: courant.hors_saisi,
        a_preciser: courant.a_preciser,
        a_ventiler: courant.a_ventiler,
    })
}

/// Colonne ajoutée à la note 4 (le NB de la p. 1086 permet des rajouts, « compte
/// exploitant » notamment) : emprunts, exploitant, immobilisations hors
/// matériel et mobilier, absents du compte de résultat.
pub const HORS_RESULTAT_NOTE_4: u8 = 10;

/// Colonnes de ventilation de la note 4, dans l'ordre imprimé (p. 1086) :
/// 1 ventes, 2 autres recettes, 3 matériel et mobilier, 4 achats de
/// marchandises, 5 matières et fournitures, 6 loyers, 7 salaires, 8 impôts et
/// taxes, 9 autres dépenses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneJournal {
    /// Date d'enregistrement : elle fixe le mois, comme dans les livres
    /// (article 22).
    pub date: NaiveDate,
    pub date_valeur: NaiveDate,
    pub ecriture: RefEcriture,
    pub libelle: String,
    pub recette: Montant,
    pub depense: Montant,
    pub solde: Montant,
    /// (colonne, montant) de ce journal.
    pub ventilation: Vec<(u8, Montant)>,
    pub etat: EtatVentilation,
}

/// Pourquoi les colonnes d'une ligne du journal sont, ou non, remplies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum EtatVentilation {
    /// Les colonnes disent tout (rien pour un virement).
    #[default]
    Donnee,
    AVentiler,
    /// La ventilation de l'écriture est au journal de ce compte.
    Ailleurs(NumeroCompte),
    /// Plusieurs comptes de trésorerie et aucun partage sûr entre leurs journaux.
    NonRepartie,
}

/// Part d'une écriture qui revient au journal de `compte`, sans rien inventer
/// (choix du logiciel) : un seul compte mouvementé dans le sens du total prend
/// tout ; plusieurs dans le même sens et une seule colonne, chacun son montant ;
/// total nul avec une entrée et une sortie de même montant que les colonnes, les
/// recettes à l'une et les dépenses à l'autre.
fn part_du_compte(
    table: &Table,
    e: &EcritureValidee,
    compte: &NumeroCompte,
    total: Montant,
    colonnes: BTreeMap<u8, Montant>,
) -> Result<(BTreeMap<u8, Montant>, EtatVentilation), ErreurEtat> {
    let mut nets = Soldes::new();
    for l in e.lignes().iter().filter(|l| table.tresorerie(&l.compte)) {
        ajouter(&mut nets, &l.compte, signe(l.sens, l.montant)?)?;
    }
    if nets.len() < 2 {
        return Ok((colonnes, EtatVentilation::Donnee));
    }
    let comptes = |positifs: bool| -> Vec<(&NumeroCompte, Montant)> {
        nets.iter()
            .filter(|(_, m)| **m != Montant::ZERO && (m.unites() > 0) == positifs)
            .map(|(c, m)| (c, *m))
            .collect()
    };
    let non_repartie = || Ok((BTreeMap::new(), EtatVentilation::NonRepartie));
    if total != Montant::ZERO {
        let meme = comptes(total.unites() > 0);
        let autres = comptes(total.unites() < 0);
        if let [(seul, _)] = meme.as_slice() {
            return Ok(if *seul == compte {
                (colonnes, EtatVentilation::Donnee)
            } else {
                (BTreeMap::new(), EtatVentilation::Ailleurs((*seul).clone()))
            });
        }
        if autres.is_empty()
            && colonnes.len() == 1
            && let Some((&colonne, &m)) = colonnes.first_key_value()
            && m.unites().unsigned_abs() == total.unites().unsigned_abs()
        {
            let net = nets.get(compte).copied().unwrap_or_default().unites();
            let part = Montant::new(m.unites().signum() * net.abs());
            return Ok((BTreeMap::from([(colonne, part)]), EtatVentilation::Donnee));
        }
        return non_repartie();
    }
    let (entrants, sortants) = (comptes(true), comptes(false));
    let ([(entrant, entree)], [(sortant, sortie)]) = (entrants.as_slice(), sortants.as_slice())
    else {
        return non_repartie();
    };
    // Colonnes 1 et 2 : les recettes ; la colonne hors résultat, selon son signe.
    let recette = |c: u8, m: Montant| c <= 2 || (c == HORS_RESULTAT_NOTE_4 && m.unites() > 0);
    let (recettes, depenses): (BTreeMap<_, _>, BTreeMap<_, _>) =
        colonnes.into_iter().partition(|&(c, m)| recette(c, m));
    let somme = |v: &BTreeMap<u8, Montant>| {
        v.values()
            .map(|m| m.unites().unsigned_abs())
            .fold(0, u64::saturating_add)
    };
    if somme(&recettes) != entree.unites().unsigned_abs()
        || somme(&depenses) != sortie.unites().unsigned_abs()
    {
        return non_repartie();
    }
    Ok(if *entrant == compte {
        (recettes, EtatVentilation::Donnee)
    } else if *sortant == compte {
        (depenses, EtatVentilation::Donnee)
    } else {
        non_repartie()?
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalSmt {
    pub report: Montant,
    pub lignes: Vec<LigneJournal>,
    pub solde_a_reporter: Montant,
}

fn d_ouverture(e: &EcritureValidee) -> bool {
    e.donnees().journal.as_str() == A_NOUVEAUX
}

/// Journal de trésorerie d'un compte (« un journal par banque et un journal
/// pour la caisse ») pour le mois de `mois`. `ecritures` : toutes celles de
/// l'exercice, à-nouveaux compris.
pub fn journal_tresorerie(
    ecritures: &[EcritureValidee],
    compte: &NumeroCompte,
    mois: NaiveDate,
    ventilations: &Ventilations,
) -> Result<JournalSmt, ErreurEtat> {
    let table = Table::lire()?;
    let du_mois = (mois.year(), mois.month());
    let mut triees: Vec<&EcritureValidee> = ecritures.iter().collect();
    triees.sort_by_key(|e| {
        let d = e.donnees();
        (d.date_enregistrement, d.date_valeur, e.rang())
    });
    let mut j = JournalSmt::default();
    let mut choisies = Vec::new();
    for e in triees {
        let d = e.donnees();
        let mut net = Montant::ZERO;
        let (mut recette, mut depense) = (Montant::ZERO, Montant::ZERO);
        for l in e.lignes().iter().filter(|l| l.compte == *compte) {
            net = net.plus(signe(l.sens, l.montant)?)?;
            match l.sens {
                Sens::Debit => recette = recette.plus(l.montant)?,
                Sens::Credit => depense = depense.plus(l.montant)?,
            }
        }
        if recette == Montant::ZERO && depense == Montant::ZERO {
            continue;
        }
        let ouverture = d.journal.as_str() == A_NOUVEAUX;
        // Un report rattrapé reste l'ouverture, à sa date de valeur.
        let date = if ouverture {
            d.date_valeur
        } else {
            d.date_enregistrement
        };
        let le = (date.year(), date.month());
        if le < du_mois || (ouverture && le == du_mois) {
            j.report = j.report.plus(net)?;
        } else if le == du_mois {
            choisies.push((e, recette, depense, net));
        }
    }
    let mut solde = j.report;
    for (e, recette, depense, net) in choisies {
        solde = solde.plus(net)?;
        let mut ventilation: BTreeMap<u8, Montant> = BTreeMap::new();
        let mut etat = EtatVentilation::Donnee;
        if d_ouverture(e) {
        } else if let Some(m) = mouvement(&table, e)? {
            for (colonne, montant) in colonnes_note_4(&table, e, &m, ventilations)? {
                let case = ventilation.entry(colonne).or_default();
                *case = case.plus(montant)?;
            }
            if ventilation.is_empty() {
                etat = EtatVentilation::AVentiler;
            } else {
                (ventilation, etat) = part_du_compte(&table, e, compte, m.total, ventilation)?;
            }
        }
        j.lignes.push(LigneJournal {
            date: e.donnees().date_enregistrement,
            date_valeur: e.donnees().date_valeur,
            ecriture: reference(e),
            libelle: e.donnees().libelle.clone(),
            recette,
            depense,
            solde,
            ventilation: ventilation.into_iter().collect(),
            etat,
        });
    }
    j.solde_a_reporter = solde;
    Ok(j)
}

/// Une note annexe ou un journal de suivi du modèle (p. 1083 à 1088).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSmt {
    pub titre: String,
    pub page_pdf: u16,
    /// Chaque tableau du modèle : ses colonnes imprimées.
    pub colonnes: Vec<Vec<String>>,
    /// Les lignes imprimées sans montant : titres et nota. Les lignes des
    /// tableaux sont à saisir.
    pub textes: Vec<String>,
    /// Les totaux que les comptes donnent.
    pub lignes: Vec<LigneSmt>,
    /// Ce qu'il faut dire sous les totaux.
    pub mention: Option<String>,
}

/// Les notes et journaux de suivi. Totaux remplis : le stock final et initial
/// (note 2), les créances et les dettes au 31 décembre (`montant`) et au 1er
/// janvier (`precedent`) de la note 3. Ces derniers sont les soldes entiers : la
/// comptabilité ne dit pas ce qui est échu.
pub fn notes(
    n: &[EcritureValidee],
    n1: Option<&[EcritureValidee]>,
) -> Result<Vec<NoteSmt>, ErreurEtat> {
    let table = Table::lire()?;
    let s = soldes(n)?;
    let s1 = n1.map(soldes).transpose()?;
    let avant = |ligne| -> Result<Case, ErreurEtat> {
        Ok(match &s1 {
            Some(s1) => Ok(encours(&table, ligne, s1)?),
            None => Err(Motif::SansExercicePrecedent),
        })
    };
    let mut sortie: Vec<NoteSmt> = Vec::new();
    for l in lignes(include_str!("../../plan/donnees/notes/smt.csv"))? {
        let champ = |i| l.get(i).unwrap_or_default();
        let etat = champ(0);
        if !(etat.starts_with("NOTE") || etat.starts_with("JOURNAL")) {
            continue;
        }
        let page_pdf = champ(5).parse().unwrap_or(0);
        if sortie.last().is_none_or(|note| note.titre != etat) {
            sortie.push(NoteSmt {
                titre: etat.into(),
                page_pdf,
                colonnes: Vec::new(),
                textes: Vec::new(),
                lignes: Vec::new(),
                mention: None,
            });
        }
        let Some(note) = sortie.last_mut() else {
            continue;
        };
        if let Some(colonnes) = champ(3).strip_prefix("COLONNES : ") {
            note.colonnes
                .push(colonnes.split(" | ").map(String::from).collect());
            continue;
        }
        let ordre = champ(1).parse().unwrap_or(0);
        let numero = etat.split(' ').nth(1);
        let (montant, precedent) = match (numero, ordre) {
            (Some("2"), 3) => (Ok(encours(&table, 13, &s)?), Err(Motif::ASaisir)),
            (Some("2"), 4) => (avant(13)?, Err(Motif::ASaisir)),
            (Some("3"), 3) => (Ok(encours(&table, 14, &s)?), avant(14)?),
            (Some("3"), 5) => (Ok(encours(&table, 15, &s)?), avant(15)?),
            // Titre, nota ou ligne d'un tableau que le journal remplit.
            _ => {
                note.textes.push(champ(3).into());
                continue;
            }
        };
        if numero == Some("3") {
            note.mention = Some(
                "Soldes entiers des comptes : la comptabilité ne dit pas ce qui est échu.".into(),
            );
        }
        note.lignes.push(LigneSmt {
            ordre,
            note: champ(2).into(),
            libelle: champ(3).into(),
            page_pdf,
            montant,
            precedent,
            comptes: Vec::new(),
        });
    }
    Ok(sortie)
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn chaque_choix_vise_une_ligne_du_modele() {
        let table = Table::lire().unwrap();
        for c in &table.0 {
            if [ACTIF, PASSIF, RESULTAT].contains(&c.etat.as_str()) {
                let lignes = modele(&c.etat).unwrap();
                assert!(
                    lignes.iter().any(|l| l.ordre == c.ordre && l.page_pdf > 0),
                    "{} {}",
                    c.etat,
                    c.ordre
                );
            }
        }
    }
}
