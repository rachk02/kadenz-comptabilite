//! Plan de comptes SYSCOHADA, transcrit dans `donnees/plan.csv` avec la page du PDF officiel.

use compta_domaine as _;

const PLAN: &str = include_str!("../donnees/plan.csv");

/// Un compte du plan officiel, non modifiable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompteOfficiel {
    pub compte: String,
    /// Libellé officiel, tel qu'imprimé.
    pub libelle: String,
    /// Libellé montré à l'écran : sans la coquille du texte officiel.
    pub libelle_affiche: String,
    /// Absent pour les comptes à deux chiffres et pour ceux que le texte officiel laisse sans parent.
    pub parent: Option<String>,
    pub page_pdf: u16,
    pub verifie_par: String,
}

/// Le plan officiel, dans l'ordre des numéros.
pub fn plan_officiel() -> Result<Vec<CompteOfficiel>, csv::Error> {
    let mut lecteur = csv::ReaderBuilder::new()
        .delimiter(b';')
        .from_reader(PLAN.as_bytes());
    let mut comptes = Vec::new();
    for ligne in lecteur.records() {
        let ligne = ligne?;
        let champ = |i| ligne.get(i).unwrap_or_default().to_string();
        comptes.push(CompteOfficiel {
            compte: champ(0),
            libelle: champ(1),
            libelle_affiche: Some(champ(7))
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| champ(1)),
            parent: Some(champ(2)).filter(|p| !p.is_empty()),
            // Une page illisible vaut 0 : un essai l'interdit.
            page_pdf: champ(5).parse().unwrap_or(0),
            verifie_par: champ(6),
        });
    }
    Ok(comptes)
}

#[cfg(test)]
mod essais {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn chaque_compte_est_unique_source_et_rattache() {
        let plan = plan_officiel().unwrap();
        let numeros: HashSet<_> = plan.iter().map(|c| c.compte.as_str()).collect();
        assert_eq!(numeros.len(), plan.len());
        for c in &plan {
            assert!(c.compte.bytes().all(|b| b.is_ascii_digit()), "{c:?}");
            assert!(!c.libelle.is_empty() && !c.libelle.contains('['), "{c:?}");
            assert!((219..=273).contains(&c.page_pdf), "{c:?}");
            if c.compte.len() > 2 {
                let attendu = &c.compte[..c.compte.len() - 1];
                assert_eq!(c.parent.as_deref(), Some(attendu), "{c:?}");
                assert!(numeros.contains(attendu), "{c:?}");
            }
        }
    }

    /// Les comptes de `docs/sources-officielles.md`, section 3, avec leur page.
    #[test]
    fn les_comptes_deja_releves_se_retrouvent() {
        let plan = plan_officiel().unwrap();
        let releves = [
            ("401", 240),
            ("4011", 240),
            ("411", 241),
            ("4111", 241),
            ("419", 242),
            ("4191", 242),
            ("4198", 242),
            ("443", 243),
            ("4431", 243),
            ("4432", 243),
            ("4433", 243),
            ("4441", 244),
            ("447", 244),
            ("513", 250),
            ("515", 250),
            ("521", 250),
            ("5211", 250),
            ("552", 251),
            ("571", 252),
            ("5711", 252),
            ("701", 262),
            ("7011", 262),
            ("7019", 262),
            ("705", 263),
            ("7051", 263),
            ("706", 263),
            ("7061", 263),
        ];
        for (numero, page) in releves {
            let compte = plan.iter().find(|c| c.compte == numero);
            assert_eq!(compte.map(|c| c.page_pdf), Some(page), "compte {numero}");
        }
    }

    #[test]
    fn les_accents_sont_conserves() {
        let plan = plan_officiel().unwrap();
        let libelle = |n: &str| {
            plan.iter()
                .find(|c| c.compte == n)
                .map(|c| c.libelle.as_str())
        };
        assert_eq!(libelle("4191"), Some("Clients, avances et acomptes reçus"));
        assert_eq!(libelle("447"), Some("ÉTAT, IMPÔTS RETENUS À LA SOURCE"));
        let c3352 = plan.iter().find(|c| c.compte == "3352").unwrap();
        assert_eq!(c3352.libelle, "Emballages rcupérables non identifiables");
        assert_eq!(
            c3352.libelle_affiche,
            "Emballages récupérables non identifiables"
        );
    }
}
