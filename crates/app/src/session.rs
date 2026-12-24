//! Dossier ouvert : premier lancement, choix du dossier, connexion et
//! déconnexion. Base, fichiers et hachage sont faits par un seul fil de travail ;
//! le fil de l'interface ne fait que contrôler la saisie et afficher.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use compta_domaine::{CodeExercice, Exercice, Monnaie, Pays};
use compta_stockage::{
    Depot, Dossier, Fiche, LONGUEUR_MIN_MOT_DE_PASSE, NouveauDossier, NouvelUtilisateur, Resultat,
    Role, Systeme, Utilisateur,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{
    Compte, DossierListe, Ecran, Entreprise, Erreurs, FenetrePrincipale, Pied, Saisie, SessionApi,
};

/// Pays des dossiers créés par cette version : code, nom, monnaie et symbole.
const PAYS: (&str, &str, &str, &str) = ("BF", "Burkina Faso", "XOF", "F CFA");
const NOM_MONNAIE: &str = "Franc CFA";
/// Deux avancées plus rapprochées que ceci sont un double clic.
const DOUBLE_CLIC: Duration = Duration::from_millis(500);
const ETAPE_SAUVEGARDES: i32 = 3;
const ETAPES: i32 = 4;

enum Ordre {
    Demarrer,
    Lister,
    Choisir(String),
    Creer(Box<Saisie>),
    Connecter(String, String),
    Deconnecter,
    Finir,
}

struct Ligne {
    identifiant: String,
    nom: String,
    erreur: String,
}

/// Ce que l'interface montre d'un dossier ouvert.
struct Ouverture {
    fiche: Fiche,
    pays: String,
    monnaie: String,
    systeme: Systeme,
    exercice: String,
    sauvegardes: String,
    utilisateur: (String, Role),
    comptes: Vec<(String, String, Role, bool)>,
}

enum Reponse {
    Dossiers(Vec<Ligne>),
    Connexion(String),
    Ouvert(Box<Ouverture>),
    Deconnecte,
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
}

impl Session {
    fn new(racine: PathBuf) -> Self {
        Session {
            depot: Depot::new(&racine),
            racine,
            dossier: None,
            utilisateur: None,
        }
    }

    fn lignes(&self) -> Resultat<Vec<Ligne>> {
        let mut lignes: Vec<Ligne> = self
            .depot
            .dossiers()?
            .into_iter()
            .map(|d| match d.raison_sociale {
                Ok(nom) => Ligne {
                    identifiant: d.identifiant,
                    nom,
                    erreur: String::new(),
                },
                Err(e) => Ligne {
                    nom: d.identifiant.clone(),
                    identifiant: d.identifiant,
                    erreur: e.to_string(),
                },
            })
            .collect();
        lignes.sort_by_key(|l| l.nom.to_lowercase());
        Ok(lignes)
    }

    fn choisir(&mut self, identifiant: &str, nom: String) -> Reponse {
        match self.depot.ouvrir(identifiant) {
            Ok(dossier) => {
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
            Ok(Ouverture {
                fiche: dossier.fiche(u)?,
                pays: pays.nom().into(),
                monnaie: format!("{} ({})", pays.monnaie().symbole(), pays.monnaie().code()),
                systeme,
                exercice: exercice.unwrap_or_default(),
                // Un réglage abîmé n'empêche pas d'entrer : la ligne le dit.
                sauvegardes: match dossier.reglage_sauvegarde() {
                    Ok(r) => r.map_or_else(String::new, |r| r.dossier.display().to_string()),
                    Err(e) => e.to_string(),
                },
                utilisateur: (u.nom_complet.clone(), u.role),
                comptes: dossier
                    .utilisateurs(u)?
                    .into_iter()
                    .map(|c| (c.nom_complet, c.identifiant, c.role, c.actif))
                    .collect(),
            })
        })();
        match lue {
            Ok(o) => Reponse::Ouvert(Box::new(o)),
            Err(e) => echec(e),
        }
    }

    /// L'emplacement des sauvegardes est utilisable et hors des données : contrôlé
    /// avant de créer le dossier, qui ne se supprime pas.
    fn emplacement(&self, texte: &str) -> Result<PathBuf, String> {
        let chemin = PathBuf::from(texte.trim());
        let donnees = self.racine.join("dossiers");
        let bas = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        let dedans = "Les sauvegardes ne se rangent pas dans le dossier des données.";
        if !chemin.is_absolute() {
            return Err("Le dossier des sauvegardes doit être un chemin complet.".into());
        }
        if bas(&chemin).starts_with(bas(&donnees)) {
            return Err(dedans.into());
        }
        let erreur = |e: std::io::Error| compta_stockage::Erreur::from(e).to_string();
        std::fs::create_dir_all(&chemin).map_err(erreur)?;
        std::fs::create_dir_all(&donnees).map_err(erreur)?;
        let reel = |p: &Path| p.canonicalize().map(|c| bas(&c)).map_err(erreur);
        if reel(&chemin)?.starts_with(reel(&donnees)?) {
            return Err(dedans.into());
        }
        Ok(chemin)
    }

    /// Crée le dossier, connecte l'administrateur, puis règle les sauvegardes. Si
    /// seules les sauvegardes échouent, le dossier est gardé : un nouvel essai ne
    /// les règle que, et n'en crée pas un second.
    fn creer(&mut self, s: &Saisie) -> Reponse {
        let dossier_cree = self.utilisateur.is_some();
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
            let cree = self.depot.creer(&nouveau).and_then(|mut dossier| {
                let u = dossier.connecter(&s.identifiant, &s.mot_de_passe)?;
                Ok((dossier, u))
            });
            match cree {
                Ok((dossier, u)) => {
                    self.dossier = Some(dossier);
                    self.utilisateur = Some(u);
                }
                Err(e) => return echec(e),
            }
        }
        let (Some(dossier), Some(u)) = (self.dossier.as_mut(), self.utilisateur.as_ref()) else {
            return echec("Aucun dossier n'est ouvert.");
        };
        match dossier.regler_sauvegarde(u, &emplacement, &s.mdp_sauvegarde) {
            Ok(_) => self.ouverture(),
            Err(e) => sur_les_sauvegardes(e.to_string(), true),
        }
    }

    fn traiter(&mut self, ordre: Ordre) -> Vec<Reponse> {
        match ordre {
            Ordre::Demarrer => self.demarrer(),
            Ordre::Lister => {
                self.dossier = None;
                self.utilisateur = None;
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
            Ordre::Finir => Vec::new(),
        }
    }
}

fn modele<T: Clone + 'static>(lignes: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(lignes))
}

