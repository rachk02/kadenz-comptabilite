//! Concordance des quatre livres (article 19) : le calcul SQL contre le calcul
//! du domaine, sur trois jeux de données fictives.

use compta_domaine::livres::{
    Balance, BalanceGenerale, Cumuls, centralisation, grand_livre, journaux_auxiliaires,
    totaux_journal,
};

use super::*;

/// Vérifie les quatre livres et rend la balance générale.
fn concorder(e: &Essai, ouverture: &[CodeJournal]) -> BalanceGenerale {
    let exercice = CodeExercice::nouveau("2027").unwrap();
    let tout = e.dossier.ecritures_apres(&e.admin, 0, 1_000_000).unwrap();
    assert!(!tout.is_empty());
    let journal = totaux_journal(&tout).unwrap();
    assert_eq!(journal.debit, journal.credit);

    let somme = |cumuls: Vec<Cumuls>| {
        cumuls.into_iter().fold(Cumuls::default(), |a, b| Cumuls {
            debit: a.debit.plus(b.debit).unwrap(),
            credit: a.credit.plus(b.credit).unwrap(),
        })
    };
    let auxiliaires = journaux_auxiliaires(&tout)
        .into_values()
        .map(|e| totaux_journal(e).unwrap())
        .collect();
    assert_eq!(somme(auxiliaires), journal);
    let mois = centralisation(&tout).unwrap();
    let totaux = mois.values().map(|b| b.totaux().unwrap()).collect();
    assert_eq!(somme(totaux), journal);
    assert_eq!(e.dossier.centralisation(&e.admin, &exercice).unwrap(), mois);
    let grand = grand_livre(&tout).unwrap();
    assert_eq!(somme(grand.values().map(|c| c.cumuls).collect()), journal);
    let filtre = Filtre {
        exercice: Some(exercice.clone()),
        ..Filtre::default()
    };
    for tranche in [
        e.dossier.journal(&e.admin, &filtre, 0, 1_000_000).unwrap(),
        e.dossier
            .grand_livre(&e.admin, &filtre, 0, 1_000_000)
            .unwrap(),
    ] {
        assert_eq!(tranche.total, tranche.lignes.len());
        let lignes = tranche.lignes.iter().map(|l| match l.sens {
            Sens::Debit => Cumuls {
                debit: l.montant,
                ..Cumuls::default()
            },
            Sens::Credit => Cumuls {
                credit: l.montant,
                ..Cumuls::default()
            },
        });
        assert_eq!(somme(lignes.collect()), journal);
    }
    let balance = Balance::de(&tout).unwrap();
    assert_eq!(balance.totaux().unwrap(), journal);
    for (compte, c) in &grand {
        assert_eq!(balance.compte(compte), c.cumuls);
    }

    let est_ouverture = |e: &&EcritureValidee| ouverture.contains(&e.donnees().journal);
    let attendue = BalanceGenerale::nouvelle(
        &Balance::de(tout.iter().filter(est_ouverture)).unwrap(),
        &Balance::de(tout.iter().filter(|e| !est_ouverture(e))).unwrap(),
    )
    .unwrap();
    let generale = e
        .dossier
        .balance_generale(&e.admin, &exercice, None, ouverture)
        .unwrap();
    assert_eq!(generale, attendue);
    let t = generale.totaux().unwrap();
    assert_eq!(t.ouverture.debit, t.ouverture.credit);
    assert_eq!(t.soldes.debit, t.soldes.credit);
    assert_eq!(
        t.mouvements.debit.plus(t.ouverture.debit).unwrap(),
        journal.debit
    );
    for (compte, l) in &generale.0 {
        assert_eq!(l.solde, balance.compte(compte).solde().unwrap());
    }
    generale
}

#[test]
fn ventes_et_encaissements() {
    let mut e = Essai::neuf();
    demonstration::remplir(&mut e.dossier, &e.admin, 900, &Suivi::default()).unwrap();
    let generale = concorder(&e, &[]);
    let tiers = generale.des_comptes_de_tiers();
    assert!(!tiers.0.is_empty());
    assert!(tiers.0.keys().all(|c| c.as_str().starts_with('4')));
    assert!(tiers.0.len() < generale.0.len());
}

#[test]
fn correction_et_piece_tardive() {
    let mut e = Essai::neuf();
    let fausse = e.valider("FAC-1", 900);
    e.valider("FAC-2", 70);
    e.dossier
        .corriger(
            &e.admin,
            &fausse.reference(),
            jour(3, 5),
            "COR-1",
            "Annulation de la pièce n°1",
            "correction",
        )
        .unwrap();
    // Janvier et février clos : la pièce de janvier s'enregistre en mars.
    e.dossier.clore_periode(&e.admin, jour(3, 1)).unwrap();
    e.dossier.clore_periode(&e.admin, jour(3, 1)).unwrap();
    let mut tardive = e.saisie("FAC-0", 40);
    tardive.date_valeur = Some(jour(1, 12));
    e.dossier
        .valider(&e.admin, &[tardive], &Suivi::default())
        .unwrap();
    let generale = concorder(&e, &[]);
    assert_eq!(generale.0[&e.client].solde, Montant::new(110));
    let au_28_fevrier = e
        .dossier
        .balance_generale(
            &e.admin,
            &CodeExercice::nouveau("2027").unwrap(),
            Some(jour(2, 28)),
            &[],
        )
        .unwrap();
    assert!(au_28_fevrier.0.is_empty());
}

