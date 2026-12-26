//! Dossier ouvert : premier lancement, choix du dossier, connexion et
//! déconnexion. Base, fichiers et hachage sont faits par un seul fil de travail ;
//! le fil de l'interface ne fait que contrôler la saisie et afficher.

mod parametres;
#[cfg(test)]
mod relecture_parametres_a;
mod restauration;

use std::cell::Cell;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use compta_domaine::{CodeExercice, Exercice, Monnaie, Pays};
use compta_stockage::{
    Depot, Dossier, Droit, Fiche, LONGUEUR_MIN_MOT_DE_PASSE, NouveauDossier, NouvelUtilisateur,
    Resultat, Role, Suivi, Systeme, Utilisateur, liste_sauvegardes,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{
    Compte, DossierListe, Ecran, Entreprise, Erreurs, FenetrePrincipale, Pied, Saisie, SessionApi,
};

/// Pays des dossiers créés par cette version : code, nom, monnaie et symbole.
const PAYS: (&str, &str, &str, &str) = ("BF", "Burkina Faso", "XOF", "FCFA");
const NOM_MONNAIE: &str = "Franc CFA";
/// Deux avancées plus rapprochées que ceci sont un double clic.
const DOUBLE_CLIC: Duration = Duration::from_millis(500);
const ETAPE_SAUVEGARDES: i32 = 3;
const ETAPES: i32 = 4;
const PANNE: &str =
    "Le travail s'est arrêté sur une erreur inattendue. Fermez le logiciel puis rouvrez-le.";

/// Travail d'un écran sur le dossier ouvert, fait par le fil de travail ; il rend
/// ce que le fil de l'interface affiche.
pub(crate) type Travail = Box<dyn FnOnce(Option<(&mut Dossier, &Utilisateur)>) -> Retour + Send>;
pub(crate) type Retour = Box<dyn FnOnce(&FenetrePrincipale) + Send>;

pub(crate) enum Ordre {
    Travail(Travail),
    Demarrer,
    Lister,
    Choisir(String),
    Creer(Box<Saisie>),
    Connecter(String, String),
    Deconnecter,
    Regler(String, String, String),
    Sauvegarder,
    Chercher(String),
    Apercu(String, String),
    Restaurer,
    Fiche(Box<Fiche>),
    Compte(parametres::Geste),
    Finir,
    #[cfg(test)]
    Paniquer,
}

/// Ce qu'un écran fait du dossier ouvert ; rien si aucun compte n'est connecté.
pub(crate) type Lecture = Box<dyn FnOnce(Option<(&Dossier, &Utilisateur)>) + Send>;

/// Ce qu'un écran écrit dans le dossier ouvert.
pub(crate) type Ecriture = Box<dyn FnOnce(Option<(&mut Dossier, &Utilisateur)>) + Send>;

/// Envoi des lectures d'un écran au fil de travail, sans poser « occupé ».
#[derive(Clone)]
pub(crate) struct Lecteur(Sender<Ordre>);

impl Lecteur {
    pub(crate) fn new(envoi: Sender<Ordre>) -> Self {
        Lecteur(envoi)
    }

    pub(crate) fn lire(&self, lecture: Lecture) {
        let travail: Travail = Box::new(move |ouvert| {
            lecture(ouvert.map(|(dossier, u)| (&*dossier, u)));
            // La lecture poste elle-même son résultat.
            Box::new(|_| {})
        });
        // Fil arrêté : la fenêtre se ferme.
        let _ = self.0.send(Ordre::Travail(travail));
    }

    /// Comme `lire`, pour la trace d'un export.
    pub(crate) fn ecrire(&self, action: Ecriture) {
        let travail: Travail = Box::new(move |ouvert| {
            action(ouvert);
            Box::new(|_| {})
        });
        let _ = self.0.send(Ordre::Travail(travail));
    }

    /// Qui exporte, et de quel dossier : à prendre avant la boîte « Enregistrer
    /// sous ». Bloque : jamais sur le fil de l'interface.
    pub(crate) fn origine(&self) -> Result<Origine, String> {
        let (envoi, reception) = std::sync::mpsc::channel();
        self.lire(Box::new(move |ouvert| {
            let _ = envoi.send(ouvert.map(|(d, u)| Origine::de(d, u)));
        }));
        reception.recv().ok().flatten().ok_or_else(|| FERME.into())
    }

    /// À appeler juste avant d'écrire le fichier : même dossier, même compte,
    /// et droit d'exporter relu en base. Bloque, comme `origine`.
    pub(crate) fn exiger_origine(&self, origine: &Origine) -> Result<(), String> {
        let (envoi, reception) = std::sync::mpsc::channel();
        let origine = origine.clone();
        self.lire(Box::new(move |ouvert| {
            let suite = ouvert.ok_or_else(|| FERME.to_string()).and_then(|(d, u)| {
                if Origine::de(d, u) != origine {
                    return Err("Le dossier ou l'utilisateur a changé : export abandonné.".into());
                }
                d.exiger_export(u).map_err(|e| e.to_string())
            });
            let _ = envoi.send(suite);
        }));
        reception.recv().map_err(|_| FERME.to_string())?
    }
}

const FERME: &str = "Le dossier n'est plus ouvert.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Origine {
    dossier: std::path::PathBuf,
    utilisateur: (i64, String),
}

impl Origine {
    pub(crate) fn de(d: &Dossier, u: &Utilisateur) -> Self {
        Origine {
            dossier: d.chemin().to_path_buf(),
            utilisateur: (u.id, u.identifiant.clone()),
        }
    }
}

struct Ligne {
    identifiant: String,
    nom: String,
    erreur: String,
    /// Dernier exercice et dernière ouverture, sous le nom.
    detail: String,
}

/// Ce que l'interface montre d'un dossier ouvert.
struct Ouverture {
    fiche: Fiche,
    pays: String,
    monnaie: String,
    systeme: Systeme,
    exercice: String,
    sauvegardes: String,
    emplacement: String,
    derniere: String,
    alerte: String,
    prete: bool,
    peut_sauvegarder: bool,
    utilisateur: (String, Role),
    identifiant_connecte: String,
    comptes: Vec<Utilisateur>,
    sauvegardes_faites: Vec<restauration::LigneSauvegarde>,
}

