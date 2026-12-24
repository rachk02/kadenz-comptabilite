//! Journal d'audit en ajout seul. Copié de Kadenz
//! (`crates/stockage/src/audit.rs`, commit 8afeb41) : l'auteur est
//! l'identifiant du compte, l'entité est désignée par un texte.

use rusqlite::{Connection, params};
use serde_json::Value;

use crate::erreur::Resultat;

/// Horodatage local au format ISO 8601, à la seconde.
pub(crate) fn maintenant() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntreeAudit {
    pub date: String,
    pub utilisateur: String,
    pub entite: String,
    pub entite_id: String,
    pub action: String,
    pub avant: Option<Value>,
    pub apres: Option<Value>,
}

pub(crate) fn journaliser(
    conn: &Connection,
    utilisateur: &str,
    (entite, entite_id, action): (&str, &str, &str),
    avant: Option<Value>,
    apres: Option<Value>,
) -> Resultat<()> {
    conn.prepare_cached(
        "INSERT INTO audit (date, utilisateur, entite, entite_id, action, avant, apres)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        maintenant(),
        utilisateur,
        entite,
        entite_id,
        action,
        avant.map(|v| v.to_string()),
        apres.map(|v| v.to_string()),
    ])?;
    Ok(())
}

/// Entrées, de la plus récente à la plus ancienne, par tranches.
pub(crate) fn lister(
    conn: &Connection,
    sauter: usize,
    limite: usize,
) -> Resultat<Vec<EntreeAudit>> {
    let mut requete = conn.prepare(
        "SELECT date, utilisateur, entite, entite_id, action, avant, apres
         FROM audit ORDER BY id DESC LIMIT ?1 OFFSET ?2",
    )?;
    let json = |t: Option<String>| t.and_then(|t| serde_json::from_str(&t).ok());
    let entrees = requete
        .query_map(params![limite as i64, sauter as i64], |r| {
            Ok(EntreeAudit {
                date: r.get(0)?,
                utilisateur: r.get(1)?,
                entite: r.get(2)?,
                entite_id: r.get(3)?,
                action: r.get(4)?,
                avant: json(r.get(5)?),
                apres: json(r.get(6)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(entrees)
}
