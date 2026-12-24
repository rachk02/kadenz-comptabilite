//! Relecture contradictoire de la saisie (J5). Ces essais échouent tant que les
//! défauts qu'ils montrent ne sont pas corrigés. Dossier fictif, pilote debug.
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use compta_domaine::{Brouillard, CodeExercice, Ligne, Monnaie, Montant, NumeroCompte, Pays, Sens};
use compta_stockage::{
    Depot, Dossier, Fiche, NouveauDossier, NouvelUtilisateur, Role, Systeme, Utilisateur,
};

const MDP: &str = "essai-voltania-2027";
const SAISIR: &str = "clic 120 130";
const BROUILLARD: &str = "clic 120 164";

struct Essai {
    racine: PathBuf,
    identifiant: String,
    comptes: Vec<String>,
}

impl Essai {
    fn depot(&self) -> Depot {
        Depot::new(self.racine.join("donnees"))
    }

    fn ouvrir(&self) -> (Dossier, Utilisateur) {
        let mut d = self.depot().ouvrir(&self.identifiant).unwrap();
        let u = d.connecter("essai", MDP).unwrap();
        (d, u)
    }

    fn nouveau(nom: &str) -> Essai {
        let racine =
            std::env::temp_dir().join(format!("compta relecture é {nom} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        std::fs::create_dir_all(racine.join("donnees")).unwrap();
        std::fs::create_dir_all(racine.join("pilote")).unwrap();
        std::fs::write(
            racine.join("donnees").join("affichage.json"),
            r#"{"mode":1,"animations":false,"couleur":0,"navigation":1}"#,
        )
        .unwrap();
        let mut essai = Essai {
            racine,
            identifiant: String::new(),
            comptes: Vec::new(),
        };
        let monnaie = Monnaie::nouvelle("XOF", "F CFA").unwrap();
        let dossier = essai
            .depot()
            .creer(&NouveauDossier {
                fiche: Fiche {
                    raison_sociale: "Voltania Génie Électrique SARL".into(),
                    forme_juridique: "SARL".into(),
                    adresse: String::new(),
                    immatriculation: String::new(),
                    numero_fiscal: String::new(),
                },
                pays: Pays::nouveau("BF", "Burkina Faso", monnaie).unwrap(),
                systeme: Systeme::Normal,
                exercice: CodeExercice::nouveau("2027").unwrap(),
                debut: NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
                fin: NaiveDate::from_ymd_opt(2027, 12, 31).unwrap(),
                administrateur: NouvelUtilisateur {
                    nom_complet: "Administratrice d'essai".into(),
                    identifiant: "essai".into(),
                    mot_de_passe: MDP.into(),
                    role: Role::Administrateur,
                },
            })
            .unwrap();
        essai.identifiant = dossier.identifiant().to_string();
        drop(dossier);
        let (d, u) = essai.ouvrir();
        essai.comptes = d
            .comptes(&u)
            .unwrap()
            .into_iter()
            .filter(|c| c.detail && !c.ferme)
            .map(|c| c.numero.as_str().to_string())
            .step_by(37)
            .collect();
        essai
    }

    /// Un brouillard équilibré de 1 000 au brouillard.
    fn brouillard_de_mille(&self) {
        let ligne = |i: usize, sens| {
            Ligne::new(
                NumeroCompte::nouveau(&self.comptes[i]).unwrap(),
                sens,
                Montant::new(1000),
            )
        };
        let (mut d, u) = self.ouvrir();
        d.enregistrer_brouillon(
            &u,
            None,
            &Brouillard {
                journal: "OD".into(),
                date_valeur: NaiveDate::from_ymd_opt(2027, 3, 1),
                reference_piece: "OD-001".into(),
                libelle: "Pièce d'essai".into(),
                origine: "Essai".into(),
                lignes: vec![ligne(0, Sens::Debit), ligne(1, Sens::Credit)],
                ..Brouillard::default()
            },
        )
        .unwrap();
    }

    /// Connexion au clavier, puis les gestes donnés, puis la fermeture.
    fn piloter(&self, gestes: &[String]) {
        let pilote = self.racine.join("pilote");
        let mut ordres: Vec<String> = [
            "taille 1200 791",
            "dessin 250",
            "attendre 3000",
            "texte essai",
            "touche Tab",
        ]
        .map(String::from)
        .into();
        ordres.push(format!("texte {MDP}"));
        ordres.push("touche Entree".into());
        ordres.push("attendre 5000".into());
        ordres.extend_from_slice(gestes);
        ordres.push("image fin".into());
        ordres.push("fin".into());
        std::fs::write(pilote.join("ordres.txt"), ordres.join("\n") + "\n").unwrap();
        let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
            .env("COMPTA_DONNEES", self.racine.join("donnees"))
            .env("COMPTA_ESSAI_PILOTE", &pilote)
            .env_remove("COMPTA_ESSAI_PAGE")
            .spawn()
            .unwrap();
        let depart = Instant::now();
        while enfant.try_wait().unwrap().is_none() {
            if depart.elapsed() > Duration::from_secs(600) {
                let _ = enfant.kill();
                panic!("le pilote n'a pas fini en 10 minutes");
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Montants des écritures validées, puis des brouillards.
    fn relire(&self) -> (Vec<Vec<i64>>, Vec<Vec<i64>>) {
        let (d, u) = self.ouvrir();
        let montants = |l: &[Ligne]| l.iter().map(|l| l.montant.unites()).collect::<Vec<_>>();
        let validees = d
            .ecritures_apres(&u, 0, 10)
            .unwrap()
            .iter()
            .map(|e| montants(&e.donnees().lignes))
            .collect();
        let brouillards = d
            .brouillons(&u, 0, 10)
            .unwrap()
            .lignes
            .iter()
            .map(|b| montants(&b.1.lignes))
            .collect();
        (validees, brouillards)
    }
}

fn gestes(liste: &[&str]) -> Vec<String> {
    liste.iter().map(|g| g.to_string()).collect()
}

/// Reprend le seul brouillard depuis la page Brouillard.
const REPRENDRE: [&str; 4] = [
    BROUILLARD,
    "attendre 2000",
    "touche Entree",
    "attendre 1500",
];
const TOUT_VALIDER: [&str; 10] = [
    BROUILLARD,
    "attendre 2000",
    "ctrl a",
    "attendre 1000",
    "ctrl s",
    "attendre 500",
    "image confirmation",
    "touche Tab",
    "touche Entree",
    "attendre 6000",
];

#[test]
fn virgule_des_milliers_ne_divise_pas_le_montant_par_mille() {
    let essai = Essai::nouveau("virgule");
    let c0 = format!("texte {}", essai.comptes[0]);
    let c1 = format!("texte {}", essai.comptes[1]);
    essai.piloter(&gestes(&[
        SAISIR,
        "attendre 1500",
        "texte VT",
        "touche Entree",
        "attendre 100",
        "texte 05032027",
        "touche Entree",
        "texte VT-001",
        "touche Entree",
        "texte Facture",
        "touche Entree",
        "touche Entree",
        &c0,
        "touche Entree",
        "attendre 100",
        // Cent cinquante mille, tapé avec une virgule entre les milliers.
        "texte 150,000",
        "touche Entree",
        &c1,
        "touche Entree",
        "attendre 100",
        "touche Entree",
        "attendre 300",
        "touche Entree",
        "attendre 2000",
    ]));
    let (_, brouillards) = essai.relire();
    // Refuser la saisie convient aussi ; l'accepter pour 150 F, non.
    assert!(
        brouillards.iter().flatten().all(|&m| m == 150_000),
        "« 150,000 » est devenu {brouillards:?}"
    );
}

#[test]
fn reprendre_deux_fois_ne_remet_pas_les_anciens_montants() {
    let essai = Essai::nouveau("reprise");
    essai.brouillard_de_mille();
    let mut g = gestes(&REPRENDRE);
    g.extend(gestes(&[
        // La ligne 2 puis la ligne 1 passent à 2 000.
        "ctrl Haut",
        "attendre 100",
        "texte 2000",
        "touche Entree",
        "attendre 100",
        "ctrl Haut",
        "attendre 100",
        "ctrl Haut",
        "attendre 100",
        "texte 2000",
        "touche Entree",
        "attendre 300",
        "image modifiee",
    ]));
    // Un tour par le brouillard, puis retour sur la même pièce.
    g.extend(gestes(&REPRENDRE));
    g.push("image revenue".into());
    g.extend(gestes(&TOUT_VALIDER));
    essai.piloter(&g);
    let (validees, brouillards) = essai.relire();
    assert_eq!(
        validees,
        [vec![2000, 2000]],
        "les montants corrigés sont perdus ; brouillards : {brouillards:?}"
    );
}

#[test]
fn une_correction_illisible_ne_valide_pas_les_anciens_montants() {
    let essai = Essai::nouveau("illisible");
    essai.brouillard_de_mille();
    let mut g = gestes(&REPRENDRE);
    g.extend(gestes(&[
        "ctrl Haut",
        "attendre 100",
        "texte 2 000 F",
        "image tapee",
    ]));
    g.extend(gestes(&TOUT_VALIDER));
    essai.piloter(&g);
    let (validees, brouillards) = essai.relire();
    assert!(
        validees.is_empty(),
        "validée sans la correction tapée ni aucun message : {validees:?}, {brouillards:?}"
    );
}

#[test]
fn fermer_pendant_une_validation_par_lot_ne_la_coupe_pas() {
    let essai = Essai::nouveau("fermeture");
    for _ in 0..150 {
        essai.brouillard_de_mille();
    }
    // La fermeture suit aussitôt la confirmation, sans attendre la fin du lot.
    let mut g = gestes(&TOUT_VALIDER);
    g.truncate(g.len() - 1);
    essai.piloter(&g);
    let (d, u) = essai.ouvrir();
    assert_eq!(d.ecritures_apres(&u, 0, 500).unwrap().len(), 150);
    assert!(d.brouillons(&u, 0, 1).unwrap().lignes.is_empty());
}
