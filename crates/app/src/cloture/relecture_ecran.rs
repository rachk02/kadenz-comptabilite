//! Relecture contradictoire des écrans Clôture et TVA. Le relais de la boucle
//! d'événements est unique par processus : les essais passent un à un.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, MutexGuard, PoisonError};

use compta_domaine::Sens::{Credit, Debit};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{EventLoopProxy, Platform, WindowAdapter};

use super::essais::{Essai, le};
use super::*;
use crate::{Ecran as EcranSession, SessionApi, TvaApi};

type Tache = Box<dyn FnOnce() + Send>;

static TOUR: Mutex<()> = Mutex::new(());
static TACHES: Mutex<VecDeque<Tache>> = Mutex::new(VecDeque::new());
static RELAIS_POSE: AtomicBool = AtomicBool::new(false);

struct File;

fn taches() -> MutexGuard<'static, VecDeque<Tache>> {
    TACHES.lock().unwrap_or_else(PoisonError::into_inner)
}

impl EventLoopProxy for File {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, t: Tache) -> Result<(), slint::EventLoopError> {
        taches().push_back(t);
        Ok(())
    }
}

struct Plateforme(Rc<MinimalSoftwareWindow>);

impl Platform for Plateforme {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        (!RELAIS_POSE.swap(true, Ordering::SeqCst))
            .then(|| Box::new(File) as Box<dyn EventLoopProxy>)
    }
}

struct Banc {
    f: FenetrePrincipale,
    fenetre: Rc<MinimalSoftwareWindow>,
    ordres: Receiver<Ordre>,
    _tour: MutexGuard<'static, ()>,
}

impl Banc {
    fn neuf() -> Self {
        let tour = TOUR.lock().unwrap_or_else(PoisonError::into_inner);
        // Restes de l'essai précédent : ils visent sa fenêtre.
        taches().clear();
        let fenetre = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        fenetre.set_size(slint::PhysicalSize::new(1280, 860));
        slint::platform::set_platform(Box::new(Plateforme(fenetre.clone()))).unwrap();
        let f = FenetrePrincipale::new().unwrap();
        let (envoi, ordres) = mpsc::channel();
        installer(&f, envoi.clone());
        crate::tva::installer(&f, envoi.clone());
        crate::etats::installer(&f, envoi);
        Banc {
            f,
            fenetre,
            ordres,
            _tour: tour,
        }
    }

    /// Boucle d'événements : réponses postées, puis rappels `changed` et dessin.
    fn tourner(&self) {
        for _ in 0..5 {
            loop {
                let t = taches().pop_front();
                let Some(t) = t else { break };
                t();
            }
            slint::platform::update_timers_and_animations();
            self.fenetre.request_redraw();
            let mut image = vec![slint::Rgb8Pixel::default(); 1280 * 860];
            self.fenetre.draw_if_needed(|r| {
                r.render(&mut image, 1280);
            });
        }
    }

    /// Le fil de travail : un ordre après l'autre.
    fn travailler(&self, e: &mut Essai) {
        while let Ok(ordre) = self.ordres.try_recv() {
            if let Ordre::Travail(t) = ordre {
                let _ = t(Some((&mut e.d, &e.u)));
            }
        }
    }
}

fn essai_tva(nom: &str) -> Essai {
    let mut e = Essai::temporaire(nom);
    e.passer(
        "OD",
        le(2025, 1, 10),
        &[
            ("411", Debit, 1_180),
            ("701", Credit, 1_000),
            ("443", Credit, 180),
        ],
    );
    e.passer(
        "OD",
        le(2025, 2, 10),
        &[
            ("411", Debit, 590),
            ("701", Credit, 500),
            ("443", Credit, 90),
        ],
    );
    e
}

#[test]
fn tva_un_detail_ouvert_pendant_la_lecture_reste_sur_l_ancienne_periode() {
    let mut e = essai_tva("rel tva perime");
    let b = Banc::neuf();
    let api = b.f.global::<TvaApi>();
    api.invoke_afficher();
    b.travailler(&mut e);
    b.tourner();
    // L'utilisateur choisit février ; avant la réponse, il clique un montant encore affiché.
    api.set_periode(2);
    api.invoke_afficher();
    api.invoke_ouvrir(0);
    b.travailler(&mut e);
    b.tourner();
    assert_eq!(api.get_periode(), 2);
    assert!(
        !api.get_detail_ouvert(),
        "détail périmé affiché sous février 2025 : « {} », total {}",
        api.get_detail_titre(),
        api.get_detail_total()
    );
}

