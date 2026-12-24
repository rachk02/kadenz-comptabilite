//! Cent pièces de deux à cinq lignes saisies au clavier par le pilote, puis
//! validées depuis le brouillard : la base est relue et comparée pièce à pièce.
//! Dossier fictif. Le pilote n'existe qu'en mode debug.
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use compta_domaine::{Brouillard, CodeExercice, Ligne, Monnaie, Montant, NumeroCompte, Pays, Sens};
use compta_stockage::{Depot, Fiche, NouveauDossier, NouvelUtilisateur, Role, Suivi, Systeme};

const MDP: &str = "essai-voltania-2027";
const PIECES: usize = 100;
const INCOMPLETS: usize = 150;
/// Pièce rouverte depuis le brouillard, au-delà de la première tranche.
const REPRISE: usize = 60;
const SAISIR: &str = "clic 120 130";
const BROUILLARD: &str = "clic 120 164";

/// Une ligne attendue : compte, débit, montant.
type Attendue = (String, bool, i64);

fn avec_espaces(n: i64) -> String {
    if n >= 1000 {
        format!("{} {:03}", n / 1000, n % 1000)
    } else {
        n.to_string()
    }
}

#[test]
fn cent_pieces_au_clavier_sans_perte_ni_doublon() {
    let racine: PathBuf =
        std::env::temp_dir().join(format!("compta saisie é {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&racine);
    let (donnees, pilote) = (racine.join("donnees"), racine.join("pilote"));
    std::fs::create_dir_all(&donnees).unwrap();
    std::fs::create_dir_all(&pilote).unwrap();
    std::fs::write(
        donnees.join("affichage.json"),
        r#"{"mode":1,"animations":false,"couleur":0,"navigation":1}"#,
    )
    .unwrap();

    let depot = Depot::new(&donnees);
    let monnaie = Monnaie::nouvelle("XOF", "F CFA").unwrap();
    let dossier = depot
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
    let identifiant = dossier.identifiant().to_string();
    drop(dossier);
    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let comptes: Vec<String> = dossier
        .comptes(&admin)
        .unwrap()
        .into_iter()
        .filter(|c| c.detail && !c.ferme)
        .map(|c| c.numero.as_str().to_string())
        .step_by(37)
        .collect();
    // Un brouillard à une seule ligne : la validation le refuse et le garde.
    let incomplet = Brouillard {
        journal: "OD".into(),
        date_valeur: NaiveDate::from_ymd_opt(2027, 3, 1),
        reference_piece: "INCOMPLET".into(),
        libelle: "Pièce à terminer".into(),
        origine: "Essai".into(),
        lignes: vec![Ligne::new(
            NumeroCompte::nouveau(&comptes[0]).unwrap(),
            Sens::Debit,
            Montant::new(10),
        )],
        ..Brouillard::default()
    };
    dossier
        .enregistrer_brouillon(&admin, None, &incomplet)
        .unwrap();
    // Assez de brouillards incomplets pour dépasser une tranche de 200.
    for i in 1..INCOMPLETS {
        let autre = Brouillard {
            reference_piece: format!("INC-{i:03}"),
            ..incomplet.clone()
        };
        dossier.enregistrer_brouillon(&admin, None, &autre).unwrap();
    }
    drop(dossier);

    let mut ordres: Vec<String> = Vec::new();
    let mut o = |t: &str| ordres.push(t.into());
    o("taille 1200 791");
    // Sans cela, le dessin logiciel de chaque geste triple la durée de l'essai.
    o("dessin 250");
    o("attendre 3000");
    o("texte essai");
    o("touche Tab");
    o(&format!("texte {MDP}"));
    o("touche Entree");
    o("attendre 5000");
    o(SAISIR);
    o("attendre 1500");
    o("texte VT");
    o("touche Entree");
    o("attendre 100");
    o("texte 05032027");
    o("touche Entree");

    let mut attendues: Vec<(String, String, Vec<Attendue>)> = Vec::new();
    for i in 0..PIECES {
        let nombre = 2 + i % 4;
        let reference = format!("VT-É{i:03}");
        let libelle = format!("Facture n° {i} « électricité » à l'œuvre");
        // Plusieurs débits (on passe du crédit proposé au débit) ou plusieurs
        // crédits (on remplace le solde proposé).
        let debits = i % 8 < 4;
        let montants: Vec<i64> = (0..nombre - 1)
            .map(|l| 1000 + (i * 137 + l * 11) as i64)
            .collect();
        let total: i64 = montants.iter().sum();
        let mut lignes = Vec::new();
        o(&format!("texte {reference}"));
        o("touche Entree");
        o(&format!("texte {libelle}"));
        o("touche Entree");
        o("touche Entree");
        for l in 0..nombre {
            let compte = comptes[(i + l * 3) % comptes.len()].clone();
            o(&format!("texte {compte}"));
            o("touche Entree");
            let dernier = l == nombre - 1;
            // Première ligne au débit ; la dernière solde l'écriture.
            let (debit, montant) = match (l, dernier, debits) {
                (0, _, true) => (true, montants[0]),
                (0, _, false) => (true, total),
                (_, true, true) => (false, total),
                (_, true, false) => (false, montants[l - 1]),
                (_, false, true) => (true, montants[l]),
                (_, false, false) => (false, montants[l - 1]),
            };
            if !dernier {
                if l > 0 && debit {
                    o("touche MajTab");
                }
                o(&format!("texte {}", avec_espaces(montant)));
            }
            o("touche Entree");
            lignes.push((compte, debit, montant));
            // Changer de page au milieu d'une pièce ne perd rien.
            if i == 50 && l == 0 {
                o(BROUILLARD);
                o("attendre 600");
                o(SAISIR);
                o("attendre 1000");
            }
        }
        o(match i {
            7 => "double-entree",
            9 => "ctrl s",
            _ => "touche Entree",
        });
        // Quelques pièces s'enchaînent sans attendre la fin de l'enregistrement.
        if !(20..30).contains(&i) {
            o("attendre 150");
        }
        attendues.push((reference, libelle, lignes));
    }
    o("image saisie");
    o(BROUILLARD);
    o("attendre 2000");
    // La flèche charge la tranche suivante, Entrée reprend la pièce.
    for _ in 0..INCOMPLETS + REPRISE {
        o("touche Bas");
    }
    o("touche Entree");
    o("attendre 1500");
    // Dans la grille : reprendre la dernière ligne, la retirer, la refaire sur
    // un autre compte, puis valider sans enregistrer.
    let remplacant = comptes[comptes.len() - 1].clone();
    let derniere = attendues[REPRISE].2.last_mut().unwrap();
    derniere.0 = remplacant.clone();
    o("ctrl Haut");
    o("attendre 100");
    o("ctrl Suppr");
    o("attendre 100");
    o(&format!("texte {remplacant}"));
    o("touche Entree");
    o("attendre 100");
    o("touche Entree");
    o("attendre 100");
    o(BROUILLARD);
    o("attendre 2000");
    o("ctrl a");
    o("attendre 1000");
    o("image brouillard");
    o("ctrl s");
    o("attendre 500");
    o("image confirmation");
    // Le clavier commence sur « Revenir » : Tab mène à « Valider ».
    o("touche Tab");
    o("touche Entree");
    o("attendre 8000");
    o("image refus");
    // Ctrl+N garde la pièce commencée ; quitter aussi, ligne en cours comprise.
    o(SAISIR);
    o("attendre 1500");
    o("texte NOUVELLE");
    o("ctrl n");
    o("attendre 300");
    o("texte EN-COURS");
    o("touche Entree");
    o("touche Entree");
    o("touche Entree");
    o(&format!("texte {}", comptes[1]));
    o("touche Entree");
    o("attendre 100");
    o("texte 500");
    o("touche Entree");
    o(&format!("texte {}", comptes[2]));
    o("touche Entree");
    o("attendre 300");
    o("fin");
    std::fs::write(pilote.join("ordres.txt"), ordres.join("\n") + "\n").unwrap();

    let mut enfant = Command::new(env!("CARGO_BIN_EXE_compta-app"))
        .env("COMPTA_DONNEES", &donnees)
        .env("COMPTA_ESSAI_PILOTE", &pilote)
        .env_remove("COMPTA_ESSAI_PAGE")
        .spawn()
        .unwrap();
    // Borne large : la CI Windows est lente par moments.
    let depart = Instant::now();
    while enfant.try_wait().unwrap().is_none() {
        if depart.elapsed() > Duration::from_secs(900) {
            let _ = enfant.kill();
            panic!("le pilote n'a pas fini en 15 minutes");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if let Some(sortie) = std::env::var_os("COMPTA_PLANCHE") {
        for nom in ["saisie", "brouillard", "confirmation", "refus"] {
            let image = format!("{nom}.png");
            std::fs::copy(pilote.join(&image), PathBuf::from(&sortie).join(&image)).unwrap();
        }
    }

    let mut dossier = depot.ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("essai", MDP).unwrap();
    let restants = dossier.brouillons(&admin, 0, 500).unwrap().lignes;
    let en_cours = restants.last().unwrap().1.clone();
    assert_eq!(en_cours.reference_piece, "EN-COURS");
    assert_eq!(en_cours.lignes.len(), 2, "la ligne en cours est gardée");
    let restants: Vec<&str> = restants
        .iter()
        .map(|b| b.1.reference_piece.as_str())
        .collect();
    let validees = dossier.ecritures_apres(&admin, 0, 500).unwrap();
    let lues: Vec<(String, String, Vec<Attendue>)> = validees
        .iter()
        .map(|e| {
            let d = e.donnees();
            assert_eq!(d.journal.as_str(), "VT");
            assert_eq!(d.date_valeur, NaiveDate::from_ymd_opt(2027, 3, 5).unwrap());
            (
                d.reference_piece.clone(),
                d.libelle.clone(),
                d.lignes
                    .iter()
                    .map(|l| {
                        (
                            l.compte.as_str().to_string(),
                            l.sens == Sens::Debit,
                            l.montant.unites(),
                        )
                    })
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        lues.len(),
        PIECES,
        "écritures validées ; restants : {restants:?}"
    );
    for (lue, attendue) in lues.iter().zip(&attendues) {
        assert_eq!(lue, attendue);
    }
    assert_eq!(restants.len(), INCOMPLETS + 2, "{restants:?}");
    assert_eq!(restants[0], "INCOMPLET");
    assert_eq!(restants[INCOMPLETS], "NOUVELLE");
    dossier.verifier(&admin, &Suivi::default()).unwrap();
    drop(dossier);
    let _ = std::fs::remove_dir_all(&racine);
}
