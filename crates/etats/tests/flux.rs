//! Flux de trésorerie. Données fictives : Voltania Génie Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{A_SAISIR, Exercices, Raison, Saisies, Soldes, Statut, Tables};

fn tables() -> Tables {
    let mut t = Tables::officielles().unwrap();
    t.ajouter_correspondance(include_str!("donnees/passif-p1049.csv"))
        .unwrap();
    t
}

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

fn ouverture() -> Soldes {
    soldes(&[("1013", -1_000), ("5211", 1_000)])
}

/// Un exercice : matériel acheté 600 comptant, emprunt 500, vente 900 dont 200
/// à encaisser, achats 300 dont 100 dus, stock 50.
fn cloture() -> Soldes {
    soldes(&[
        ("1013", -1_000),
        ("162", -500),
        ("2441", 600),
        ("311", 50),
        ("4011", -100),
        ("4111", 200),
        ("5211", 1_400),
        ("6011", 300),
        ("6031", -50),
        ("7011", -900),
    ])
}

fn saisies() -> Saisies {
    A_SAISIR
        .iter()
        .map(|r| {
            let m = match *r {
                "FG" => -600,
                "FO" => 500,
                _ => 0,
            };
            (r.to_string(), Montant::new(m))
        })
        .collect()
}

#[test]
fn la_variation_de_tresorerie_egale_celle_du_bilan() {
    let (n, n1, s) = (cloture(), ouverture(), saisies());
    let flux = tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: Some(&n1),
                saisies: &s,
            },
            None,
        )
        .unwrap();
    let montant = |r: &str| flux.ligne(r).unwrap().montant.map(Montant::unites);
    let attendus = [
        ("ZA", 1_000),
        ("FA", 650),
        ("FB", 0),
        ("FC", -50),
        ("FD", -200),
        ("FE", 100),
        ("ZB", 500),
        ("ZC", -600),
        ("ZF", 500),
        ("ZG", 400),
        ("ZH", 1_400),
    ];
    for (r, m) in attendus {
        assert_eq!(montant(r), Some(m), "{r}");
    }
    assert_eq!(flux.controle, Some(Montant::new(1_400)));
    assert_eq!(flux.ecart, Some(Montant::ZERO));
    assert!(flux.statut() >= Statut::Deduit);
    assert!(flux.anomalies.is_empty());
    assert_eq!(flux.ligne("ZH").unwrap().precedent, None);
}

#[test]
fn une_ligne_non_saisie_laisse_les_totaux_incomplets() {
    let (n, n1, s) = (cloture(), ouverture(), Saisies::new());
    let flux = tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: Some(&n1),
                saisies: &s,
            },
            None,
        )
        .unwrap();
    for r in ["FF", "ZC", "ZF", "ZG", "ZH"] {
        assert_eq!(flux.ligne(r).unwrap().montant, None, "{r}");
    }
    assert_eq!(flux.ligne("ZB").unwrap().montant, Some(Montant::new(500)));
    assert_eq!(flux.ecart, None);
}

#[test]
fn la_colonne_precedente_demande_l_exercice_d_avant() {
    let (n, n1, n2, s) = (cloture(), ouverture(), Soldes::new(), saisies());
    let rien: Saisies = A_SAISIR
        .iter()
        .map(|r| {
            (
                r.to_string(),
                Montant::new(if *r == "FK" { 1_000 } else { 0 }),
            )
        })
        .collect();
    let flux = tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: Some(&n1),
                saisies: &s,
            },
            Some((&n2, &rien)),
        )
        .unwrap();
    assert_eq!(
        flux.ligne("ZH").unwrap().precedent,
        Some(Montant::new(1_000))
    );
}

/// Une provision HAO à court terme reprise : aucun mouvement de trésorerie.
#[test]
fn la_reprise_849_se_compense_avec_le_passif() {
    let n1 = soldes(&[("1013", -1_000), ("4998", -100), ("5211", 1_100)]);
    let n = soldes(&[("1013", -1_000), ("849", -100), ("5211", 1_100)]);
    let s: Saisies = A_SAISIR
        .iter()
        .map(|r| (r.to_string(), Montant::ZERO))
        .collect();
    let flux = tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: Some(&n1),
                saisies: &s,
            },
            None,
        )
        .unwrap();
    assert_eq!(flux.ecart, Some(Montant::ZERO));
}

#[test]
fn les_charges_hao_hors_formule_sont_signalees() {
    let (n, s) = (soldes(&[("831", 10), ("5211", -10)]), Saisies::new());
    let flux = tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: None,
                saisies: &s,
            },
            None,
        )
        .unwrap();
    assert!(
        flux.anomalies
            .iter()
            .any(|a| a.raison == Raison::HorsFormule)
    );
    assert_eq!(flux.ligne("FC").unwrap().montant, None);
}
