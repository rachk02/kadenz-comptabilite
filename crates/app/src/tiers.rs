//! Clients et fournisseurs. La fiche en cours de saisie vit dans TiersApi ; la
//! base passe par le fil de travail et un résultat périmé est jeté.

use std::cell::RefCell;
use std::sync::mpsc::Sender;

use compta_domaine::{Montant, NumeroCompte};
use compta_stockage::{Dossier, Droit, FicheTiers, Resultat, Tiers, TypeTiers, Utilisateur};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::lettrage::{colonnes, referentiel, textes, travailler};
use crate::saisie::{chercher, ecrire_date, ecrire_montant, etiquette};
use crate::session::Ordre;
use crate::{FenetrePrincipale, LigneSuivi, LigneTiersUi, Page, TiersApi};

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    /// Comptes de détail 40 et 41 : (numéro, libellé).
    comptes: Vec<(String, String)>,
    proposes: Vec<usize>,
    fiches: Vec<Tiers>,
    /// Les fiches montrées par la liste.
    visibles: Vec<i64>,
    /// Fiche ouverte ; `None` pour une nouvelle.
    id: Option<i64>,
    rattaches: Vec<String>,
    monnaie: String,
    /// Change avec le dossier.
    tour: u64,
    /// Change avec la fiche ouverte.
    tour_fiche: u64,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> TiersApi<'_> {
    f.global::<TiersApi>()
}

fn envoi() -> Option<Sender<Ordre>> {
    etat(|e| e.envoi.clone())
}

fn dire(f: &FenetrePrincipale, message: &str, erreur: bool) {
    api(f).set_message(message.into());
    api(f).set_erreur(erreur);
}

/// Minuscules sans accents, pour la recherche.
fn pli(texte: &str) -> String {
    texte
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            _ => c,
        })
        .collect()
}

/// L'onglet Clients montre les clients et les « les deux », de même l'autre.
fn retenue(t: &Tiers, onglet: i32, recherche: &str, desactivees: bool) -> bool {
    let f = &t.fiche;
    let type_voulu = match f.type_tiers {
        TypeTiers::Client => onglet == 0,
        TypeTiers::Fournisseur => onglet == 1,
        TypeTiers::LesDeux => true,
    };
    let recherche = pli(recherche.trim());
    type_voulu
        && (desactivees || f.actif)
        && [&f.nom, &f.telephone, &f.localisation, &f.ifu]
            .iter()
            .any(|c| pli(c).contains(&recherche))
}

fn montrer_liste(f: &FenetrePrincipale) {
    let a = api(f);
    let (onglet, recherche, desactivees) = (a.get_onglet(), a.get_recherche(), a.get_desactivees());
    let lignes = etat(|e| {
        let montrees: Vec<&Tiers> = e
            .fiches
            .iter()
            .filter(|t| retenue(t, onglet, &recherche, desactivees))
            .collect();
        e.visibles = montrees.iter().map(|t| t.id).collect();
        montrees
            .iter()
            .map(|t| {
                let comptes: Vec<&str> = t.comptes.iter().map(NumeroCompte::as_str).collect();
                let mut detail = if comptes.is_empty() {
                    "Aucun compte".to_string()
                } else {
                    comptes.join(", ")
                };
                if !t.fiche.actif {
                    detail.push_str(" (désactivée)");
                }
                LigneTiersUi {
                    nom: t.fiche.nom.as_str().into(),
                    detail: detail.into(),
                    choisie: e.id == Some(t.id),
                }
            })
            .collect::<Vec<_>>()
    });
    a.set_lignes(ModelRc::new(VecModel::from(lignes)));
}

fn montrer_rattaches(f: &FenetrePrincipale) {
    let lignes = etat(|e| {
        e.rattaches
            .iter()
            .map(|n| {
                e.comptes.iter().find(|c| c.0 == *n).map_or_else(
                    // Subdivisé ou fermé depuis son rattachement.
                    || format!("{n}  (n'est plus un compte de détail ouvert)"),
                    etiquette,
                )
            })
            .collect::<Vec<_>>()
    });
    api(f).set_comptes(textes(lignes));
}

fn montrer_fiche(f: &FenetrePrincipale, fiche: &FicheTiers) {
    let a = api(f);
    a.set_nom(fiche.nom.as_str().into());
    a.set_type_tiers(match fiche.type_tiers {
        TypeTiers::Client => 0,
        TypeTiers::Fournisseur => 1,
        TypeTiers::LesDeux => 2,
    });
    a.set_adresse(fiche.adresse.as_str().into());
    a.set_telephone(fiche.telephone.as_str().into());
    a.set_localisation(fiche.localisation.as_str().into());
    a.set_ifu(fiche.ifu.as_str().into());
    a.set_rccm(fiche.rccm.as_str().into());
    a.set_regime(fiche.regime_imposition.as_str().into());
    a.set_actif(fiche.actif);
    a.set_compte("".into());
    a.set_nouveau_compte("".into());
    a.set_modifiee(false);
    montrer_rattaches(f);
}