enum Reponse {
    Interface(Retour),
    Dossiers(Vec<Ligne>),
    Connexion(String),
    Ouvert(Box<Ouverture>),
    Deconnecte,
    /// Résultat d'une demande : texte, et vrai s'il est refusé.
    Retour(String, bool),
    Sauvegardes(Vec<restauration::LigneSauvegarde>),
    /// Question à confirmer avant de restaurer.
    AConfirmer(String, bool),
    /// Dossier restauré et rouvert : son nom.
    Restauree(String),
    FicheEnregistree(Box<Fiche>),
    CompteEnregistre,
    Echec {
        erreurs: Box<Erreurs>,
        dossier_cree: bool,
    },
}

fn echec(message: impl ToString) -> Reponse {
    Reponse::Echec {
        erreurs: Box::new(Erreurs {
            general: message.to_string().into(),
            ..Erreurs::default()
        }),
        dossier_cree: false,
    }
}

fn libelle_role(role: Role) -> &'static str {
    match role {
        Role::Administrateur => "Administrateur",
        Role::Comptable => "Comptable",
        Role::Saisie => "Saisie",
        Role::Consultation => "Consultation",
    }
}

fn libelle_systeme(systeme: Systeme) -> &'static str {
    match systeme {
        Systeme::Normal => "Système normal",
        Systeme::MinimalTresorerie => "Système minimal de trésorerie",
    }
}

fn date(texte: &str) -> Option<NaiveDate> {
    let texte = texte.trim();
    // Année sur quatre chiffres : « 27 » ne veut pas dire l'an 27.
    if texte.rsplit('/').next()?.len() != 4 {
        return None;
    }
    NaiveDate::parse_from_str(texte, "%d/%m/%Y").ok()
}

fn ecrire_date(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

/// Premier exercice saisi, contrôlé par le domaine (article 7).
fn exercice(s: &Saisie, e: &mut Erreurs) -> Option<(CodeExercice, NaiveDate, NaiveDate)> {
    const FORMAT: &str = "La date s'écrit JJ/MM/AAAA.";
    let (debut, fin) = (date(&s.debut), date(&s.fin));
    if debut.is_none() {
        e.debut = FORMAT.into();
    }
    if fin.is_none() {
        e.fin = FORMAT.into();
    }
    let (debut, fin) = (debut?, fin?);
    let controle = CodeExercice::nouveau(&fin.year().to_string()).and_then(|code| {
        Exercice::nouveau(code.clone(), debut, fin)?.verifier_article_7(true)?;
        Ok(code)
    });
    match controle {
        Ok(code) => Some((code, debut, fin)),
        Err(erreur) => {
            e.fin = erreur.message().to_string().into();
            None
        }
    }
}

/// Contrôles d'une étape de l'assistant, sans base ni fichier.
fn controler(etape: i32, s: &Saisie) -> Erreurs {
    let mut e = Erreurs::default();
    let court = |mdp: &str| mdp.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE;
    const DIFFERENTS: &str = "Les deux mots de passe ne correspondent pas.";
    match etape {
        0 if s.raison.trim().is_empty() => {
            e.raison = "Le nom de l'entreprise est obligatoire.".into();
        }
        1 => {
            exercice(s, &mut e);
        }
        2 => {
            if s.nom.trim().is_empty() {
                e.nom = "Le nom complet est obligatoire.".into();
            }
            let identifiant = s.identifiant.trim();
            if identifiant.is_empty() || identifiant.contains(char::is_whitespace) {
                e.identifiant = "L'identifiant est obligatoire et ne contient pas d'espace.".into();
            }
            if court(&s.mot_de_passe) {
                e.mot_de_passe = "Le mot de passe doit contenir au moins 8 caractères.".into();
            } else if s.mot_de_passe != s.confirmation {
                e.confirmation = DIFFERENTS.into();
            }
        }
        ETAPE_SAUVEGARDES => {
            if s.dossier.trim().is_empty() {
                e.dossier = "Le dossier des sauvegardes est obligatoire.".into();
            } else if !Path::new(s.dossier.trim()).is_absolute() {
                e.dossier = "Le dossier des sauvegardes doit être un chemin complet.".into();
            }
            if court(&s.mdp_sauvegarde) {
                e.mdp_sauvegarde =
                    "Le mot de passe des sauvegardes doit compter au moins 8 caractères.".into();
            } else if s.mdp_sauvegarde != s.confirmation_sauvegarde {
                e.confirmation_sauvegarde = DIFFERENTS.into();
            }
        }
        _ => {}
    }
    e
}

/// Le dossier et le compte ouverts, tenus par le fil de travail.
struct Session {
    racine: PathBuf,
    depot: Depot,
    dossier: Option<Dossier>,
    utilisateur: Option<Utilisateur>,
    /// Dossier écrit mais pas encore ouvert par l'assistant.
    en_attente: Option<String>,
    /// Un compte est entré depuis l'ouverture : à sauvegarder en quittant.
    a_sauvegarder: bool,
    /// Où les sauvegardes ne se rangent pas.
    interdits: Vec<PathBuf>,
    /// Restauration vue dans l'aperçu, qui attend la confirmation.
    a_restaurer: Option<restauration::Demande>,
    /// Posé par le bouton « Annuler », lu pendant le travail.
    arret: Arc<AtomicBool>,
    avancement: Box<dyn Fn(u64, u64)>,
}

/// Données de l'application, et celles de Kadenz sur ce poste.
fn interdits(racine: &Path) -> Vec<PathBuf> {
    let mut interdits = vec![racine.to_path_buf()];
    for variable in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(variable) {
            interdits.push(PathBuf::from(base).join("Kadenz"));
        }
    }
    interdits
}

/// Forme comparable d'un chemin, sans rien créer : `..` résolus, liens du plus
/// long début existant suivis, casse ignorée.
fn forme_reelle(chemin: &Path) -> PathBuf {
    let mut net = PathBuf::new();
    for partie in chemin.components() {
        match partie {
            Component::ParentDir => {
                net.pop();
            }
            Component::CurDir => {}
            autre => net.push(autre),
        }
    }
    let reel = net
        .ancestors()
        .find_map(|a| Some((a, a.canonicalize().ok()?)))
        .map(|(a, c)| c.join(net.strip_prefix(a).unwrap_or(Path::new(""))));
    PathBuf::from(reel.unwrap_or(net).to_string_lossy().to_lowercase())
}

impl Session {
    fn new(racine: PathBuf) -> Self {
        Session {
            depot: Depot::new(&racine),
            interdits: interdits(&racine),
            racine,
            dossier: None,
            utilisateur: None,
            en_attente: None,
            a_sauvegarder: false,
            a_restaurer: None,
            arret: Arc::default(),
            avancement: Box::new(|_, _| {}),
        }
    }

