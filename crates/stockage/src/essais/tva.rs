//! TVA et tableau de bord : concordance avec la balance générale.

use compta_domaine::tableau_de_bord::{COMPTES_TRESORERIE, EtatEcheance};
use compta_domaine::tva::{NatureTva, TauxTva};

use super::*;
use crate::DerniereSauvegarde;

fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

/// Comptes de détail des essais, pris au plan.
struct Comptes {
    collectee: NumeroCompte,
    deductible: NumeroCompte,
    due: NumeroCompte,
    credit: NumeroCompte,
    fournisseur: NumeroCompte,
    achat: NumeroCompte,
}

fn preparer() -> (Essai, Comptes) {
    let mut e = Essai::neuf();
    for (code, libelle) in [("AN", "À-nouveaux"), ("OD", "Opérations diverses")] {
        e.dossier
            .enregistrer_journal(&e.admin, &journal(code), libelle)
            .unwrap();
    }
    let c = |p| detail(&e.dossier, &e.admin, p);
    let comptes = Comptes {
        collectee: c("4431"),
        deductible: c("4452"),
        due: c("4441"),
        credit: c("4449"),
        fournisseur: c("401"),
        achat: c("601"),
    };
    (e, comptes)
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

/// Mois de TVA déjà liquidé mais non clos : la correction passe, le plan
/// l'annonce, et une liquidation posée après la question la fait reposer.
#[test]
fn corriger_dans_un_mois_de_tva_liquide_est_permis_et_annonce() {
    let (mut e, c) = preparer();
    marquer_liquidation(&mut e);
    let achat = passer(
        &mut e,
        "OD",
        le(2027, 1, 10),
        &[
            (&c.achat, Sens::Debit, 400),
            (&c.deductible, Sens::Debit, 72),
            (&c.fournisseur, Sens::Credit, 472),
        ],
    )
    .reference();
    let plan = |e: &Essai| {
        e.dossier
            .plan_de_correction(&e.admin, &achat)
            .unwrap()
            .unwrap()
    };
    let avant = plan(&e);
    assert!(!avant.tva_liquidee);
    passer(
        &mut e,
        "LQ",
        le(2027, 2, 3),
        &[
            (&c.credit, Sens::Debit, 72),
            (&c.deductible, Sens::Credit, 72),
        ],
    );
    let vu = plan(&e);
    assert!(vu.tva_liquidee && vu.refus.is_none());
    assert!(
        e.dossier
            .corriger_et_reprendre(&e.admin, &achat, &avant)
            .is_err()
    );
    e.dossier
        .corriger_et_reprendre(&e.admin, &achat, &vu)
        .unwrap();
}

fn exercice(a: &str) -> CodeExercice {
    CodeExercice::nouveau(a).unwrap()
}

/// Solde débiteur d'un compte à la balance générale.
fn solde(e: &Essai, annee: &str, au: NaiveDate, compte: &NumeroCompte) -> i64 {
    e.dossier
        .balance_generale(&e.admin, &exercice(annee), Some(au), &[journal("AN")])
        .unwrap()
        .0
        .get(compte)
        .map_or(0, |l| l.solde.unites())
}

/// Chaque compte 44 de l'état concorde avec la balance, chaque chiffre avec
/// ses lignes.
fn concorder(e: &Essai, annee: &str, du: NaiveDate, au: NaiveDate) -> crate::TvaDossier {
    let tva = e
        .dossier
        .etat_tva(
            &e.admin,
            &exercice(annee),
            Some(du),
            Some(au),
            &[journal("AN")],
        )
        .unwrap();
    for c in &tva.etat.comptes {
        let attendu = solde(e, annee, au, &c.compte);
        let signe = if c.nature == NatureTva::Deductible {
            1
        } else {
            -1
        };
        assert_eq!(c.solde.unites(), signe * attendu, "{:?}", c.compte);
        for chiffre in [&c.ouverture, &c.mouvements, &c.liquidation] {
            let somme: i128 = chiffre
                .lignes
                .iter()
                .map(|l| chiffre.orientation.valeur(l))
                .sum();
            assert_eq!(i128::from(chiffre.montant.unites()), somme);
        }
    }
    // Aucun compte 443 à 445 de la balance n'est oublié par l'état.
    let balance = e
        .dossier
        .balance_generale(&e.admin, &exercice(annee), Some(au), &[journal("AN")])
        .unwrap();
    for compte in balance.0.keys() {
        if NatureTva::de(compte).is_some() {
            assert!(
                tva.etat.comptes.iter().any(|c| &c.compte == compte),
                "{compte:?}"
            );
        }
    }
    let mois: i64 = tva
        .etat
        .mois
        .iter()
        .map(|m| m.collectee.montant.unites())
        .sum();
    assert_eq!(mois, tva.etat.collectee.unites());
    tva
}

#[test]
fn tva_avec_correction_liquidation_et_a_nouveaux() {
    let (mut e, c) = preparer();
    let (client, vente, banque) = (e.client.clone(), e.vente.clone(), e.banque.clone());
    use Sens::{Credit, Debit};
    passer(
        &mut e,
        "AN",
        le(2027, 1, 1),
        &[(&c.credit, Debit, 50), (&banque, Credit, 50)],
    );
    let vendre = |e: &mut Essai, m: u32, ht: i64, tva: i64| {
        passer(
            e,
            "VT",
            le(2027, m, 5),
            &[
                (&client, Debit, ht + tva),
                (&vente, Credit, ht),
                (&c.collectee, Credit, tva),
            ],
        )
    };
    vendre(&mut e, 1, 1_000, 180);
    let fausse = vendre(&mut e, 1, 500, 90);
    passer(
        &mut e,
        "OD",
        le(2027, 1, 10),
        &[
            (&c.achat, Debit, 400),
            (&c.deductible, Debit, 72),
            (&c.fournisseur, Credit, 472),
        ],
    );
    e.dossier
        .corriger(
            &e.admin,
            &fausse.reference(),
            le(2027, 2, 2),
            "COR-1",
            "Annulation",
            "correction",
        )
        .unwrap();
    marquer_liquidation(&mut e);
    let liquidation = passer(
        &mut e,
        "LQ",
        le(2027, 2, 3),
        &[
            (&c.collectee, Debit, 180),
            (&c.deductible, Credit, 72),
            (&c.credit, Credit, 50),
            (&c.due, Credit, 58),
        ],
    );
    // Un brouillard ne change aucun montant.
    let brouillard = e.saisie("B-1", 999_999);
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &brouillard)
        .unwrap();

    let janvier = concorder(&e, "2027", le(2027, 1, 1), le(2027, 1, 31));
    assert_eq!(
        (janvier.etat.collectee, janvier.etat.deductible),
        (Montant::new(270), Montant::new(72))
    );
    assert_eq!(janvier.etat.a_payer, Montant::new(-50));
    let annee = concorder(&e, "2027", le(2027, 1, 1), le(2027, 12, 31));
    // La correction compte, la liquidation est à part.
    assert_eq!(annee.etat.collectee, Montant::new(180));
    assert_eq!(annee.etat.deductible, Montant::new(72));
    assert_eq!(annee.etat.ecart, Montant::new(108));
    assert_eq!(annee.etat.a_payer, Montant::new(58));
    assert_eq!(annee.etat.mois.len(), 2);
    assert!(!annee.a_nouveaux_absents);
    assert!(annee.etat.ressemblent_a_une_liquidation.is_empty());
    // Sans désignation, la même écriture est un mouvement, et signalée.
    e.dossier
        .regler_journaux_de_liquidation_tva(&e.admin, &[])
        .unwrap();
    let sans = concorder(&e, "2027", le(2027, 1, 1), le(2027, 12, 31));
    assert_eq!(sans.etat.collectee, Montant::ZERO);
    assert_eq!(
        sans.etat.ressemblent_a_une_liquidation,
        [liquidation.reference()]
    );
    e.dossier
        .regler_journaux_de_liquidation_tva(&e.admin, &[journal("LQ")])
        .unwrap();
    let fevrier = concorder(&e, "2027", le(2027, 2, 1), le(2027, 2, 28));
    assert_eq!(fevrier.etat.collectee, Montant::new(-90));

    e.dossier
        .corriger(
            &e.admin,
            &liquidation.reference(),
            le(2027, 3, 1),
            "COR-2",
            "Annulation",
            "correction",
        )
        .unwrap();
    let annulee = concorder(&e, "2027", le(2027, 1, 1), le(2027, 12, 31));
    assert_eq!(annulee.etat.collectee, Montant::new(180));
    assert_eq!(annulee.etat.a_payer, Montant::new(-50));
}

