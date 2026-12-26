// Exercice choisi, le même pour toute l'application : son rang dans le
// calendrier, ou -1 tant qu'aucun écran n'a montré d'exercice. Il vit sur le fil
// de l'interface.

use std::cell::Cell;

use chrono::NaiveDate;
use compta_domaine::Calendrier;
use slint::ComponentHandle;

use crate::{ExerciceApi, FenetrePrincipale};

thread_local! {
    static CHOISI: Cell<i32> = const { Cell::new(-1) };
}

pub(crate) fn choisi() -> i32 {
    CHOISI.get()
}

/// Choix de l'utilisateur, ou -1 pour revenir à l'exercice par défaut.
pub(crate) fn choisir(rang: i32) {
    CHOISI.set(rang);
}

/// Le premier exercice montré devient celui de toute l'application : un
/// exercice créé ensuite ne le remplace pas.
pub(crate) fn retenir(rang: usize) {
    if CHOISI.get() < 0 {
        CHOISI.set(i32::try_from(rang).unwrap_or(-1));
    }
}

/// Rang à montrer : le choix s'il existe, sinon l'exercice à clore, sinon le
/// dernier. Rien sans exercice.
pub(crate) fn rang(calendrier: &Calendrier, choix: i32) -> Option<usize> {
    let tous = calendrier.exercices();
    let dernier = tous.len().checked_sub(1)?;
    let a_clore = || {
        let a = calendrier.exercice_a_clore()?;
        tous.iter().position(|e| e.code() == a.code())
    };
    Some(
        usize::try_from(choix)
            .ok()
            .filter(|&r| r <= dernier)
            .or_else(a_clore)
            .unwrap_or(dernier),
    )
}

/// Date proposée à la saisie : le jour même s'il est dans l'exercice, sinon la
/// date de sa dernière écriture, sinon son premier jour.
pub(crate) fn date_proposee(
    aujourd_hui: NaiveDate,
    (debut, fin): (NaiveDate, NaiveDate),
    derniere: Option<NaiveDate>,
) -> NaiveDate {
    if (debut..=fin).contains(&aujourd_hui) {
        aujourd_hui
    } else {
        derniere.unwrap_or(debut)
    }
}

pub(crate) fn installer(fenetre: &FenetrePrincipale) {
    fenetre.global::<ExerciceApi>().on_choisir(choisir);
}

#[cfg(test)]
mod essais {
    use super::*;

    fn le(a: i32, m: u32, j: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(a, m, j).unwrap()
    }

    #[test]
    fn la_date_proposee_reste_dans_l_exercice() {
        let bornes = (le(2027, 1, 1), le(2027, 12, 31));
        let derniere = Some(le(2027, 3, 5));
        assert_eq!(
            date_proposee(le(2027, 6, 2), bornes, derniere),
            le(2027, 6, 2)
        );
        assert_eq!(
            date_proposee(le(2028, 1, 2), bornes, derniere),
            le(2027, 3, 5)
        );
        assert_eq!(
            date_proposee(le(2026, 12, 26), bornes, None),
            le(2027, 1, 1)
        );
    }

    #[test]
    fn le_premier_exercice_montre_est_retenu() {
        choisir(-1);
        retenir(0);
        retenir(1);
        assert_eq!(choisi(), 0);
        choisir(-1);
    }
}
