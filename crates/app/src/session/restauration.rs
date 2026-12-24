//! Restauration d'une sauvegarde, depuis « Choisir un dossier », l'assistant ou
//! les Paramètres : aperçu, confirmation, puis échange sur le fil de travail.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use compta_stockage::{
    ApercuRestauration, Erreur, Genre, InfoSauvegarde, Pertes, Suivi, chercher_sauvegardes,
};
use slint::{ComponentHandle, ModelRc};

use super::{Ordre, Reponse, Session, modele};
use crate::{
    Confirmation, DossierListe, Ecran, FenetrePrincipale, Page, ReglagesApi, Rubrique,
    SauvegardeListe, SessionApi,
};

/// Une sauvegarde proposée à la restauration.
pub(super) struct LigneSauvegarde {
    chemin: String,
    date: String,
    detail: String,
    entreprise: String,
}

/// Ce que l'aperçu a montré.
pub(super) struct Demande {
    chemin: PathBuf,
    mot_de_passe: String,
    identifiant: String,
    entreprise: String,
}

fn taille(octets: u64) -> String {
    let ko = octets.div_ceil(1024);
    if ko < 1024 {
        return format!("{ko} Ko");
    }
    format!("{:.1} Mo", ko as f64 / 1024.0).replace('.', ",")
}

fn date(info: &InfoSauvegarde) -> String {
    info.date.format("%d/%m/%Y à %H:%M").to_string()
}

pub(super) fn ligne(info: &InfoSauvegarde, entreprise: &str) -> LigneSauvegarde {
    let genre = match info.genre {
        Genre::Automatique => "Automatique",
        Genre::Manuelle => "Manuelle",
    };
    LigneSauvegarde {
        chemin: info.chemin.display().to_string(),
        date: date(info),
        detail: format!("{genre} · {}", taille(info.taille)),
        entreprise: entreprise.into(),
    }
}

pub(super) fn modele_sauvegardes(lignes: Vec<LigneSauvegarde>) -> ModelRc<SauvegardeListe> {
    modele(
        lignes
            .into_iter()
            .map(|l| SauvegardeListe {
                chemin: l.chemin.into(),
                date: l.date.into(),
                detail: l.detail.into(),
                entreprise: l.entreprise.into(),
            })
            .collect(),
    )
}

/// Question posée avant l'échange : ce qui est repris, puis ce qui est perdu.
fn question(apercu: &ApercuRestauration, sauvegarde: &str) -> String {
    let depuis = sauvegarde
        .strip_prefix("du fichier ")
        .map(|_| "cette sauvegarde".to_string())
        .or_else(|| sauvegarde.strip_prefix("du ").map(|d| format!("le {d}")))
        .unwrap_or_else(|| "cette sauvegarde".into());
    let pluriel = |n: usize, un: &str, plusieurs: &str| match n {
        1 => format!("1 {un}"),
        _ => format!("{n} {plusieurs}"),
    };
    let pertes = match apercu.pertes {
        Pertes::DossierAbsent => "Ce poste n'a pas encore ce dossier : rien n'y est perdu.".into(),
        Pertes::Illisibles => "La base actuelle ne se lit pas : ce qu'elle contient de plus ne \
                               peut pas être compté et ne sera plus dans le dossier. Elle est \
                               mise de côté, pas effacée."
            .into(),
        Pertes::Comptees {
            ecritures,
            brouillards,
        } => {
            let perdu = if ecritures == 0 && brouillards == 0 {
                "Aucune écriture ni brouillard ne sera perdu.".into()
            } else {
                format!(
                    "Seront perdus : {} et {}.",
                    pluriel(ecritures, "écriture validée", "écritures validées"),
                    pluriel(brouillards, "brouillard", "brouillards"),
                )
            };
            format!(
                "{perdu} Les autres changements faits depuis {depuis} le seront : lettrages, \
                 clôtures, journaux, comptes, fiche, utilisateurs et mots de passe."
            )
        }
    };
    format!(
        "Restaurer « {} », sauvegarde {sauvegarde} ? {pertes}",
        apercu.raison_sociale.replace('?', ""),
    )
}