    /// Sauvegarde automatique en quittant un dossier (fermeture du logiciel ou
    /// changement de dossier), comme Kadenz à la fermeture : un échec va dans
    /// erreurs.log.
    fn quitter(&mut self) {
        if let Some(dossier) = self.dossier.as_ref().filter(|_| self.a_sauvegarder)
            && let Err(e) = dossier.sauvegarde_automatique(&Suivi::default())
        {
            crate::donnees::consigner_erreur(&format!("Sauvegarde automatique : {e}"));
        }
        self.dossier = None;
        self.utilisateur = None;
        self.en_attente = None;
        self.a_sauvegarder = false;
        self.a_restaurer = None;
    }

    /// Noms des dossiers écrits, sans les ouvrir.
    fn identifiants(&self) -> BTreeSet<String> {
        std::fs::read_dir(self.racine.join("dossiers"))
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|id| self.depot.chemin_base(id).is_ok_and(|c| c.is_file()))
            .collect()
    }

    fn lignes(&self) -> Resultat<Vec<Ligne>> {
        let mut lignes: Vec<Ligne> = self
            .depot
            .dossiers()?
            .into_iter()
            .map(|d| {
                let exercice = d.exercice.map(|(code, debut, fin)| {
                    format!(
                        "Exercice {code}, du {} au {}",
                        ecrire_date(debut),
                        ecrire_date(fin)
                    )
                });
                let ouverture = d.derniere_ouverture.map_or_else(
                    || "jamais ouvert".into(),
                    |o| format!("ouvert le {}", o.format("%d/%m/%Y à %H:%M")),
                );
                match d.raison_sociale {
                    Ok(nom) => Ligne {
                        identifiant: d.identifiant,
                        nom,
                        erreur: String::new(),
                        detail: exercice
                            .into_iter()
                            .chain([ouverture])
                            .collect::<Vec<_>>()
                            .join(" · "),
                    },
                    Err(e) => Ligne {
                        nom: d.identifiant.clone(),
                        identifiant: d.identifiant,
                        erreur: e.to_string(),
                        detail: String::new(),
                    },
                }
            })
            .collect();
        lignes.sort_by_key(|l| l.nom.to_lowercase());
        Ok(lignes)
    }

    fn choisir(&mut self, identifiant: &str, nom: String) -> Reponse {
        match self.depot.ouvrir(identifiant) {
            Ok(dossier) => {
                self.quitter();
                self.dossier = Some(dossier);
                self.utilisateur = None;
                Reponse::Connexion(nom)
            }
            Err(e) => echec(e),
        }
    }

    /// Au démarrage, un dossier seul mène droit à la connexion.
    fn demarrer(&mut self) -> Vec<Reponse> {
        match self.lignes() {
            Ok(lignes) => {
                let seul = match lignes.as_slice() {
                    [l] if l.erreur.is_empty() => Some((l.identifiant.clone(), l.nom.clone())),
                    _ => None,
                };
                let mut reponses = vec![Reponse::Dossiers(lignes)];
                reponses.extend(seul.map(|(id, nom)| self.choisir(&id, nom)));
                reponses
            }
            // Lecture impossible : surtout pas « Première installation ».
            Err(e) => vec![echec(e)],
        }
    }

    fn connecter(&mut self, identifiant: &str, mot_de_passe: &str) -> Reponse {
        let Some(dossier) = self.dossier.as_mut() else {
            return echec("Aucun dossier n'est ouvert.");
        };
        match dossier.connecter(identifiant, mot_de_passe) {
            Ok(u) => {
                self.utilisateur = Some(u);
                self.a_sauvegarder = true;
                self.ouverture()
            }
            Err(e) => echec(e),
        }
    }

    fn ouverture(&self) -> Reponse {
        let (Some(dossier), Some(u)) = (&self.dossier, &self.utilisateur) else {
            return echec("Aucun dossier n'est ouvert.");
        };
        let lue = (|| -> Resultat<Ouverture> {
            let (pays, systeme) = dossier.pays_et_systeme()?;
            // Le dernier exercice : le seul tant que rien n'est clos.
            let exercice = dossier.calendrier(u)?.exercices().last().map(|e| {
                format!(
                    "{}, du {} au {}",
                    e.code(),
                    ecrire_date(e.debut()),
                    ecrire_date(e.fin())
                )
            });
            let mut o = Ouverture {
                fiche: dossier.fiche(u)?,
                pays: pays.nom().into(),
                monnaie: format!("{} ({})", pays.monnaie().symbole(), pays.monnaie().code()),
                systeme,
                exercice: exercice.unwrap_or_default(),
                sauvegardes: String::new(),
                emplacement: String::new(),
                derniere: "Aucune sauvegarde dans ce dossier.".into(),
                alerte: String::new(),
                prete: false,
                peut_sauvegarder: u.role.autorise(Droit::Sauvegarder),
                utilisateur: (u.nom_complet.clone(), u.role),
                identifiant_connecte: u.identifiant.clone(),
                comptes: dossier.utilisateurs(u)?,
                sauvegardes_faites: Vec::new(),
            };
            // Un réglage abîmé n'empêche pas d'entrer : l'alerte le dit.
            match dossier.reglage_sauvegarde() {
                Ok(None) => {
                    o.alerte = "Les sauvegardes ne sont pas réglées : aucune ne se fait.".into();
                }
                Ok(Some(r)) => {
                    o.sauvegardes = r.dossier.display().to_string();
                    o.emplacement = r
                        .dossier
                        .parent()
                        .map_or_else(String::new, |p| p.display().to_string());
                    o.prete = r.mot_de_passe_present;
                    if !o.prete {
                        o.alerte = "Le mot de passe des sauvegardes est illisible sur ce poste : \
                                    choisissez-le de nouveau. Aucune sauvegarde ne se fait."
                            .into();
                    }
                    let faites =
                        liste_sauvegardes(&r.dossier, dossier.identifiant()).unwrap_or_default();
                    if let Some(derniere) = faites.first() {
                        o.derniere = format!(
                            "Dernière sauvegarde : {}",
                            derniere.date.format("%d/%m/%Y à %H:%M")
                        );
                    }
                    o.sauvegardes_faites =
                        faites.iter().map(|s| restauration::ligne(s, "")).collect();
                }
                Err(e) => o.alerte = e.to_string(),
            }
            Ok(o)
        })();
        match lue {
            Ok(o) => Reponse::Ouvert(Box::new(o)),
            Err(e) => echec(e),
        }
    }

    /// L'emplacement des sauvegardes est utilisable et hors des données :
    /// refusé avant de créer quoi que ce soit, puis créé.
    fn emplacement(&self, texte: &str) -> Result<PathBuf, String> {
        let chemin = PathBuf::from(texte.trim());
        if !chemin.is_absolute() {
            return Err("Le dossier des sauvegardes doit être un chemin complet.".into());
        }
        let reel = forme_reelle(&chemin);
        if self
            .interdits
            .iter()
            .any(|i| reel.starts_with(forme_reelle(i)))
        {
            return Err(
                "Les sauvegardes ne se rangent pas dans le dossier des données, ni dans celui de Kadenz."
                    .into(),
            );
        }
        std::fs::create_dir_all(&chemin)
            .map_err(|e| compta_stockage::Erreur::from(e).to_string())?;
        Ok(chemin)
    }

    fn regler(&mut self, emplacement: &str, mdp: &str, confirmation: &str) -> Vec<Reponse> {
        let refus = |m: String| vec![Reponse::Retour(m, true)];
        if mdp != confirmation {
            return refus("Les deux mots de passe ne correspondent pas.".into());
        }
        if mdp.chars().count() < LONGUEUR_MIN_MOT_DE_PASSE {
            return refus(
                "Le mot de passe des sauvegardes doit compter au moins 8 caractères.".into(),
            );
        }
        let emplacement = match self.emplacement(emplacement) {
            Ok(chemin) => chemin,
            Err(message) => return refus(message),
        };
        let (Some(dossier), Some(u)) = (self.dossier.as_mut(), self.utilisateur.as_ref()) else {
            return refus("Aucun dossier n'est ouvert.".into());
        };
        match dossier.regler_sauvegarde(u, &emplacement, mdp) {
            Ok(_) => vec![
                self.ouverture(),
                Reponse::Retour("Réglage enregistré.".into(), false),
            ],
            Err(e) => refus(e.to_string()),
        }
    }

    fn sauvegarder(&mut self) -> Vec<Reponse> {
        let (Some(dossier), Some(u)) = (self.dossier.as_mut(), self.utilisateur.as_ref()) else {
            return vec![Reponse::Retour("Aucun dossier n'est ouvert.".into(), true)];
        };
        match dossier.sauvegarder(u, &Suivi::default()) {
            Ok(chemin) => vec![
                self.ouverture(),
                Reponse::Retour(
                    format!("Sauvegarde enregistrée : {}", chemin.display()),
                    false,
                ),
            ],
            Err(e) => vec![Reponse::Retour(e.to_string(), true)],
        }
    }

    /// Crée le dossier, connecte l'administrateur, puis règle les sauvegardes. Si
    /// seules les sauvegardes échouent, le dossier est gardé : un nouvel essai ne
    /// les règle que, et n'en crée pas un second.
    fn creer(&mut self, s: &Saisie) -> Reponse {
        let dossier_cree = self.utilisateur.is_some() || self.en_attente.is_some();
        let sur_les_sauvegardes = |message: String, dossier_cree| Reponse::Echec {
            erreurs: Box::new(Erreurs {
                dossier: message.into(),
                ..Erreurs::default()
            }),
            dossier_cree,
        };
        let emplacement = match self.emplacement(&s.dossier) {
            Ok(chemin) => chemin,
            Err(message) => return sur_les_sauvegardes(message, dossier_cree),
        };
        if !dossier_cree {
            let mut e = Erreurs::default();
            let Some((code, debut, fin)) = exercice(s, &mut e) else {
                return echec(e.fin);
            };
            let pays = Monnaie::nouvelle(PAYS.2, PAYS.3)
                .and_then(|monnaie| Pays::nouveau(PAYS.0, PAYS.1, monnaie));
            let pays = match pays {
                Ok(pays) => pays,
                Err(e) => return echec(e.message()),
            };
            let nouveau = NouveauDossier {
                fiche: Fiche {
                    raison_sociale: s.raison.trim().into(),
                    forme_juridique: s.forme.trim().into(),
                    adresse: s.adresse.trim().into(),
                    immatriculation: s.rccm.trim().into(),
                    numero_fiscal: s.ifu.trim().into(),
                },
                pays,
                systeme: Systeme::Normal,
                exercice: code,
                debut,
                fin,
                administrateur: NouvelUtilisateur {
                    nom_complet: s.nom.to_string(),
                    identifiant: s.identifiant.to_string(),
                    mot_de_passe: s.mot_de_passe.to_string(),
                    role: Role::Administrateur,
                },
            };
            let avant = self.identifiants();
            match self.depot.creer(&nouveau) {
                Ok(dossier) => self.en_attente = Some(dossier.identifiant().into()),
                Err(e) => {
                    // Le dossier a pu être écrit avant l'échec de son ouverture.
                    self.en_attente = self.identifiants().difference(&avant).next().cloned();
                    return self.echec_apres_creation(e);
                }
            }
        }
        if let (None, Some(identifiant)) = (&self.utilisateur, &self.en_attente) {
            let ouvert = self.depot.ouvrir(identifiant).and_then(|mut dossier| {
                let u = dossier.connecter(&s.identifiant, &s.mot_de_passe)?;
                Ok((dossier, u))
            });
            match ouvert {
                Ok((dossier, u)) => {
                    self.dossier = Some(dossier);
                    self.utilisateur = Some(u);
                    self.a_sauvegarder = true;
                }
                Err(e) => return self.echec_apres_creation(e),
            }
        }
        let (Some(dossier), Some(u)) = (self.dossier.as_mut(), self.utilisateur.as_ref()) else {
            return echec("Aucun dossier n'est ouvert.");
        };
        match dossier.regler_sauvegarde(u, &emplacement, &s.mdp_sauvegarde) {
            Ok(_) => {
                self.en_attente = None;
                self.ouverture()
            }
            Err(e) => sur_les_sauvegardes(e.to_string(), true),
        }
    }

    fn echec_apres_creation(&self, erreur: compta_stockage::Erreur) -> Reponse {
        let mut reponse = echec(erreur);
        if let Reponse::Echec { dossier_cree, .. } = &mut reponse {
            *dossier_cree = self.en_attente.is_some();
        }
        reponse
    }

    /// Une panne pendant un travail se dit et rend la main ; le dossier est
    /// refermé, son état n'étant plus sûr.
    fn executer(&mut self, ordre: Ordre) -> Vec<Reponse> {
        catch_unwind(AssertUnwindSafe(|| self.traiter(ordre))).unwrap_or_else(|_| {
            self.dossier = None;
            self.utilisateur = None;
            self.a_sauvegarder = false;
            vec![echec(PANNE), Reponse::Retour(PANNE.into(), true)]
        })
    }

    fn traiter(&mut self, ordre: Ordre) -> Vec<Reponse> {
        match ordre {
            Ordre::Travail(travail) => {
                let ouvert = match (&mut self.dossier, &self.utilisateur) {
                    (Some(d), Some(u)) => Some((d, u)),
                    _ => None,
                };
                vec![Reponse::Interface(travail(ouvert))]
            }
            Ordre::Demarrer => self.demarrer(),
            Ordre::Lister => {
                self.quitter();
                match self.lignes() {
                    Ok(lignes) => vec![Reponse::Dossiers(lignes)],
                    Err(e) => vec![echec(e)],
                }
            }
            Ordre::Choisir(identifiant) => {
                let nom = self.lignes().ok().and_then(|lignes| {
                    lignes
                        .into_iter()
                        .find(|l| l.identifiant == identifiant)
                        .map(|l| l.nom)
                });
                vec![self.choisir(&identifiant, nom.unwrap_or_default())]
            }
            Ordre::Creer(saisie) => vec![self.creer(&saisie)],
            Ordre::Connecter(identifiant, mot_de_passe) => {
                vec![self.connecter(&identifiant, &mot_de_passe)]
            }
            Ordre::Deconnecter => {
                self.utilisateur = None;
                vec![Reponse::Deconnecte]
            }
            Ordre::Regler(emplacement, mdp, confirmation) => {
                self.regler(&emplacement, &mdp, &confirmation)
            }
            Ordre::Sauvegarder => self.sauvegarder(),
            Ordre::Chercher(chemin) => self.chercher(&chemin),
            Ordre::Apercu(chemin, mdp) => self.apercu(&chemin, mdp),
            Ordre::Restaurer => self.restaurer(),
            Ordre::Fiche(fiche) => self.enregistrer_fiche(&fiche),
            Ordre::Compte(geste) => self.compte(geste),
            Ordre::Finir => {
                self.quitter();
                Vec::new()
            }
            #[cfg(test)]
            Ordre::Paniquer => panic!("panne d'essai"),
        }
    }
}

