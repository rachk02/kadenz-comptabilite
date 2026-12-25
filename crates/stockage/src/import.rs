//! Écriture d'un fichier importé : les écritures et la pièce probante, avec son
//! empreinte, dans une seule transaction (article 22).

use compta_domaine::{Brouillard, EcritureValidee, Empreinte, Sens};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::audit::{journaliser, maintenant};
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::Dossier;
use crate::droits::Droit;
use crate::erreur::{Erreur, Resultat, refus};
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

/// Règlement de Kadenz (journal EN d'origine), reconnu à son libellé
/// « Règlement numéro - client (mode) » ; sinon une facture ou un avoir (VT).
/// Le code du journal, réglable et mis en correspondance, ne sert pas.
pub fn est_un_reglement(libelle: &str) -> bool {
    libelle.starts_with("Règlement ")
}

/// Ce qui reste à écrire d'une saisie ; `None` si elle est déjà là. La pièce se
/// reconnaît à sa date de valeur, sa référence et son libellé, hors
/// corrections. Une facture ou un avoir connu est ignoré en entier. Les
/// règlements d'une même facture partagent ces trois mentions : leurs lignes se
/// comparent une à une, occurrences comptées.
fn reste(conn: &Connection, s: &Brouillard) -> Resultat<Option<Brouillard>> {
    let Some(date) = s.date_valeur else {
        return Ok(Some(s.clone()));
    };
    let mut requete = conn.prepare_cached(
        "SELECT l.sens, l.montant FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang
         WHERE e.reference_piece = ?1 AND e.date_valeur = ?2 AND e.libelle = ?3
             AND l.corrige_numero IS NULL",
    )?;
    let mut connues = requete
        .query_map(params![s.reference_piece, iso(date), s.libelle], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if connues.is_empty() {
        return Ok(Some(s.clone()));
    }
    if !est_un_reglement(&s.libelle) {
        return Ok(None);
    }
    let mut neuf = s.clone();
    neuf.lignes.retain(|l| {
        let sens = if l.sens == Sens::Debit { 1 } else { 2 };
        match connues
            .iter()
            .position(|c| *c == (sens, l.montant.unites()))
        {
            Some(i) => {
                connues.swap_remove(i);
                false
            }
            None => true,
        }
    });
    Ok((!neuf.lignes.is_empty()).then_some(neuf))
}

fn restes(conn: &Connection, saisies: &[Brouillard]) -> Resultat<Vec<Option<Brouillard>>> {
    saisies.iter().map(|s| reste(conn, s)).collect()
}

fn altere(nom: &str) -> Erreur {
    refus("La pièce importée « {} » a été modifiée.", &[&nom])
}

/// Chaque fichier gardé correspond à son empreinte, et chaque import cité par
/// l'audit est toujours là.
pub(crate) fn verifier_pieces(conn: &Connection) -> Resultat<()> {
    let mut requete = conn.prepare("SELECT empreinte, nom, contenu FROM import_lot")?;
    let mut lignes = requete.query([])?;
    while let Some(r) = lignes.next()? {
        let empreinte: Vec<u8> = r.get(0)?;
        if empreinte_fichier(&r.get::<_, Vec<u8>>(2)?).0.as_slice() != empreinte {
            return Err(altere(&r.get::<_, String>(1)?));
        }
    }
    let absente: Option<String> = conn
        .query_row(
            "SELECT json_extract(a.apres, '$.nom') FROM audit a
             WHERE a.entite = 'import' AND NOT EXISTS (
                 SELECT 1 FROM import_lot i WHERE lower(hex(i.empreinte)) = a.entite_id)
             LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    absente.map_or(Ok(()), |nom| Err(altere(&nom)))
}

/// Ce que le dossier sait déjà d'un fichier à importer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControleImport {
    /// Date d'un import antérieur du même fichier, octet pour octet.
    pub deja_importe: Option<String>,
    /// Pour chaque saisie, dans l'ordre : ce qui reste à écrire ; `None` si
    /// elle est déjà enregistrée.
    pub restes: Vec<Option<Brouillard>>,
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
            restes: restes(&self.conn, saisies)?,
        })
    }

    /// Valide les écritures neuves d'un fichier et garde celui-ci, ou rien. Les
    /// pièces déjà enregistrées sont ignorées ; un fichier déjà importé, ou sans
    /// rien de neuf, est refusé.
    pub fn importer(
        &mut self,
        acteur: &Utilisateur,
        nom: &str,
        contenu: &[u8],
        saisies: &[Brouillard],
        suivi: &Suivi<'_>,
    ) -> Resultat<Vec<EcritureValidee>> {
        let empreinte = empreinte_fichier(contenu);
        self.importer_dans(acteur, suivi, |tx, auteur, valider| {
            if let Some(le) = date_d_import(tx, &empreinte)? {
                return Err(refus("Ce fichier a déjà été importé le {}.", &[&le]));
            }
            let neuves: Vec<Brouillard> = restes(tx, saisies)?.into_iter().flatten().collect();
            let validees = valider(&neuves)?;
            // Annulation demandée pendant la dernière écriture : rien n'est gardé.
            let total = neuves.len() as u64;
            suivi.etape(total, total)?;
            let Some(premiere) = validees.first() else {
                return Err(refus("Le fichier n'apporte aucune écriture nouvelle.", &[]));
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
        let fichier: Option<(String, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT nom, contenu FROM import_lot WHERE empreinte = ?1",
                [empreinte.0.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match fichier {
            Some((nom, contenu)) if empreinte_fichier(&contenu) != *empreinte => Err(altere(&nom)),
            fichier => Ok(fichier),
        }
    }
}
