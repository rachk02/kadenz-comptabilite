//! Choix du logiciel et réponses du dossier. Données fictives : Voltania Génie
//! Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{Exercices, Raison, Saisies, Soldes, Tables};

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

fn net(etat: &compta_etats::Etat, reference: &str) -> i64 {
    etat.poste(reference).unwrap().montant.unites()
}

#[test]
fn les_comptes_sans_poste_vont_en_al_et_cj_hors_de_la_table_officielle() {
    let s = soldes(&[("2394", 300), ("1301", -400), ("5211", 100)]);
    let officiel = Tables::officielles().unwrap().bilan(&s, None).unwrap();
    assert_eq!(officiel.anomalies.len(), 2);

    let tables = Tables::avec_choix().unwrap();
    let choisi = tables.bilan(&s, None).unwrap();
    assert!(choisi.anomalies.is_empty());
    assert_eq!(
        (net(&choisi.actif, "AL"), net(&choisi.passif, "CJ")),
        (300, 400)
    );
    assert_eq!(
        tables.places_par_choix(["1301", "2394", "5211"].into_iter()),
        [("1301", "CJ"), ("2394", "AL")]
    );
}

#[test]
fn une_repartition_ne_vaut_que_si_sa_somme_est_le_solde() {
    let s = soldes(&[("2818", -100), ("5211", 100)]);
    let mut tables = Tables::avec_choix().unwrap();
    let postes: Vec<String> = tables
        .postes_partages("2818")
        .into_iter()
        .map(str::to_string)
        .collect();
    assert_eq!(postes, ["AE", "AH"]);

    let repartition = |ae: i64, ah: i64| {
        let parts = [("AE", ae), ("AH", ah)]
            .map(|(r, m)| (r.to_string(), Montant::new(m)))
            .into();
        [("2818".to_string(), parts)].into()
    };
    tables.repartir(0, repartition(60, 30));
    let faux = tables.bilan(&s, None).unwrap();
    assert_eq!(faux.anomalies[0].raison, Raison::NonReparti);

    tables.repartir(0, repartition(60, 40));
    let juste = tables.bilan(&s, None).unwrap();
    assert!(juste.anomalies.is_empty());
    let deductions = |r: &str| juste.actif.poste(r).unwrap().deductions.unites();
    assert_eq!((deductions("AE"), deductions("AH")), (60, 40));
    assert_eq!(deductions("AD"), 100);
}

#[test]
fn la_reponse_du_dossier_fait_entrer_ou_sortir_le_compte_des_variations() {
    let avant = soldes(&[("1013", -1_000), ("5211", 1_000)]);
    let apres = soldes(&[("1013", -1_000), ("4582", 200), ("5211", 800)]);
    let fd = |reponse: Option<bool>| {
        let mut tables = Tables::avec_choix().unwrap();
        tables.rattacher(
            reponse
                .map(|r| ("4582".to_string(), r))
                .into_iter()
                .collect(),
        );
        let flux = tables
            .flux(
                Exercices {
                    soldes: &apres,
                    precedents: Some(&avant),
                    saisies: &Saisies::new(),
                },
                None,
            )
            .unwrap();
        let demande = flux.anomalies.iter().any(|a| a.raison == Raison::ATrancher);
        let montant = flux.ligne("FD").unwrap().montant.unwrap().unites();
        (montant, demande)
    };
    assert_eq!(fd(None), (0, true));
    assert_eq!(fd(Some(false)), (0, false));
    assert_eq!(fd(Some(true)), (-200, false));
}

#[test]
fn un_amortissement_detaille_suit_son_immobilisation() {
    let s = soldes(&[("28181", -100), ("2818", -50), ("5211", 150)]);
    let tables = Tables::avec_choix().unwrap();
    assert_eq!(tables.poste_propose("28181"), Some("AE"));
    assert_eq!(
        tables.places_par_choix(["28181"].into_iter()),
        [("28181", "AE")]
    );
    assert_eq!(tables.postes_partages("2818"), ["AE", "AH"]);
    let bilan = tables.bilan(&s, None).unwrap();
    assert_eq!(bilan.actif.poste("AE").unwrap().deductions.unites(), 100);
    assert_eq!(bilan.anomalies.len(), 1);
}
