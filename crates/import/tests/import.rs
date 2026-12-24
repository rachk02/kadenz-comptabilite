//! Import d'un export Kadenz fictif dans un vrai dossier chiffré.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use compta_domaine::{CodeExercice, CodeJournal, Montant, NumeroCompte};
use compta_import::{Correspondances, ErreurImport, apercu, importer, lire};
use compta_stockage::{
    Depot, Dossier, Filtre, Suivi, Utilisateur, demonstration, empreinte_fichier,
};

const MDP: &str = "mot de passe d'essai é€";
const EN_TETE: &str = "\u{feff}Journal;Date;Pièce;Compte;Compte tiers;Libellé;Débit;Crédit\r\n";

struct Essai {
    dossier: Dossier,
    admin: Utilisateur,
    racine: PathBuf,
}

impl Drop for Essai {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.racine);
    }
}

fn neuf() -> Essai {
    static SUITE: AtomicU32 = AtomicU32::new(0);
    let racine = std::env::temp_dir().join(format!(
        "compta import é ç œ n° {} {}",
        std::process::id(),
        SUITE.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&racine);
    let depot = Depot::new(&racine);
    let mut dossier = depot
        .creer(&demonstration::nouveau_dossier("aïcha", MDP).unwrap())
        .unwrap();
    let admin = dossier.connecter("aïcha", MDP).unwrap();
    for (code, libelle) in [("VT", "Ventes"), ("EN", "Encaissements")] {
        let code = CodeJournal::nouveau(code).unwrap();
        dossier.enregistrer_journal(&admin, &code, libelle).unwrap();
    }
    Essai {
        dossier,
        admin,
        racine,
    }
}

impl Essai {
    /// Les comptes par défaut de la spécification, vers le premier compte
    /// imputable du plan qui les prolonge.
    fn correspondances(&self) -> Correspondances {
        let comptes = self.dossier.comptes(&self.admin).unwrap();
        let mut c = Correspondances::default();
        for defaut in ["4111", "7011", "4431", "5711"] {
            let cible: NumeroCompte = comptes
                .iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(defaut))
                .unwrap_or_else(|| panic!("aucun compte imputable sous {defaut}"))
                .numero
                .clone();
            c.comptes.insert((defaut.into(), String::new()), cible);
        }
        c
    }

    fn importer(&mut self, octets: &[u8]) -> Result<usize, ErreurImport> {
        let c = self.correspondances();
        importer(
            &mut self.dossier,
            &self.admin,
            "journal-2027.csv",
            octets,
            &c,
            &Suivi::default(),
        )
        .map(|v| v.len())
    }

    fn total(&self) -> Montant {
        let filtre = Filtre {
            exercice: Some(CodeExercice::nouveau("2027").unwrap()),
            ..Filtre::default()
        };
        let balance = self.dossier.balance(&self.admin, &filtre).unwrap();
        balance.totaux().unwrap().debit
    }
}

fn facture(jour: &str, numero: &str, ht: i64, tva: i64) -> String {
    let libelle = format!("facture {numero} - Sœur Élisabeth n°7 «€» ç è\u{a0}à");
    let ttc = ht + tva;
    format!(
        "VT;{jour};{numero};4111;;{libelle};{ttc};0\r\n\
         VT;{jour};{numero};7011;;{libelle};0;{ht}\r\n\
         VT;{jour};{numero};4431;;{libelle};0;{tva}\r\n"
    )
}

fn reglement(jour: &str, numero: &str, montant: i64) -> String {
    let libelle = format!("\"Règlement {numero} - Kaboré ; \"\"BTP\"\" (Espèce)\"");
    format!(
        "EN;{jour};{numero};5711;;{libelle};{montant};0\r\n\
         EN;{jour};{numero};4111;;{libelle};0;{montant}\r\n"
    )
}

/// Douze mois : une facture et son règlement en deux fois. Rend le fichier et
/// le total des débits.
fn annee() -> (Vec<u8>, i64) {
    let mut s = String::from(EN_TETE);
    let mut total = 0;
    for mois in 1..=12 {
        let numero = format!("F2027-{mois:02}-0001");
        let (ht, tva) = (10_000 * mois, 100 * mois);
        s += &facture(&format!("05/{mois:02}/2027"), &numero, ht, tva);
        s += &reglement(&format!("10/{mois:02}/2027"), &numero, ht);
        s += &reglement(&format!("20/{mois:02}/2027"), &numero, tva);
        total += 2 * (ht + tva);
    }
    (s.into_bytes(), total)
}

