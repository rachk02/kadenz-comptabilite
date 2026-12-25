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
    assert_eq!(presenter(&a, &c).pieces[1].ton, 2);
    c.pieces_confirmees.insert(a.pieces[1].piece.cle());

    let a = apercu(&dossier, &u, "journal.csv", &octets, &c).unwrap();
    assert!(a.importable(), "{:?}", a.empechements());
    assert_eq!(a_faire(&a), "");
    assert_eq!(presenter(&a, &c).pieces[1].etat, "Confirmée");
    assert_eq!(
        presenter(&a, &c).pieces[0].montant,
        "118\u{a0}000",
        "montant de la pièce"
    );
    assert!(resume(&a).starts_with("3 pièces dans le fichier : 3 à écrire, 0 déjà"));
    assert!(question(&a, &c).starts_with("Importer 3 écritures ?"));

    let apercu_avant = a.clone();
    let validees = importer(
        &mut dossier,
        &u,
        "journal.csv",
        &octets,
        &c,
        &Suivi::default(),
    )
    .unwrap();
    let rendu = compte_rendu(&validees, &apercu_avant, "journal.csv");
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
    assert!(presenter(&a, &c).pieces.iter().all(|p| p.ton == 1));
    drop(dossier);
    let _ = fs::remove_dir_all(racine);
}

#[test]
fn un_fichier_abime_dit_la_ligne() {
    let refus = compta_import::lire(b"\xef\xbb\xbfJournal;Date\r\n").unwrap_err();
    assert!(refus.to_string().starts_with("Ligne 1 :"));
}

// Essais de la relecture contradictoire.

fn base(nom: &str) -> (std::path::PathBuf, Dossier, Utilisateur) {
    let racine =
        std::env::temp_dir().join(format!("compta relecture {nom} {}", std::process::id()));
    let _ = fs::remove_dir_all(&racine);
    let mut dossier = Depot::new(&racine)
        .creer(&demonstration::nouveau_dossier("démonstration", MDP).unwrap())
        .unwrap();
    let u = dossier.connecter("démonstration", MDP).unwrap();
    for (code, libelle) in [("VT", "Ventes"), ("EN", "Encaissements")] {
        let code = CodeJournal::nouveau(code).unwrap();
        dossier.enregistrer_journal(&u, &code, libelle).unwrap();
    }
    (racine, dossier, u)
}

fn associer(d: &Dossier, u: &Utilisateur, octets: &[u8]) -> Correspondances {
    let lus = referentiels(d, u).unwrap();
    let mut c = Correspondances::default();
    c.journaux
        .insert("XX".into(), CodeJournal::nouveau("EN").unwrap());
    let a = apercu(d, u, "journal.csv", octets, &c).unwrap();
    for cle in &a.comptes_sans_correspondance {
        let (numero, _) = lus
            .comptes
            .iter()
            .find(|(n, _)| n.starts_with(&cle.0))
            .unwrap();
        c.comptes
            .insert(cle.clone(), NumeroCompte::nouveau(numero).unwrap());
    }
    for p in &apercu(d, u, "journal.csv", octets, &c).unwrap().pieces {
        c.pieces_confirmees.insert(p.piece.cle());
    }
    c
}

fn csv(lignes: &[String]) -> Vec<u8> {
    let mut texte = String::from(EN_TETE);
    for l in lignes {
        texte.push_str(l);
        texte.push_str("\r\n");
    }
    texte.into_bytes()
}

/// Logiciel relancé (correspondances perdues), même fichier : l'écran ne doit
/// pas annoncer des pièces « à écrire ».
#[test]
fn relecture_fichier_deja_importe_sans_correspondances() {
    let (racine, mut d, u) = base("relance");
    let octets = fichier();
    let c = associer(&d, &u, &octets);
    importer(&mut d, &u, "journal.csv", &octets, &c, &Suivi::default()).unwrap();
    let a = apercu(&d, &u, "journal.csv", &octets, &Correspondances::default()).unwrap();
    assert!(a.deja_importe.is_some());
    let etats: Vec<String> = presenter(&a, &Correspondances::default())
        .pieces
        .into_iter()
        .map(|p| p.etat.into())
        .collect();
    let r = resume(&a);
    drop(d);
    let _ = fs::remove_dir_all(racine);
    assert!(r.contains(" 0 à écrire"), "{r} | états : {etats:?}");
}

