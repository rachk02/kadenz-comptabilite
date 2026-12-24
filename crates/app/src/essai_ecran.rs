//! Pilote d'essai sans fenêtre (mode debug seulement) : l'interface est dessinée en
//! mémoire par le rendu logiciel, celui de l'application par défaut, et reçoit des clics et
//! des touches simulés. Rien ne s'ouvre à l'écran, la souris reste libre.
//!
//! `COMPTA_ESSAI_PILOTE` : dossier où le pilote lit `ordres.txt`, une action par
//! ligne, au fur et à mesure qu'elles y sont ajoutées, et range ses images PNG.
//! Actions : `taille L H`, `attendre MS`, `survol X Y`, `clic X Y`, `double X Y`,
//! `appui X Y`, `relache X Y`, `molette X Y DY`, `texte ...`, `touche NOM`,
//! `ctrl LETTRE`, `double-entree`, `dessin MS` (pas plus d'un dessin toutes les MS), `image NOM`, `rafale NOM ACTION ...`, `fin`.
//!
//! `rafale` joue l'action puis prend six images, vers 0, 40, 80, 120, 160 et 240 ms ;
//! `images.txt` note l'heure réelle de chacune. Tout dessin de plus de 33 ms est noté
//! dans `lentes.txt`, avec le geste en cours.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{
    EventLoopProxy, Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
};
use slint::{LogicalPosition, PhysicalSize, PlatformError, SharedString};

type Tache = Box<dyn FnOnce() + Send>;

#[derive(Clone, Default)]
struct Boucle {
    taches: Arc<Mutex<VecDeque<Tache>>>,
    arret: Arc<AtomicBool>,
}

impl EventLoopProxy for Boucle {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.arret.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn invoke_from_event_loop(&self, tache: Tache) -> Result<(), slint::EventLoopError> {
        self.taches.lock().unwrap().push_back(tache);
        Ok(())
    }
}

struct Pilote {
    fenetre: Rc<MinimalSoftwareWindow>,
    depart: Instant,
    boucle: Boucle,
    dossier: PathBuf,
    /// Écart minimal entre deux dessins réguliers, et heure du dernier.
    cadence: Cell<(Duration, Instant)>,
    /// Dernier ordre lu, pour situer un dessin lent.
    geste: RefCell<String>,
}

/// Instants des images d'une rafale, en millisecondes après le geste.
const RAFALE: [u64; 6] = [0, 40, 80, 120, 160, 240];

/// Au-delà, un dessin est signalé (06-COMPORTEMENT.md, partie 2).
const DESSIN_LENT: Duration = Duration::from_millis(33);

/// Avec `COMPTA_ESSAI_PAGE` (nom d'une page de navigation.slint), l'application
/// s'ouvre sur elle sans dossier, avec un pied de menu fictif ; rend vrai. Sans
/// elle, l'essai suit le vrai parcours.
pub(crate) fn preparer(fenetre: &crate::FenetrePrincipale) -> bool {
    use crate::Page;
    use slint::ComponentHandle;

    let Some(demandee) = std::env::var("COMPTA_ESSAI_PAGE")
        .ok()
        .filter(|p| !p.is_empty())
    else {
        return false;
    };
    fenetre
        .global::<crate::SessionApi>()
        .set_ecran(crate::Ecran::Application);
    let pied = fenetre.global::<crate::Pied>();
    pied.set_utilisateur("Utilisateur d'essai (Administrateur)".into());
    pied.set_etat_donnees("Données enregistrées".into());
    let page = match demandee.as_str() {
        "saisir-ecriture" => Page::SaisirEcriture,
        "brouillard" => Page::Brouillard,
        "journaux" => Page::Journaux,
        "grand-livre" => Page::GrandLivre,
        "balance" => Page::Balance,
        "plan-comptes" => Page::PlanComptes,
        "tiers" => Page::Tiers,
        "lettrage" => Page::Lettrage,
        "banque" => Page::Banque,
        "cloture" => Page::Cloture,
        "etats-financiers" => Page::EtatsFinanciers,
        "tva" => Page::Tva,
        "parametres" => Page::Parametres,
        _ => Page::TableauDeBord,
    };
    fenetre.set_page(page);
    true
}