#[test]
fn une_annee_sans_ecart_puis_aucun_doublon() {
    let mut e = neuf();
    let (octets, total) = annee();
    assert_eq!(e.importer(&octets).unwrap(), 36);
    assert_eq!(e.total(), Montant::new(total));
    let (nom, garde) = e
        .dossier
        .fichier_importe(&e.admin, &empreinte_fichier(&octets))
        .unwrap()
        .unwrap();
    assert_eq!((nom.as_str(), garde), ("journal-2027.csv", octets.clone()));
    let premiere = e.dossier.ecritures_apres(&e.admin, 0, 1).unwrap();
    assert!(premiere[0].donnees().libelle.contains("«€» ç è\u{a0}à"));

    // Le même fichier.
    let refus = e.importer(&octets).unwrap_err().to_string();
    assert!(refus.contains("déjà été importé"), "{refus}");
    // Un autre fichier qui reprend une pièce, avec une neuve : la connue est
    // ignorée, la neuve entre.
    let autre = format!(
        "{EN_TETE}{}{}",
        facture("05/01/2027", "F2027-01-0001", 10_000, 100),
        facture("06/01/2027", "F2027-01-0002", 1, 1),
    );
    let c = e.correspondances();
    let vu = apercu(&e.dossier, &e.admin, "j.csv", autre.as_bytes(), &c).unwrap();
    let ignorees: Vec<bool> = vu.pieces.iter().map(|p| p.deja_presente).collect();
    assert_eq!(ignorees, [true, false]);
    assert_eq!(e.importer(autre.as_bytes()).unwrap(), 1);
    assert_eq!(e.total(), Montant::new(total + 2));
    // Un autre règlement de la même facture n'est pas un doublon.
    let suite = format!("{EN_TETE}{}", reglement("25/01/2027", "F2027-01-0001", 7));
    assert_eq!(e.importer(suite.as_bytes()).unwrap(), 1);
    let verification = e.dossier.verifier(&e.admin, &Suivi::default()).unwrap();
    assert_eq!(verification.rang, 38);
}

#[test]
fn fichier_abime_refuse_a_la_bonne_ligne() {
    let bon = format!("{EN_TETE}{}", facture("05/01/2027", "F-1", 100, 18));
    assert_eq!(lire(bon.as_bytes()).unwrap()[0].lignes[2].ligne, 4);
    let cas: Vec<(Vec<u8>, u64)> = vec![
        (bon.as_bytes()[3..].to_vec(), 1),
        (bon.replace("Libellé", "Objet").into_bytes(), 1),
        (bon.as_bytes()[..bon.len() - 6].to_vec(), 4),
        (bon.replace(";0;100\r\n", "\r\n").into_bytes(), 3),
        (
            bon.replace("05/01/2027;F-1;7011", "5/1/2027;F-1;7011")
                .into_bytes(),
            3,
        ),
        (bon.replace(";0;18", ";0;+18").into_bytes(), 4),
        (bon.replace(";0;18", ";0;0").into_bytes(), 4),
        (bon.replace(";0;18", ";0;19").into_bytes(), 2),
        (bon.replace(";7011;", ";;").into_bytes(), 3),
        (bon.replacen("VT;05", "VT;\"05", 2).into_bytes(), 2),
    ];
    for (i, (octets, ligne)) in cas.iter().enumerate() {
        let refus = lire(octets).unwrap_err();
        assert_eq!(refus.ligne, Some(*ligne), "cas {i} : {refus}");
    }
    let mut latin1 = bon.into_bytes();
    let position = latin1.len() - 8;
    latin1[position] = 0xe9;
    assert_eq!(lire(&latin1).unwrap_err().ligne, Some(4));
}

