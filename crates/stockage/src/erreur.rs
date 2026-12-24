//! Refus du stockage, en phrases françaises.

use std::fmt;

use compta_domaine::Rupture;
use compta_domaine::chaine::MotifRupture;
use compta_domaine::message::MessageCompose;

use crate::droits::Droit;

#[derive(Debug)]
pub enum Erreur {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// Règle comptable refusée par le domaine.
    Domaine(compta_domaine::Erreur),
    /// Refus du stockage, à traduire par son modèle.
    Refus(MessageCompose),
    /// La base vient d'une version plus récente du logiciel.
    VersionSchemaInconnue {
        base: u32,
        application: u32,
    },
    /// Identifiant inconnu, mot de passe faux ou compte désactivé.
    ConnexionRefusee,
    /// Le dossier resterait sans administrateur actif.
    DernierAdmin,
    Interdit(Droit),
    CleIntrouvable,
    CleAutreCompte,
    CleEndommagee,
    BaseIndechiffrable,
    /// Première rupture de la chaîne des écritures.
    Chaine(Rupture),
    /// Tâche longue arrêtée à la demande : rien n'a été écrit.
    Annule,
}

pub type Resultat<T> = Result<T, Erreur>;

pub(crate) fn refus(modele: &'static str, valeurs: &[&dyn fmt::Display]) -> Erreur {
    Erreur::Refus(MessageCompose::new(modele, valeurs))
}

impl Erreur {
    pub fn message(&self) -> MessageCompose {
        let m = |modele| MessageCompose::new(modele, &[]);
        match self {
            Erreur::Sqlite(e) => MessageCompose::new("Erreur de base de données : {}.", &[e]),
            Erreur::Io(e) => MessageCompose::new("Erreur de fichier : {}.", &[e]),
            Erreur::Domaine(e) => e.message(),
            Erreur::Refus(message) => message.clone(),
            Erreur::VersionSchemaInconnue { base, application } => MessageCompose::new(
                "Le dossier est au format {}, ce logiciel ne connaît que le format {} : mettez-le à jour.",
                &[base, application],
            ),
            Erreur::ConnexionRefusee => m("Identifiant ou mot de passe incorrect."),
            Erreur::DernierAdmin => m("Le dossier doit garder au moins un administrateur actif."),
            Erreur::Interdit(droit) => {
                MessageCompose::new("Votre rôle ne permet pas cette action : {}.", &[droit])
            }
            Erreur::CleIntrouvable => {
                m("La clé de la base est introuvable : restaurez une sauvegarde.")
            }
            Erreur::CleAutreCompte => m(
                "La clé de la base a été créée sur un autre poste ou un autre compte Windows : restaurez une sauvegarde.",
            ),
            Erreur::CleEndommagee => {
                m("La clé de la base est endommagée : restaurez une sauvegarde.")
            }
            Erreur::BaseIndechiffrable => {
                m("La base ne s'ouvre pas avec sa clé : restaurez une sauvegarde.")
            }
            Erreur::Annule => m("Tâche annulée : rien n'a été modifié."),
            Erreur::Chaine(rupture) => {
                let modele = match rupture.motif {
                    MotifRupture::Rang => "Chaîne rompue au rang {} : une écriture manque.",
                    MotifRupture::Numero => {
                        "Chaîne rompue au rang {} : numéro en double ou à trou."
                    }
                    MotifRupture::Empreinte => "Chaîne rompue au rang {} : contenu modifié.",
                    MotifRupture::Correction => {
                        "Chaîne rompue au rang {} : correction irrégulière."
                    }
                    MotifRupture::Fin => {
                        "Chaîne rompue au rang {} : la fin ne correspond pas à la tête conservée."
                    }
                };
                MessageCompose::new(modele, &[&rupture.rang])
            }
        }
    }
}

impl fmt::Display for Erreur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message().fmt(f)
    }
}

impl std::error::Error for Erreur {}

impl From<rusqlite::Error> for Erreur {
    fn from(e: rusqlite::Error) -> Self {
        if e.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted) {
            return Erreur::Annule;
        }
        Erreur::Sqlite(e)
    }
}

impl From<std::io::Error> for Erreur {
    fn from(e: std::io::Error) -> Self {
        Erreur::Io(e)
    }
}

impl From<compta_domaine::Erreur> for Erreur {
    fn from(e: compta_domaine::Erreur) -> Self {
        Erreur::Domaine(e)
    }
}

impl From<Rupture> for Erreur {
    fn from(r: Rupture) -> Self {
        Erreur::Chaine(r)
    }
}
