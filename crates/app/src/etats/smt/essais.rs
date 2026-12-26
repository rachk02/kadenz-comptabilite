//! Un dossier au Système minimal de trésorerie, de la saisie aux états. Données
//! fictives et évidentes.

use chrono::NaiveDate;
use compta_domaine::{Brouillard, Ligne};
use compta_stockage::{Depot, NouvelUtilisateur, Role, Suivi, Systeme, demonstration};

use super::super::export::{self, Format};
use super::super::lecture::Onglet;
use super::*;

const MDP: &str = "Essai-captures-2027";

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn exercice(code: &str) -> CodeExercice {
    CodeExercice::nouveau(code).unwrap()
}

/// Entreprise individuelle fictive : apport, vente, loyer et un encaissement net
/// de frais, qui ne se ventile pas seul.
fn dossier_fictif(depot: &Depot) -> (Dossier, Utilisateur) {
    let mut nouveau = demonstration::nouveau_dossier("demonstration", MDP).unwrap();
    nouveau.systeme = Systeme::MinimalTresorerie;
    // Exercice passé : il se clôt à la date réelle du poste.
    nouveau.exercice = exercice("2025");
    nouveau.debut = jour(2025, 1, 1);
    nouveau.fin = jour(2025, 12, 31);
    nouveau.fiche.raison_sociale = "Atelier d'essai Awa (fictif)".into();
    nouveau.fiche.forme_juridique = "Entreprise individuelle".into();
    let mut d = depot.creer(&nouveau).unwrap();
    let u = d.connecter("demonstration", MDP).unwrap();
    d.creer_exercice(&u, &exercice("2026"), jour(2026, 1, 1), jour(2026, 12, 31))
        .unwrap();
    let plan = d.comptes(&u).unwrap();
    let detail = |prefixe: &str| {
        plan.iter()
            .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
            .unwrap()
            .numero
            .clone()
    };
    let (banque, capital, vente, loyer, frais) = (
        detail("521"),
        detail("103"),
        detail("701"),
        detail("622"),
        detail("631"),
    );
    let ligne = |c: &NumeroCompte, sens, m| Ligne::new(c.clone(), sens, Montant::new(m));
    let ecriture = |date, piece: &str, libelle: &str, lignes| Brouillard {
        journal: "OD".into(),
        date_valeur: Some(date),
        reference_piece: piece.into(),
        libelle: libelle.into(),
        origine: "essai".into(),
        auteur: String::new(),
        lignes,
    };
    d.valider(
        &u,
        &[
            ecriture(
                jour(2025, 1, 5),
                "P-1",
                "Apport de départ de l'exploitante",
                vec![
                    ligne(&banque, Sens::Debit, 1_000_000),
                    ligne(&capital, Sens::Credit, 1_000_000),
                ],
            ),
            ecriture(
                jour(2025, 2, 10),
                "P-2",
                "Vente réglée par virement, pièce n° 2",
                vec![
                    ligne(&banque, Sens::Debit, 400_000),
                    ligne(&vente, Sens::Credit, 400_000),
                ],
            ),
            ecriture(
                jour(2025, 3, 1),
                "P-3",
                "Loyer de l'atelier",
                vec![
                    ligne(&loyer, Sens::Debit, 50_000),
                    ligne(&banque, Sens::Credit, 50_000),
                ],
            ),
            ecriture(
                jour(2025, 3, 15),
                "P-4",
                "Encaissement net des frais bancaires",
                vec![
                    ligne(&banque, Sens::Debit, 90_000),
                    ligne(&frais, Sens::Debit, 10_000),
                    ligne(&vente, Sens::Credit, 100_000),
                ],
            ),
        ],
        &Suivi::default(),
    )
    .unwrap();
    (d, u)
}

fn clore_2025(d: &mut Dossier, u: &Utilisateur) {
    let le = jour(2026, 1, 15);
    for mois in 1..=11 {
        let ecart = d.ecart_horloge(u, le).unwrap();
        crate::cloture::clore_mois(d, u, jour(2025, mois, 1), le, ecart).unwrap();
    }
    let ecart = d.ecart_horloge(u, le).unwrap();
    crate::cloture::clore_exercice(d, u, &exercice("2025"), le, ecart, &Suivi::default()).unwrap();
}

