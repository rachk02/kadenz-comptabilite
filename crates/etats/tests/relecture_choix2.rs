//! Seconde relecture, données fictives Voltania Génie Électrique SARL.
use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{Raison, Soldes, Tables};

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

#[test]
fn une_repartition_avec_une_part_negative_est_refusee() {
    let s = soldes(&[("2181", 1_000), ("2818", -100), ("5211", -900)]);
    let mut t = Tables::avec_choix().unwrap();
    let parts = [("AE", 600), ("AH", -500)]
        .map(|(r, m)| (r.to_string(), Montant::new(m)))
        .into();
    t.repartir(0, [("2818".to_string(), parts)].into());
    let b = t.bilan(&s, None).unwrap();
    for r in ["AE", "AH"] {
        let p = b.actif.poste(r).unwrap();
        println!(
            "{r} brut {} amort {} net {}",
            p.brut.unites(),
            p.deductions.unites(),
            p.montant.unites()
        );
    }
    assert!(
        b.anomalies.iter().any(|a| a.raison == Raison::NonReparti),
        "acceptée sans rien dire"
    );
}

#[test]
fn un_sous_compte_numerote_a_la_suite_est_demande_ou_annonce() {
    // 28181 et 28182 : deux sous-comptes créés à la suite par le dossier.
    let s = soldes(&[
        ("2181", 500),
        ("28181", -100),
        ("28182", -200),
        ("5211", -200),
    ]);
    let t = Tables::avec_choix().unwrap();
    let b = t.bilan(&s, None).unwrap();
    for r in ["AE", "AH"] {
        println!(
            "{r} amort {}",
            b.actif.poste(r).unwrap().deductions.unites()
        );
    }
    println!("anomalies {}", b.anomalies.len());
    let annonces = t.places_par_choix(["28181", "28182"].into_iter());
    assert!(
        !b.anomalies.is_empty() || annonces.len() == 2,
        "placés en silence : {annonces:?}"
    );
}

#[test]
fn une_repartition_n_moins_1_perimee_ne_cache_pas_le_montant() {
    let n = soldes(&[("2181", 1_000), ("2818", -200), ("5211", -800)]);
    let p = soldes(&[("2181", 1_000), ("2818", -100), ("5211", -900)]);
    let mut t = Tables::avec_choix().unwrap();
    let parts = |a: i64| -> compta_etats::Repartition {
        let m = [("AE".to_string(), Montant::new(a))].into();
        [("2818".to_string(), m)].into()
    };
    t.repartir(0, parts(200));
    // Saisie pour N-1 devenue fausse : 90 pour un solde de 100.
    t.repartir(1, parts(90));
    let b = t.bilan(&n, Some(&p)).unwrap();
    for a in &b.anomalies {
        println!(
            "anomalie {} solde {} precedent {} {:?}",
            a.compte.as_str(),
            a.solde.unites(),
            a.solde_precedent.unites(),
            a.raison
        );
    }
    assert!(
        b.anomalies.iter().any(|a| a.solde_precedent.unites() != 0),
        "N-1 non réparti mais non montré"
    );
}

#[test]
fn hors_exploitation_dit_la_cause_de_l_ecart() {
    let avant = soldes(&[("1013", -1_000), ("5211", 1_000)]);
    let apres = soldes(&[("1013", -1_000), ("4582", 200), ("5211", 800)]);
    let mut t = Tables::avec_choix().unwrap();
    t.rattacher([("4582".to_string(), false)].into());
    let vides: compta_etats::Saisies = compta_etats::A_SAISIR
        .iter()
        .map(|r| (r.to_string(), Montant::ZERO))
        .collect();
    let f = t
        .flux(
            compta_etats::Exercices {
                soldes: &apres,
                precedents: Some(&avant),
                saisies: &vides,
            },
            None,
        )
        .unwrap();
    println!("controle {:?}", f.controle);
    for r in ["FD", "ZG", "ZH"] {
        println!("{r} {:?}", f.ligne(r).map(|l| l.montant));
    }
    println!("anomalies {} ecart {:?}", f.anomalies.len(), f.ecart);
}
