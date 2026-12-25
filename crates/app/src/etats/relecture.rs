//! Relecture contradictoire de l'écran des états : essais qui montrent les défauts.

use chrono::NaiveDate;
use compta_domaine::{Brouillard, CodeExercice, Ligne as LigneEcriture, Montant, Sens};
use compta_editions::{Corps, Valeur};
use compta_stockage::{Depot, Dossier, Suivi, Utilisateur, demonstration};

use super::export;
use super::lecture::{Onglet, consulter, garder_saisie, montant};

const MDP: &str = "Mot-de-passe d'essai é1";

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn dossier(nom: &str, lignes: usize) -> (Dossier, Utilisateur) {
    let racine =
        std::env::temp_dir().join(format!("compta relecture {nom} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&racine);
    demonstration::creer(
        &Depot::new(&racine),
        "demonstration",
        MDP,
        lignes,
        &Suivi::default(),
    )
    .unwrap()
}

fn passer(
    d: &mut Dossier,
    u: &Utilisateur,
    date: NaiveDate,
    piece: &str,
    debit: &str,
    credit: &str,
) {
    let plan = d.comptes(u).unwrap();
    let detail = |p: &str| {
        plan.iter()
            .find(|c| c.detail && c.numero.as_str().starts_with(p))
            .unwrap()
            .numero
            .clone()
    };
    let lignes = vec![
        LigneEcriture::new(detail(debit), Sens::Debit, Montant::new(100_000)),
        LigneEcriture::new(detail(credit), Sens::Credit, Montant::new(100_000)),
    ];
    d.valider(
        u,
        &[Brouillard {
            journal: "VT".into(),
            date_valeur: Some(date),
            reference_piece: piece.into(),
            libelle: "Essai".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes,
        }],
        &Suivi::default(),
    )
    .unwrap();
}

fn exercice_2028(d: &mut Dossier, u: &Utilisateur) -> CodeExercice {
    let code = CodeExercice::nouveau("2028").unwrap();
    d.creer_exercice(u, &code, jour(2028, 1, 1), jour(2028, 12, 31))
        .unwrap();
    code
}

/// La fiche d'un total du tableau des flux : ses comptes font-ils le montant ?
#[test]
fn la_fiche_d_un_total_des_flux_fait_la_somme() {
    let (mut d, u) = dossier("somme", 300);
    let code = exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 2, 1), "Y-1", "411", "701");
    for reference in compta_etats::A_SAISIR {
        garder_saisie(&mut d, &u, &code, reference, Some(Montant::new(1_000_000))).unwrap();
    }
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let faux: Vec<String> = c
        .lignes(Onglet::Flux)
        .into_iter()
        .filter(|l| l.ouvrable && !compta_etats::A_SAISIR.contains(&l.reference.as_str()))
        .filter_map(|l| {
            // La fiche montre les comptes puis les montants saisis.
            let somme = Montant::somme(
                l.composants
                    .iter()
                    .map(|p| p.montant)
                    .chain(l.saisis.iter().map(|s| s.montant)),
            )
            .unwrap();
            let affiche = l.cellules[3].clone();
            (affiche != "Non calculé" && affiche != montant(somme)).then(|| {
                format!(
                    "{} : ligne {affiche}, somme de la fiche {}",
                    l.titre,
                    montant(somme)
                )
            })
        })
        .collect();
    assert!(faux.is_empty(), "{faux:#?}");
}

/// Sans exercice précédent, la colonne N-1 des comptes signalés doit rester vide.
#[test]
fn l_export_ne_met_pas_zero_dans_une_colonne_precedente_absente() {
    let (mut d, u) = dossier("zero", 60);
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "585", "521");
    let p = export::preparer(&d, &u, -1, Onglet::Bilan, (None, None), jour(2027, 12, 31)).unwrap();
    let anomalies: Vec<_> = p
        .livre
        .rangees
        .iter()
        .filter_map(|r| match &r.corps {
            Corps::Detail(c) => match &c[1] {
                Valeur::Texte(t) if t.starts_with("Anomalie") => Some(c.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert!(!anomalies.is_empty());
    for c in anomalies {
        assert!(matches!(c[6], Valeur::Vide), "{c:?}");
    }
}

/// Charges HAO (83) présentes les deux années : le solde de N-1 doit suivre.
#[test]
fn l_anomalie_hors_formule_garde_le_solde_precedent() {
    let (mut d, u) = dossier("hao", 60);
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "831", "521");
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 6, 1), "Y-1", "831", "521");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let a = c
        .anomalies(Onglet::Flux)
        .into_iter()
        .find(|a| {
            a.compte.as_str().starts_with("831") && a.raison == compta_etats::Raison::HorsFormule
        })
        .unwrap();
    assert_eq!(a.solde_precedent, Montant::new(100_000), "{a:?}");
}