fn ouvrir_cloture(e: &mut Essai) -> Banc {
    let b = Banc::neuf();
    b.f.global::<SessionApi>()
        .set_ecran(EcranSession::Application);
    b.f.show().unwrap();
    b.f.set_page(Page::Cloture);
    b.tourner();
    b.travailler(e);
    b.tourner();
    b
}

fn partir_et_revenir(e: &mut Essai, b: &Banc) -> String {
    b.f.set_page(Page::Brouillard);
    b.tourner();
    b.travailler(e);
    b.tourner();
    b.f.set_page(Page::Cloture);
    b.tourner();
    b.f.global::<ClotureApi>().get_message().to_string()
}

#[test]
fn cloture_un_refus_reel_recu_hors_de_l_ecran_est_perdu() {
    let mut e = Essai::temporaire("rel refus");
    let b = ouvrir_cloture(&mut e);
    b.f.global::<ClotureApi>().invoke_clore_mois();
    // Un brouillard de janvier apparaît avant l'exécution : le stockage refuse.
    let p = e.piece(
        "OD",
        le(2025, 1, 3),
        &[("521", Debit, 1), ("701", Credit, 1)],
    );
    e.d.enregistrer_brouillon(&e.u, None, &p).unwrap();
    let message = partir_et_revenir(&mut e, &b);
    assert_eq!(
        e.d.calendrier(&e.u).unwrap().exercices()[0].periodes_closes(),
        0
    );
    assert!(
        !message.is_empty(),
        "clôture refusée, aucun message au retour"
    );
}

#[test]
fn cloture_une_reussite_recue_hors_de_l_ecran_est_perdue() {
    let mut e = Essai::temporaire("rel reussite");
    let b = ouvrir_cloture(&mut e);
    b.f.global::<ClotureApi>().invoke_clore_mois();
    let message = partir_et_revenir(&mut e, &b);
    assert_eq!(
        e.d.calendrier(&e.u).unwrap().exercices()[0].periodes_closes(),
        1
    );
    assert!(!message.is_empty(), "mois clos, aucun message au retour");
}

#[test]
fn essai_dossier_referme_pendant_un_geste() {
    let mut e = Essai::temporaire("rel referme");
    let b = ouvrir_cloture(&mut e);
    let api = b.f.global::<ClotureApi>();
    api.invoke_clore_mois();
    api.invoke_oublier();
    b.travailler(&mut e);
    b.tourner();
    assert_eq!(api.get_message(), "");
    assert!(!api.get_occupe());
    assert_eq!(slint::Model::row_count(&api.get_mois()), 0);
}

#[test]
fn cloture_occupee_sans_fin_si_le_travail_ne_repond_pas() {
    let mut e = Essai::temporaire("rel panne");
    let b = ouvrir_cloture(&mut e);
    let api = b.f.global::<ClotureApi>();
    api.invoke_clore_mois();
    // Ce que fait Session::executer après une panique : l'ordre est perdu.
    while b.ordres.try_recv().is_ok() {}
    b.tourner();
    b.f.set_page(Page::Brouillard);
    b.tourner();
    b.f.set_page(Page::Cloture);
    b.tourner();
    assert!(
        !api.get_occupe(),
        "écran occupé sans fin, avancement « {} »",
        api.get_avancement()
    );
}

#[test]
fn essai_droits_des_reglages_tva() {
    let mut e = essai_tva("rel droits");
    let compte = e.compte("443");
    crate::tva::ajouter_taux(&mut e.d, &e.u, "Essai", "10", compte.as_str()).unwrap();
    for (nom, role) in [
        ("saisie", compta_stockage::Role::Saisie),
        ("lecture", compta_stockage::Role::Consultation),
    ] {
        let mdp = "Mot-de-passe d'essai é1";
        e.d.creer_utilisateur(
            &e.u,
            &compta_stockage::NouvelUtilisateur {
                nom_complet: nom.into(),
                identifiant: nom.into(),
                mot_de_passe: mdp.into(),
                role,
            },
        )
        .unwrap();
        let u = e.d.connecter(nom, mdp).unwrap();
        let taux = e.d.taux_tva().unwrap();
        assert!(crate::tva::basculer_journal(&mut e.d, &u, "OD").is_err());
        assert!(crate::tva::ajouter_taux(&mut e.d, &u, "B", "5", "4451").is_err());
        assert!(crate::tva::retirer_taux(&mut e.d, &u, &taux[0]).is_err());
        assert_eq!(e.d.taux_tva().unwrap(), taux);
        assert!(e.d.journaux_de_liquidation_tva().unwrap().is_empty());
    }
}

