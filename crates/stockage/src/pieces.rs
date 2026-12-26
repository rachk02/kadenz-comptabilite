//! Pièces justificatives jointes (article 17) : gardées dans la base chiffrée,
//! jointes à un brouillard, figées avec l'écriture à sa validation.

use std::path::Path;

use compta_domaine::{Empreinte, RefEcriture};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::audit::{journaliser, maintenant};
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};

/// Taille maximale d'une pièce jointe : elle entre dans chaque sauvegarde.
pub const TAILLE_MAX_PIECE: usize = 5 * 1024 * 1024;
/// Pièces jointes au plus à un brouillard.
pub const PIECES_MAX: i64 = 10;
/// Formats acceptés : des documents, jamais un programme ni une macro.
pub const EXTENSIONS_PIECES: [&str; 11] = [
    "pdf", "png", "jpg", "jpeg", "tif", "tiff", "bmp", "txt", "csv", "xlsx", "docx",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceJointe {
    pub id: i64,
    pub nom: String,
    pub taille: u64,
    pub empreinte: Empreinte,
    pub ajoutee_le: String,
    pub ajoutee_par: String,
}

/// Nom de fichier sûr, sans chemin, avec une extension acceptée. Sert à
/// l'ajout et avant toute écriture d'une copie sur le disque.
pub fn nom_de_piece(nom: &str) -> Resultat<String> {
    let nom = nom.rsplit(['/', '\\']).next().unwrap_or_default();
    let propre: String = nom
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c))
        .collect();
    let propre = propre.trim_matches([' ', '.']);
    let extension = Path::new(propre)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();
    if !EXTENSIONS_PIECES.contains(&extension.as_str()) {
        return Err(refus(
            "Ce format n'est pas accepté. Formats acceptés : {}.",
            &[&EXTENSIONS_PIECES.join(", ")],
        ));
    }
    let base = &propre[..propre.len() - extension.len() - 1];
    let court: String = base.chars().take(120).collect();
    Ok(format!("{court}.{extension}"))
}

fn empreinte_de(contenu: &[u8]) -> [u8; 32] {
    Sha256::digest(contenu).into()
}

