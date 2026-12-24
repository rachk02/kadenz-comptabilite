//! Barre de la fenêtre dessinée par l'application (barre-fenetre.slint), à la place de la
//! barre de titre de Windows : boutons Réduire, Agrandir et Fermer dans le style du
//! logiciel, cadre à la couleur choisie.
//!
//! La fenêtre reste une fenêtre ordinaire : seule la bande de titre est retirée du
//! calcul de sa zone utile. Windows garde l'ombre, les bords pour la taille, les
//! animations, le collage aux bords de l'écran et, sur Windows 11, le choix de
//! disposition au survol du bouton Agrandir.

use slint::ComponentHandle;

use crate::{BarreFenetreApi, FenetrePrincipale};

/// Poignée Windows de la fenêtre ; nulle tant qu'elle n'existe pas.
#[cfg(windows)]
pub(crate) fn poignee(fenetre: &FenetrePrincipale) -> windows_sys::Win32::Foundation::HWND {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match fenetre
        .window()
        .window_handle()
        .window_handle()
        .map(|h| h.as_raw())
    {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as windows_sys::Win32::Foundation::HWND,
        _ => std::ptr::null_mut(),
    }
}

pub(crate) fn installer(fenetre: &FenetrePrincipale) {
    let api = fenetre.global::<BarreFenetreApi>();
    api.set_active(cfg!(windows));

    let f = fenetre.as_weak();
    api.on_reduire(move || {
        if let Some(f) = f.upgrade() {
            f.window().set_minimized(true);
        }
    });
    let f = fenetre.as_weak();
    api.on_agrandir(move || {
        if let Some(f) = f.upgrade() {
            let agrandie = !f.window().is_maximized();
            f.window().set_maximized(agrandie);
            f.global::<BarreFenetreApi>().set_agrandie(agrandie);
        }
    });

    #[cfg(windows)]
    windows::installer(fenetre);
}