fn fiche_saisie(f: &FenetrePrincipale) -> FicheTiers {
    let a = api(f);
    FicheTiers {
        nom: a.get_nom().into(),
        type_tiers: match a.get_type_tiers() {
            1 => TypeTiers::Fournisseur,
            2 => TypeTiers::LesDeux,
            _ => TypeTiers::Client,
        },
        adresse: a.get_adresse().into(),
        telephone: a.get_telephone().into(),
        localisation: a.get_localisation().into(),
        ifu: a.get_ifu().into(),
        rccm: a.get_rccm().into(),
        regime_imposition: a.get_regime().into(),
        actif: a.get_actif(),
    }
}

/// Les écritures validées des comptes rattachés, par date, et leur solde.
fn lire_ecritures(
    d: &mut Dossier,
    u: &Utilisateur,
    comptes: &[NumeroCompte],
) -> Resultat<(Vec<LigneSuiviLue>, i128)> {
    let mut lignes = Vec::new();
    for c in comptes {
        lignes.extend(d.lignes_a_lettrer(u, c)?);
    }
    lignes.sort_by_key(|l| (l.ligne.date_valeur, l.ligne.id));
    let solde = lignes
        .iter()
        .map(|l| i128::from(l.ligne.solde.unites()))
        .sum();
    Ok((
        lignes
            .into_iter()
            .map(|l| LigneSuiviLue {
                date: ecrire_date(l.ligne.date_valeur),
                reference: l.ligne.reference,
                libelle: l.ligne.libelle,
                montant: l.ligne.solde,
                lettre: l.lettrage.map_or_else(String::new, |n| format!("L{n}")),
            })
            .collect(),
        solde,
    ))
}

struct LigneSuiviLue {
    date: String,
    reference: String,
    libelle: String,
    montant: Montant,
    lettre: String,
}

fn charger_ecritures(f: &FenetrePrincipale) {
    let a = api(f);
    a.set_solde("".into());
    a.set_ecritures(ModelRc::default());
    let (tour, comptes) = etat(|e| {
        e.tour_fiche = e.tour_fiche.wrapping_add(1);
        let comptes = e
            .fiches
            .iter()
            .find(|t| Some(t.id) == e.id)
            .map_or_else(Vec::new, |t| t.comptes.clone());
        (e.tour_fiche, comptes)
    });
    travailler(
        envoi(),
        move |d, u| lire_ecritures(d, u, &comptes),
        move |f, r| {
            if etat(|e| e.tour_fiche) != tour {
                return;
            }
            let (lignes, solde) = match r {
                Ok(r) => r,
                Err(e) => return dire(f, &e, true),
            };
            let monnaie = etat(|e| e.monnaie.clone());
            let montant = i64::try_from(solde.unsigned_abs()).map(ecrire_montant);
            api(f).set_solde(match montant {
                Err(_) => "Solde trop grand pour être écrit.".into(),
                Ok(_) if solde == 0 => format!("Solde : 0 {monnaie}").into(),
                Ok(m) => format!(
                    "Solde : {m} {monnaie} au {}",
                    if solde > 0 { "débit" } else { "crédit" }
                )
                .into(),
            });
            let lignes: Vec<LigneSuivi> = lignes
                .into_iter()
                .map(|l| {
                    let (debit, credit) = colonnes(l.montant);
                    LigneSuivi {
                        date: l.date.into(),
                        reference: l.reference.into(),
                        libelle: l.libelle.into(),
                        debit,
                        credit,
                        marque: l.lettre.into(),
                        ..LigneSuivi::default()
                    }
                })
                .collect();
            api(f).set_ecritures(ModelRc::new(VecModel::from(lignes)));
        },
    );
}

fn ouvrir_fiche(f: &FenetrePrincipale, id: i64) {
    let fiche = etat(|e| {
        let t = e.fiches.iter().find(|t| t.id == id)?;
        e.id = Some(id);
        e.rattaches = t.comptes.iter().map(|c| c.as_str().into()).collect();
        Some(t.fiche.clone())
    });
    let Some(fiche) = fiche else { return };
    let a = api(f);
    a.set_nouvelle(false);
    a.set_ouverte(true);
    dire(f, "", false);
    montrer_fiche(f, &fiche);
    montrer_liste(f);
    charger_ecritures(f);
}

fn fermer(f: &FenetrePrincipale) {
    etat(|e| {
        e.id = None;
        e.rattaches.clear();
        e.tour_fiche = e.tour_fiche.wrapping_add(1);
    });
    let a = api(f);
    a.set_ouverte(false);
    a.set_nouvelle(false);
    a.set_modifiee(false);
    a.set_vue(0);
    dire(f, "", false);
    montrer_liste(f);
}

