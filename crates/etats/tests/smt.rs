//! Système minimal de trésorerie. Données fictives : Voltania Génie Électrique SARL.

use chrono::NaiveDate;
use compta_domaine::chaine::Empreinte;
use compta_domaine::{
    CodeExercice, CodeJournal, DonneesEcriture, EcritureValidee, Ligne, Montant, NumeroCompte,
    RefEcriture, Sens,
};
use compta_etats::Raison;
use compta_etats::smt::{Motif, Rubrique, Smt, Ventilations, calculer, journal_tresorerie, notes};
use proptest::prelude::*;

/// Une écriture : le compte débité reçoit un montant positif, le crédité un négatif.
fn e(numero: u64, journal: &str, mois: u32, lignes: &[(&str, i64)]) -> EcritureValidee {
    let date = NaiveDate::from_ymd_opt(2030, mois, 5).unwrap();
    let donnees = DonneesEcriture {
        exercice: CodeExercice::nouveau("2030").unwrap(),
        journal: CodeJournal::nouveau(journal).unwrap(),
        date_valeur: date,
        date_enregistrement: date,
        reference_piece: format!("P-{numero}"),
        libelle: "Pièce « été » n° 1".into(),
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

fn annee() -> Vec<EcritureValidee> {
    vec![
        e(1, "AN", 1, &[("521", 1000), ("101", -1000)]),
        e(2, "BQ", 1, &[("521", 800), ("7011", -800)]),
        e(3, "BQ", 2, &[("6011", 300), ("521", -300)]),
        e(4, "CA", 2, &[("571", 100), ("521", -100)]),
        e(5, "CA", 3, &[("622", 50), ("571", -50)]),
        e(6, "BQ", 3, &[("521", 500), ("162", -500)]),
        e(7, "BQ", 4, &[("2444", 200), ("521", -200)]),
        e(8, "VT", 5, &[("4111", 400), ("7011", -400)]),
        e(9, "BQ", 6, &[("521", 250), ("4111", -250)]),
        e(10, "AC", 7, &[("6011", 90), ("4011", -90)]),
        e(11, "OD", 12, &[("6813", 40), ("2844", -40)]),
    ]
}

fn montant(lignes: &[compta_etats::smt::LigneSmt], ordre: u8) -> Result<i64, Motif> {
    let l = lignes.iter().find(|l| l.ordre == ordre).unwrap();
    assert_eq!(l.page_pdf, 1081, "{l:?}");
    l.montant.map(|m| m.unites())
}

fn smt(n: &[EcritureValidee]) -> Smt {
    calculer(n, None, None, &Ventilations::new()).unwrap()
}

#[test]
fn recettes_depenses_et_bilan() {
    let s = smt(&annee());
    let r = |ordre| montant(&s.resultat, ordre);
    assert_eq!(
        [2, 3, 4, 5, 6, 10, 11, 12, 16].map(r),
        [1050, 0, 1050, 300, 50, 0, 350, 700, 40].map(Ok)
    );
    assert_eq!(r(17), Err(Motif::ResultatNonElucide));
    assert_eq!(r(13), Err(Motif::SansExercicePrecedent));
    // Emprunt reçu (500) et matériel payé (200), hors du compte de résultat.
    let hors: i64 = s.hors_resultat.iter().map(|h| h.1.unites()).sum();
    assert_eq!(hors, 300);
    assert!(s.a_ventiler.is_empty() && s.a_preciser.is_empty());

    let a = |ordre| montant(&s.actif, ordre);
    assert_eq!([2, 3, 4, 5, 6].map(a), [160, 0, 150, 50, 1950].map(Ok));
    assert_eq!(s.total_actif.unwrap().0.unites(), 2310);
    let p = |ordre| montant(&s.passif, ordre);
    assert_eq!([2, 4, 5].map(p), [1000, 500, 90].map(Ok));
    assert_eq!(p(3), Err(Motif::ResultatNonElucide));
    assert_eq!(s.total_passif, Some(Motif::ResultatNonElucide));
    assert!(s.anomalies.is_empty());
    assert_eq!(s.resultat.len(), 16);
}

#[test]
fn variations_avec_l_exercice_precedent() {
    let avant = vec![e(1, "VT", 3, &[("4111", 100), ("7011", -100)])];
    let s = calculer(&annee(), Some(&avant), None, &Ventilations::new()).unwrap();
    let r = |ordre| montant(&s.resultat, ordre);
    assert_eq!([13, 14, 15].map(r), [0, 50, 90].map(Ok));
    // N-1 sans N-2 : ses variations ne se calculent pas.
    let n1 = |ordre: u8| {
        s.resultat
            .iter()
            .find(|l| l.ordre == ordre)
            .unwrap()
            .precedent
    };
    assert_eq!(n1(14), Err(Motif::SansExercicePrecedent));
    assert_eq!(n1(2), Ok(Montant::ZERO));
    assert_eq!(n1(17), Err(Motif::ResultatNonElucide));
}

#[test]
fn paiement_partiel_a_ventiler_puis_ventile() {
    let n = vec![e(1, "BQ", 2, &[("6011", 100), ("521", -40), ("4011", -60)])];
    let s = smt(&n);
    assert_eq!(s.a_ventiler.len(), 1);
    assert_eq!(s.a_ventiler[0].mouvement.unites(), -40);
    for ordre in [5, 11, 12] {
        assert_eq!(
            montant(&s.resultat, ordre),
            Err(Motif::EcrituresAVentiler(1))
        );
    }
    let cible: RefEcriture = s.a_ventiler[0].ecriture.clone();
    let saisie =
        |m| Ventilations::from([(cible.clone(), vec![(Rubrique::Ligne(5), Montant::new(m))])]);
    // Une ventilation qui ne fait pas le mouvement reste sans effet.
    let faux = calculer(&n, None, None, &saisie(100)).unwrap();
    assert_eq!(faux.a_ventiler.len(), 1);
    let juste = calculer(&n, None, None, &saisie(40)).unwrap();
    assert_eq!(montant(&juste.resultat, 5), Ok(40));
    assert!(juste.a_ventiler.is_empty());
}

#[test]
fn fournisseur_signale_virement_ignore_correction_negative() {
    let paiement = e(1, "BQ", 2, &[("4011", 70), ("521", -70)]);
    let virement = e(2, "BQ", 2, &[("585", 30), ("521", -30)]);
    let s = smt(&[paiement, virement]);
    assert_eq!(montant(&s.resultat, 10), Ok(70));
    assert_eq!(s.a_preciser.len(), 1);
    assert!(s.a_ventiler.is_empty() && s.hors_resultat.is_empty());

    // Vente puis sa correction en négatif : la recette s'annule.
    let vente = e(1, "BQ", 2, &[("521", 100), ("7011", -100)]);
    let cible = RefEcriture {
        exercice: CodeExercice::nouveau("2030").unwrap(),
        journal: CodeJournal::nouveau("BQ").unwrap(),
        numero: 1,
    };
    let mut donnees = vente.donnees().clone();
    for l in &mut donnees.lignes {
        l.montant = l.montant.oppose().unwrap();
        l.corrige = Some(cible.clone());
    }
    let correction = EcritureValidee::reconstruire(donnees, 2, 2, Empreinte::default()).unwrap();
    let s = smt(&[vente, correction]);
    assert_eq!(montant(&s.resultat, 2), Ok(0));
    assert_eq!(montant(&s.resultat, 10), Ok(0));
}

#[test]
fn compte_sans_ligne_et_resultat_anterieur_signales() {
    let s = smt(&[
        e(1, "AN", 1, &[("521", 500), ("131", -200), ("141", -300)]),
        e(2, "OD", 2, &[("901", 5), ("905", -5)]),
    ]);
    assert_eq!(s.anomalies.len(), 1);
    assert_eq!(s.anomalies[0].compte.as_str(), "141");
    assert_eq!(s.anomalies[0].raison, Raison::SansPoste);
    assert_eq!(s.resultat_anterieur.unites(), -200);
}

#[test]
fn note_4_journal_par_compte_et_par_mois() {
    let banque = NumeroCompte::nouveau("521").unwrap();
    let mars = NaiveDate::from_ymd_opt(2030, 3, 1).unwrap();
    let j = journal_tresorerie(&annee(), &banque, mars, &Ventilations::new()).unwrap();
    // 1000 d'ouverture + 800 - 300 - 100.
    assert_eq!(j.report.unites(), 1400);
    assert_eq!(j.lignes.len(), 1);
    assert_eq!(j.solde_a_reporter.unites(), 1900);
    let janvier = NaiveDate::from_ymd_opt(2030, 1, 1).unwrap();
    let j = journal_tresorerie(&annee(), &banque, janvier, &Ventilations::new()).unwrap();
    assert_eq!(j.report.unites(), 1000);
    assert_eq!(j.lignes[0].ventilation, [(1, Montant::new(800))]);
    let caisse = NumeroCompte::nouveau("571").unwrap();
    let j = journal_tresorerie(&annee(), &caisse, mars, &Ventilations::new()).unwrap();
    assert_eq!(j.lignes[0].ventilation, [(6, Montant::new(50))]);
    assert_eq!(j.solde_a_reporter.unites(), 50);
}

proptest! {
    /// Recettes moins dépenses plus hors résultat : la variation de la trésorerie.
    #[test]
    fn les_flux_expliquent_la_tresorerie(
        pieces in prop::collection::vec((0usize..10, 0usize..3, 1i64..1_000_000, any::<bool>()), 1..40)
    ) {
        let autres = ["101", "162", "2444", "4011", "4111", "622", "661", "7011", "443", "585"];
        let tresorerie = ["521", "571", "552"];
        let ecritures: Vec<_> = pieces
            .iter()
            .zip(1..)
            .map(|(&(a, t, m, entree), n)| {
                let m = if entree { m } else { -m };
                e(n, "OD", 4, &[(tresorerie[t], m), (autres[a], -m)])
            })
            .collect();
        let s = smt(&ecritures);
        let hors: i64 = s.hors_resultat.iter().map(|h| h.1.unites()).sum();
        let variation: i64 = pieces
            .iter()
            .filter(|p| autres[p.0] != "585")
            .map(|p| if p.3 { p.2 } else { -p.2 })
            .sum();
        prop_assert_eq!(montant(&s.resultat, 12).unwrap() + hors, variation);
    }
}

#[test]
fn virement_non_solde_signale_hors_de_la_banque() {
    let s = smt(&[e(1, "BQ", 2, &[("585", 30), ("521", -30)])]);
    assert_eq!(montant(&s.actif, 6), Ok(-30));
    assert_eq!(s.anomalies.len(), 1);
    assert_eq!(s.anomalies[0].compte.as_str(), "585");
}

/// Une opération tardive paraît au mois de son enregistrement (article 22).
#[test]
fn journal_au_mois_d_enregistrement() {
    let mut donnees = e(1, "BQ", 2, &[("521", 100), ("7011", -100)])
        .donnees()
        .clone();
    donnees.date_enregistrement = NaiveDate::from_ymd_opt(2030, 4, 1).unwrap();
    let tardive = [EcritureValidee::reconstruire(donnees, 1, 1, Empreinte::default()).unwrap()];
    let banque = NumeroCompte::nouveau("521").unwrap();
    let au = |mois| {
        let le = NaiveDate::from_ymd_opt(2030, mois, 1).unwrap();
        journal_tresorerie(&tardive, &banque, le, &Ventilations::new()).unwrap()
    };
    assert!(au(2).lignes.is_empty());
    assert_eq!(au(4).lignes.len(), 1);
    assert_eq!(au(5).report.unites(), 100);
}

#[test]
fn ecritures_de_solde_de_l_utilisateur() {
    let mut n = annee();
    n.push(e(12, "OD", 12, &[("131", 40), ("6813", -40)]));
    let s = smt(&n);
    assert_eq!(montant(&s.resultat, 16), Ok(40));
    assert_eq!(s.resultat_anterieur, Montant::ZERO);
}

#[test]
fn notes_totaux_certains_le_reste_a_saisir() {
    let n = notes(&annee(), None).unwrap();
    let pages: Vec<u16> = n.iter().map(|n| n.page_pdf).collect();
    assert_eq!(pages, [1083, 1084, 1085, 1086, 1087, 1088]);
    let creances = n[2].lignes.iter().find(|l| l.ordre == 3).unwrap();
    assert_eq!(creances.montant, Ok(Montant::new(150)));
    assert_eq!(creances.precedent, Err(Motif::SansExercicePrecedent));
    assert!(n[0].lignes.is_empty() && !n[0].textes.is_empty());
    assert!(n[2].mention.as_ref().unwrap().starts_with("Soldes entiers"));
    assert!(smt(&annee()).mentions[0].starts_with("(1)"));
    assert_eq!(n[2].colonnes.len(), 2);
}

/// Report rattrapé : les à-nouveaux enregistrés en avril ouvrent janvier.
#[test]
fn a_nouveaux_enregistres_tard_dans_le_report() {
    let mut d = e(1, "AN", 1, &[("521", 1000), ("101", -1000)])
        .donnees()
        .clone();
    d.date_enregistrement = NaiveDate::from_ymd_opt(2030, 4, 1).unwrap();
    let an = EcritureValidee::reconstruire(d, 1, 1, Empreinte::default()).unwrap();
    let banque = NumeroCompte::nouveau("521").unwrap();
    let janvier = NaiveDate::from_ymd_opt(2030, 1, 1).unwrap();
    let j = journal_tresorerie(&[an], &banque, janvier, &Ventilations::new()).unwrap();
    assert_eq!(j.report.unites(), 1000);
}

#[test]
fn ventilation_a_parts_inventees_refusee() {
    let n = [e(1, "BQ", 2, &[("6011", 100), ("521", -40), ("4011", -60)])];
    let cible = smt(&n).a_ventiler[0].ecriture.clone();
    let parts = vec![
        (Rubrique::Ligne(2), Montant::new(1000)),
        (Rubrique::Ligne(5), Montant::new(1040)),
    ];
    let s = calculer(&n, None, None, &Ventilations::from([(cible, parts)])).unwrap();
    assert_eq!(s.a_ventiler.len(), 1);
}

#[test]
fn note_4_d_accord_avec_le_compte_de_resultat() {
    let n = [e(1, "BQ", 3, &[("521", 500), ("162", -500)])];
    let banque = NumeroCompte::nouveau("521").unwrap();
    let mars = NaiveDate::from_ymd_opt(2030, 3, 1).unwrap();
    let j = journal_tresorerie(&n, &banque, mars, &Ventilations::new()).unwrap();
    assert_eq!(j.lignes[0].ventilation, [(10, Montant::new(500))]);
    assert_eq!(montant(&smt(&n).resultat, 3), Ok(0));
}

#[test]
fn note_4_recoit_les_ventilations() {
    let n = [e(1, "BQ", 2, &[("6011", 100), ("521", -40), ("4011", -60)])];
    let cible = smt(&n).a_ventiler[0].ecriture.clone();
    let v = Ventilations::from([(cible, vec![(Rubrique::Ligne(5), Montant::new(40))])]);
    let banque = NumeroCompte::nouveau("521").unwrap();
    let fevrier = NaiveDate::from_ymd_opt(2030, 2, 1).unwrap();
    let j = journal_tresorerie(&n, &banque, fevrier, &v).unwrap();
    assert_eq!(j.lignes[0].ventilation, [(4, Montant::new(40))]);
}

#[test]
fn tva_comptant_comme_a_terme() {
    let comptant = [e(
        1,
        "BQ",
        2,
        &[("521", 118), ("7011", -100), ("4431", -18)],
    )];
    let a_terme = [
        e(1, "VT", 2, &[("4111", 118), ("7011", -100), ("4431", -18)]),
        e(2, "BQ", 3, &[("521", 118), ("4111", -118)]),
    ];
    let l2 = |n: &[EcritureValidee]| montant(&smt(n).resultat, 2);
    assert_eq!([l2(&comptant), l2(&a_terme)], [Ok(118), Ok(118)]);
    for n in [&comptant[..], &a_terme[..]] {
        assert!(
            smt(n)
                .mentions
                .iter()
                .any(|m| m.contains("taxes comprises"))
        );
    }
    let achat = [e(1, "BQ", 2, &[("6011", 100), ("4452", 18), ("521", -118)])];
    assert_eq!(montant(&smt(&achat).resultat, 5), Ok(118));
}

#[test]
fn a_ventiler_de_l_exercice_precedent() {
    let avant = [e(1, "BQ", 2, &[("6011", 100), ("521", -40), ("4011", -60)])];
    let s = calculer(&annee(), Some(&avant), None, &Ventilations::new()).unwrap();
    assert_eq!(s.a_ventiler.len(), 1);
    assert_eq!(montant(&s.resultat, 5), Ok(300));
}

#[test]
fn emprunt_net_de_frais_ventilable() {
    let n = [e(1, "BQ", 2, &[("521", 970), ("6311", 30), ("162", -1000)])];
    let cible = smt(&n).a_ventiler[0].ecriture.clone();
    let avec = |frais| {
        let parts = vec![
            (Rubrique::Hors, Montant::new(970 + frais)),
            (Rubrique::Ligne(10), Montant::new(frais)),
        ];
        let v = Ventilations::from([(cible.clone(), parts)]);
        calculer(&n, None, None, &v).unwrap()
    };
    assert!(avec(30).a_ventiler.is_empty());
    // Plus de frais que l'écriture n'en porte.
    assert_eq!(avec(31).a_ventiler.len(), 1);
}

#[test]
fn tva_repartie_pareil_en_note_4_et_au_compte_de_resultat() {
    let banque = NumeroCompte::nouveau("521").unwrap();
    let fevrier = NaiveDate::from_ymd_opt(2030, 2, 1).unwrap();
    let colonnes = |n: &[EcritureValidee]| {
        journal_tresorerie(n, &banque, fevrier, &Ventilations::new())
            .unwrap()
            .lignes[0]
            .ventilation
            .iter()
            .map(|c| (c.0, c.1.unites()))
            .collect::<Vec<_>>()
    };
    let achats = [e(
        1,
        "BQ",
        2,
        &[("6011", 100), ("6021", 100), ("4452", 36), ("521", -236)],
    )];
    assert_eq!(colonnes(&achats), [(4, 100), (5, 100), (9, 36)]);
    let s = smt(&achats);
    assert_eq!([5, 10].map(|l| montant(&s.resultat, l)), [Ok(200), Ok(36)]);
    let materiel = [e(
        1,
        "BQ",
        2,
        &[("2444", 100), ("2611", 100), ("4451", 36), ("521", -236)],
    )];
    assert_eq!(colonnes(&materiel), [(3, 100), (10, 136)]);
    let s = smt(&materiel);
    assert_eq!(montant(&s.resultat, 10), Ok(0));
    let hors: i64 = s.hors_resultat.iter().map(|h| h.1.unites()).sum();
    assert_eq!(hors, -236);
}

#[test]
fn toutes_taxes_comprises_dit_aussi_pour_n_1() {
    let avant = [e(
        1,
        "BQ",
        2,
        &[("521", 118), ("7011", -100), ("4431", -18)],
    )];
    let s = calculer(&annee(), Some(&avant), None, &Ventilations::new()).unwrap();
    assert!(s.mentions.iter().any(|m| m.contains("taxes comprises")));
}