#[cfg(windows)]
mod windows {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use slint::platform::{PointerEventButton, WindowEvent};
    use slint::{ComponentHandle, LogicalPosition, Timer, Weak};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetDoubleClickTime, ReleaseCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
        TrackMouseEvent,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetCursorPos, GetSystemMenu, HTCAPTION, HTCLIENT, HTMAXBUTTON, HTTOP,
        IsZoomed, NCCALCSIZE_PARAMS, PostMessageW, SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SW_MAXIMIZE,
        SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SetWindowPos, ShowWindow, TPM_RETURNCMD, TrackPopupMenu, WM_CLOSE, WM_NCCALCSIZE,
        WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
        WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SIZE, WM_SYSCOMMAND,
    };

    use crate::{BarreFenetreApi, FenetrePrincipale};

    /// Place du bouton Agrandir depuis son bord et le haut de la fenêtre, en
    /// pixels logiques (barre-fenetre.slint) : début, fin, haut, bas.
    const AGRANDIR: (f64, f64, f64, f64) = (88.0, 48.0, 6.0, 34.0);

    thread_local! {
        static FENETRE: RefCell<Option<Weak<FenetrePrincipale>>> = const { RefCell::new(None) };
        /// Boutons à gauche : langue qui se lit de droite à gauche.
        static A_GAUCHE: Cell<bool> = const { Cell::new(false) };
        static SURVOL: Cell<bool> = const { Cell::new(false) };
        /// Heure et place du dernier appui sur la barre, pour le double clic.
        static APPUI: Cell<(u32, i32, i32)> = const { Cell::new((0, 0, 0)) };
    }

    pub(super) fn installer(fenetre: &FenetrePrincipale) {
        FENETRE.with(|f| *f.borrow_mut() = Some(fenetre.as_weak()));
        let api = fenetre.global::<BarreFenetreApi>();

        let f = fenetre.as_weak();
        api.on_fermer(move || {
            if let Some(h) = f.upgrade().map(|f| crate::barre_fenetre::poignee(&f))
                && !h.is_null()
            {
                // SAFETY : poignée de la fenêtre de l'application ; message sans pointeur.
                unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
            }
        });
        let f = fenetre.as_weak();
        api.on_saisir(move || {
            if let Some(f) = f.upgrade() {
                saisir(&f);
            }
        });
        api.on_a_gauche(|a_gauche| A_GAUCHE.set(a_gauche));
        let f = fenetre.as_weak();
        api.on_menu(move || {
            if let Some(h) = f.upgrade().map(|f| crate::barre_fenetre::poignee(&f))
                && !h.is_null()
            {
                menu(h);
            }
        });
        poser(fenetre.as_weak(), 0);
    }

    /// Retire la barre de titre dès que la fenêtre existe.
    fn poser(faible: Weak<FenetrePrincipale>, essais: u32) {
        Timer::single_shot(Duration::from_millis(5), move || {
            let Some(f) = faible.upgrade() else { return };
            let h = crate::barre_fenetre::poignee(&f);
            if h.is_null() {
                // Une minute au plus : sans fenêtre (essais), rien à faire.
                if essais < 12_000 {
                    poser(faible, essais + 1);
                }
                return;
            }
            // SAFETY : poignée de la fenêtre de l'application, sur son propre fil.
            unsafe {
                SetWindowSubclass(h, Some(procedure), 1, 0);
                SetWindowPos(
                    h,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        });
    }

    /// Appui sur la barre : la fenêtre suit la souris ; un second appui au même
    /// endroit l'agrandit ou la rétablit.
    fn saisir(fenetre: &FenetrePrincipale) {
        let h = crate::barre_fenetre::poignee(fenetre);
        if h.is_null() {
            return;
        }
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY : lectures simples, structure valide.
        let (maintenant, delai) = unsafe {
            GetCursorPos(&mut p);
            (GetTickCount(), GetDoubleClickTime())
        };
        let (avant, x, y) = APPUI.get();
        let double =
            maintenant.wrapping_sub(avant) < delai && (p.x - x).abs() < 5 && (p.y - y).abs() < 5;
        APPUI.set(if double {
            (0, 0, 0)
        } else {
            (maintenant, p.x, p.y)
        });
        // SAFETY : poignée de la fenêtre de l'application ; le déplacement est mené par
        // Windows, à la réception du message.
        unsafe {
            if double {
                basculer(h);
            } else {
                ReleaseCapture();
                PostMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
            }
        }
        // Windows garde le relâchement pour lui : l'interface le reçoit d'ici.
        signaler(|f| {
            f.window().dispatch_event(WindowEvent::PointerReleased {
                position: LogicalPosition::new(-1.0, -1.0),
                button: PointerEventButton::Left,
            });
            f.window().dispatch_event(WindowEvent::PointerExited);
        });
    }

    /// Menu de la fenêtre (Restaurer, Déplacer, Réduire...), au clic droit.
    fn menu(h: HWND) {
        // SAFETY : menu de la fenêtre de l'application, ouvert et refermé dans l'appel.
        unsafe {
            let mut p = POINT { x: 0, y: 0 };
            GetCursorPos(&mut p);
            let m = GetSystemMenu(h, 0);
            if m.is_null() {
                return;
            }
            let choix = TrackPopupMenu(m, TPM_RETURNCMD, p.x, p.y, 0, h, std::ptr::null());
            if choix != 0 {
                PostMessageW(h, WM_SYSCOMMAND, choix as WPARAM, 0);
            }
        }
    }

    unsafe fn basculer(h: HWND) {
        // SAFETY : voir l'appelant.
        unsafe {
            ShowWindow(
                h,
                if IsZoomed(h) != 0 {
                    SW_RESTORE
                } else {
                    SW_MAXIMIZE
                },
            )
        };
    }

    /// Applique un changement à l'interface après le message en cours.
    fn signaler(suite: impl FnOnce(FenetrePrincipale) + Send + 'static) {
        FENETRE.with(|f| {
            if let Some(f) = f.borrow().as_ref() {
                let _ = f.upgrade_in_event_loop(suite);
            }
        });
    }

    fn survoler(survol: bool) {
        if SURVOL.replace(survol) != survol {
            signaler(move |f| {
                f.global::<BarreFenetreApi>().set_survol_agrandir(survol);
            });
        }
    }

    /// Épaisseur du bord qui sert à changer la taille, en pixels.
    unsafe fn bord(h: HWND) -> i32 {
        // SAFETY : lectures simples.
        unsafe {
            let ppp = GetDpiForWindow(h);
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, ppp)
                + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, ppp)
        }
    }

    unsafe fn sur_agrandir(h: HWND, p: &POINT) -> bool {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY : lectures simples, structure valide.
        let echelle = unsafe {
            GetClientRect(h, &mut r);
            f64::from(GetDpiForWindow(h)) / 96.0
        };
        let depuis_bord = if A_GAUCHE.get() { p.x } else { r.right - p.x };
        let (x, y) = (f64::from(depuis_bord) / echelle, f64::from(p.y) / echelle);
        let (debut, fin, haut, bas) = AGRANDIR;
        (fin..debut).contains(&x) && (haut..bas).contains(&y)
    }

    /// Messages de la fenêtre lus avant la bibliothèque d'interface.
    unsafe extern "system" fn procedure(
        h: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        // SAFETY : paramètres tels que Windows les donne pour chaque message ; tout
        // ce qui n'est pas traité suit son cours.
        unsafe {
            match message {
                // Zone utile jusqu'en haut : plus de barre de titre, les trois autres
                // bords gardent leur épaisseur invisible.
                WM_NCCALCSIZE if w != 0 => {
                    let p = l as *mut NCCALCSIZE_PARAMS;
                    let haut = (*p).rgrc[0].top;
                    let suite = DefSubclassProc(h, message, w, l);
                    if suite != 0 {
                        return suite;
                    }
                    // Agrandie, la fenêtre dépasse de l'écran de l'épaisseur du bord.
                    (*p).rgrc[0].top = haut + if IsZoomed(h) != 0 { bord(h) } else { 0 };
                    0
                }
                WM_NCHITTEST => {
                    let suite = DefSubclassProc(h, message, w, l);
                    if suite != HTCLIENT as LRESULT {
                        return suite;
                    }
                    let mut p = POINT {
                        x: i32::from(l as i16),
                        y: i32::from((l >> 16) as i16),
                    };
                    ScreenToClient(h, &mut p);
                    if IsZoomed(h) == 0 && p.y < bord(h) / 2 {
                        HTTOP as LRESULT
                    } else if sur_agrandir(h, &p) {
                        HTMAXBUTTON as LRESULT
                    } else {
                        suite
                    }
                }
                WM_NCMOUSEMOVE => {
                    let survol = w == HTMAXBUTTON as WPARAM;
                    if survol {
                        let mut suivi = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE | TME_NONCLIENT,
                            hwndTrack: h,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut suivi);
                    }
                    survoler(survol);
                    DefSubclassProc(h, message, w, l)
                }
                WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
                    survoler(false);
                    DefSubclassProc(h, message, w, l)
                }
                // Sans cela, Windows dessinerait son ancien bouton par-dessus.
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w == HTMAXBUTTON as WPARAM => 0,
                WM_NCLBUTTONUP if w == HTMAXBUTTON as WPARAM => {
                    survoler(false);
                    basculer(h);
                    0
                }
                WM_SIZE => {
                    let suite = DefSubclassProc(h, message, w, l);
                    let agrandie = IsZoomed(h) != 0;
                    signaler(move |f| {
                        f.global::<BarreFenetreApi>().set_agrandie(agrandie);
                    });
                    suite
                }
                WM_NCDESTROY => {
                    RemoveWindowSubclass(h, Some(procedure), id);
                    DefSubclassProc(h, message, w, l)
                }
                _ => DefSubclassProc(h, message, w, l),
            }
        }
    }
}
