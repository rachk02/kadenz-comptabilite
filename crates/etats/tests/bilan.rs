//! Bilan. Données fictives : Voltania Génie Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{Bilan, Raison, Soldes, Statut, Tables};
use compta_plan::plan_officiel;
use proptest::prelude::*;

fn tables() -> Tables {
    Tables::officielles().unwrap()
}

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

fn voltania() -> Soldes {
    soldes(&[
        ("1013", -5_000),
        ("2441", 2_000),
        ("2844", -500),
        ("2818", -100),
        ("311", 800),
        ("4011", -900),
        ("4111", 1_500),
        ("4191", -200),
        ("4431", -270),
        ("5211", 2_600),
        ("571", 70),
        ("6011", 400),
        ("7011", -400),
    ])
}

fn montant(etat: &compta_etats::Etat, reference: &str) -> i64 {
    etat.poste(reference).unwrap().montant.unites()
}

#[test]
fn actif_egal_passif_et_resultat_du_bilan_egal_au_compte_de_resultat() {
    let t = tables();
    let avant = soldes(&[("1013", -5_000), ("5211", 5_000)]);
    let b = t.bilan(&voltania(), Some(&avant)).unwrap();
    assert_eq!(montant(&b.actif, "BZ"), montant(&b.passif, "DZ"));
    assert_eq!(
        b.actif.poste("BZ").unwrap().precedent,
        b.passif.poste("DZ").unwrap().precedent
    );
    assert_eq!(
        b.actif.poste("BZ").unwrap().precedent,
        Some(Montant::new(5_000))
    );
    let cr = t.compte_de_resultat(&voltania(), Some(&avant)).unwrap();
    assert_eq!(montant(&b.passif, "CJ"), montant(&cr, "XI"));

    let am = b.actif.poste("AM").unwrap();
    assert_eq!(
        [am.brut, am.deductions, am.montant].map(Montant::unites),
        [2_000, 500, 1_500]
    );
    assert_eq!(b.actif.statut(), Statut::Deduit);
    assert_eq!(b.passif.statut(), Statut::Lu);
    // 2818 est partagé entre AE et AH (`p`) : compté au sous-total AD seulement.
    assert_eq!(montant(&b.actif, "AD"), -100);
    assert_eq!(montant(&b.actif, "AE"), 0);
    let raisons: Vec<_> = b
        .anomalies
        .iter()
        .map(|a| (a.compte.as_str(), a.raison))
        .collect();
    assert_eq!(raisons, [("2818", Raison::NonReparti)]);
}

#[test]
fn une_ligne_douteuse_marque_l_etat() {
    let mut t = tables();
    t.ajouter_correspondance(
        "etat;ref;comptes;amort_depreciations;statut\nbilan-passif;CA;101 à 104;;douteux\n",
    )
    .unwrap();
    let b = t.bilan(&soldes(&[("1013", -10)]), None).unwrap();
    assert_eq!(b.passif.statut(), Statut::Douteux);
    assert_eq!(montant(&b.passif, "CA"), 10);
    assert!(b.anomalies.is_empty());
}

#[test]
fn le_sens_de_chaque_exercice_choisit_le_cote() {
    let b = tables()
        .bilan(&soldes(&[("5211", -40)]), Some(&soldes(&[("5211", 70)])))
        .unwrap();
    let bs = b.actif.poste("BS").unwrap();
    let dr = b.passif.poste("DR").unwrap();
    assert_eq!(
        (bs.montant.unites(), bs.precedent),
        (0, Some(Montant::new(70)))
    );
    assert_eq!(
        (dr.montant.unites(), dr.precedent),
        (40, Some(Montant::ZERO))
    );
}

#[test]
fn sans_table_du_passif_les_comptes_sont_signales() {
    // La correspondance officielle, privée de ses lignes du passif.
    let actif: String = include_str!("../../plan/donnees/etats/correspondance.csv")
        .lines()
        .filter(|l| !l.starts_with("bilan-passif"))
        .map(|l| format!("{l}\n"))
        .collect();
    let t = Tables::avec_correspondance(&actif).unwrap();
    let b = t.bilan(&soldes(&[("1013", -10)]), None).unwrap();
    assert_eq!(b.anomalies[0].raison, Raison::SansPoste);
}

fn details() -> Vec<String> {
    let plan = plan_officiel().unwrap();
    plan.iter()
        .filter(|c| !plan.iter().any(|f| f.parent.as_ref() == Some(&c.compte)))
        .map(|c| c.compte.clone())
        .collect()
}

