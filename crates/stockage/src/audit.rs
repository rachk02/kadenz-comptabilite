//! Journal d'audit en ajout seul. Copié de Kadenz
//! (`crates/stockage/src/audit.rs`, commit 8afeb41) : l'auteur est
//! l'identifiant du compte, l'entité est désignée par un texte.

use chrono::NaiveDate;
use rusqlite::{Connection, params, params_from_iter};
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

/// Ce qu'on retient du journal d'audit ; un critère absent retient tout.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FiltreAudit {
    /// Premier et dernier jour, inclus.
    pub du: Option<NaiveDate>,
    pub au: Option<NaiveDate>,
    /// Nom exact sous lequel la ligne a été écrite.
    pub utilisateur: Option<String>,
    /// Couples (entité, action) retenus ; vide : tous.
    pub operations: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LigneAudit {
    /// Rang dans le journal ; sert de repère à la page suivante.
    pub id: i64,
    pub entree: EntreeAudit,
    /// (journal, numéro, exercice) quand la ligne porte sur une écriture.
    pub ecriture: Option<(String, u32, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageAudit {
    pub lignes: Vec<LigneAudit>,
    /// Il reste des lignes plus anciennes.
    pub suite: bool,
}

/// Les lignes sont repérées par leur identifiant et non sautées une à une : la
/// dernière page coûte autant que la première, et les lignes ajoutées depuis
/// ne décalent rien. Les dates se comparent ligne à ligne : l'horloge du poste
/// peut reculer, leur ordre n'est pas celui des identifiants.
pub(crate) fn page(
    conn: &Connection,
    filtre: &FiltreAudit,
    avant: Option<i64>,
    limite: usize,
) -> Resultat<PageAudit> {
    let mut criteres = vec!["id < ?".to_string()];
    let mut valeurs = vec![avant.unwrap_or(i64::MAX).to_string()];
    if let Some(du) = filtre.du {
        criteres.push("date >= ?".into());
        valeurs.push(du.format("%Y-%m-%d").to_string());
    }
    if let Some(lendemain) = filtre.au.and_then(|au| au.succ_opt()) {
        criteres.push("date < ?".into());
        valeurs.push(lendemain.format("%Y-%m-%d").to_string());
    }
    if let Some(u) = &filtre.utilisateur {
        criteres.push("utilisateur = ?".into());
        valeurs.push(u.clone());
    }
    if !filtre.operations.is_empty() {
        let couples = vec!["(entite = ? AND action = ?)"; filtre.operations.len()];
        criteres.push(format!("({})", couples.join(" OR ")));
        for (entite, action) in &filtre.operations {
            valeurs.push(entite.clone());
            valeurs.push(action.clone());
        }
    }
    // Une ligne de plus que demandé dit s'il y a une suite.
    let sql = format!(
        "SELECT id, date, utilisateur, entite, entite_id, action, avant, apres,
             e.journal, e.numero, e.exercice
         FROM audit LEFT JOIN ecriture e
             ON entite = 'ecriture' AND e.rang = CAST(entite_id AS INTEGER)
         WHERE {} ORDER BY id DESC LIMIT {}",
        criteres.join(" AND "),
        limite.saturating_add(1),
    );
    let json = |t: Option<String>| t.and_then(|t| serde_json::from_str(&t).ok());
    let mut lignes = conn
        .prepare(&sql)?
        .query_map(params_from_iter(valeurs), |r| {
            Ok(LigneAudit {
                id: r.get(0)?,
                entree: EntreeAudit {
                    date: r.get(1)?,
                    utilisateur: r.get(2)?,
                    entite: r.get(3)?,
                    entite_id: r.get(4)?,
                    action: r.get(5)?,
                    avant: json(r.get(6)?),
                    apres: json(r.get(7)?),
                },
                ecriture: r
                    .get::<_, Option<String>>(8)?
                    .map(|journal| Ok::<_, rusqlite::Error>((journal, r.get(9)?, r.get(10)?)))
                    .transpose()?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let suite = lignes.len() > limite;
    lignes.truncate(limite);
    Ok(PageAudit { lignes, suite })
}

pub(crate) fn auteurs(conn: &Connection) -> Resultat<Vec<String>> {
    let auteurs = conn
        .prepare("SELECT DISTINCT utilisateur FROM audit ORDER BY utilisateur")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(auteurs)
}