#[test]
fn relecture_accords_au_singulier() {
    let (racine, d, u) = base("accords");
    let reglement = |jour: &str| {
        [
            format!("VT;{jour}/01/2027;FA-0009;5711;;Règlement FA-0009 - Aïcha (Espèces);500;0"),
            format!("VT;{jour}/01/2027;FA-0009;4111;;Règlement FA-0009 - Aïcha (Espèces);0;500"),
        ]
    };
    let octets = csv(&reglement("05"));
    let c = associer(&d, &u, &octets);
    let a = apercu(&d, &u, "un.csv", &octets, &c).unwrap();
    let q = question(&a, &c);
    drop(d);
    let _ = fs::remove_dir_all(racine);
    assert!(!q.contains("1 écriture ? Ces écritures"), "{q}");
}

/// Des lignes d'un règlement laissées de côté : le compte rendu doit le dire.
#[test]
fn relecture_compte_rendu_des_lignes_ignorees() {
    let (racine, mut d, u) = base("lignes");
    let paire = |montant: u32| {
        [
            format!("VT;05/01/2027;FA-0009;5711;;Règlement FA-0009 - Aïcha (Espèces);{montant};0"),
            format!("VT;05/01/2027;FA-0009;4111;;Règlement FA-0009 - Aïcha (Espèces);0;{montant}"),
        ]
    };
    let premier = csv(&paire(500));
    let c = associer(&d, &u, &premier);
    importer(&mut d, &u, "un.csv", &premier, &c, &Suivi::default()).unwrap();
    let second = csv(&[paire(500), paire(700)].concat());
    let c = associer(&d, &u, &second);
    let a = apercu(&d, &u, "deux.csv", &second, &c).unwrap();
    assert_eq!(a.pieces[0].lignes_ignorees, 2);
    let v = importer(&mut d, &u, "deux.csv", &second, &c, &Suivi::default()).unwrap();
    let rendu = compte_rendu(&v, &a, "deux.csv");
    drop(d);
    let _ = fs::remove_dir_all(racine);
    assert!(rendu.iter().any(|p| p.contains("ligne")), "{rendu:?}");
}

/// « Annuler » pressé au dernier pas : l'import se fait quand même.
#[test]
fn relecture_annuler_au_dernier_pas() {
    let (racine, mut d, u) = base("annuler");
    let octets = fichier();
    let c = associer(&d, &u, &octets);
    let arret = AtomicBool::new(false);
    let avancement = |fait: u64, total: u64| {
        if fait + 1 == total {
            arret.store(true, Ordering::Relaxed);
        }
    };
    let suivi = Suivi {
        arret: Some(&arret),
        avancement: Some(&avancement),
    };
    let r = importer(&mut d, &u, "journal.csv", &octets, &c, &suivi);
    let rendu = r.as_ref().map(|v| v.len());
    let ok = r.is_ok();
    let dit = format!("{rendu:?}");
    drop(d);
    let _ = fs::remove_dir_all(racine);
    assert!(!ok || dit.to_lowercase().contains("annul"), "{dit}");
}

/// Gros fichier : la préparation de l'écran, faite par le fil de travail, reste
/// proportionnelle au fichier.
#[test]
fn relecture_gros_fichier() {
    let (racine, mut d, u) = base("gros");
    let mut lignes = Vec::new();
    for i in 0..20_000 {
        // Hors exercice : chaque pièce est refusée.
        lignes.push(format!(
            "VT;05/01/2019;FA-{i:05};4111;;Facture FA-{i:05};1000;0"
        ));
        lignes.push(format!(
            "VT;05/01/2019;FA-{i:05};7011;;Facture FA-{i:05};0;1000"
        ));
    }
    let octets = csv(&lignes);
    let c = associer(&d, &u, &fichier());
    let t = std::time::Instant::now();
    let a = apercu(&d, &u, "gros.csv", &octets, &c).unwrap();
    let calcul = t.elapsed();
    let t = std::time::Instant::now();
    let p = presenter(&a, &c);
    let preparation = t.elapsed();
    println!(
        "pièces {}, refus {}, aperçu {calcul:?}, préparation {preparation:?}",
        p.pieces.len(),
        a.refus.len()
    );
    println!("{:?}", p.motifs);
    assert!(p.motifs[0].contains("05/01/2019"), "{:?}", p.motifs);
    let t = std::time::Instant::now();
    let _ = importer(&mut d, &u, "gros.csv", &octets, &c, &Suivi::default());
    println!("import refusé en {:?}", t.elapsed());
    drop(d);
    let _ = fs::remove_dir_all(racine);
    assert!(preparation.as_secs() < 3, "préparation : {preparation:?}");
}