#[test]
fn essai_tva_accord_avec_le_domaine() {
    let mut e = essai_tva("rel accord");
    e.passer(
        "OD",
        le(2025, 2, 11),
        &[
            ("601", Debit, 200),
            ("445", Debit, 36),
            ("521", Credit, 236),
        ],
    );
    e.passer(
        "BQ",
        le(2025, 2, 5),
        &[("443", Debit, 180), ("444", Credit, 180)],
    );
    crate::tva::basculer_journal(&mut e.d, &e.u, "BQ").unwrap();
    let (c, d) = (e.compte("443"), e.compte("445"));
    crate::tva::ajouter_taux(&mut e.d, &e.u, "A", "10", c.as_str()).unwrap();
    crate::tva::ajouter_taux(&mut e.d, &e.u, "B", "5", d.as_str()).unwrap();
    let b = Banc::neuf();
    let api = b.f.global::<TvaApi>();
    api.set_periode(2);
    api.invoke_afficher();
    b.travailler(&mut e);
    b.tourner();
    let code = CodeExercice::nouveau("2025").unwrap();
    let an = compta_domaine::CodeJournal::nouveau("AN").unwrap();
    let etat =
        e.d.etat_tva(
            &e.u,
            &code,
            Some(le(2025, 2, 1)),
            Some(le(2025, 2, 28)),
            &[an],
        )
        .unwrap()
        .etat;
    let rangees: Vec<(String, Vec<String>)> = slint::Model::iter(&api.get_rangees())
        .map(|r| {
            (
                r.titre.to_string(),
                slint::Model::iter(&r.cellules)
                    .map(|c| c.to_string())
                    .collect(),
            )
        })
        .collect();
    println!("{rangees:?}");
    let total = &rangees.iter().find(|r| r.0 == "février 2025").unwrap().1;
    let attendu =
        [etat.collectee, etat.deductible, etat.ecart, etat.a_payer].map(|m| m.unites().to_string());
    assert_eq!(total[..], attendu[..]);
    let taux_a = &rangees.iter().find(|r| r.0.starts_with("A (")).unwrap().1;
    let taux_b = &rangees.iter().find(|r| r.0.starts_with("B (")).unwrap().1;
    assert_eq!(
        (taux_a[0].as_str(), taux_b[1].as_str()),
        (attendu[0].as_str(), attendu[1].as_str())
    );
}

#[test]
fn essai_tva_selecteur_remis_a_la_fermeture() {
    let mut e = essai_tva("rel selecteur");
    creer_exercice(&mut e.d, &e.u, 2026).unwrap();
    let b = Banc::neuf();
    let session = b.f.global::<SessionApi>();
    session.set_ecran(EcranSession::Application);
    b.f.show().unwrap();
    b.f.set_page(Page::Tva);
    b.tourner();
    b.travailler(&mut e);
    b.tourner();
    let api = b.f.global::<TvaApi>();
    crate::exercice::choisir(1);
    api.invoke_afficher();
    b.travailler(&mut e);
    b.tourner();
    assert_eq!(api.get_exercice(), 1);
    session.set_ecran(EcranSession::Choix);
    b.tourner();
    assert_eq!(
        api.get_exercice(),
        -1,
        "le prochain dossier s'ouvrirait sur un exercice imposé"
    );
}

#[test]
fn cloture_le_report_propose_est_refuse_a_coup_sur() {
    let mut e = Essai::temporaire("rel report");
    e.passer(
        "OD",
        le(2025, 3, 5),
        &[("521", Debit, 500), ("701", Credit, 500)],
    );
    creer_exercice(&mut e.d, &e.u, 2026).unwrap();
    for m in 1..=11 {
        clore_mois(&mut e.d, &e.u, le(2025, m, 1), aujourd_hui(), None).unwrap();
    }
    let code = CodeExercice::nouveau("2025").unwrap();
    clore_exercice(
        &mut e.d,
        &e.u,
        &code,
        aujourd_hui(),
        None,
        &Suivi::default(),
    )
    .unwrap();
    // Une écriture de plus au journal AN de 2026, saisie à la main.
    e.passer(
        "AN",
        le(2026, 1, 1),
        &[("521", Debit, 7), ("701", Credit, 7)],
    );
    let vue = presenter(&lire(&e.d, &e.u, aujourd_hui(), true).unwrap());
    // Le bouton se montre, inactif, et dit pourquoi ; le stockage refuserait pareil.
    assert!(vue.a_reporter.is_some() && vue.raison_reporter.contains("doublerait"));
    let refus = reporter(&mut e.d, &e.u, &code, &Suivi::default()).unwrap_err();
    assert!(
        refus.starts_with("Report refusé.") && !refus.contains("puis clôturez"),
        "{refus}"
    );
}

