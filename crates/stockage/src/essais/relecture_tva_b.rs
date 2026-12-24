//! Seconde relecture contradictoire : liquidation de TVA et tableau de bord.
//! Ces essais échouent tant que les défauts ne sont pas corrigés.

use compta_domaine::tva::TauxTva;

use super::*;

fn le(m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, j).unwrap()
}

fn preparer() -> Essai {
    let mut e = Essai::neuf();
    for (code, libelle) in [("OD", "Opérations diverses"), ("AN", "À-nouveaux")] {
        e.dossier
            .enregistrer_journal(&e.admin, &journal(code), libelle)
            .unwrap();
    }
    e
}

fn c(e: &Essai, prefixe: &str) -> NumeroCompte {
    detail(&e.dossier, &e.admin, prefixe)
}

fn passer(e: &mut Essai, date: NaiveDate, lignes: &[(&str, Sens, i64)]) {
    passer_dans(e, "OD", date, lignes);
}

/// Passe une écriture dans un journal désigné comme journal de liquidation.
fn liquider(e: &mut Essai, date: NaiveDate, lignes: &[(&str, Sens, i64)]) {
    e.dossier
        .enregistrer_journal(&e.admin, &journal("LQ"), "Liquidation de TVA")
        .unwrap();
    e.dossier
        .regler_journaux_de_liquidation_tva(&e.admin, &[journal("LQ")])
        .unwrap();
    passer_dans(e, "LQ", date, lignes);
}

fn passer_dans(e: &mut Essai, code: &str, date: NaiveDate, lignes: &[(&str, Sens, i64)]) {
    let mut saisie = e.saisie("P-é€", 1);
    saisie.journal = code.into();
    saisie.date_valeur = Some(date);
    saisie.lignes = lignes
        .iter()
        .map(|(p, s, m)| Ligne::new(c(e, p), *s, Montant::new(*m)))
        .collect();
    e.dossier
        .valider(&e.admin, &[saisie], &Suivi::default())
        .unwrap();
}

/// Vente (TVA 180) et achat (TVA 72) en janvier.
fn vente_et_achat(e: &mut Essai) {
    use Sens::{Credit, Debit};
    passer(
        e,
        le(1, 5),
        &[
            ("411", Debit, 1_180),
            ("701", Credit, 1_000),
            ("4431", Credit, 180),
        ],
    );
    passer(
        e,
        le(1, 6),
        &[
            ("601", Debit, 400),
            ("4452", Debit, 72),
            ("401", Credit, 472),
        ],
    );
}

fn tva(e: &Essai) -> compta_domaine::tva::EtatTva {
    e.dossier
        .etat_tva(
            &e.admin,
            &CodeExercice::nouveau("2027").unwrap(),
            Some(le(1, 1)),
            Some(le(1, 31)),
            &[journal("AN")],
        )
        .unwrap()
        .etat
}

fn totaux(e: &Essai) -> (i64, i64) {
    let t = tva(e);
    (t.collectee.unites(), t.deductible.unites())
}

#[test]
fn liquidation_avec_ecart_d_arrondi() {
    let mut e = preparer();
    vente_et_achat(&mut e);
    use Sens::{Credit, Debit};
    liquider(
        &mut e,
        le(1, 31),
        &[
            ("4431", Debit, 180),
            ("4452", Credit, 72),
            ("4441", Credit, 100),
            ("758", Credit, 8),
        ],
    );
    assert_eq!(totaux(&e), (180, 72));
}

#[test]
fn liquidation_payee_dans_la_meme_ecriture() {
    let mut e = preparer();
    vente_et_achat(&mut e);
    use Sens::{Credit, Debit};
    liquider(
        &mut e,
        le(1, 31),
        &[
            ("4431", Debit, 180),
            ("4452", Credit, 72),
            ("521", Credit, 108),
        ],
    );
    assert_eq!(totaux(&e), (180, 72));
}

#[test]
fn autoliquidation_n_est_pas_une_liquidation() {
    let mut e = preparer();
    vente_et_achat(&mut e);
    use Sens::{Credit, Debit};
    passer(
        &mut e,
        le(1, 20),
        &[("4452", Debit, 90), ("4431", Credit, 90)],
    );
    assert_eq!(totaux(&e), (270, 162));
}

#[test]
fn reclassement_entre_comptes_443_suit_dans_les_taux() {
    let mut e = preparer();
    vente_et_achat(&mut e);
    let taux = |libelle: &str, prefixe: &str| TauxTva {
        libelle: libelle.into(),
        centiemes: 0,
        comptes: vec![c(&e, prefixe)],
    };
    let regles = [taux("Taux A", "4431"), taux("Taux B", "4432")];
    e.dossier.regler_taux_tva(&e.admin, &regles).unwrap();
    use Sens::{Credit, Debit};
    passer(
        &mut e,
        le(1, 20),
        &[("4431", Debit, 180), ("4432", Credit, 180)],
    );
    let par_taux: Vec<_> = tva(&e)
        .taux
        .iter()
        .filter_map(|t| Some((t.taux.as_ref()?.libelle.clone(), t.montant.montant.unites())))
        .filter(|(_, m)| *m != 0)
        .collect();
    assert_eq!(par_taux, [("Taux B".to_string(), 180)]);
}

fn indicateurs(e: &Essai) -> compta_domaine::tableau_de_bord::Indicateurs {
    e.dossier
        .tableau_de_bord(
            &e.admin,
            &CodeExercice::nouveau("2027").unwrap(),
            None,
            None,
            &[journal("AN")],
            le(1, 31),
        )
        .unwrap()
        .indicateurs
}

#[test]
fn creances_nettes_des_depreciations_comme_au_bilan() {
    let mut e = preparer();
    use Sens::{Credit, Debit};
    passer(
        &mut e,
        le(1, 5),
        &[("416", Debit, 1_000), ("701", Credit, 1_000)],
    );
    passer(
        &mut e,
        le(1, 31),
        &[("659", Debit, 600), ("491", Credit, 600)],
    );
    // Poste BI du bilan : 41 (sauf 419) moins 491.
    assert_eq!(indicateurs(&e).creances.montant.unites(), 400);
}

#[test]
fn charge_d_une_ecriture_qui_touche_aussi_le_13() {
    let mut e = preparer();
    use Sens::{Credit, Debit};
    passer(
        &mut e,
        le(1, 5),
        &[
            ("601", Debit, 500),
            ("13", Debit, 100),
            ("521", Credit, 600),
        ],
    );
    assert_eq!(indicateurs(&e).resultat.montant.unites(), -500);
}
