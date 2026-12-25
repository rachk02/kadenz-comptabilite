//! Dossier fictif Voltania à partir de 2025 (voir cloture/essais.rs). Avec
//! `COMPTA_CAPTURES` (dossier), le dernier essai range des images de l'écran.

use std::rc::Rc;

use compta_domaine::Sens::{Credit, Debit};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};

use super::*;
use crate::cloture::essais::{Essai, le};
use crate::{Ecran as EcranSession, SessionApi, Theme};

/// Trésorerie 1 000 - 300, créance 1 180, dette 500, bénéfice 500, un virement
/// non dénoué entre 585 et 588.
fn essai(nom: &str) -> Essai {
    let mut e = Essai::temporaire(nom);
    e.passer(
        "OD",
        le(2025, 1, 10),
        &[("411", Debit, 1_180), ("701", Credit, 1_180)],
    );
    e.passer(
        "OD",
        le(2025, 1, 12),
        &[("521", Debit, 1_000), ("101", Credit, 1_000)],
    );
    e.passer(
        "OD",
        le(2025, 2, 10),
        &[
            ("601", Debit, 680),
            ("401", Credit, 500),
            ("521", Credit, 180),
        ],
    );
    e.passer(
        "OD",
        le(2025, 2, 11),
        &[("585", Debit, 120), ("521", Credit, 120)],
    );
    e.passer(
        "OD",
        le(2025, 2, 12),
        &[("101", Debit, 120), ("588", Credit, 120)],
    );
    e
}

fn vue(e: &Essai, periode: i32, aujourd_hui: NaiveDate) -> Vue {
    presenter(lire(&e.d, &e.u, -1, periode, aujourd_hui).unwrap().unwrap())
}

fn carte<'a>(vue: &'a Vue, titre: &str) -> &'a Carte {
    vue.cartes.iter().find(|c| c.titre == titre).unwrap()
}

fn somme(detail: &Detail) -> i64 {
    detail
        .lignes
        .iter()
        .map(|l| l[5].replace('\u{a0}', "").parse::<i64>().unwrap())
        .sum()
}

#[test]
fn chaque_montant_est_la_somme_de_son_detail() {
    let e = essai("tdb detail");
    let v = vue(&e, 0, le(2025, 2, 1));
    for (titre, attendu) in [
        ("Trésorerie", "700"),
        ("Créances", "1\u{a0}180"),
        ("Dettes", "500"),
        ("Résultat provisoire", "500"),
    ] {
        let c = carte(&v, titre);
        assert_eq!(c.montant, attendu, "{titre}");
        let d = &v.details[usize::try_from(c.id).unwrap()];
        assert_eq!(montant(Montant::new(somme(d))), d.total);
        assert_eq!(d.total, c.montant);
    }
    assert_eq!(carte(&v, "Résultat provisoire").note, "Bénéfice");
    assert_eq!(carte(&v, "Trésorerie").periode, "Au 31/12/2025");
    let creances = &v.details[usize::try_from(carte(&v, "Créances").id).unwrap()];
    assert_eq!(creances.lignes[0][0], "10/01/2025");
    assert_eq!(creances.lignes[0][4], "Câblage d'essai, pièce n° 1");
}

#[test]
fn les_comptes_d_attente_se_lisent_un_par_un() {
    let e = essai("tdb attente");
    let v = vue(&e, 0, le(2025, 2, 1));
    let attente: Vec<&Alerte> = v
        .alertes
        .iter()
        .filter(|a| a.titre == "Compte d'attente non soldé")
        .collect();
    // Les deux soldes opposés ne se compensent pas.
    assert_eq!(attente.len(), 2);
    assert!(attente[0].texte.starts_with("585 "));
    assert!(attente[0].texte.ends_with("solde débiteur de 120."));
    assert!(attente[1].texte.ends_with("solde créditeur de 120."));
    let d = &v.details[usize::try_from(attente[1].id).unwrap()];
    assert_eq!(d.total, "-120");
    assert_eq!(somme(d), -120);
    // En janvier, rien n'est encore passé par ces comptes.
    let janvier = vue(&e, 1, le(2025, 2, 1));
    assert!(janvier.alertes.is_empty());
    assert_eq!(carte(&janvier, "Trésorerie").montant, "1\u{a0}000");
    assert_eq!(
        carte(&janvier, "Résultat provisoire").periode,
        "Du 01/01/2025 au 31/01/2025"
    );
    assert_eq!(carte(&janvier, "Dettes").montant, "Aucune dette");
    assert_eq!(carte(&janvier, "Dettes").id, -1);
}

