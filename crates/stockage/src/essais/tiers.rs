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
    let client = e.client.clone();
    e.dossier
        .enregistrer_tiers(
            &e.admin,
            None,
            &fiche("Client fictif", TypeTiers::Client),
            std::slice::from_ref(&client),
        )
        .unwrap();
    let apres = e
        .dossier
        .balance_agee_par_tiers(&e.admin, "41", arrete, &[30])
        .unwrap();
    assert_eq!(apres[0].nom, "Client fictif");
    assert_eq!(apres[0].total, avant[0].total);
    assert_eq!(apres[0].tranches, avant[0].tranches);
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
    let groupes = [ids];
    // Une ligne seule ne se solde pas : rien n'est écrit.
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