impl Banc {
    fn image(&self) -> Vec<slint::Rgb8Pixel> {
        slint::platform::update_timers_and_animations();
        self.fenetre.request_redraw();
        let mut image = vec![slint::Rgb8Pixel::default(); 1280 * 860];
        self.fenetre.draw_if_needed(|r| {
            r.render(&mut image, 1280);
        });
        image
    }

    fn un_ordre(&self) -> crate::session::Travail {
        match self.ordres.try_recv() {
            Ok(Ordre::Travail(t)) => t,
            _ => panic!("un travail attendu"),
        }
    }
}

#[test]
fn seconde_erreur_de_relecture_masquee_par_le_succes() {
    let mut e = Essai::temporaire("rel masque");
    let b = ouvrir_cloture(&mut e);
    let api = b.f.global::<ClotureApi>();
    api.invoke_clore_mois();
    let _ = b.un_ordre()(Some((&mut e.d, &e.u)));
    b.tourner();
    // La relecture qui suit le geste échoue.
    let _ = b.un_ordre()(None);
    b.tourner();
    assert!(
        api.get_erreur(),
        "écran vidé, titre « {} », seul message : « {} »",
        api.get_titre_exercice(),
        api.get_message()
    );
}

#[test]
fn seconde_motif_du_report_jamais_affiche() {
    use std::hash::{DefaultHasher, Hasher};
    let mut e = Essai::temporaire("rel motif");
    let b = ouvrir_cloture(&mut e);
    let api = b.f.global::<ClotureApi>();
    api.set_onglet(1);
    b.tourner();
    b.travailler(&mut e);
    b.tourner();
    api.set_texte_reporter("Reporter les à-nouveaux de 2025".into());
    let empreinte = || {
        let mut h = DefaultHasher::new();
        for p in b.image() {
            h.write(&[p.r, p.g, p.b]);
        }
        h.finish()
    };
    let survoler = |x: f32, y: f32| {
        b.f.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(x, y),
            });
        b.tourner();
    };
    let balayer = |motif: &str| {
        api.set_raison_reporter(motif.into());
        survoler(1.0, 859.0);
        let repos = empreinte();
        let mut vues = Vec::new();
        for y in (70..230).step_by(20) {
            for x in (560..1260).step_by(70) {
                survoler(x as f32, y as f32);
                vues.push(empreinte());
            }
        }
        (repos, vues)
    };
    let (repos, a) = balayer("Le compte 521 est fermé mais garde un solde à reporter.");
    assert!(
        a.iter().any(|v| *v != repos),
        "témoin : aucun survol ne change l'écran"
    );
    let (_, c) = balayer("Votre rôle ne permet pas de clôturer.");
    assert!(
        a != c,
        "deux motifs différents, écrans identiques partout, survol compris"
    );
}

#[test]
fn seconde_tva_erreur_de_relecture_masquee_par_un_succes() {
    let mut e = essai_tva("rel tva masque");
    let b = Banc::neuf();
    let api = b.f.global::<TvaApi>();
    api.invoke_afficher();
    b.travailler(&mut e);
    b.tourner();
    api.set_message("Taux ajouté.".into());
    api.set_periode(2);
    api.invoke_afficher();
    let _ = b.un_ordre()(None);
    b.tourner();
    assert!(
        api.get_erreur(),
        "chiffres vidés ({} rangées), seul message : « {} »",
        slint::Model::row_count(&api.get_rangees()),
        api.get_message()
    );
}

#[test]
fn seconde_tva_refus_recu_hors_de_la_page_est_perdu() {
    let mut e = essai_tva("rel tva refus");
    let b = Banc::neuf();
    b.f.global::<SessionApi>()
        .set_ecran(EcranSession::Application);
    b.f.show().unwrap();
    b.f.set_page(Page::Tva);
    b.tourner();
    b.travailler(&mut e);
    b.tourner();
    let api = b.f.global::<TvaApi>();
    api.set_nouveau_libelle("Essai".into());
    api.set_nouveau_taux("abc".into());
    api.set_nouveaux_comptes("443".into());
    api.invoke_ajouter_taux();
    b.f.set_page(Page::Brouillard);
    b.tourner();
    b.travailler(&mut e);
    b.tourner();
    b.travailler(&mut e);
    b.f.set_page(Page::Tva);
    b.tourner();
    assert!(
        !api.get_message().is_empty(),
        "réglage refusé, aucun message au retour"
    );
}