fn modele<T: Clone + 'static>(lignes: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(lignes))
}

/// La fiche en cours de saisie est celle qui est enregistrée.
fn fiche_intacte(api: &SessionApi<'_>) -> bool {
    let e = api.get_entreprise();
    [e.raison, e.forme, e.adresse, e.rccm, e.ifu]
        == [
            api.get_fiche_raison(),
            api.get_fiche_forme(),
            api.get_fiche_adresse(),
            api.get_fiche_rccm(),
            api.get_fiche_ifu(),
        ]
}

fn montrer_fiche(api: &SessionApi<'_>, champs: [SharedString; 5]) {
    let [raison, forme, adresse, rccm, ifu] = champs;
    api.set_fiche_raison(raison);
    api.set_fiche_forme(forme);
    api.set_fiche_adresse(adresse);
    api.set_fiche_rccm(rccm);
    api.set_fiche_ifu(ifu);
}

/// Vide tout ce qui vient du compte connecté.
fn oublier(f: &FenetrePrincipale) {
    let perdus = crate::saisie::vider(f);
    crate::lettrage::vider(f);
    crate::banque::vider(f);
    f.global::<crate::TiersApi>().invoke_oublier();
    f.global::<crate::PlanApi>().invoke_oublier();
    let pied = f.global::<Pied>();
    pied.set_utilisateur("".into());
    pied.set_etat_donnees("".into());
    let api = f.global::<SessionApi>();
    api.set_entreprise(Entreprise::default());
    api.set_comptes(modele(Vec::new()));
    api.set_alerte_sauvegarde("".into());
    api.set_retour("".into());
    // Dit sur l'écran qui suit (connexion ou choix du dossier), jusqu'à la
    // prochaine ouverture.
    if let Some(perdus) = perdus {
        api.set_avis(perdus.into());
    }
    montrer_fiche(&api, Default::default());
    api.set_sauvegardes(modele(Vec::new()));
    api.set_sauvegarde_choisie("".into());
    api.set_message_restauration("".into());
    api.set_compte_choisi(0);
    api.set_nouveau_nom("".into());
    api.set_nouvel_identifiant("".into());
    api.set_nouveau_role(2);
}

