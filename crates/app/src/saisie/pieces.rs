//! Pièces jointes de la pièce en cours. Un fichier choisi attend
//! l'enregistrement ; il est lu alors, sur le fil de travail. Une pièce
//! ouverte passe par une copie dans un dossier à part, vidé au démarrage, au
//! changement de dossier et à la fermeture.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use compta_stockage::{Dossier, PIECES_MAX, TAILLE_MAX_PIECE, Utilisateur, nom_de_piece};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::*;
use crate::LignePieceJointe;

const COPIES: &str = "pieces-ouvertes";

fn nom_du_fichier(chemin: &Path) -> String {
    chemin
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn taille(octets: u64) -> String {
    if octets < 1024 * 1024 {
        format!("{} Ko", ecrire_montant(octets.div_ceil(1024) as i64))
    } else {
        format!("{:.1} Mo", octets as f64 / (1024. * 1024.)).replace('.', ",")
    }
}

pub(super) fn montrer(f: &FenetrePrincipale) {
    let lignes: Vec<LignePieceJointe> = etat(|e| {
        let jointes = e.jointes.iter().map(|p| LignePieceJointe {
            id: p.id as i32,
            nom: p.nom.as_str().into(),
            detail: taille(p.taille).into(),
        });
        let attente = e.a_joindre.iter().map(|c| LignePieceJointe {
            id: 0,
            nom: nom_du_fichier(c).into(),
            detail: "jointe à l'enregistrement".into(),
        });
        jointes.chain(attente).collect()
    });
    api(f).set_pieces(ModelRc::new(VecModel::from(lignes)));
}

/// Lit un fichier sans jamais dépasser la taille permise.
fn lire(chemin: &Path) -> Result<Vec<u8>, String> {
    let illisible = |e: std::io::Error| format!("fichier illisible ({e})");
    let mut contenu = Vec::new();
    fs::File::open(chemin)
        .map_err(illisible)?
        .take(TAILLE_MAX_PIECE as u64 + 1)
        .read_to_end(&mut contenu)
        .map_err(illisible)?;
    Ok(contenu)
}

/// Fichiers choisis confiés au fil de travail : seuls ceux qui sont joints en
/// sortent, aucun ne se perd quand le travail échoue.
pub(super) type Restants = Arc<Mutex<Vec<PathBuf>>>;

pub(super) fn confier(fichiers: Vec<PathBuf>) -> Restants {
    Arc::new(Mutex::new(fichiers))
}

pub(super) fn reprendre_restants(restants: &Restants) -> Vec<PathBuf> {
    std::mem::take(&mut *restants.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(super) fn noms(fichiers: &[PathBuf]) -> String {
    let noms: Vec<String> = fichiers.iter().map(|c| nom_du_fichier(c)).collect();
    noms.join(", ")
}

/// Joint les fichiers au brouillard qui vient d'être enregistré ; rend ce qui
/// n'a pas pu l'être, avec la raison. Sur le fil de travail.
pub(super) fn joindre_tout(
    d: &mut Dossier,
    u: &Utilisateur,
    brouillon: i64,
    restants: &Restants,
) -> Vec<String> {
    let mut refus = Vec::new();
    let fichiers = restants
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for chemin in &fichiers {
        let nom = nom_du_fichier(chemin);
        let joint = lire(chemin).and_then(|contenu| {
            d.joindre_piece(u, brouillon, &nom, &contenu)
                .map(drop)
                .map_err(|e| e.to_string())
        });
        match joint {
            Ok(()) => restants
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|c| c != chemin),
            Err(raison) => refus.push(format!("{nom} : {raison}")),
        }
    }
    refus
}

/// Relit les pièces du brouillard repris.
pub(super) fn relire_jointes(id: i64) {
    travailler(
        move |d, u| d.pieces_du_brouillon(u, id),
        move |f, r| {
            if etat(|e| e.repris != Some(id)) {
                return;
            }
            match r {
                Ok(jointes) => {
                    etat(|e| e.jointes = jointes);
                    montrer(f);
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Sous le pilote d'essai, le fichier vient de `COMPTA_ESSAI_FICHIER`.
fn choisir_fichier(f: &FenetrePrincipale) -> Option<PathBuf> {
    if std::env::var_os("COMPTA_ESSAI_PILOTE").is_some() {
        return std::env::var_os("COMPTA_ESSAI_FICHIER").map(PathBuf::from);
    }
    rfd::FileDialog::new()
        .set_parent(&f.window().window_handle())
        .set_title("Joindre une pièce")
        .add_filter("Documents et images", &compta_stockage::EXTENSIONS_PIECES)
        .pick_file()
}

/// La pièce en cours de validation ne change plus.
fn figee(f: &FenetrePrincipale) -> bool {
    let figee = etat(|e| e.en_lot.is_some() && e.en_lot == e.repris);
    if figee {
        dire(f, "Cette pièce est en cours de validation.", true);
    }
    figee
}

fn joindre(f: &FenetrePrincipale) {
    if !api(f).get_peut_saisir() || figee(f) {
        return;
    }
    let Some(chemin) = choisir_fichier(f) else {
        return;
    };
    if let Err(e) = nom_de_piece(&nom_du_fichier(&chemin)) {
        return dire(f, &e.to_string(), true);
    }
    let tour = etat(|e| e.tour);
    travailler(
        move |_, _| Ok(fs::metadata(&chemin).map(|m| (chemin, m.len()))),
        move |f, r| {
            if etat(|e| e.tour != tour) {
                return;
            }
            let (chemin, octets) = match r.map(|lu| lu.map_err(|e| e.to_string())) {
                Ok(Ok(lu)) => lu,
                Ok(Err(e)) | Err(e) => return dire(f, &format!("Fichier illisible : {e}"), true),
            };
            if octets == 0 {
                return dire(f, "Ce fichier est vide.", true);
            }
            if octets > TAILLE_MAX_PIECE as u64 {
                return dire(
                    f,
                    "Ce fichier dépasse 5 Mo : réduisez-le avant de le joindre.",
                    true,
                );
            }
            let trop = etat(|e| {
                if (e.jointes.len() + e.a_joindre.len()) as i64 >= PIECES_MAX {
                    return true;
                }
                if !e.a_joindre.contains(&chemin) {
                    e.a_joindre.push(chemin);
                }
                false
            });
            if trop {
                return dire(
                    f,
                    &format!("Une écriture a au plus {PIECES_MAX} pièces jointes."),
                    true,
                );
            }
            montrer(f);
            dire(
                f,
                "Enregistrez la pièce pour garder le fichier joint.",
                false,
            );
        },
    );
}

/// Par identifiant, pas par rang : la liste a pu changer depuis la question.
/// Un fichier qui attend encore n'en a pas, son nom le désigne.
fn retirer(f: &FenetrePrincipale, id: i32, nom: &str) {
    if !api(f).get_peut_saisir() || figee(f) {
        return;
    }
    let id = i64::from(id);
    let brouillon = etat(|e| {
        if id == 0 {
            if let Some(i) = e.a_joindre.iter().position(|c| nom_du_fichier(c) == nom) {
                e.a_joindre.remove(i);
            }
            return None;
        }
        e.repris.filter(|_| e.jointes.iter().any(|p| p.id == id))
    });
    let Some(brouillon) = brouillon else {
        return montrer(f);
    };
    travailler(
        move |d, u| d.retirer_piece(u, id),
        move |f, r| {
            if let Err(e) = r {
                dire(f, &e, true);
            }
            relire_jointes(brouillon);
        },
    );
}

fn dossier_copies() -> PathBuf {
    crate::donnees::dossier().join(COPIES)
}

/// Efface les copies ouvertes ; celle qu'un lecteur tient encore partira à la
/// purge suivante.
pub(crate) fn purger_copies() {
    let racine = dossier_copies();
    for entree in fs::read_dir(&racine).into_iter().flatten().flatten() {
        let _ = fs::remove_dir_all(entree.path());
    }
    let _ = fs::remove_dir(&racine);
}

/// Écrit la copie à ouvrir et rend son chemin.
fn copier(id: i64, nom: &str, contenu: &[u8]) -> Result<PathBuf, String> {
    // Le nom est revérifié : rien d'exécutable ne s'ouvre, rien ne sort du dossier.
    let nom = nom_de_piece(nom).map_err(|e| e.to_string())?;
    let dossier = dossier_copies().join(id.to_string());
    let chemin = dossier.join(nom);
    // Déjà ouverte, et peut-être tenue par son lecteur : la même sert.
    if fs::read(&chemin).is_ok_and(|lu| lu == contenu) {
        return Ok(chemin);
    }
    fs::create_dir_all(&dossier)
        .and_then(|()| fs::write(&chemin, contenu))
        .map_err(|e| format!("Copie impossible : {e}"))?;
    Ok(chemin)
}

/// Confie le fichier au programme de Windows ; rien sous le pilote d'essai.
fn lancer(chemin: &Path) -> Result<(), String> {
    if std::env::var_os("COMPTA_ESSAI_PILOTE").is_some() {
        return Ok(());
    }
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let large = |t: &std::ffi::OsStr| t.encode_wide().chain([0]).collect::<Vec<u16>>();
    let verbe = large("open".as_ref());
    let fichier = large(chemin.as_os_str());
    // SAFETY: deux chaînes terminées par zéro, vivantes pendant l'appel ; les
    // autres paramètres sont nuls.
    let rendu = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verbe.as_ptr(),
            fichier.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if rendu as usize > 32 {
        Ok(())
    } else {
        Err("Aucun programme de ce poste n'ouvre ce fichier.".into())
    }
}

/// Ouvre la pièce d'une écriture validée, depuis les livres : consulter suffit.
pub(crate) fn ouvrir_validee(
    id: i64,
    suite: impl FnOnce(&FenetrePrincipale, Result<(), String>) + Send + 'static,
) {
    travailler(
        move |d, u| {
            let (nom, contenu) = d.contenu_piece(u, id)?;
            Ok(copier(id, &nom, &contenu).and_then(|c| lancer(&c)))
        },
        move |f, r| suite(f, r.and_then(|r| r)),
    );
}

fn ouvrir(rang: i32) {
    let Ok(rang) = usize::try_from(rang) else {
        return;
    };
    let (jointe, attente) = etat(|e| {
        let jointe = e.jointes.get(rang).map(|p| p.id);
        let attente = rang
            .checked_sub(e.jointes.len())
            .and_then(|i| e.a_joindre.get(i).cloned());
        (jointe, attente)
    });
    travailler(
        move |d, u| {
            Ok(match (jointe, attente) {
                (Some(id), _) => {
                    let (nom, contenu) = d.contenu_piece(u, id)?;
                    copier(id, &nom, &contenu).and_then(|c| lancer(&c))
                }
                // Pas encore jointe : le fichier choisi s'ouvre tel quel.
                (None, Some(chemin)) => lancer(&chemin),
                (None, None) => Ok(()),
            })
        },
        |f, r| {
            if let Err(e) = r.and_then(|r| r) {
                dire(f, &e, true);
            }
        },
    );
}

pub(super) fn installer(f: &FenetrePrincipale) {
    purger_copies();
    let a = api(f);
    let w = f.as_weak();
    a.on_joindre_piece({
        let w = w.clone();
        move || {
            if let Some(f) = w.upgrade() {
                joindre(&f);
            }
        }
    });
    a.on_retirer_piece(move |id, nom| {
        if let Some(f) = w.upgrade() {
            retirer(&f, id, &nom);
        }
    });
    a.on_ouvrir_piece(ouvrir);
}
