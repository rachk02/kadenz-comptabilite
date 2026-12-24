//! Exercices et périodes mensuelles (articles 7, 16 et 22).

use chrono::{Datelike, Months, NaiveDate};
use serde::Serialize;

use crate::ecriture::CodeExercice;
use crate::erreur::Erreur;

/// Mois civil, ou partie de mois au début et à la fin d'un exercice : jamais
/// plus d'un mois (article 16, page 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Periode {
    pub debut: NaiveDate,
    pub fin: NaiveDate,
    pub close: bool,
}

/// Un exercice et le nombre de ses périodes closes, toujours les premières.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Exercice {
    code: CodeExercice,
    debut: NaiveDate,
    fin: NaiveDate,
    periodes_closes: usize,
}

fn fin_de_mois(date: NaiveDate) -> NaiveDate {
    date.with_day(1)
        .and_then(|d| d.checked_add_months(Months::new(1)))
        .and_then(|d| d.pred_opt())
        .unwrap_or(NaiveDate::MAX)
}

impl Exercice {
    /// Accepte toute durée ; l'article 7 est appliqué par [`Calendrier::nouveau`].
    pub fn nouveau(code: CodeExercice, debut: NaiveDate, fin: NaiveDate) -> Result<Self, Erreur> {
        Self::reprendre(code, debut, fin, 0)
    }

    /// Relit un exercice conservé avec ses périodes closes.
    pub fn reprendre(
        code: CodeExercice,
        debut: NaiveDate,
        fin: NaiveDate,
        periodes_closes: usize,
    ) -> Result<Self, Erreur> {
        if fin < debut {
            return Err(Erreur::ExerciceInvalide);
        }
        let exercice = Exercice {
            code,
            debut,
            fin,
            periodes_closes,
        };
        if periodes_closes > exercice.nombre_de_periodes() {
            return Err(Erreur::ExercicesIncompatibles);
        }
        Ok(exercice)
    }

    pub fn code(&self) -> &CodeExercice {
        &self.code
    }

    pub fn debut(&self) -> NaiveDate {
        self.debut
    }

    pub fn fin(&self) -> NaiveDate {
        self.fin
    }

    pub fn periodes_closes(&self) -> usize {
        self.periodes_closes
    }

    pub fn contient(&self, date: NaiveDate) -> bool {
        self.debut <= date && date <= self.fin
    }

    fn nombre_de_periodes(&self) -> usize {
        let mois = |d: NaiveDate| i64::from(d.year()) * 12 + i64::from(d.month0());
        usize::try_from(mois(self.fin) - mois(self.debut) + 1).unwrap_or(0)
    }

    pub fn periodes(&self) -> Vec<Periode> {
        let mut periodes = Vec::new();
        let mut debut = self.debut;
        loop {
            let fin = fin_de_mois(debut).min(self.fin);
            periodes.push(Periode {
                debut,
                fin,
                close: periodes.len() < self.periodes_closes,
            });
            match fin.succ_opt() {
                Some(suivant) if suivant <= self.fin => debut = suivant,
                _ => return periodes,
            }
        }
    }

    /// Bornes du début d'un premier exercice que l'on crée. 2018 : entrée en
    /// vigueur pour les comptes des entités (article 113, page 53 du texte
    /// `…-ocr-acte_uniforme.pdf`, page imprimée 50). La borne haute, année en
    /// cours plus 1, est un choix de la direction. Un exercice déjà conservé
    /// n'est pas recontrôlé.
    pub fn verifier_debut_premier(debut: NaiveDate, annee_en_cours: i32) -> Result<(), Erreur> {
        let annee_max = annee_en_cours + 1;
        (2018..=annee_max)
            .contains(&debut.year())
            .then_some(())
            .ok_or(Erreur::PremierExerciceHorsBornes { annee_max })
    }

    /// Article 7 (page 18) : année civile ; premier exercice plus court, ou
    /// plus long s'il commence au second semestre. La liquidation n'est pas
    /// couverte.
    pub fn verifier_article_7(&self, premier: bool) -> Result<(), Erreur> {
        let (debut, fin) = (self.debut, self.fin);
        let finit_en_decembre = fin.month() == 12 && fin.day() == 31;
        let conforme = if premier {
            finit_en_decembre
                && (fin.year() == debut.year()
                    || (debut.month() > 6 && fin.year() == debut.year() + 1))
        } else {
            finit_en_decembre
                && debut.month() == 1
                && debut.day() == 1
                && fin.year() == debut.year()
        };
        conforme.then_some(()).ok_or(Erreur::ExerciceNonConforme)
    }
}

