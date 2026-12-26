//! Quatre règles appuyées par un texte. Pages : numéros du scan officiel, sauf
//! le Guide d'application (p. 334 et 335). Données fictives : Voltania Génie
//! Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{A_SAISIR, Bilan, Exercices, Flux, Saisies, Soldes, Statut, Tables};

fn tables() -> Tables {
    Tables::avec_choix().unwrap()
}

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    assert_eq!(
        lignes.iter().map(|l| l.1).sum::<i64>(),
        0,
        "balance d'essai déséquilibrée"
    );
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

fn flux_de(t: &Tables, n: &Soldes, n1: &Soldes, saisi: &[(&str, i64)]) -> Flux {
    let mut s: Saisies = A_SAISIR
        .iter()
        .map(|r| (r.to_string(), Montant::ZERO))
        .collect();
    for (r, m) in saisi {
        s.insert(r.to_string(), Montant::new(*m));
    }
    t.flux(
        Exercices {
            soldes: n,
            precedents: Some(n1),
            saisies: &s,
        },
        None,
    )
    .unwrap()
}

fn montant(f: &Flux, r: &str) -> i64 {
    f.ligne(r).unwrap().montant.unwrap().unites()
}

fn ecart(f: &Flux) -> i64 {
    f.ecart.unwrap().unites()
}

fn poste(b: &Bilan, r: &str) -> i64 {
    let p = b.actif.poste(r).or_else(|| b.passif.poste(r));
    p.unwrap().montant.unites()
}

fn ouverture() -> Soldes {
    soldes(&[("1013", -1_000), ("5211", 1_000)])
}

/// Guide p. 334 et scan p. 1010 : la charge HAO décaissée réduit la CAFG ; la
/// dotation HAO (85), sans décaissement, n'y entre pas.
#[test]
fn charges_hao_dans_la_cafg() {
    let n = soldes(&[
        ("1013", -1_000),
        ("2911", -50),
        ("5211", 700),
        ("831", 300),
        ("851", 50),
    ]);
    let f = flux_de(&tables(), &n, &ouverture(), &[]);
    assert_eq!(
        (montant(&f, "FA"), montant(&f, "ZH"), ecart(&f)),
        (-300, 700, 0)
    );
    assert!(f.anomalies.is_empty());
}

/// Réserve : une charge HAO sans décaissement, sur une créance de cession que FB
/// exclut, laisse un écart égal à son montant.
#[test]
fn charge_hao_sans_decaissement_sur_un_485() {
    let n1 = soldes(&[("1013", -1_000), ("485", 80), ("5211", 920)]);
    let n = soldes(&[("1013", -1_000), ("5211", 920), ("834", 80)]);
    let f = flux_de(&tables(), &n, &n1, &[]);
    assert_eq!(
        (montant(&f, "FA"), montant(&f, "FB"), ecart(&f)),
        (-80, 0, -80)
    );
}

/// Scan p. 403 : le 4794 est une dette financière. Emprunt réévalué à la baisse,
/// aucun mouvement de trésorerie ; une ancienne réponse ne le remet pas dans FE.
#[test]
fn ecart_de_conversion_sur_emprunt_hors_de_fe() {
    let n1 = soldes(&[("1013", -1_000), ("162", -500), ("5211", 1_500)]);
    let n = soldes(&[
        ("1013", -1_000),
        ("162", -460),
        ("4794", -40),
        ("5211", 1_500),
    ]);
    let mut t = tables();
    for reponses in [vec![], vec![("4794".to_string(), true)]] {
        t.rattacher(reponses.into_iter().collect());
        let f = flux_de(&t, &n, &n1, &[]);
        assert_eq!(
            (montant(&f, "FE"), montant(&f, "ZH"), ecart(&f)),
            (0, 1_500, 0)
        );
        assert!(f.anomalies.is_empty());
    }
}

/// Guide p. 335 : 4751 hors de FD, 4752 hors de FE. Année du reclassement.
#[test]
fn comptes_transitoires_hors_des_variations() {
    let n1 = soldes(&[("1013", -1_000), ("191", -50), ("211", 30), ("5211", 1_020)]);
    let n = soldes(&[
        ("1013", -1_000),
        ("4751", 30),
        ("4752", -50),
        ("5211", 1_020),
    ]);
    let f = flux_de(&tables(), &n, &n1, &[]);
    assert_eq!((montant(&f, "FD"), montant(&f, "FE"), ecart(&f)), (0, 0, 0));
}

