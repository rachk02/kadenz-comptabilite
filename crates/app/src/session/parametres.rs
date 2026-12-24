//! Paramètres qui écrivent dans le dossier : fiche de l'entreprise et comptes
//! des utilisateurs. Le stockage contrôle les droits.

use std::rc::Rc;

use compta_stockage::{Dossier, Fiche, NouvelUtilisateur, Role, Utilisateur};
use slint::ComponentHandle;

use super::{Ordre, Reponse, Session};
use crate::{FenetrePrincipale, SessionApi};

pub(crate) enum Geste {
    Ajouter(NouvelUtilisateur, String),
    Role(i64, Role),
    Activer(i64, bool),
    /// Compte visé, mot de passe actuel (le sien), nouveau, confirmation.
    MotDePasse(i64, String, String, String),
}

const DIFFERENTS: &str = "Les deux mots de passe ne correspondent pas.";

fn refus(message: impl Into<String>) -> Vec<Reponse> {
    vec![Reponse::Retour(message.into(), true)]
}

impl Session {
    pub(super) fn enregistrer_fiche(&mut self, fiche: &Fiche) -> Vec<Reponse> {
        let (Some(dossier), Some(u)) = (self.dossier.as_mut(), self.utilisateur.as_ref()) else {
            return refus("Aucun dossier n'est ouvert.");
        };
        let nette = Fiche {
            raison_sociale: fiche.raison_sociale.trim().into(),
            forme_juridique: fiche.forme_juridique.trim().into(),
            adresse: fiche.adresse.trim().into(),
            immatriculation: fiche.immatriculation.trim().into(),
            numero_fiscal: fiche.numero_fiscal.trim().into(),
        };
        match dossier.modifier_fiche(u, &nette) {
            Ok(()) => vec![
                Reponse::FicheEnregistree(Box::new(nette)),
                self.ouverture(),
                Reponse::Retour("Fiche enregistrée.".into(), false),
            ],
            Err(e) => refus(e.to_string()),
        }
    }

    pub(super) fn compte(&mut self, geste: Geste) -> Vec<Reponse> {
        let (Some(dossier), Some(u)) = (self.dossier.as_mut(), self.utilisateur.as_ref()) else {
            return refus("Aucun dossier n'est ouvert.");
        };
        let (fait, message) = match geste {
            Geste::Ajouter(nouveau, confirmation) => {
                if nouveau.mot_de_passe != confirmation {
                    return refus(DIFFERENTS);
                }
                (
                    dossier.creer_utilisateur(u, &nouveau).map(drop),
                    "Utilisateur ajouté.",
                )
            }
            // Changer le rôle ne touche pas à l'état du compte, et inversement.
            Geste::Role(id, role) => {
                let Some((_, actif)) = etat(dossier, u, id) else {
                    return refus("Compte introuvable.");
                };
                (
                    dossier.modifier_utilisateur(u, id, role, actif),
                    "Rôle enregistré.",
                )
            }
            Geste::Activer(id, actif) => {
                let Some((role, _)) = etat(dossier, u, id) else {
                    return refus("Compte introuvable.");
                };
                (
                    dossier.modifier_utilisateur(u, id, role, actif),
                    if actif {
                        "Compte réactivé."
                    } else {
                        "Compte désactivé."
                    },
                )
            }
            Geste::MotDePasse(id, actuel, nouveau, confirmation) => {
                if nouveau != confirmation {
                    return refus(DIFFERENTS);
                }
                let fait = if id == u.id {
                    dossier.changer_mot_de_passe(u, &actuel, &nouveau)
                } else {
                    dossier.reinitialiser_mot_de_passe(u, id, &nouveau)
                };
                (fait, "Mot de passe changé.")
            }
        };
        if let Err(e) = fait {
            return refus(e.to_string());
        }
        // Son propre compte a pu changer : relu, ou refermé s'il est désactivé.
        match dossier.relire_utilisateur(u) {
            Ok(relu) => {
                self.utilisateur = Some(relu);
                vec![
                    Reponse::CompteEnregistre,
                    self.ouverture(),
                    Reponse::Retour(message.into(), false),
                ]
            }
            Err(_) => {
                self.utilisateur = None;
                vec![Reponse::Deconnecte]
            }
        }
    }
}

/// Rôle et état actuels d'un compte du dossier.
fn etat(dossier: &Dossier, u: &Utilisateur, id: i64) -> Option<(Role, bool)> {
    let comptes = dossier.utilisateurs(u).ok()?;
    comptes
        .into_iter()
        .find(|c| c.id == id)
        .map(|c| (c.role, c.actif))
}

fn role(rang: i32) -> Role {
    usize::try_from(rang)
        .ok()
        .and_then(|r| Role::TOUS.get(r).copied())
        .unwrap_or(Role::Consultation)
}

