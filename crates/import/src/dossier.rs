//! Confronte un fichier lu à un dossier : aperçu sans rien écrire, puis import.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use compta_domaine::{
    Brouillard, CodeJournal, EcritureValidee, Ligne, Montant, NumeroCompte, Sens,
};
use compta_stockage::{Dossier, Suivi, Utilisateur, empreinte_fichier};

use crate::lecture::{PieceCsv, lire};
use crate::{ErreurImport, Refus};

/// Ce que l'utilisateur fait correspondre. Sans entrée, un code de journal est
/// gardé tel quel, et un compte sans compte tiers aussi s'il est imputable dans
/// le dossier. Aucune subdivision n'est choisie d'office.
#[derive(Debug, Clone, Default)]
pub struct Correspondances {
    /// Code de journal du fichier vers journal du dossier.
    pub journaux: BTreeMap<String, CodeJournal>,
    /// (compte, compte tiers) du fichier vers compte du dossier ; compte tiers
    /// vide dans les exports actuels de Kadenz.
    pub comptes: BTreeMap<(String, String), NumeroCompte>,
}

#[derive(Debug, Clone)]
pub struct PieceApercue {
    pub piece: PieceCsv,
    /// Écriture à valider ; absente tant qu'un compte ou un journal manque.
    pub saisie: Option<Brouillard>,
    /// Diffère de la date de la pièce si sa période est close (article 22).
    pub date_enregistrement: Option<NaiveDate>,
    pub deja_presente: bool,
    /// Une même ligne (compte, tiers, montants) revient dans la pièce : soit
    /// deux règlements identiques le même jour, soit une pièce en double dans
    /// le fichier. À montrer avant d'importer ; n'empêche rien.
    pub lignes_repetees: bool,
}

#[derive(Debug, Clone)]
pub struct Apercu {
    pub pieces: Vec<PieceApercue>,
    pub comptes_sans_correspondance: BTreeSet<(String, String)>,
    pub journaux_absents: BTreeSet<String>,
    /// Date d'un import antérieur du même fichier.
    pub deja_importe: Option<String>,
    /// Pièces refusées par les règles comptables.
    pub refus: Vec<Refus>,
    pub total_debit: Montant,
    pub total_credit: Montant,
    /// Le nom du fichier porte « -provisoire » : la période n'était pas close
    /// dans Kadenz.
    pub provisoire: bool,
}

impl Apercu {
    pub fn importable(&self) -> bool {
        self.deja_importe.is_none()
            && self.refus.is_empty()
            && self
                .pieces
                .iter()
                .all(|p| p.saisie.is_some() && !p.deja_presente)
    }

    /// Ce qui empêche d'importer, ligne par ligne.
    pub fn empechements(&self) -> Vec<Refus> {
        let mut refus = Vec::new();
        let global = |modele, valeurs: &[&dyn std::fmt::Display]| Refus {
            ligne: None,
            message: compta_domaine::message::MessageCompose::new(modele, valeurs),
        };
        if let Some(le) = &self.deja_importe {
            refus.push(global("Ce fichier a déjà été importé le {}.", &[le]));
        }
        for (compte, tiers) in &self.comptes_sans_correspondance {
            refus.push(global(
                "Compte à faire correspondre : « {} », tiers « {} ».",
                &[compte, tiers],
            ));
        }
        for journal in &self.journaux_absents {
            refus.push(global("Le journal {} n'existe pas.", &[journal]));
        }
        refus.extend(self.refus.iter().cloned());
        for p in self.pieces.iter().filter(|p| p.deja_presente) {
            refus.push(Refus::a_la_ligne(
                p.piece.lignes[0].ligne,
                "La pièce {} est déjà enregistrée dans le journal {}.",
                &[&p.piece.piece, &p.piece.journal],
            ));
        }
        refus
    }
}

