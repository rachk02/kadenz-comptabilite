//! Relecture contradictoire de J8 (banque). Chaque essai affirme le résultat
//! juste : un essai qui échoue prouve un défaut. Données fictives.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::NaiveDate;
use compta_domaine::{Brouillard, CodeExercice, CodeJournal, Ligne, Montant, NumeroCompte, Sens};
use compta_import::{ColonnesMontant, Correspondances, FormatReleve, apercu, lire_releve};
use compta_stockage::{Depot, Dossier, Suivi, Utilisateur, demonstration};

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
    neuf_en(2027)
}

/// Dossier dont le premier exercice est `annee`. Une clôture ne vaut que pour un
/// exercice terminé à l'horloge du poste : les essais de report prennent 2024.
fn neuf_en(annee: i32) -> Essai {
    static SUITE: AtomicU32 = AtomicU32::new(0);
    let racine = std::env::temp_dir().join(format!(
        "compta relecture banque é n° {} {}",
        std::process::id(),
        SUITE.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&racine);
    let depot = Depot::new(&racine);
    let mut nouveau = demonstration::nouveau_dossier("aïcha", MDP).unwrap();
    nouveau.exercice = CodeExercice::nouveau(&annee.to_string()).unwrap();
    nouveau.debut = jour(annee, 1, 1);
    nouveau.fin = jour(annee, 12, 31);
    let mut dossier = depot.creer(&nouveau).unwrap();
    let admin = dossier.connecter("aïcha", MDP).unwrap();
    for (code, libelle) in [("VT", "Ventes"), ("BQ", "Banque"), ("AN", "À-nouveaux")] {
        let code = CodeJournal::nouveau(code).unwrap();
        dossier.enregistrer_journal(&admin, &code, libelle).unwrap();
    }
    Essai {
        dossier,
        admin,
        racine,
    }
}

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

impl Essai {
    fn detail(&self, prefixe: &str) -> NumeroCompte {
        self.dossier
            .comptes(&self.admin)
            .unwrap()
            .into_iter()
            .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
            .unwrap()
            .numero
    }

    fn valider(&mut self, journal: &str, le: NaiveDate, debit: &str, credit: &str, m: i64) {
        let saisie = Brouillard {
            journal: journal.into(),
            date_valeur: Some(le),
            reference_piece: format!("{journal}-{le}"),
            libelle: "Voltania, pièce « é » n°1".into(),
            origine: "saisie".into(),
            auteur: String::new(),
            lignes: vec![
                Ligne::new(self.detail(debit), Sens::Debit, Montant::new(m)),
                Ligne::new(self.detail(credit), Sens::Credit, Montant::new(m)),
            ],
        };
        self.dossier
            .valider(&self.admin, &[saisie], &Suivi::default())
            .unwrap();
    }

    /// Crée 2025 et clôt 2024 : la clôture passe les à-nouveaux.
    fn reporter_2024(&mut self) -> CodeExercice {
        let code = CodeExercice::nouveau("2025").unwrap();
        self.dossier
            .creer_exercice(&self.admin, &code, jour(2025, 1, 1), jour(2025, 12, 31))
            .unwrap();
        for _ in 0..11 {
            self.dossier
                .clore_periode(&self.admin, jour(2025, 1, 15))
                .unwrap();
        }
        let clos = CodeExercice::nouveau("2024").unwrap();
        self.dossier
            .cloturer_exercice(&self.admin, &clos, jour(2025, 1, 15), &Suivi::default())
            .unwrap();
        code
    }

    /// Solde d'un compte à la balance générale 2025, à-nouveaux à part.
    fn solde_2025(&self, exercice: &CodeExercice, compte: &NumeroCompte) -> i64 {
        let an = [CodeJournal::nouveau("AN").unwrap()];
        self.dossier
            .balance_generale(&self.admin, exercice, Some(jour(2025, 1, 31)), &an)
            .unwrap()
            .0[compte]
            .solde
            .unites()
    }

    fn correspondances(&self) -> Correspondances {
        let mut c = Correspondances::default();
        for defaut in ["4111", "7011", "4431"] {
            c.comptes
                .insert((defaut.into(), String::new()), self.detail(defaut));
        }
        c
    }
}

fn format_releve() -> FormatReleve {
    FormatReleve {
        separateur: b';',
        format_date: "%d/%m/%Y".into(),
        date: "Date".into(),
        libelle: "Libellé".into(),
        reference: None,
        montant: ColonnesMontant::DebitCredit {
            debit: "Débit".into(),
            credit: "Crédit".into(),
        },
    }
}

/// 1 000 encaissés en 2024, reportés au 01/01/2025 par la clôture : le
/// compte de banque vaut 1 000 en 2025, pas 2 000.
#[test]
fn etat_de_rapprochement_apres_a_nouveaux() {
    let mut e = neuf_en(2024);
    let banque = e.detail("521");
    e.valider("BQ", jour(2024, 3, 5), "521", "411", 1_000);
    let exercice = e.reporter_2024();
    assert_eq!(e.solde_2025(&exercice, &banque), 1_000);

    let csv = "Date;Libellé;Débit;Crédit\n05/03/2024;Virement;;1000\n";
    let releve = lire_releve(
        csv.as_bytes(),
        &format_releve(),
        Montant::ZERO,
        Montant::new(1_000),
    )
    .unwrap();
    e.dossier
        .importer_releve(&e.admin, &banque, "mars.csv", csv.as_bytes(), &releve)
        .unwrap();
    let etat = e
        .dossier
        .etat_rapprochement(&e.admin, &banque, jour(2025, 1, 31))
        .unwrap();
    assert_eq!(etat.solde_banque, Montant::new(1_000));
    assert_eq!(
        (etat.solde_livres.unites(), etat.ecart.unites()),
        (1_000, 0),
        "à-nouveaux comptés en plus des mouvements qu'ils reportent"
    );
}

/// Même faute sur la balance âgée : une créance reportée reste due une fois.
#[test]
fn balance_agee_apres_a_nouveaux() {
    let mut e = neuf_en(2024);
    let client = e.detail("411");
    e.valider("VT", jour(2024, 3, 5), "411", "701", 1_000);
    let exercice = e.reporter_2024();
    assert_eq!(e.solde_2025(&exercice, &client), 1_000);
    let balance = e
        .dossier
        .balance_agee(&e.admin, "41", jour(2025, 1, 31), &[30, 60, 90])
        .unwrap();
    assert_eq!(
        balance[0].total.unites(),
        1_000,
        "{:?}",
        balance[0].tranches
    );
}

/// Un « ; » non protégé dans le libellé, dernière colonne : la fin du libellé
/// disparaît sans refus.
#[test]
fn champ_en_trop_refuse_ou_garde() {
    let csv = "Date;Débit;Crédit;Libellé\n06/03/2027;200;;Frais; commission « é »\n";
    let lu = lire_releve(
        csv.as_bytes(),
        &format_releve(),
        Montant::new(500),
        Montant::new(300),
    );
    if let Ok(r) = lu {
        assert_eq!(r.lignes[0].libelle, "Frais; commission « é »");
    }
}

/// Un guillemet jamais refermé avale les lignes suivantes ; leur somme nulle
/// laisse passer le contrôle des soldes.
#[test]
fn guillemet_non_ferme_ne_perd_pas_de_lignes() {
    let csv = "Date;Débit;Crédit;Libellé\n\
        06/03/2027;;100;\"SOCIETE VOLT\n\
        07/03/2027;;500;Virement\n\
        08/03/2027;500;;Rejet du virement\n";
    let lu = lire_releve(
        csv.as_bytes(),
        &format_releve(),
        Montant::new(500),
        Montant::new(600),
    );
    if let Ok(r) = lu {
        assert_eq!(r.lignes.len(), 3, "libellé lu : {:?}", r.lignes[0].libelle);
    }
}

/// Le même relevé, fins de ligne changées, entre une seconde fois quand ses
/// mouvements d'un jour se compensent.
#[test]
fn meme_releve_reenregistre_refuse() {
    let mut e = neuf();
    let banque = e.detail("521");
    let unix = "Date;Libellé;Débit;Crédit\n06/03/2027;Virement;;500\n06/03/2027;Rejet;500;\n";
    let windows = unix.replace('\n', "\r\n");
    let lire = |t: &str| {
        lire_releve(
            t.as_bytes(),
            &format_releve(),
            Montant::new(500),
            Montant::new(500),
        )
        .unwrap()
    };
    e.dossier
        .importer_releve(&e.admin, &banque, "a.csv", unix.as_bytes(), &lire(unix))
        .unwrap();
    let second = e.dossier.importer_releve(
        &e.admin,
        &banque,
        "a.csv",
        windows.as_bytes(),
        &lire(&windows),
    );
    assert!(second.is_err(), "relevé importé deux fois");
}

/// Facture dont la ligne de vente (et les autres) revient `fois` fois.
fn facture(fois: usize) -> String {
    let une = "VT;05/01/2027;F-1;4111;;facture F-1 - Sœur Élisabeth n°7;118;0\r\n\
        VT;05/01/2027;F-1;7011;;facture F-1 - Sœur Élisabeth n°7;0;100\r\n\
        VT;05/01/2027;F-1;4431;;facture F-1 - Sœur Élisabeth n°7;0;18\r\n";
    format!("{EN_TETE}{}", une.repeat(fois))
}

/// La confirmation donnée pour deux occurrences ne vaut pas pour trois, dans
/// un autre fichier.
#[test]
fn confirmation_liee_au_contenu_montre() {
    let e = neuf();
    let mut c = e.correspondances();
    let deux = facture(2);
    let vu = apercu(&e.dossier, &e.admin, "j.csv", deux.as_bytes(), &c).unwrap();
    c.pieces_confirmees.insert(vu.pieces[0].piece.cle());
    let trois = facture(3);
    let vu = apercu(&e.dossier, &e.admin, "j.csv", trois.as_bytes(), &c).unwrap();
    assert_eq!(vu.total_debit.unites(), 354);
    assert!(vu.pieces[0].a_confirmer && !vu.importable());
}
