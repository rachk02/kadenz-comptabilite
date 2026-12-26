//! Relecture contradictoire des écrans du Suivi, côté stockage.

use compta_domaine::rapprochement::{LigneReleve, Releve};

use super::*;
use crate::{FicheTiers, TypeTiers};

fn fiche(nom: &str) -> FicheTiers {
    FicheTiers {
        nom: nom.into(),
        type_tiers: TypeTiers::Client,
        actif: true,
        ..FicheTiers::default()
    }
}

/// Une base au schéma 3, sauvegardée puis restaurée, et rouverte telle quelle.
#[test]
fn une_base_et_une_sauvegarde_au_schema_3_montent_au_4() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let emplacement = e.racine.0.join("Sauvegardes");
    e.dossier
        .regler_sauvegarde(&e.admin, &emplacement, MDP_SAUVEGARDE)
        .unwrap();
    e.dossier
        .conn
        .execute_batch("DROP TABLE tiers_compte; DROP TABLE tiers; DROP TABLE ventilation_smt; DROP TABLE piece_jointe; DROP TABLE modele_ligne; DROP TABLE modele_ecriture; PRAGMA user_version = 3;")
        .unwrap();
    let copie = e.dossier.sauvegarder(&e.admin, &Suivi::default()).unwrap();
    e.depot
        .apercu_restauration(&copie, MDP_SAUVEGARDE, None)
        .unwrap();
    let identifiant = e.dossier.identifiant().to_string();
    e.dossier.fermer().unwrap();
    // La base restée au schéma 3 s'ouvre.
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert!(d.tiers(&admin).unwrap().is_empty());
    d.verifier(&admin, &Suivi::default()).unwrap();
    d.fermer().unwrap();
    // La sauvegarde du schéma 3 se restaure.
    e.depot
        .restaurer(
            &copie,
            MDP_SAUVEGARDE,
            Some(&identifiant),
            &Suivi::default(),
        )
        .unwrap();
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert!(d.tiers(&admin).unwrap().is_empty());
    d.verifier(&admin, &Suivi::default()).unwrap();
}

/// Le même relevé, réenregistré (point-virgule puis virgule) : un jour, net nul.
#[test]
fn le_meme_releve_reenregistre_ne_s_importe_pas_deux_fois() {
    let mut e = Essai::neuf();
    let banque = e.banque.clone();
    let ligne = |libelle: &str, m: i64| LigneReleve {
        date: jour(3, 5),
        libelle: libelle.into(),
        reference: String::new(),
        montant: Montant::new(m),
    };
    let releve = Releve {
        ouverture: Montant::ZERO,
        cloture: Montant::ZERO,
        lignes: vec![ligne("Frais", -500), ligne("Remboursement", 500)],
    };
    e.dossier
        .importer_releve(
            &e.admin,
            &banque,
            "mars.csv",
            b"Date;Libelle;Montant\n05/03/2027;Frais;-500\n05/03/2027;Remboursement;500\n",
            &releve,
        )
        .unwrap();
    let encore = e.dossier.importer_releve(
        &e.admin,
        &banque,
        "mars (2).csv",
        b"Date,Libelle,Montant\n05/03/2027,Frais,-500\n05/03/2027,Remboursement,500\n",
        &releve,
    );
    assert!(encore.is_err(), "le même relevé est importé deux fois");
    // Le relevé retirable se lit dans la base ; retiré, il se réimporte.
    let id = e
        .dossier
        .releve_retirable(&e.admin, &banque)
        .unwrap()
        .unwrap();
    e.dossier.annuler_releve(&e.admin, id).unwrap();
    assert_eq!(e.dossier.releve_retirable(&e.admin, &banque).unwrap(), None);
    e.dossier
        .importer_releve(&e.admin, &banque, "mars (2).csv", b"autre", &releve)
        .unwrap();
}

/// Un sous-compte créé depuis une autre fiche sous un compte déjà rattaché.
#[test]
fn une_fiche_reste_modifiable_quand_son_compte_est_subdivise() {
    let mut e = Essai::neuf();
    let client = e.client.clone();
    let comptes = std::slice::from_ref(&client);
    let id = e
        .dossier
        .enregistrer_tiers(&e.admin, None, &fiche("Fiche A"), comptes)
        .unwrap();
    let enfant = NumeroCompte::nouveau(&format!("{}1", client.as_str())).unwrap();
    // Ce que fait « Créer le compte » sur la fiche B.
    if e.dossier
        .ajouter_compte(&e.admin, &enfant, "Fiche B")
        .is_err()
    {
        return;
    }
    let mut modifiee = fiche("Fiche A");
    modifiee.telephone = "70 00 00 00".into();
    let r = e
        .dossier
        .enregistrer_tiers(&e.admin, Some(id), &modifiee, comptes);
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn un_compte_de_consultation_n_ecrit_rien_du_suivi() {
    let mut e = Essai::neuf();
    let nouveau = NouvelUtilisateur {
        nom_complet: "lecture".into(),
        identifiant: "lecture".into(),
        mot_de_passe: MDP.into(),
        role: Role::Consultation,
    };
    e.dossier.creer_utilisateur(&e.admin, &nouveau).unwrap();
    let u = e.dossier.connecter("lecture", MDP).unwrap();
    let (client, banque) = (e.client.clone(), e.banque.clone());
    let releve = Releve {
        ouverture: Montant::ZERO,
        cloture: Montant::new(1),
        lignes: vec![LigneReleve {
            date: jour(3, 5),
            libelle: "x".into(),
            reference: String::new(),
            montant: Montant::new(1),
        }],
    };
    let interdit = |r: Result<(), Erreur>| assert!(matches!(r, Err(Erreur::Interdit(_))), "{r:?}");
    interdit(
        e.dossier
            .enregistrer_tiers(&u, None, &fiche("X"), &[])
            .map(|_| ()),
    );
    interdit(e.dossier.lettrer(&u, &client, &[]).map(|_| ()));
    interdit(e.dossier.lettrer_groupes(&u, &client, &[]));
    interdit(e.dossier.delettrer(&u, 1));
    interdit(
        e.dossier
            .importer_releve(&u, &banque, "x", b"x", &releve)
            .map(|_| ()),
    );
    interdit(e.dossier.annuler_releve(&u, 1));
    interdit(e.dossier.pointer(&u, &banque, &[]).map(|_| ()));
    interdit(e.dossier.depointer(&u, 1));
    interdit(
        e.dossier
            .regler_lecture_releve(&u, &banque, &serde_json::json!({})),
    );
}
