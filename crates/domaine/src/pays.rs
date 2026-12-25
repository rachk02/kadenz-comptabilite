//! Monnaie et pays : des données du dossier, jamais des constantes du code.

use serde::Serialize;

use crate::erreur::Erreur;
use crate::montant::Montant;

/// Monnaie légale du dossier (article 17, page 21), sans décimale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Monnaie {
    code: String,
    symbole: String,
}

impl Monnaie {
    /// `code` : trois majuscules ; `symbole` : ce qui s'affiche après le montant.
    pub fn nouvelle(code: &str, symbole: &str) -> Result<Self, Erreur> {
        let symbole = symbole.trim();
        if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_uppercase()) || symbole.is_empty() {
            return Err(Erreur::MonnaieInvalide);
        }
        // Le franc CFA s'écrit « FCFA » partout, y compris dans les dossiers
        // créés avec « F CFA » : leurs données ne sont pas réécrites.
        let symbole = match symbole {
            "F CFA" | "F\u{a0}CFA" => "FCFA",
            autre => autre,
        };
        Ok(Monnaie {
            code: code.into(),
            symbole: symbole.into(),
        })
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn symbole(&self) -> &str {
        &self.symbole
    }

    /// Montant écrit à la française : milliers et symbole séparés par des
    /// espaces insécables.
    pub fn ecrire(&self, montant: Montant) -> String {
        let chiffres = montant.unites().unsigned_abs().to_string();
        let mut texte = String::new();
        if montant.unites() < 0 {
            texte.push('-');
        }
        for (i, c) in chiffres.chars().enumerate() {
            if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
                texte.push('\u{a0}');
            }
            texte.push(c);
        }
        texte.push('\u{a0}');
        texte.push_str(&self.symbole);
        texte
    }
}

/// Pays du dossier et sa monnaie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pays {
    code: String,
    nom: String,
    monnaie: Monnaie,
}

impl Pays {
    pub fn nouveau(code: &str, nom: &str, monnaie: Monnaie) -> Result<Self, Erreur> {
        let nom = nom.trim();
        if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_uppercase()) || nom.is_empty() {
            return Err(Erreur::PaysInvalide);
        }
        Ok(Pays {
            code: code.into(),
            nom: nom.into(),
            monnaie,
        })
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn nom(&self) -> &str {
        &self.nom
    }

    pub fn monnaie(&self) -> &Monnaie {
        &self.monnaie
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn ecriture_des_montants() {
        let euro = Monnaie::nouvelle("EUR", "€").unwrap();
        assert_eq!(
            euro.ecrire(Montant::new(-1_234_567)),
            "-1\u{a0}234\u{a0}567\u{a0}€"
        );
        assert_eq!(euro.ecrire(Montant::ZERO), "0\u{a0}€");
        assert_eq!(euro.ecrire(Montant::new(100)), "100\u{a0}€");
        assert!(
            euro.ecrire(Montant::new(i64::MIN))
                .starts_with("-9\u{a0}223")
        );
    }

    #[test]
    fn refus() {
        assert_eq!(Monnaie::nouvelle("xof", "F"), Err(Erreur::MonnaieInvalide));
        assert_eq!(
            Monnaie::nouvelle("XOF", "\u{a0}"),
            Err(Erreur::MonnaieInvalide)
        );
        let m = Monnaie::nouvelle("XOF", "F CFA").unwrap();
        assert_eq!(Pays::nouveau("BF", " ", m), Err(Erreur::PaysInvalide));
    }
}
