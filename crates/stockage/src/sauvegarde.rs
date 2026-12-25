//! Sauvegardes et restauration, un dossier de sauvegarde par entreprise.
//! Adapté de Kadenz (`crates/stockage/src/sauvegarde.rs` et `lib.rs`, commit
//! 8afeb41) : noms et extension propres à ce produit, identifiant du dossier
//! dans le nom, chaîne vérifiée avant tout échange.
//!
//! La restauration ne supprime rien : l'ancienne base (et l'ancienne clé si
//! elle est illisible) est renommée `.avant-restauration-<horodatage>`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{Local, NaiveDateTime};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde_json::{Value, json};

use crate::audit::journaliser;
use crate::base;
use crate::chiffrement::{self, avec_suffixe, dpapi, ecrire_durablement};
use crate::comptes::{LONGUEUR_MIN_MOT_DE_PASSE, Utilisateur, exiger};
use crate::dossier::{Depot, Dossier, identifiant_valide};
use crate::droits::{Droit, Role};
use crate::ecritures::reprendre;
use crate::erreur::{Erreur, Resultat, refus};
use crate::suivi::Suivi;

/// Nombre de sauvegardes automatiques conservées.
pub const AUTOMATIQUES_GARDEES: usize = 10;
const EXTENSION: &str = "kcs";
const FICHIER_REGLAGE: &str = "sauvegarde.reglage";
/// Le plus long fichier écrit dans le dossier des sauvegardes.
const NOM_LE_PLUS_LONG: &str =
    "compta-0123456789abcdef-manuelle-20000101-000000-99.kcs.partiel-journal";
const CHEMIN_MAX: usize = 259;
/// Ordre réel des sauvegardes automatiques, à côté du réglage.
const FICHIER_ORDRE: &str = "sauvegarde.ordre";
const FORMAT_DATE: &str = "%Y%m%d-%H%M%S";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reglage {
    /// Dossier propre à cette entreprise.
    pub dossier: PathBuf,
    /// Faux si le mot de passe a été protégé pour un autre compte Windows : il
    /// est à choisir de nouveau, la sauvegarde ne se fait pas.
    pub mot_de_passe_present: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    Automatique,
    Manuelle,
}

