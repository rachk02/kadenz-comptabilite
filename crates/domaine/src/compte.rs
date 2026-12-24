//! Numéro de compte et sens. Le domaine ne voit pas le plan : vérifier qu'un
//! compte existe et qu'il est de détail revient à l'appelant.

use serde::{Deserialize, Serialize};

use crate::erreur::Erreur;

/// Au moins deux chiffres (article 18, page 22), classes 1 à 9. L'ordre est celui du plan.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NumeroCompte(String);

impl NumeroCompte {
    pub fn nouveau(numero: &str) -> Result<Self, Erreur> {
        let valide = numero.len() >= 2
            && numero.bytes().all(|b| b.is_ascii_digit())
            && !numero.starts_with('0');
        if valide {
            Ok(NumeroCompte(numero.into()))
        } else {
            Err(Erreur::CompteInvalide(numero.into()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NumeroCompte {
    type Error = Erreur;

    fn try_from(numero: String) -> Result<Self, Erreur> {
        Self::nouveau(&numero)
    }
}

impl From<NumeroCompte> for String {
    fn from(numero: NumeroCompte) -> String {
        numero.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Sens {
    Debit,
    Credit,
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn numeros() {
        assert!(NumeroCompte::nouveau("41").is_ok());
        for refus in ["", "4", "04", "4a1", "41 ", "٤١"] {
            assert!(NumeroCompte::nouveau(refus).is_err(), "{refus}");
        }
    }
}