impl Session {
    /// Sauvegardes d'un dossier ou d'un fichier choisi. Dossier ouvert : les
    /// siennes seulement.
    pub(super) fn chercher(&mut self, texte: &str) -> Vec<Reponse> {
        self.a_restaurer = None;
        let chemin = PathBuf::from(texte.trim());
        if !chemin.is_absolute() {
            return refus("Choisissez le dossier des sauvegardes avec « Parcourir ».");
        }
        let lignes = if chemin.is_file() {
            vec![LigneSauvegarde {
                chemin: chemin.display().to_string(),
                date: chemin
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into()),
                detail: "Fichier choisi".into(),
                entreprise: String::new(),
            }]
        } else {
            let ouvert = self.dossier.as_ref().map(|d| d.identifiant().to_string());
            match chercher_sauvegardes(&chemin) {
                Ok(trouvees) => trouvees
                    .iter()
                    .filter(|t| ouvert.as_ref().is_none_or(|id| *id == t.identifiant))
                    .map(|t| ligne(&t.info, &t.entreprise))
                    .collect(),
                Err(e) => return refus(e.to_string()),
            }
        };
        vec![Reponse::Sauvegardes(lignes)]
    }

    /// Dossier ouvert : le droit du compte connecté, relu en base.
    fn droit_de_restaurer(&self) -> Result<Option<String>, String> {
        let Some(dossier) = &self.dossier else {
            return Ok(None);
        };
        let Some(u) = &self.utilisateur else {
            return Err("Connectez-vous pour restaurer ce dossier.".into());
        };
        dossier.exiger_restauration(u).map_err(|e| e.to_string())?;
        Ok(Some(dossier.identifiant().into()))
    }

    pub(super) fn apercu(&mut self, chemin: &str, mot_de_passe: String) -> Vec<Reponse> {
        self.a_restaurer = None;
        let attendu = match self.droit_de_restaurer() {
            Ok(attendu) => attendu,
            Err(message) => return refus(message),
        };
        // Une annulation précédente ne vaut plus ; la prochaine vaudra, même
        // cliquée avant que le travail commence.
        self.arret.store(false, Ordering::Relaxed);
        let chemin = PathBuf::from(chemin);
        let apercu =
            match self
                .depot
                .apercu_restauration(&chemin, &mot_de_passe, attendu.as_deref())
            {
                Ok(apercu) => apercu,
                Err(e) => return refus(e.to_string()),
            };
        // Sans compte connecté, rien de lisible ne s'écrase.
        if attendu.is_none() && matches!(apercu.pertes, Pertes::Comptees { .. }) {
            return refus(
                "Ce dossier est déjà sur ce poste : un administrateur s'y connecte et \
                 restaure depuis Paramètres > Sauvegardes.",
            );
        }
        let sauvegarde = quand(&chemin, &apercu.identifiant);
        let question = question(&apercu, &sauvegarde);
        // Rouge seulement quand ce poste a quelque chose à perdre.
        let danger = !matches!(apercu.pertes, Pertes::DossierAbsent);
        self.a_restaurer = Some(Demande {
            chemin,
            mot_de_passe,
            identifiant: apercu.identifiant,
            entreprise: apercu.raison_sociale,
        });
        vec![Reponse::AConfirmer(question, danger)]
    }

    /// Remplace la base par la sauvegarde confirmée. Pas de sauvegarde
    /// automatique avant : sa rotation pourrait supprimer celle qu'on reprend.
    /// L'ancienne base reste de côté.
    pub(super) fn restaurer(&mut self) -> Vec<Reponse> {
        let Some(demande) = self.a_restaurer.take() else {
            return refus("Choisissez à nouveau la sauvegarde.");
        };
        let ouvert = match self.droit_de_restaurer() {
            Ok(Some(id)) if id != demande.identifiant => {
                return refus("Cette sauvegarde est celle d'un autre dossier.");
            }
            Ok(ouvert) => ouvert,
            Err(message) => return refus(message),
        };
        if let Some(dossier) = self.dossier.take()
            && let Err(e) = dossier.fermer()
        {
            crate::donnees::consigner_erreur(&format!("Fermeture avant restauration : {e}"));
        }
        let restauree = {
            let suivi = Suivi {
                arret: Some(&self.arret),
                avancement: Some(&*self.avancement),
            };
            self.depot.restaurer(
                &demande.chemin,
                &demande.mot_de_passe,
                Some(&demande.identifiant),
                &suivi,
            )
        };
        match restauree {
            Ok(identifiant) => {
                self.utilisateur = None;
                self.en_attente = None;
                self.a_sauvegarder = false;
                match self.depot.ouvrir(&identifiant) {
                    Ok(dossier) => {
                        self.dossier = Some(dossier);
                        vec![Reponse::Restauree(demande.entreprise)]
                    }
                    Err(e) => self.revenir_a_la_liste(e.to_string()),
                }
            }
            Err(e) => {
                let message = match e {
                    Erreur::Annule => "Restauration annulée : rien n'a changé.".into(),
                    e => e.to_string(),
                };
                if ouvert.is_none() {
                    return refus(message);
                }
                match self.depot.ouvrir(&demande.identifiant) {
                    Ok(dossier) => {
                        self.dossier = Some(dossier);
                        refus(message)
                    }
                    Err(e) => self.revenir_a_la_liste(format!("{message} {e}")),
                }
            }
        }
    }

    /// La base ne se rouvre pas : plus de session, la liste dit pourquoi.
    fn revenir_a_la_liste(&mut self, message: String) -> Vec<Reponse> {
        self.dossier = None;
        self.utilisateur = None;
        self.a_sauvegarder = false;
        let lignes = self.lignes().unwrap_or_default();
        vec![Reponse::Dossiers(lignes), super::echec(message)]
    }
}

