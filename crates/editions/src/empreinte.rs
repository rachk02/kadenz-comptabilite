//! Empreinte d'une édition : SHA-256 de son contenu (titre, mentions de tête,
//! colonnes et lignes), la même en PDF, Excel et CSV. Deux éditions de même
//! contenu ont la même empreinte.

use chrono::Datelike;
use compta_domaine::Empreinte;
use sha2::{Digest, Sha256};

use crate::{Corps, Edition, Livre, Total, Valeur, mentions};

fn texte(sha: &mut Sha256, t: &str) {
    sha.update((t.len() as u64).to_be_bytes());
    sha.update(t.as_bytes());
}

fn valeur(sha: &mut Sha256, v: &Valeur) {
    match v {
        Valeur::Vide => sha.update([0]),
        Valeur::Texte(t) => {
            sha.update([1]);
            texte(sha, t);
        }
        Valeur::Date(d) => {
            sha.update([2]);
            sha.update(d.num_days_from_ce().to_be_bytes());
        }
        Valeur::Montant(m) => {
            sha.update([3]);
            sha.update(m.to_be_bytes());
        }
    }
}

fn total(sha: &mut Sha256, t: &Total) {
    texte(sha, &t.libelle);
    sha.update((t.montants.len() as u64).to_be_bytes());
    for (colonne, montant) in &t.montants {
        sha.update((*colonne as u64).to_be_bytes());
        sha.update(montant.to_be_bytes());
    }
}

pub fn empreinte(livre: &Livre, edition: &Edition) -> Empreinte {
    let mut sha = Sha256::new();
    texte(&mut sha, "compta-edition-1");
    texte(&mut sha, &livre.titre);
    for (libelle, v) in mentions(livre, edition) {
        texte(&mut sha, libelle);
        valeur(&mut sha, &v);
    }
    for c in &livre.colonnes {
        texte(&mut sha, c.titre);
    }
    sha.update((livre.rangees.len() as u64).to_be_bytes());
    for r in &livre.rangees {
        match &r.corps {
            Corps::Titre(t) => {
                sha.update([1]);
                texte(&mut sha, t);
            }
            Corps::Detail(cellules) => {
                sha.update([2]);
                cellules.iter().for_each(|v| valeur(&mut sha, v));
            }
            Corps::Total(t) => {
                sha.update([3]);
                total(&mut sha, t);
            }
        }
    }
    Empreinte(sha.finalize().into())
}