#[test]
fn l_article_22_suit_la_date() {
    let e = essai("tdb article 22");
    let texte = |aujourd_hui| {
        vue(&e, 0, aujourd_hui)
            .alertes
            .into_iter()
            .find(|a| a.titre.ends_with("(article 22)"))
            .map(|a| a.texte)
    };
    assert_eq!(texte(le(2025, 2, 1)), None);
    assert_eq!(
        texte(le(2025, 4, 10)).unwrap(),
        "La clôture du mois de janvier 2025 approche de sa date limite, le 30/04/2025."
    );
    assert!(
        texte(le(2025, 5, 10))
            .unwrap()
            .ends_with("du 30/04/2025, selon une des deux lectures.")
    );
    assert!(
        texte(le(2025, 7, 10))
            .unwrap()
            .ends_with("a passé sa date limite du 30/04/2025.")
    );
}

#[test]
fn un_brouillard_se_dit_sans_compter() {
    let mut e = essai("tdb brouillard");
    let p = e.piece(
        "OD",
        le(2025, 3, 3),
        &[("521", Debit, 9_999), ("701", Credit, 9_999)],
    );
    e.d.enregistrer_brouillon(&e.u, None, &p).unwrap();
    let v = vue(&e, 0, le(2025, 2, 1));
    assert_eq!(carte(&v, "Trésorerie").montant, "700");
    assert_eq!(v.alertes[0].code, VERS_BROUILLARD);
    assert!(v.alertes[0].texte.starts_with("1 brouillard "));
}

#[test]
fn un_dossier_vide_ne_montre_pas_de_zero() {
    let e = Essai::temporaire("tdb vide");
    let v = vue(&e, 0, le(2025, 2, 1));
    assert!(v.cartes.iter().all(|c| c.id == -1));
    let textes: Vec<&str> = v.cartes.iter().map(|c| c.montant.as_str()).collect();
    assert_eq!(
        textes,
        [
            "Aucune écriture",
            "Aucune créance",
            "Aucune dette",
            "Aucune écriture"
        ]
    );
    assert!(v.alertes.is_empty() && v.details.is_empty());
}

#[test]
fn un_client_qui_a_tout_paye_ne_laisse_aucune_creance() {
    let mut e = Essai::temporaire("tdb solde");
    e.passer(
        "OD",
        le(2025, 1, 10),
        &[("411", Debit, 1_180), ("701", Credit, 1_180)],
    );
    e.passer(
        "OD",
        le(2025, 1, 20),
        &[("521", Debit, 1_180), ("411", Credit, 1_180)],
    );
    let v = vue(&e, 0, le(2025, 2, 1));
    assert_eq!(carte(&v, "Créances").montant, "Aucune créance");
    assert_eq!(carte(&v, "Trésorerie").montant, "1\u{a0}180");
}

