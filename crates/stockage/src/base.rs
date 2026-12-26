//! Ouverture, migrations et conformité du schéma. Le mécanisme des migrations
//! est copié de Kadenz (`crates/stockage/src/lib.rs`, commit 8afeb41).

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;

use crate::chiffrement;
use crate::erreur::{Erreur, Resultat, refus};

/// Rang d'une migration : `PRAGMA user_version` une fois appliquée. Une
/// migration publiée ne change plus : en ajouter une.
pub(crate) const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_import.sql"),
    include_str!("migrations/0003_lettrage_banque.sql"),
    include_str!("migrations/0004_tiers.sql"),
    include_str!("migrations/0005_modeles.sql"),
    include_str!("migrations/0006_pieces_jointes.sql"),
    include_str!("migrations/0007_ventilations_smt.sql"),
];

pub fn version_schema_application() -> u32 {
    MIGRATIONS.len() as u32
}

/// Ouvre une base chiffrée avec la clé donnée et la met au schéma courant.
pub(crate) fn ouvrir_avec_cle(chemin: &Path, cle: &str) -> Resultat<Connection> {
    let mut conn = Connection::open(chemin)?;
    chiffrement::appliquer_cle(&conn, cle)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // Une validation confirmée survit à une coupure de courant.
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "recursive_triggers", "ON")?;
    // 64 Mo de pages déchiffrées en mémoire : les lire coûte plus que le reste.
    conn.pragma_update(None, "cache_size", -65_536)?;
    // Exigée par le déclencheur `ecriture_par_le_service`.
    conn.create_scalar_function(
        "compta_service",
        0,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(1),
    )?;
    migrer(&mut conn)?;
    // Recherche sans tenir compte de la casse ni des accents.
    conn.create_scalar_function(
        "plie",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |c| Ok(plie(c.get_raw(0).as_str()?)),
    )?;
    Ok(conn)
}

/// Texte en minuscules et sans accents, pour la recherche.
pub(crate) fn plie(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    for c in texte.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' => sortie.push('a'),
            'ç' => sortie.push('c'),
            'é' | 'è' | 'ê' | 'ë' => sortie.push('e'),
            'î' | 'ï' => sortie.push('i'),
            'ô' | 'ö' => sortie.push('o'),
            'ù' | 'û' | 'ü' => sortie.push('u'),
            'ÿ' => sortie.push('y'),
            'œ' => sortie.push_str("oe"),
            'æ' => sortie.push_str("ae"),
            '\u{a0}' | '\u{202f}' => sortie.push(' '),
            '’' => sortie.push('\''),
            autre => sortie.push(autre),
        }
    }
    sortie
}

/// Une interruption peut frapper l'annulation elle-même et laisser la
/// transaction ouverte, avec son verrou : la refaire jusqu'à ce qu'elle passe.
pub(crate) fn liberer(conn: &Connection) {
    for _ in 0..1_000 {
        if conn.is_autocommit() {
            return;
        }
        // Un échec se voit au tour suivant : la connexion n'est pas libérée.
        let _ = conn.execute_batch("ROLLBACK");
    }
}

pub(crate) fn migrer(conn: &mut Connection) -> Resultat<()> {
    let base: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let application = version_schema_application();
    if base > application {
        return Err(Erreur::VersionSchemaInconnue { base, application });
    }
    for (rang, sql) in MIGRATIONS.iter().enumerate().skip(base as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", rang as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

fn objets(conn: &Connection) -> Resultat<Vec<(String, String, String)>> {
    let mut requete = conn.prepare(
        "SELECT type, name, sql FROM sqlite_master
         WHERE sql IS NOT NULL AND name NOT GLOB 'sqlite_*' ORDER BY type, name",
    )?;
    let lignes = requete
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Les fins de ligne du fichier compilé ne comptent pas.
    Ok(lignes
        .into_iter()
        .map(|(t, n, sql)| (t, n, sql.replace('\r', "")))
        .collect())
}

/// Tables, index et déclencheurs doivent être exactement ceux des migrations.
pub(crate) fn verifier_schema(conn: &Connection) -> Resultat<()> {
    let mut reference = Connection::open_in_memory()?;
    migrer(&mut reference)?;
    let (attendus, presents) = (objets(&reference)?, objets(conn)?);
    let ecart = attendus
        .iter()
        .find(|o| !presents.contains(o))
        .or_else(|| presents.iter().find(|o| !attendus.contains(o)));
    match ecart {
        Some((_, nom, _)) => Err(refus(
            "La structure de la base a été modifiée : « {} ».",
            &[nom],
        )),
        None => Ok(()),
    }
}

/// Intégrité du fichier, clés étrangères et structure.
pub(crate) fn verifier_base(conn: &Connection) -> Resultat<()> {
    let integrite: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrite != "ok" {
        return Err(refus("Base endommagée : {}.", &[&integrite]));
    }
    let orpheline = conn
        .prepare("PRAGMA foreign_key_check")?
        .query([])?
        .next()?
        .is_some();
    if orpheline {
        return Err(refus(
            "Base incohérente : des données citent des données absentes.",
            &[],
        ));
    }
    verifier_schema(conn)
}