#[test]
fn apercu_des_correspondances_sans_rien_ecrire() {
    let mut e = neuf();
    let texte = format!("{EN_TETE}{}", facture("05/01/2027", "F-1", 100, 18))
        .replace("VT;", "VE;")
        .replace(";4111;;", ";4111;CLI-7;");
    let octets = texte.as_bytes();
    let mut c = e.correspondances();
    let vu = apercu(&e.dossier, &e.admin, "j.csv", octets, &c).unwrap();
    assert!(!vu.provisoire && !vu.importable());
    assert_eq!(vu.total_debit, Montant::new(118));
    assert_eq!(vu.total_credit, Montant::new(118));
    assert!(vu.journaux_absents.contains("VE"));
    let tiers = ("4111".to_string(), "CLI-7".to_string());
    assert!(vu.comptes_sans_correspondance.contains(&tiers));

    let client = c.comptes[&("4111".to_string(), String::new())].clone();
    c.comptes.insert(tiers, client);
    c.journaux
        .insert("VE".into(), CodeJournal::nouveau("VT").unwrap());
    let vu = apercu(&e.dossier, &e.admin, "j.csv", octets, &c).unwrap();
    assert!(vu.importable(), "{:?}", vu.empechements());
    assert_eq!(e.total(), Montant::ZERO);
    let v = importer(
        &mut e.dossier,
        &e.admin,
        "j.csv",
        octets,
        &c,
        &Suivi::default(),
    )
    .unwrap();
    assert_eq!(v[0].donnees().journal.as_str(), "VT");
}

#[test]
fn lignes_repetees_signalees_et_facture_a_confirmer() {
    let e = neuf();
    let facture = facture("05/01/2027", "F-1", 100, 18);
    let reglement = reglement("06/01/2027", "F-1", 50);
    let c = e.correspondances();
    let double = format!("{EN_TETE}{facture}{reglement}{reglement}");
    let vu = apercu(&e.dossier, &e.admin, "j.csv", double.as_bytes(), &c).unwrap();
    assert!(vu.importable());
    let repetees: Vec<bool> = vu.pieces.iter().map(|p| p.lignes_repetees).collect();
    assert_eq!(repetees, [false, true]);
}

/// Une facture à ligne répétée s'importe après confirmation de cette pièce
/// seulement ; déjà enregistrée, elle reste ignorée.
#[test]
fn facture_a_lignes_identiques_confirmee_piece_par_piece() {
    let mut e = neuf();
    let deux = format!(
        "{EN_TETE}{}{}{}{}",
        facture("05/01/2027", "F-1", 100, 18),
        facture("05/01/2027", "F-1", 100, 18),
        facture("06/01/2027", "F-2", 100, 18),
        facture("06/01/2027", "F-2", 100, 18),
    );
    let mut c = e.correspondances();
    let voir = |e: &Essai, c: &Correspondances| {
        apercu(&e.dossier, &e.admin, "j.csv", deux.as_bytes(), c).unwrap()
    };
    let vu = voir(&e, &c);
    assert!(!vu.importable());
    assert!(vu.pieces.iter().all(|p| p.a_confirmer));
    c.pieces_confirmees.insert(vu.pieces[0].piece.cle());
    let vu = voir(&e, &c);
    assert_eq!(
        vu.pieces.iter().map(|p| p.a_confirmer).collect::<Vec<_>>(),
        [false, true]
    );
    assert!(!vu.importable());
    assert!(e.importer(deux.as_bytes()).is_err());
    assert_eq!(e.total(), Montant::ZERO);
    c.pieces_confirmees.insert(vu.pieces[1].piece.cle());
    let suivi = Suivi::default();
    let n = importer(
        &mut e.dossier,
        &e.admin,
        "j.csv",
        deux.as_bytes(),
        &c,
        &suivi,
    )
    .unwrap();
    assert_eq!(n.len(), 2);
    assert_eq!(e.total(), Montant::new(472));
    let refait = format!("{deux}{}", reglement("07/01/2027", "F-1", 50));
    c.pieces_confirmees.clear();
    let vu = apercu(&e.dossier, &e.admin, "j.csv", refait.as_bytes(), &c).unwrap();
    assert!(vu.importable());
    assert!(vu.pieces[0].deja_presente && !vu.pieces[0].a_confirmer);
}

/// Un second règlement identique, ajouté entre deux exports, entre une fois.
#[test]
fn second_reglement_identique_d_un_export_refait() {
    let mut e = neuf();
    let r = reglement("06/01/2027", "F-1", 50);
    assert_eq!(e.importer(format!("{EN_TETE}{r}").as_bytes()).unwrap(), 1);
    let deux = format!("{EN_TETE}{r}{r}");
    assert_eq!(e.importer(deux.as_bytes()).unwrap(), 1);
    assert_eq!(e.total(), Montant::new(100));
}
