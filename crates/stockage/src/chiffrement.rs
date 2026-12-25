//! Chiffrement de la base. Copié de Kadenz (`crates/stockage/src/chiffrement.rs`,
//! commit 8afeb41) : noms propres à ce produit, sans portée machine ni
//! conversion d'une base en clair.
//!
//! Le moteur est SQLite3 Multiple Ciphers (`vendor/libsqlite3-sys`),
//! ChaCha20-Poly1305 de toute la base. La clé, 32 octets tirés de l'aléa du
//! système, est gardée dans `compta.cle` à côté de la base, protégée par
//! Windows (DPAPI) pour le compte courant. La perdre rend la base illisible :
//! seule une sauvegarde protégée par mot de passe permet alors de retrouver les
//! données.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode};

use crate::erreur::{Erreur, Resultat, refus};

/// Fixé explicitement pour ne pas dépendre de la valeur par défaut d'une
/// version future.
const CHIFFRE: &str = "chacha20";

/// Fichier de la clé protégée, à côté de la base (`compta.cle`).
pub fn chemin_cle(base: &Path) -> PathBuf {
    base.with_extension("cle")
}

/// Applique la clé à une connexion qui vient d'être ouverte, puis vérifie
/// qu'elle déchiffre la base (une mauvaise clé échoue ici).
pub fn appliquer_cle(conn: &Connection, cle: &str) -> Resultat<()> {
    conn.pragma_update(None, "cipher", CHIFFRE)?;
    conn.pragma_update(None, "key", cle)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(|e| match e.sqlite_error_code() {
            // Une mauvaise clé seulement : une base occupée par un autre
            // programme ne doit pas faire conseiller une restauration.
            Some(ErrorCode::NotADatabase) => Erreur::BaseIndechiffrable,
            _ => e.into(),
        })
}

/// Écrit et force sur le disque : une clé perdue rend la base illisible.
pub(crate) fn ecrire_durablement(fichier: &Path, octets: &[u8]) -> std::io::Result<()> {
    let mut ecrit = fs::File::create(fichier)?;
    ecrit.write_all(octets)?;
    ecrit.sync_all()
}

/// Octets tirés de l'aléa du système, en hexadécimal.
pub(crate) fn alea_hexa<const N: usize>() -> Resultat<String> {
    let mut alea = [0u8; N];
    getrandom::fill(&mut alea).map_err(|e| refus("Aléa du système indisponible : {}.", &[&e]))?;
    Ok(alea.iter().map(|o| format!("{o:02x}")).collect())
}

/// Clé de la base, lue dans `compta.cle`. Absente : créée si `creer`.
pub fn cle(fichier: &Path, creer: bool) -> Resultat<String> {
    match fs::read(fichier) {
        Ok(protegee) => {
            let octets = dpapi::deproteger(&protegee).ok_or(Erreur::CleAutreCompte)?;
            String::from_utf8(octets).map_err(|_| Erreur::CleEndommagee)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && creer => {
            let (cle, protegee) = nouvelle_cle()?;
            ecrire_durablement(fichier, &protegee)?;
            Ok(cle)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Erreur::CleIntrouvable),
        Err(e) => Err(e.into()),
    }
}

/// Nouvelle clé, et sa forme protégée à écrire dans `compta.cle`.
pub(crate) fn nouvelle_cle() -> Resultat<(String, Vec<u8>)> {
    let cle = alea_hexa::<32>()?;
    let protegee = dpapi::proteger(cle.as_bytes())
        .ok_or_else(|| refus("Protection de la clé par Windows impossible.", &[]))?;
    Ok((cle, protegee))
}

/// Nombre de lignes de chaque table, par ordre de nom.
pub(crate) fn comptes_par_table(conn: &Connection) -> Resultat<Vec<(String, i64)>> {
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT GLOB 'sqlite_*' ORDER BY name")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    tables
        .into_iter()
        .map(|t| {
            let n = conn.query_row(&format!("SELECT count(*) FROM \"{t}\""), [], |r| r.get(0))?;
            Ok((t, n))
        })
        .collect()
}

pub(crate) fn avec_suffixe(base: &Path, suffixe: &str) -> PathBuf {
    let mut nom = base.as_os_str().to_owned();
    nom.push(suffixe);
    PathBuf::from(nom)
}

#[cfg(windows)]
pub(crate) mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn sortie(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY : pbData pointe vers cbData octets alloués par Windows,
        // libérés juste après la copie.
        unsafe {
            let octets = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
            LocalFree(blob.pbData.cast());
            octets
        }
    }

    fn blob(donnee: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
        Some(CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(donnee.len()).ok()?,
            pbData: donnee.as_ptr().cast_mut(),
        })
    }

    fn vide() -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        }
    }

    pub fn proteger(donnee: &[u8]) -> Option<Vec<u8>> {
        let entree = blob(donnee)?;
        let libelle: Vec<u16> = "Compta\0".encode_utf16().collect();
        let mut resultat = vide();
        // SAFETY : blobs valides le temps de l'appel ; Windows ne modifie pas l'entrée.
        let ok = unsafe {
            CryptProtectData(
                &entree,
                libelle.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut resultat,
            )
        };
        (ok != 0).then(|| sortie(resultat))
    }

    pub fn deproteger(donnee: &[u8]) -> Option<Vec<u8>> {
        let entree = blob(donnee)?;
        let mut resultat = vide();
        // SAFETY : comme pour proteger.
        let ok = unsafe {
            CryptUnprotectData(
                &entree,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut resultat,
            )
        };
        (ok != 0).then(|| sortie(resultat))
    }
}

/// Hors de Windows (développement seulement) : clé gardée telle quelle.
#[cfg(not(windows))]
pub(crate) mod dpapi {
    pub fn proteger(donnee: &[u8]) -> Option<Vec<u8>> {
        Some(donnee.to_vec())
    }
    pub fn deproteger(donnee: &[u8]) -> Option<Vec<u8>> {
        Some(donnee.to_vec())
    }
}