fn appliquer(f: &FenetrePrincipale, reponse: Reponse) {
    // Le travail d'un écran a ses propres attentes.
    if let Reponse::Interface(retour) = reponse {
        return retour(f);
    }
    let api = f.global::<SessionApi>();
    api.set_occupe(false);
    api.set_restauration_en_cours(false);
    match reponse {
        Reponse::Interface(_) => {}
        Reponse::Dossiers(lignes) => {
            oublier(f);
            api.set_nom_entreprise("".into());
            api.set_erreurs(Erreurs::default());
            let vide = lignes.is_empty();
            api.set_dossiers(modele(
                lignes
                    .into_iter()
                    .map(|l| DossierListe {
                        identifiant: l.identifiant.into(),
                        nom: l.nom.into(),
                        erreur: l.erreur.into(),
                        detail: l.detail.into(),
                    })
                    .collect(),
            ));
            api.set_dossiers_filtres(api.get_dossiers());
            if vide {
                commencer(f);
            } else {
                api.set_ecran(Ecran::Choix);
            }
        }
        Reponse::Connexion(nom) => {
            api.set_nom_entreprise(nom.into());
            api.set_erreurs(Erreurs::default());
            api.set_ecran(Ecran::Connexion);
        }
        Reponse::Ouvert(o) => {
            api.set_avis("".into());
            let o = *o;
            // Une fiche en cours de saisie n'est pas écrasée par une relecture.
            let intacte = fiche_intacte(&api);
            api.set_nom_entreprise(o.fiche.raison_sociale.as_str().into());
            api.set_entreprise(Entreprise {
                raison: o.fiche.raison_sociale.into(),
                forme: o.fiche.forme_juridique.into(),
                adresse: o.fiche.adresse.into(),
                rccm: o.fiche.immatriculation.into(),
                ifu: o.fiche.numero_fiscal.into(),
                pays: o.pays.into(),
                monnaie: o.monnaie.into(),
                systeme: libelle_systeme(o.systeme).into(),
                exercice: o.exercice.into(),
                sauvegardes: o.sauvegardes.into(),
                emplacement: o.emplacement.into(),
                derniere: o.derniere.into(),
            });
            if intacte {
                let e = api.get_entreprise();
                montrer_fiche(&api, [e.raison, e.forme, e.adresse, e.rccm, e.ifu]);
            }
            api.set_alerte_sauvegarde(o.alerte.into());
            api.set_sauvegarde_prete(o.prete);
            api.set_peut_sauvegarder(o.peut_sauvegarder);
            api.set_peut_parametrer(o.utilisateur.1.autorise(Droit::Parametrer));
            api.set_peut_exporter(o.utilisateur.1.autorise(Droit::Exporter));
            api.set_peut_gerer(o.utilisateur.1.autorise(Droit::GererUtilisateurs));
            let admins = o
                .comptes
                .iter()
                .filter(|c| c.actif && c.role == Role::Administrateur)
                .count();
            api.set_comptes(modele(
                o.comptes
                    .into_iter()
                    .map(|c| Compte {
                        id: c.id as i32,
                        role_rang: Role::TOUS.iter().position(|r| *r == c.role).unwrap_or(0) as i32,
                        actif: c.actif,
                        soi: c.identifiant == o.identifiant_connecte,
                        dernier_admin: admins == 1 && c.actif && c.role == Role::Administrateur,
                        role: libelle_role(c.role).into(),
                        nom: c.nom_complet.into(),
                        identifiant: c.identifiant.into(),
                    })
                    .collect(),
            ));
            api.set_sauvegardes(restauration::modele_sauvegardes(o.sauvegardes_faites));
            api.set_sauvegarde_choisie("".into());
            let pied = f.global::<Pied>();
            let (nom, role) = o.utilisateur;
            pied.set_utilisateur(format!("{nom} ({})", libelle_role(role)).into());
            pied.set_etat_donnees("Données enregistrées".into());
            api.set_erreurs(Erreurs::default());
            api.set_dossier_cree(false);
            api.set_ecran(Ecran::Application);
        }
        Reponse::Retour(texte, erreur) => {
            api.set_retour(texte.into());
            api.set_retour_erreur(erreur);
        }
        Reponse::Sauvegardes(lignes) => {
            if lignes.is_empty() {
                api.set_retour("Aucune sauvegarde à cet endroit.".into());
                api.set_retour_erreur(true);
            }
            api.set_sauvegardes(restauration::modele_sauvegardes(lignes));
            api.set_sauvegarde_choisie("".into());
        }
        Reponse::AConfirmer(question, danger) => restauration::confirmer(f, &question, danger),
        Reponse::Restauree(nom) => {
            oublier(f);
            api.set_nom_entreprise(nom.into());
            api.set_erreurs(Erreurs::default());
            let perdus = api.get_avis();
            api.set_avis(
                format!(
                    "Sauvegarde restaurée. Connectez-vous avec un compte de cette sauvegarde. {perdus}"
                )
                .trim_end()
                .into(),
            );
            api.set_ecran(Ecran::Connexion);
        }
        Reponse::FicheEnregistree(fiche) => {
            montrer_fiche(
                &api,
                [
                    fiche.raison_sociale,
                    fiche.forme_juridique,
                    fiche.adresse,
                    fiche.immatriculation,
                    fiche.numero_fiscal,
                ]
                .map(Into::into),
            );
        }
        Reponse::CompteEnregistre => {
            api.set_compte_choisi(0);
            api.set_nouveau_nom("".into());
            api.set_nouvel_identifiant("".into());
            api.set_nouveau_role(2);
        }
        Reponse::Deconnecte => {
            oublier(f);
            api.set_erreurs(Erreurs::default());
            api.set_ecran(Ecran::Connexion);
        }
        Reponse::Echec {
            erreurs,
            dossier_cree,
        } => {
            if !erreurs.dossier.is_empty() {
                api.set_etape(ETAPE_SAUVEGARDES);
            }
            api.set_dossier_cree(dossier_cree);
            api.set_erreurs(*erreurs);
            if api.get_ecran() == Ecran::Attente {
                api.set_ecran(Ecran::Choix);
            }
        }
    }
}