/// Tous les exercices d'un dossier, en ordre, clos dans l'ordre chronologique.
///
/// Invariant laissé au stockage : le calendrier présenté au contrôle et à la
/// validation est celui qu'il conserve, avec ses périodes closes. Le domaine n'a
/// pas de mémoire des clôtures en dehors de cette valeur.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Calendrier {
    exercices: Vec<Exercice>,
}

impl Calendrier {
    /// Le plus ancien est le premier exercice. Refuse un trou, un chevauchement
    /// et une durée contraire à l'article 7 (la liquidation n'est pas couverte).
    pub fn nouveau(mut exercices: Vec<Exercice>) -> Result<Self, Erreur> {
        exercices.sort_by_key(|e| e.debut);
        for (i, e) in exercices.iter().enumerate() {
            if exercices[..i].iter().any(|a| a.code == e.code) {
                return Err(Erreur::ExercicesIncompatibles);
            }
        }
        for paire in exercices.windows(2) {
            let (a, b) = (&paire[0], &paire[1]);
            let a_ouvert = a.periodes_closes < a.nombre_de_periodes();
            if a.fin.succ_opt() != Some(b.debut) || (a_ouvert && b.periodes_closes > 0) {
                return Err(Erreur::ExercicesIncompatibles);
            }
        }
        for (i, e) in exercices.iter().enumerate() {
            e.verifier_article_7(i == 0)?;
        }
        Ok(Calendrier { exercices })
    }

    pub fn exercices(&self) -> &[Exercice] {
        &self.exercices
    }

    /// Le plus ancien exercice non clos.
    pub fn exercice_a_clore(&self) -> Option<&Exercice> {
        self.exercices
            .iter()
            .find(|e| e.periodes_closes < e.nombre_de_periodes())
    }

    /// Clôture mensuelle : clôt la plus ancienne période ouverte et la rend.
    /// Elle ne ferme jamais le dernier mois d'un exercice
    /// ([`Calendrier::clore_exercice`]).
    pub fn clore_periode_suivante(&mut self) -> Result<Periode, Erreur> {
        self.clore(false)
    }

    /// Clôture de l'exercice : ferme son dernier mois, les autres l'étant déjà,
    /// et le rend.
    pub fn clore_exercice(&mut self) -> Result<Periode, Erreur> {
        self.clore(true)
    }

    fn clore(&mut self, dernier: bool) -> Result<Periode, Erreur> {
        for exercice in &mut self.exercices {
            let periodes = exercice.periodes();
            if let Some(mut periode) = periodes.iter().copied().find(|p| !p.close) {
                if (exercice.periodes_closes + 1 == periodes.len()) != dernier {
                    return Err(if dernier {
                        Erreur::MoisEncoreOuverts
                    } else {
                        Erreur::DernierMoisDeLExercice
                    });
                }
                exercice.periodes_closes += 1;
                periode.close = true;
                return Ok(periode);
            }
        }
        Err(Erreur::AucunePeriodeOuverte)
    }

    /// Exercice et date d'enregistrement d'une opération (article 22, 4°,
    /// page 24) : la date de valeur si sa période est ouverte, sinon le premier
    /// jour de la première période non close qui suit.
    pub fn date_enregistrement(
        &self,
        date_valeur: NaiveDate,
    ) -> Result<(&CodeExercice, NaiveDate), Erreur> {
        let rang = self
            .exercices
            .iter()
            .position(|e| e.contient(date_valeur))
            .ok_or(Erreur::HorsExercice(date_valeur))?;
        for exercice in &self.exercices[rang..] {
            for periode in exercice.periodes() {
                if !periode.close && periode.fin >= date_valeur {
                    return Ok((&exercice.code, periode.debut.max(date_valeur)));
                }
            }
        }
        Err(Erreur::AucunePeriodeOuverte)
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(a, m, j).unwrap()
    }

    fn exercice(code: &str, debut: NaiveDate, fin: NaiveDate) -> Exercice {
        Exercice::nouveau(CodeExercice::nouveau(code).unwrap(), debut, fin).unwrap()
    }