/// Réserve sur la reprise en résultat : sans effet par le 791, hors de la CAFG ;
/// par un produit ou une charge de la CAFG, l'écart vaut le montant repris.
#[test]
fn reprise_des_comptes_transitoires() {
    let n1 = soldes(&[
        ("1013", -1_000),
        ("4751", 30),
        ("4752", -50),
        ("5211", 1_020),
    ]);
    let cas: [(&str, i64, &str, i64, i64); 3] = [
        ("4752", -30, "791", -20, 0),
        ("4752", -30, "707", -20, 20),
        ("4751", 20, "6261", 10, -10),
    ];
    for (repris, reste, gestion, m, attendu) in cas {
        let autre = if repris == "4752" {
            ("4751", 30)
        } else {
            ("4752", -50)
        };
        let n = soldes(&[
            ("1013", -1_000),
            (repris, reste),
            autre,
            (gestion, m),
            ("5211", 1_020),
        ]);
        let f = flux_de(&tables(), &n, &n1, &[]);
        assert_eq!(ecart(&f), attendu, "{gestion}");
    }
}

/// Scan p. 382 et 386 : pas de compensation entre soldes débiteurs et créditeurs
/// des clients ni des fournisseurs. DI et BH : avis d'un comptable attendu.
#[test]
fn tiers_au_solde_inverse_sans_compensation() {
    let n = soldes(&[
        ("1013", -1_000),
        ("4011", -300),
        ("4012", 100),
        ("4111", 500),
        ("4112", -200),
        ("5211", 900),
    ]);
    let t = tables();
    let b = t.bilan(&n, Some(&ouverture())).unwrap();
    assert!(b.anomalies.is_empty());
    for (r, m) in [("BI", 500), ("DI", 200), ("DJ", 300), ("BH", 100)] {
        assert_eq!(poste(&b, r), m, "{r}");
    }
    assert_eq!((poste(&b, "BZ"), poste(&b, "DZ")), (1_500, 1_500));
    assert_eq!(b.passif.poste("DI").unwrap().statut, Statut::Deduit);
    assert_eq!(b.actif.poste("BH").unwrap().statut, Statut::Deduit);
    let f = flux_de(&t, &n, &ouverture(), &[]);
    assert_eq!(
        (montant(&f, "FD"), montant(&f, "FE"), ecart(&f)),
        (-600, 500, 0)
    );

    // Sans solde inversé, le choix ne marque pas les postes.
    let b = t.bilan(&ouverture(), None).unwrap();
    assert_eq!(b.passif.poste("DI").unwrap().statut, Statut::Lu);
    assert_eq!(b.actif.poste("BH").unwrap().statut, Statut::Lu);
}

#[test]
fn tiers_qui_changent_de_sens_d_un_exercice_a_l_autre() {
    let n1 = soldes(&[
        ("1013", -1_000),
        ("4013", 80),
        ("4113", -150),
        ("5211", 1_070),
    ]);
    let n = soldes(&[
        ("1013", -1_000),
        ("4013", -60),
        ("4113", 50),
        ("5211", 1_010),
    ]);
    let f = flux_de(&tables(), &n, &n1, &[]);
    assert_eq!(
        (montant(&f, "FD"), montant(&f, "FE"), ecart(&f)),
        (30, -90, 0)
    );
}

/// Note (1), scan p. 1012 : passés en BH ou en DI, les 404 et 414 restent hors de
/// l'exploitation ; leurs flux se saisissent en investissement.
#[test]
fn tiers_d_investissement_au_solde_inverse() {
    let n = soldes(&[("1013", -1_000), ("4041", 70), ("4141", -40), ("5211", 970)]);
    let t = tables();
    let b = t.bilan(&n, None).unwrap();
    assert_eq!((poste(&b, "BH"), poste(&b, "DI")), (70, 40));
    assert_eq!(poste(&b, "BZ"), poste(&b, "DZ"));
    let f = flux_de(&t, &n, &ouverture(), &[("FG", -70), ("FI", 40)]);
    assert_eq!((montant(&f, "FD"), montant(&f, "FE"), ecart(&f)), (0, 0, 0));
}
