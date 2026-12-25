//! Textes de l'écran sur un dossier chiffré fictif (Voltania Génie Électrique SARL).

use std::fs;

use compta_stockage::{Depot, demonstration};

use super::*;

const MDP: &str = "Mot-de-passe d'essai é1";
const EN_TETE: &str = "\u{feff}Journal;Date;Pièce;Compte;Compte tiers;Libellé;Débit;Crédit\r\n";

/// Une facture, une facture à ligne répétée et son règlement, dans un journal
/// que le dossier n'a pas sous ce code.
fn fichier() -> Vec<u8> {
    let lignes = [
        "VT;05/01/2027;FA-0001;4111;;Facture FA-0001 - Société Étoile (œuvre n° 1);118000;0",
        "VT;05/01/2027;FA-0001;7011;;Facture FA-0001 - Société Étoile (œuvre n° 1);0;100000",
        "VT;05/01/2027;FA-0001;4431;;Facture FA-0001 - Société Étoile (œuvre n° 1);0;18000",
        "VT;06/01/2027;FA-0002;4111;C001;Facture FA-0002 - Aïcha;2000;0",
        "VT;06/01/2027;FA-0002;7011;;Facture FA-0002 - Aïcha;0;1000",
        "VT;06/01/2027;FA-0002;7011;;Facture FA-0002 - Aïcha;0;1000",
        "XX;07/01/2027;FA-0001;5711;;Règlement FA-0001 - Société Étoile (Espèces);118000;0",
        "XX;07/01/2027;FA-0001;4111;;Règlement FA-0001 - Société Étoile (Espèces);0;118000",
    ];
    let mut texte = String::from(EN_TETE);
    for l in lignes {
        texte.push_str(l);
        texte.push_str("\r\n");
    }
    texte.into_bytes()
}

#[test]
fn de_l_apercu_au_compte_rendu() {
    let racine = std::env::temp_dir().join(format!("compta écran import é {}", std::process::id()));
    let _ = fs::remove_dir_all(&racine);
    let depot = Depot::new(&racine);
    let mut dossier = depot
        .creer(&demonstration::nouveau_dossier("démonstration", MDP).unwrap())
        .unwrap();
    let u = dossier.connecter("démonstration", MDP).unwrap();
    for (code, libelle) in [("VT", "Ventes"), ("EN", "Encaissements")] {
        let code = CodeJournal::nouveau(code).unwrap();
        dossier.enregistrer_journal(&u, &code, libelle).unwrap();
    }
    let lus = referentiels(&dossier, &u).unwrap();
    assert!(lus.peut_valider);
    let octets = fichier();
    let mut c = Correspondances::default();

    let a = apercu(&dossier, &u, "journal.csv", &octets, &c).unwrap();
    assert!(!a.importable());
    let faire = a_faire(&a);
    assert!(faire.contains("1 compte à faire correspondre"), "{faire}");
    assert!(faire.contains("1 journal"), "{faire}");
    assert!(faire.contains("1 pièce à confirmer"), "{faire}");
    // Correspondances et confirmations ne sont pas des motifs de refus.
    assert!(motifs(&a).is_empty(), "{:?}", motifs(&a));

    for cle in &a.comptes_sans_correspondance {
        let (numero, _) = lus
            .comptes
            .iter()
            .find(|(n, _)| n.starts_with(&cle.0))
            .unwrap();
        assert!(ligne_compte(cle, numero, &lus).retenu);
        assert!(!ligne_compte(cle, "411", &lus).retenu);
        c.comptes
            .insert(cle.clone(), NumeroCompte::nouveau(numero).unwrap());
    }
    c.journaux
        .insert("XX".into(), CodeJournal::nouveau("EN").unwrap());
    let a = apercu(&dossier, &u, "journal.csv", &octets, &c).unwrap();
    assert_eq!(a_confirmer(&a), 1);
    assert_eq!(ligne_piece(&a, &a.pieces[1]).ton, 2);
    c.pieces_confirmees.insert(a.pieces[1].piece.cle());

    let a = apercu(&dossier, &u, "journal.csv", &octets, &c).unwrap();
    assert!(a.importable(), "{:?}", a.empechements());
    assert_eq!(a_faire(&a), "");
    assert_eq!(ligne_piece(&a, &a.pieces[1]).etat, "Confirmée");
    assert_eq!(
        ligne_piece(&a, &a.pieces[0]).montant,
        "118\u{a0}000",
        "montant de la pièce"
    );
    assert!(resume(&a).starts_with("3 pièces dans le fichier : 3 à écrire, 0 déjà"));
    assert!(question(&a).starts_with("Importer 3 écritures ?"));

    let validees = importer(
        &mut dossier,
        &u,
        "journal.csv",
        &octets,
        &c,
        &Suivi::default(),
    )
    .unwrap();
    let rendu = compte_rendu(&validees, 3, "journal.csv");
    assert_eq!(rendu[0], "3 écritures validées et numérotées.");
    assert!(
        rendu
            .iter()
            .any(|p| p == "Journal VT, exercice 2027 : numéros 1 à 2."),
        "{rendu:?}"
    );

    // Le même fichier : refusé en le disant, et chaque pièce marquée.
    let a = apercu(&dossier, &u, "journal.csv", &octets, &c).unwrap();
    assert!(!a.importable());
    let motif = &motifs(&a)[0];
    assert!(
        motif.starts_with("Ce fichier a déjà été importé le "),
        "{motif}"
    );
    assert!(motif.contains(" à ") && !motif.contains('T'), "{motif}");
    assert_eq!(a_faire(&a), "");
    assert!(a.pieces.iter().all(|p| ligne_piece(&a, p).ton == 1));
    drop(dossier);
    let _ = fs::remove_dir_all(racine);
}

#[test]
fn un_fichier_abime_dit_la_ligne() {
    let refus = compta_import::lire(b"\xef\xbb\xbfJournal;Date\r\n").unwrap_err();
    assert!(refus.to_string().starts_with("Ligne 1 :"));
}
