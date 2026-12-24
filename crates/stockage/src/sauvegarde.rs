//! Sauvegardes et restauration, un dossier de sauvegarde par entreprise.
//! Adapté de Kadenz (`crates/stockage/src/sauvegarde.rs` et `lib.rs`, commit
//! 8afeb41) : noms et extension propres à ce produit, identifiant du dossier
//! dans le nom, chaîne vérifiée avant tout échange.
//!
//! La restauration ne supprime rien : l'ancienne base (et l'ancienne clé si
//! elle est illisible) est renommée `.avant-restauration-<horodatage>`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{Local, NaiveDateTime};
use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::audit::journaliser;
use crate::base;
use crate::chiffrement::{self, avec_suffixe, dpapi};
use crate::comptes::{LONGUEUR_MIN_MOT_DE_PASSE, Utilisateur, exiger};
use crate::dossier::{Depot, Dossier, identifiant_valide};
use crate::droits::Droit;
use crate::ecritures::reprendre;
use crate::erreur::{Erreur, Resultat, refus};
use crate::suivi::Suivi;

/// Nombre de sauvegardes automatiques conservées.
pub const AUTOMATIQUES_GARDEES: usize = 10;
const EXTENSION: &str = "kcs";
const FICHIER_REGLAGE: &str = "sauvegarde.reglage";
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

/// Raison sociale réduite à ce qu'un nom de dossier Windows accepte.
fn assainir(nom: &str) -> String {
    let propre: String = nom
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(60)
        .collect();
    propre.trim_matches([' ', '.']).to_string()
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
        fs::rename(&partiel, destination)?;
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
    if !texte.starts_with(['/', '\\']) {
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
    chiffrement::appliquer_cle(&conn, mot_de_passe).map_err(|_| {
        refus(
            "La sauvegarde ne s'ouvre pas : mot de passe incorrect ou fichier endommagé.",
            &[],
        )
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

impl Dossier {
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
        let brut: Value = serde_json::from_str(&texte).unwrap_or_default();
        Ok(brut["dossier"].as_str().map(|dossier| {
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
        let relu = exiger(&self.conn, acteur.id, Droit::Sauvegarder)?;
        verifier_longueur(mot_de_passe)?;
        if !emplacement.is_absolute() {
            return Err(refus(
                "Le dossier des sauvegardes doit être un chemin complet.",
                &[],
            ));
        }
        if self
            .chemin
            .parent()
            .is_some_and(|donnees| emplacement.starts_with(donnees))
        {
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
        fs::create_dir_all(&dossier)?;
        let protege = dpapi::proteger(mot_de_passe.as_bytes())
            .ok_or_else(|| refus("Protection du mot de passe par Windows impossible.", &[]))?;
        let reglage = json!({ "dossier": texte, "mot_de_passe": en_hexa(&protege) });
        let fichier = self.fichier_reglage();
        let provisoire = avec_suffixe(&fichier, ".nouveau");
        fs::write(&provisoire, reglage.to_string())?;
        fs::rename(&provisoire, &fichier)?;
        journaliser(
            &self.conn,
            &relu.identifiant,
            ("sauvegarde", &self.identifiant, "reglage"),
            None,
            Some(json!({ "dossier": texte })),
        )?;
        Ok(dossier)
    }

    fn sauvegarder_genre(&self, genre: Genre, suivi: &Suivi<'_>) -> Resultat<Option<PathBuf>> {
        let Some((dossier, Some(mot_de_passe))) = self.lire_reglage()? else {
            return Ok(None);
        };
        fs::create_dir_all(&dossier)?;
        let racine = format!(
            "compta-{}-{}-{}",
            self.identifiant,
            genre.code(),
            Local::now().format(FORMAT_DATE)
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

    /// Sauvegarde à la demande, hors de la rotation des automatiques.
    pub fn sauvegarder(&mut self, acteur: &Utilisateur, suivi: &Suivi<'_>) -> Resultat<PathBuf> {
        let relu = exiger(&self.conn, acteur.id, Droit::Sauvegarder)?;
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
        if let Some(dossier) = chemin.as_deref().and_then(Path::parent) {
            for ancienne in liste_sauvegardes(dossier, &self.identifiant)?
                .into_iter()
                .filter(|s| s.genre == Genre::Automatique)
                .skip(AUTOMATIQUES_GARDEES)
            {
                fs::remove_file(ancienne.chemin)?;
            }
        }
        Ok(chemin)
    }
}

impl Depot {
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
        let _ = fs::remove_file(&preparee);
        let echange = preparer(&source, &preparee, &cle, sauvegarde, suivi)
            .and_then(|()| echanger(&chemin, &preparee, nouvelle_cle.as_deref()));
        if echange.is_err() {
            let _ = fs::remove_file(&preparee);
        }
        echange.map(|()| identifiant)
    }
}

/// Copie la sauvegarde sous la clé du poste, la vérifie et note la restauration.
fn preparer(
    source: &Connection,
    preparee: &Path,
    cle: &str,
    sauvegarde: &Path,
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
    journaliser(
        &conn,
        "",
        ("sauvegarde", "", "restauration"),
        None,
        Some(json!({ "fichier": sauvegarde.file_name().and_then(|n| n.to_str()) })),
    )?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    conn.close().map_err(|(_, e)| Erreur::Sqlite(e))
}

/// Met la base courante de côté et la préparée à sa place ; un échec remet tout.
fn echanger(chemin: &Path, preparee: &Path, nouvelle_cle: Option<&[u8]>) -> Resultat<()> {
    let fichier_cle = chiffrement::chemin_cle(chemin);
    let mut a_ecarter = vec![
        chemin.to_path_buf(),
        avec_suffixe(chemin, "-wal"),
        avec_suffixe(chemin, "-shm"),
    ];
    if nouvelle_cle.is_some() {
        a_ecarter.push(fichier_cle.clone());
    }
    // Un suffixe libre pour tous : rename remplacerait sans prévenir.
    let racine = format!(".avant-restauration-{}", Local::now().format(FORMAT_DATE));
    let mut suffixe = racine.clone();
    let mut rang = 2;
    while a_ecarter.iter().any(|f| avec_suffixe(f, &suffixe).exists()) {
        suffixe = format!("{racine}-{rang}");
        rang += 1;
    }
    let mut ecartes: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut cle_ecrite = false;
    let echange = (|| -> Resultat<()> {
        for fichier in &a_ecarter {
            if fichier.exists() {
                let destination = avec_suffixe(fichier, &suffixe);
                fs::rename(fichier, &destination)?;
                ecartes.push((fichier.clone(), destination));
            }
        }
        if let Some(protegee) = nouvelle_cle {
            cle_ecrite = true;
            fs::write(&fichier_cle, protegee)?;
        }
        fs::rename(preparee, chemin)?;
        Ok(())
    })();
    if let Err(e) = echange {
        // Jamais la clé d'origine, restée en place si rien ne l'a écartée.
        if cle_ecrite {
            let _ = fs::remove_file(&fichier_cle);
        }
        let mut restes = Vec::new();
        for (origine, destination) in ecartes.iter().rev() {
            if fs::rename(destination, origine).is_err() {
                restes.push(destination.display().to_string());
            }
        }
        if !restes.is_empty() {
            return Err(refus(
                "Restauration interrompue : {} ; fichiers à remettre en place à la main : {}.",
                &[&e, &restes.join(", ")],
            ));
        }
        return Err(e);
    }
    Ok(())
}
