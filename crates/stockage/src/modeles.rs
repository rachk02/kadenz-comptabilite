//! Modèles d'écritures : une pièce courante gardée sous un nom, qui remplit la
//! saisie. Sans date ni référence, propres à chaque pièce (article 17).

use compta_domaine::{Ligne, Montant, NumeroCompte, Sens};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::audit::journaliser;
use crate::base::plie;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modele {
    pub id: i64,
    pub nom: String,
    /// Vide si la pièce n'en avait pas.
    pub journal: String,
    pub libelle: String,
    pub origine: String,
    pub lignes: Vec<Ligne>,
}

fn lire_lignes(conn: &Connection, id: i64) -> Resultat<Vec<Ligne>> {
    let brutes = conn
        .prepare_cached(
            "SELECT compte, sens, montant FROM modele_ligne WHERE modele = ?1 ORDER BY ordre",
        )?
        .query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    brutes
        .into_iter()
        .map(|(compte, sens, montant)| {
            let compte = NumeroCompte::try_from(compte)
                .map_err(|_| refus("Modèle illisible dans la base.", &[]))?;
            let sens = if sens == 1 { Sens::Debit } else { Sens::Credit };
            Ok(Ligne::new(compte, sens, Montant::new(montant)))
        })
        .collect()
}

/// Ce que l'audit garde d'un modèle.
fn resume(m: &Modele) -> Value {
    let lignes: Vec<Value> = m
        .lignes
        .iter()
        .map(|l| {
            json!({
                "compte": l.compte.as_str(),
                "sens": if l.sens == Sens::Debit { "débit" } else { "crédit" },
                "montant": l.montant.unites(),
            })
        })
        .collect();
    json!({
        "nom": m.nom,
        "journal": m.journal,
        "libelle": m.libelle,
        "origine": m.origine,
        "lignes": lignes,
    })
}

fn lire(conn: &Connection, id: i64) -> Resultat<Modele> {
    let mut modele = conn
        .query_row(
            "SELECT nom, journal, libelle, origine FROM modele_ecriture WHERE id = ?1",
            [id],
            |r| {
                Ok(Modele {
                    id,
                    nom: r.get(0)?,
                    journal: r.get(1)?,
                    libelle: r.get(2)?,
                    origine: r.get(3)?,
                    lignes: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| refus("Modèle introuvable.", &[]))?;
    modele.lignes = lire_lignes(conn, id)?;
    Ok(modele)
}

/// Deux modèles ne portent pas le même nom, à la casse et aux accents près.
fn nom_libre(conn: &Connection, nom: &str, sauf: i64) -> Resultat<()> {
    let voulu = plie(nom);
    let noms = conn
        .prepare("SELECT nom FROM modele_ecriture WHERE id <> ?1")?
        .query_map([sauf], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if noms.iter().any(|n| plie(n) == voulu) {
        return Err(refus(
            "Un modèle porte déjà le nom « {} » : choisissez-en un autre.",
            &[&nom],
        ));
    }
    Ok(())
}

fn nom_net(nom: &str) -> Resultat<&str> {
    let nom = nom.trim();
    if nom.is_empty() {
        return Err(refus("Donnez un nom au modèle.", &[]));
    }
    Ok(nom)
}

impl Dossier {
    /// Modèles par ordre de nom.
    pub fn modeles(&self, acteur: &Utilisateur) -> Resultat<Vec<Modele>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let identifiants = self
            .conn
            .prepare("SELECT id FROM modele_ecriture")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let mut modeles = identifiants
            .into_iter()
            .map(|id| lire(&self.conn, id))
            .collect::<Resultat<Vec<_>>>()?;
        modeles.sort_by_cached_key(|m| plie(&m.nom));
        Ok(modeles)
    }

    /// Garde une pièce comme modèle. `id` du modèle reçu est ignoré.
    pub fn creer_modele(&mut self, acteur: &Utilisateur, modele: &Modele) -> Resultat<i64> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let nom = nom_net(&modele.nom)?;
            nom_libre(tx, nom, 0)?;
            if modele.lignes.is_empty() {
                return Err(refus("Un modèle a au moins une ligne.", &[]));
            }
            tx.execute(
                "INSERT INTO modele_ecriture (nom, journal, libelle, origine)
                 VALUES (?1, ?2, ?3, ?4)",
                params![nom, modele.journal, modele.libelle, modele.origine],
            )?;
            let id = tx.last_insert_rowid();
            let mut ligne = tx.prepare("INSERT INTO modele_ligne VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (ordre, l) in modele.lignes.iter().enumerate() {
                if l.montant.unites() <= 0 {
                    return Err(refus("Les montants d'un modèle sont positifs.", &[]));
                }
                ligne.execute(params![
                    id,
                    ordre as i64 + 1,
                    l.compte.as_str(),
                    if l.sens == Sens::Debit { 1 } else { 2 },
                    l.montant.unites(),
                ])?;
            }
            journaliser(
                tx,
                &a.identifiant,
                ("modele", &id.to_string(), "creation"),
                None,
                Some(resume(&lire(tx, id)?)),
            )?;
            Ok(id)
        })
    }

    pub fn renommer_modele(&mut self, acteur: &Utilisateur, id: i64, nom: &str) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let avant = lire(tx, id)?;
            let nom = nom_net(nom)?;
            nom_libre(tx, nom, id)?;
            tx.execute(
                "UPDATE modele_ecriture SET nom = ?1 WHERE id = ?2",
                params![nom, id],
            )?;
            journaliser(
                tx,
                &a.identifiant,
                ("modele", &id.to_string(), "modification"),
                Some(json!({ "nom": avant.nom })),
                Some(json!({ "nom": nom })),
            )
        })
    }

    pub fn supprimer_modele(&mut self, acteur: &Utilisateur, id: i64) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let avant = lire(tx, id)?;
            tx.execute("DELETE FROM modele_ligne WHERE modele = ?1", [id])?;
            tx.execute("DELETE FROM modele_ecriture WHERE id = ?1", [id])?;
            journaliser(
                tx,
                &a.identifiant,
                ("modele", &id.to_string(), "suppression"),
                Some(resume(&avant)),
                None,
            )
        })
    }
}