#[test]
fn les_clients_de_la_demonstration_ne_sont_pas_negatifs() {
    for lignes in [60, 300, 5_000] {
        let (d, u) = dossier(&format!("bi{lignes}"), lignes);
        let c = consulter(&d, &u, -1).unwrap().unwrap();
        let bi = c.bilan.actif.poste("BI").unwrap().montant;
        println!(
            "{lignes} lignes : BI = {}, anomalies du bilan = {}",
            montant(bi),
            c.anomalies(Onglet::Bilan).len()
        );
        assert!(bi.unites() >= 0, "{lignes} lignes : BI = {}", montant(bi));
    }
}

/// Un montant saisi très grand ne doit pas rendre les états illisibles.
#[test]
fn une_saisie_enorme_ne_bloque_pas_les_etats() {
    let (mut d, u) = dossier("enorme", 60);
    let code = CodeExercice::nouveau("2027").unwrap();
    let enorme = super::lecture::lire_montant("9 223 372 036 854 775 807")
        .unwrap()
        .unwrap();
    for reference in ["FF", "FG", "FH", "FI", "FJ"] {
        garder_saisie(&mut d, &u, &code, reference, Some(enorme)).unwrap();
    }
    let lu = consulter(&d, &u, -1).map(|_| ()).map_err(|e| e.to_string());
    assert_eq!(lu, Ok(()));
}

/// Un montant saisi sur 2027 doit se voir dans la colonne 2027 de l'écran 2028.
#[test]
fn la_colonne_precedente_des_flux_montre_la_saisie_de_n_1() {
    let (mut d, u) = dossier("colonne", 60);
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 2, 1), "Y-1", "411", "701");
    let avant = CodeExercice::nouveau("2027").unwrap();
    garder_saisie(&mut d, &u, &avant, "FF", Some(Montant::new(-1_500))).unwrap();
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let ff = c
        .lignes(Onglet::Flux)
        .into_iter()
        .find(|l| l.reference == "FF")
        .unwrap();
    assert_eq!(ff.cellules[4], montant(Montant::new(-1_500)));
}

/// Premier exercice : les douze montants saisis, ZH doit-il rester sans valeur
/// alors que le message invite seulement à saisir ?
#[test]
fn le_premier_exercice_calcule_zh_une_fois_tout_saisi() {
    let (mut d, u) = dossier("premier", 60);
    let code = CodeExercice::nouveau("2027").unwrap();
    for reference in compta_etats::A_SAISIR {
        garder_saisie(&mut d, &u, &code, reference, Some(Montant::ZERO)).unwrap();
    }
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let messages = c.controles(Onglet::Flux);
    assert!(
        !messages.iter().any(|t| t.contains("des lignes manquent")),
        "{messages:?}"
    );
}

/// Fiches du bilan et du résultat, deux colonnes : la somme des comptes.
#[test]
fn les_fiches_du_bilan_et_du_resultat_font_la_somme() {
    let (mut d, u) = dossier("fiches", 300);
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 2, 1), "Y-1", "411", "701");
    passer(&mut d, &u, jour(2028, 3, 1), "Y-2", "601", "401");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    for etat in [&c.bilan.actif, &c.bilan.passif, &c.resultat] {
        for p in &etat.postes {
            let n = Montant::somme(p.composants.iter().map(|x| x.montant)).unwrap();
            let avant = Montant::somme(p.composants.iter().map(|x| x.precedent)).unwrap();
            assert_eq!(n, p.montant, "{}", p.modele.reference);
            assert_eq!(Some(avant), p.precedent, "{}", p.modele.reference);
        }
    }
}

#[test]
fn le_detail_tronque_le_dit_et_totalise_tout() {
    let (d, u) = dossier("tronque", 5_000);
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let clients = &c.bilan.actif.poste("BI").unwrap().composants[0];
    let code = c.exercice.code().clone();
    let detail = super::lecture::ecritures(&d, &u, &code, &clients.compte).unwrap();
    assert_eq!(detail.mouvements.len(), 500);
    assert!(
        detail.resume.contains("500 lignes sur"),
        "{}",
        detail.resume
    );
    assert!(
        detail
            .resume
            .contains(&montant(Montant::new(clients.montant.unites().abs()))),
        "{}",
        detail.resume
    );
}
