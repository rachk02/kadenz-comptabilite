//! Tableau de bord : les indicateurs des écritures, les brouillards en attente
//! et la dernière sauvegarde.

use chrono::{NaiveDate, NaiveDateTime};
use compta_domaine::tableau_de_bord::{
    EcheanceCloture, Indicateurs, echeance_cloture, indicateurs,
};
use compta_domaine::{CodeExercice, CodeJournal};

use crate::comptes::Utilisateur;
use crate::dossier::Dossier;
use crate::erreur::Resultat;
use crate::sauvegarde::liste_sauvegardes;
use crate::tva::verifier_periode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DerniereSauvegarde {
    /// Aucun emplacement choisi.
    NonReglee,
    Aucune,
    Le(NaiveDateTime),
    /// Réglage abîmé ou emplacement inaccessible.
    Illisible,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableauDeBord {
    pub indicateurs: Indicateurs,
    /// Brouillards du dossier, hors de tout montant.
    pub brouillards_en_attente: usize,
    pub derniere_sauvegarde: DerniereSauvegarde,
    /// Un exercice précède, et celui-ci n'a pas encore d'à-nouveaux : les
    /// soldes d'ouverture manquent.
    pub a_nouveaux_absents: bool,
    /// Article 22 : informative ; absente si toutes les périodes sont closes.
    pub echeance_cloture: Option<EcheanceCloture>,
}

impl Dossier {
    fn derniere_sauvegarde(&self) -> DerniereSauvegarde {
        let lue = || -> Resultat<DerniereSauvegarde> {
            let Some(reglage) = self.reglage_sauvegarde()? else {
                return Ok(DerniereSauvegarde::NonReglee);
            };
            Ok(liste_sauvegardes(&reglage.dossier, self.identifiant())?
                .first()
                .map_or(DerniereSauvegarde::Aucune, |s| {
                    DerniereSauvegarde::Le(s.date)
                }))
        };
        lue().unwrap_or(DerniereSauvegarde::Illisible)
    }

    /// Indicateurs d'un exercice : soldes à la date `au`, résultat de `du` à
    /// `au` (bornes de l'exercice si absentes). `aujourd_hui` sert à la seule
    /// échéance de clôture.
    pub fn tableau_de_bord(
        &self,
        acteur: &Utilisateur,
        exercice: &CodeExercice,
        du: Option<NaiveDate>,
        au: Option<NaiveDate>,
        journaux_d_ouverture: &[CodeJournal],
        aujourd_hui: NaiveDate,
    ) -> Resultat<TableauDeBord> {
        let (lignes, bornes, suit) = self.lignes_de_l_exercice(acteur, exercice)?;
        let du = du.unwrap_or(bornes.debut());
        let au = au.unwrap_or(bornes.fin());
        verifier_periode(du, au)?;
        let indicateurs = indicateurs(&lignes, du, au, journaux_d_ouverture)?;
        Ok(TableauDeBord {
            indicateurs,
            brouillards_en_attente: self.brouillons(acteur, 0, 0)?.total,
            derniere_sauvegarde: self.derniere_sauvegarde(),
            a_nouveaux_absents: suit && !self.a_des_a_nouveaux(exercice, journaux_d_ouverture)?,
            echeance_cloture: echeance_cloture(&self.calendrier(acteur)?, aujourd_hui),
        })
    }
}