#[test]
fn un_a_nouveau_se_montre_et_se_trie_a_sa_date_de_valeur() {
    let e = essai("tdb a nouveau");
    let ligne = |journal: &str, numero, enregistrement, valeur| LigneSource {
        ecriture: RefEcriture {
            exercice: CodeExercice::nouveau("2026").unwrap(),
            journal: CodeJournal::nouveau(journal).unwrap(),
            numero,
        },
        date_enregistrement: enregistrement,
        date_valeur: valeur,
        compte: e.compte("521"),
        sens: Debit,
        montant: Montant::new(100),
    };
    let chiffre = Chiffre::de(
        Orientation::Debit,
        vec![
            ligne("OD", 1, le(2026, 1, 5), le(2026, 1, 5)),
            ligne(JOURNAL_A_NOUVEAUX, 1, le(2026, 3, 15), le(2026, 1, 1)),
        ],
    )
    .unwrap();
    let mut d = Vec::new();
    ranger(&mut d, "Trésorerie".into(), &chiffre, &Pieces::new());
    let dates: Vec<&str> = d[0].lignes.iter().map(|l| l[0].as_str()).collect();
    assert_eq!(dates, ["01/01/2026", "05/01/2026"]);
}

#[test]
fn apres_la_cloture_l_exercice_suivant_est_montre_par_defaut() {
    let mut e = essai("tdb cloture");
    crate::cloture::creer_exercice(&mut e.d, &e.u, 2026).unwrap();
    let defaut = |e: &Essai| {
        lire(&e.d, &e.u, -1, 0, le(2026, 2, 1))
            .unwrap()
            .unwrap()
            .exercice
    };
    assert_eq!(defaut(&e), 0);
    for m in 1..12 {
        crate::cloture::clore_mois(&mut e.d, &e.u, le(2025, m, 1), le(2026, 2, 1)).unwrap();
    }
    crate::cloture::clore_exercice(
        &mut e.d,
        &e.u,
        &CodeExercice::nouveau("2025").unwrap(),
        le(2026, 2, 1),
        &compta_stockage::Suivi::default(),
    )
    .unwrap();
    assert_eq!(defaut(&e), 1);
}

struct Plateforme(Rc<MinimalSoftwareWindow>);

// Sans relais de boucle d'événements : celui du processus sert d'autres essais.
impl Platform for Plateforme {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

struct Banc {
    f: FenetrePrincipale,
    fenetre: Rc<MinimalSoftwareWindow>,
}

impl Banc {
    fn image(&self, nom: &str, large: u32, haut: u32) {
        self.fenetre.set_size(slint::PhysicalSize::new(large, haut));
        let mut image = vec![slint::Rgb8Pixel::default(); (large * haut) as usize];
        for _ in 0..25 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
            self.fenetre.request_redraw();
            self.fenetre.draw_if_needed(|r| {
                r.render(&mut image, large as usize);
            });
        }
        let Some(dossier) = std::env::var_os("COMPTA_CAPTURES") else {
            return;
        };
        let chemin = std::path::Path::new(&dossier).join(format!("{nom}.png"));
        let mut codeur = png::Encoder::new(std::fs::File::create(chemin).unwrap(), large, haut);
        codeur.set_color(png::ColorType::Rgb);
        codeur.set_depth(png::BitDepth::Eight);
        let octets: Vec<u8> = image.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        codeur
            .write_header()
            .unwrap()
            .write_image_data(&octets)
            .unwrap();
    }

    fn clic(&self, x: f32, y: f32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        self.fenetre
            .dispatch_event(WindowEvent::PointerMoved { position });
        self.fenetre
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        self.fenetre
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    }

    fn echap(&self) {
        self.touche(slint::platform::Key::Escape);
    }

