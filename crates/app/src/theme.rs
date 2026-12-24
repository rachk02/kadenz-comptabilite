//! Apparence du poste : mode clair ou sombre, palette sombre, couleur, grain,
//! navigation et animations. Repris de Kadenz (docs/origine-kadenz.md), sans le
//! choix par compte : il n'y a pas encore de compte.
//!
//! - Réglage gardé dans `affichage.json` du dossier des données, hors de toute
//!   base : il vaut avant l'ouverture d'un dossier.
//! - « Comme Windows » : réglage « Choisir votre mode d'application » de
//!   Windows, relu toutes les deux secondes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use slint::{ComponentHandle, Timer, TimerMode};

use crate::{Affichage, FenetrePrincipale, ReglagesApi, Theme, donnees};

/// Barre latérale : l'aspect par défaut, comme dans Kadenz.
const BARRE: i32 = 1;

/// Réglage du poste, en rangs du `Theme` et de `Affichage` (slint).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reglage {
    /// 0 comme Windows, 1 clair, 2 sombre.
    mode: i32,
    /// 0 Graphite, 1 Ardoise, 2 Anthracite.
    palette: i32,
    /// 0 Indigo à 8 Ardoise.
    couleur: i32,
    /// 0 aucun, 1 Grain, 2 Sable, 3 Denim, 4 Tweed.
    grain: i32,
    /// 0 légère, 1 moyenne, 2 forte.
    quantite_grain: i32,
    /// 0 bandeau, 1 barre latérale.
    navigation: i32,
    animations: bool,
}

impl Default for Reglage {
    fn default() -> Self {
        Self {
            mode: 0,
            palette: 0,
            couleur: 0,
            grain: 1,
            quantite_grain: 1,
            navigation: BARRE,
            animations: true,
        }
    }
}

fn fichier_du_poste() -> PathBuf {
    donnees::dossier().join("affichage.json")
}

fn contenu(chemin: &Path) -> Value {
    std::fs::read_to_string(chemin)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// Réglage lu ; chaque valeur absente, illisible ou hors bornes prend son défaut.
fn lire(chemin: &Path) -> Reglage {
    let valeur = contenu(chemin);
    let defaut = Reglage::default();
    let rang = |nom: &str, nombre: i32, sinon: i32| {
        valeur
            .get(nom)
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .filter(|v| (0..nombre).contains(v))
            .unwrap_or(sinon)
    };
    Reglage {
        mode: rang("mode", 3, defaut.mode),
        palette: rang("palette", 3, defaut.palette),
        couleur: rang("couleur", 9, defaut.couleur),
        grain: rang("grain", 5, defaut.grain),
        quantite_grain: rang("quantite_grain", 3, defaut.quantite_grain),
        navigation: rang("navigation", 2, defaut.navigation),
        animations: valeur
            .get("animations")
            .and_then(Value::as_bool)
            .unwrap_or(defaut.animations),
    }
}

/// Écrit des champs du réglage en gardant les autres.
fn fusionner(chemin: &Path, champs: &[(&str, Value)]) -> std::io::Result<()> {
    if let Some(dossier) = chemin.parent() {
        std::fs::create_dir_all(dossier)?;
    }
    let mut valeur = contenu(chemin);
    for (nom, v) in champs {
        valeur[*nom] = v.clone();
    }
    std::fs::write(chemin, valeur.to_string())
}

/// Enregistre ; faux si l'écriture échoue (l'écran garde le choix jusqu'à la
/// fermeture, la cause est notée dans erreurs.log).
fn enregistrer(champs: &[(&str, Value)]) -> bool {
    fusionner(&fichier_du_poste(), champs)
        .inspect_err(|e| {
            donnees::consigner_erreur(&format!("Réglage d'affichage non enregistré : {e}"));
        })
        .is_ok()
}

fn appliquer(fenetre: &FenetrePrincipale, reglage: Reglage) {
    let theme = fenetre.global::<Theme>();
    theme.set_mode(reglage.mode);
    theme.set_palette(reglage.palette);
    theme.set_couleur(reglage.couleur);
    theme.set_grain(reglage.grain);
    theme.set_quantite_grain(reglage.quantite_grain);
    let affichage = fenetre.global::<Affichage>();
    affichage.set_navigation(reglage.navigation);
    affichage.set_animations(reglage.animations);
    barre_de_titre(fenetre, theme.get_sombre());
}

/// Applique le réglage du poste et branche « Navigation et affichage ».
pub(crate) fn installer(fenetre: &FenetrePrincipale) {
    appliquer(fenetre, lire(&fichier_du_poste()));
    let api = fenetre.global::<ReglagesApi>();

    let f = fenetre.as_weak();
    api.on_changer_affichage(move |navigation, animations| {
        if let Some(f) = f.upgrade() {
            let affichage = f.global::<Affichage>();
            affichage.set_navigation(navigation);
            affichage.set_animations(animations);
        }
        enregistrer(&[
            ("navigation", json!(navigation)),
            ("animations", json!(animations)),
        ])
    });
    let f = fenetre.as_weak();
    api.on_changer_mode(move |mode, palette| {
        if let Some(f) = f.upgrade() {
            let theme = f.global::<Theme>();
            theme.set_mode(mode);
            theme.set_palette(palette);
            barre_de_titre(&f, theme.get_sombre());
        }
        enregistrer(&[("mode", json!(mode)), ("palette", json!(palette))])
    });
    let f = fenetre.as_weak();
    api.on_changer_couleur(move |couleur| {
        if let Some(f) = f.upgrade() {
            f.global::<Theme>().set_couleur(couleur);
        }
        enregistrer(&[("couleur", json!(couleur))])
    });
    let f = fenetre.as_weak();
    api.on_changer_grain(move |grain, quantite| {
        if let Some(f) = f.upgrade() {
            let theme = f.global::<Theme>();
            theme.set_grain(grain);
            theme.set_quantite_grain(quantite);
        }
        enregistrer(&[("grain", json!(grain)), ("quantite_grain", json!(quantite))])
    });
}

/// Barre de titre de Windows sombre en mode sombre (attribut
/// DWMWA_USE_IMMERSIVE_DARK_MODE, Windows 10 20H1 et suivants ; ignoré avant).
/// Sans fenêtre encore créée, rien n'est fait : le minuteur la reprend.
#[cfg(windows)]
fn barre_de_titre(fenetre: &FenetrePrincipale, sombre: bool) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    let h = crate::barre_fenetre::poignee(fenetre);
    if h.is_null() {
        return;
    }
    let valeur = i32::from(sombre);
    // SAFETY : poignée de la fenêtre de l'application ; attribut d'un BOOL (4 octets).
    unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&valeur as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn barre_de_titre(_fenetre: &FenetrePrincipale, _sombre: bool) {}

/// Lit le réglage de Windows tout de suite, puis toutes les deux secondes. Le
/// minuteur doit vivre aussi longtemps que la fenêtre : il est rendu à l'appelant.
pub(crate) fn suivre_windows(fenetre: &FenetrePrincipale) -> Timer {
    fenetre
        .global::<Theme>()
        .set_windows_sombre(windows_sombre());
    let minuteur = Timer::default();
    let f = fenetre.as_weak();
    // Barre de titre : dès que la fenêtre existe, puis à chaque changement de Windows.
    let premiere = fenetre.as_weak();
    Timer::single_shot(Duration::from_millis(200), move || {
        if let Some(f) = premiere.upgrade() {
            barre_de_titre(&f, f.global::<Theme>().get_sombre());
        }
    });
    minuteur.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(f) = f.upgrade() {
            let t = f.global::<Theme>();
            let sombre = windows_sombre();
            if t.get_windows_sombre() != sombre {
                t.set_windows_sombre(sombre);
                barre_de_titre(&f, t.get_sombre());
            }
        }
    });
    minuteur
}