/// Où tombe un compte seul : nombre de postes de détail et anomalies.
fn placement(b: &Bilan, compte: &str) -> (usize, Vec<Raison>) {
    let totaux = [
        "AD", "AI", "AQ", "AZ", "BG", "BK", "BT", "BZ", "CP", "DD", "DF", "DP", "DT", "DZ",
    ];
    let postes = b
        .actif
        .postes
        .iter()
        .chain(&b.passif.postes)
        .filter(|p| !totaux.contains(&p.modele.reference.as_str()))
        .filter(|p| p.composants.iter().any(|c| c.compte.as_str() == compte))
        .count();
    (postes, b.anomalies.iter().map(|a| a.raison).collect())
}

/// Chaque compte de bilan du plan tombe dans un poste et un seul, pour chaque
/// sens de solde, ou il est signalé. Les trous sont écrits ici en clair.
#[test]
fn chaque_compte_de_bilan_tombe_dans_un_poste_et_un_seul() {
    let t = tables();
    let mut sans_poste = Vec::new();
    for compte in details().iter().filter(|c| c.as_str() < "6") {
        for (sens, solde) in [("débiteur", 1), ("créditeur", -1)] {
            let b = t.bilan(&soldes(&[(compte, solde)]), None).unwrap();
            match placement(&b, compte) {
                (1, raisons) if raisons.is_empty() => {}
                (0, raisons) if raisons == [Raison::NonReparti] => {}
                (0, raisons) if raisons == [Raison::SansPoste] => {
                    sans_poste.push(format!("{compte} {sens}"));
                }
                autre => panic!("{compte} solde {solde} : {autre:?}"),
            }
        }
    }
    println!("comptes de bilan sans poste : {sans_poste:?}");
    // Trous du tableau lui-même (p. 1049 et 1071), à confirmer par le comptable.
    let mut attendus = Vec::new();
    let mut trou = |comptes: &[&str], sens: &[&str]| {
        for c in comptes {
            attendus.extend(sens.iter().map(|s| format!("{c} {s}")));
        }
    };
    let deux = ["débiteur", "créditeur"];
    // Résultat en instance (130) et soldes intermédiaires (132 à 138) : la
    // p. 1049 ne cite que 131 et 139.
    trou(
        &["1301", "1309", "132", "133", "134", "135", "136", "137"],
        &deux,
    );
    trou(&["1381", "1382", "1383", "1384"], &deux);
    // Comptes de liaison, immobilisations en cours, virements de fonds.
    trou(&["186", "187", "188", "2394", "2395", "2398"], &deux);
    // Trésorerie au sens que ni l'actif ni le passif ne citent.
    trou(&["541", "542", "543", "544", "545"], &["créditeur"]);
    trou(&["551", "552", "553", "554", "558"], &["créditeur"]);
    trou(&["561", "566"], &["débiteur"]);
    trou(
        &["5711", "5712", "5721", "5722", "5731", "5732"],
        &["créditeur"],
    );
    trou(&["581", "582"], &["créditeur"]);
    trou(&["585", "588"], &deux);
    attendus.sort();
    sans_poste.sort();
    assert_eq!(sans_poste, attendus);
}

proptest! {
    /// Balance équilibrée quelconque : l'écart entre actif et passif est
    /// exactement la somme des soldes signalés sans poste.
    #[test]
    fn actif_moins_passif_egale_les_comptes_signales(
        tirage in proptest::collection::vec(
            (any::<proptest::sample::Index>(), -1_000_000_i64..1_000_000), 0..40)
    ) {
        let comptes = details();
        let comptes: Vec<_> = comptes.iter().filter(|c| c.as_str() < "9").collect();
        let mut s = Soldes::new();
        for (i, m) in &tirage {
            s.insert(NumeroCompte::nouveau(i.get(&comptes)).unwrap(), Montant::new(*m));
        }
        let banque = NumeroCompte::nouveau("5211").unwrap();
        s.remove(&banque);
        let reste: i64 = s.values().map(|m| m.unites()).sum();
        s.insert(banque, Montant::new(-reste));
        let b = tables().bilan(&s, None).unwrap();
        let ecartes: i64 = b
            .anomalies
            .iter()
            .filter(|a| matches!(a.raison, Raison::SansPoste | Raison::PlusieursPostes))
            .map(|a| a.solde.unites())
            .sum();
        prop_assert_eq!(montant(&b.actif, "BZ") - montant(&b.passif, "DZ"), -ecartes);
    }
}