struct Racine(std::path::PathBuf);

impl Racine {
    fn neuve(nom: &str) -> Racine {
        let r = std::env::temp_dir().join(format!("compta essai é {nom} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        Racine(r)
    }
}

impl Drop for Racine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lu(d: &Dossier, u: &Utilisateur, choix: i32) -> Contenu {
    consulter(d, u, choix, (None, None)).unwrap().unwrap()
}

fn ligne_resultat(c: &Contenu, ordre: u8) -> String {
    let l = c.smt.resultat.iter().find(|l| l.ordre == ordre).unwrap();
    case(&l.montant, false)
}

#[test]
fn libelles_total_passif_periode_et_saisie_gardee() {
    let racine = Racine::neuve("smt libelles");
    let (d, u) = dossier_fictif(&Depot::new(&racine.0));
    let c = lu(&d, &u, 2025);
    assert_eq!(
        libelle_rubrique(&c.smt.resultat, 5),
        "Dépenses sur achats de marchandises"
    );
    assert_eq!(
        libelle_rubrique(&c.smt.resultat, MATIERES),
        "Dépenses sur achats de matières et fournitures"
    );
    let passif = c.bilan_lignes();
    let total = &passif.last().expect("total").0;
    assert_eq!(total[2..], ["Non calculé", "Non calculé"]);
    let (debut, fin) = c.periode_du_journal().expect("un mois");
    assert!(debut <= fin && (fin - debut).num_days() < 31);
    assert_eq!(c.livre(2).debut, debut);
    let cases = |t: &str| vec![t.to_string()];
    assert!(memes_cases(&cases("100000"), &cases("100\u{202f}000")));
    assert!(!memes_cases(&cases("5"), &cases("")));
}

/// La négative annule les rubriques saisies de l'écriture corrigée ; l'écriture
/// exacte, elle, est à ventiler à son tour.
#[test]
fn corriger_une_ecriture_ventilee_annule_ses_rubriques() {
    let racine = Racine::neuve("smt corriger");
    let (mut d, u) = dossier_fictif(&Depot::new(&racine.0));
    let c = lu(&d, &u, 0);
    let cible = c.smt.a_ventiler[0].ecriture.clone();
    let mut tapes = vec![String::new(); RUBRIQUES.len()];
    tapes[0] = "100 000".into();
    tapes[8] = "10 000".into();
    garder_ventilation(&mut d, &u, &c.ecritures[&cible], &tapes).unwrap();

    let plan = d.plan_de_correction(&u, &cible).unwrap().unwrap();
    let reprise = d.corriger_et_reprendre(&u, &cible, &plan).unwrap();
    let c = lu(&d, &u, 0);
    assert!(c.smt.a_ventiler.is_empty());
    assert_eq!(ligne_resultat(&c, 2), "400\u{a0}000");
    assert_eq!(ligne_resultat(&c, 12), "350\u{a0}000");
    let dix = c.smt.resultat.iter().find(|l| l.ordre == 10).unwrap();
    assert_eq!(dix.montant.as_ref().ok().map(|m| m.unites()), Some(0));

    d.valider_brouillons(&u, &[reprise.brouillon], &Suivi::default())
        .unwrap()
        .remove(0)
        .1
        .unwrap();
    assert_eq!(lu(&d, &u, 0).smt.a_ventiler.len(), 1);
}

#[test]
fn de_la_saisie_aux_etats_puis_a_l_affectation() {
    let racine = Racine::neuve("smt complet");
    let (mut d, u) = dossier_fictif(&Depot::new(&racine.0));

    let c = lu(&d, &u, 0);
    assert_eq!(c.smt.a_ventiler.len(), 1);
    assert_eq!(ligne_resultat(&c, 2), "Non calculé");
    assert_eq!(ligne_resultat(&c, 12), "Non calculé");
    assert_eq!(ligne_resultat(&c, 17), "Non calculé");
    assert!(c.messages(1).iter().any(|m| m.contains("à ventiler")));
    assert!(c.messages(1).iter().any(|m| m.contains("lignes D")));
    for onglet in 0..3 {
        assert!(
            c.messages(onglet)
                .iter()
                .any(|m| m.starts_with("Choix du logiciel"))
        );
    }
    assert!(c.listes().iter().any(|l| l.0 == "À ventiler (1)"));
    let restant = |d: &Dossier| restant_a_ventiler(d, &u, &exercice("2025")).unwrap();
    assert_eq!(restant(&d), 1);
    // Le journal exporté le dit comme l'écran.
    let p = consulter(&d, &u, 0, (None, Some(2))).unwrap().unwrap();
    let livre = format!("{:?}", p.livre(2));
    assert!(livre.contains("À ventiler") && livre.contains("1 ligne(s) à ventiler"));
    let suivant = lu(&d, &u, 1).listes();
    assert!(
        suivant
            .iter()
            .any(|l| l.0 == "À ventiler, exercice précédent (1)")
    );

    let cible = c.smt.a_ventiler[0].ecriture.clone();
    let ecriture = c.ecritures[&cible].clone();
    // Fiche : ventes, autres recettes, puis les dépenses et le hors résultat.
    let tapes = |ventes: &str, autres: &str| {
        let mut t = vec![String::new(); RUBRIQUES.len()];
        t[0] = ventes.into();
        t[8] = autres.into();
        t
    };
    let refus = garder_ventilation(&mut d, &u, &ecriture, &tapes("100 000", "")).unwrap_err();
    assert!(refus.contains("90\u{a0}000"), "{refus}");
    assert!(garder_ventilation(&mut d, &u, &ecriture, &tapes("douze", "")).is_err());
    garder_ventilation(&mut d, &u, &ecriture, &tapes("100 000", "10 000")).unwrap();

    let c = lu(&d, &u, 0);
    assert!(c.smt.a_ventiler.is_empty());
    assert_eq!(ligne_resultat(&c, 2), "500\u{a0}000");
    assert_eq!(ligne_resultat(&c, 6), "50\u{a0}000");
    assert_eq!(ligne_resultat(&c, 10), "10\u{a0}000");
    assert_eq!(ligne_resultat(&c, 12), "440\u{a0}000");
    assert_eq!(ligne_resultat(&c, 17), "Non calculé");
    assert!(c.listes().iter().any(|l| l.0 == "Ventilées (1)"));
    assert_eq!(c.bilan_lignes().last().unwrap().0[2], "Non calculé");
    let journal = consulter(&d, &u, 0, (None, Some(2))).unwrap().unwrap();
    assert_eq!(journal.journal.solde_a_reporter, Montant::new(1_440_000));

    // Note du dossier gardée et relue.
    let titre = c.notes[0].titre.clone();
    lecture::garder_note(&mut d, &u, &exercice("2025"), &titre, "Établi n° 1 « é »").unwrap();
    assert_eq!(lu(&d, &u, 0).saisies[&titre], "Établi n° 1 « é »");

    // Export des quatre onglets ; le rôle Saisie n'exporte pas.
    let nouveau = NouvelUtilisateur {
        nom_complet: "Saisie d'essai".into(),
        identifiant: "saisie".into(),
        mot_de_passe: MDP.into(),
        role: Role::Saisie,
    };
    d.creer_utilisateur(&u, &nouveau).unwrap();
    let saisie = d.connecter("saisie", MDP).unwrap();
    let date = jour(2025, 12, 31);
    for onglet in [Onglet::Bilan, Onglet::Resultat, Onglet::Flux, Onglet::Notes] {
        assert!(export::preparer(&d, &saisie, 0, onglet, (None, None), date).is_err());
        let p = export::preparer(&d, &u, 0, onglet, (None, None), date).unwrap();
        for format in [Format::Pdf, Format::Excel] {
            assert!(!p.rendre(format).unwrap().is_empty(), "{onglet:?}");
        }
    }
    assert!(garder_ventilation(&mut d, &saisie, &ecriture, &tapes("", "")).is_err());

    // Le renvoi (1) reste sous le bilan.
    let c = lu(&d, &u, 0);
    let renvoi = |o| c.messages(o).iter().any(|m| m.starts_with("(1)"));
    assert!(renvoi(0) && !renvoi(1) && !renvoi(2));

    // Clôture de 2025, puis affectation au brouillard, une seule fois.
    clore_2025(&mut d, &u);
    // Exercice clos : la ventilation ne se retire plus, et l'écran le sait.
    let refus = garder_ventilation(&mut d, &u, &ecriture, &tapes("", "")).unwrap_err();
    assert!(refus.contains("est clos"), "{refus}");
    assert!(lu(&d, &u, 1).clos.contains(&exercice("2025")));
    let n1 = exercice("2026");
    assert!(crate::cloture::affecter(&mut d, &u, &n1).is_err());
    d.regler_parametre(&u, compta_stockage::ENTREPRISE_INDIVIDUELLE, &true.into())
        .unwrap();
    let avant = d.brouillons(&u, 0, 0).unwrap().total;
    crate::cloture::affecter(&mut d, &u, &n1).unwrap();
    assert!(crate::cloture::affecter(&mut d, &u, &n1).is_err());
    assert_eq!(d.brouillons(&u, 0, 0).unwrap().total, avant + 1);
    assert_eq!(
        lu(&d, &u, 1).precedent.map(|c| c.to_string()),
        Some("2025".into())
    );
}

/// Prépare le dossier des captures dans `COMPTA_BANC_SMT`. Avec
/// `COMPTA_BANC_SMT_CLOS`, 2025 est ventilé et clos, le réglage « entreprise
/// individuelle » est mis et les PDF des états sont écrits dans ce dossier.
#[test]
#[ignore = "banc des captures"]
fn banc_des_captures_smt() {
    let racine = std::env::var("COMPTA_BANC_SMT").unwrap();
    let (mut d, u) = dossier_fictif(&Depot::new(std::path::Path::new(&racine)));
    // Clos sans ventilation, avec le PDF du journal qui le dit.
    if let Ok(sortie) = std::env::var("COMPTA_BANC_SMT_SANS") {
        std::fs::create_dir_all(&sortie).unwrap();
        let date = jour(2025, 12, 31);
        let p = export::preparer(&d, &u, 0, Onglet::Flux, (None, Some(2)), date).unwrap();
        let chemin = std::path::Path::new(&sortie).join("journal.pdf");
        std::fs::write(chemin, p.rendre(Format::Pdf).unwrap()).unwrap();
        clore_2025(&mut d, &u);
        return;
    }
    let Ok(sortie) = std::env::var("COMPTA_BANC_SMT_CLOS") else {
        return;
    };
    let c = lu(&d, &u, 0);
    let ecriture = c.ecritures[&c.smt.a_ventiler[0].ecriture].clone();
    let mut tapes = vec![String::new(); RUBRIQUES.len()];
    tapes[0] = "100 000".into();
    tapes[8] = "10 000".into();
    garder_ventilation(&mut d, &u, &ecriture, &tapes).unwrap();
    std::fs::create_dir_all(&sortie).unwrap();
    let onglets = [Onglet::Bilan, Onglet::Resultat, Onglet::Flux, Onglet::Notes];
    for (i, onglet) in onglets.into_iter().enumerate() {
        let date = jour(2025, 12, 31);
        let p = export::preparer(&d, &u, 0, onglet, (None, Some(2)), date).unwrap();
        let chemin = std::path::Path::new(&sortie).join(format!("{i}.pdf"));
        std::fs::write(chemin, p.rendre(Format::Pdf).unwrap()).unwrap();
    }
    clore_2025(&mut d, &u);
    d.regler_parametre(&u, compta_stockage::ENTREPRISE_INDIVIDUELLE, &true.into())
        .unwrap();
}
