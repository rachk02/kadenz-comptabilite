//! Comptes utilisateurs, connexion et garde du dernier administrateur.
//! Adapté de Kadenz (`crates/stockage/src/comptes.rs`, commit 8afeb41).

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

use crate::audit::{journaliser, maintenant};
use crate::dossier::{Dossier, ecrire};
use crate::droits::{Droit, Role};
use crate::erreur::{Erreur, Resultat, refus};

pub const LONGUEUR_MIN_MOT_DE_PASSE: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utilisateur {
    pub id: i64,
    pub nom_complet: String,
    pub identifiant: String,
    pub role: Role,
    pub actif: bool,
}

#[derive(Debug, Clone)]
pub struct NouvelUtilisateur {
    pub nom_complet: String,
    pub identifiant: String,
    pub mot_de_passe: String,
    pub role: Role,
}

const COLONNES: &str = "id, nom_complet, identifiant, role, actif";

fn depuis_ligne(r: &Row<'_>) -> rusqlite::Result<Utilisateur> {
    let code: String = r.get(3)?;
    let role = Role::depuis_code(&code).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            3,
            rusqlite::types::Type::Text,
            format!("rôle inconnu : {code}").into(),
        )
    })?;
    Ok(Utilisateur {
        id: r.get(0)?,
        nom_complet: r.get(1)?,
        identifiant: r.get(2)?,
        role,
        actif: r.get(4)?,
    })
}

fn lire(conn: &Connection, id: i64) -> Resultat<Option<Utilisateur>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLONNES} FROM utilisateur WHERE id = ?1"),
            [id],
            depuis_ligne,
        )
        .optional()?)
}

/// Relit le compte en base : un rôle retiré ou un compte désactivé vaut
/// aussitôt, quoi que dise la session.
pub(crate) fn exiger(conn: &Connection, id: i64, droit: Droit) -> Resultat<Utilisateur> {
    match lire(conn, id)? {
        Some(u) if u.actif && u.role.autorise(droit) => Ok(u),
        _ => Err(Erreur::Interdit(droit)),
    }
}

fn hacher(mot_de_passe: &str) -> Resultat<String> {
    if mot_de_passe.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE {
        return Err(refus(
            "Le mot de passe doit contenir au moins {} caractères.",
            &[&LONGUEUR_MIN_MOT_DE_PASSE],
        ));
    }
    Argon2::default()
        .hash_password(mot_de_passe.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| refus("Erreur de hachage du mot de passe : {}.", &[&e]))
}

fn mot_de_passe_correct(mot_de_passe: &str, hache: &str) -> bool {
    PasswordHash::new(hache).is_ok_and(|h| {
        Argon2::default()
            .verify_password(mot_de_passe.as_bytes(), &h)
            .is_ok()
    })
}

/// Création sans contrôle de droit : création du dossier et appel par
/// [`Dossier::creer_utilisateur`].
pub(crate) fn inserer(
    conn: &Connection,
    nouveau: &NouvelUtilisateur,
    auteur: &str,
) -> Resultat<i64> {
    let nom_complet = nouveau.nom_complet.trim();
    let identifiant = nouveau.identifiant.trim();
    if nom_complet.is_empty() {
        return Err(refus("Le nom complet est obligatoire.", &[]));
    }
    if identifiant.is_empty() || identifiant.contains(char::is_whitespace) {
        return Err(refus(
            "L'identifiant est obligatoire et ne contient pas d'espace.",
            &[],
        ));
    }
    let deja_pris: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM utilisateur WHERE identifiant = ?1)",
        [identifiant],
        |r| r.get(0),
    )?;
    if deja_pris {
        return Err(refus(
            "L'identifiant « {} » est déjà pris.",
            &[&identifiant],
        ));
    }
    conn.execute(
        "INSERT INTO utilisateur
             (nom_complet, identifiant, mot_de_passe_hache, role, actif, date_creation)
         VALUES (?1, ?2, ?3, ?4, 1, ?5)",
        params![
            nom_complet,
            identifiant,
            hacher(&nouveau.mot_de_passe)?,
            nouveau.role.code(),
            maintenant()
        ],
    )?;
    let id = conn.last_insert_rowid();
    journaliser(
        conn,
        auteur,
        ("utilisateur", identifiant, "creation"),
        None,
        Some(json!({ "nom_complet": nom_complet, "role": nouveau.role.code() })),
    )?;
    Ok(id)
}