#[test]
fn taux_vides_puis_regles() {
    let (mut e, c) = preparer();
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(
        &mut e,
        "VT",
        jour(3, 5),
        &[
            (&client, Sens::Debit, 118),
            (&vente, Sens::Credit, 100),
            (&c.collectee, Sens::Credit, 18),
        ],
    );
    assert!(e.dossier.taux_tva().unwrap().is_empty());
    let avant = concorder(&e, "2027", jour(1, 1), jour(12, 31));
    assert_eq!(avant.etat.taux.len(), 1);
    assert!(avant.etat.taux[0].taux.is_none());

    let taux = TauxTva {
        libelle: "Taux d'essai n°1 é€".into(),
        centiemes: 1_234,
        comptes: vec![c.collectee.clone()],
    };
    e.dossier
        .regler_taux_tva(&e.admin, std::slice::from_ref(&taux))
        .unwrap();
    let apres = concorder(&e, "2027", jour(1, 1), jour(12, 31));
    assert_eq!(apres.etat.taux[0].taux, Some(taux.clone()));
    assert_eq!(apres.etat.taux[0].montant.montant, Montant::new(18));
    let code = exercice("2027");
    let (du, au) = (Some(jour(3, 2)), Some(jour(3, 1)));
    let an = [journal("AN")];
    let refus = e.dossier.etat_tva(&e.admin, &code, du, au, &an);
    assert!(refus.is_err());
    let refus = e
        .dossier
        .tableau_de_bord(&e.admin, &code, du, au, &an, jour(3, 2));
    assert!(refus.is_err());
    let doublon = [taux.clone(), taux.clone()];
    assert!(e.dossier.regler_taux_tva(&e.admin, &doublon).is_err());
    let hors_tva = TauxTva {
        comptes: vec![client],
        ..taux
    };
    assert!(e.dossier.regler_taux_tva(&e.admin, &[hors_tva]).is_err());
}

