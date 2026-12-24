//! Confronte un fichier lu à un dossier : aperçu sans rien écrire, puis import.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use compta_domaine::{
    Brouillard, CodeJournal, EcritureValidee, Ligne, Montant, NumeroCompte, Sens,
};
use compta_stockage::{Dossier, Suivi, Utilisateur, empreinte_fichier, est_un_reglement};

use crate::lecture::{ClePiece, PieceCsv, lire};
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
    /// Factures et avoirs à ligne répétée que l'utilisateur confirme, un par un.
    pub pieces_confirmees: BTreeSet<ClePiece>,
}

#[derive(Debug, Clone)]
pub struct PieceApercue {
    pub piece: PieceCsv,
    /// Écriture à valider ; absente tant qu'un compte ou un journal manque.
    pub saisie: Option<Brouillard>,
    /// Diffère de la date de la pièce si sa période est close (article 22).
    pub date_enregistrement: Option<NaiveDate>,
    /// Déjà enregistrée : l'import l'ignore.
    pub deja_presente: bool,
    /// Lignes déjà enregistrées, ignorées elles aussi.
    pub lignes_ignorees: usize,
    /// Une même ligne (compte, tiers, montants) revient. À montrer avant
    /// d'importer.
    pub lignes_repetees: bool,
    /// Facture ou avoir neuf à ligne répétée, pas encore confirmé : l'import
    /// l'attend. Un règlement n'en demande pas.
    pub a_confirmer: bool,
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
    /// dans Kadenz, et le fichier est refusé.
    pub provisoire: bool,
}

impl Apercu {
    pub fn importable(&self) -> bool {
        self.empechements().is_empty()
    }

    /// Ce qui empêche d'importer, ligne par ligne.
    pub fn empechements(&self) -> Vec<Refus> {
        let mut refus = Vec::new();
        let global = |modele, valeurs: &[&dyn std::fmt::Display]| Refus {
            ligne: None,
            message: compta_domaine::message::MessageCompose::new(modele, valeurs),
        };
        if self.provisoire {
            refus.push(global(
                "Export provisoire : clôturez le mois dans Kadenz puis exportez de nouveau.",
                &[],
            ));
        }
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
        for p in self.pieces.iter().filter(|p| p.a_confirmer) {
            refus.push(Refus {
                ligne: ligne_repetee(&p.piece),
                message: compta_domaine::message::MessageCompose::new(
                    "La pièce {} répète une ligne : vérifiez-la puis confirmez cette pièce.",
                    &[&p.piece.piece],
                ),
            });
        }
        if refus.is_empty() && self.pieces.iter().all(|p| p.deja_presente) {
            refus.push(global(
                "Le fichier n'apporte aucune écriture nouvelle.",
                &[],
            ));
        }
        refus
    }
}

/// Numéro de la première ligne du fichier qui répète une ligne de sa pièce.
fn ligne_repetee(piece: &PieceCsv) -> Option<u64> {
    let mut vues = BTreeSet::new();
    piece
        .lignes
        .iter()
        .find(|l| !vues.insert((&l.compte, &l.compte_tiers, l.debit, l.credit)))
        .map(|l| l.ligne)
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
        // Une copie ajoute « (1) » ou « - Copie » après la mention.
        provisoire: nom.to_lowercase().contains("-provisoire"),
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
        let lignes_repetees = ligne_repetee(&piece).is_some();
        apercu.pieces.push(PieceApercue {
            lignes_repetees,
            a_confirmer: false,
            piece,
            saisie,
            date_enregistrement,
            deja_presente: false,
            lignes_ignorees: 0,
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
    for (p, reste) in avec_saisie.zip(controle.restes) {
        let lignes = reste.as_ref().map_or(0, |r| r.lignes.len());
        p.deja_presente = reste.is_none();
        p.lignes_ignorees = p.piece.lignes.len() - lignes;
        // Ce qui reste d'un règlement doit encore tenir debout.
        if let Some(Err(e)) = reste
            .filter(|_| p.lignes_ignorees > 0)
            .map(|r| r.controler(&calendrier))
        {
            apercu.refus.push(Refus {
                ligne: Some(p.piece.lignes[0].ligne),
                message: e.message(),
            });
        }
    }
    for p in &mut apercu.pieces {
        p.a_confirmer = p.lignes_repetees
            && !p.deja_presente
            && !est_un_reglement(&p.piece.libelle)
            && !correspondances.pieces_confirmees.contains(&p.piece.cle());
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
