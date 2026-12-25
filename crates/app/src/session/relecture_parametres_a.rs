//! Relecture contradictoire A : restauration et comptes. Chaque essai énonce le
//! comportement sûr ; il échoue tant que le défaut est là.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use compta_stockage::{NouvelUtilisateur, Role};

use super::essais::{MDP, racine, saisie};
use super::parametres::Geste;
use super::{Ordre, Reponse, Session};

/// Dossier neuf, plus un second compte « autre » du rôle demandé.
fn prepare(nom: &str, role: Role) -> (PathBuf, Session, i64) {
    let racine = racine(nom);
    let mut session = Session::new(racine.join("données"));
    session.creer(&saisie(&racine.join("copies œuvre")));
    session.compte(Geste::Ajouter(
        NouvelUtilisateur {
            nom_complet: "Aïcha d'essai".into(),
            identifiant: "autre".into(),
            mot_de_passe: MDP.into(),
            role,
        },
        MDP.into(),
    ));
    let u = session.utilisateur.clone().unwrap();
    let id = session
        .dossier
        .as_ref()
        .unwrap()
        .utilisateurs(&u)
        .unwrap()
        .into_iter()
        .find(|c| c.identifiant == "autre")
        .unwrap()
        .id;
    (racine, session, id)
}

fn copie(session: &mut Session) -> String {
    session.sauvegarder();
    let d = session.dossier.as_ref().unwrap();
    let emplacement = d.reglage_sauvegarde().unwrap().unwrap().dossier;
    compta_stockage::liste_sauvegardes(&emplacement, d.identifiant()).unwrap()[0]
        .chemin
        .display()
        .to_string()
}

fn role_de(session: &mut Session, identifiant: &str) -> Option<Role> {
    session.connecter(identifiant, MDP);
    session
        .utilisateur
        .as_ref()
        .filter(|u| u.identifiant == identifiant)
        .map(|u| u.role)
}

#[test]
fn un_comptable_ne_redevient_pas_administrateur_en_restaurant() {
    let (racine, mut session, id) = prepare("relecture promotion", Role::Administrateur);
    let ancienne = copie(&mut session);
    session.compte(Geste::Role(id, Role::Comptable));
    assert_eq!(role_de(&mut session, "autre"), Some(Role::Comptable));
    session.apercu(&ancienne, MDP.into());
    session.restaurer();
    session.utilisateur = None;
    let apres = role_de(&mut session, "autre");
    let _ = std::fs::remove_dir_all(racine);
    assert_ne!(
        apres,
        Some(Role::Administrateur),
        "comptable redevenu administrateur"
    );
}

#[test]
fn sans_connexion_un_dossier_lisible_ne_s_ecrase_pas() {
    let (racine, mut session, id) = prepare("relecture contournement", Role::Administrateur);
    let ancienne = copie(&mut session);
    session.compte(Geste::Activer(id, false));
    // Le compte désactivé n'entre plus.
    session.utilisateur = None;
    assert_eq!(role_de(&mut session, "autre"), None);
    session.apercu(&ancienne, MDP.into());
    assert!(
        session.a_restaurer.is_none(),
        "refusé tant que le dossier est ouvert"
    );
    // « Changer de dossier », puis « Restaurer une sauvegarde ».
    session.traiter(Ordre::Lister);
    session.apercu(&ancienne, MDP.into());
    let reponses = session.restaurer();
    let restauree = matches!(&reponses[..], [Reponse::Restauree(_)]);
    let id = session.identifiants().into_iter().next().unwrap();
    session.choisir(&id, String::new());
    let apres = role_de(&mut session, "autre");
    let _ = std::fs::remove_dir_all(racine);
    assert!(
        !restauree,
        "restauré sans compte ; rôle du compte désactivé : {apres:?}"
    );
}

#[test]
fn un_echange_interrompu_ne_fait_pas_disparaitre_le_dossier() {
    let (racine, mut session, _) = prepare("relecture coupure", Role::Saisie);
    let sauvegarde = copie(&mut session);
    let base = session.dossier.as_ref().unwrap().chemin().to_path_buf();
    session.traiter(Ordre::Lister);
    // État laissé par un arrêt entre les deux renommages de `echanger`.
    let avec = |s: &str| PathBuf::from(format!("{}{s}", base.display()));
    std::fs::copy(&base, avec(".restauration")).unwrap();
    // Le témoin, écrit avant le premier renommage.
    std::fs::write(avec(".echange"), ".avant-restauration-20270101-000000").unwrap();
    std::fs::rename(&base, avec(".avant-restauration-20270101-000000")).unwrap();

    let mut relance = Session::new(racine.join("données"));
    let reponses = relance.demarrer();
    let montres = match &reponses[0] {
        Reponse::Dossiers(l) => l.len(),
        _ => 0,
    };
    let question = match &relance.apercu(&sauvegarde, MDP.into())[..] {
        [Reponse::AConfirmer(q, _)] => q.clone(),
        _ => String::new(),
    };
    let _ = std::fs::remove_dir_all(racine);
    assert!(
        montres == 1 && !question.contains("rien n'y est perdu"),
        "dossiers montrés : {montres} ; question : {question}"
    );
}

#[test]
fn une_annulation_deja_demandee_vaut() {
    let (racine, mut session, _) = prepare("relecture annulation", Role::Saisie);
    let sauvegarde = copie(&mut session);
    session.apercu(&sauvegarde, MDP.into());
    // « Annuler » cliqué avant que le fil de travail ne commence.
    session.arret.store(true, Ordering::Relaxed);
    let restauree = matches!(&session.restaurer()[..], [Reponse::Restauree(_)]);
    let _ = std::fs::remove_dir_all(racine);
    assert!(!restauree, "annulation perdue, base remplacée");
}

#[test]
fn changer_le_role_ne_reactive_pas() {
    let (racine, mut session, id) = prepare("relecture réactivation", Role::Saisie);
    session.compte(Geste::Activer(id, false));
    session.compte(Geste::Role(id, Role::Comptable));
    let apres = role_de(&mut session, "autre");
    let _ = std::fs::remove_dir_all(racine);
    assert_eq!(apres, None, "compte désactivé reconnecté");
}

#[test]
fn un_fichier_tronque_laisse_la_base_en_place() {
    let (racine, mut session, _) = prepare("relecture tronquée", Role::Saisie);
    let sauvegarde = copie(&mut session);
    let octets = std::fs::read(&sauvegarde).unwrap();
    let tronquee = Path::new(&sauvegarde).with_file_name("tronquée n°1 %20 #.kcs");
    for longueur in [0, 100, 4096, octets.len() / 2, octets.len() - 1] {
        std::fs::write(&tronquee, &octets[..longueur]).unwrap();
        let chemin = tronquee.to_str().unwrap();
        session.apercu(chemin, MDP.into());
        if session.a_restaurer.is_some() {
            let reponses = session.restaurer();
            assert!(
                matches!(&reponses[..], [Reponse::Retour(_, true)]),
                "tronquée à {longueur} restaurée"
            );
        }
        assert!(
            matches!(session.ouverture(), Reponse::Ouvert(_)),
            "{longueur}"
        );
    }
    let _ = std::fs::remove_dir_all(racine);
}
