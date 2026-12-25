//! Seconde relecture des notes, données fictives Voltania Génie Électrique SARL.
use std::collections::BTreeMap;

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{Bilan, Soldes, Tables};

use super::notes::{NoteEnTableaux, composer};

fn bilan(n: &[(&str, i64)], p: &[(&str, i64)]) -> Bilan {
    let s = |l: &[(&str, i64)]| -> Soldes {
        l.iter()
            .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
            .collect()
    };
    Tables::avec_choix()
        .unwrap()
        .bilan(&s(n), Some(&s(p)))
        .unwrap()
}

fn saisies(l: &[(&str, &str)]) -> BTreeMap<String, String> {
    l.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn imprimer(n: &NoteEnTableaux) {
    for t in &n.tableaux {
        println!("colonnes {:?}", t.colonnes);
        for l in &t.lignes {
            let c: Vec<_> = l
                .cases
                .iter()
                .map(|c| (c.texte.as_str(), c.editable))
                .collect();
            println!("  {} {:?}", l.libelle, c);
        }
    }
    println!("avertissements {:?}", n.avertissements);
}

#[test]
fn la_liste_des_filiales_permet_de_saisir_la_denomination() {
    let b = bilan(&[("26", 100), ("5211", -100)], &[]);
    let n = composer("4", &b, true, false, &BTreeMap::new()).unwrap();
    let t = &n.tableaux[1];
    println!("{:?} lignes {}", t.colonnes, t.lignes.len());
    println!("libellé fixe : {}", t.lignes[0].libelle);
    assert_eq!(
        t.lignes[0].cases.len(),
        t.colonnes.len(),
        "une colonne du modèle n'a pas de case"
    );
}

#[test]
fn une_case_illisible_est_dite() {
    let b = bilan(
        &[("311", 150), ("5211", -150)],
        &[("311", 100), ("5211", -100)],
    );
    let n = composer(
        "4",
        &b,
        true,
        true,
        &saisies(&[("1.3", "12,5"), ("2.3", "1 000 F")]),
    )
    .unwrap();
    imprimer(&n);
    assert!(
        !n.avertissements.is_empty(),
        "12,5 et 1 000 F gardés sans un mot"
    );
}

#[test]
fn les_echeances_qui_ne_font_pas_l_annee_n_sont_dites() {
    // Saisi quand le client devait 500 ; il doit maintenant 900.
    let b = bilan(
        &[("4111", 900), ("5211", -900)],
        &[("4111", 500), ("5211", -500)],
    );
    let n = composer(
        "7",
        &b,
        true,
        true,
        &saisies(&[("1.3", "500"), ("1.4", "0"), ("1.5", "0")]),
    )
    .unwrap();
    imprimer(&n);
    assert!(
        !n.avertissements.is_empty(),
        "échéances 500 pour 900, sans un mot"
    );
}

#[test]
fn l_egalite_d_egale_a_plus_b_moins_c_est_controlee() {
    let b = bilan(
        &[("2441", 900), ("2844", -300), ("5211", -600)],
        &[("2441", 900), ("2844", -100), ("5211", -800)],
    );
    // Dotation tapée 50 : 100 + 50 - 0 ne fait pas 300.
    let n = composer(
        "3C",
        &b,
        true,
        true,
        &saisies(&[("11.1", "50"), ("11.2", "0")]),
    )
    .unwrap();
    imprimer(&n);
    assert!(
        !n.avertissements.is_empty(),
        "D différent de A + B - C sans un mot"
    );
}

#[test]
fn un_compte_sans_ligne_ne_vide_pas_les_totaux_sans_rapport() {
    let b = bilan(
        &[("4111", 500), ("4131", 100), ("4191", -70), ("5211", -530)],
        &[],
    );
    let n = composer("7", &b, true, false, &BTreeMap::new()).unwrap();
    imprimer(&n);
    let l = n.tableaux[0]
        .lignes
        .iter()
        .find(|l| l.libelle == "TOTAL CLIENTS CREDITEURS")
        .unwrap();
    assert!(
        l.cases[0].texte == "70" || l.cases[0].editable,
        "total vide et non saisissable"
    );
}
