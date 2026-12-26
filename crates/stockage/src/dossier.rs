//! Plusieurs dossiers sur un poste, une base chiffrée par dossier.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime};
use compta_domaine::{CodeExercice, Monnaie, Pays, Registre};
use rusqlite::{
    Connection, InterruptHandle, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde_json::json;

use crate::audit::{self, EntreeAudit, FiltreAudit, PageAudit, journaliser, maintenant};
use crate::comptes::{self, NouvelUtilisateur, Utilisateur};
use crate::droits::{Droit, Role, acces_ecriture};
use crate::erreur::{Erreur, Resultat, refus};
use crate::sauvegarde::reparer_echange;
use crate::{base, chiffrement, structure};

pub(crate) const NOM_BASE: &str = "compta.sqlite";

/// Point unique de toute écriture : droit du compte relu en base et
/// [`acces_ecriture`], le tout dans une transaction immédiate.
pub(crate) fn ecrire<T>(
    conn: &mut Connection,
    acteur: &Utilisateur,
    droit: Droit,
    action: impl FnOnce(&Transaction<'_>, &Utilisateur) -> Resultat<T>,
) -> Resultat<T> {
    base::liberer(conn);
    let resultat = transaction(conn, acteur, droit, action);
    base::liberer(conn);
    resultat
}

fn transaction<T>(
    conn: &mut Connection,
    acteur: &Utilisateur,
    droit: Droit,
    action: impl FnOnce(&Transaction<'_>, &Utilisateur) -> Resultat<T>,
) -> Resultat<T> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let relu = comptes::exiger(&tx, acteur, droit)?;
    if !acces_ecriture() {
        return Err(refus("Le logiciel est en lecture seule.", &[]));
    }
    let resultat = action(&tx, &relu)?;
    crate::coupure("avant_commit");
    tx.commit()?;
    crate::coupure("apres_commit");
    Ok(resultat)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fiche {
    pub raison_sociale: String,
    pub forme_juridique: String,
    pub adresse: String,
    pub immatriculation: String,
    pub numero_fiscal: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Systeme {
    #[default]
    Normal,
    MinimalTresorerie,
}

impl Systeme {
    fn code(self) -> &'static str {
        match self {
            Systeme::Normal => "normal",
            Systeme::MinimalTresorerie => "minimal",
        }
    }

    fn depuis_code(code: &str) -> Self {
        // La contrainte SQL n'admet que les deux codes.
        if code == "minimal" {
            Systeme::MinimalTresorerie
        } else {
            Systeme::Normal
        }
    }
}

#[derive(Debug, Clone)]
pub struct NouveauDossier {
    pub fiche: Fiche,
    pub pays: Pays,
    pub systeme: Systeme,
    pub exercice: CodeExercice,
    pub debut: NaiveDate,
    pub fin: NaiveDate,
    /// Créé avec le rôle Administrateur, quel que soit le rôle indiqué.
    pub administrateur: NouvelUtilisateur,
}

/// Un dossier présent sur le poste.
#[derive(Debug)]
pub struct ResumeDossier {
    pub identifiant: String,
    /// Raison sociale, ou la raison pour laquelle le dossier ne s'ouvre pas.
    pub raison_sociale: Resultat<String>,
    /// Dernier exercice : code, début, fin.
    pub exercice: Option<(String, NaiveDate, NaiveDate)>,
    /// Dernière connexion, lue dans le journal d'audit.
    pub derniere_ouverture: Option<NaiveDateTime>,
}

pub(crate) fn identifiant_valide(identifiant: &str) -> bool {
    identifiant.len() == 16
        && identifiant
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Les dossiers rangés sous une racine choisie par l'application.
#[derive(Debug, Clone)]
pub struct Depot {
    racine: PathBuf,
}

impl Depot {
    pub fn new(racine: impl Into<PathBuf>) -> Self {
        Depot {
            racine: racine.into(),
        }
    }

    pub(crate) fn repertoire(&self, identifiant: &str) -> Resultat<PathBuf> {
        if !identifiant_valide(identifiant) {
            return Err(refus(
                "Identifiant de dossier refusé : {}.",
                &[&identifiant],
            ));
        }
        Ok(self.racine.join("dossiers").join(identifiant))
    }

    pub fn chemin_base(&self, identifiant: &str) -> Resultat<PathBuf> {
        Ok(self.repertoire(identifiant)?.join(NOM_BASE))
    }

    pub fn dossiers(&self) -> Resultat<Vec<ResumeDossier>> {
        let entrees = match fs::read_dir(self.racine.join("dossiers")) {
            Ok(entrees) => entrees,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut dossiers = Vec::new();
        for entree in entrees {
            let Ok(identifiant) = entree?.file_name().into_string() else {
                continue;
            };
            if identifiant_valide(&identifiant) {
                reparer_echange(&self.chemin_base(&identifiant)?);
            }
            if !identifiant_valide(&identifiant) || !self.chemin_base(&identifiant)?.is_file() {
                continue;
            }
            let mut resume = ResumeDossier {
                identifiant,
                raison_sociale: Ok(String::new()),
                exercice: None,
                derniere_ouverture: None,
            };
            resume.raison_sociale = self.ouvrir(&resume.identifiant).and_then(|d| {
                // Un détail illisible ne ferme pas la porte : il reste vide.
                resume.exercice = d.dernier_exercice();
                resume.derniere_ouverture = d.derniere_connexion();
                Ok(d.lire_fiche()?.raison_sociale)
            });
            dossiers.push(resume);
        }
        dossiers.sort_by(|a, b| a.identifiant.cmp(&b.identifiant));
        Ok(dossiers)
    }

    pub fn ouvrir(&self, identifiant: &str) -> Resultat<Dossier> {
        let chemin = self.chemin_base(identifiant)?;
        reparer_echange(&chemin);
        if !chemin.is_file() {
            return Err(refus("Dossier introuvable : {}.", &[&identifiant]));
        }
        let cle = chiffrement::cle(&chiffrement::chemin_cle(&chemin), false)?;
        let conn = base::ouvrir_avec_cle(&chemin, &cle)?;
        let inscrit: String =
            conn.query_row("SELECT identifiant FROM dossier", [], |r| r.get(0))?;
        if inscrit != identifiant {
            return Err(refus("La base appartient à un autre dossier.", &[]));
        }
        Ok(Dossier {
            conn,
            chemin,
            identifiant: inscrit,
            registre: None,
        })
    }

    /// Crée le dossier entier ou rien : il s'écrit à côté, puis prend son nom.
    pub fn creer(&self, nouveau: &NouveauDossier) -> Resultat<Dossier> {
        let identifiant = chiffrement::alea_hexa::<8>()?;
        let definitif = self.repertoire(&identifiant)?;
        let provisoire = definitif.with_extension("nouveau");
        fs::create_dir_all(&provisoire)?;
        let ecrit = construire(&provisoire.join(NOM_BASE), &identifiant, nouveau)
            .and_then(|()| Ok(fs::rename(&provisoire, &definitif)?));
        if let Err(e) = ecrit {
            let _ = fs::remove_dir_all(&provisoire);
            return Err(e);
        }
        self.ouvrir(&identifiant)
    }
}

fn construire(chemin: &Path, identifiant: &str, nouveau: &NouveauDossier) -> Resultat<()> {
    let cle = chiffrement::cle(&chiffrement::chemin_cle(chemin), true)?;
    let mut conn = base::ouvrir_avec_cle(chemin, &cle)?;
    let tx = conn.transaction()?;
    structure::copier_plan(&tx)?;
    structure::inserer_journaux(&tx)?;
    let f = &nouveau.fiche;
    let auteur = nouveau.administrateur.identifiant.trim();
    if f.raison_sociale.trim().is_empty() {
        return Err(refus("La raison sociale est obligatoire.", &[]));
    }
    tx.execute(
        "INSERT INTO dossier VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            identifiant,
            f.raison_sociale.trim(),
            f.forme_juridique,
            f.adresse,
            f.immatriculation,
            f.numero_fiscal,
            nouveau.pays.code(),
            nouveau.pays.nom(),
            nouveau.pays.monnaie().code(),
            nouveau.pays.monnaie().symbole(),
            nouveau.systeme.code(),
            maintenant(),
        ],
    )?;
    comptes::inserer(
        &tx,
        &NouvelUtilisateur {
            role: Role::Administrateur,
            ..nouveau.administrateur.clone()
        },
        auteur,
    )?;
    structure::inserer_exercice(&tx, &nouveau.exercice, nouveau.debut, nouveau.fin)?;
    journaliser(
        &tx,
        auteur,
        ("dossier", identifiant, "creation"),
        None,
        Some(json!({ "raison_sociale": f.raison_sociale.trim() })),
    )?;
    tx.commit()?;
    Ok(())
}

/// Arrête depuis un autre fil la requête en cours d'un dossier.
pub struct Interrupteur(InterruptHandle);

impl Interrupteur {
    pub fn interrompre(&self) {
        self.0.interrupt();
    }
}

/// Un dossier ouvert.
#[derive(Debug)]
pub struct Dossier {
    pub(crate) conn: Connection,
    pub(crate) chemin: PathBuf,
    pub(crate) identifiant: String,
    /// Chaîne en mémoire, relue à la première validation ; absente après un
    /// échec qui l'aurait laissée en avance sur la base.
    pub(crate) registre: Option<Registre>,
}

impl Dossier {
    pub fn identifiant(&self) -> &str {
        &self.identifiant
    }

    pub fn chemin(&self) -> &Path {
        &self.chemin
    }

    fn dernier_exercice(&self) -> Option<(String, NaiveDate, NaiveDate)> {
        let (code, debut, fin): (String, String, String) = self
            .conn
            .query_row(
                "SELECT code, debut, fin FROM exercice ORDER BY debut DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()?;
        Some((code, debut.parse().ok()?, fin.parse().ok()?))
    }

    fn derniere_connexion(&self) -> Option<NaiveDateTime> {
        let date: String = self
            .conn
            .query_row(
                "SELECT date FROM audit WHERE action = 'connexion' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok()?;
        date.parse().ok()
    }

    pub(crate) fn lire_fiche(&self) -> Resultat<Fiche> {
        Ok(self.conn.query_row(
            "SELECT raison_sociale, forme_juridique, adresse, immatriculation, numero_fiscal
             FROM dossier",
            [],
            |r| {
                Ok(Fiche {
                    raison_sociale: r.get(0)?,
                    forme_juridique: r.get(1)?,
                    adresse: r.get(2)?,
                    immatriculation: r.get(3)?,
                    numero_fiscal: r.get(4)?,
                })
            },
        )?)
    }

    pub fn fiche(&self, acteur: &Utilisateur) -> Resultat<Fiche> {
        comptes::exiger(&self.conn, acteur, Droit::Consulter)?;
        self.lire_fiche()
    }

    pub fn modifier_fiche(&mut self, acteur: &Utilisateur, fiche: &Fiche) -> Resultat<()> {
        if fiche.raison_sociale.trim().is_empty() {
            return Err(refus("La raison sociale est obligatoire.", &[]));
        }
        let tracer = |f: &Fiche| {
            json!({
                "raison_sociale": f.raison_sociale.trim(),
                "forme_juridique": f.forme_juridique,
                "adresse": f.adresse,
                "immatriculation": f.immatriculation,
                "numero_fiscal": f.numero_fiscal,
            })
        };
        let avant = tracer(&self.lire_fiche()?);
        let identifiant = self.identifiant.clone();
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            tx.execute(
                "UPDATE dossier SET raison_sociale = ?1, forme_juridique = ?2, adresse = ?3,
                     immatriculation = ?4, numero_fiscal = ?5",
                params![
                    fiche.raison_sociale.trim(),
                    fiche.forme_juridique,
                    fiche.adresse,
                    fiche.immatriculation,
                    fiche.numero_fiscal
                ],
            )?;
            journaliser(
                tx,
                &a.identifiant,
                ("dossier", &identifiant, "modification"),
                Some(avant),
                Some(tracer(fiche)),
            )
        })
    }

    /// Pays, monnaie et système du dossier.
    pub fn pays_et_systeme(&self) -> Resultat<(Pays, Systeme)> {
        let (code, nom, monnaie, symbole, systeme): (String, String, String, String, String) =
            self.conn.query_row(
                "SELECT pays_code, pays_nom, monnaie_code, monnaie_symbole, systeme FROM dossier",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        let pays = Pays::nouveau(&code, &nom, Monnaie::nouvelle(&monnaie, &symbole)?)?;
        Ok((pays, Systeme::depuis_code(&systeme)))
    }

    pub fn parametre(&self, cle: &str) -> Resultat<Option<serde_json::Value>> {
        let texte: Option<String> = self
            .conn
            .query_row("SELECT valeur FROM parametre WHERE cle = ?1", [cle], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(texte.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn regler_parametre(
        &mut self,
        acteur: &Utilisateur,
        cle: &str,
        valeur: &serde_json::Value,
    ) -> Resultat<()> {
        let avant = self.parametre(cle)?;
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            tx.execute(
                "INSERT INTO parametre VALUES (?1, ?2)
                 ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
                params![cle, valeur.to_string()],
            )?;
            journaliser(
                tx,
                &a.identifiant,
                ("parametre", cle, "modification"),
                avant,
                Some(valeur.clone()),
            )
        })
    }

    /// Numéro de la dernière édition produite ; 0 s'il n'y en a pas.
    pub fn derniere_edition(&self) -> Resultat<u64> {
        Ok(self
            .parametre("edition_numero")?
            .and_then(|v| v.as_u64())
            .unwrap_or(0))
    }

    /// À appeler avant de lire ce qui sortira du logiciel dans un fichier. Le
    /// compte est relu en base : un rôle retiré vaut aussitôt.
    pub fn exiger_export(&self, acteur: &Utilisateur) -> Resultat<()> {
        comptes::exiger(&self.conn, acteur, Droit::Exporter).map(drop)
    }

    /// Retient une édition produite, avec sa trace au journal d'audit.
    pub fn noter_edition(
        &mut self,
        acteur: &Utilisateur,
        numero: u64,
        titre: &str,
        format: &str,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Exporter, |tx, a| {
            tx.execute(
                "INSERT INTO parametre VALUES ('edition_numero', ?1)
                 ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
                params![numero.to_string()],
            )?;
            journaliser(
                tx,
                &a.identifiant,
                ("edition", &numero.to_string(), "production"),
                None,
                Some(json!({ "titre": titre, "format": format })),
            )
        })
    }

    /// Journal d'audit, le plus récent d'abord.
    pub fn audit(
        &self,
        acteur: &Utilisateur,
        sauter: usize,
        limite: usize,
    ) -> Resultat<Vec<EntreeAudit>> {
        comptes::exiger(&self.conn, acteur, Droit::ConsulterAudit)?;
        audit::lister(&self.conn, sauter, limite)
    }

    /// Une page du journal d'audit, le plus récent d'abord : au plus `limite`
    /// lignes d'identifiant inférieur à `avant` (le début si `None`). Réservé
    /// à l'administrateur.
    pub fn journal_audit(
        &self,
        acteur: &Utilisateur,
        filtre: &FiltreAudit,
        avant: Option<i64>,
        limite: usize,
    ) -> Resultat<PageAudit> {
        comptes::exiger(&self.conn, acteur, Droit::ConsulterAudit)?;
        audit::page(&self.conn, filtre, avant, limite)
    }

    /// Tous les noms sous lesquels le journal d'audit a été écrit, dont ceux
    /// qui n'ont pas de compte (restauration). Réservé à l'administrateur.
    pub fn auteurs_audit(&self, acteur: &Utilisateur) -> Resultat<Vec<String>> {
        comptes::exiger(&self.conn, acteur, Droit::ConsulterAudit)?;
        audit::auteurs(&self.conn)
    }

    /// Poignée à confier à un autre fil pour arrêter la requête en cours
    /// (journal, grand-livre, balance, vérification de la base) : elle rend
    /// alors [`Erreur::Annule`]. Sans requête en cours, elle ne fait rien.
    pub fn interrupteur(&self) -> Interrupteur {
        Interrupteur(self.conn.get_interrupt_handle())
    }

    /// Ferme la base ; à faire avant une restauration.
    pub fn fermer(self) -> Resultat<()> {
        self.conn.close().map_err(|(_, e)| Erreur::Sqlite(e))
    }
}