fn vider(f: &FenetrePrincipale) {
    etat(|e| {
        *e = Etat {
            envoi: e.envoi.take(),
            tour: e.tour.wrapping_add(1),
            tour_fiche: e.tour_fiche.wrapping_add(1),
            ..Etat::default()
        };
    });
    let a = api(f);
    a.set_onglet(0);
    a.set_recherche("".into());
    a.set_desactivees(false);
    a.set_lu(false);
    a.set_occupe(false);
    fermer(f);
    montrer_fiche(f, &FicheTiers::default());
    a.set_solde("".into());
    a.set_ecritures(ModelRc::default());
}

fn ouvrir(f: &FenetrePrincipale) {
    // Le message d'une saisie en cours reste.
    if !api(f).get_modifiee() {
        dire(f, "", false);
    }
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        |d, u| {
            let lu = referentiel(d, u, &["40", "41"], false)?;
            let parametre = u.role.autorise(Droit::Parametrer);
            Ok((lu, parametre, d.tiers(u)?))
        },
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            let (lu, parametre, fiches) = match r {
                Ok(r) => r,
                Err(e) => return dire(f, &e, true),
            };
            let a = api(f);
            a.set_peut_saisir(lu.peut_saisir);
            a.set_peut_parametrer(parametre);
            a.set_lu(true);
            etat(|e| {
                e.comptes = lu.comptes.0;
                e.monnaie = lu.monnaie;
                e.fiches = fiches;
            });
            montrer_liste(f);
            montrer_rattaches(f);
            // Une saisie en cours reste telle qu'on l'a laissée.
            if !a.get_modifiee()
                && let Some(id) = etat(|e| e.id)
            {
                ouvrir_fiche(f, id);
            }
        },
    );
}

