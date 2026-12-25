use super::*;
use crate::{FicheTiers, TypeTiers};

fn fiche(nom: &str, type_tiers: TypeTiers) -> FicheTiers {
    FicheTiers {
        nom: nom.into(),
        type_tiers,
        actif: true,
        ..FicheTiers::default()
    }
}

#[test]
fn un_compte_appartient_a_une_fiche_et_suit_son_type() {
    let mut e = Essai::neuf();
    let client = e.client.clone();
    let banque = e.banque.clone();
    let comptes = std::slice::from_ref(&client);
    let id = e
        .dossier
        .enregistrer_tiers(
            &e.admin,
            None,
            &fiche("Établissements Sœur Élisabeth", TypeTiers::Client),
            comptes,
        )
        .unwrap();
    let autre = fiche("Voltania Câbles", TypeTiers::Client);
    for (f, c) in [
        // Déjà rattaché.
        (autre.clone(), comptes),
        // Un client ne prend pas un compte de banque, ni un fournisseur un 41.
        (autre.clone(), std::slice::from_ref(&banque)),
        (fiche("Fournisseur", TypeTiers::Fournisseur), comptes),
        (fiche("  ", TypeTiers::Client), &[]),
    ] {
        assert!(e.dossier.enregistrer_tiers(&e.admin, None, &f, c).is_err());
    }
    let lus = e.dossier.tiers(&e.admin).unwrap();
    assert_eq!(lus.len(), 1);
    assert_eq!(lus[0].comptes, comptes);
    // Détaché, le compte redevient libre.
    e.dossier
        .enregistrer_tiers(&e.admin, Some(id), &lus[0].fiche, &[])
        .unwrap();
    e.dossier
        .enregistrer_tiers(&e.admin, None, &autre, comptes)
        .unwrap();
}

#[test]
fn la_balance_par_tiers_garde_les_totaux() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 1_000);
    e.valider("FAC-2", 500);
    let arrete = jour(12, 31);
    let avant = e
        .dossier
        .balance_agee_par_tiers(&e.admin, "41", arrete, &[30])
        .unwrap();
    assert_eq!(avant.len(), 1);
    assert_eq!(avant[0].nom, "");
    // Deux comptes sous la même fiche : une seule ligne, mêmes montants.
    let client = e.client.clone();
    let second = NumeroCompte::nouveau(&format!("{}1", client.as_str())).unwrap();
    let troisieme = NumeroCompte::nouveau(&format!("{}2", client.as_str())).unwrap();
    let mut autre = Essai::neuf();
    for n in [&second, &troisieme] {
        autre
            .dossier
            .ajouter_compte(&autre.admin, n, "Client bis")
            .unwrap();
    }
    for (compte, piece) in [(&second, "FAC-3"), (&troisieme, "FAC-4")] {
        let mut b = autre.saisie(piece, 200);
        b.lignes[0] = Ligne::new(compte.clone(), Sens::Debit, Montant::new(200));
        autre
            .dossier
            .valider(&autre.admin, &[b], &Suivi::default())
            .unwrap();
    }
    autre
        .dossier
        .enregistrer_tiers(
            &autre.admin,
            None,
            &fiche("Client fictif", TypeTiers::Client),
            &[second, troisieme.clone()],
        )
        .unwrap();
    let par_compte = autre
        .dossier
        .balance_agee(&autre.admin, "41", arrete, &[30])
        .unwrap();
    let par_tiers = autre
        .dossier
        .balance_agee_par_tiers(&autre.admin, "41", arrete, &[30])
        .unwrap();
    assert_eq!(par_compte.len(), 2);
    assert_eq!(par_tiers.len(), 1);
    assert_eq!(par_tiers[0].nom, "Client fictif");
    assert_eq!(par_tiers[0].total, Montant::new(400));
    assert_eq!(par_tiers[0].comptes.len(), 2);
}

#[test]
fn les_lettrages_groupes_passent_tous_ou_aucun() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 1_000);
    let client = e.client.clone();
    let ids: Vec<_> = e
        .dossier
        .lignes_a_lettrer(&e.admin, &client)
        .unwrap()
        .iter()
        .map(|l| l.ligne.id)
        .collect();
    // Un groupe juste suivi d'un faux : rien n'est écrit, pas même le premier.
    let banque_1 = e.banque.clone();
    let client_1 = client.clone();
    let mut reglement = e.saisie("FAC-1", 1_000);
    reglement.lignes = vec![
        Ligne::new(banque_1, Sens::Debit, Montant::new(1_000)),
        Ligne::new(client_1, Sens::Credit, Montant::new(1_000)),
    ];
    e.dossier
        .valider(&e.admin, &[reglement], &Suivi::default())
        .unwrap();
    let tous: Vec<_> = e
        .dossier
        .lignes_a_lettrer(&e.admin, &client)
        .unwrap()
        .iter()
        .map(|l| l.ligne.id)
        .collect();
    assert_eq!(tous.len(), 2);
    let groupes = [tous, ids];
    assert!(
        e.dossier
            .lettrer_groupes(&e.admin, &client, &groupes)
            .is_err()
    );
    let lignes = e.dossier.lignes_a_lettrer(&e.admin, &client).unwrap();
    assert!(lignes.iter().all(|l| l.lettrage.is_none()));
    let lecture = serde_json::json!({ "format_date": "%m/%d/%Y" });
    let banque = e.banque.clone();
    e.dossier
        .regler_lecture_releve(&e.admin, &banque, &lecture)
        .unwrap();
    assert_eq!(e.dossier.lecture_releve(&banque).unwrap(), Some(lecture));
}