impl Genre {
    fn code(self) -> &'static str {
        match self {
            Genre::Automatique => "auto",
            Genre::Manuelle => "manuelle",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoSauvegarde {
    pub chemin: PathBuf,
    /// Heure locale, lue dans le nom du fichier.
    pub date: NaiveDateTime,
    pub genre: Genre,
    pub taille: u64,
}

fn horodatage() -> String {
    #[cfg(test)]
    if let Some(fausse) = crate::essais::date_fausse() {
        return fausse.into();
    }
    Local::now().format(FORMAT_DATE).to_string()
}

/// Vrai seulement si l'absence est certaine : une erreur d'accès n'autorise
/// jamais à écraser.
fn libre(chemin: &Path) -> bool {
    matches!(chemin.try_exists(), Ok(false))
}

/// Raison sociale réduite à ce qu'un nom de dossier Windows accepte.
fn assainir(nom: &str) -> String {
    let propre: String = nom
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(60)
        .collect();
    propre.trim_matches([' ', '.']).to_string()
}

/// Forme réelle (liens, noms courts) du plus long début existant, puis le
/// reste, le tout en minuscules : Windows ne distingue pas la casse.
fn canonique(chemin: &Path) -> PathBuf {
    let reel = chemin
        .ancestors()
        .find_map(|a| Some((a, fs::canonicalize(a).ok()?)))
        .map(|(a, c)| c.join(chemin.strip_prefix(a).unwrap_or(Path::new(""))));
    let texte = reel.unwrap_or_else(|| chemin.to_path_buf());
    PathBuf::from(texte.to_string_lossy().to_lowercase())
}

fn en_hexa(octets: &[u8]) -> String {
    octets.iter().map(|o| format!("{o:02x}")).collect()
}

fn depuis_hexa(texte: &str) -> Option<Vec<u8>> {
    if !texte.len().is_multiple_of(2) {
        return None;
    }
    (0..texte.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(texte.get(i..i + 2)?, 16).ok())
        .collect()
}

fn verifier_longueur(mot_de_passe: &str) -> Resultat<()> {
    if mot_de_passe.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE {
        return Err(refus(
            "Le mot de passe de la sauvegarde doit compter au moins {} caractères.",
            &[&LONGUEUR_MIN_MOT_DE_PASSE],
        ));
    }
    Ok(())
}

/// Copie par l'API de sauvegarde en ligne, par pas, annulable.
fn copier(source: &Connection, cible: &mut Connection, suivi: &Suivi<'_>) -> Resultat<()> {
    #[cfg(test)]
    crate::essais::limiter(cible);
    let copie = Backup::new(source, cible)?;
    let mut occupe = 0;
    loop {
        let pas = copie.step(256)?;
        let avance = copie.progress();
        let total = avance.pagecount.max(0) as u64;
        suivi.etape(total - (avance.remaining.max(0) as u64).min(total), total)?;
        match pas {
            StepResult::Done => return Ok(()),
            StepResult::More => occupe = 0,
            _ if occupe < 500 => {
                occupe += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => return Err(refus("La base est occupée : réessayez.", &[])),
        }
    }
}

/// Écrit la sauvegarde sous un nom provisoire, puis la renomme : un échec ou
/// une annulation ne laisse pas de fichier.
fn ecrire_copie(
    conn: &Connection,
    destination: &Path,
    mot_de_passe: &str,
    suivi: &Suivi<'_>,
) -> Resultat<()> {
    verifier_longueur(mot_de_passe)?;
    let partiel = avec_suffixe(destination, ".partiel");
    let _ = fs::remove_file(&partiel);
    let ecrit = (|| -> Resultat<()> {
        let mut cible = Connection::open(&partiel)?;
        chiffrement::appliquer_cle(&cible, mot_de_passe)?;
        copier(conn, &mut cible, suivi)?;
        // Journal classique : une sauvegarde s'ouvre sans fichiers à côté.
        cible.pragma_update(None, "journal_mode", "DELETE")?;
        cible.close().map_err(|(_, e)| Erreur::Sqlite(e))?;
        crate::coupure("sauvegarde_avant_renommage");
        fs::rename(&partiel, destination)?;
        crate::coupure("sauvegarde_apres_renommage");
        Ok(())
    })();
    if ecrit.is_err() {
        let _ = fs::remove_file(&partiel);
    }
    ecrit
}

/// URI `file:` avec `immutable=1` : rien n'est écrit à côté de la sauvegarde.
fn uri_immuable(chemin: &Path) -> Option<String> {
    let texte = chemin.to_str()?;
    let mut uri = String::from("file:");
    if texte.starts_with(r"\\") {
        // Partage réseau : autorité vide, le serveur fait partie du chemin.
        uri.push_str("//");
    } else if !texte.starts_with(['/', '\\']) {
        uri.push_str("///");
    }
    for c in texte.chars() {
        match c {
            '\\' => uri.push('/'),
            '%' | '?' | '#' | ' ' => uri.push_str(&format!("%{:02X}", c as u32)),
            autre => uri.push(autre),
        }
    }
    uri.push_str("?immutable=1");
    Some(uri)
}

fn ouvrir_sauvegarde(chemin: &Path, mot_de_passe: &str) -> Resultat<Connection> {
    if !chemin.is_file() {
        return Err(refus("Sauvegarde introuvable : {}.", &[&chemin.display()]));
    }
    let conn = match uri_immuable(chemin) {
        Some(uri) => Connection::open_with_flags(
            uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?,
        None => Connection::open_with_flags(chemin, OpenFlags::SQLITE_OPEN_READ_ONLY)?,
    };
    chiffrement::appliquer_cle(&conn, mot_de_passe).map_err(|e| match e {
        Erreur::BaseIndechiffrable => refus(
            "La sauvegarde ne s'ouvre pas : mot de passe incorrect ou fichier endommagé.",
            &[],
        ),
        autre => autre,
    })?;
    Ok(conn)
}

/// Genre, date et rang d'un nom `compta-<identifiant>-<genre>-<date>[-rang]`.
fn analyser_nom(nom: &str, identifiant: &str) -> Option<(Genre, NaiveDateTime, u32)> {
    let corps = nom
        .strip_suffix(".kcs")?
        .strip_prefix("compta-")?
        .strip_prefix(identifiant)?
        .strip_prefix('-')?;
    let (genre, reste) = [Genre::Automatique, Genre::Manuelle]
        .into_iter()
        .find_map(|g| Some((g, corps.strip_prefix(g.code())?.strip_prefix('-')?)))?;
    let date = NaiveDateTime::parse_from_str(reste.get(..15)?, FORMAT_DATE).ok()?;
    let rang = match reste.get(15..)? {
        "" => 1,
        suite => suite.strip_prefix('-')?.parse().ok()?,
    };
    Some((genre, date, rang))
}

/// Copies à moitié écrites d'un arrêt brutal. Celle qu'un autre programme tient
/// ouverte refuse de partir : elle reste.
fn retirer_partiels(dossier: &Path, identifiant: &str) {
    let debut = format!("compta-{identifiant}-");
    for entree in fs::read_dir(dossier).into_iter().flatten().flatten() {
        let nom = entree.file_name();
        let nom = nom.to_string_lossy();
        if nom.starts_with(&debut) && nom.contains(".kcs.partiel") {
            let _ = fs::remove_file(entree.path());
        }
    }
}

/// Sauvegardes d'une entreprise, la plus récente d'abord.
pub fn liste_sauvegardes(dossier: &Path, identifiant: &str) -> Resultat<Vec<InfoSauvegarde>> {
    let entrees = match fs::read_dir(dossier) {
        Ok(entrees) => entrees,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut trouvees = Vec::new();
    for entree in entrees {
        let entree = entree?;
        let Some((genre, date, rang)) = entree
            .file_name()
            .to_str()
            .and_then(|n| analyser_nom(n, identifiant))
        else {
            continue;
        };
        let meta = entree.metadata()?;
        if meta.is_file() {
            let info = InfoSauvegarde {
                chemin: entree.path(),
                date,
                genre,
                taille: meta.len(),
            };
            trouvees.push((info, rang));
        }
    }
    trouvees.sort_by(|(a, ra), (b, rb)| (b.date, rb).cmp(&(a.date, ra)));
    Ok(trouvees.into_iter().map(|(info, _)| info).collect())
}

/// Une sauvegarde trouvée sans connaître d'avance son dossier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SauvegardeTrouvee {
    pub identifiant: String,
    /// Raison sociale lue dans le nom du dossier qui la range ; vide sinon.
    pub entreprise: String,
    pub info: InfoSauvegarde,
}

/// Identifiant et détails d'un fichier, s'il porte le nom d'une sauvegarde.
fn reconnaitre(chemin: &Path) -> Option<(SauvegardeTrouvee, u32)> {
    let nom = chemin.file_name()?.to_str()?;
    let identifiant = nom.strip_prefix("compta-")?.get(..16)?;
    if !identifiant_valide(identifiant) {
        return None;
    }
    let (genre, date, rang) = analyser_nom(nom, identifiant)?;
    let meta = fs::metadata(chemin).ok().filter(|m| m.is_file())?;
    let entreprise = chemin
        .parent()
        .and_then(Path::file_name)
        .and_then(|d| d.to_str())
        .and_then(|d| d.strip_suffix(&format!("({identifiant})")))
        .map_or_else(String::new, |d| d.trim().to_string());
    let trouvee = SauvegardeTrouvee {
        identifiant: identifiant.into(),
        entreprise,
        info: InfoSauvegarde {
            chemin: chemin.to_path_buf(),
            date,
            genre,
            taille: meta.len(),
        },
    };
    Some((trouvee, rang))
}

/// Sauvegardes d'un dossier et de ses sous-dossiers directs (un par
/// entreprise), la plus récente d'abord. Sert à restaurer sur un poste où
/// aucun dossier n'est connu. Un sous-dossier illisible est passé.
pub fn chercher_sauvegardes(racine: &Path) -> Resultat<Vec<SauvegardeTrouvee>> {
    let mut trouvees = Vec::new();
    for entree in fs::read_dir(racine)? {
        let chemin = entree?.path();
        if chemin.is_dir() {
            let dedans = fs::read_dir(&chemin).into_iter().flatten().flatten();
            trouvees.extend(dedans.filter_map(|e| reconnaitre(&e.path())));
        } else {
            trouvees.extend(reconnaitre(&chemin));
        }
    }
    trouvees.sort_by(|(a, ra), (b, rb)| (b.info.date, rb).cmp(&(a.info.date, ra)));
    Ok(trouvees.into_iter().map(|(t, _)| t).collect())
}

/// Ce que la base en place perd si la sauvegarde la remplace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pertes {
    /// Aucun dossier de cette entreprise sur ce poste : rien à perdre.
    DossierAbsent,
    /// La base en place ne se lit pas : ses pertes ne se comptent pas.
    Illisibles,
    /// Écritures validées et brouillards que la sauvegarde n'a pas.
    Comptees {
        ecritures: usize,
        brouillards: usize,
    },
}

/// Ce que contient une sauvegarde, lu avant de demander confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApercuRestauration {
    pub identifiant: String,
    pub raison_sociale: String,
    pub pertes: Pertes,
}

/// Vrai si la base ou sa clé sont perdues pour de bon, et non tenues ou
/// inaccessibles pour un moment.
fn abimee(erreur: &Erreur) -> bool {
    match erreur {
        Erreur::CleIntrouvable
        | Erreur::CleAutreCompte
        | Erreur::CleEndommagee
        | Erreur::BaseIndechiffrable => true,
        Erreur::Sqlite(e) => matches!(
            e.sqlite_error_code(),
            None | Some(ErrorCode::Unknown | ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        ),
        _ => false,
    }
}

type Brouillard = (i64, String, String);

fn brouillards(conn: &Connection) -> Resultat<HashSet<Brouillard>> {
    let brouillards = conn
        .prepare("SELECT id, contenu, modifie_le FROM brouillon")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(brouillards)
}

impl Dossier {
    /// Restaurer depuis un dossier ouvert est réservé à l'administrateur, relu
    /// en base : une ancienne sauvegarde rend les anciens rôles et comptes.
    pub fn exiger_restauration(&self, acteur: &Utilisateur) -> Resultat<()> {
        let relu = exiger(&self.conn, acteur, Droit::Sauvegarder)?;
        if relu.role != Role::Administrateur {
            return Err(refus(
                "Seul un administrateur restaure une sauvegarde.",
                &[],
            ));
        }
        Ok(())
    }

    fn fichier_reglage(&self) -> PathBuf {
        self.chemin.with_file_name(FICHIER_REGLAGE)
    }

    /// Réglage des sauvegardes, absent tant qu'il n'a pas été choisi. Le mot
    /// de passe ne sort pas du stockage.
    pub fn reglage_sauvegarde(&self) -> Resultat<Option<Reglage>> {
        Ok(self.lire_reglage()?.map(|(dossier, mdp)| Reglage {
            dossier,
            mot_de_passe_present: mdp.is_some(),
        }))
    }

    fn lire_reglage(&self) -> Resultat<Option<(PathBuf, Option<String>)>> {
        let texte = match fs::read_to_string(self.fichier_reglage()) {
            Ok(texte) => texte,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let abime = || {
            refus(
                "Le réglage des sauvegardes est abîmé : choisissez à nouveau le dossier et le mot de passe.",
                &[],
            )
        };
        let brut: Value = serde_json::from_str(&texte).map_err(|_| abime())?;
        let dossier = brut["dossier"].as_str().ok_or_else(abime)?;
        Ok(Some({
            let mot_de_passe = brut["mot_de_passe"]
                .as_str()
                .and_then(depuis_hexa)
                .and_then(|p| dpapi::deproteger(&p))
                .and_then(|o| String::from_utf8(o).ok());
            (PathBuf::from(dossier), mot_de_passe)
        }))
    }

    /// Choisit l'emplacement et le mot de passe des sauvegardes. Un dossier au
    /// nom de l'entreprise y est créé : deux entreprises ne le partagent
    /// jamais. Rend ce dossier.
    pub fn regler_sauvegarde(
        &mut self,
        acteur: &Utilisateur,
        emplacement: &Path,
        mot_de_passe: &str,
    ) -> Resultat<PathBuf> {
        let relu = exiger(&self.conn, acteur, Droit::Sauvegarder)?;
        verifier_longueur(mot_de_passe)?;
        if !emplacement.is_absolute() {
            return Err(refus(
                "Le dossier des sauvegardes doit être un chemin complet.",
                &[],
            ));
        }
        // Toutes les données des dossiers, sous leur forme réelle et sans casse.
        let donnees = self.chemin.parent().and_then(Path::parent);
        if donnees.is_some_and(|d| canonique(emplacement).starts_with(canonique(d))) {
            return Err(refus(
                "Les sauvegardes ne se rangent pas dans le dossier des données.",
                &[],
            ));
        }
        let nom = assainir(&self.lire_fiche()?.raison_sociale);
        let dossier = emplacement.join(format!("{nom} ({})", self.identifiant).trim_start());
        let texte = dossier.to_str().ok_or_else(|| {
            refus(
                "Le dossier des sauvegardes contient des caractères non pris en charge.",
                &[],
            )
        })?;
        // SQLite n'ouvre pas au-delà de 259 caractères : le dire ici plutôt que
        // de manquer chaque sauvegarde.
        if cfg!(windows) && texte.encode_utf16().count() + 1 + NOM_LE_PLUS_LONG.len() > CHEMIN_MAX {
            return Err(refus(
                "Le chemin du dossier des sauvegardes est trop long : choisissez un emplacement plus proche de la racine du disque.",
                &[],
            ));
        }
        // Un réglage abîmé se remplace : il n'empêche pas d'en choisir un autre.
        let avant = self.lire_reglage().ok().flatten();
        fs::create_dir_all(&dossier)?;
        let protege = dpapi::proteger(mot_de_passe.as_bytes())
            .ok_or_else(|| refus("Protection du mot de passe par Windows impossible.", &[]))?;
        let reglage = json!({ "dossier": texte, "mot_de_passe": en_hexa(&protege) });
        let fichier = self.fichier_reglage();
        let provisoire = avec_suffixe(&fichier, ".nouveau");
        ecrire_durablement(&provisoire, reglage.to_string().as_bytes())?;
        fs::rename(&provisoire, &fichier)?;
        journaliser(
            &self.conn,
            &relu.identifiant,
            ("sauvegarde", &self.identifiant, "reglage"),
            avant.map(|(ancien, _)| json!({ "dossier": ancien.to_string_lossy() })),
            Some(json!({ "dossier": texte })),
        )?;
        Ok(dossier)
    }

    fn sauvegarder_genre(&self, genre: Genre, suivi: &Suivi<'_>) -> Resultat<Option<PathBuf>> {
        let Some((dossier, Some(mot_de_passe))) = self.lire_reglage()? else {
            return Ok(None);
        };
        fs::create_dir_all(&dossier)?;
        retirer_partiels(&dossier, &self.identifiant);
        let racine = format!(
            "compta-{}-{}-{}",
            self.identifiant,
            genre.code(),
            horodatage()
        );
        // Deux sauvegardes dans la même seconde : jamais un rang libéré par la
        // rotation, l'ordre des noms reste celui des sauvegardes.
        let rang = liste_sauvegardes(&dossier, &self.identifiant)?
            .iter()
            .filter_map(|s| {
                let nom = s.chemin.file_name()?.to_str()?;
                let reste = nom.strip_prefix(&racine)?.strip_suffix(".kcs")?;
                reste.strip_prefix('-').map_or(Some(1), |n| n.parse().ok())
            })
            .max()
            .map_or(1, |r: u32| r + 1);
        let nom = match rang {
            1 => format!("{racine}.{EXTENSION}"),
            _ => format!("{racine}-{rang}.{EXTENSION}"),
        };
        let chemin = dossier.join(nom);
        ecrire_copie(&self.conn, &chemin, &mot_de_passe, suivi)?;
        Ok(Some(chemin))
    }

    /// Ne garde que les dernières automatiques, dans l'ordre où elles ont été
    /// faites : la date du poste peut avoir été fausse.
    fn tourner(&self, dossier: &Path, faite: &Path) -> Resultat<()> {
        let autos: Vec<InfoSauvegarde> = liste_sauvegardes(dossier, &self.identifiant)?
            .into_iter()
            .filter(|s| s.genre == Genre::Automatique)
            .collect();
        // Sans l'ordre, dans le doute, rien ne part.
        let Ok(ordre) = self.noter_ordre(faite, &autos) else {
            return Ok(());
        };
        let nom = |s: &InfoSauvegarde| s.chemin.file_name()?.to_str().map(String::from);
        let connues = ordre
            .iter()
            .rev()
            .filter_map(|n| autos.iter().find(|s| nom(s).as_ref() == Some(n)));
        // D'un autre poste partageant le dossier, ou d'avant le suivi : elle ne
        // part que datée d'avant toutes les connues.
        let premiere = connues.clone().map(|s| s.date).min();
        let inconnues = autos.iter().filter(|s| {
            nom(s).is_some_and(|n| !ordre.contains(&n)) && premiere.is_some_and(|d| s.date < d)
        });
        for ancienne in connues
            .chain(inconnues)
            .filter(|s| s.chemin != faite)
            .skip(AUTOMATIQUES_GARDEES - 1)
        {
            // Tenue par un autre programme : elle partira une prochaine fois,
            // la sauvegarde faite reste réussie.
            let _ = fs::remove_file(&ancienne.chemin);
        }
        Ok(())
    }

    /// Ajoute `faite` à la fin de l'ordre et oublie les fichiers disparus.
    fn noter_ordre(&self, faite: &Path, autos: &[InfoSauvegarde]) -> std::io::Result<Vec<String>> {
        let fichier = self.chemin.with_file_name(FICHIER_ORDRE);
        // Abîmé, il se réécrit : les lignes illisibles ne nomment aucun fichier.
        let texte = match fs::read(&fichier) {
            Ok(octets) => String::from_utf8_lossy(&octets).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let presentes: HashSet<&str> = autos
            .iter()
            .filter_map(|s| s.chemin.file_name()?.to_str())
            .collect();
        let neuve = faite
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let mut ordre: Vec<String> = texte
            .lines()
            .filter(|n| *n != neuve && presentes.contains(n))
            .map(String::from)
            .collect();
        ordre.push(neuve.into());
        let provisoire = avec_suffixe(&fichier, ".nouveau");
        ecrire_durablement(&provisoire, ordre.join("\n").as_bytes())?;
        fs::rename(&provisoire, &fichier)?;
        Ok(ordre)
    }

    /// Sauvegarde à la demande, hors de la rotation des automatiques.
    pub fn sauvegarder(&mut self, acteur: &Utilisateur, suivi: &Suivi<'_>) -> Resultat<PathBuf> {
        let relu = exiger(&self.conn, acteur, Droit::Sauvegarder)?;
        let chemin = self
            .sauvegarder_genre(Genre::Manuelle, suivi)?
            .ok_or_else(|| refus("Aucun mot de passe de sauvegarde n'est choisi.", &[]))?;
        journaliser(
            &self.conn,
            &relu.identifiant,
            ("sauvegarde", &self.identifiant, "sauvegarde_manuelle"),
            None,
            Some(json!({ "fichier": chemin.file_name().and_then(|n| n.to_str()) })),
        )?;
        Ok(chemin)
    }

    /// Sauvegarde de fermeture, sans contrôle de droit : une action du
    /// logiciel. `None` si rien n'est réglé.
    pub fn sauvegarde_automatique(&self, suivi: &Suivi<'_>) -> Resultat<Option<PathBuf>> {
        let chemin = self.sauvegarder_genre(Genre::Automatique, suivi)?;
        if let Some(faite) = chemin.as_deref()
            && let Some(dossier) = faite.parent()
        {
            self.tourner(dossier, faite)?;
        }
        Ok(chemin)
    }
}

impl Depot {
    /// Ouvre la sauvegarde (le mot de passe est donc vérifié) et compte ce que
    /// sa restauration retirerait de la base en place. N'écrit rien.
    pub fn apercu_restauration(
        &self,
        sauvegarde: &Path,
        mot_de_passe: &str,
        attendu: Option<&str>,
    ) -> Resultat<ApercuRestauration> {
        let source = ouvrir_sauvegarde(sauvegarde, mot_de_passe)?;
        let pas_une = |_| refus("Ce fichier n'est pas une sauvegarde d'un dossier.", &[]);
        let (identifiant, raison_sociale): (String, String) = source
            .query_row("SELECT identifiant, raison_sociale FROM dossier", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(pas_une)?;
        if !identifiant_valide(&identifiant) || attendu.is_some_and(|a| a != identifiant) {
            return Err(refus("Cette sauvegarde est celle d'un autre dossier.", &[]));
        }
        let chemin = self.chemin_base(&identifiant)?;
        reparer_echange(&chemin);
        // Un échange resté inachevé : ne pas annoncer que rien n'est là.
        if !chemin.try_exists()?
            && avec_suffixe(&chemin, ".restauration").try_exists()?
            && avec_suffixe(&chemin, TEMOIN_ECHANGE).try_exists()?
            && a_une_mise_de_cote(&chemin)
        {
            return Err(refus(
                "Une restauration interrompue n'a pas pu être réparée : fermez les autres programmes, puis recommencez.",
                &[],
            ));
        }
        let pertes = if chemin.try_exists()? {
            let compter = || -> Resultat<Pertes> {
                let cle = chiffrement::cle(&chiffrement::chemin_cle(&chemin), false)?;
                let conn = Connection::open_with_flags(&chemin, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
                chiffrement::appliquer_cle(&conn, &cle)?;
                Ok(Pertes::Comptees {
                    ecritures: maillons(&conn)?.difference(&maillons(&source)?).count(),
                    brouillards: brouillards(&conn)?
                        .difference(&brouillards(&source)?)
                        .count(),
                })
            };
            match compter() {
                Ok(pertes) => pertes,
                Err(e) if abimee(&e) => Pertes::Illisibles,
                // Fichier tenu ou inaccessible : ses pertes se compteront.
                Err(e) => return Err(e),
            }
        } else {
            Pertes::DossierAbsent
        };
        Ok(ApercuRestauration {
            identifiant,
            raison_sociale,
            pertes,
        })
    }

    /// Restaure une sauvegarde dans son dossier, qu'il existe encore ou non.
    /// Le dossier doit être fermé. `attendu` refuse la sauvegarde d'une autre
    /// entreprise. Rend l'identifiant du dossier.
    ///
    /// La base restaurée est préparée à part et vérifiée (intégrité,
    /// structure, chaîne et tête) avant tout échange.
    pub fn restaurer(
        &self,
        sauvegarde: &Path,
        mot_de_passe: &str,
        attendu: Option<&str>,
        suivi: &Suivi<'_>,
    ) -> Resultat<String> {
        let source = ouvrir_sauvegarde(sauvegarde, mot_de_passe)?;
        let identifiant: String = source
            .query_row("SELECT identifiant FROM dossier", [], |r| r.get(0))
            .map_err(|_| refus("Ce fichier n'est pas une sauvegarde d'un dossier.", &[]))?;
        if !identifiant_valide(&identifiant) || attendu.is_some_and(|a| a != identifiant) {
            return Err(refus("Cette sauvegarde est celle d'un autre dossier.", &[]));
        }
        let chemin = self.chemin_base(&identifiant)?;
        fs::create_dir_all(self.repertoire(&identifiant)?)?;
        // La clé se lit après la réparation, qui peut la changer.
        // Un échange inachevé se répare d'abord ; un témoin resté d'un échange
        // achevé ne doit pas servir à la coupure suivante.
        reparer_echange(&chemin);
        if matches!(chemin.try_exists(), Ok(true)) || libre(&avec_suffixe(&chemin, ".restauration"))
        {
            let _ = fs::remove_file(avec_suffixe(&chemin, TEMOIN_ECHANGE));
        }
        let fichier_cle = chiffrement::chemin_cle(&chemin);
        let (cle, nouvelle_cle) = match chiffrement::cle(&fichier_cle, false) {
            Ok(cle) => (cle, None),
            Err(Erreur::CleIntrouvable | Erreur::CleAutreCompte | Erreur::CleEndommagee) => {
                let (cle, protegee) = chiffrement::nouvelle_cle()?;
                (cle, Some(protegee))
            }
            Err(e) => return Err(e),
        };
        let preparee = avec_suffixe(&chemin, ".restauration");
        for annexe in ["", "-wal", "-shm", "-journal"] {
            let _ = fs::remove_file(avec_suffixe(&preparee, annexe));
        }
        // La base courante, si sa clé la lit : on note ce qu'elle perd et on
        // replie son journal WAL pour que le fichier mis de côté soit entier.
        let courante = match nouvelle_cle {
            None => replier(&chemin, &cle),
            Some(_) => None,
        };
        let echange = preparer(
            &source,
            &preparee,
            &cle,
            sauvegarde,
            courante.as_ref(),
            suivi,
        )
        .and_then(|()| echanger(&chemin, &preparee, nouvelle_cle.as_deref()));
        // Sans base en place, la préparée dit à la réparation que l'échange est
        // inachevé.
        if echange.is_err() && matches!(chemin.try_exists(), Ok(true)) {
            let _ = fs::remove_file(&preparee);
        }
        echange.map(|()| identifiant)
    }
}

type Maillon = (i64, Vec<u8>);

fn maillons(conn: &Connection) -> Resultat<HashSet<Maillon>> {
    let maillons = conn
        .prepare("SELECT rang, empreinte FROM ecriture")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(maillons)
}

/// Replie le WAL dans la base courante et rend ses maillons ; `None` si elle
/// n'existe pas ou ne se lit pas.
fn replier(chemin: &Path, cle: &str) -> Option<HashSet<Maillon>> {
    let conn = Connection::open_with_flags(chemin, OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
    chiffrement::appliquer_cle(&conn, cle).ok()?;
    // Sans effet si la base est ouverte ailleurs : le WAL suit alors la base.
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    maillons(&conn).ok()
}

/// Copie la sauvegarde sous la clé du poste, la vérifie et note la restauration.
fn preparer(
    source: &Connection,
    preparee: &Path,
    cle: &str,
    sauvegarde: &Path,
    courante: Option<&HashSet<Maillon>>,
    suivi: &Suivi<'_>,
) -> Resultat<()> {
    {
        let mut cible = Connection::open(preparee)?;
        chiffrement::appliquer_cle(&cible, cle)?;
        copier(source, &mut cible, suivi)?;
        if chiffrement::comptes_par_table(source)? != chiffrement::comptes_par_table(&cible)? {
            return Err(refus(
                "La base restaurée ne contient pas les mêmes données que la sauvegarde.",
                &[],
            ));
        }
    }
    let conn = base::ouvrir_avec_cle(preparee, cle)?;
    base::verifier_base(&conn)?;
    let chaine = reprendre(&conn, suivi);
    if suivi.annule() {
        return Err(Erreur::Annule);
    }
    chaine?;
    // Une pièce jointe altérée ne revient pas sans le dire.
    crate::pieces::verifier_pieces_jointes(&conn)?;
    let retirees = match courante {
        Some(avant) => Some(avant.difference(&maillons(&conn)?).count()),
        None => None,
    };
    // Aucun compte n'est connecté pendant une restauration.
    let auteur = std::env::var("USERNAME").unwrap_or_else(|_| "inconnu".into());
    journaliser(
        &conn,
        &format!("Windows : {auteur}"),
        ("sauvegarde", "", "restauration"),
        None,
        Some(json!({
            "fichier": sauvegarde.file_name().and_then(|n| n.to_str()),
            "ecritures_retirees": retirees,
        })),
    )?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    conn.close().map_err(|(_, e)| Erreur::Sqlite(e))
}

/// Suffixe du petit fichier qui, pendant l'échange, nomme la mise de côté.
const TEMOIN_ECHANGE: &str = ".echange";

/// Après un arrêt entre les renommages de `echanger`, la base manque : la mise
/// de côté que nomme le témoin reprend sa place, avec son journal et sa clé.
/// La base préparée n'a alors pas pris la sienne ; sans elle ou sans témoin,
/// rien ne bouge. Aucun fichier présent n'est écrasé.
pub(crate) fn reparer_echange(chemin: &Path) {
    let preparee = avec_suffixe(chemin, ".restauration");
    if !libre(chemin) || !preparee.is_file() {
        return;
    }
    let temoin = avec_suffixe(chemin, TEMOIN_ECHANGE);
    let Ok(suffixe) = fs::read_to_string(&temoin) else {
        return;
    };
    let cote = avec_suffixe(chemin, &suffixe);
    if !suffixe.starts_with(".avant-restauration-") || !cote.is_file() {
        return;
    }
    let fichier_cle = chiffrement::chemin_cle(chemin);
    // La clé d'abord, la base en dernier : une reprise interrompue se rejoue.
    let cle_cote = avec_suffixe(&fichier_cle, &suffixe);
    match cle_cote.try_exists() {
        Ok(false) => {}
        Ok(true) => {
            // La clé neuve est rangée à côté, jamais écrasée.
            if !libre(&fichier_cle) {
                let ecartee = avec_suffixe(&fichier_cle, &format!(".abandonnee{suffixe}"));
                if !libre(&ecartee) || fs::rename(&fichier_cle, &ecartee).is_err() {
                    return;
                }
            }
            if fs::rename(&cle_cote, &fichier_cle).is_err() {
                return;
            }
        }
        Err(_) => return,
    }
    for annexe in ["-wal", "-shm"] {
        let (de, vers) = (avec_suffixe(&cote, annexe), avec_suffixe(chemin, annexe));
        if de.exists() && (!libre(&vers) || fs::rename(&de, &vers).is_err()) {
            return;
        }
    }
    if fs::rename(&cote, chemin).is_ok() {
        let _ = fs::remove_file(preparee);
        let _ = fs::remove_file(temoin);
    }
}

fn occupe_refuse(chemin: &Path) -> Resultat<()> {
    if libre(chemin) {
        return Ok(());
    }
    Err(refus(
        "Restauration interrompue : {} existe encore.",
        &[&chemin.display()],
    ))
}

/// Vrai si le témoin nomme une base mise de côté qui est là.
fn a_une_mise_de_cote(chemin: &Path) -> bool {
    fs::read_to_string(avec_suffixe(chemin, TEMOIN_ECHANGE))
        .is_ok_and(|suffixe| !libre(&avec_suffixe(chemin, &suffixe)))
}

/// Met la base courante de côté et la préparée à sa place ; un échec remet tout.
fn echanger(chemin: &Path, preparee: &Path, nouvelle_cle: Option<&[u8]>) -> Resultat<()> {
    let fichier_cle = chiffrement::chemin_cle(chemin);
    // Le WAL et le SHM prennent le nom de la base mise de côté suivi de -wal et
    // -shm : SQLite les lui rattache.
    let racine = format!(".avant-restauration-{}", Local::now().format(FORMAT_DATE));
    let deplacements = |suffixe: &str| {
        let cote = avec_suffixe(chemin, suffixe);
        let mut d = vec![
            (chemin.to_path_buf(), cote.clone()),
            (avec_suffixe(chemin, "-wal"), avec_suffixe(&cote, "-wal")),
            (avec_suffixe(chemin, "-shm"), avec_suffixe(&cote, "-shm")),
        ];
        if nouvelle_cle.is_some() {
            d.push((fichier_cle.clone(), avec_suffixe(&fichier_cle, suffixe)));
        }
        d
    };
    // Un suffixe libre pour tous : rename remplacerait sans prévenir.
    let mut suffixe = racine.clone();
    let mut rang = 2;
    while deplacements(&suffixe).iter().any(|(_, vers)| !libre(vers)) {
        if rang > 1_000 {
            return Err(refus(
                "Restauration impossible : dossier inaccessible.",
                &[],
            ));
        }
        suffixe = format!("{racine}-{rang}");
        rang += 1;
    }
    let temoin = avec_suffixe(chemin, TEMOIN_ECHANGE);
    ecrire_durablement(&temoin, suffixe.as_bytes())?;
    let mut ecartes: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut cle_ecrite = false;
    let echange = (|| -> Resultat<()> {
        for (rang, (fichier, destination)) in deplacements(&suffixe).into_iter().enumerate() {
            if fichier.try_exists()? {
                fs::rename(&fichier, &destination)?;
                ecartes.push((fichier, destination));
                crate::coupure(&format!("echange_{rang}"));
            }
        }
        if let Some(protegee) = nouvelle_cle {
            occupe_refuse(&fichier_cle)?;
            cle_ecrite = true;
            ecrire_durablement(&fichier_cle, protegee)?;
            crate::coupure("echange_cle");
        }
        occupe_refuse(chemin)?;
        fs::rename(preparee, chemin)?;
        crate::coupure("echange_fait");
        Ok(())
    })();
    if let Err(e) = echange {
        // Jamais la clé d'origine, restée en place si rien ne l'a écartée.
        if cle_ecrite {
            let _ = fs::remove_file(&fichier_cle);
        }
        let mut restes = Vec::new();
        for (origine, destination) in ecartes.iter().rev() {
            if !libre(origine) || fs::rename(destination, origine).is_err() {
                restes.push(destination.display().to_string());
            }
        }
        if !restes.is_empty() {
            return Err(refus(
                "Restauration interrompue : {} ; fichiers à remettre en place à la main : {}.",
                &[&e, &restes.join(", ")],
            ));
        }
        let _ = fs::remove_file(&temoin);
        return Err(e);
    }
    let _ = fs::remove_file(&temoin);
    Ok(())
}