/// Assistant à sa première étape.
fn commencer(f: &FenetrePrincipale) {
    let api = f.global::<SessionApi>();
    api.set_etape(0);
    api.set_dossier_cree(false);
    api.set_erreurs(Erreurs::default());
    api.set_ecran(Ecran::Assistant);
}

/// Le fil de travail ; [`Fil::finir`] attend la fin de ce qui est en cours.
pub(crate) struct Fil {
    envoi: Sender<Ordre>,
    poignee: JoinHandle<()>,
}

impl Fil {
    pub(crate) fn envoi(&self) -> Sender<Ordre> {
        self.envoi.clone()
    }

    pub(crate) fn finir(self) {
        let _ = self.envoi.send(Ordre::Finir);
        if self.poignee.join().is_err() {
            crate::donnees::consigner_erreur("Le fil de travail s'est arrêté sur une erreur.");
        }
    }
}

pub(crate) fn installer(f: &FenetrePrincipale, racine: PathBuf) -> Fil {
    let api = f.global::<SessionApi>();
    api.set_pays(PAYS.1.into());
    api.set_monnaie(format!("{NOM_MONNAIE} ({})", PAYS.2).into());
    api.set_systeme(libelle_systeme(Systeme::Normal).into());
    // Année civile en cours, proposée et modifiable.
    let annee = chrono::Local::now().year();
    api.set_exercice_debut(format!("01/01/{annee}").into());
    api.set_exercice_fin(format!("31/12/{annee}").into());

    let (envoi, reception) = mpsc::channel();
    let faible = f.as_weak();
    let arret: Arc<AtomicBool> = Arc::default();
    let arret_du_fil = arret.clone();
    let poignee = std::thread::spawn(move || {
        let mut session = Session::new(racine);
        session.arret = arret_du_fil;
        session.avancement = restauration::avancement(faible.clone());
        for ordre in reception {
            let fin = matches!(ordre, Ordre::Finir);
            for reponse in session.executer(ordre) {
                // Boucle déjà finie : la fenêtre se ferme, rien à afficher.
                let _ = faible.upgrade_in_event_loop(move |f| appliquer(&f, reponse));
            }
            if fin {
                break;
            }
        }
    });

    // Un seul travail à la fois : « occupé » est posé avant l'envoi, un second
    // clic ne part pas.
    let demander = {
        let faible = f.as_weak();
        let envoi = envoi.clone();
        move |ordre: Ordre| {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            if api.get_occupe() {
                return;
            }
            // Restaurer remplace le dossier : une fiche saisie le retient aussi.
            if matches!(ordre, Ordre::Restaurer)
                && (crate::tiers::retenir(&f) || crate::plan_comptes::retenir(&f))
            {
                return;
            }
            // En quittant le dossier, une pièce commencée reste au brouillard ;
            // illisible, elle retient.
            let garde = if matches!(
                ordre,
                Ordre::Deconnecter | Ordre::Lister | Ordre::Choisir(_) | Ordre::Apercu(..)
            ) {
                if crate::tiers::retenir(&f) || crate::plan_comptes::retenir(&f) {
                    return;
                }
                match crate::saisie::garder(&f) {
                    Ok(garde) => garde,
                    Err(e) => return crate::saisie::retenir(&f, &e),
                }
            } else {
                None
            };
            api.set_occupe(true);
            api.set_retour("".into());
            if let Some(travail) = garde {
                let _ = envoi.send(Ordre::Travail(travail));
            }
            if envoi.send(ordre).is_err() {
                appliquer(&f, echec(PANNE));
                appliquer(&f, Reponse::Retour(PANNE.into(), true));
            }
        }
    };
    // Partagée avec « Terminer » : il apparaît à la place de « Suivant ».
    let dernier: Rc<Cell<Option<Instant>>> = Rc::default();
    let une_fois = move || {
        let rapproche = dernier.get().is_some_and(|d| d.elapsed() < DOUBLE_CLIC);
        dernier.set(Some(Instant::now()));
        !rapproche
    };
    api.on_terminer({
        let demander = demander.clone();
        let une_fois = une_fois.clone();
        let faible = f.as_weak();
        move |saisie| {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            if !une_fois() {
                return;
            }
            if !api.get_dossier_cree() {
                for etape in 0..ETAPES {
                    let erreurs = controler(etape, &saisie);
                    if erreurs != Erreurs::default() {
                        api.set_etape(etape);
                        api.set_erreurs(erreurs);
                        return;
                    }
                }
            }
            api.set_erreurs(Erreurs::default());
            demander(Ordre::Creer(Box::new(saisie)));
        }
    });
    api.on_choisir({
        let demander = demander.clone();
        move |identifiant| demander(Ordre::Choisir(identifiant.to_string()))
    });
    api.on_changer_dossier({
        let demander = demander.clone();
        move || demander(Ordre::Lister)
    });
    api.on_connecter({
        let demander = demander.clone();
        move |identifiant, mot_de_passe| {
            demander(Ordre::Connecter(
                identifiant.to_string(),
                mot_de_passe.to_string(),
            ));
        }
    });
    api.on_deconnecter({
        let demander = demander.clone();
        move || demander(Ordre::Deconnecter)
    });
    api.on_regler_sauvegardes({
        let demander = demander.clone();
        move |emplacement, mdp, confirmation| {
            demander(Ordre::Regler(
                emplacement.to_string(),
                mdp.to_string(),
                confirmation.to_string(),
            ));
        }
    });
    api.on_sauvegarder({
        let demander = demander.clone();
        move || demander(Ordre::Sauvegarder)
    });
    restauration::installer(f, Rc::new(demander.clone()), arret);
    parametres::installer(f, Rc::new(demander));
    api.on_nouveau_dossier({
        let faible = f.as_weak();
        move || {
            if let Some(f) = faible.upgrade() {
                commencer(&f);
            }
        }
    });

    api.on_suivant({
        let une_fois = une_fois.clone();
        let faible = f.as_weak();
        move |saisie| {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            let etape = api.get_etape();
            // Au récapitulatif, Entrée ne fait rien ; après création, seules les
            // sauvegardes se corrigent.
            if etape >= ETAPES || !une_fois() {
                return;
            }
            let erreurs = controler(etape, &saisie);
            let juste = erreurs == Erreurs::default();
            api.set_erreurs(erreurs);
            if juste {
                api.set_etape(etape + 1);
            }
        }
    });
    api.on_precedent({
        let faible = f.as_weak();
        move || {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            if api.get_etape() > 0 && une_fois() {
                api.set_erreurs(Erreurs::default());
                api.set_etape(api.get_etape() - 1);
            }
        }
    });

    let _ = envoi.send(Ordre::Demarrer);
    Fil { envoi, poignee }
}

