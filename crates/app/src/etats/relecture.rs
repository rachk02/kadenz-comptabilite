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

/// Charges HAO (83) présentes les deux années : dans FA, N-1 compris.
#[test]
fn les_charges_hao_entrent_dans_la_cafg_des_deux_annees() {
    let (mut d, u) = dossier("hao", 60);
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "831", "521");
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 6, 1), "Y-1", "831", "521");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let fa = c.flux.ligne("FA").unwrap();
    let hao = fa
        .composants
        .iter()
        .find(|p| p.compte.as_str().starts_with("831"))
        .unwrap();
    assert_eq!(hao.precedent, Montant::new(-100_000), "{hao:?}");
    assert_eq!(hao.montant, Montant::new(-100_000), "{hao:?}");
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

fn note_4794(c: &super::lecture::Contenu) -> bool {
    c.controles(Onglet::Flux)
        .iter()
        .any(|t| t.starts_with("Compte 4794"))
}

/// 4794 mouvementé puis contre-passé dans le même exercice : aucun écart à annuler.
#[test]
fn montants_note_4794_apres_contre_passation() {
    let (mut d, u) = dossier("m4794", 60);
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "162", "4794");
    passer(&mut d, &u, jour(2027, 6, 2), "X-2", "4794", "162");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    assert!(!note_4794(&c), "{:?}", c.controles(Onglet::Flux));
}

/// Compte débiteur en N-1 seulement : le message doit nommer l'exercice.
#[test]
fn montants_note_du_solde_inverse_nomme_l_exercice() {
    let (mut d, u) = dossier("minverse", 60);
    let avant = consulter(&d, &u, -1).unwrap().unwrap();
    println!("AVANT {:?}", avant.controles(Onglet::Bilan));
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "4013", "521");
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 6, 1), "Y-1", "601", "521");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let messages: Vec<String> = c
        .controles(Onglet::Bilan)
        .into_iter()
        .filter(|t| t.contains("solde inversé"))
        .collect();
    println!("MESSAGES {messages:?}");
    assert!(messages.iter().all(|t| t.contains("2027")), "{messages:?}");
}

/// 4794 apparu en N-1 puis reporté tel quel : la colonne N-1 a l'écart à
/// annuler, l'écran doit le dire.
#[test]
fn montants_note_4794_de_la_colonne_precedente() {
    let (mut d, u) = dossier("mnmoins", 60);
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 6, 1), "Y-1", "162", "4794");
    let code = CodeExercice::nouveau("2029").unwrap();
    d.creer_exercice(&u, &code, jour(2029, 1, 1), jour(2029, 12, 31))
        .unwrap();
    passer(&mut d, &u, jour(2029, 1, 2), "Z-1", "162", "4794");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    assert!(note_4794(&c), "{:?}", c.controles(Onglet::Flux));
}

/// Reprise du 4751 par une charge de la CAFG : l'écart s'affiche, sans un mot
/// sur sa cause.
#[test]
fn montants_ecart_du_4751_explique() {
    let (mut d, u) = dossier("m4751", 60);
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "4751", "162");
    exercice_2028(&mut d, &u);
    passer(&mut d, &u, jour(2028, 1, 2), "Y-0", "4751", "162");
    passer(&mut d, &u, jour(2028, 6, 1), "Y-1", "601", "4751");
    let code = CodeExercice::nouveau("2028").unwrap();
    for r in compta_etats::A_SAISIR {
        garder_saisie(&mut d, &u, &code, r, Some(Montant::ZERO)).unwrap();
    }
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    let messages = c.controles(Onglet::Flux);
    println!("ECART {:?} MESSAGES {messages:?}", c.flux.ecart);
    assert!(messages.iter().any(|t| t.contains("4751")), "{messages:?}");
}

/// L'édition porte les mêmes montants et les mêmes messages que l'écran.
#[test]
fn montants_edition_comme_l_ecran() {
    let (mut d, u) = dossier("medition", 300);
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "521", "4111");
    passer(&mut d, &u, jour(2027, 6, 2), "X-2", "4013", "521");
    passer(&mut d, &u, jour(2027, 6, 3), "X-3", "162", "4794");
    let c = consulter(&d, &u, -1).unwrap().unwrap();
    for (onglet, refs) in [
        (Onglet::Bilan, ["BH", "BI", "DI", "DJ"]),
        (Onglet::Flux, ["FA", "FB", "FC", "ZB"]),
    ] {
        let p = export::preparer(&d, &u, -1, onglet, (None, None), jour(2027, 12, 31)).unwrap();
        let rangees: Vec<String> = p
            .livre
            .rangees
            .iter()
            .map(|r| format!("{:?}", r.corps))
            .collect();
        for message in c.controles(onglet) {
            assert!(
                rangees.iter().any(|r| r.contains(
                    &format!("{message:?}")
                        .chars()
                        .skip(1)
                        .take(29)
                        .collect::<String>()
                )),
                "message absent de l'édition : {message}"
            );
        }
        for r in refs {
            let m = match onglet {
                Onglet::Flux => match c.flux.ligne(r).unwrap().montant {
                    Some(m) => m,
                    None => continue,
                },
                _ => {
                    c.bilan
                        .actif
                        .poste(r)
                        .or_else(|| c.bilan.passif.poste(r))
                        .unwrap()
                        .montant
                }
            };
            let ligne = rangees
                .iter()
                .find(|x| x.contains(&format!("Texte(\"{r}\")")))
                .unwrap_or_else(|| panic!("{r} absent : {rangees:#?}"));
            assert!(
                ligne.contains(&format!("Montant({})", m.unites())),
                "{r} : {m:?} / {ligne}"
            );
        }
    }
    let n7 = c.tableaux.get("7").unwrap();
    let case = |libelle: &str| {
        n7.tableaux
            .iter()
            .flat_map(|t| &t.lignes)
            .find(|l| l.libelle == libelle)
            .unwrap()
            .cases[0]
            .texte
            .clone()
    };
    let bi = c.bilan.actif.poste("BI").unwrap().montant;
    let di = c.bilan.passif.poste("DI").unwrap().montant;
    println!("BI {} DI {}", montant(bi), montant(di));
    assert_eq!(case("TOTAL NET DE DEPRECIATION"), montant(bi));
    assert_eq!(case("TOTAL CLIENTS CREDITEURS"), montant(di));
}

/// Deux mouvements de sens contraire sur le même compte 4111 : le bilan les
/// compense, sans message.
#[test]
fn montants_compensation_dans_un_compte_collectif() {
    let (mut d, u) = dossier("mcollectif", 60);
    let avant = consulter(&d, &u, -1).unwrap().unwrap();
    let bi = |c: &super::lecture::Contenu| c.bilan.actif.poste("BI").unwrap().montant;
    println!(
        "BI avant {} {:?}",
        bi(&avant),
        avant.bilan.actif.poste("BI").unwrap().composants
    );
    passer(&mut d, &u, jour(2027, 6, 1), "X-1", "521", "4111");
    let apres = consulter(&d, &u, -1).unwrap().unwrap();
    println!("BI apres {}", bi(&apres));
    let messages = apres.controles(Onglet::Bilan);
    assert!(
        messages.iter().any(|t| t.contains("restent compensés")),
        "{messages:?}"
    );
}
