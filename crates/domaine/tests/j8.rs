use chrono::NaiveDate;
use compta_domaine::balance_agee::{LigneAgee, balance_agee};
use compta_domaine::lettrage::{IdLigne, LigneTiers, proposer};
use compta_domaine::{Montant, NumeroCompte};

fn jour(m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, j).unwrap()
}

fn ligne(rang: u64, mois: u32, reference: &str, solde: i64) -> LigneTiers {
    LigneTiers {
        id: IdLigne { rang, ordre: 0 },
        date_enregistrement: jour(mois, 1),
        date_valeur: jour(mois, 1),
        reference: reference.into(),
        libelle: "Sœur Élisabeth n°7".into(),
        solde: Montant::new(solde),
    }
}

#[test]
fn propositions_par_reference_puis_montant_unique() {
    let ids = |r: &[u64]| {
        r.iter()
            .map(|&rang| IdLigne { rang, ordre: 0 })
            .collect::<Vec<_>>()
    };
    let p = proposer(&[
        ligne(1, 1, "F-1", 100),
        ligne(2, 2, "F-1", -60),
        ligne(3, 2, "F-1", -40),
        ligne(4, 1, "F-2", 70),
        ligne(5, 2, "R-9", -70),
        ligne(6, 1, "F-3", 50),
        ligne(7, 1, "F-4", 50),
        ligne(8, 2, "R-10", -50),
        // Une correction (montant négatif au débit) solde sa ligne.
        ligne(9, 3, "C-1", 33),
        ligne(10, 3, "C-1", -33),
    ])
    .unwrap();
    assert_eq!(p.groupes, [ids(&[1, 2, 3]), ids(&[4, 5]), ids(&[9, 10])]);
    assert_eq!(p.ambigues, [ids(&[6, 7, 8])]);
}

#[test]
fn balance_agee_a_une_date_passee() {
    let compte = NumeroCompte::nouveau("4111").unwrap();
    let agee = |l: LigneTiers, lettrage| LigneAgee {
        compte: compte.clone(),
        ligne: l,
        lettrage,
    };
    let lignes = [
        agee(ligne(1, 1, "F-1", 100), Some(1)),
        agee(ligne(2, 5, "F-1", -100), Some(1)),
        agee(ligne(3, 3, "F-2", 70), None),
    ];
    let montants = |arrete| {
        let b = balance_agee(&lignes, arrete, &[30, 60]).unwrap();
        (
            b[0].tranches.iter().map(|m| m.unites()).collect::<Vec<_>>(),
            b[0].total.unites(),
        )
    };
    // Au 31 mars, le règlement de mai n'a pas encore soldé la facture.
    assert_eq!(montants(jour(3, 31)), (vec![70, 0, 100], 170));
    assert_eq!(montants(jour(5, 31)), (vec![0, 0, 70], 70));
}
