//! Refus du domaine, chacun avec une phrase en français qui dit quoi corriger.

use std::fmt;

use chrono::NaiveDate;

use crate::message::MessageCompose;

/// Refus d'une règle comptable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Erreur {
    Depassement,
    CompteInvalide(String),
    MonnaieInvalide,
    PaysInvalide,
    CodeVide,
    MentionManquante(&'static str),
    MoinsDeDeuxLignes,
    UnSeulCompte,
    SansEffet,
    CaractereInvisible(&'static str),
    CodeNonCanonique,
    CorrectionRefusee,
    CorrectionAnterieure,
    MontantNul,
    MontantNegatif,
    Desequilibre { debit: i64, credit: i64 },
    CorrectionIncoherente,
    CorrectionDUneCorrection,
    CorrectionAutreExercice,
    DateEnregistrementAnterieure,
    ExerciceInvalide,
    ExercicesIncompatibles,
    ExerciceNonConforme,
    PremierExerciceHorsBornes { annee_max: i32 },
    HorsExercice(NaiveDate),
    AucunePeriodeOuverte,
    PeriodeChangee,
    DernierMoisDeLExercice,
    MoisEncoreOuverts,
}

impl Erreur {
    /// Modèle et valeurs, pour la traduction par l'interface.
    pub fn message(&self) -> MessageCompose {
        use Erreur::*;
        let m = |modele| MessageCompose::new(modele, &[]);
        match self {
            Depassement => m("Le montant dépasse la capacité du logiciel."),
            CompteInvalide(n) => MessageCompose::new(
                "Numéro de compte « {} » refusé : au moins deux chiffres, le premier de 1 à 9.",
                &[n],
            ),
            MonnaieInvalide => m("La monnaie demande un code de trois majuscules et un symbole."),
            PaysInvalide => m("Le pays demande un code de deux majuscules et un nom."),
            CodeVide => m("Le code du journal ou de l'exercice est vide."),
            MentionManquante(champ) => {
                MessageCompose::new("Mention obligatoire absente : {}.", &[champ])
            }
            MoinsDeDeuxLignes => m("Une écriture demande au moins deux lignes."),
            UnSeulCompte => m("Une écriture demande au moins deux comptes différents."),
            CorrectionAnterieure => m("La correction ne peut pas précéder l'écriture corrigée."),
            SansEffet => m("L'écriture est sans effet : chaque compte s'annule lui-même."),
            CaractereInvisible(champ) => {
                MessageCompose::new("Caractère invisible à retirer : {}.", &[champ])
            }
            CodeNonCanonique => m("Code conservé avec des espaces autour : il a été modifié."),
            CorrectionRefusee => m(
                "La correction doit annuler exactement une écriture antérieure de la chaîne, non déjà corrigée.",
            ),
            MontantNul => m("Une ligne ne peut pas avoir un montant nul."),
            MontantNegatif => m("Un montant négatif est réservé à la correction d'une écriture."),
            Desequilibre { debit, credit } => MessageCompose::new(
                "Écriture déséquilibrée : débit {}, crédit {}.",
                &[debit, credit],
            ),
            CorrectionIncoherente => {
                m("Une correction porte seulement des montants négatifs citant la même écriture.")
            }
            CorrectionDUneCorrection => m("Une correction ne se corrige pas."),
            CorrectionAutreExercice => m(
                "La correction en négatif vaut pour l'exercice en cours ; un exercice antérieur se corrige par le report à nouveau.",
            ),
            DateEnregistrementAnterieure => {
                m("La date d'enregistrement précède la date de valeur.")
            }
            ExerciceInvalide => m("L'exercice finit avant de commencer."),
            ExercicesIncompatibles => {
                m("Les exercices se chevauchent ou ne sont pas clos dans l'ordre.")
            }
            ExerciceNonConforme => m("La durée de l'exercice ne suit pas l'article 7."),
            PremierExerciceHorsBornes { annee_max } => MessageCompose::new(
                "Le premier exercice commence entre 2018 et {} : le SYSCOHADA révisé s'applique aux comptes des entités depuis le 1er janvier 2018 (Acte uniforme, article 113).",
                &[annee_max],
            ),
            HorsExercice(date) => {
                MessageCompose::new("Aucun exercice ne contient la date {}.", &[date])
            }
            AucunePeriodeOuverte => m("Aucune période ouverte pour enregistrer cette opération."),
            PeriodeChangee => m("Les périodes ont changé : contrôler à nouveau l'écriture."),
            DernierMoisDeLExercice => m(
                "Le dernier mois de l'exercice se ferme avec la clôture de l'exercice, après les écritures d'inventaire.",
            ),
            MoisEncoreOuverts => {
                m("Clôturez d'abord les mois qui précèdent le dernier mois de l'exercice.")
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
