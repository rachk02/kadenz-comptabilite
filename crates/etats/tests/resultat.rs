//! Compte de résultat. Données fictives : Voltania Génie Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{Raison, Soldes, Statut, Tables};
use compta_plan::plan_officiel;

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

fn voltania() -> Soldes {
    soldes(&[
        ("7011", -1_000),
        ("6011", 400),
        ("6031", -50),
        ("706", -500),
        ("73", -30),
        ("72", -20),
        ("718", -10),
        ("661", 300),
        ("671", 40),
        ("891", 90),
    ])
}

fn montant(etat: &compta_etats::Etat, reference: &str) -> i64 {
    etat.poste(reference).unwrap().montant.unites()
}

#[test]
fn les_soldes_intermediaires_et_la_colonne_precedente() {
    let tables = Tables::officielles().unwrap();
    let etat = tables
        .compte_de_resultat(&voltania(), Some(&soldes(&[("701", -800)])))
        .unwrap();
    for (reference, attendu) in [("XA", 650), ("XB", 1_500), ("XC", 1_210), ("XD", 910)] {
        assert_eq!(montant(&etat, reference), attendu, "{reference}");
    }
    assert_eq!(montant(&etat, "XI"), 780);
    assert_eq!(etat.poste("XI").unwrap().precedent, Some(Montant::new(800)));
    assert_eq!(etat.statut(), Statut::Lu);
    assert!(etat.anomalies.is_empty());
    // Chaque poste sait quels comptes le composent, totaux compris.
    let marge: Vec<_> = etat.poste("XA").unwrap().composants.iter().collect();
    let numeros: Vec<_> = marge.iter().map(|c| c.compte.as_str()).collect();
    assert_eq!(numeros, ["6011", "6031", "701", "7011"]);
}

/// REPONSES.md, signes TE, TF, TG : le signe imprimé ne change pas le résultat.
#[test]
fn le_signe_imprime_de_te_tf_tg_est_sans_effet() {
    let tables = Tables::officielles().unwrap();
    let etat = tables.compte_de_resultat(&voltania(), None).unwrap();
    assert_eq!(
        ["TE", "TF", "TG"].map(|r| etat.poste(r).unwrap().modele.signe.clone()),
        ["-/+", "+", "+"]
    );
    assert_eq!(["TE", "TF", "TG"].map(|r| montant(&etat, r)), [30, 20, 10]);
    // Déstockage : un 73 débiteur diminue la valeur ajoutée et le résultat.
    let mut destockage = voltania();
    destockage.insert(NumeroCompte::nouveau("73").unwrap(), Montant::new(30));
    let autre = tables.compte_de_resultat(&destockage, None).unwrap();
    assert_eq!(montant(&autre, "XC"), montant(&etat, "XC") - 60);
    assert_eq!(montant(&autre, "XI"), montant(&etat, "XI") - 60);
}

#[test]
fn un_compte_sans_poste_est_signale() {
    let tables = Tables::officielles().unwrap();
    let etat = tables
        .compte_de_resultat(&soldes(&[("6099", 5), ("901", 7), ("521", 3)]), None)
        .unwrap();
    let signales: Vec<_> = etat
        .anomalies
        .iter()
        .map(|a| (a.compte.as_str(), a.raison))
        .collect();
    assert_eq!(signales, [("6099", Raison::SansPoste)]);
}

/// Les comptes de détail des classes 6 à 8 sans poste dans le tableau p. 1072.
#[test]
fn chaque_compte_de_gestion_du_plan_a_un_poste_ou_est_signale() {
    let tables = Tables::officielles().unwrap();
    let plan = plan_officiel().unwrap();
    let mut trous = Vec::new();
    for c in &plan {
        let gestion = c.compte.starts_with(['6', '7', '8']);
        let detail = !plan.iter().any(|f| f.parent.as_ref() == Some(&c.compte));
        if gestion && detail {
            let etat = tables
                .compte_de_resultat(&soldes(&[(&c.compte, 1)]), None)
                .unwrap();
            if !etat.anomalies.is_empty() {
                trous.push(c.compte.clone());
            } else {
                assert_eq!(montant(&etat, "XI"), -1, "{}", c.compte);
            }
        }
    }
    println!("comptes sans poste : {trous:?}");
    assert_eq!(trous, Vec::<String>::new());
}