fn lister(conn: &Connection, condition: &str, valeur: i64) -> Resultat<Vec<PieceJointe>> {
    // Le contenu n'est jamais lu pour une liste.
    let brutes = conn
        .prepare(&format!(
            "SELECT id, nom, taille, empreinte, ajoutee_le, ajoutee_par
             FROM piece_jointe WHERE {condition} ORDER BY id"
        ))?
        .query_map([valeur], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, [u8; 32]>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(brutes
        .into_iter()
        .map(
            |(id, nom, taille, empreinte, ajoutee_le, ajoutee_par)| PieceJointe {
                id,
                nom,
                taille: taille as u64,
                empreinte: Empreinte(empreinte),
                ajoutee_le,
                ajoutee_par,
            },
        )
        .collect())
}

/// Le brouillard change avec ses pièces : la restauration compte sa perte.
fn toucher(conn: &Connection, brouillon: i64) -> Resultat<()> {
    let touches = conn.execute(
        "UPDATE brouillon SET modifie_le = ?1 WHERE id = ?2",
        params![maintenant(), brouillon],
    )?;
    if touches == 0 {
        return Err(refus("Brouillard introuvable.", &[]));
    }
    Ok(())
}

fn retirer(conn: &Connection, auteur: &str, id: i64, brouillon: i64, nom: &str) -> Resultat<()> {
    conn.execute("DELETE FROM piece_jointe WHERE id = ?1", [id])?;
    journaliser(
        conn,
        auteur,
        ("piece_jointe", &id.to_string(), "retrait"),
        Some(json!({ "brouillon": brouillon, "nom": nom })),
        None,
    )
}

/// Un brouillard supprimé emporte ses pièces, chacune notée.
pub(crate) fn supprimer_du_brouillon(
    conn: &Connection,
    auteur: &str,
    brouillon: i64,
) -> Resultat<()> {
    for p in lister(conn, "brouillon = ?1", brouillon)? {
        retirer(conn, auteur, p.id, brouillon, &p.nom)?;
    }
    Ok(())
}

fn noter_ajout(
    conn: &Connection,
    auteur: &str,
    id: i64,
    brouillon: i64,
    (nom, taille, empreinte): (&str, u64, Empreinte),
) -> Resultat<()> {
    journaliser(
        conn,
        auteur,
        ("piece_jointe", &id.to_string(), "ajout"),
        None,
        Some(json!({
            "brouillon": brouillon,
            "nom": nom,
            "taille": taille,
            "empreinte": empreinte.to_string(),
        })),
    )
}

/// Pièces reprises d'une écriture sur un brouillard neuf : chacune notée comme
/// un ajout.
pub(crate) fn noter_copies(conn: &Connection, auteur: &str, brouillon: i64) -> Resultat<()> {
    for p in lister(conn, "brouillon = ?1", brouillon)? {
        noter_ajout(
            conn,
            auteur,
            p.id,
            brouillon,
            (&p.nom, p.taille, p.empreinte),
        )?;
    }
    Ok(())
}

/// Les pièces du brouillard deviennent celles de l'écriture qui vient d'être
/// validée ; l'audit garde leur empreinte.
pub(crate) fn rattacher(
    conn: &Connection,
    auteur: &str,
    brouillon: i64,
    rang: u64,
) -> Resultat<()> {
    for p in lister(conn, "brouillon = ?1", brouillon)? {
        conn.execute(
            "UPDATE piece_jointe SET brouillon = NULL, ecriture = ?1 WHERE id = ?2",
            params![rang as i64, p.id],
        )?;
        journaliser(
            conn,
            auteur,
            ("piece_jointe", &p.id.to_string(), "validation"),
            Some(json!({ "brouillon": brouillon })),
            Some(json!({
                "rang": rang,
                "nom": p.nom,
                "empreinte": p.empreinte.to_string(),
                "ajoutee_le": p.ajoutee_le,
                "ajoutee_par": p.ajoutee_par,
            })),
        )?;
    }
    Ok(())
}

/// Chaque fichier correspond à son empreinte, et les pièces des écritures sont
/// exactement celles que l'audit des validations cite.
pub(crate) fn verifier_pieces_jointes(conn: &Connection) -> Resultat<()> {
    let mut requete = conn.prepare("SELECT empreinte, nom, contenu FROM piece_jointe")?;
    let mut lignes = requete.query([])?;
    while let Some(r) = lignes.next()? {
        if empreinte_de(&r.get::<_, Vec<u8>>(2)?) != r.get::<_, [u8; 32]>(0)? {
            return Err(refus(
                "La pièce jointe « {} » a été modifiée.",
                &[&r.get::<_, String>(1)?],
            ));
        }
    }
    let ecart: Option<String> = conn
        .query_row(
            "SELECT json_extract(a.apres, '$.nom') FROM audit a
             WHERE a.entite = 'piece_jointe' AND a.action = 'validation' AND NOT EXISTS (
                 SELECT 1 FROM piece_jointe p
                 WHERE p.id = CAST(a.entite_id AS INTEGER)
                     AND p.ecriture = json_extract(a.apres, '$.rang')
                     AND lower(hex(p.empreinte)) = json_extract(a.apres, '$.empreinte')
                     AND p.nom = json_extract(a.apres, '$.nom')
                     AND p.ajoutee_le = json_extract(a.apres, '$.ajoutee_le')
                     AND p.ajoutee_par = json_extract(a.apres, '$.ajoutee_par'))
             UNION ALL
             SELECT p.nom FROM piece_jointe p
             WHERE p.ecriture IS NOT NULL AND NOT EXISTS (
                 SELECT 1 FROM audit a
                 WHERE a.entite = 'piece_jointe' AND a.action = 'validation'
                     AND a.entite_id = CAST(p.id AS TEXT))
             LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match ecart {
        Some(nom) => Err(refus(
            "La pièce jointe « {} » ne correspond pas au journal d'audit.",
            &[&nom],
        )),
        None => Ok(()),
    }
}

impl Dossier {
    /// Joint une pièce à un brouillard.
    pub fn joindre_piece(
        &mut self,
        acteur: &Utilisateur,
        brouillon: i64,
        nom: &str,
        contenu: &[u8],
    ) -> Resultat<i64> {
        let nom = nom_de_piece(nom)?;
        if contenu.is_empty() {
            return Err(refus("Ce fichier est vide.", &[]));
        }
        if contenu.len() > TAILLE_MAX_PIECE {
            return Err(refus(
                "Ce fichier dépasse 5 Mo : réduisez-le avant de le joindre.",
                &[],
            ));
        }
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            toucher(tx, brouillon)?;
            let deja: i64 = tx.query_row(
                "SELECT count(*) FROM piece_jointe WHERE brouillon = ?1",
                [brouillon],
                |r| r.get(0),
            )?;
            if deja >= PIECES_MAX {
                return Err(refus(
                    "Une écriture a au plus {} pièces jointes.",
                    &[&PIECES_MAX],
                ));
            }
            let empreinte = empreinte_de(contenu);
            tx.execute(
                "INSERT INTO piece_jointe
                     (brouillon, nom, empreinte, taille, ajoutee_le, ajoutee_par, contenu)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    brouillon,
                    nom,
                    empreinte.as_slice(),
                    contenu.len() as i64,
                    maintenant(),
                    a.identifiant,
                    contenu,
                ],
            )?;
            let id = tx.last_insert_rowid();
            noter_ajout(
                tx,
                &a.identifiant,
                id,
                brouillon,
                (&nom, contenu.len() as u64, Empreinte(empreinte)),
            )?;
            Ok(id)
        })
    }

    /// Retire une pièce d'un brouillard ; celle d'une écriture validée reste.
    pub fn retirer_piece(&mut self, acteur: &Utilisateur, id: i64) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let lue: Option<(Option<i64>, String)> = tx
                .query_row(
                    "SELECT brouillon, nom FROM piece_jointe WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (brouillon, nom) = lue.ok_or_else(|| refus("Pièce jointe introuvable.", &[]))?;
            let brouillon = brouillon
                .ok_or_else(|| refus("La pièce d'une écriture validée ne se retire pas.", &[]))?;
            toucher(tx, brouillon)?;
            retirer(tx, &a.identifiant, id, brouillon, &nom)
        })
    }

    pub fn pieces_du_brouillon(
        &self,
        acteur: &Utilisateur,
        brouillon: i64,
    ) -> Resultat<Vec<PieceJointe>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        lister(&self.conn, "brouillon = ?1", brouillon)
    }

    pub fn pieces_de_l_ecriture(
        &self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
    ) -> Resultat<Vec<PieceJointe>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let rang: Option<i64> = self
            .conn
            .query_row(
                "SELECT rang FROM ecriture WHERE exercice = ?1 AND journal = ?2 AND numero = ?3",
                params![
                    cible.exercice.as_str(),
                    cible.journal.as_str(),
                    cible.numero as i64
                ],
                |r| r.get(0),
            )
            .optional()?;
        match rang {
            Some(rang) => lister(&self.conn, "ecriture = ?1", rang),
            None => Ok(Vec::new()),
        }
    }

    /// Nom et contenu d'une pièce, son empreinte recalculée.
    pub fn contenu_piece(&self, acteur: &Utilisateur, id: i64) -> Resultat<(String, Vec<u8>)> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let lue: Option<(String, [u8; 32], Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT nom, empreinte, contenu FROM piece_jointe WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (nom, empreinte, contenu) =
            lue.ok_or_else(|| refus("Pièce jointe introuvable.", &[]))?;
        if empreinte_de(&contenu) != empreinte {
            return Err(refus("La pièce jointe « {} » a été modifiée.", &[&nom]));
        }
        Ok((nom, contenu))
    }
}