#[cfg(test)]
mod essais {
    use super::*;

    pub(super) const MDP: &str = "Mot-de-passe d'essai é1";

    pub(super) fn racine(nom: &str) -> PathBuf {
        let racine =
            std::env::temp_dir().join(format!("compta essai é {nom} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        racine
    }

    pub(super) fn saisie(sauvegardes: &Path) -> Saisie {
        Saisie {
            raison: "Voltania Génie Électrique SARL".into(),
            forme: "SARL".into(),
            debut: "01/01/2027".into(),
            fin: "31/12/2027".into(),
            nom: "Administratrice d'essai".into(),
            identifiant: "essai".into(),
            mot_de_passe: MDP.into(),
            confirmation: MDP.into(),
            dossier: sauvegardes.to_str().unwrap().into(),
            mdp_sauvegarde: MDP.into(),
            confirmation_sauvegarde: MDP.into(),
            ..Saisie::default()
        }
    }

    #[test]
    fn creation_reouverture_et_connexion() {
        let racine = racine("cycle");
        let sauvegardes = racine.join("copies œuvre");
        let donnees = racine.join("données");
        let mut session = Session::new(donnees.clone());
        assert!(matches!(&session.demarrer()[..], [Reponse::Dossiers(l)] if l.is_empty()));
        let Reponse::Ouvert(cree) = session.creer(&saisie(&sauvegardes)) else {
            panic!("création refusée");
        };
        assert_eq!(cree.exercice, "2027, du 01/01/2027 au 31/12/2027");
        assert_eq!(cree.monnaie, "FCFA (XOF)");
        drop(session);

        let mut session = Session::new(donnees);
        let reponses = session.demarrer();
        assert!(
            matches!(&reponses[..], [Reponse::Dossiers(l), Reponse::Connexion(nom)]
            if l.len() == 1 && nom == "Voltania Génie Électrique SARL")
        );
        assert!(
            matches!(session.connecter("essai", "faux mot de passe"), Reponse::Echec { erreurs, .. }
            if erreurs.general == "Identifiant ou mot de passe incorrect.")
        );
        let Reponse::Ouvert(o) = session.connecter("essai", MDP) else {
            panic!("connexion refusée");
        };
        assert_eq!(o.fiche.forme_juridique, "SARL");
        assert!(o.sauvegardes.contains("Voltania Génie Électrique SARL ("));
        assert_eq!(o.comptes.len(), 1);
        drop(session);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn sauvegarde_refusee_puis_reprise_sans_second_dossier() {
        let racine = racine("reprise");
        let donnees = racine.join("données");
        let mut session = Session::new(donnees.clone());
        let mut s = saisie(&donnees.join("dossiers"));
        assert!(
            matches!(session.creer(&s), Reponse::Echec { erreurs, dossier_cree: false }
            if !erreurs.dossier.is_empty())
        );
        assert!(session.lignes().unwrap().is_empty());

        // Mot de passe trop court pour le stockage, dossier déjà écrit.
        s.dossier = racine.join("copies").to_str().unwrap().into();
        s.mdp_sauvegarde = "court".into();
        assert!(matches!(
            session.creer(&s),
            Reponse::Echec {
                dossier_cree: true,
                ..
            }
        ));
        s.mdp_sauvegarde = MDP.into();
        assert!(matches!(session.creer(&s), Reponse::Ouvert(_)));
        assert_eq!(session.lignes().unwrap().len(), 1);
        drop(session);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn controles_des_etapes() {
        let mut s = saisie(Path::new(r"C:\copies"));
        assert!((0..ETAPES).all(|e| controler(e, &s) == Erreurs::default()));
        s.debut = "01/03/2027".into();
        s.fin = "31/12/2028".into();
        assert_eq!(
            controler(1, &s).fin,
            "La durée de l'exercice ne suit pas l'article 7."
        );
        s.fin = "31/12/27".into();
        assert!(!controler(1, &s).fin.is_empty());
        s.confirmation = "autre chose".into();
        assert!(!controler(2, &s).confirmation.is_empty());
        s.dossier = "relatif".into();
        assert!(!controler(ETAPE_SAUVEGARDES, &s).dossier.is_empty());
    }

    #[test]
    fn sauvegardes_reglage_manuelle_et_fermeture() {
        let racine = racine("sauvegardes");
        let donnees = racine.join("données");
        let mut session = Session::new(donnees.clone());
        let Reponse::Ouvert(o) = session.creer(&saisie(&racine.join("copies"))) else {
            panic!("création refusée");
        };
        assert!(o.alerte.is_empty() && o.prete);
        assert!(
            matches!(&session.sauvegarder()[..], [Reponse::Ouvert(o), Reponse::Retour(_, false)]
            if o.derniere.starts_with("Dernière sauvegarde"))
        );
        let autre = racine.join("autres copies");
        assert!(matches!(
            &session.regler(autre.to_str().unwrap(), MDP, MDP)[..],
            [Reponse::Ouvert(_), Reponse::Retour(_, false)]
        ));
        session.traiter(Ordre::Finir);
        let dossier = std::fs::read_dir(&autre)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(std::fs::read_dir(dossier).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn dossiers_interdits_refuses_sans_rien_creer() {
        let racine = racine("interdits");
        let donnees = racine.join("données");
        let mut session = Session::new(donnees.clone());
        session.interdits.push(racine.join("Kadenz"));
        for refuse in [
            donnees.join("copies"),
            racine.join("kadenz").join("x"),
            racine.join("ailleurs").join("..").join("Kadenz"),
        ] {
            assert!(matches!(
                session.creer(&saisie(&refuse)),
                Reponse::Echec {
                    dossier_cree: false,
                    ..
                }
            ));
        }
        assert!(!racine.exists());
    }

    #[test]
    fn dossier_deja_ecrit_repris_sans_second() {
        let racine = racine("attente");
        let mut session = Session::new(racine.join("données"));
        let mut s = saisie(&racine.join("copies"));
        s.mdp_sauvegarde = "court".into();
        session.creer(&s);
        // Comme après un échec d'ouverture : seul l'identifiant est resté.
        session.en_attente = session.identifiants().into_iter().next();
        session.dossier = None;
        session.utilisateur = None;
        s.mdp_sauvegarde = MDP.into();
        assert!(matches!(session.creer(&s), Reponse::Ouvert(_)));
        assert_eq!(session.identifiants().len(), 1);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn liste_illisible_et_panne_dites() {
        let racine = racine("pannes");
        std::fs::create_dir_all(&racine).unwrap();
        std::fs::write(racine.join("dossiers"), "pas un dossier").unwrap();
        let mut session = Session::new(racine.clone());
        assert!(matches!(&session.demarrer()[..], [Reponse::Echec { .. }]));
        assert!(
            matches!(&session.executer(Ordre::Paniquer)[..], [Reponse::Echec { erreurs, .. }, _]
            if erreurs.general == PANNE)
        );
        let _ = std::fs::remove_dir_all(racine);
    }

    /// Seconde relecture : une panne pendant le travail d'import ne doit pas
    /// laisser la fenêtre retenue (elle ne se fermerait plus).
    #[test]
    fn seconde_relecture_panne_pendant_l_import() {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use slint::platform::{Platform, WindowAdapter};
        struct P(Rc<MinimalSoftwareWindow>);
        impl Platform for P {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(self.0.clone())
            }
        }
        let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(P(w))).unwrap();
        let f = FenetrePrincipale::new().unwrap();
        let api = f.global::<SessionApi>();
        api.set_ecran(Ecran::Application);
        // Ce que « Importer » pose avant d'envoyer son travail.
        api.set_occupe(true);
        f.global::<crate::ImportKadenzApi>().set_etape(3);
        assert!(crate::import_kadenz::retenir(&f));
        let mut session = Session::new(racine("panne import"));
        for reponse in session.executer(Ordre::Travail(Box::new(|_| panic!("panne d'essai")))) {
            appliquer(&f, reponse);
        }
        assert!(
            !crate::import_kadenz::retenir(&f),
            "fenêtre toujours retenue, étape {}",
            f.global::<crate::ImportKadenzApi>().get_etape()
        );
    }
}