fn refus(message: impl Into<String>) -> Vec<Reponse> {
    vec![Reponse::Retour(message.into(), true)]
}

/// « du 12/03/2027 à 14:05 », ou le nom du fichier s'il a été renommé.
fn quand(chemin: &Path, identifiant: &str) -> String {
    chemin
        .parent()
        .and_then(|p| compta_stockage::liste_sauvegardes(p, identifiant).ok())
        .and_then(|l| l.into_iter().find(|s| s.chemin == chemin))
        .map_or_else(
            || {
                let nom = chemin.file_name().unwrap_or_default().to_string_lossy();
                format!("du fichier {nom}")
            },
            |s| format!("du {}", date(&s)),
        )
}

/// La question ne s'ouvre que si l'écran qui l'a demandée est encore là.
pub(super) fn confirmer(f: &FenetrePrincipale, question: &str, danger: bool) {
    let api = f.global::<SessionApi>();
    let la = api.get_ecran() == Ecran::Restauration
        || (api.get_ecran() == Ecran::Application
            && f.get_page() == Page::Parametres
            && f.global::<ReglagesApi>().get_rubrique() == Rubrique::Sauvegardes);
    if !la {
        return;
    }
    api.set_message_restauration(question.into());
    f.global::<Confirmation>()
        .invoke_demander(question.into(), "Restaurer".into(), danger);
}

/// Avancement envoyé à l'écran, au plus une fois par point gagné.
pub(super) fn avancement(faible: slint::Weak<FenetrePrincipale>) -> Box<dyn Fn(u64, u64)> {
    let dernier = Cell::new(u64::MAX);
    Box::new(move |fait, total| {
        let part = fait * 100 / total.max(1);
        if dernier.replace(part) != part {
            let _ = faible.upgrade_in_event_loop(move |f| {
                f.global::<SessionApi>().set_avancement(part as f32 / 100.0);
            });
        }
    })
}

/// Recherche sans casse ni accents français.
fn simple(texte: &str) -> String {
    texte
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            autre => autre,
        })
        .collect()
}

/// Fin d'un chemin, coupée à un séparateur : « …\\dossier\\sous-dossier ».
fn abreger(chemin: &str, place: usize) -> String {
    if chemin.chars().count() <= place {
        return chemin.into();
    }
    let debuts = chemin
        .char_indices()
        .filter(|(_, c)| matches!(c, '\\' | '/'));
    for (i, _) in debuts {
        if chemin[i..].chars().count() < place {
            return format!("…{}", &chemin[i..]);
        }
    }
    // Un seul nom, plus long que le champ : ses derniers caractères.
    let longueur = chemin.chars().count();
    let fin: String = chemin.chars().skip(longueur + 1 - place.max(2)).collect();
    format!("…{fin}")
}

