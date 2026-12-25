//! Modèles d'écritures : garder la pièce de la grille, l'appliquer, les gérer.

use compta_domaine::{Brouillard, Sens};
use compta_stockage::{Dossier, Modele, Resultat, Utilisateur};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::*;
use crate::LigneModele;

/// Ce que demande le nom en cours de saisie.
const CREER: i32 = 1;
const RENOMMER: i32 = 2;

fn montrer(f: &FenetrePrincipale) {
    let lignes: Vec<LigneModele> = etat(|e| {
        e.modeles
            .iter()
            .map(|m| {
                let total = m
                    .lignes
                    .iter()
                    .filter(|l| l.sens == Sens::Debit)
                    .fold(0i64, |t, l| t.saturating_add(l.montant.unites()));
                LigneModele {
                    nom: m.nom.as_str().into(),
                    journal: m.journal.as_str().into(),
                    libelle: m.libelle.as_str().into(),
                    montant: ecrire_montant(total).into(),
                }
            })
            .collect()
    });
    let a = api(f);
    let dernier = lignes.len() as i32 - 1;
    a.set_modele_choisi(a.get_modele_choisi().min(dernier).max(0));
    a.set_modeles(ModelRc::new(VecModel::from(lignes)));
}

fn choisi(rang: i32) -> Option<Modele> {
    etat(|e| e.modeles.get(usize::try_from(rang).ok()?).cloned())
}

/// Change les modèles puis les relit ; `choisir` reste sous le curseur.
fn changer(
    changement: impl FnOnce(&mut Dossier, &Utilisateur) -> Resultat<Option<i64>> + Send + 'static,
    message: String,
) {
    travailler(
        move |d, u| {
            let choisir = changement(d, u)?;
            Ok((d.modeles(u)?, choisir, referentiels(d, u)?))
        },
        move |f, r| match r {
            Ok((modeles, choisir, lus)) => {
                api(f).set_nommer(0);
                recevoir(f, lus);
                let rang = choisir.and_then(|id| modeles.iter().position(|m| m.id == id));
                etat(|e| e.modeles = modeles);
                if let Some(rang) = rang {
                    api(f).set_modele_choisi(rang as i32);
                }
                montrer(f);
                api(f).set_modeles_lus(true);
                dire(f, &message, false);
            }
            Err(e) => {
                api(f).set_modeles_lus(true);
                dire(f, &e, true);
            }
        },
    );
}

/// Ouvre la saisie du nom : d'un modèle neuf, ou nouveau nom du modèle choisi.
fn nommer(f: &FenetrePrincipale, mode: i32) {
    let a = api(f);
    if !a.get_peut_saisir() {
        return;
    }
    let nom = match mode {
        CREER => {
            if let Err(e) = poser_ligne(f) {
                return dire(f, &e, true);
            }
            if etat(|e| e.lignes.is_empty()) {
                return dire(f, "Un modèle a au moins une ligne : ajoutez-en une.", true);
            }
            a.get_libelle()
        }
        _ => match choisi(a.get_modele_choisi()) {
            Some(m) => {
                etat(|e| e.renomme = Some(m.id));
                m.nom.into()
            }
            None => return,
        },
    };
    dire(f, "", false);
    a.set_nom_modele(nom);
    a.set_nommer(mode);
}

fn enregistrer_nom(f: &FenetrePrincipale) {
    let a = api(f);
    let nom = a.get_nom_modele().trim().to_string();
    if nom.is_empty() {
        return dire(f, "Donnez un nom au modèle.", true);
    }
    match a.get_nommer() {
        CREER => {
            let piece = match poser_ligne(f).and_then(|()| piece(f, "")) {
                Ok(piece) => piece,
                Err(e) => return dire(f, &e, true),
            };
            let modele = Modele {
                id: 0,
                nom: nom.clone(),
                journal: piece.journal,
                libelle: piece.libelle,
                origine: piece.origine,
                lignes: piece.lignes,
            };
            changer(
                move |d, u| d.creer_modele(u, &modele).map(Some),
                format!("Modèle « {nom} » enregistré."),
            );
        }
        RENOMMER => {
            // Le modèle pour lequel le nom a été demandé, pas celui sous le
            // curseur maintenant.
            let Some(id) = etat(|e| e.renomme) else {
                return;
            };
            changer(
                move |d, u| {
                    d.renommer_modele(u, id, &nom)?;
                    Ok(Some(id))
                },
                "Modèle renommé.".into(),
            );
        }
        _ => {}
    }
    // Le nom refusé se retape : le champ reste ouvert jusqu'à la réponse.
}

/// Remplit la grille avec le modèle : la pièce commencée reste au brouillard,
/// la date reste, la référence est à saisir.
fn appliquer(f: &FenetrePrincipale, rang: i32) {
    if !api(f).get_peut_saisir() {
        return;
    }
    let Some(m) = choisi(rang) else { return };
    match garder(f) {
        Err(e) => return retenir(f, &e),
        Ok(Some(travail)) => poster(travail),
        Ok(None) => {}
    }
    piece_neuve(f);
    let manquant = etat(|e| {
        if !m.journal.is_empty() && !e.journaux.iter().any(|j| j.0 == m.journal) {
            return Some(format!("Le journal {} n'existe plus.", m.journal));
        }
        m.lignes
            .iter()
            .find(|l| !e.comptes.iter().any(|c| c.0 == l.compte.as_str()))
            .map(|l| {
                format!(
                    "Le compte {} ne reçoit plus d'écriture : remplacez-le.",
                    l.compte.as_str()
                )
            })
    });
    let date_valeur = date(&api(f).get_date());
    charger(
        f,
        None,
        Brouillard {
            journal: m.journal,
            date_valeur,
            libelle: m.libelle,
            origine: m.origine,
            lignes: m.lignes,
            ..Brouillard::default()
        },
    );
    match manquant {
        Some(raison) => dire(f, &raison, true),
        None => dire(
            f,
            &format!("Modèle « {} » : complétez la référence.", m.nom),
            false,
        ),
    }
    activer(f, REFERENCE);
}

pub(super) fn vider(f: &FenetrePrincipale) {
    let a = api(f);
    a.set_onglet(0);
    a.set_nommer(0);
    a.set_nom_modele("".into());
    a.set_modele_choisi(0);
    a.set_modeles_lus(false);
    a.set_modeles(ModelRc::default());
}

pub(super) fn installer(f: &FenetrePrincipale) {
    let a = api(f);
    let w = f.as_weak();
    macro_rules! quand {
        ($methode:ident, |$f:ident $(, $arg:ident)*| $corps:expr) => {
            a.$methode({
                let w: Weak<FenetrePrincipale> = w.clone();
                move |$($arg),*| {
                    if let Some($f) = w.upgrade() {
                        $corps
                    }
                }
            });
        };
    }
    quand!(on_lire_modeles, |f| {
        dire(&f, "", false);
        api(&f).set_nommer(0);
        changer(|_, _| Ok(None), String::new());
    });
    quand!(on_nommer_modele, |f, mode| nommer(&f, mode));
    quand!(on_enregistrer_modele, |f| enregistrer_nom(&f));
    quand!(on_appliquer_modele, |f, rang| appliquer(&f, rang));
    quand!(on_supprimer_modele, |f| {
        if let Some(m) = choisi(api(&f).get_modele_choisi()) {
            changer(
                move |d, u| d.supprimer_modele(u, m.id).map(|()| None),
                "Modèle supprimé.".into(),
            );
        }
    });
}
