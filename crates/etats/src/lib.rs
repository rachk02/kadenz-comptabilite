//! Bilan, compte de résultat et flux de trésorerie du Système normal, calculés
//! des soldes et des tableaux de correspondance de `crates/plan/donnees/etats`.
//!
//! Entrée : les soldes (débit moins crédit) avant que les comptes de gestion
//! (classes 6 à 8) soient soldés dans le compte 13. La classe 9 est hors états.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use compta_domaine::livres::Balance;
use compta_domaine::{Montant, NumeroCompte};
// Les tables de `compta-plan` sont lues par `include_str!`.
use compta_plan as _;

mod bilan;
mod flux;
pub mod selection;
pub mod smt;

pub use bilan::Bilan;
pub use flux::{A_SAISIR, Exercices, Flux, LigneFlux, Saisies};

pub use selection::Selection;

/// Soldes signés : positifs s'ils sont débiteurs.
pub type Soldes = BTreeMap<NumeroCompte, Montant>;

/// Les soldes d'une balance.
pub fn soldes_de(balance: &Balance) -> Result<Soldes, ErreurEtat> {
    balance
        .0
        .iter()
        .map(|(n, c)| Ok((n.clone(), c.solde()?)))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErreurEtat {
    /// Table illisible : on refuse plutôt que d'oublier des comptes.
    Table(String),
    Calcul(compta_domaine::Erreur),
}

impl fmt::Display for ErreurEtat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErreurEtat::Table(t) => write!(f, "table des états illisible : {t}"),
            ErreurEtat::Calcul(e) => write!(f, "calcul impossible : {e:?}"),
        }
    }
}

impl std::error::Error for ErreurEtat {}

impl From<compta_domaine::Erreur> for ErreurEtat {
    fn from(e: compta_domaine::Erreur) -> Self {
        ErreurEtat::Calcul(e)
    }
}

/// Fiabilité d'une correspondance, de la plus sûre à la moins sûre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Statut {
    #[default]
    Lu,
    Deduit,
    Douteux,
}

/// Une ligne imprimée d'un modèle d'état.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Modele {
    pub reference: String,
    pub libelle: String,
    pub note: String,
    /// Signe tel qu'imprimé : affichage seulement, jamais utilisé au calcul.
    pub signe: String,
    pub formule: String,
    pub page_pdf: u16,
}

