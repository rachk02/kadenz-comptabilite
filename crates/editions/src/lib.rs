//! Livre-journal, grand-livre et balance (article 19) en PDF, Excel et CSV.
//!
//! Chaque livre est d'abord un tableau unique ([`Livre`]), rendu par les trois
//! formats. Rien n'est lu ici : ni base, ni horloge ; l'appelant donne les
//! écritures, les intitulés des comptes, le numéro et la date d'édition.

mod empreinte;
pub mod etats;
pub mod excel;
mod livres;
pub mod pagination;
pub mod pdf;
pub mod tableur;
pub mod texte;

use std::collections::BTreeMap;
use std::fmt;

use chrono::NaiveDate;
use compta_domaine::{Exercice, Monnaie, NumeroCompte};

pub use livres::{balance, grand_livre, livre_journal};

/// La même constante que l'écran À propos (décision 16).
#[allow(dead_code)]
mod produit {
    include!("../../app/src/produit.rs");
}
pub use produit::MENTION_COMPTABLE;

/// Ce que tout livre rappelle du dossier.
#[derive(Debug, Clone, Default)]
pub struct Dossier {
    pub raison_sociale: String,
    pub adresse: String,
    pub immatriculation: String,
    pub numero_fiscal: String,
}

/// Une édition demandée.
#[derive(Debug, Clone)]
pub struct Edition<'a> {
    pub numero: u64,
    pub date: NaiveDate,
    pub dossier: Dossier,
    pub exercice: &'a Exercice,
    pub debut: NaiveDate,
    pub fin: NaiveDate,
    pub monnaie: &'a Monnaie,
    /// Intitulés des comptes, subdivisions comprises ; absent : laissé vide.
    pub intitules: &'a BTreeMap<NumeroCompte, String>,
}

impl Edition<'_> {
    /// Définitive seulement si toutes les périodes mensuelles touchées sont
    /// closes.
    pub fn provisoire(&self) -> bool {
        self.provisoire_depuis(self.debut)
    }

    fn provisoire_depuis(&self, debut: NaiveDate) -> bool {
        self.exercice
            .periodes()
            .iter()
            .any(|p| !p.close && p.debut <= self.fin && p.fin >= debut)
    }

    fn etat(&self, debut: NaiveDate) -> &'static str {
        if self.provisoire_depuis(debut) {
            "Provisoire"
        } else {
            "Définitive"
        }
    }

    fn intitule(&self, compte: &NumeroCompte) -> &str {
        self.intitules.get(compte).map_or("", String::as_str)
    }

    fn controler(&self) -> Result<(), Erreur> {
        if self.debut > self.fin
            || !self.exercice.contient(self.debut)
            || !self.exercice.contient(self.fin)
        {
            return Err(Erreur::Periode);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Valeur {
    Vide,
    Texte(String),
    Date(NaiveDate),
    Montant(i128),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    Texte,
    Date,
    Montant,
    /// Signé : positif s'il est débiteur.
    Solde,
}

#[derive(Debug, Clone)]
pub struct Colonne {
    pub titre: &'static str,
    pub genre: Genre,
    /// Imprimée dans le PDF ; sinon dans Excel et CSV seulement.
    pub pdf: bool,
    /// Part de la place restante dans le PDF ; 0 : largeur du contenu.
    pub part: f32,
}

/// Total ou report : un libellé et des montants, par rang de colonne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Total {
    pub libelle: String,
    pub montants: Vec<(usize, i128)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Corps {
    /// Titre d'une écriture ou d'un compte, dans le PDF seulement : Excel et
    /// CSV portent ces valeurs dans les colonnes de chaque ligne.
    Titre(String),
    Detail(Vec<Valeur>),
    Total(Total),
}

#[derive(Debug, Clone)]
pub struct Rangee {
    pub corps: Corps,
    /// Cumuls avant cette ligne, imprimés si une page commence ici ; le libellé
    /// rappelle l'écriture ou le compte en cours.
    pub report: Option<Total>,
}

#[derive(Debug, Clone)]
pub struct Livre {
    pub titre: String,
    /// Début de la période imprimée : celui de l'édition, ou celui de
    /// l'exercice pour une balance, dont les cumuls partent de l'ouverture.
    pub debut: NaiveDate,
    pub paysage: bool,
    pub colonnes: Vec<Colonne>,
    pub rangees: Vec<Rangee>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Erreur {
    /// Période vide ou hors de l'exercice.
    Periode,
    /// Une écriture donnée n'est pas de l'exercice ou de la période.
    HorsPeriode(NaiveDate),
    Domaine(compta_domaine::Erreur),
    /// Caractères qu'aucune police embarquée ne dessine : le PDF est refusé.
    Caracteres(String),
    Fichier(String),
}

impl fmt::Display for Erreur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Erreur::Periode => f.write_str("La période choisie n'est pas dans l'exercice."),
            Erreur::HorsPeriode(d) => write!(
                f,
                "Une écriture du {} est hors de la période choisie.",
                date(*d)
            ),
            Erreur::Domaine(e) => e.fmt(f),
            Erreur::Caracteres(c) => write!(
                f,
                "Le PDF ne peut pas imprimer ces caractères : {c}. Remplacez-les, ou exportez \
                 en Excel ou CSV."
            ),
            Erreur::Fichier(e) => write!(f, "Le fichier n'a pas pu être produit : {e}."),
        }
    }
}

impl std::error::Error for Erreur {}

impl From<compta_domaine::Erreur> for Erreur {
    fn from(e: compta_domaine::Erreur) -> Self {
        Erreur::Domaine(e)
    }
}

pub(crate) fn date(d: NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}

/// Mentions de tête d'Excel et CSV, et contenu de l'empreinte.
pub(crate) fn mentions(livre: &Livre, e: &Edition) -> Vec<(&'static str, Valeur)> {
    let texte = |t: &str| Valeur::Texte(t.to_owned());
    vec![
        ("Dossier", texte(&e.dossier.raison_sociale)),
        ("Adresse", texte(&e.dossier.adresse)),
        ("Immatriculation", texte(&e.dossier.immatriculation)),
        ("Numéro fiscal", texte(&e.dossier.numero_fiscal)),
        ("Édition n°", Valeur::Texte(e.numero.to_string())),
        ("Date d'édition", Valeur::Date(e.date)),
        ("Exercice", Valeur::Texte(e.exercice.code().to_string())),
        ("Début d'exercice", Valeur::Date(e.exercice.debut())),
        ("Fin d'exercice", Valeur::Date(e.exercice.fin())),
        ("Période du", Valeur::Date(livre.debut)),
        ("Au", Valeur::Date(e.fin)),
        ("État", texte(e.etat(livre.debut))),
        ("Monnaie", texte(e.monnaie.symbole())),
    ]
}

pub use empreinte::empreinte;