/// Installe le pilote si `COMPTA_ESSAI_PILOTE` est posé ; vrai s'il l'est.
pub(crate) fn installer() -> bool {
    let Some(dossier) = std::env::var_os("COMPTA_ESSAI_PILOTE").map(PathBuf::from) else {
        return false;
    };
    let fenetre = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    fenetre.set_size(PhysicalSize::new(1280, 860));
    slint::platform::set_platform(Box::new(Pilote {
        fenetre,
        depart: Instant::now(),
        boucle: Boucle::default(),
        dossier,
        geste: RefCell::default(),
        cadence: Cell::new((Duration::ZERO, Instant::now())),
    }))
    .is_ok()
}

impl Platform for Pilote {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.fenetre.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.depart.elapsed()
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(self.boucle.clone()))
    }
    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let ordres = self.dossier.join("ordres.txt");
        let mut lus = 0;
        let mut reprise = Instant::now();
        while !self.boucle.arret.load(Ordering::SeqCst) {
            loop {
                let tache = self.boucle.taches.lock().unwrap().pop_front();
                let Some(tache) = tache else { break };
                tache();
            }
            slint::platform::update_timers_and_animations();
            if Instant::now() >= reprise {
                let texte = std::fs::read_to_string(&ordres).unwrap_or_default();
                // Une ligne sans retour à la ligne est encore en cours d'écriture.
                let complet = texte.rfind('\n').map_or("", |fin| &texte[..fin]);
                if let Some(ligne) = complet.lines().nth(lus) {
                    lus += 1;
                    let pause = self.executer(ligne.trim_start_matches('\u{feff}').trim());
                    reprise = Instant::now() + pause;
                    let _ = std::fs::write(self.dossier.join("fait.txt"), lus.to_string());
                }
            }
            // Dessin régulier, comme à l'écran : les animations et les listes
            // paresseuses avancent avec lui.
            let (ecart, dernier) = self.cadence.get();
            if dernier.elapsed() >= ecart {
                self.dessiner();
                self.cadence.set((ecart, Instant::now()));
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(())
    }
}

impl Pilote {
    fn dessiner(&self) -> Vec<slint::Rgb8Pixel> {
        let taille = self.fenetre.size();
        let mut image =
            vec![slint::Rgb8Pixel::default(); taille.width as usize * taille.height as usize];
        let debut = Instant::now();
        let dessinee = self.fenetre.draw_if_needed(|rendu| {
            rendu.render(&mut image, taille.width as usize);
        });
        let duree = debut.elapsed();
        if dessinee && duree > DESSIN_LENT {
            self.noter(
                "lentes.txt",
                &format!("{} ms : {}", duree.as_millis(), self.geste.borrow()),
            );
        }
        image
    }