impl Dossier {
    /// Ouvre une session. L'échec ne dit pas si c'est l'identifiant, le mot de
    /// passe ou l'état du compte.
    pub fn connecter(&mut self, identifiant: &str, mot_de_passe: &str) -> Resultat<Utilisateur> {
        let trouve: Option<(Utilisateur, String)> = self
            .conn
            .query_row(
                &format!(
                    "SELECT {COLONNES}, mot_de_passe_hache FROM utilisateur WHERE identifiant = ?1"
                ),
                [identifiant.trim()],
                |r| Ok((depuis_ligne(r)?, r.get(5)?)),
            )
            .optional()?;
        match trouve {
            Some((u, hache)) if u.actif && mot_de_passe_correct(mot_de_passe, &hache) => {
                let id = u.identifiant.as_str();
                journaliser(&self.conn, id, ("utilisateur", id, "connexion"), None, None)?;
                Ok(u)
            }
            _ => Err(Erreur::ConnexionRefusee),
        }
    }

    pub fn utilisateurs(&self, acteur: &Utilisateur) -> Resultat<Vec<Utilisateur>> {
        exiger(&self.conn, acteur.id, Droit::Consulter)?;
        let mut requete = self.conn.prepare(&format!(
            "SELECT {COLONNES} FROM utilisateur ORDER BY nom_complet"
        ))?;
        let tous = requete
            .query_map([], depuis_ligne)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(tous)
    }

    pub fn creer_utilisateur(
        &mut self,
        acteur: &Utilisateur,
        nouveau: &NouvelUtilisateur,
    ) -> Resultat<i64> {
        ecrire(&mut self.conn, acteur, Droit::GererUtilisateurs, |tx, a| {
            inserer(tx, nouveau, &a.identifiant)
        })
    }

    /// Change rôle et état ; le dossier garde un administrateur actif.
    pub fn modifier_utilisateur(
        &mut self,
        acteur: &Utilisateur,
        id: i64,
        role: Role,
        actif: bool,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::GererUtilisateurs, |tx, a| {
            let avant = lire(tx, id)?.ok_or_else(|| refus("Compte introuvable.", &[]))?;
            tx.execute(
                "UPDATE utilisateur SET role = ?1, actif = ?2 WHERE id = ?3",
                params![role.code(), actif, id],
            )?;
            let admins: i64 = tx.query_row(
                "SELECT count(*) FROM utilisateur WHERE role = 'administrateur' AND actif = 1",
                [],
                |r| r.get(0),
            )?;
            if admins == 0 {
                return Err(Erreur::DernierAdmin);
            }
            journaliser(
                tx,
                &a.identifiant,
                ("utilisateur", &avant.identifiant, "modification"),
                Some(json!({ "role": avant.role.code(), "actif": avant.actif })),
                Some(json!({ "role": role.code(), "actif": actif })),
            )
        })
    }

    /// Changement de son propre mot de passe : l'ancien est exigé.
    pub fn changer_mot_de_passe(
        &mut self,
        acteur: &Utilisateur,
        ancien: &str,
        nouveau: &str,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Consulter, |tx, a| {
            let hache: String = tx.query_row(
                "SELECT mot_de_passe_hache FROM utilisateur WHERE id = ?1",
                [a.id],
                |r| r.get(0),
            )?;
            if !mot_de_passe_correct(ancien, &hache) {
                return Err(refus("Le mot de passe actuel est incorrect.", &[]));
            }
            enregistrer_mot_de_passe(tx, a.id, nouveau)?;
            let id = a.identifiant.as_str();
            journaliser(
                tx,
                id,
                ("utilisateur", id, "changement_mot_de_passe"),
                None,
                None,
            )
        })
    }

    /// Réinitialisation par un administrateur.
    pub fn reinitialiser_mot_de_passe(
        &mut self,
        acteur: &Utilisateur,
        id: i64,
        nouveau: &str,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::GererUtilisateurs, |tx, a| {
            let cible = lire(tx, id)?.ok_or_else(|| refus("Compte introuvable.", &[]))?;
            enregistrer_mot_de_passe(tx, id, nouveau)?;
            journaliser(
                tx,
                &a.identifiant,
                (
                    "utilisateur",
                    &cible.identifiant,
                    "reinitialisation_mot_de_passe",
                ),
                None,
                None,
            )
        })
    }
}

fn enregistrer_mot_de_passe(conn: &Connection, id: i64, nouveau: &str) -> Resultat<()> {
    conn.execute(
        "UPDATE utilisateur SET mot_de_passe_hache = ?1 WHERE id = ?2",
        params![hacher(nouveau)?, id],
    )?;
    Ok(())
}