#[test]
fn un_compte_mouvemente_figure_a_la_balance() {
    let mut e = Essai::neuf();
    let fausse = e.valider("FAC-1", 900);
    e.dossier
        .corriger(
            &e.admin,
            &fausse.reference(),
            jour(3, 5),
            "COR-1",
            "Annulation de la pièce n°1",
            "correction",
        )
        .unwrap();
    let generale = concorder(&e, &[]);
    assert_eq!(generale.0[&e.client].mouvements, Cumuls::default());
    assert_eq!(generale.0[&e.client].solde, Montant::ZERO);
}

#[test]
fn a_nouveaux_et_plusieurs_journaux() {
    let mut e = Essai::neuf();
    for (code, libelle) in [("AN", "À-nouveaux"), ("BQ", "Banque")] {
        e.dossier
            .enregistrer_journal(&e.admin, &journal(code), libelle)
            .unwrap();
    }
    let ecriture = |e: &Essai, code: &str, mois: u32, montant: i64| {
        let mut s = e.saisie(&format!("{code}-{mois}"), montant);
        s.journal = code.into();
        s.date_valeur = Some(jour(mois, 1));
        if code != "VT" {
            s.lignes[0].compte = e.banque.clone();
            s.lignes[1].compte = e.client.clone();
        }
        s
    };
    let saisies = [
        ecriture(&e, "AN", 1, 5_000),
        ecriture(&e, "VT", 1, 800),
        ecriture(&e, "BQ", 2, 300),
        ecriture(&e, "VT", 12, 1),
    ];
    e.dossier
        .valider(&e.admin, &saisies, &Suivi::default())
        .unwrap();
    let generale = concorder(&e, &[journal("AN")]);
    let client = generale.0[&e.client];
    assert_eq!(client.ouverture, Montant::new(-5_000));
    assert_eq!(client.mouvements.debit, Montant::new(801));
    assert_eq!(client.mouvements.credit, Montant::new(300));
    assert_eq!(client.solde, Montant::new(-4_499));
}

#[test]
fn le_dernier_mois_se_ferme_avec_l_exercice() {
    let mut e = Essai::neuf();
    let apres = NaiveDate::from_ymd_opt(2028, 1, 15).unwrap();
    let trop_tot = e.dossier.clore_exercice(&e.admin, apres).unwrap_err();
    assert!(
        trop_tot.to_string().contains("d'abord les mois"),
        "{trop_tot}"
    );
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, apres).unwrap();
    }
    let refus = e.dossier.clore_periode(&e.admin, apres).unwrap_err();
    assert!(refus.to_string().contains("dernier mois"), "{refus}");
    // Écriture d'inventaire : décembre est encore ouvert.
    let mut inventaire = e.saisie("INV-1", 10);
    inventaire.date_valeur = Some(jour(12, 31));
    e.dossier
        .valider(&e.admin, &[inventaire], &Suivi::default())
        .unwrap();
    // Un brouillard d'un mois déjà clos bloque la clôture de l'exercice.
    let attente = e.saisie("FAC-M", 5);
    let id = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &attente)
        .unwrap();
    let refus = e.dossier.clore_exercice(&e.admin, apres).unwrap_err();
    assert!(refus.to_string().contains("brouillards"), "{refus}");
    e.dossier.supprimer_brouillon(&e.admin, id).unwrap();
    assert!(e.dossier.clore_exercice(&e.admin, jour(12, 31)).is_err());
    let decembre = e.dossier.clore_exercice(&e.admin, apres).unwrap();
    assert_eq!(decembre.fin, jour(12, 31));
    let calendrier = e.dossier.calendrier(&e.admin).unwrap();
    assert_eq!(calendrier.exercices()[0].periodes_closes(), 12);
    assert!(calendrier.exercice_a_clore().is_none());
}

#[test]
fn migration_depuis_le_schema_1() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::base::MIGRATIONS[0]).unwrap();
    conn.pragma_update(None, "user_version", 1).unwrap();
    conn.execute_batch(
        "INSERT INTO journal VALUES ('VT', 'Ventes « à crédit »');
         INSERT INTO exercice VALUES ('2027', '2027-01-01', '2027-12-31');",
    )
    .unwrap();
    crate::base::migrer(&mut conn).unwrap();
    crate::base::verifier_schema(&conn).unwrap();
    let libelle: String = conn
        .query_row("SELECT libelle FROM journal", [], |r| r.get(0))
        .unwrap();
    assert_eq!(libelle, "Ventes « à crédit »");
    conn.execute(
        "INSERT INTO import_lot VALUES (1, zeroblob(32), 'a.csv', x'00', 'd', 'a', 1, 1)",
        [],
    )
    .unwrap();
    for sql in [
        "INSERT OR REPLACE INTO import_lot VALUES (1, zeroblob(32), 'b', x'', 'd', 'a', 1, 1)",
        "UPDATE import_lot SET nom = 'b'",
        "DELETE FROM import_lot",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
}