/// Windows est-il en mode sombre pour les applications ? Valeur
/// `AppsUseLightTheme` de `HKCU\...\Themes\Personalize` : 0 pour sombre. Absente
/// ou illisible (Windows ancien, réglage jamais touché) : mode clair.
#[cfg(windows)]
fn windows_sombre() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let large = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let cle = large(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let valeur = large("AppsUseLightTheme");
    let mut donnee: u32 = 1;
    let mut taille = std::mem::size_of::<u32>() as u32;
    // SAFETY : chaînes terminées par un zéro ; tampon d'un DWORD et taille en octets.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            cle.as_ptr(),
            valeur.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut donnee as *mut u32).cast(),
            &mut taille,
        )
    };
    code == 0 && donnee == 0
}

#[cfg(not(windows))]
fn windows_sombre() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reglage_du_poste_dans_un_fichier() {
        let dossier =
            std::env::temp_dir().join(format!("compta-affichage-é œ n° €-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        let chemin = dossier.join("affichage.json");
        // Absent : comme Windows, Graphite, barre latérale.
        assert_eq!(lire(&chemin), Reglage::default());
        fusionner(&chemin, &[("mode", json!(2)), ("navigation", json!(0))]).unwrap();
        // Un second choix n'efface pas les premiers.
        fusionner(&chemin, &[("animations", json!(false))]).unwrap();
        let lu = lire(&chemin);
        assert_eq!((lu.mode, lu.navigation, lu.animations), (2, 0, false));
        // Hors bornes ou illisible : valeurs par défaut.
        fusionner(&chemin, &[("mode", json!(7)), ("couleur", json!("bleu"))]).unwrap();
        assert_eq!((lire(&chemin).mode, lire(&chemin).couleur), (0, 0));
        std::fs::write(&chemin, "{pas du json").unwrap();
        assert_eq!(lire(&chemin), Reglage::default());
        let _ = std::fs::remove_dir_all(&dossier);
    }
}
