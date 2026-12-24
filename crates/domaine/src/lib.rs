//! Types et règles comptables pures, sans base ni écran.
//!
//! Les articles cités sont ceux de l'Acte uniforme relatif au droit comptable
//! et à l'information financière (`docs/sources/audcif_jo-ohada-15-02-2017.pdf`),
//! avec la page du PDF.

pub mod balance_agee;
pub mod chaine;
pub mod chiffre;
pub mod cloture;
pub mod compte;
pub mod ecriture;
pub mod erreur;
pub mod exercice;
pub mod lettrage;
pub mod livres;
pub mod message;
pub mod montant;
pub mod pays;
pub mod rapprochement;
pub mod tableau_de_bord;
pub mod tva;

pub use chaine::{Empreinte, Registre, Rupture, TeteChaine, verifier_chaine};
pub use compte::{NumeroCompte, Sens};
pub use ecriture::{
    Brouillard, CodeExercice, CodeJournal, DonneesEcriture, EcritureControlee, EcritureValidee,
    Ligne, RefEcriture,
};
pub use erreur::Erreur;
pub use exercice::{Calendrier, Exercice, Periode};
pub use montant::Montant;
pub use pays::{Monnaie, Pays};
