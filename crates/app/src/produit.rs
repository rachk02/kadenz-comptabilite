// Nom du produit et mention comptable : une seule constante chacun. Ce fichier est
// aussi lu par build.rs (include!), d'où des commentaires simples.

// Nom affiché, provisoire (décision 13).
pub const NOM: &str = "Kadenz Comptabilité";

// Dossier des données sous %APPDATA% : reste le même si le nom affiché change.
pub const DOSSIER: &str = "KadenzComptabilite";

// Mention portée tant qu'un comptable n'a pas relu (décision 16).
pub const MENTION_COMPTABLE: &str = "Plan de comptes et états à confirmer par votre comptable";
