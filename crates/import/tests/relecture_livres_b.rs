//! Relecture contradictoire B de l'import Kadenz. Chaque essai affirme le
//! comportement attendu : un échec prouve le défaut. Données fictives.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use compta_domaine::{CodeExercice, CodeJournal, Montant, NumeroCompte};
use compta_import::{Correspondances, ErreurImport, apercu, importer};
use compta_stockage::{Depot, Dossier, Filtre, Suivi, Utilisateur, demonstration};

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
        "compta relecture b é ç {} {}",
        std::process::id(),
        SUITE.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&racine);
    let depot = Depot::new(&racine);
    let mut dossier = depot
        .creer(&demonstration::nouveau_dossier("aïcha", MDP).unwrap())
        .unwrap();
    let admin = dossier.connecter("aïcha", MDP).unwrap();
    for (code, libelle) in [
        ("VT", "Ventes"),
        ("VE", "Ventes bis"),
        ("EN", "Encaissements"),
    ] {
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
    fn correspondances(&self) -> Correspondances {
        let comptes = self.dossier.comptes(&self.admin).unwrap();
        let mut c = Correspondances::default();
        for defaut in ["4111", "7011", "4431", "5711"] {
            let cible: NumeroCompte = comptes
                .iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(defaut))
                .unwrap()
                .numero
                .clone();
            c.comptes.insert((defaut.into(), String::new()), cible);
        }
        c
    }

    fn importer(&mut self, nom: &str, texte: &str) -> Result<usize, ErreurImport> {
        let c = self.correspondances();
        importer(
            &mut self.dossier,
            &self.admin,
            nom,
            texte.as_bytes(),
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

fn facture(journal: &str, numero: &str, client: &str, ht: i64, tva: i64) -> String {
    let l = format!("facture {numero} - {client}");
    format!(
        "{journal};05/01/2027;{numero};4111;;{l};{};0\r\n\
         {journal};05/01/2027;{numero};7011;;{l};0;{ht}\r\n\
         {journal};05/01/2027;{numero};4431;;{l};0;{tva}\r\n",
        ht + tva
    )
}

fn reglement(numero: &str, montant: i64) -> String {
    let l = format!("Règlement {numero} - Sœur Élisabeth (Espèce)");
    format!(
        "EN;10/01/2027;{numero};5711;;{l};{montant};0\r\n\
         EN;10/01/2027;{numero};4111;;{l};0;{montant}\r\n"
    )
}

/// D1. Export refait après un second règlement du même jour (autre montant,
/// même facture, même mode) : la clé ignore les montants.
#[test]
fn second_reglement_du_meme_jour_n_est_pas_un_doublon() {
    let mut e = neuf();
    let premier = reglement("F-1", 100_000);
    let second = reglement("F-1", 40_000);
    e.importer("a.csv", &format!("{EN_TETE}{premier}")).unwrap();
    let r = e.importer("b.csv", &format!("{EN_TETE}{premier}{second}"));
    assert_eq!(e.total(), Montant::new(140_000), "40 000 absents : {r:?}");
}

/// D2 bis. Fichier coupé entre deux pièces : accepté, puis le fichier entier
/// est refusé.
#[test]
fn fichier_complet_apres_un_fichier_coupe() {
    let mut e = neuf();
    let f1 = facture("VT", "F-1", "Kaboré", 100_000, 18_000);
    let f2 = facture("VT", "F-2", "Kaboré", 500_000, 90_000);
    e.importer("j.csv", &format!("{EN_TETE}{f1}")).unwrap();
    let r = e.importer("j.csv", &format!("{EN_TETE}{f1}{f2}"));
    assert_eq!(e.total(), Montant::new(708_000), "F-2 bloquée : {r:?}");
}

/// D2. Export provisoire puis export du même mois complété : aucune des
/// écritures neuves ne peut entrer.
#[test]
fn export_final_apres_un_provisoire() {
    let mut e = neuf();
    let f1 = facture("VT", "F-1", "Kaboré", 100_000, 18_000);
    let f2 = facture("VT", "F-2", "Kaboré", 500_000, 90_000);
    // Décision de la direction : un export provisoire est refusé.
    let refus = e.importer("journal-2027-01-provisoire.csv", &format!("{EN_TETE}{f1}"));
    assert!(refus.is_err(), "{refus:?}");
    let r = e.importer("journal-2027-01.csv", &format!("{EN_TETE}{f1}{f2}"));
    assert_eq!(
        e.total(),
        Montant::new(708_000),
        "F-2 absente des livres : {r:?}"
    );
}

/// D3. La même facture deux fois dans un fichier (deux exports recollés).
#[test]
fn facture_en_double_dans_un_fichier() {
    let mut e = neuf();
    let f = facture("VT", "F-1", "Kaboré", 100_000, 18_000);
    let _ = e.importer("colle.csv", &format!("{EN_TETE}{f}{f}"));
    assert!(
        e.total() <= Montant::new(118_000),
        "ventes et TVA doublées : total {:?}",
        e.total()
    );
}

/// D4. Code de journal changé dans Kadenz (VT devient VE) entre deux exports.
#[test]
fn meme_facture_sous_un_autre_code_de_journal() {
    let mut e = neuf();
    let a = format!(
        "{EN_TETE}{}",
        facture("VT", "F-1", "Kaboré", 100_000, 18_000)
    );
    let b = format!(
        "{EN_TETE}{}",
        facture("VE", "F-1", "Kaboré", 100_000, 18_000)
    );
    e.importer("a.csv", &a).unwrap();
    let _ = e.importer("b.csv", &b);
    assert_eq!(
        e.total(),
        Montant::new(118_000),
        "facture comptée deux fois"
    );
}

/// D5. Nom de client avec un caractère que Kadenz exporte tel quel : tout le
/// fichier est refusé, sans correspondance possible.
#[test]
fn nom_de_client_avec_caractere_invisible() {
    let e = neuf();
    let c = e.correspondances();
    let mut refuses = Vec::new();
    for (cas, client) in [
        ("tabulation", "Kaboré\tBTP"),
        ("retour à la ligne", "\"Kaboré\nBTP\""),
        ("trait d'union conditionnel", "Kabo\u{ad}ré"),
    ] {
        // Le champ entier est entre guillemets quand il contient un saut.
        let texte = if client.starts_with('"') {
            let nu = client.trim_matches('"');
            let t = facture("VT", "F-1", "X", 100, 18);
            t.replace("facture F-1 - X", &format!("\"facture F-1 - {nu}\""))
        } else {
            facture("VT", "F-1", client, 100, 18)
        };
        let texte = format!("{EN_TETE}{texte}");
        let vu = apercu(&e.dossier, &e.admin, "j.csv", texte.as_bytes(), &c).unwrap();
        if !vu.importable() {
            refuses.push(format!("{cas} : {}", vu.empechements()[0]));
        }
    }
    assert!(refuses.is_empty(), "{refuses:#?}");
}

/// D6. Copie renommée par Windows ou le navigateur.
#[test]
fn provisoire_reconnu_apres_copie() {
    let e = neuf();
    let texte = format!("{EN_TETE}{}", reglement("F-1", 7));
    let nom = "journal-2027-01-provisoire (1).csv";
    let c = e.correspondances();
    let vu = apercu(&e.dossier, &e.admin, nom, texte.as_bytes(), &c).unwrap();
    assert!(vu.provisoire, "la mention provisoire est perdue");
}