    fn annee(a: i32) -> Exercice {
        exercice(&a.to_string(), jour(a, 1, 1), jour(a, 12, 31))
    }

    #[test]
    fn bornes_du_premier_exercice() {
        let essai = |a, m, j| {
            Exercice::verifier_debut_premier(NaiveDate::from_ymd_opt(a, m, j).unwrap(), 2026)
        };
        assert!(essai(2018, 1, 1).is_ok());
        assert!(essai(2027, 12, 31).is_ok());
        let refus = Err(Erreur::PremierExerciceHorsBornes { annee_max: 2027 });
        assert_eq!(essai(2017, 12, 31), refus);
        assert_eq!(essai(2028, 1, 1), refus);
    }

    #[test]
    fn periodes_d_un_premier_exercice_long() {
        let e = exercice("début", jour(2027, 7, 15), jour(2028, 12, 31));
        let p = e.periodes();
        assert_eq!(p.len(), 18);
        assert_eq!(p.len(), e.nombre_de_periodes());
        assert_eq!(
            (p[0].debut, p[0].fin),
            (jour(2027, 7, 15), jour(2027, 7, 31))
        );
        assert_eq!(p[7].fin, jour(2028, 2, 29));
        assert_eq!(e.verifier_article_7(true), Ok(()));
        assert_eq!(
            e.verifier_article_7(false),
            Err(Erreur::ExerciceNonConforme)
        );
        let long = exercice("x", jour(2027, 6, 30), jour(2028, 12, 31));
        assert_eq!(
            long.verifier_article_7(true),
            Err(Erreur::ExerciceNonConforme)
        );
        assert_eq!(annee(2027).verifier_article_7(false), Ok(()));
    }

    #[test]
    fn report_au_premier_jour_ouvert() {
        let mut c = Calendrier::nouveau(vec![annee(2028), annee(2027)]).unwrap();
        let date = |c: &Calendrier, d| c.date_enregistrement(d).map(|(e, d)| (e.to_string(), d));
        assert_eq!(
            date(&c, jour(2027, 1, 20)),
            Ok(("2027".into(), jour(2027, 1, 20)))
        );
        c.clore_periode_suivante().unwrap();
        assert_eq!(
            date(&c, jour(2027, 1, 20)),
            Ok(("2027".into(), jour(2027, 2, 1)))
        );
        assert_eq!(c.clore_exercice(), Err(Erreur::MoisEncoreOuverts));
        for _ in 1..11 {
            c.clore_periode_suivante().unwrap();
        }
        assert_eq!(
            c.clore_periode_suivante(),
            Err(Erreur::DernierMoisDeLExercice)
        );
        assert_eq!(c.clore_exercice().map(|p| p.fin), Ok(jour(2027, 12, 31)));
        // Pièce de l'exercice clos : premier jour ouvert, dans le suivant.
        assert_eq!(
            date(&c, jour(2027, 12, 31)),
            Ok(("2028".into(), jour(2028, 1, 1)))
        );
        assert_eq!(
            date(&c, jour(2026, 12, 31)),
            Err(Erreur::HorsExercice(jour(2026, 12, 31)))
        );
        for _ in 0..11 {
            c.clore_periode_suivante().unwrap();
        }
        c.clore_exercice().unwrap();
        assert_eq!(
            date(&c, jour(2028, 5, 1)),
            Err(Erreur::AucunePeriodeOuverte)
        );
        assert_eq!(
            c.clore_periode_suivante(),
            Err(Erreur::AucunePeriodeOuverte)
        );
        assert_eq!(c.clore_exercice(), Err(Erreur::AucunePeriodeOuverte));
    }

    #[test]
    fn exercices_incompatibles() {
        let refus = Err(Erreur::ExercicesIncompatibles);
        let chevauche = exercice("b", jour(2027, 12, 31), jour(2028, 12, 31));
        assert_eq!(Calendrier::nouveau(vec![annee(2027), chevauche]), refus);
        assert_eq!(Calendrier::nouveau(vec![annee(2027), annee(2027)]), refus);
        let mut apres = annee(2028);
        apres.periodes_closes = 1;
        assert_eq!(Calendrier::nouveau(vec![annee(2027), apres]), refus);
    }
}