    fn noter(&self, fichier: &str, ligne: &str) {
        let ouverture = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dossier.join(fichier));
        if let Ok(mut f) = ouverture {
            let _ = writeln!(f, "{ligne}");
        }
    }

    /// Image entière de l'instant, animations avancées.
    fn saisir_image(&self) -> (PhysicalSize, Vec<slint::Rgb8Pixel>) {
        slint::platform::update_timers_and_animations();
        self.fenetre.request_redraw();
        (self.fenetre.size(), self.dessiner())
    }

    fn enregistrer(&self, nom: &str, taille: PhysicalSize, image: &[slint::Rgb8Pixel]) {
        let chemin = self.dossier.join(nom).with_extension("png");
        if let Err(e) = ecrire_png(&chemin, taille, image) {
            crate::donnees::consigner_erreur(&format!("Image d'essai : {e}"));
        }
    }

    /// Joue l'action puis prend les images de la rafale, écrites après coup pour ne
    /// pas décaler les instants.
    fn rafale(&self, nom: &str, action: &str) {
        self.executer(action);
        let depart = Instant::now();
        let mut images = Vec::new();
        for instant in RAFALE {
            while depart.elapsed() < Duration::from_millis(instant) {
                slint::platform::update_timers_and_animations();
                self.dessiner();
                std::thread::sleep(Duration::from_millis(4));
            }
            let reel = depart.elapsed().as_millis();
            images.push((instant, reel, self.saisir_image()));
        }
        for (instant, reel, (taille, image)) in images {
            let fichier = format!("{nom}-{instant:03}");
            self.noter("images.txt", &format!("{fichier} {reel} ms"));
            self.enregistrer(&fichier, taille, &image);
        }
    }

    fn evenement(&self, e: WindowEvent) {
        self.fenetre.dispatch_event(e);
    }

    fn touche(&self, texte: SharedString) {
        self.evenement(WindowEvent::KeyPressed {
            text: texte.clone(),
        });
        self.evenement(WindowEvent::KeyReleased { text: texte });
    }

    /// Exécute une action ; rend le délai avant la suivante.
    fn executer(&self, ligne: &str) -> Duration {
        let (action, reste) = ligne.split_once(' ').unwrap_or((ligne, ""));
        if action != "attendre" {
            *self.geste.borrow_mut() = ligne.to_string();
        }
        let n: Vec<f32> = reste
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        let point = || {
            LogicalPosition::new(
                n.first().copied().unwrap_or_default(),
                n.get(1).copied().unwrap_or_default(),
            )
        };
        let button = PointerEventButton::Left;
        let clic = || {
            let position = point();
            self.evenement(WindowEvent::PointerMoved { position });
            self.evenement(WindowEvent::PointerPressed { position, button });
            self.evenement(WindowEvent::PointerReleased { position, button });
        };
        match action {
            "taille" if n.len() == 2 => {
                self.fenetre
                    .set_size(PhysicalSize::new(n[0] as u32, n[1] as u32));
            }
            "attendre" => {
                return Duration::from_millis(n.first().copied().unwrap_or_default() as u64);
            }
            "survol" => self.evenement(WindowEvent::PointerMoved { position: point() }),
            "clic" => clic(),
            "double" => {
                clic();
                clic();
            }
            "appui" => {
                let position = point();
                self.evenement(WindowEvent::PointerMoved { position });
                self.evenement(WindowEvent::PointerPressed { position, button });
            }
            "relache" => self.evenement(WindowEvent::PointerReleased {
                position: point(),
                button,
            }),
            "molette" => self.evenement(WindowEvent::PointerScrolled {
                position: point(),
                delta_x: 0.,
                delta_y: n.get(2).copied().unwrap_or_default(),
            }),
            "texte" => {
                for c in reste.chars() {
                    self.touche(SharedString::from(c));
                }
            }
            "dessin" => {
                let ecart = Duration::from_millis(n.first().copied().unwrap_or_default() as u64);
                self.cadence.set((ecart, Instant::now()));
            }
            // Deux Entrées sans laisser la boucle tourner : un double appui.
            "double-entree" => {
                self.touche(Key::Return.into());
                self.touche(Key::Return.into());
            }
            "ctrl" => {
                let ctrl: SharedString = Key::Control.into();
                self.evenement(WindowEvent::KeyPressed { text: ctrl.clone() });
                self.touche(nommee(reste).unwrap_or_else(|| reste.into()));
                self.evenement(WindowEvent::KeyReleased { text: ctrl });
            }
            "touche" => self.touche(nommee(reste).unwrap_or_else(|| Key::Return.into())),
            "image" => {
                let (taille, image) = self.saisir_image();
                self.enregistrer(reste, taille, &image);
            }
            "rafale" => {
                let (nom, suite) = reste.split_once(' ').unwrap_or((reste, ""));
                self.rafale(nom, suite);
            }
            "fin" => self.boucle.arret.store(true, Ordering::SeqCst),
            _ => {}
        }
        Duration::from_millis(30)
    }
}

/// Touche désignée par son nom dans les ordres.
fn nommee(nom: &str) -> Option<SharedString> {
    let touche = match nom {
        "Tab" => Key::Tab,
        "MajTab" => Key::Backtab,
        "Echap" => Key::Escape,
        "Haut" => Key::UpArrow,
        "Bas" => Key::DownArrow,
        "Effacer" => Key::Backspace,
        "Suppr" => Key::Delete,
        "PageBas" => Key::PageDown,
        "Entree" => Key::Return,
        _ => return None,
    };
    Some(touche.into())
}

fn ecrire_png(
    chemin: &Path,
    taille: PhysicalSize,
    image: &[slint::Rgb8Pixel],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut codeur = png::Encoder::new(std::fs::File::create(chemin)?, taille.width, taille.height);
    codeur.set_color(png::ColorType::Rgb);
    codeur.set_depth(png::BitDepth::Eight);
    codeur.set_compression(png::Compression::Fast);
    let octets: Vec<u8> = image.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    codeur.write_header()?.write_image_data(&octets)?;
    Ok(())
}
