//! Écritures : brouillard (modifiable), écriture contrôlée (équilibrée, avec ses
//! mentions), écriture validée (numérotée et chaînée, sans aucun modificateur).

use std::collections::BTreeMap;
use std::fmt;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::chaine::Empreinte;
use crate::compte::{NumeroCompte, Sens};
use crate::erreur::Erreur;
use crate::exercice::Calendrier;
use crate::montant::Montant;

/// Caractère de contrôle, de format ou sans dessin : il rendrait différents
/// deux textes d'apparence identique.
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
            | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1345f}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// Vrai si le texte ne montre rien : espaces, insécables et caractères
/// invisibles compris.
fn est_vide(texte: &str) -> bool {
    texte.chars().all(|c| c.is_whitespace() || invisible(c))
}

macro_rules! code {
    ($(#[$doc:meta])* $nom:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $nom(String);

        impl $nom {
            /// Saisie : les espaces autour sont retirés.
            pub fn nouveau(code: &str) -> Result<Self, Erreur> {
                if est_vide(code) {
                    return Err(Erreur::CodeVide);
                }
                let code = code.trim();
                if code.chars().any(invisible) {
                    return Err(Erreur::CaractereInvisible("code"));
                }
                Ok($nom(code.into()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        /// Relecture d'un code conservé : refusé s'il n'est pas déjà sous la
        /// forme que donne la saisie, jamais nettoyé.
        impl TryFrom<String> for $nom {
            type Error = Erreur;

            fn try_from(code: String) -> Result<Self, Erreur> {
                let lu = Self::nouveau(&code)?;
                if lu.0 != code {
                    return Err(Erreur::CodeNonCanonique);
                }
                Ok(lu)
            }
        }

        impl From<$nom> for String {
            fn from(code: $nom) -> String {
                code.0
            }
        }

        impl fmt::Display for $nom {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

code!(
    /// Code d'un journal.
    CodeJournal
);
code!(
    /// Code d'un exercice, par exemple son année.
    CodeExercice
);

/// Désigne une écriture validée.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RefEcriture {
    pub exercice: CodeExercice,
    pub journal: CodeJournal,
    pub numero: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ligne {
    pub compte: NumeroCompte,
    pub sens: Sens,
    pub montant: Montant,
    /// Écriture corrigée en négatif (article 20) ; absent sinon.
    pub corrige: Option<RefEcriture>,
}

impl Ligne {
    pub fn new(compte: NumeroCompte, sens: Sens, montant: Montant) -> Self {
        Ligne {
            compte,
            sens,
            montant,
            corrige: None,
        }
    }
}

/// Totaux débit et crédit d'une suite de lignes.
pub(crate) fn totaux_lignes(lignes: &[Ligne]) -> Result<(Montant, Montant), Erreur> {
    let total = |sens| Montant::somme(lignes.iter().filter(|l| l.sens == sens).map(|l| l.montant));
    Ok((total(Sens::Debit)?, total(Sens::Credit)?))
}

/// Saisie en cours, libre et peut-être incomplète.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brouillard {
    pub journal: String,
    pub date_valeur: Option<NaiveDate>,
    pub reference_piece: String,
    pub libelle: String,
    pub origine: String,
    pub auteur: String,
    pub lignes: Vec<Ligne>,
}

impl Brouillard {
    /// Contrôle l'écriture et fixe son exercice et sa date d'enregistrement.
    /// Montants positifs seulement : une correction passe par
    /// [`EcritureValidee::correction`].
    pub fn controler(&self, calendrier: &Calendrier) -> Result<EcritureControlee, Erreur> {
        let journal = CodeJournal::nouveau(&self.journal).map_err(|e| match e {
            Erreur::CodeVide => Erreur::MentionManquante("journal"),
            autre => autre,
        })?;
        let date_valeur = self
            .date_valeur
            .ok_or(Erreur::MentionManquante("date de valeur"))?;
        if self
            .lignes
            .iter()
            .any(|l| l.corrige.is_some() || l.montant < Montant::ZERO)
        {
            return Err(Erreur::MontantNegatif);
        }
        let (exercice, date_enregistrement) = calendrier.date_enregistrement(date_valeur)?;
        EcritureControlee::verifiee(DonneesEcriture {
            exercice: exercice.clone(),
            journal,
            date_valeur,
            date_enregistrement,
            reference_piece: self.reference_piece.clone(),
            libelle: self.libelle.clone(),
            origine: self.origine.clone(),
            auteur: self.auteur.clone(),
            lignes: self.lignes.clone(),
        })
    }
}

/// Contenu d'une écriture tel que le stockage le conserve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DonneesEcriture {
    pub exercice: CodeExercice,
    pub journal: CodeJournal,
    pub date_valeur: NaiveDate,
    pub date_enregistrement: NaiveDate,
    pub reference_piece: String,
    pub libelle: String,
    pub origine: String,
    pub auteur: String,
    pub lignes: Vec<Ligne>,
}

/// Écriture qui respecte les règles (articles 17 et 22), pas encore numérotée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EcritureControlee(DonneesEcriture);

impl EcritureControlee {
    fn verifiee(d: DonneesEcriture) -> Result<Self, Erreur> {
        for (texte, nom) in [
            (&d.reference_piece, "référence de la pièce"),
            (&d.libelle, "libellé"),
            (&d.origine, "origine"),
            (&d.auteur, "auteur"),
        ] {
            if est_vide(texte) {
                return Err(Erreur::MentionManquante(nom));
            }
            if texte.chars().any(invisible) {
                return Err(Erreur::CaractereInvisible(nom));
            }
        }
        if d.date_enregistrement < d.date_valeur {
            return Err(Erreur::DateEnregistrementAnterieure);
        }
        if d.lignes.len() < 2 {
            return Err(Erreur::MoinsDeDeuxLignes);
        }
        // Article 17, 2° (page 21) : au moins deux comptes.
        if d.lignes.iter().all(|l| l.compte == d.lignes[0].compte) {
            return Err(Erreur::UnSeulCompte);
        }
        if d.lignes.iter().any(|l| l.montant == Montant::ZERO) {
            return Err(Erreur::MontantNul);
        }
        match &d.lignes[0].corrige {
            None => {
                if d.lignes.iter().any(|l| l.montant < Montant::ZERO) {
                    return Err(Erreur::MontantNegatif);
                }
                if d.lignes.iter().any(|l| l.corrige.is_some()) {
                    return Err(Erreur::CorrectionIncoherente);
                }
            }
            Some(cible) => {
                // La correction reste dans l'exercice et le journal corrigés.
                if cible.exercice != d.exercice {
                    return Err(Erreur::CorrectionAutreExercice);
                }
                if cible.journal != d.journal
                    || d.lignes
                        .iter()
                        .any(|l| l.montant > Montant::ZERO || l.corrige.as_ref() != Some(cible))
                {
                    return Err(Erreur::CorrectionIncoherente);
                }
            }
        }
        let (debit, credit) = totaux_lignes(&d.lignes)?;
        if debit != credit {
            return Err(Erreur::Desequilibre {
                debit: debit.unites(),
                credit: credit.unites(),
            });
        }
        // Un compte peut être des deux côtés, pas tous s'annuler.
        let mut nets = BTreeMap::new();
        for l in &d.lignes {
            let montant = i128::from(l.montant.unites());
            *nets.entry(&l.compte).or_insert(0_i128) += match l.sens {
                Sens::Debit => montant,
                Sens::Credit => -montant,
            };
        }
        if nets.values().all(|net| *net == 0) {
            return Err(Erreur::SansEffet);
        }
        Ok(EcritureControlee(d))
    }

    pub fn donnees(&self) -> &DonneesEcriture {
        &self.0
    }

    pub(crate) fn en_donnees(self) -> DonneesEcriture {
        self.0
    }
}

/// Écriture définitive : aucun modificateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EcritureValidee {
    donnees: DonneesEcriture,
    numero: u64,
    rang: u64,
    empreinte: Empreinte,
}

impl EcritureValidee {
    pub(crate) fn assembler(
        donnees: DonneesEcriture,
        numero: u64,
        rang: u64,
        empreinte: Empreinte,
    ) -> Self {
        EcritureValidee {
            donnees,
            numero,
            rang,
            empreinte,
        }
    }

    /// Relit une écriture conservée : les règles sont refaites ici, l'empreinte
    /// par [`crate::verifier_chaine`].
    pub fn reconstruire(
        donnees: DonneesEcriture,
        numero: u64,
        rang: u64,
        empreinte: Empreinte,
    ) -> Result<Self, Erreur> {
        let controlee = EcritureControlee::verifiee(donnees)?;
        Ok(Self::assembler(controlee.0, numero, rang, empreinte))
    }

    pub fn donnees(&self) -> &DonneesEcriture {
        &self.donnees
    }

    pub fn lignes(&self) -> &[Ligne] {
        &self.donnees.lignes
    }

    /// Numéro continu par journal et par exercice.
    pub fn numero(&self) -> u64 {
        self.numero
    }

    /// Place dans la chaîne du dossier.
    pub fn rang(&self) -> u64 {
        self.rang
    }

    pub fn empreinte(&self) -> Empreinte {
        self.empreinte
    }

    pub fn reference(&self) -> RefEcriture {
        RefEcriture {
            exercice: self.donnees.exercice.clone(),
            journal: self.donnees.journal.clone(),
            numero: self.numero,
        }
    }

    pub fn est_correction(&self) -> bool {
        self.donnees.lignes.iter().any(|l| l.corrige.is_some())
    }

    /// Inscription en négatif de toute l'écriture (article 20, page 23) : mêmes
    /// comptes, mêmes sens, montants opposés. L'écriture exacte se saisit
    /// ensuite. Que la cible soit dans la chaîne et pas déjà corrigée se vérifie
    /// à la validation ([`crate::Registre::valider`]).
    pub fn correction(
        &self,
        calendrier: &Calendrier,
        date_valeur: NaiveDate,
        reference_piece: &str,
        libelle: &str,
        origine: &str,
        auteur: &str,
    ) -> Result<EcritureControlee, Erreur> {
        if self.est_correction() {
            return Err(Erreur::CorrectionDUneCorrection);
        }
        let (exercice, date_enregistrement) = calendrier.date_enregistrement(date_valeur)?;
        if date_valeur < self.donnees.date_valeur
            || date_enregistrement < self.donnees.date_enregistrement
        {
            return Err(Erreur::CorrectionAnterieure);
        }
        let cible = self.reference();
        let lignes = self
            .lignes()
            .iter()
            .map(|l| {
                Ok(Ligne {
                    compte: l.compte.clone(),
                    sens: l.sens,
                    montant: l.montant.oppose()?,
                    corrige: Some(cible.clone()),
                })
            })
            .collect::<Result<_, Erreur>>()?;
        EcritureControlee::verifiee(DonneesEcriture {
            exercice: exercice.clone(),
            journal: cible.journal.clone(),
            date_valeur,
            date_enregistrement,
            reference_piece: reference_piece.into(),
            libelle: libelle.into(),
            origine: origine.into(),
            auteur: auteur.into(),
            lignes,
        })
    }
}