/// Une case de note garde le clavier : la première frappe remanie la page, qui
/// ne doit pas reconstruire les cases.
#[test]
fn note_en_grille_la_case_garde_la_frappe_entiere() {
    use slint::Model;
    let mut e = Essai::temporaire("cases de note");
    e.passer(
        "OD",
        le(2025, 1, 10),
        &[("26", Debit, 2_000), ("701", Credit, 2_000)],
    );
    let b = Banc::neuf();
    b.f.global::<SessionApi>()
        .set_ecran(EcranSession::Application);
    b.f.show().unwrap();
    b.f.set_page(Page::EtatsFinanciers);
    b.tourner();
    let api = b.f.global::<crate::EtatsApi>();
    api.invoke_afficher();
    b.travailler(&mut e);
    b.tourner();
    api.set_onglet(3);
    b.tourner();
    let rang = api
        .get_notes()
        .iter()
        .position(|n| n.numero == "4")
        .unwrap();
    api.invoke_choisir_note(i32::try_from(rang).unwrap());
    b.tourner();
    if let Ok(chemin) = std::env::var("COMPTA_ESSAI_IMAGE") {
        b.fenetre.request_redraw();
        let mut image = vec![slint::Rgb8Pixel::default(); 1280 * 860];
        b.fenetre.draw_if_needed(|r| {
            r.render(&mut image, 1280);
        });
        let mut ppm = b"P6 1280 860 255\n".to_vec();
        ppm.extend(image.iter().flat_map(|p| [p.r, p.g, p.b]));
        std::fs::write(chemin, ppm).unwrap();
    }
    // La case « Prêts et créances », colonne « Année N-1 ».
    let position = slint::LogicalPosition::new(878.0, 390.0);
    let button = slint::platform::PointerEventButton::Left;
    use slint::platform::WindowEvent;
    b.fenetre
        .dispatch_event(WindowEvent::PointerMoved { position });
    b.fenetre
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    b.fenetre
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    b.tourner();
    for c in ["4", "5", "6"] {
        let text = slint::SharedString::from(c);
        b.fenetre
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        b.fenetre.dispatch_event(WindowEvent::KeyReleased { text });
        b.tourner();
    }
    assert_eq!(crate::etats::cases_tapees(), ["456"]);
    // Le modèle suit : une case redessinée montre ce qui a été tapé.
    let montrees: Vec<String> = api
        .get_note_tableaux()
        .iter()
        .flat_map(|t| t.lignes.iter().collect::<Vec<_>>())
        .flat_map(|l| l.cases.iter().collect::<Vec<_>>())
        .filter(|k| k.editable && !k.texte.is_empty())
        .map(|k| k.texte.to_string())
        .collect();
    assert_eq!(montrees, ["456"]);
}

#[test]
fn etats_au_retour_a_l_exercice_par_defaut_rien_de_l_ancien_ni_export() {
    let b = Banc::neuf();
    let api = b.f.global::<crate::EtatsApi>();
    api.set_smt(true);
    api.set_code("2026".into());
    let exercices = vec![slint::SharedString::from("2026")];
    api.set_exercices(slint::ModelRc::new(slint::VecModel::from(exercices)));
    crate::exercice::choisir(-1);
    api.invoke_afficher();
    assert_eq!(api.get_code(), "", "l'ancien exercice reste à l'écran");
    api.invoke_exporter(0);
    assert!(!api.get_export_en_cours(), "export pendant la lecture");
}

#[test]
fn une_entree_maintenue_ne_confirme_pas() {
    use slint::platform::{Key, WindowEvent};
    let b = Banc::neuf();
    b.f.show().unwrap();
    let demande = b.f.global::<crate::Confirmation>();
    demande.invoke_demander("Essai ?".into(), "Faire".into(), false);
    b.tourner();
    let text = slint::SharedString::from(Key::Return);
    b.fenetre
        .dispatch_event(WindowEvent::KeyPressRepeated { text: text.clone() });
    b.tourner();
    assert!(demande.get_ouverte(), "la répétition a confirmé");
    b.fenetre.dispatch_event(WindowEvent::KeyPressed { text });
    b.tourner();
    assert!(!demande.get_ouverte() && demande.get_accepte());
}