pub(super) fn installer(f: &FenetrePrincipale, demander: Rc<dyn Fn(Ordre)>) {
    let api = f.global::<SessionApi>();
    api.on_enregistrer_fiche({
        let demander = demander.clone();
        move |s| {
            demander(Ordre::Fiche(Box::new(Fiche {
                raison_sociale: s.raison.into(),
                forme_juridique: s.forme.into(),
                adresse: s.adresse.into(),
                immatriculation: s.rccm.into(),
                numero_fiscal: s.ifu.into(),
            })));
        }
    });
    api.on_ajouter_utilisateur({
        let demander = demander.clone();
        move |nom, identifiant, rang, mot_de_passe, confirmation| {
            let nouveau = NouvelUtilisateur {
                nom_complet: nom.into(),
                identifiant: identifiant.into(),
                mot_de_passe: mot_de_passe.into(),
                role: role(rang),
            };
            demander(Ordre::Compte(Geste::Ajouter(nouveau, confirmation.into())));
        }
    });
    api.on_changer_role({
        let demander = demander.clone();
        move |id, rang| demander(Ordre::Compte(Geste::Role(id.into(), role(rang))))
    });
    api.on_activer_compte({
        let demander = demander.clone();
        move |id, actif| demander(Ordre::Compte(Geste::Activer(id.into(), actif)))
    });
    api.on_changer_mot_de_passe(move |id, actuel, nouveau, confirmation| {
        demander(Ordre::Compte(Geste::MotDePasse(
            id.into(),
            actuel.into(),
            nouveau.into(),
            confirmation.into(),
        )));
    });
}

#[cfg(test)]
mod essais {
    use super::super::essais::{MDP, racine, saisie};
    use super::*;

    fn refuse(reponses: &[Reponse], attendu: &str) {
        assert!(
            matches!(reponses, [Reponse::Retour(m, true)] if m.contains(attendu)),
            "{attendu}"
        );
    }

    #[test]
    fn fiche_modifiee_et_relue() {
        let racine = racine("fiche");
        let mut session = Session::new(racine.join("données"));
        session.creer(&saisie(&racine.join("copies")));
        let mut fiche = Fiche {
            raison_sociale: " Voltania Génie Électrique & Fils ".into(),
            immatriculation: "RCCM d'essai".into(),
            ..Fiche::default()
        };
        let reponses = session.enregistrer_fiche(&fiche);
        assert!(matches!(&reponses[..], [_, Reponse::Ouvert(o), _]
            if o.fiche.raison_sociale == "Voltania Génie Électrique & Fils"
                && o.fiche.immatriculation == "RCCM d'essai"
                && o.fiche.forme_juridique.is_empty()));
        fiche.raison_sociale = "  ".into();
        refuse(&session.enregistrer_fiche(&fiche), "obligatoire");
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn comptes_ajoutes_modifies_et_dernier_administrateur_garde() {
        let racine = racine("comptes");
        let mut session = Session::new(racine.join("données"));
        session.creer(&saisie(&racine.join("copies")));
        let admin = session.utilisateur.clone().unwrap().id;
        let nouveau = NouvelUtilisateur {
            nom_complet: "Aïcha d'essai".into(),
            identifiant: "aïcha".into(),
            mot_de_passe: MDP.into(),
            role: Role::Saisie,
        };
        refuse(
            &session.compte(Geste::Ajouter(nouveau.clone(), "autre".into())),
            "correspondent",
        );
        session.compte(Geste::Ajouter(nouveau, MDP.into()));
        refuse(
            &session.compte(Geste::Activer(admin, false)),
            "administrateur",
        );
        refuse(
            &session.compte(Geste::Role(admin, Role::Comptable)),
            "administrateur",
        );

        let Reponse::Ouvert(o) = session.ouverture() else {
            panic!("dossier illisible");
        };
        let autre = o
            .comptes
            .iter()
            .find(|c| c.identifiant == "aïcha")
            .unwrap()
            .id;
        const NEUF: &str = "Nouveau mot de passe é2";
        session.compte(Geste::MotDePasse(
            autre,
            String::new(),
            NEUF.into(),
            NEUF.into(),
        ));
        refuse(
            &session.compte(Geste::MotDePasse(
                admin,
                "faux mot".into(),
                NEUF.into(),
                NEUF.into(),
            )),
            "actuel",
        );
        session.compte(Geste::Role(autre, Role::Administrateur));
        // Désactiver son propre compte referme la session.
        assert!(matches!(
            &session.compte(Geste::Activer(admin, false))[..],
            [Reponse::Deconnecte]
        ));
        assert!(matches!(
            session.connecter("essai", MDP),
            Reponse::Echec { .. }
        ));
        assert!(matches!(
            session.connecter("aïcha", NEUF),
            Reponse::Ouvert(_)
        ));
        let _ = std::fs::remove_dir_all(racine);
    }
}