fn enregistrer(f: &FenetrePrincipale) {
    let a = api(f);
    if a.get_occupe() {
        return;
    }
    a.set_occupe(true);
    let fiche = fiche_saisie(f);
    let (id, comptes, tour, ouverte) = etat(|e| (e.id, e.rattaches.clone(), e.tour, e.tour_fiche));
    let envoyee = (fiche.clone(), comptes.clone());
    travailler(
        envoi(),
        move |d, u| {
            let comptes = comptes
                .iter()
                .map(|c| NumeroCompte::nouveau(c))
                .collect::<Result<Vec<_>, _>>()?;
            let id = d.enregistrer_tiers(u, id, &fiche, &comptes)?;
            Ok((id, d.tiers(u)?))
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok((id, fiches)) => {
                    let type_tiers = fiches
                        .iter()
                        .find(|t| t.id == id)
                        .map(|t| t.fiche.type_tiers);
                    etat(|e| e.fiches = fiches);
                    // La fiche enregistrée reste visible et choisie.
                    match type_tiers {
                        Some(TypeTiers::Client) => api(f).set_onglet(0),
                        Some(TypeTiers::Fournisseur) => api(f).set_onglet(1),
                        _ => {}
                    }
                    api(f).set_recherche("".into());
                    let (meme, rattaches) =
                        etat(|e| (e.tour_fiche == ouverte, e.rattaches.clone()));
                    if !meme {
                        // Une autre fiche est ouverte : elle reste telle quelle.
                        montrer_liste(f);
                    } else if (fiche_saisie(f), rattaches) == envoyee {
                        ouvrir_fiche(f, id);
                        dire(f, "Fiche enregistrée.", false);
                    } else {
                        // La saisie faite depuis l'envoi reste ; la fiche a son numéro.
                        etat(|e| e.id = Some(id));
                        api(f).set_nouvelle(false);
                        montrer_liste(f);
                        dire(
                            f,
                            "Fiche enregistrée. Les changements faits depuis restent à enregistrer.",
                            false,
                        );
                    }
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Un sous-compte au nom du tiers, puis rattaché à la fiche (à enregistrer).
fn creer_compte(f: &FenetrePrincipale) {
    let a = api(f);
    let numero = match NumeroCompte::nouveau(a.get_nouveau_compte().trim()) {
        Ok(n) => n,
        Err(e) => return dire(f, &e.to_string(), true),
    };
    let racines = fiche_saisie(f).type_tiers.racines();
    if !racines.iter().any(|r| numero.as_str().starts_with(r)) {
        return dire(
            f,
            "Le numéro commence par 41 pour un client, 40 pour un fournisseur.",
            true,
        );
    }
    let nom = a.get_nom();
    let tour = etat(|e| e.tour_fiche);
    a.set_occupe(true);
    travailler(
        envoi(),
        move |d, u| {
            d.ajouter_compte(u, &numero, &nom)?;
            let lu = referentiel(d, u, &["40", "41"], false)?;
            Ok((numero, lu))
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.tour_fiche) != tour {
                return;
            }
            match r {
                Ok((numero, lu)) => {
                    etat(|e| {
                        e.comptes = lu.comptes.0;
                        e.rattaches.push(numero.as_str().into());
                    });
                    api(f).set_nouveau_compte("".into());
                    api(f).set_modifiee(true);
                    montrer_rattaches(f);
                    dire(
                        f,
                        "Compte créé. « Enregistrer » garde le rattachement.",
                        false,
                    );
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Une fiche saisie et non enregistrée retient la fermeture et se montre.
pub(crate) fn retenir(f: &FenetrePrincipale) -> bool {
    let modifiee = api(f).get_modifiee();
    if modifiee {
        f.set_page(Page::Tiers);
        api(f).set_vue(0);
        dire(
            f,
            "Enregistrez la fiche ou fermez-la avant de quitter le dossier ou le logiciel.",
            true,
        );
    }
    modifiee
}

pub(crate) fn installer(f: &FenetrePrincipale, envoi_fil: Sender<Ordre>) {
    etat(|e| e.envoi = Some(envoi_fil));
    let a = api(f);
    macro_rules! quand {
        ($rappel:ident, |$f:ident $(, $x:ident)*| $corps:block) => {{
            let faible = f.as_weak();
            a.$rappel(move |$($x),*| {
                let Some($f) = faible.upgrade() else { return };
                $corps
            });
        }};
    }
    quand!(on_oublier, |f| { vider(&f) });
    quand!(on_modifier, |f| {
        // Une consultation ne marque jamais la fiche.
        if !api(&f).get_peut_saisir() {
            return;
        }
        api(&f).set_modifiee(true);
        dire(&f, "", false);
    });
    quand!(on_ouvrir, |f| { ouvrir(&f) });
    quand!(on_filtrer, |f| { montrer_liste(&f) });
    quand!(on_fermer, |f| { fermer(&f) });
    quand!(on_choisir, |f, rang| {
        let id = etat(|e| e.visibles.get(usize::try_from(rang).ok()?).copied());
        if let Some(id) = id {
            ouvrir_fiche(&f, id);
        }
    });
    quand!(on_creer, |f| {
        fermer(&f);
        let type_tiers = if api(&f).get_onglet() == 0 {
            TypeTiers::Client
        } else {
            TypeTiers::Fournisseur
        };
        montrer_fiche(
            &f,
            &FicheTiers {
                type_tiers,
                actif: true,
                ..FicheTiers::default()
            },
        );
        api(&f).set_nouvelle(true);
        api(&f).set_ouverte(true);
    });
    quand!(on_enregistrer, |f| { enregistrer(&f) });
    quand!(on_creer_compte, |f| { creer_compte(&f) });
    quand!(on_chercher_compte, |f, texte| {
        let racines = fiche_saisie(&f).type_tiers.racines();
        let trouves = etat(|e| {
            // Seuls les comptes du bon type et libres sont proposés.
            let libres: Vec<usize> = (0..e.comptes.len())
                .filter(|&i| {
                    let n = e.comptes[i].0.as_str();
                    racines.iter().any(|r| n.starts_with(r))
                        && !e.rattaches.iter().any(|c| c == n)
                        && !e.fiches.iter().any(|t| {
                            Some(t.id) != e.id && t.comptes.iter().any(|c| c.as_str() == n)
                        })
                })
                .collect();
            let liste: Vec<(String, String)> =
                libres.iter().map(|&i| e.comptes[i].clone()).collect();
            e.proposes = chercher(&liste, &texte)
                .into_iter()
                .map(|i| libres[i])
                .collect();
            e.proposes
                .iter()
                .map(|&i| etiquette(&e.comptes[i]))
                .collect::<Vec<_>>()
        });
        api(&f).set_comptes_proposes(textes(trouves));
    });
    quand!(on_choisir_compte, |f, rang| {
        if !api(&f).get_peut_saisir() {
            return;
        }
        let ajoute = etat(|e| {
            let i = *e.proposes.get(usize::try_from(rang).ok()?)?;
            let numero = e.comptes.get(i)?.0.clone();
            e.rattaches.push(numero);
            Some(())
        });
        if ajoute.is_some() {
            api(&f).set_compte("".into());
            api(&f).set_modifiee(true);
            montrer_rattaches(&f);
        }
    });
    quand!(on_retirer_compte, |f, rang| {
        let retire = etat(|e| {
            let i = usize::try_from(rang).ok()?;
            (i < e.rattaches.len()).then(|| e.rattaches.remove(i))
        });
        if retire.is_some() {
            api(&f).set_modifiee(true);
            montrer_rattaches(&f);
        }
    });
}
