//! Relecture SMT 1. Données fictives : Voltania Génie Électrique SARL.

use chrono::NaiveDate;
use compta_domaine::chaine::Empreinte;
use compta_domaine::{
    CodeExercice, CodeJournal, DonneesEcriture, EcritureValidee, Ligne, Montant, NumeroCompte, Sens,
};
use compta_etats::smt::{
    Rubrique, Ventilations, calculer, journal_tresorerie, ventilation_acceptee,
};

fn e(numero: u64, lignes: &[(&str, i64)]) -> EcritureValidee {
    let date = NaiveDate::from_ymd_opt(2030, 3, 5).unwrap();
    let donnees = DonneesEcriture {
        exercice: CodeExercice::nouveau("2030").unwrap(),
        journal: CodeJournal::nouveau("OD").unwrap(),
        date_valeur: date,
        date_enregistrement: date,
        reference_piece: format!("P-{numero}"),
        libelle: "essai".into(),
        origine: "essai".into(),
        auteur: "essai".into(),
        lignes: lignes
            .iter()
            .map(|(c, m)| {
                Ligne::new(
                    NumeroCompte::nouveau(c).unwrap(),
                    if *m > 0 { Sens::Debit } else { Sens::Credit },
                    Montant::new(m.abs()),
                )
            })
            .collect(),
    };
    EcritureValidee::reconstruire(donnees, numero, numero, Empreinte::default()).unwrap()
}

fn journal(n: &[EcritureValidee], compte: &str, v: &Ventilations) -> Vec<(u8, Montant)> {
    let mars = NaiveDate::from_ymd_opt(2030, 3, 1).unwrap();
    journal_tresorerie(n, &NumeroCompte::nouveau(compte).unwrap(), mars, v)
        .unwrap()
        .lignes[0]
        .ventilation
        .clone()
}

/// Achat réglé par caisse et banque : classé seul au compte de résultat, mais
/// aucune colonne au journal de la banque ni à celui de la caisse.
#[test]
fn achat_regle_par_caisse_et_banque_ventile_au_journal() {
    let n = [e(1, &[("6011", 100), ("571", -40), ("521", -60)])];
    let s = calculer(&n, None, None, &Ventilations::new()).unwrap();
    assert!(s.a_ventiler.is_empty());
    let achats = s.resultat.iter().find(|l| l.ordre == 5).unwrap();
    assert_eq!(achats.montant, Ok(Montant::new(100)));
    assert_ne!(journal(&n, "521", &Ventilations::new()), []);
}

/// Retrait avec frais : ventilation acceptée, journal toujours vide.
#[test]
fn retrait_avec_frais_ventile_reste_vide_au_journal() {
    let n = [e(1, &[("571", 100), ("631", 5), ("521", -105)])];
    let parts = vec![(Rubrique::Ligne(10), Montant::new(5))];
    assert!(ventilation_acceptee(&n[0], &parts).unwrap());
    let cible = compta_domaine::RefEcriture {
        exercice: n[0].donnees().exercice.clone(),
        journal: n[0].donnees().journal.clone(),
        numero: 1,
    };
    let v = Ventilations::from([(cible, parts)]);
    assert_ne!(journal(&n, "521", &v), []);
}

/// Règlement d'un fournisseur précisé en achats : « Dépenses sur achats » au
/// compte de résultat, « Autres dépenses » au journal.
#[test]
fn fournisseur_precise_en_achats_va_en_achats_au_journal() {
    let n = [e(1, &[("4011", 100), ("521", -100)])];
    let s = calculer(&n, None, None, &Ventilations::new()).unwrap();
    let cible = s.a_preciser[0].clone();
    let v = Ventilations::from([(cible, vec![(Rubrique::Ligne(5), Montant::new(100))])]);
    let s = calculer(&n, None, None, &v).unwrap();
    let achats = s.resultat.iter().find(|l| l.ordre == 5).unwrap();
    assert_eq!(achats.montant, Ok(Montant::new(100)));
    let colonnes = journal(&n, "521", &v);
    assert!(matches!(colonnes[0].0, 4 | 5), "colonne {colonnes:?}");
}

fn ligne(n: &[EcritureValidee], v: &Ventilations, ordre: u8) -> i64 {
    calculer(n, None, None, v)
        .unwrap()
        .resultat
        .iter()
        .find(|l| l.ordre == ordre)
        .unwrap()
        .montant
        .unwrap()
        .unites()
}