    fn touche(&self, touche: slint::platform::Key) {
        use slint::platform::WindowEvent;
        let text: SharedString = touche.into();
        self.fenetre
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.fenetre
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
}

#[test]
fn changer_d_exercice_ramene_la_liste_des_mois() {
    let mut e = essai("tdb listes");
    crate::cloture::creer_exercice(&mut e.d, &e.u, 2026).unwrap();
    let fenetre = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    fenetre.set_size(slint::PhysicalSize::new(1200, 791));
    slint::platform::set_platform(Box::new(Plateforme(fenetre.clone()))).unwrap();
    let f = FenetrePrincipale::new().unwrap();
    let (envoi, _ordres) = std::sync::mpsc::channel();
    installer(&f, envoi);
    f.global::<SessionApi>()
        .set_ecran(EcranSession::Application);
    f.show().unwrap();
    let b = Banc { f, fenetre };
    b.image("listes-0", 1200, 791);
    let api = b.f.global::<TableauDeBordApi>();
    // La réponse du fil de travail, jouée à la main.
    let repondre = || {
        api.set_lecture(false);
        let lu = lire(
            &e.d,
            &e.u,
            api.get_exercice(),
            api.get_periode(),
            le(2025, 2, 1),
        );
        montrer(&b.f, Some(presenter(lu.unwrap().unwrap())));
        b.image("listes", 1200, 791);
    };
    // Clic sur la liste, flèche, Entrée.
    let choisir = |x: f32, touche: slint::platform::Key| {
        b.clic(x, 83.0);
        b.image("listes-ouverte", 1200, 791);
        b.touche(touche);
        b.touche(slint::platform::Key::Return);
        repondre();
    };
    repondre();
    choisir(1087.0, slint::platform::Key::DownArrow);
    assert_eq!(api.get_periode(), 1);
    choisir(920.0, slint::platform::Key::DownArrow);
    assert_eq!((api.get_exercice(), api.get_periode()), (1, 0));
    // Une liste restée sur l'ancien mois sauterait au deuxième.
    choisir(1087.0, slint::platform::Key::DownArrow);
    assert_eq!(api.get_periode(), 1);

    api.invoke_oublier();
    assert_eq!((api.get_exercice(), api.get_periode()), (-1, 0));
    repondre();
    choisir(920.0, slint::platform::Key::DownArrow);
    assert_eq!(api.get_exercice(), 1);
}

#[test]
fn l_ecran_s_ouvre_se_referme_et_s_oublie() {
    let mut e = essai("tdb ecran");
    let p = e.piece(
        "OD",
        le(2025, 3, 3),
        &[("521", Debit, 1), ("701", Credit, 1)],
    );
    e.d.enregistrer_brouillon(&e.u, None, &p).unwrap();
    let fenetre = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    fenetre.set_size(slint::PhysicalSize::new(1200, 791));
    slint::platform::set_platform(Box::new(Plateforme(fenetre.clone()))).unwrap();
    let f = FenetrePrincipale::new().unwrap();
    let (envoi, _ordres) = std::sync::mpsc::channel();
    installer(&f, envoi);
    f.global::<SessionApi>()
        .set_ecran(EcranSession::Application);
    f.show().unwrap();
    let b = Banc { f, fenetre };
    b.image("attente", 1200, 791);
    let api = b.f.global::<TableauDeBordApi>();
    api.set_lecture(false);
    montrer(&b.f, Some(vue(&e, 0, le(2025, 7, 10))));
    b.image("clair", 1200, 791);
    b.image("etroit", 1000, 680);
    b.f.global::<Theme>().set_mode(2);
    b.image("sombre", 1200, 791);
    b.f.global::<Theme>().set_mode(1);
    b.f.global::<Theme>().set_couleur(2);
    b.image("couleur", 1200, 791);

    api.invoke_ouvrir(0);
    assert!(api.get_detail_ouvert());
    b.image("detail", 1200, 791);
    b.echap();
    assert!(!api.get_detail_ouvert(), "Échap ne ferme pas le détail");

    // Clic sur la première carte, puis Échap : la page a gardé le clavier.
    b.image("retour", 1200, 791);
    b.clic(400.0, 120.0);
    b.image("detail-clic", 1200, 791);
    assert!(api.get_detail_ouvert(), "le clic n'ouvre pas la carte");
    b.echap();
    assert!(!api.get_detail_ouvert());

    api.invoke_aller(VERS_EXERCICE);
    assert!(b.f.get_page() == Page::Cloture);
    assert_eq!(b.f.global::<ClotureApi>().get_onglet(), 1);

    api.invoke_oublier();
    assert_eq!(api.get_cartes().row_count(), 0);
    assert_eq!(api.get_alertes().row_count(), 0);
    assert_eq!(api.get_exercices().row_count(), 0);
    assert_eq!(api.get_exercice(), -1);
}