/// Lit le fichier et montre ce que l'import écrirait, sans rien écrire.
pub fn apercu(
    dossier: &Dossier,
    acteur: &Utilisateur,
    nom: &str,
    octets: &[u8],
    correspondances: &Correspondances,
) -> Result<Apercu, ErreurImport> {
    let lues = lire(octets)?;
    let journaux: BTreeSet<CodeJournal> = dossier
        .journaux(acteur)?
        .into_iter()
        .map(|j| j.code)
        .collect();
    let imputables: BTreeSet<NumeroCompte> = dossier
        .comptes(acteur)?
        .into_iter()
        .filter(|c| c.detail && !c.ferme)
        .map(|c| c.numero)
        .collect();
    let calendrier = dossier.calendrier(acteur)?;
    let empreinte = empreinte_fichier(octets);

    let mut apercu = Apercu {
        pieces: Vec::with_capacity(lues.len()),
        comptes_sans_correspondance: BTreeSet::new(),
        journaux_absents: BTreeSet::new(),
        deja_importe: None,
        refus: Vec::new(),
        total_debit: Montant::ZERO,
        total_credit: Montant::ZERO,
        provisoire: nom.to_lowercase().ends_with("-provisoire.csv"),
    };
    for piece in lues {
        let premiere = piece.lignes[0].ligne;
        let journal = correspondances
            .journaux
            .get(&piece.journal)
            .cloned()
            .or_else(|| CodeJournal::nouveau(&piece.journal).ok())
            .filter(|j| journaux.contains(j));
        if journal.is_none() {
            apercu.journaux_absents.insert(piece.journal.clone());
        }
        let mut lignes = Vec::with_capacity(piece.lignes.len());
        for l in &piece.lignes {
            let cle = (l.compte.clone(), l.compte_tiers.clone());
            let compte = match correspondances.comptes.get(&cle) {
                Some(c) => Some(c.clone()),
                None if l.compte_tiers.is_empty() => NumeroCompte::nouveau(&l.compte).ok(),
                None => None,
            }
            .filter(|c| imputables.contains(c));
            let (sens, montant) = if l.debit == Montant::ZERO {
                (Sens::Credit, l.credit)
            } else {
                (Sens::Debit, l.debit)
            };
            match compte {
                Some(compte) => lignes.push(Ligne::new(compte, sens, montant)),
                None => {
                    apercu.comptes_sans_correspondance.insert(cle);
                }
            }
            let total = match sens {
                Sens::Debit => &mut apercu.total_debit,
                Sens::Credit => &mut apercu.total_credit,
            };
            *total = total
                .plus(montant)
                .map_err(|_| Refus::a_la_ligne(l.ligne, "Montants trop grands.", &[]))?;
        }
        let saisie = journal
            .filter(|_| lignes.len() == piece.lignes.len())
            .map(|journal| Brouillard {
                journal: journal.to_string(),
                date_valeur: Some(piece.date),
                reference_piece: piece.piece.clone(),
                libelle: piece.libelle.clone(),
                // Le lien à la pièce probante entre dans la chaîne.
                origine: format!("import Kadenz, fichier {empreinte}, ligne {premiere}"),
                auteur: acteur.identifiant.clone(),
                lignes,
            });
        let mut date_enregistrement = None;
        if let Some(saisie) = &saisie {
            match saisie.controler(&calendrier) {
                Ok(e) => date_enregistrement = Some(e.donnees().date_enregistrement),
                Err(e) => apercu.refus.push(Refus {
                    ligne: Some(premiere),
                    message: e.message(),
                }),
            }
        }
        let mut vues = BTreeSet::new();
        let lignes_repetees = !piece
            .lignes
            .iter()
            .all(|l| vues.insert((&l.compte, &l.compte_tiers, l.debit, l.credit)));
        apercu.pieces.push(PieceApercue {
            lignes_repetees,
            piece,
            saisie,
            date_enregistrement,
            deja_presente: false,
        });
    }
    let saisies: Vec<Brouillard> = apercu
        .pieces
        .iter()
        .filter_map(|p| p.saisie.clone())
        .collect();
    let controle = dossier.controler_import(acteur, octets, &saisies)?;
    apercu.deja_importe = controle.deja_importe;
    let avec_saisie = apercu.pieces.iter_mut().filter(|p| p.saisie.is_some());
    for (p, presente) in avec_saisie.zip(controle.presentes) {
        p.deja_presente = presente;
    }
    Ok(apercu)
}

/// Refait tous les contrôles depuis les octets, puis écrit les écritures et
/// garde le fichier, en une transaction : tout ou rien.
pub fn importer(
    dossier: &mut Dossier,
    acteur: &Utilisateur,
    nom: &str,
    octets: &[u8],
    correspondances: &Correspondances,
    suivi: &Suivi<'_>,
) -> Result<Vec<EcritureValidee>, ErreurImport> {
    let apercu = apercu(dossier, acteur, nom, octets, correspondances)?;
    if !apercu.importable() {
        return Err(ErreurImport::Refus(apercu.empechements()));
    }
    let saisies: Vec<Brouillard> = apercu.pieces.into_iter().filter_map(|p| p.saisie).collect();
    Ok(dossier.importer(acteur, nom, octets, &saisies, suivi)?)
}