/// Vide tout ce qui vient du compte connecté.
fn oublier(f: &FenetrePrincipale) {
    let pied = f.global::<Pied>();
    pied.set_utilisateur("".into());
    pied.set_etat_donnees("".into());
    let api = f.global::<SessionApi>();
    api.set_entreprise(Entreprise::default());
    api.set_comptes(modele(Vec::new()));
}

fn appliquer(f: &FenetrePrincipale, reponse: Reponse) {
    let api = f.global::<SessionApi>();
    api.set_occupe(false);
    match reponse {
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
                    })
                    .collect(),
            ));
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
            let o = *o;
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
            });
            api.set_comptes(modele(
                o.comptes
                    .into_iter()
                    .map(|(nom, identifiant, role, actif)| Compte {
                        nom: nom.into(),
                        identifiant: identifiant.into(),
                        role: if actif {
                            libelle_role(role).into()
                        } else {
                            "Désactivé".into()
                        },
                    })
                    .collect(),
            ));
            let pied = f.global::<Pied>();
            let (nom, role) = o.utilisateur;
            pied.set_utilisateur(format!("{nom} ({})", libelle_role(role)).into());
            pied.set_etat_donnees("Données enregistrées".into());
            api.set_erreurs(Erreurs::default());
            api.set_dossier_cree(false);
            api.set_ecran(Ecran::Application);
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
    let poignee = std::thread::spawn(move || {
        let mut session = Session::new(racine);
        for ordre in reception {
            if matches!(ordre, Ordre::Finir) {
                break;
            }
            for reponse in session.traiter(ordre) {
                // Boucle déjà finie : la fenêtre se ferme, rien à afficher.
                let _ = faible.upgrade_in_event_loop(move |f| appliquer(&f, reponse));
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
            api.set_occupe(true);
            let _ = envoi.send(ordre);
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

    const MDP: &str = "Mot-de-passe d'essai é1";

    fn racine(nom: &str) -> PathBuf {
        let racine =
            std::env::temp_dir().join(format!("compta essai é {nom} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        racine
    }

    fn saisie(sauvegardes: &Path) -> Saisie {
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
        assert_eq!(cree.monnaie, "F CFA (XOF)");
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
}
