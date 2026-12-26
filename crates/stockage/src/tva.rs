//! État préparatoire de TVA d'un dossier, et taux réglés (vides par défaut).

use chrono::NaiveDate;
use compta_domaine::chiffre::LigneSource;
use compta_domaine::tva::{EtatTva, NatureTva, TauxTva, etat_tva};
use compta_domaine::{CodeExercice, CodeJournal, Exercice};

use crate::comptes::Utilisateur;
use crate::dossier::Dossier;
use crate::erreur::{Resultat, refus};
use crate::lecture::Filtre;
use crate::structure::calendrier;

const PARAMETRE_TAUX: &str = "tva.taux";
pub(crate) const PARAMETRE_LIQUIDATION: &str = "tva.journaux_de_liquidation";

/// L'état de TVA et ce qui manque pour s'y fier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvaDossier {
    pub etat: EtatTva,
    /// Un exercice précède, et celui-ci n'a pas encore d'à-nouveaux : les
    /// soldes d'ouverture manquent.
    pub a_nouveaux_absents: bool,
}

pub(crate) fn verifier_periode(du: NaiveDate, au: NaiveDate) -> Resultat<()> {
    if du > au {
        return Err(refus(
            "La période commence le {}, après sa fin le {}.",
            &[&du.format("%d/%m/%Y"), &au.format("%d/%m/%Y")],
        ));
    }
    Ok(())
}

fn verifier_taux(taux: &[TauxTva]) -> Resultat<()> {
    let mut vus = Vec::new();
    for t in taux {
        if t.libelle.trim().is_empty() {
            return Err(refus("Chaque taux de TVA doit avoir un libellé.", &[]));
        }
        for compte in &t.comptes {
            if !matches!(
                NatureTva::de(compte),
                Some(NatureTva::Collectee | NatureTva::Deductible)
            ) {
                return Err(refus(
                    "Un taux de TVA se règle sur des comptes 443 ou 445, pas sur le compte {}.",
                    &[&compte.as_str()],
                ));
            }
            if vus.contains(&compte) {
                return Err(refus(
                    "Le compte {} est réglé sur deux taux.",
                    &[&compte.as_str()],
                ));
            }
            vus.push(compte);
        }
    }
    Ok(())
}

impl Dossier {
    /// Les lignes validées d'un exercice, avec l'exercice lui-même et s'il en suit un autre.
    pub(crate) fn lignes_de_l_exercice(
        &self,
        acteur: &Utilisateur,
        exercice: &CodeExercice,
    ) -> Resultat<(Vec<LigneSource>, Exercice, bool)> {
        let filtre = Filtre {
            exercice: Some(exercice.clone()),
            ..Filtre::default()
        };
        // `journal` contrôle le droit de consulter.
        let tranche = self.journal(acteur, &filtre, 0, i64::MAX as usize)?;
        let calendrier = calendrier(&self.conn)?;
        let rang = calendrier
            .exercices()
            .iter()
            .position(|e| e.code() == exercice)
            .ok_or_else(|| refus("Exercice inconnu : {}.", &[&exercice.as_str()]))?;
        let lignes = tranche
            .lignes
            .into_iter()
            .map(|l| LigneSource {
                ecriture: l.ecriture,
                date_enregistrement: l.date_enregistrement,
                date_valeur: l.date_valeur,
                compte: l.compte,
                sens: l.sens,
                montant: l.montant,
            })
            .collect();
        Ok((lignes, calendrier.exercices()[rang].clone(), rang > 0))
    }

    /// Taux réglés pour ce dossier ; aucun tant que l'utilisateur n'en a pas
    /// saisi.
    pub fn taux_tva(&self) -> Resultat<Vec<TauxTva>> {
        match self.parametre(PARAMETRE_TAUX)? {
            None => Ok(Vec::new()),
            Some(valeur) => serde_json::from_value(valeur).map_err(|_| {
                refus(
                    "Le réglage des taux de TVA est illisible : saisissez-le à nouveau.",
                    &[],
                )
            }),
        }
    }

    pub fn regler_taux_tva(&mut self, acteur: &Utilisateur, taux: &[TauxTva]) -> Resultat<()> {
        verifier_taux(taux)?;
        let valeur =
            serde_json::to_value(taux).map_err(|e| refus("Taux de TVA illisibles : {}.", &[&e]))?;
        self.regler_parametre(acteur, PARAMETRE_TAUX, &valeur)
    }

    /// Journaux dont les écritures liquident la TVA ; aucun par défaut.
    pub fn journaux_de_liquidation_tva(&self) -> Resultat<Vec<CodeJournal>> {
        match self.parametre(PARAMETRE_LIQUIDATION)? {
            None => Ok(Vec::new()),
            Some(valeur) => serde_json::from_value(valeur).map_err(|_| {
                refus(
                    "Le réglage des journaux de liquidation est illisible : choisissez-les à nouveau.",
                    &[],
                )
            }),
        }
    }

    pub fn regler_journaux_de_liquidation_tva(
        &mut self,
        acteur: &Utilisateur,
        journaux: &[CodeJournal],
    ) -> Resultat<()> {
        for journal in journaux {
            let connu: bool = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM journal WHERE code = ?1)",
                [journal.as_str()],
                |r| r.get(0),
            )?;
            if !connu {
                return Err(refus("Journal inconnu : {}.", &[&journal.as_str()]));
            }
        }
        let valeur = serde_json::to_value(journaux)
            .map_err(|e| refus("Journaux de liquidation illisibles : {}.", &[&e]))?;
        self.regler_parametre(acteur, PARAMETRE_LIQUIDATION, &valeur)
    }

    /// État préparatoire de TVA d'un exercice, de `du` à `au` (bornes de
    /// l'exercice si absentes), sur la date d'enregistrement.
    pub fn etat_tva(
        &self,
        acteur: &Utilisateur,
        exercice: &CodeExercice,
        du: Option<NaiveDate>,
        au: Option<NaiveDate>,
        journaux_d_ouverture: &[CodeJournal],
    ) -> Resultat<TvaDossier> {
        let (lignes, bornes, suit) = self.lignes_de_l_exercice(acteur, exercice)?;
        let du = du.unwrap_or(bornes.debut());
        let au = au.unwrap_or(bornes.fin());
        verifier_periode(du, au)?;
        let etat = etat_tva(
            &lignes,
            du,
            au,
            journaux_d_ouverture,
            &self.journaux_de_liquidation_tva()?,
            &self.taux_tva()?,
        )?;
        Ok(TvaDossier {
            a_nouveaux_absents: suit && !self.a_des_a_nouveaux(exercice, journaux_d_ouverture)?,
            etat,
        })
    }

    /// Une écriture des `journaux` qui n'est ni une correction ni annulée par
    /// une correction.
    pub(crate) fn a_des_a_nouveaux(
        &self,
        exercice: &CodeExercice,
        journaux: &[CodeJournal],
    ) -> Resultat<bool> {
        for journal in journaux {
            let presente: bool = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM ecriture e
                     WHERE e.exercice = ?1 AND e.journal = ?2
                         AND NOT EXISTS (SELECT 1 FROM ligne l
                             WHERE l.ecriture = e.rang AND l.corrige_numero IS NOT NULL)
                         AND NOT EXISTS (SELECT 1 FROM ecriture c
                             CROSS JOIN ligne l ON l.ecriture = c.rang
                             WHERE c.exercice = e.exercice AND c.journal = e.journal
                                 AND l.corrige_numero = e.numero))",
                [exercice.as_str(), journal.as_str()],
                |r| r.get(0),
            )?;
            if presente {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