/// Vente encaissée en caisse et achat payé par banque dans la même écriture :
/// total de trésorerie nul, recette et dépense disparaissent sans un mot.
#[test]
fn ecriture_compensee_garde_recette_et_depense() {
    let n = [e(
        1,
        &[("571", 100), ("7011", -100), ("6011", 100), ("521", -100)],
    )];
    let v = Ventilations::new();
    let s = calculer(&n, None, None, &v).unwrap();
    assert!(
        !s.a_ventiler.is_empty() || (ligne(&n, &v, 2), ligne(&n, &v, 5)) == (100, 100),
        "ventes {} achats {}, à ventiler {}",
        ligne(&n, &v, 2),
        ligne(&n, &v, 5),
        s.a_ventiler.len()
    );
}

/// Encaissement net de frais taxés : la ventilation TTC est refusée.
#[test]
fn frais_avec_tva_se_ventilent_ttc() {
    let n = e(
        1,
        &[
            ("521", 8820),
            ("631", 1000),
            ("4454", 180),
            ("7011", -10000),
        ],
    );
    let parts = |v: i64, d: i64| {
        [
            (Rubrique::Ligne(2), Montant::new(v)),
            (Rubrique::Ligne(10), Montant::new(d)),
        ]
    };
    let ttc = ventilation_acceptee(&n, &parts(10000, 1180)).unwrap();
    let ht = ventilation_acceptee(&n, &parts(9820, 1000)).unwrap();
    assert!(
        ttc,
        "TTC accepté {ttc}, TVA déduite de la vente acceptée {ht}"
    );
}

/// Paiement fournisseur précisé en achats puis corrigé en négatif.
#[test]
fn correction_d_une_ecriture_ventilee_s_annule() {
    let premiere = e(1, &[("4011", 100), ("521", -100)]);
    let mut donnees = e(2, &[("4011", 100), ("521", -100)]).donnees().clone();
    let cible = compta_domaine::RefEcriture {
        exercice: premiere.donnees().exercice.clone(),
        journal: premiere.donnees().journal.clone(),
        numero: 1,
    };
    for l in donnees.lignes.iter_mut() {
        l.montant = Montant::new(-100);
        l.corrige = Some(cible.clone());
    }
    let correction = EcritureValidee::reconstruire(donnees, 2, 2, Empreinte::default()).unwrap();
    let v = Ventilations::from([(cible, vec![(Rubrique::Ligne(5), Montant::new(100))])]);
    let n = [premiere, correction];
    assert_eq!((ligne(&n, &v, 5), ligne(&n, &v, 10)), (0, 0));
}

/// Écriture compensée : ventilable à hauteur de ce qui est passé, pas au-delà.
#[test]
fn ecriture_compensee_sans_montant_invente() {
    let n = e(
        1,
        &[("571", 100), ("4111", -100), ("4011", 100), ("521", -100)],
    );
    let parts = |v: i64| {
        [
            (Rubrique::Ligne(2), Montant::new(v)),
            (Rubrique::Ligne(5), Montant::new(v)),
        ]
    };
    assert!(ventilation_acceptee(&n, &parts(100)).unwrap());
    assert!(!ventilation_acceptee(&n, &parts(101)).unwrap());
}

/// Les journaux de deux comptes ne comptent pas deux fois la même dépense.
#[test]
fn deux_comptes_se_partagent_la_ventilation_sans_doublon() {
    let v = Ventilations::new();
    let n = [e(1, &[("6011", 100), ("571", -40), ("521", -60)])];
    assert_eq!(journal(&n, "521", &v), [(4, Montant::new(60))]);
    assert_eq!(journal(&n, "571", &v), [(4, Montant::new(40))]);
    let n = [e(1, &[("571", 100), ("631", 5), ("521", -105)])];
    assert_eq!(journal(&n, "571", &v), []);
    let n = [e(
        1,
        &[("571", 100), ("7011", -100), ("6011", 100), ("521", -100)],
    )];
    let cible = compta_domaine::RefEcriture {
        exercice: n[0].donnees().exercice.clone(),
        journal: n[0].donnees().journal.clone(),
        numero: 1,
    };
    let v = Ventilations::from([(
        cible,
        vec![
            (Rubrique::Ligne(2), Montant::new(100)),
            (Rubrique::Matieres, Montant::new(100)),
        ],
    )]);
    assert_eq!(journal(&n, "571", &v), [(1, Montant::new(100))]);
    assert_eq!(journal(&n, "521", &v), [(5, Montant::new(100))]);
}