fn tableau(e: &Essai, annee: &str, au: NaiveDate) -> crate::TableauDeBord {
    e.dossier
        .tableau_de_bord(
            &e.admin,
            &exercice(annee),
            None,
            Some(au),
            &[journal("AN")],
            au,
        )
        .unwrap()
}

/// Les quatre indicateurs recalculés de la balance générale.
fn comme_la_balance(e: &Essai, annee: &str, au: NaiveDate) -> crate::TableauDeBord {
    let balance = e
        .dossier
        .balance_generale(&e.admin, &exercice(annee), Some(au), &[journal("AN")])
        .unwrap();
    let (mut tresorerie, mut creances, mut dettes, mut resultat) = (0, 0, 0, 0);
    let mut depreciations = 0;
    for (compte, l) in &balance.0 {
        let (n, solde) = (compte.as_str(), l.solde.unites());
        if COMPTES_TRESORERIE.iter().any(|p| n.starts_with(p)) {
            tresorerie += solde;
        }
        if n.starts_with("40") || n.starts_with("41") {
            creances += solde.max(0);
            dettes -= solde.min(0);
        }
        if n.starts_with("490") || n.starts_with("491") {
            depreciations -= solde;
        }
        if n.starts_with(['6', '7', '8']) {
            resultat -= solde;
        }
    }
    let t = tableau(e, annee, au);
    let i = &t.indicateurs;
    assert_eq!(
        [&i.tresorerie, &i.creances, &i.dettes, &i.resultat].map(|c| c.montant.unites()),
        [tresorerie, creances - depreciations, dettes, resultat]
    );
    t
}

#[test]
fn piece_tardive_dans_le_mois_d_enregistrement() {
    let (mut e, c) = preparer();
    let (client, vente) = (e.client.clone(), e.vente.clone());
    e.dossier.clore_periode(&e.admin, jour(2, 15)).unwrap();
    passer(
        &mut e,
        "VT",
        jour(1, 20),
        &[
            (&client, Sens::Debit, 118),
            (&vente, Sens::Credit, 100),
            (&c.collectee, Sens::Credit, 18),
        ],
    );
    let tva = concorder(&e, "2027", jour(1, 1), jour(12, 31));
    assert_eq!(tva.etat.mois.len(), 1);
    assert_eq!(tva.etat.mois[0].mois, 2);
    comme_la_balance(&e, "2027", jour(2, 28));
}

