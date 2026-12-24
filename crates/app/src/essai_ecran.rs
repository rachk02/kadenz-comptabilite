//! Pilote d'essai sans fenêtre (mode debug seulement) : l'interface est dessinée en
//! mémoire par le rendu logiciel, celui de l'application par défaut, et reçoit des clics et
//! des touches simulés. Rien ne s'ouvre à l'écran, la souris reste libre.
//!
//! `COMPTA_ESSAI_PILOTE` : dossier où le pilote lit `ordres.txt`, une action par
//! ligne, au fur et à mesure qu'elles y sont ajoutées, et range ses images PNG.
//! Actions : `taille L H`, `attendre MS`, `survol X Y`, `clic X Y`, `double X Y`,
//! `appui X Y`, `relache X Y`, `molette X Y DY`, `texte ...`, `touche NOM`,
//! `ctrl LETTRE`, `image NOM`, `fin`.

use std::collections::VecDeque;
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
            self.dessiner();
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
        self.fenetre.draw_if_needed(|rendu| {
            rendu.render(&mut image, taille.width as usize);
        });
        image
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
            "ctrl" => {
                let ctrl: SharedString = Key::Control.into();
                self.evenement(WindowEvent::KeyPressed { text: ctrl.clone() });
                self.touche(reste.into());
                self.evenement(WindowEvent::KeyReleased { text: ctrl });
            }
            "touche" => {
                let touche = match reste {
                    "Tab" => Key::Tab,
                    "Echap" => Key::Escape,
                    "Haut" => Key::UpArrow,
                    "Bas" => Key::DownArrow,
                    "Effacer" => Key::Backspace,
                    "Suppr" => Key::Delete,
                    "PageBas" => Key::PageDown,
                    _ => Key::Return,
                };
                self.touche(touche.into());
            }
            "image" => {
                self.fenetre.request_redraw();
                let taille = self.fenetre.size();
                let image = self.dessiner();
                let chemin = self.dossier.join(reste).with_extension("png");
                if let Err(e) = ecrire_png(&chemin, taille, &image) {
                    crate::donnees::consigner_erreur(&format!("Image d'essai : {e}"));
                }
            }
            "fin" => self.boucle.arret.store(true, Ordering::SeqCst),
            _ => {}
        }
        Duration::from_millis(30)
    }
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
