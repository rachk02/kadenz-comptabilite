use super::*;
use crate::Modele;

fn modele(e: &Essai, nom: &str) -> Modele {
    let saisie = e.saisie("ignorée", 125_000);
    Modele {
        id: 0,
        nom: nom.into(),
        journal: saisie.journal,
        libelle: saisie.libelle,
        origine: saisie.origine,
        lignes: saisie.lignes,
    }
}

#[test]
fn un_modele_se_garde_se_renomme_et_se_supprime() {
    let mut e = Essai::neuf();
    let loyer = modele(&e, "  Loyer de l'atelier « Sœur » n°1 € ");
    let id = e.dossier.creer_modele(&e.admin, &loyer).unwrap();
    let abonnement = modele(&e, "Électricité");
    e.dossier.creer_modele(&e.admin, &abonnement).unwrap();
    // Même nom à la casse et aux accents près, nom vide, sans ligne : refusés.
    for faux in [
        modele(&e, "électricite"),
        modele(&e, "  "),
        Modele {
            lignes: Vec::new(),
            ..modele(&e, "Vide")
        },
    ] {
        assert!(e.dossier.creer_modele(&e.admin, &faux).is_err());
    }
    let lus = e.dossier.modeles(&e.admin).unwrap();
    assert_eq!(
        lus.iter().map(|m| m.nom.as_str()).collect::<Vec<_>>(),
        ["Électricité", "Loyer de l'atelier « Sœur » n°1 €"]
    );
    assert_eq!(lus[1].lignes, loyer.lignes);
    assert_eq!(lus[1].libelle, loyer.libelle);
    assert!(
        e.dossier
            .renommer_modele(&e.admin, id, "ELECTRICITE")
            .is_err()
    );
    e.dossier.renommer_modele(&e.admin, id, "Loyer").unwrap();
    e.dossier.supprimer_modele(&e.admin, id).unwrap();
    assert!(e.dossier.supprimer_modele(&e.admin, id).is_err());
    assert_eq!(e.dossier.modeles(&e.admin).unwrap().len(), 1);
    // Aucune écriture n'est passée.
    assert_eq!(e.verifier(), 0);
}

/// Un dossier au schéma 4, rempli, passe au schéma courant sans rien perdre.
#[test]
fn un_dossier_au_schema_4_recoit_les_modeles() {
    let mut e = Essai::neuf();
    e.valider("FAC-1", 100);
    let identifiant = e.dossier.identifiant().to_owned();
    let conn = e.brute();
    conn.execute_batch(
        "DROP TABLE ventilation_smt; DROP TABLE piece_jointe; DROP TABLE modele_ligne; DROP TABLE modele_ecriture; PRAGMA user_version = 4;",
    )
    .unwrap();
    drop(conn);
    e.dossier.fermer().unwrap();
    let mut d = e.depot.ouvrir(&identifiant).unwrap();
    let admin = d.connecter("aïcha", MDP).unwrap();
    assert!(d.modeles(&admin).unwrap().is_empty());
    assert_eq!(d.verifier(&admin, &Suivi::default()).unwrap().rang, 1);
}
