//! Lois du jalon J2, sur au moins 10 000 cas chacune.

use chrono::NaiveDate;
use compta_domaine::livres::{Balance, grand_livre, livre_journal, totaux_journal};
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, Erreur, Exercice, Ligne, Montant, NumeroCompte, Registre,
    Sens,
};
use proptest::prelude::*;

const CAS: u32 = 10_000;

fn jour(mois: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, mois, j).unwrap()
}

fn calendrier() -> Calendrier {
    let code = CodeExercice::nouveau("2027").unwrap();
    let exercice = Exercice::nouveau(code, jour(1, 1), jour(12, 31)).unwrap();
    Calendrier::nouveau(vec![exercice]).unwrap()
}

const COMPTES: [&str; 7] = ["101", "4011", "4111", "4431", "521", "571", "701"];

fn compte() -> impl Strategy<Value = NumeroCompte> {
    prop::sample::select(COMPTES.to_vec()).prop_map(|n| NumeroCompte::nouveau(n).unwrap())
}

/// Texte avec accents, symboles français et espaces insécables.
fn texte() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9éèàçœ«»°€ \u{a0}'-]{0,20}".prop_map(|t| format!("Pièce n°{t}"))
}

fn brouillard(lignes: Vec<Ligne>, journal: &str, mois: u32, texte: String) -> Brouillard {
    Brouillard {
        journal: journal.into(),
        date_valeur: Some(jour(mois, 15)),
        reference_piece: texte.clone(),
        libelle: texte,
        origine: "saisie".into(),
        auteur: "Aïcha Démo".into(),
        lignes,
    }
}

/// Équilibré par construction : chaque montant au débit d'un compte et au crédit
/// d'un autre, puis les lignes d'un sens parfois regroupées.
fn equilibre() -> impl Strategy<Value = Brouillard> {
    (
        prop::collection::vec((0..7_usize, 1..7_usize, 1..1_000_000_000_000_i64), 1..6),
        any::<bool>(),
        1..7_usize,
        prop::sample::select(vec!["VT", "AC", "OD"]),
        1..=12_u32,
        texte(),
    )
        .prop_map(|(paires, grouper, contrepartie, journal, mois, texte)| {
            // Le crédit est décalé du débit : toujours deux comptes différents.
            let compte = |i: usize| NumeroCompte::nouveau(COMPTES[i % 7]).unwrap();
            let mut lignes = Vec::new();
            for &(debit, ecart, montant) in &paires {
                lignes.push(Ligne::new(
                    compte(debit),
                    Sens::Debit,
                    Montant::new(montant),
                ));
                if !grouper {
                    let credit = compte(debit + ecart);
                    lignes.push(Ligne::new(credit, Sens::Credit, Montant::new(montant)));
                }
            }
            if grouper {
                let total = paires.iter().map(|p| p.2).sum();
                let autre = compte(paires[0].0 + contrepartie);
                lignes.push(Ligne::new(autre, Sens::Credit, Montant::new(total)));
            }
            brouillard(lignes, journal, mois, texte)
        })
}

/// Lignes quelconques, souvent fausses : petits montants, parfois nuls ou
/// négatifs, ou proches des bornes.
fn quelconque() -> impl Strategy<Value = Brouillard> {
    let montant = prop_oneof![8 => 1..4_i64, 1 => -3..1_i64, 1 => any::<i64>()];
    let ligne = (compte(), any::<bool>(), montant).prop_map(|(c, debit, m)| {
        let sens = if debit { Sens::Debit } else { Sens::Credit };
        Ligne::new(c, sens, Montant::new(m))
    });
    prop::collection::vec(ligne, 0..6).prop_map(|l| brouillard(l, "OD", 1, "Pièce".into()))
}

fn ensemble() -> impl Strategy<Value = Vec<Brouillard>> {
    prop::collection::vec(equilibre(), 1..8)
}