/// Un compte d'un poste, dans le signe du poste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composant {
    pub compte: NumeroCompte,
    pub montant: Montant,
    pub precedent: Montant,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Poste {
    pub modele: Modele,
    /// À l'actif du bilan : valeur brute. Ailleurs : égale à `montant`.
    pub brut: Montant,
    /// À l'actif du bilan : amortissements et dépréciations, à retrancher.
    pub deductions: Montant,
    /// Montant net de l'exercice.
    pub montant: Montant,
    /// Montant net de l'exercice précédent, absent sans ses soldes.
    pub precedent: Option<Montant>,
    pub composants: Vec<Composant>,
    pub statut: Statut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Raison {
    SansPoste,
    PlusieursPostes,
    /// Compte partagé (`p`) sans clé de répartition dans la source : compté au
    /// sous-total, pas dans un poste.
    NonReparti,
    /// Solde au 13 présent à côté de comptes de gestion : CJ les additionne,
    /// aucune affectation n'est supposée.
    ResultatNonAffecte,
    /// La source ne dit pas comment traiter ce compte dans le flux.
    ATrancher,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anomalie {
    pub compte: NumeroCompte,
    /// Soldes (débit moins crédit) de l'exercice et du précédent.
    pub solde: Montant,
    pub solde_precedent: Montant,
    pub raison: Raison,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Etat {
    pub postes: Vec<Poste>,
    pub anomalies: Vec<Anomalie>,
}

impl Etat {
    pub fn poste(&self, reference: &str) -> Option<&Poste> {
        self.postes.iter().find(|p| p.modele.reference == reference)
    }

    /// La correspondance la moins sûre employée.
    pub fn statut(&self) -> Statut {
        self.postes
            .iter()
            .map(|p| p.statut)
            .max()
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
struct Regle {
    etat: String,
    reference: String,
    comptes: Selection,
    amortissements: Selection,
    statut: Statut,
}

/// Modèles des états et correspondance postes et comptes.
#[derive(Debug, Clone)]
pub struct Tables {
    actif: Vec<Modele>,
    passif: Vec<Modele>,
    resultat: Vec<Modele>,
    flux: Vec<Modele>,
    regles: Vec<Regle>,
    /// Rattachements choisis par le logiciel, hors de la table officielle.
    choix: Vec<Regle>,
    /// Répartitions saisies des comptes partagés : exercice N, N-1, N-2.
    repartitions: [Repartition; 3],
    /// Réponses du dossier : compte au sens non tranché par la source, compté
    /// (`true`) ou non dans les variations d'exploitation.
    exploitation: BTreeMap<String, bool>,
}

/// Une répartition vaut si sa somme est le solde et si aucune part n'est de
/// signe contraire : une part négative fausserait un net.
pub fn repartition_valide(parts: &BTreeMap<String, Montant>, attendu: Montant) -> bool {
    Montant::somme(parts.values().copied()).ok() == Some(attendu)
        && parts
            .values()
            .all(|m| m.unites() == 0 || m.unites().signum() == attendu.unites().signum())
}

/// Par compte partagé, le montant de chaque poste, dans le signe de la colonne.
pub type Repartition = BTreeMap<String, BTreeMap<String, Montant>>;

fn lignes(texte: &str) -> Result<Vec<csv::StringRecord>, ErreurEtat> {
    csv::ReaderBuilder::new()
        .delimiter(b';')
        .from_reader(texte.as_bytes())
        .records()
        .collect::<Result<_, _>>()
        .map_err(|e| ErreurEtat::Table(e.to_string()))
}

fn modeles(texte: &str) -> Result<Vec<Modele>, ErreurEtat> {
    Ok(lignes(texte)?
        .iter()
        .map(|l| {
            let champ = |i| l.get(i).unwrap_or_default().to_string();
            Modele {
                reference: champ(1),
                libelle: champ(2),
                note: champ(3),
                signe: champ(4),
                formule: champ(5),
                page_pdf: champ(6).parse().unwrap_or(0),
            }
        })
        .collect())
}

impl Tables {
    /// Les tables de `compta-plan`.
    pub fn officielles() -> Result<Self, ErreurEtat> {
        Self::avec_correspondance(include_str!("../../plan/donnees/etats/correspondance.csv"))
    }

    /// Les tables officielles et, à part, les rattachements choisis par le
    /// logiciel (`etats/choix.csv`). La table officielle reste inchangée ; seuls
    /// les choix BH et DI passent avant elle à précision égale.
    pub fn avec_choix() -> Result<Self, ErreurEtat> {
        let mut tables = Self::officielles()?;
        let mut choisies =
            Self::avec_correspondance(include_str!("../../plan/donnees/etats/choix.csv"))?;
        tables.choix.append(&mut choisies.regles);
        Ok(tables)
    }

    /// Le poste que le numéro détaillé d'un compte partagé propose.
    pub fn poste_propose(&self, compte: &str) -> Option<&str> {
        match self.placer(&["bilan-actif", "bilan-passif"], compte, 1) {
            Place::Partage(postes, ..) => self.designe(compte, &postes),
            _ => None,
        }
    }

    /// Les comptes mouvementés placés par un choix du logiciel : (compte, poste).
    /// Les choix qui dépendent du sens du solde se lisent sur le bilan.
    pub fn places_par_choix<'a>(
        &self,
        soldes: impl Iterator<Item = &'a str>,
    ) -> Vec<(&'a str, &str)> {
        soldes
            .filter_map(|compte| {
                self.choix
                    .iter()
                    .find(|r| !r.comptes.selon_le_sens() && r.comptes.prend(compte, 1).is_some())
                    .map(|r| r.reference.as_str())
                    .or_else(|| self.poste_propose(compte))
                    .map(|r| (compte, r))
            })
            .collect()
    }

    /// Les postes entre lesquels un compte se répartit ; vide s'il ne se partage pas.
    pub fn postes_partages(&self, compte: &str) -> Vec<&str> {
        match self.placer(&["bilan-actif", "bilan-passif"], compte, 1) {
            Place::Partage(postes, ..) => postes.into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// `exercice` : 0 pour N, 1 pour N-1, 2 pour N-2. Une répartition dont la
    /// somme n'est pas le solde reste sans effet, et le compte signalé.
    pub fn repartir(&mut self, exercice: usize, repartition: Repartition) {
        if let Some(r) = self.repartitions.get_mut(exercice) {
            *r = repartition;
        }
    }

    /// Une réponse gardée sur un 4794 est sans effet : c'est une dette
    /// financière (scan p. 403).
    pub fn rattacher(&mut self, mut reponses: BTreeMap<String, bool>) {
        reponses.retain(|c, _| !c.starts_with("4794"));
        self.exploitation = reponses;
    }

    /// Les modèles de `compta-plan` avec une autre correspondance.
    pub fn avec_correspondance(texte: &str) -> Result<Self, ErreurEtat> {
        let mut tables = Tables {
            actif: modeles(include_str!("../../plan/donnees/etats/bilan-actif.csv"))?,
            passif: modeles(include_str!("../../plan/donnees/etats/bilan-passif.csv"))?,
            resultat: modeles(include_str!("../../plan/donnees/etats/resultat.csv"))?,
            flux: modeles(include_str!("../../plan/donnees/etats/flux.csv"))?,
            regles: Vec::new(),
            choix: Vec::new(),
            repartitions: Default::default(),
            exploitation: BTreeMap::new(),
        };
        tables.ajouter_correspondance(texte)?;
        Ok(tables)
    }

    /// Ajoute des lignes au format `etat;ref;comptes;amort_depreciations;statut;page_pdf`
    /// (avec leur en-tête), par exemple le passif. Une ligne remplace la règle
    /// de même état et de même référence.
    pub fn ajouter_correspondance(&mut self, texte: &str) -> Result<(), ErreurEtat> {
        for l in lignes(texte)? {
            let champ = |i| l.get(i).unwrap_or_default().trim();
            let refus = || ErreurEtat::Table(format!("{} {} : {l:?}", champ(0), champ(1)));
            let statut = match champ(4) {
                // Lu sur le scan, ou confirmé par une seconde source.
                "lu" | "confirme" => Statut::Lu,
                "deduit" => Statut::Deduit,
                "douteux" => Statut::Douteux,
                _ => return Err(refus()),
            };
            self.regles
                .retain(|r| r.etat != champ(0) || r.reference != champ(1));
            self.regles.push(Regle {
                etat: champ(0).into(),
                reference: champ(1).into(),
                comptes: Selection::lire(champ(2)).ok_or_else(refus)?,
                amortissements: Selection::lire(champ(3)).ok_or_else(refus)?,
                statut,
            });
        }
        Ok(())
    }
}

/// Colonne d'un poste qui reçoit un compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Colonne {
    Brut,
    Deduction,
}

#[derive(Debug, PartialEq, Eq)]
enum Place<'a> {
    Poste(&'a str, Colonne, Statut),
    /// Les postes qui se partagent le compte.
    Partage(BTreeSet<&'a str>, Colonne, Statut),
    Aucune,
    Plusieurs,
}

impl Tables {
    /// Le poste de l'immobilisation qu'un amortissement ou une dépréciation
    /// détaillé désigne (28181 : 2181), s'il est l'un de ceux du partage.
    fn designe<'a>(&'a self, compte: &str, postes: &BTreeSet<&'a str>) -> Option<&'a str> {
        let detail = compte.trim_end_matches('0');
        // Il faut un chiffre significatif après le compte partagé à 4 chiffres.
        if !(detail.starts_with("28") || detail.starts_with("29"))
            || detail
                .get(4..)
                .is_none_or(|d| d.is_empty() || d.starts_with('0'))
        {
            return None;
        }
        match self.placer(&["bilan-actif"], &format!("2{}", &detail[2..]), 1) {
            Place::Poste(r, Colonne::Brut, _) => postes.get(r).copied(),
            _ => None,
        }
    }

    /// Où va un compte d'après les règles des états `etats`.
    fn placer<'a>(&'a self, etats: &[&str], compte: &str, solde: i64) -> Place<'a> {
        let mut prises = Vec::new();
        for r in self.regles.iter().chain(&self.choix) {
            if !etats.contains(&r.etat.as_str()) {
                continue;
            }
            for (selection, colonne) in [
                (&r.comptes, Colonne::Brut),
                (&r.amortissements, Colonne::Deduction),
            ] {
                if let Some(p) = selection.prend(compte, solde) {
                    prises.push((p, r, colonne));
                }
            }
        }
        let Some(precision) = prises.iter().map(|(p, ..)| p.precision).max() else {
            return Place::Aucune;
        };
        prises.retain(|(p, ..)| p.precision == precision);
        // À précision égale, les choix BH et DI des tiers au solde inversé, et
        // eux seuls, l'emportent sur la table.
        let inverse = |r: &Regle| {
            self.choix.iter().any(|c| std::ptr::eq(c, r))
                && r.comptes.selon_le_sens()
                && matches!(
                    (r.etat.as_str(), r.reference.as_str()),
                    ("bilan-actif", "BH") | ("bilan-passif", "DI")
                )
        };
        if prises.iter().any(|(_, r, _)| inverse(r)) {
            prises.retain(|(_, r, _)| inverse(r));
        }
        let statut = prises
            .iter()
            .map(|(_, r, _)| r.statut)
            .max()
            .unwrap_or_default();
        let (_, regle, colonne) = prises[0];
        if prises.len() == 1 && !prises[0].0.partiel {
            Place::Poste(&regle.reference, colonne, statut)
        } else if prises.iter().all(|(p, _, c)| p.partiel && *c == colonne) {
            let postes = prises
                .iter()
                .map(|(_, r, _)| r.reference.as_str())
                .collect();
            Place::Partage(postes, colonne, statut)
        } else {
            Place::Plusieurs
        }
    }
}

/// Les comptes présents sur l'un des deux exercices : (compte, solde, précédent).
fn comptes<'a>(
    soldes: &'a Soldes,
    precedents: Option<&'a Soldes>,
) -> Vec<(&'a NumeroCompte, Montant, Montant)> {
    let numeros: BTreeSet<_> = soldes
        .keys()
        .chain(precedents.into_iter().flat_map(BTreeMap::keys))
        .collect();
    let de = |s: &Soldes, n: &NumeroCompte| s.get(n).copied().unwrap_or_default();
    numeros
        .into_iter()
        .map(|n| {
            (
                n,
                de(soldes, n),
                precedents.map_or(Montant::ZERO, |p| de(p, n)),
            )
        })
        .filter(|(_, a, b)| *a != Montant::ZERO || *b != Montant::ZERO)
        .collect()
}

/// Les comptes reçus par chaque poste pendant le calcul.
#[derive(Default)]
struct Contenu {
    bruts: BTreeMap<NumeroCompte, (Montant, Montant)>,
    deductions: BTreeMap<NumeroCompte, (Montant, Montant)>,
    statut: Statut,
}

impl Contenu {
    fn ajouter(
        &mut self,
        colonne: Colonne,
        compte: &NumeroCompte,
        montant: Montant,
        precedent: Montant,
    ) -> Result<(), ErreurEtat> {
        let cases = match colonne {
            Colonne::Brut => &mut self.bruts,
            Colonne::Deduction => &mut self.deductions,
        };
        let case = cases.entry(compte.clone()).or_default();
        *case = (case.0.plus(montant)?, case.1.plus(precedent)?);
        Ok(())
    }

    fn absorber(&mut self, autre: &Contenu) -> Result<(), ErreurEtat> {
        for (colonne, cases) in [
            (Colonne::Brut, &autre.bruts),
            (Colonne::Deduction, &autre.deductions),
        ] {
            for (compte, (m, p)) in cases {
                self.ajouter(colonne, compte, *m, *p)?;
            }
        }
        self.statut = self.statut.max(autre.statut);
        Ok(())
    }

    fn poste(self, modele: Modele, avec_precedent: bool) -> Result<Poste, ErreurEtat> {
        let brut = Montant::somme(self.bruts.values().map(|v| v.0))?;
        let deductions = Montant::somme(self.deductions.values().map(|v| v.0))?;
        let precedent = Montant::somme(self.bruts.values().map(|v| v.1))?
            .moins(Montant::somme(self.deductions.values().map(|v| v.1))?)?;
        let mut composants: Vec<Composant> = self
            .bruts
            .into_iter()
            .map(|(compte, (montant, precedent))| Composant {
                compte,
                montant,
                precedent,
            })
            .collect();
        for (compte, (m, p)) in self.deductions {
            composants.push(Composant {
                compte,
                montant: m.oppose()?,
                precedent: p.oppose()?,
            });
        }
        Ok(Poste {
            modele,
            brut,
            deductions,
            montant: brut.moins(deductions)?,
            precedent: avec_precedent.then_some(precedent),
            composants,
            statut: self.statut,
        })
    }
}

/// Références additionnées par une formule du modèle (`TA+RA+RB`).
fn termes(formule: &str) -> impl Iterator<Item = &str> {
    formule.split('+').map(str::trim).filter(|t| !t.is_empty())
}

impl Tables {
    /// Compte de résultat : chaque poste vaut crédit moins débit (les charges
    /// sortent négatives), les totaux sont les sommes des formules du modèle.
    pub fn compte_de_resultat(
        &self,
        soldes: &Soldes,
        precedents: Option<&Soldes>,
    ) -> Result<Etat, ErreurEtat> {
        let mut contenus: BTreeMap<&str, Contenu> = BTreeMap::new();
        for r in self.regles.iter().filter(|r| r.etat == "resultat") {
            contenus.entry(&r.reference).or_default().statut = r.statut;
        }
        let mut anomalies = Vec::new();
        for (compte, solde, avant) in comptes(soldes, precedents) {
            if !compte.as_str().starts_with(['6', '7', '8']) {
                continue;
            }
            let anomalie = |raison| Anomalie {
                compte: compte.clone(),
                solde,
                solde_precedent: avant,
                raison,
            };
            let sens = if solde == Montant::ZERO { avant } else { solde };
            match self.placer(&["resultat"], compte.as_str(), sens.unites()) {
                Place::Poste(reference, ..) => contenus.entry(reference).or_default().ajouter(
                    Colonne::Brut,
                    compte,
                    solde.oppose()?,
                    avant.oppose()?,
                )?,
                Place::Aucune => anomalies.push(anomalie(Raison::SansPoste)),
                Place::Partage(..) | Place::Plusieurs => {
                    anomalies.push(anomalie(Raison::PlusieursPostes))
                }
            }
        }
        let mut postes = Vec::new();
        for modele in &self.resultat {
            let reference = modele.reference.as_str();
            let mut contenu = contenus.remove(reference).unwrap_or_default();
            for terme in termes(&modele.formule) {
                let source: &Poste = postes
                    .iter()
                    .find(|p: &&Poste| p.modele.reference == terme)
                    .ok_or_else(|| ErreurEtat::Table(format!("{reference} : {terme} inconnu")))?;
                for c in &source.composants {
                    contenu.ajouter(Colonne::Brut, &c.compte, c.montant, c.precedent)?;
                }
                contenu.statut = contenu.statut.max(source.statut);
            }
            postes.push(contenu.poste(modele.clone(), precedents.is_some())?);
        }
        if let Some(reference) = contenus.keys().next() {
            return Err(ErreurEtat::Table(format!(
                "{reference} n'est pas dans le modèle du compte de résultat"
            )));
        }
        Ok(Etat { postes, anomalies })
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn seuls_les_choix_bh_et_di_passent_avant_la_table() {
        let mut tables = Tables::avec_choix().unwrap();
        tables.choix.push(Regle {
            etat: "bilan-actif".into(),
            reference: "BJ".into(),
            comptes: Selection::lire("Soldes débiteurs : 41 (sauf 419)").unwrap(),
            amortissements: Selection::default(),
            statut: Statut::Deduit,
        });
        let etats = ["bilan-actif", "bilan-passif"];
        assert_eq!(tables.placer(&etats, "4111", 1), Place::Plusieurs);
        assert_eq!(
            tables.placer(&etats, "4111", -1),
            Place::Poste("DI", Colonne::Brut, Statut::Deduit)
        );
    }

    /// REPONSES.md : changer le signe imprimé de TE, TF, TG ne change rien.
    #[test]
    fn le_signe_imprime_n_entre_pas_dans_le_calcul() {
        let soldes: Soldes = [("72", -20), ("73", 30), ("718", -10)]
            .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(m)))
            .into();
        let tables = Tables::officielles().unwrap();
        let mut autres = tables.clone();
        for m in &mut autres.resultat {
            if ["TE", "TF", "TG"].contains(&m.reference.as_str()) {
                m.signe = "-".into();
            }
        }
        let xi = |t: &Tables| {
            let etat = t.compte_de_resultat(&soldes, None).unwrap();
            etat.poste("XI").unwrap().montant
        };
        assert_eq!(xi(&tables), Montant::ZERO);
        assert_eq!(xi(&tables), xi(&autres));
    }
}
