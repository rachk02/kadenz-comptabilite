//! Relecture contradictoire de la TVA et du tableau de bord.

use super::*;

fn le(m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, j).unwrap()
}

fn preparer() -> Essai {
    let mut e = Essai::neuf();
    for (code, libelle) in [("AN", "À-nouveaux"), ("OD", "Opérations diverses")] {
        e.dossier
            .enregistrer_journal(&e.admin, &journal(code), libelle)
            .unwrap();
    }
    e
}

fn c(e: &Essai, prefixe: &str) -> NumeroCompte {
    detail(&e.dossier, &e.admin, prefixe)
}

fn passer(
    e: &mut Essai,
    code: &str,
    date: NaiveDate,
    lignes: &[(&NumeroCompte, Sens, i64)],
) -> EcritureValidee {
    let mut saisie = e.saisie("P-é€", 1);
    saisie.journal = code.into();
    saisie.date_valeur = Some(date);
    saisie.lignes = lignes
        .iter()
        .map(|(c, s, m)| Ligne::new((*c).clone(), *s, Montant::new(*m)))
        .collect();
    e.dossier
        .valider(&e.admin, &[saisie], &Suivi::default())
        .unwrap()
        .remove(0)
}

/// Désigne le journal « LQ » comme journal de liquidation.
fn marquer_liquidation(e: &mut Essai) {
    e.dossier
        .enregistrer_journal(&e.admin, &journal("LQ"), "Liquidation de TVA")
        .unwrap();
    e.dossier
        .regler_journaux_de_liquidation_tva(&e.admin, &[journal("LQ")])
        .unwrap();
}

fn totaux(e: &Essai) -> (i64, i64) {
    let t = e
        .dossier
        .etat_tva(
            &e.admin,
            &CodeExercice::nouveau("2027").unwrap(),
            Some(le(1, 1)),
            Some(le(1, 31)),
            &[journal("AN")],
        )
        .unwrap()
        .etat;
    (t.collectee.unites(), t.deductible.unites())
}

/// Une vente (TVA 180) et un achat (TVA `deductible`) en janvier.
fn vente_et_achat(e: &mut Essai, deductible: i64) -> (NumeroCompte, NumeroCompte) {
    let (col, ded) = (c(e, "4431"), c(e, "4452"));
    let (achat, fournisseur) = (c(e, "601"), c(e, "401"));
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(
        e,
        "VT",
        le(1, 5),
        &[
            (&client, Sens::Debit, 1_180),
            (&vente, Sens::Credit, 1_000),
            (&col, Sens::Credit, 180),
        ],
    );
    passer(
        e,
        "OD",
        le(1, 6),
        &[
            (&achat, Sens::Debit, 1_000),
            (&ded, Sens::Debit, deductible),
            (&fournisseur, Sens::Credit, 1_000 + deductible),
        ],
    );
    (col, ded)
}

#[test]
fn liquidation_sans_solde_a_payer() {
    let mut e = preparer();
    let (col, ded) = vente_et_achat(&mut e, 180);
    marquer_liquidation(&mut e);
    passer(
        &mut e,
        "LQ",
        le(1, 31),
        &[(&col, Sens::Debit, 180), (&ded, Sens::Credit, 180)],
    );
    assert_eq!(totaux(&e), (180, 180));
}

#[test]
fn liquidation_en_deux_ecritures() {
    let mut e = preparer();
    let (col, ded) = vente_et_achat(&mut e, 72);
    let due = c(&e, "4441");
    marquer_liquidation(&mut e);
    passer(
        &mut e,
        "LQ",
        le(1, 31),
        &[(&col, Sens::Debit, 72), (&ded, Sens::Credit, 72)],
    );
    passer(
        &mut e,
        "LQ",
        le(1, 31),
        &[(&col, Sens::Debit, 108), (&due, Sens::Credit, 108)],
    );
    assert_eq!(totaux(&e), (180, 72));
}

#[test]
fn reglement_de_tva_et_frais_bancaires_dans_la_meme_ecriture() {
    let mut e = preparer();
    let (due, frais, ded) = (c(&e, "4441"), c(&e, "631"), c(&e, "4454"));
    let banque = e.banque.clone();
    passer(
        &mut e,
        "OD",
        le(1, 15),
        &[
            (&due, Sens::Debit, 500),
            (&frais, Sens::Debit, 100),
            (&ded, Sens::Debit, 18),
            (&banque, Sens::Credit, 618),
        ],
    );
    assert_eq!(totaux(&e), (0, 18));
}

#[test]
fn a_nouveaux_annules_restent_signales_absents() {
    let mut e = preparer();
    let exercice = CodeExercice::nouveau("2028").unwrap();
    let debut = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();
    let fin = NaiveDate::from_ymd_opt(2028, 12, 31).unwrap();
    e.dossier
        .creer_exercice(&e.admin, &exercice, debut, fin)
        .unwrap();
    let (banque, fournisseur) = (e.banque.clone(), c(&e, "401"));
    let an = passer(
        &mut e,
        "AN",
        debut,
        &[
            (&banque, Sens::Debit, 1_000),
            (&fournisseur, Sens::Credit, 1_000),
        ],
    );
    e.dossier
        .corriger(
            &e.admin,
            &an.reference(),
            debut,
            "COR-AN",
            "Annulation",
            "correction",
        )
        .unwrap();
    let t = e
        .dossier
        .tableau_de_bord(&e.admin, &exercice, None, None, &[journal("AN")], fin)
        .unwrap();
    assert_eq!(t.indicateurs.tresorerie.montant, Montant::ZERO);
    assert!(t.a_nouveaux_absents);
}
