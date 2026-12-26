//! Rôles et droits. Matrice fixe (proposition, `docs/spec-donnees.md`, section 7).
//! Adapté de Kadenz (`crates/domaine/src/role.rs` et `crates/stockage/src/droits.rs`,
//! commit 8afeb41).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Administrateur,
    Comptable,
    Saisie,
    Consultation,
}

impl Role {
    pub const TOUS: [Role; 4] = [
        Role::Administrateur,
        Role::Comptable,
        Role::Saisie,
        Role::Consultation,
    ];

    /// Valeur conservée dans la base.
    pub fn code(self) -> &'static str {
        match self {
            Role::Administrateur => "administrateur",
            Role::Comptable => "comptable",
            Role::Saisie => "saisie",
            Role::Consultation => "consultation",
        }
    }

    pub fn depuis_code(code: &str) -> Option<Self> {
        Role::TOUS.into_iter().find(|r| r.code() == code)
    }

    pub fn autorise(self, droit: Droit) -> bool {
        use Droit::*;
        match self {
            Role::Administrateur => true,
            Role::Comptable => !matches!(droit, GererUtilisateurs | ConsulterAudit),
            Role::Saisie => matches!(droit, Consulter | Saisir),
            Role::Consultation => matches!(droit, Consulter | Exporter),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Droit {
    Consulter,
    Saisir,
    Valider,
    Cloturer,
    Parametrer,
    Exporter,
    Sauvegarder,
    GererUtilisateurs,
    /// Lire le journal d'audit : l'administrateur seul.
    ConsulterAudit,
}

impl fmt::Display for Droit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Droit::Consulter => "consulter",
            Droit::Saisir => "saisir",
            Droit::Valider => "valider",
            Droit::Cloturer => "clôturer",
            Droit::Parametrer => "paramétrer le dossier",
            Droit::Exporter => "exporter",
            Droit::Sauvegarder => "sauvegarder",
            Droit::GererUtilisateurs => "gérer les utilisateurs",
            Droit::ConsulterAudit => "consulter le journal d'audit",
        })
    }
}

/// Point unique du droit d'écrire (décision 14 : la licence est reportée).
pub fn acces_ecriture() -> bool {
    true
}