fn valider(brouillards: &[Brouillard]) -> Vec<compta_domaine::EcritureValidee> {
    let c = calendrier();
    let mut registre = Registre::default();
    brouillards
        .iter()
        .map(|b| registre.valider(b.controler(&c).unwrap(), &c).unwrap())
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(CAS))]

    /// Une écriture est acceptée exactement quand un calcul indépendant en i128
    /// la dit juste : donc une écriture acceptée est équilibrée.
    #[test]
    fn une_ecriture_acceptee_est_equilibree(b in quelconque()) {
        let total = |sens| -> i128 {
            b.lignes.iter().filter(|l| l.sens == sens)
                .map(|l| i128::from(l.montant.unites())).sum()
        };
        let juste = b.lignes.len() >= 2
            && b.lignes.iter().any(|l| l.compte != b.lignes[0].compte)
            && b.lignes.iter().all(|l| l.montant.unites() > 0)
            && total(Sens::Debit) == total(Sens::Credit)
            && b.lignes.iter().any(|a| {
                let net: i128 = b.lignes.iter().filter(|l| l.compte == a.compte)
                    .map(|l| match l.sens {
                        Sens::Debit => i128::from(l.montant.unites()),
                        Sens::Credit => -i128::from(l.montant.unites()),
                    })
                    .sum();
                net != 0
            })
            && total(Sens::Debit) <= i128::from(i64::MAX);
        prop_assert_eq!(b.controler(&calendrier()).is_ok(), juste);
    }

    #[test]
    fn la_balance_est_equilibree_et_les_soldes_nuls(b in ensemble()) {
        let ecritures = valider(&b);
        let balance = Balance::de(&ecritures).unwrap();
        let totaux = balance.totaux().unwrap();
        prop_assert_eq!(totaux.debit, totaux.credit);
        prop_assert_eq!(balance.somme_des_soldes().unwrap(), Montant::ZERO);
    }

    #[test]
    fn la_correction_en_negatif_ne_change_rien(
        b in ensemble(), corrigee in equilibre()
    ) {
        let c = calendrier();
        let mut registre = Registre::default();
        let mut ecritures = Vec::new();
        for b in &b {
            ecritures.push(registre.valider(b.controler(&c).unwrap(), &c).unwrap());
        }
        let avant = Balance::de(&ecritures).unwrap();
        let fausse = registre.valider(corrigee.controler(&c).unwrap(), &c).unwrap();
        let negatif = fausse
            .correction(&c, jour(12, 31), "COR-1", "Annulation « œuvre »", "saisie", "Démo")
            .unwrap();
        let negatif = registre.valider(negatif, &c).unwrap();
        let miroir = negatif.lignes().iter().zip(fausse.lignes()).all(|(n, f)| {
            n.compte == f.compte && n.sens == f.sens
                && n.montant.unites() == -f.montant.unites()
                && n.corrige == Some(fausse.reference())
        });
        prop_assert!(miroir);
        ecritures.push(fausse);
        ecritures.push(negatif);
        let apres = Balance::de(&ecritures).unwrap();
        // Les cumuls reviennent, pas seulement les soldes.
        for numero in apres.0.keys().chain(avant.0.keys()) {
            prop_assert_eq!(apres.compte(numero), avant.compte(numero));
        }
    }

    #[test]
    fn le_grand_livre_egale_le_journal(b in ensemble()) {
        let ecritures = valider(&b);
        let journal = totaux_journal(livre_journal(&ecritures)).unwrap();
        let livre = grand_livre(&ecritures).unwrap();
        let debit = Montant::somme(livre.values().map(|c| c.cumuls.debit)).unwrap();
        let credit = Montant::somme(livre.values().map(|c| c.cumuls.credit)).unwrap();
        prop_assert_eq!((debit, credit), (journal.debit, journal.credit));
        let mouvements: usize = livre.values().map(|c| c.mouvements.len()).sum();
        let lignes: usize = ecritures.iter().map(|e| e.lignes().len()).sum();
        prop_assert_eq!(mouvements, lignes);
    }
}

#[test]
fn un_total_trop_grand_est_une_erreur() {
    let ligne = |sens, m| {
        let compte = match sens {
            Sens::Debit => "571",
            Sens::Credit => "701",
        };
        Ligne::new(
            NumeroCompte::nouveau(compte).unwrap(),
            sens,
            Montant::new(m),
        )
    };
    let b = brouillard(
        vec![
            ligne(Sens::Debit, i64::MAX),
            ligne(Sens::Debit, 1),
            ligne(Sens::Credit, i64::MAX),
            ligne(Sens::Credit, 1),
        ],
        "OD",
        1,
        "Pièce".into(),
    );
    assert_eq!(b.controler(&calendrier()), Err(Erreur::Depassement));
}