/// Boîte de Windows. Sous le pilote d'essai, aucune ne s'ouvre : la réponse
/// vient de `COMPTA_ESSAI_CHOIX`.
fn choisir(f: &FenetrePrincipale, fichier: bool, depart: &str) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if std::env::var_os("COMPTA_ESSAI_PILOTE").is_some() {
        return std::env::var_os("COMPTA_ESSAI_CHOIX").map(PathBuf::from);
    }
    let mut boite = rfd::FileDialog::new().set_parent(&f.window().window_handle());
    if !depart.is_empty() {
        boite = boite.set_directory(depart);
    }
    if fichier {
        boite
            .set_title("Choisir une sauvegarde")
            .add_filter("Sauvegardes", &["kcs"])
            .pick_file()
    } else {
        boite.set_title("Dossier des sauvegardes").pick_folder()
    }
}

pub(super) fn installer(
    f: &FenetrePrincipale,
    demander: Rc<dyn Fn(Ordre)>,
    arret: Arc<AtomicBool>,
) {
    let api = f.global::<SessionApi>();
    api.on_abreger(|chemin, place| abreger(&chemin, place.max(0) as usize).into());
    api.on_chercher_sauvegardes({
        let demander = demander.clone();
        move |chemin| demander(Ordre::Chercher(chemin.to_string()))
    });
    api.on_apercu_restauration({
        let demander = demander.clone();
        move |chemin, mot_de_passe| {
            demander(Ordre::Apercu(chemin.to_string(), mot_de_passe.to_string()));
        }
    });
    api.on_restaurer({
        let faible = f.as_weak();
        move || {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            api.set_avancement(0.0);
            api.set_restauration_en_cours(true);
            demander(Ordre::Restaurer);
        }
    });
    api.on_annuler_restauration(move || arret.store(true, Ordering::Relaxed));
    api.on_ouvrir_restauration({
        let faible = f.as_weak();
        move || {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            api.set_sauvegardes(modele_sauvegardes(Vec::new()));
            api.set_sauvegarde_choisie("".into());
            api.set_retour("".into());
            api.set_message_restauration("".into());
            api.set_ecran(Ecran::Restauration);
        }
    });
    api.on_parcourir({
        let faible = f.as_weak();
        move |fichier, depart| {
            faible
                .upgrade()
                .and_then(|f| choisir(&f, fichier, &depart))
                .map_or_else(Default::default, |c| c.display().to_string().into())
        }
    });
    api.on_filtrer({
        let faible = f.as_weak();
        move |texte| {
            let Some(f) = faible.upgrade() else { return };
            let api = f.global::<SessionApi>();
            let cherche = simple(texte.trim());
            let tous = api.get_dossiers();
            let gardes: Vec<DossierListe> = slint::Model::iter(&tous)
                .filter(|d| simple(&d.nom).contains(&cherche))
                .collect();
            api.set_dossiers_filtres(modele(gardes));
        }
    });
}

#[cfg(test)]
mod essais {
    use super::super::essais::{MDP, racine, saisie};
    use super::*;

    /// Dossier neuf, une sauvegarde manuelle : rend aussi le fichier.
    fn prepare(nom: &str) -> (PathBuf, Session, String) {
        let racine = racine(nom);
        let mut session = Session::new(racine.join("données"));
        session.creer(&saisie(&racine.join("copies œuvre")));
        session.sauvegarder();
        let copie = sauvegardes(&session).remove(0);
        (racine, session, copie)
    }

    fn sauvegardes(session: &Session) -> Vec<String> {
        match session.ouverture() {
            Reponse::Ouvert(o) => o.sauvegardes_faites.into_iter().map(|l| l.chemin).collect(),
            _ => panic!("dossier illisible"),
        }
    }

    fn message(reponses: &[Reponse]) -> &str {
        match reponses {
            [Reponse::Retour(m, true)] => m,
            [Reponse::AConfirmer(m, _)] => m,
            _ => panic!("réponse inattendue"),
        }
    }

