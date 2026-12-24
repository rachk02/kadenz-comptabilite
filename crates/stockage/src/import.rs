//! Écriture d'un fichier importé : les écritures et la pièce probante, avec son
//! empreinte, dans une seule transaction (article 22).

use compta_domaine::{Brouillard, EcritureValidee, Empreinte};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::audit::{journaliser, maintenant};
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::Dossier;
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};
use crate::structure::iso;
use crate::suivi::Suivi;

/// Empreinte SHA-256 d'un fichier.
pub fn empreinte_fichier(contenu: &[u8]) -> Empreinte {
    Empreinte(Sha256::digest(contenu).into())
}

fn date_d_import(conn: &Connection, empreinte: &Empreinte) -> Resultat<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT importe_le FROM import_lot WHERE empreinte = ?1",
            [empreinte.0.as_slice()],
            |r| r.get(0),
        )
        .optional()?)
}

/// Une écriture de même journal, date de valeur, référence et libellé est-elle
/// déjà validée ? La référence seule ne suffit pas : les règlements d'une même
/// facture la partagent.
fn presente(conn: &Connection, s: &Brouillard) -> Resultat<bool> {
    let Some(date) = s.date_valeur else {
        return Ok(false);
    };
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM ecriture WHERE journal = ?1 AND date_valeur = ?2
                 AND reference_piece = ?3 AND libelle = ?4)",
        )?
        .query_row(
            params![s.journal.trim(), iso(date), s.reference_piece, s.libelle],
            |r| r.get(0),
        )?)
}

/// Ce que le dossier sait déjà d'un fichier à importer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControleImport {
    /// Date d'un import antérieur du même fichier, octet pour octet.
    pub deja_importe: Option<String>,
    /// Pour chaque saisie, dans l'ordre : déjà enregistrée.
    pub presentes: Vec<bool>,
}

impl Dossier {
    pub fn controler_import(
        &self,
        acteur: &Utilisateur,
        contenu: &[u8],
        saisies: &[Brouillard],
    ) -> Resultat<ControleImport> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        Ok(ControleImport {
            deja_importe: date_d_import(&self.conn, &empreinte_fichier(contenu))?,
            presentes: saisies
                .iter()
                .map(|s| presente(&self.conn, s))
                .collect::<Resultat<_>>()?,
        })
    }

    /// Valide toutes les écritures d'un fichier et garde celui-ci, ou rien. Un
    /// fichier ou une pièce déjà là refuse tout.
    pub fn importer(
        &mut self,
        acteur: &Utilisateur,
        nom: &str,
        contenu: &[u8],
        saisies: &[Brouillard],
        suivi: &Suivi<'_>,
    ) -> Resultat<Vec<EcritureValidee>> {
        let empreinte = empreinte_fichier(contenu);
        self.importer_dans(acteur, saisies, suivi, |tx, auteur, valider| {
            if let Some(le) = date_d_import(tx, &empreinte)? {
                return Err(refus("Ce fichier a déjà été importé le {}.", &[&le]));
            }
            for s in saisies {
                if presente(tx, s)? {
                    return Err(refus(
                        "La pièce {} est déjà enregistrée dans le journal {}.",
                        &[&s.reference_piece, &s.journal],
                    ));
                }
            }
            let validees = valider()?;
            let Some(premiere) = validees.first() else {
                return Err(refus("Le fichier ne contient aucune écriture.", &[]));
            };
            tx.execute(
                "INSERT INTO import_lot
                     (empreinte, nom, contenu, importe_le, importe_par, premier_rang, ecritures)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    empreinte.0.as_slice(),
                    nom,
                    contenu,
                    maintenant(),
                    auteur,
                    premiere.rang() as i64,
                    validees.len() as i64,
                ],
            )?;
            journaliser(
                tx,
                auteur,
                ("import", &empreinte.to_string(), "import"),
                None,
                Some(json!({ "nom": nom, "ecritures": validees.len() })),
            )?;
            Ok(validees)
        })
    }

    /// Pièce probante d'un import : nom et contenu du fichier.
    pub fn fichier_importe(
        &self,
        acteur: &Utilisateur,
        empreinte: &Empreinte,
    ) -> Resultat<Option<(String, Vec<u8>)>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        Ok(self
            .conn
            .query_row(
                "SELECT nom, contenu FROM import_lot WHERE empreinte = ?1",
                [empreinte.0.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }
}
