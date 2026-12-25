//! Montants fictifs et arbitraires : aucun taux n'est supposé par le logiciel.

use compta_domaine::Sens::{Credit, Debit};

use super::*;
use crate::cloture::essais::{Essai, le};

fn essai(nom: &str) -> Essai {
    let mut e = Essai::temporaire(nom);
    e.passer(
        "OD",
        le(2025, 1, 10),
        &[
            ("411", Debit, 1_180),
            ("701", Credit, 1_000),
            ("443", Credit, 180),
        ],
    );
    e.passer(
        "OD",
        le(2025, 2, 10),
        &[
            ("601", Debit, 500),
            ("445", Debit, 90),
            ("521", Credit, 590),
        ],
    );
    // Ressemble à une liquidation tant que son journal n'est pas désigné.
    e.passer(
        "OD",
        le(2025, 3, 10),
        &[
            ("443", Debit, 180),
            ("445", Credit, 90),
            ("444", Credit, 90),
        ],
    );
    e
}

fn vue(e: &Essai, periode: i32) -> (Lu, Vue) {
    let lu = lire(&e.d, &e.u, -1, periode).unwrap().unwrap();
    let vue = presenter(&lu).unwrap();
    (lu, vue)
}

fn rangee<'a>(vue: &'a Vue, titre: &str) -> &'a Rangee {
    vue.rangees.iter().find(|r| r.titre == titre).unwrap()
}

#[test]
fn chaque_montant_est_la_somme_de_son_detail() {
    let e = essai("tva detail");
    let (lu, vue) = vue(&e, 0);
    let mut ouverts = 0;
    for r in &vue.rangees {
        for (cellule, id) in r.cellules.iter().zip(r.ids) {
            let Ok(id) = usize::try_from(id) else {
                continue;
            };
            let chiffre = &vue.chiffres[id].1;
            let somme: i128 = chiffre
                .lignes
                .iter()
                .map(|l| chiffre.orientation.valeur(l))
                .sum();
            assert_eq!(somme, i128::from(chiffre.montant.unites()));
            if cellule != "Voir" {
                assert_eq!(cellule, &montant(chiffre.montant));
                assert!(!detail(&lu, chiffre).is_empty());
                ouverts += 1;
            }
        }
    }
    assert!(ouverts >= 8, "{ouverts}");
    let ligne = &detail(&lu, &vue.chiffres[0].1)[0];
    assert_eq!(ligne[0], "10/01/2025");
    assert_eq!(ligne[4], "Câblage d'essai, pièce n° 1");
}

#[test]
fn une_case_sans_ecriture_reste_vide() {
    let e = essai("tva vide");
    let (_, vue) = vue(&e, 1);
    let janvier = rangee(&vue, "janvier 2025");
    assert_eq!(janvier.cellules[0], "180");
    assert_eq!(janvier.cellules[1], "");
    assert_eq!(janvier.ids[1], -1);
}

#[test]
fn le_journal_de_liquidation_est_mis_a_part() {
    let mut e = essai("tva liquidation");
    let (_, avant) = vue(&e, 0);
    assert!(
        avant
            .rangees
            .iter()
            .any(|r| r.titre == "Écritures qui ressemblent à une liquidation")
    );
    assert_eq!(rangee(&avant, "Exercice entier").cellules[2], "0");

    basculer_journal(&mut e.d, &e.u, "OD").unwrap();
    let (lu, apres) = vue(&e, 0);
    assert_eq!(lu.liquidation.len(), 1);
    // Tout le journal désigné passe en liquidation : plus de mouvement.
    assert_eq!(rangee(&apres, "Exercice entier").cellules[0], "");
    let compte = apres
        .rangees
        .iter()
        .find(|r| r.titre.starts_with("443"))
        .unwrap();
    assert_eq!(compte.cellules, ["", "", "0", "0"]);
    basculer_journal(&mut e.d, &e.u, "OD").unwrap();
    assert!(e.d.journaux_de_liquidation_tva().unwrap().is_empty());
}

#[test]
fn un_taux_regle_nomme_ses_montants() {
    let mut e = essai("tva taux");
    let collectee = e.compte("443");
    assert!(ajouter_taux(&mut e.d, &e.u, "Essai", "abc", collectee.as_str()).is_err());
    assert!(ajouter_taux(&mut e.d, &e.u, "Essai", "10", "").is_err());
    assert!(ajouter_taux(&mut e.d, &e.u, "Essai", "10", "701").is_err());
    ajouter_taux(&mut e.d, &e.u, "Taux d'essai", "7,5", collectee.as_str()).unwrap();
    let (lu, vue) = vue(&e, 1);
    let cellules = &rangee(&vue, "Taux d'essai (7,5 %)").cellules;
    assert_eq!((cellules[0].as_str(), cellules[2].as_str()), ("180", "180"));
    retirer_taux(&mut e.d, &e.u, &lu.taux[0]).unwrap();
    assert!(e.d.taux_tva().unwrap().is_empty());
    assert_eq!(centiemes("18 %"), Some(1_800));
    assert_eq!(centiemes("101"), None);
}