    #[test]
    fn restaurer_le_dossier_ouvert_annonce_les_pertes() {
        let (racine, mut session, copie) = prepare("restauration ouverte");
        let refus = session.apercu(&copie, "autre mot de passe".into());
        assert!(message(&refus).contains("mot de passe incorrect"));
        assert!(session.utilisateur.is_some() && session.a_restaurer.is_none());

        let apercu = session.apercu(&copie, MDP.into());
        assert!(matches!(&apercu[..], [Reponse::AConfirmer(_, true)]));
        let question = message(&apercu);
        assert!(
            question.starts_with("Restaurer « Voltania Génie Électrique SARL », sauvegarde du ")
                && question.contains(
                    "Aucune écriture ni brouillard ne sera perdu. Les autres changements"
                ),
            "{question}"
        );
        assert!(matches!(&session.restaurer()[..], [Reponse::Restauree(_)]));
        assert!(session.utilisateur.is_none() && !session.a_sauvegarder);
        assert!(matches!(
            session.connecter("essai", MDP),
            Reponse::Ouvert(_)
        ));
        // Une confirmation ne vaut qu'une fois.
        assert!(message(&session.restaurer()).starts_with("Choisissez"));
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn la_plus_ancienne_automatique_reste_restaurable() {
        let (racine, mut session, _) = prepare("restauration rotation");
        let dossier = session.dossier.as_ref().unwrap();
        for _ in 0..compta_stockage::AUTOMATIQUES_GARDEES {
            dossier.sauvegarde_automatique(&Suivi::default()).unwrap();
        }
        let ancienne = sauvegardes(&session)
            .into_iter()
            .rfind(|c| c.contains("-auto-"))
            .unwrap();
        session.apercu(&ancienne, MDP.into());
        assert!(matches!(&session.restaurer()[..], [Reponse::Restauree(_)]));
        assert!(Path::new(&ancienne).is_file());
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn un_chemin_long_est_coupe_a_un_separateur() {
        let chemin = r"C:\Utilisateurs\Aïcha\copies n°1\Été";
        assert_eq!(abreger(chemin, 80), chemin);
        assert_eq!(abreger(chemin, 18), r"…\copies n°1\Été");
        assert_eq!(abreger(r"C:\abcdefghij", 6), "…fghij");
    }

    #[test]
    fn restaurer_sur_un_poste_neuf_et_droit_refuse() {
        let (racine, mut session, copie) = prepare("restauration neuve");
        // Un compte de saisie n'a pas le droit.
        let admin = session.utilisateur.clone().unwrap();
        session
            .dossier
            .as_mut()
            .unwrap()
            .creer_utilisateur(
                &admin,
                &compta_stockage::NouvelUtilisateur {
                    nom_complet: "Saisie d'essai".into(),
                    identifiant: "saisie".into(),
                    mot_de_passe: MDP.into(),
                    role: compta_stockage::Role::Saisie,
                },
            )
            .unwrap();
        session.connecter("saisie", MDP);
        assert!(message(&session.apercu(&copie, MDP.into())).contains("sauvegarder"));
        assert!(session.a_restaurer.is_none());

        // Poste neuf : la recherche dans l'emplacement trouve la sauvegarde.
        let mut neuf = Session::new(racine.join("poste neuf"));
        let emplacement = racine.join("copies œuvre");
        let trouvees = neuf.chercher(emplacement.to_str().unwrap());
        let [Reponse::Sauvegardes(lignes)] = &trouvees[..] else {
            panic!("rien trouvé");
        };
        assert_eq!(lignes[0].entreprise, "Voltania Génie Électrique SARL");
        let question = neuf.apercu(&lignes[0].chemin, MDP.into());
        assert!(message(&question).contains("rien n'y est perdu"));
        // Rien à perdre : bouton bleu, pas rouge.
        assert!(matches!(&question[..], [Reponse::AConfirmer(_, false)]));
        assert!(matches!(&neuf.restaurer()[..], [Reponse::Restauree(_)]));
        assert_eq!(neuf.lignes().unwrap().len(), 1);
        assert!(matches!(neuf.connecter("essai", MDP), Reponse::Ouvert(_)));
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn une_restauration_annulee_garde_le_dossier() {
        let (racine, mut session, copie) = prepare("restauration annulée");
        session.apercu(&copie, MDP.into());
        let arret = session.arret.clone();
        session.avancement = Box::new(move |_, _| arret.store(true, Ordering::Relaxed));
        let reponses = session.restaurer();
        assert!(message(&reponses).contains("annulée"));
        assert!(matches!(session.ouverture(), Reponse::Ouvert(_)));
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn la_recherche_de_dossier_ignore_les_accents() {
        assert!(simple("Voltania Génie Électrique").contains(&simple("genie elec")));
    }
}