#[test]
fn tableau_de_bord_concorde_avec_la_balance() {
    let (mut e, c) = preparer();
    let (client, vente, banque) = (e.client.clone(), e.vente.clone(), e.banque.clone());
    use Sens::{Credit, Debit};
    let an = |e: &mut Essai, a| {
        passer(
            e,
            "AN",
            le(a, 1, 1),
            &[(&banque, Debit, 1_000), (&c.fournisseur, Credit, 1_000)],
        )
    };
    an(&mut e, 2027);
    passer(
        &mut e,
        "VT",
        le(2027, 3, 5),
        &[(&client, Debit, 300), (&vente, Credit, 300)],
    );
    // Découvert : 1 000 - 1 700.
    passer(
        &mut e,
        "OD",
        le(2027, 3, 6),
        &[(&c.achat, Debit, 1_700), (&banque, Credit, 1_700)],
    );
    let fausse = passer(
        &mut e,
        "VT",
        le(2027, 3, 7),
        &[(&client, Debit, 77), (&vente, Credit, 77)],
    );
    e.dossier
        .corriger(
            &e.admin,
            &fausse.reference(),
            le(2027, 3, 8),
            "COR-1",
            "Annulation",
            "correction",
        )
        .unwrap();
    comme_la_balance(&e, "2027", le(2027, 3, 31));
    // Fournisseur débiteur (409) et client créditeur (419).
    let avance_versee = detail(&e.dossier, &e.admin, "409");
    let avance_recue = detail(&e.dossier, &e.admin, "419");
    passer(
        &mut e,
        "OD",
        le(2027, 3, 9),
        &[(&avance_versee, Debit, 40), (&avance_recue, Credit, 40)],
    );
    let t = comme_la_balance(&e, "2027", le(2027, 3, 31));
    let i = &t.indicateurs;
    assert_eq!(i.tresorerie.montant, Montant::new(-700));
    assert_eq!(
        i.tresorerie.montant.unites(),
        solde(&e, "2027", le(2027, 3, 31), &banque)
    );
    assert_eq!(
        (i.creances.montant, i.dettes.montant, i.resultat.montant),
        (Montant::new(340), Montant::new(1_040), Montant::new(-1_400))
    );
    assert_eq!(
        i.dettes.comptes().unwrap()[&c.fournisseur],
        Montant::new(1_000)
    );
    assert_eq!(t.brouillards_en_attente, 0);
    assert_eq!(t.derniere_sauvegarde, DerniereSauvegarde::NonReglee);
    assert!(!t.a_nouveaux_absents);

    let brouillard = e.saisie("B-1", 5);
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &brouillard)
        .unwrap();
    let copies = e.racine.0.join("copies à l'abri");
    fs::create_dir_all(&copies).unwrap();
    e.dossier
        .regler_sauvegarde(&e.admin, &copies, MDP_SAUVEGARDE)
        .unwrap();
    let t = tableau(&e, "2027", le(2027, 3, 31));
    assert_eq!(t.derniere_sauvegarde, DerniereSauvegarde::Aucune);
    e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    let t = tableau(&e, "2027", le(2027, 3, 31));
    assert_eq!(t.brouillards_en_attente, 1);
    assert!(matches!(t.derniere_sauvegarde, DerniereSauvegarde::Le(_)));

    // Exercice suivant : manque signalé, puis à-nouveau compté une seule fois.
    e.dossier
        .creer_exercice(
            &e.admin,
            &exercice("2028"),
            le(2028, 1, 1),
            le(2028, 12, 31),
        )
        .unwrap();
    assert!(tableau(&e, "2028", le(2028, 1, 31)).a_nouveaux_absents);
    an(&mut e, 2028);
    let t = comme_la_balance(&e, "2028", le(2028, 1, 31));
    assert!(!t.a_nouveaux_absents);
    assert_eq!(t.indicateurs.tresorerie.montant, Montant::new(1_000));
    assert_eq!(t.indicateurs.resultat.montant, Montant::ZERO);
}

#[test]
fn echeance_de_cloture_article_22() {
    let (mut e, _) = preparer();
    let etat = |e: &Essai, au| tableau(e, "2027", au).echeance_cloture.unwrap();
    let janvier = etat(&e, jour(1, 15));
    assert_eq!(
        (
            janvier.limite_de_date_a_date,
            janvier.limite_trimestre_civil,
            janvier.etat
        ),
        (jour(4, 30), jour(6, 30), EtatEcheance::Lointaine)
    );
    assert_eq!(etat(&e, jour(3, 31)).etat, EtatEcheance::Approche);
    assert_eq!(
        etat(&e, jour(5, 1)).etat,
        EtatEcheance::DepasseeSelonUneLecture
    );
    assert_eq!(etat(&e, jour(7, 1)).etat, EtatEcheance::Depassee);
    e.dossier.clore_periode(&e.admin, jour(7, 1)).unwrap();
    assert_eq!(etat(&e, jour(7, 1)).fin_periode, jour(2, 28));
}
