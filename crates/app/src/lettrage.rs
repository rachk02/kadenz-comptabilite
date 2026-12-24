//! Lettrage et balance âgée. Ce qui est coché vit ici, sur le fil de
//! l'interface ; la base passe par le fil de travail (session.rs). Un résultat
//! périmé (autre compte, autre dossier) est jeté.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::mpsc::Sender;

use compta_domaine::balance_agee::{LigneAgee, SoldeAge};
use compta_domaine::lettrage::{IdLigne, Propositions, solde_exact};
use compta_domaine::{Montant, NumeroCompte};
use compta_stockage::{Dossier, Droit, Resultat, Utilisateur};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::saisie::{chercher, date, ecrire_date, ecrire_montant, emballer, etiquette};
use crate::session::Ordre;
use crate::{FenetrePrincipale, LettrageApi, LigneAgeeUi, LigneSuivi};

/// Envoie un travail au fil qui tient le dossier ; `suite` affiche sa réponse.
pub(crate) fn travailler<T: Send + 'static>(
    envoi: Option<Sender<Ordre>>,
    travail: impl FnOnce(&mut Dossier, &Utilisateur) -> Resultat<T> + Send + 'static,
    suite: impl FnOnce(&FenetrePrincipale, Result<T, String>) + Send + 'static,
) {
    if let Some(envoi) = envoi {
        // Fil arrêté : la fenêtre se ferme.
        let _ = envoi.send(Ordre::Travail(emballer(travail, suite)));
    }
}

/// Comptes proposés : (numéro, libellé) des comptes de détail ouverts dont le
/// numéro commence par un des préfixes, puis tous les intitulés.
pub(crate) type Comptes = (Vec<(String, String)>, HashMap<String, String>);

pub(crate) struct Referentiel {
    pub comptes: Comptes,
    pub peut_saisir: bool,
    pub monnaie: String,
}

pub(crate) fn referentiel(
    d: &mut Dossier,
    u: &Utilisateur,
    prefixes: &[&str],
) -> Resultat<Referentiel> {
    let tous = d.comptes(u)?;
    let intitules = tous
        .iter()
        .map(|c| (c.numero.as_str().to_string(), c.libelle.clone()))
        .collect();
    let proposes = tous
        .into_iter()
        .filter(|c| c.detail && !c.ferme)
        .filter(|c| prefixes.iter().any(|p| c.numero.as_str().starts_with(p)))
        .map(|c| (c.numero.as_str().to_string(), c.libelle))
        .collect();
    Ok(Referentiel {
        comptes: (proposes, intitules),
        peut_saisir: u.role.autorise(Droit::Saisir),
        monnaie: d.pays_et_systeme()?.0.monnaie().symbole().to_string(),
    })
}

pub(crate) fn textes(lignes: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        lignes
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Débit (positif) et crédit (négatif) d'un montant signé.
pub(crate) fn colonnes(m: Montant) -> (SharedString, SharedString) {
    let n = m.unites();
    if n >= 0 {
        (ecrire_montant(n).into(), "".into())
    } else {
        ("".into(), ecrire_montant(n.saturating_neg()).into())
    }
}

/// Bornes tapées : « 30, 60, 90 ».
fn bornes(texte: &str) -> Option<Vec<u32>> {
    let b: Vec<u32> = texte
        .split([',', ';', ' '])
        .filter(|m| !m.is_empty())
        .map(|m| m.parse().ok())
        .collect::<Option<_>>()?;
    (!b.is_empty() && b.len() <= 4 && b.windows(2).all(|p| p[0] < p[1])).then_some(b)
}

fn titres_tranches(bornes: &[u32]) -> Vec<String> {
    let mut titres = Vec::new();
    let mut debut = 0u64;
    for &b in bornes {
        titres.push(format!("{debut} à {b} j"));
        debut = u64::from(b) + 1;
    }
    titres.push(format!("Plus de {} j", debut.saturating_sub(1)));
    titres
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    comptes: Vec<(String, String)>,
    intitules: HashMap<String, String>,
    proposes: Vec<usize>,
    compte: String,
    lignes: Vec<LigneAgee>,
    choisies: BTreeSet<IdLigne>,
    propositions: Vec<Vec<IdLigne>>,
    /// Change avec le compte ou le dossier : les réponses d'avant sont jetées.
    tour: u64,
    tour_balance: u64,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> LettrageApi<'_> {
    f.global::<LettrageApi>()
}

fn envoi() -> Option<Sender<Ordre>> {
    etat(|e| e.envoi.clone())
}

fn dire(f: &FenetrePrincipale, message: &str, erreur: bool) {
    api(f).set_message(message.into());
    api(f).set_erreur(erreur);
}

/// Rien du dossier précédent ne reste.
pub(crate) fn vider(f: &FenetrePrincipale) {
    etat(|e| {
        *e = Etat {
            envoi: e.envoi.take(),
            tour: e.tour.wrapping_add(1),
            tour_balance: e.tour_balance.wrapping_add(1),
            ..Etat::default()
        };
    });
    let a = api(f);
    a.set_compte("".into());
    a.set_compte_choisi(false);
    a.set_vue(0);
    a.set_tiers(0);
    a.set_arrete("".into());
    a.set_agees(ModelRc::default());
    a.set_totaux(ModelRc::default());
    a.set_total("".into());
    a.set_balance_lue(false);
    a.set_occupe(false);
    a.set_lu(false);
    a.set_message("".into());
    effacer_lignes(f);
}

fn effacer_lignes(f: &FenetrePrincipale) {
    etat(|e| {
        e.lignes.clear();
        e.choisies.clear();
        e.propositions.clear();
    });
    let a = api(f);
    a.set_lignes(ModelRc::default());
    a.set_propositions(ModelRc::default());
    a.set_ambigues("".into());
    a.set_curseur(0);
    montrer_selection(f);
}

fn montrer_selection(f: &FenetrePrincipale) {
    let (nombre, solde, soldee) = etat(|e| {
        let choisies: Vec<_> = e
            .lignes
            .iter()
            .filter(|l| e.choisies.contains(&l.ligne.id))
            .map(|l| &l.ligne)
            .collect();
        (
            choisies.len(),
            Montant::somme(choisies.iter().map(|l| l.solde)),
            solde_exact(&choisies).unwrap_or(false),
        )
    });
    let a = api(f);
    a.set_choisies(nombre as i32);
    a.set_soldee(soldee);
    let monnaie = a.get_monnaie();
    let texte = match solde.map(Montant::unites) {
        Ok(0) if soldee => format!("{nombre} lignes choisies, soldées."),
        Ok(0) => format!("{nombre} ligne choisie. Un lettrage en réunit au moins deux."),
        Ok(n) => format!(
            "Choisies : {nombre}. Écart : {} {monnaie} au {}.",
            ecrire_montant(n.saturating_abs()),
            if n > 0 { "débit" } else { "crédit" }
        ),
        Err(_) => "La somme des lignes choisies est trop grande.".into(),
    };
    a.set_selection(texte.into());
}

fn ligne_ui(l: &LigneAgee, choisie: bool) -> LigneSuivi {
    let (debit, credit) = colonnes(l.ligne.solde);
    LigneSuivi {
        titre: "".into(),
        date: ecrire_date(l.ligne.date_valeur).into(),
        reference: l.ligne.reference.as_str().into(),
        libelle: l.ligne.libelle.as_str().into(),
        debit,
        credit,
        marque: l
            .lettrage
            .map_or_else(String::new, |n| format!("L{n}"))
            .into(),
        choisie,
        cochable: l.lettrage.is_none(),
        defaisable: l.lettrage.is_some(),
    }
}

fn recevoir_lignes(f: &FenetrePrincipale, lignes: Vec<LigneAgee>) {
    let montrees = etat(|e| {
        e.choisies.retain(|id| {
            lignes
                .iter()
                .any(|l| l.ligne.id == *id && l.lettrage.is_none())
        });
        e.propositions.clear();
        e.lignes = lignes;
        e.lignes
            .iter()
            .map(|l| ligne_ui(l, e.choisies.contains(&l.ligne.id)))
            .collect::<Vec<_>>()
    });
    let a = api(f);
    a.set_curseur(a.get_curseur().min(montrees.len() as i32 - 1).max(0));
    a.set_lignes(ModelRc::new(VecModel::from(montrees)));
    a.set_propositions(ModelRc::default());
    a.set_ambigues("".into());
    a.set_lu(true);
    montrer_selection(f);
}

fn compte_choisi() -> Option<NumeroCompte> {
    etat(|e| NumeroCompte::nouveau(&e.compte).ok())
}

fn lire_compte(f: &FenetrePrincipale) {
    let Some(compte) = compte_choisi() else {
        return;
    };
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        move |d, u| d.lignes_a_lettrer(u, &compte),
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(lignes) => recevoir_lignes(f, lignes),
                Err(e) => {
                    api(f).set_lu(true);
                    dire(f, &e, true);
                }
            }
        },
    );
    api(f).set_compte_choisi(true);
}

/// Une écriture de lettrage, puis la relecture du compte dans le même travail.
fn ecrire(
    f: &FenetrePrincipale,
    reussite: &'static str,
    geste: impl FnOnce(&mut Dossier, &Utilisateur, &NumeroCompte) -> Resultat<()> + Send + 'static,
) {
    let a = api(f);
    let Some(compte) = compte_choisi() else {
        return;
    };
    if a.get_occupe() {
        return;
    }
    a.set_occupe(true);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        move |d, u| {
            geste(d, u, &compte)?;
            Ok(d.lignes_a_lettrer(u, &compte))
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(Ok(lignes)) => {
                    etat(|e| e.choisies.clear());
                    recevoir_lignes(f, lignes);
                    dire(f, reussite, false);
                }
                Ok(Err(e)) => dire(
                    f,
                    &format!("{reussite} La relecture du compte a échoué : {e}"),
                    true,
                ),
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

fn recevoir_propositions(f: &FenetrePrincipale, p: Propositions) {
    let monnaie = api(f).get_monnaie();
    let (groupes, ambigues) = etat(|e| {
        let decrire = |ids: &[IdLigne]| {
            ids.iter()
                .filter_map(|id| e.lignes.iter().find(|l| l.ligne.id == *id))
                .map(|l| {
                    format!(
                        "{} {} : {} {monnaie}",
                        ecrire_date(l.ligne.date_valeur),
                        l.ligne.reference,
                        ecrire_montant(l.ligne.solde.unites())
                    )
                })
                .collect::<Vec<_>>()
                .join(" ; ")
        };
        let groupes: Vec<String> = p.groupes.iter().map(|g| decrire(g)).collect();
        let ambigues: Vec<String> = p
            .ambigues
            .iter()
            .map(|g| format!("À choisir à la main : {}", decrire(g)))
            .collect();
        e.propositions = p.groupes;
        (groupes, ambigues)
    });
    if groupes.is_empty() && ambigues.is_empty() {
        dire(f, "Aucune proposition pour ce compte.", false);
    } else {
        dire(f, "", false);
    }
    let a = api(f);
    a.set_propositions(textes(groupes));
    a.set_ambigues(ambigues.join("\n").into());
}

fn montrer_balance(f: &FenetrePrincipale, bornes: &[u32], soldes: Vec<SoldeAge>) {
    let mut totaux = vec![Montant::ZERO; bornes.len() + 1];
    let mut total = Montant::ZERO;
    let mut depasse = false;
    let lignes: Vec<LigneAgeeUi> = etat(|e| {
        soldes
            .into_iter()
            .map(|s| {
                for (t, m) in totaux.iter_mut().zip(&s.tranches) {
                    depasse |= t.plus(*m).map(|n| *t = n).is_err();
                }
                depasse |= total.plus(s.total).map(|n| total = n).is_err();
                LigneAgeeUi {
                    intitule: e
                        .intitules
                        .get(s.compte.as_str())
                        .map_or("", String::as_str)
                        .into(),
                    compte: s.compte.as_str().into(),
                    tranches: textes(s.tranches.iter().map(|m| ecrire_montant(m.unites()))),
                    total: ecrire_montant(s.total.unites()).into(),
                    anomalie: s
                        .anomalie
                        .map_or_else(String::new, |m| m.to_string())
                        .into(),
                }
            })
            .collect()
    });
    let a = api(f);
    a.set_tranches(textes(titres_tranches(bornes)));
    a.set_agees(ModelRc::new(VecModel::from(lignes)));
    a.set_totaux(textes(totaux.iter().map(|m| ecrire_montant(m.unites()))));
    a.set_total(ecrire_montant(total.unites()).into());
    a.set_balance_lue(true);
    if depasse {
        dire(
            f,
            "Les totaux sont trop grands pour être additionnés.",
            true,
        );
    }
}

fn balance(f: &FenetrePrincipale) {
    let a = api(f);
    if a.get_arrete().is_empty() {
        a.set_arrete(ecrire_date(chrono::Local::now().date_naive()).into());
    }
    let Some(arrete) = date(&a.get_arrete()) else {
        return dire(f, "La date d'arrêté s'écrit JJ/MM/AAAA.", true);
    };
    let Some(bornes) = bornes(&a.get_bornes()) else {
        return dire(
            f,
            "Les tranches sont une à quatre bornes croissantes en jours, par exemple 30, 60, 90.",
            true,
        );
    };
    dire(f, "", false);
    let prefixe = if a.get_tiers() == 0 { "41" } else { "40" };
    a.set_balance_lue(false);
    a.set_agees(ModelRc::default());
    let tour = etat(|e| {
        e.tour_balance = e.tour_balance.wrapping_add(1);
        e.tour_balance
    });
    let demandees = bornes.clone();
    travailler(
        envoi(),
        move |d, u| d.balance_agee(u, prefixe, arrete, &demandees),
        move |f, r| {
            if etat(|e| e.tour_balance) != tour {
                return;
            }
            match r {
                Ok(soldes) => montrer_balance(f, &bornes, soldes),
                Err(e) => {
                    api(f).set_balance_lue(true);
                    dire(f, &e, true);
                }
            }
        },
    );
}

fn ouvrir(f: &FenetrePrincipale) {
    dire(f, "", false);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        |d, u| referentiel(d, u, &["40", "41"]),
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(lu) => {
                    let a = api(f);
                    a.set_peut_saisir(lu.peut_saisir);
                    a.set_monnaie(lu.monnaie.into());
                    etat(|e| (e.comptes, e.intitules) = lu.comptes);
                    // Au retour, le compte suivi est relu.
                    lire_compte(f);
                    if a.get_vue() == 1 {
                        balance(f);
                    }
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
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
    quand!(on_ouvrir, |f| { ouvrir(&f) });
    quand!(on_chercher_compte, |f, texte| {
        let trouves = etat(|e| {
            e.proposes = chercher(&e.comptes, &texte);
            e.proposes
                .iter()
                .map(|&i| etiquette(&e.comptes[i]))
                .collect::<Vec<_>>()
        });
        api(&f).set_comptes_proposes(textes(trouves));
    });
    quand!(on_choisir_compte, |f, rang| {
        let choisi = etat(|e| {
            let i = *e.proposes.get(usize::try_from(rang).ok()?)?;
            let c = e.comptes.get(i)?.clone();
            e.compte = c.0.clone();
            e.tour = e.tour.wrapping_add(1);
            Some(etiquette(&c))
        });
        let Some(texte) = choisi else { return };
        api(&f).set_compte(texte.into());
        api(&f).set_lu(false);
        effacer_lignes(&f);
        dire(&f, "", false);
        lire_compte(&f);
    });
    quand!(on_quitter_compte, |f| {
        let texte = etat(|e| {
            e.comptes
                .iter()
                .find(|c| c.0 == e.compte)
                .map(etiquette)
                .unwrap_or_default()
        });
        api(&f).set_compte(texte.into());
    });
    quand!(on_basculer, |f, rang| {
        let change = etat(|e| {
            let i = usize::try_from(rang).ok()?;
            let l = e.lignes.get(i).filter(|l| l.lettrage.is_none())?;
            let choisie = !e.choisies.remove(&l.ligne.id);
            if choisie {
                e.choisies.insert(l.ligne.id);
            }
            Some((i, ligne_ui(l, choisie)))
        });
        // La seule ligne changée : la place et le défilement restent.
        if let Some((i, ligne)) = change {
            api(&f).get_lignes().set_row_data(i, ligne);
            montrer_selection(&f);
            dire(&f, "", false);
        }
    });
    quand!(on_decocher, |f| {
        etat(|e| e.choisies.clear());
        let montrees = etat(|e| {
            e.lignes
                .iter()
                .map(|l| ligne_ui(l, false))
                .collect::<Vec<_>>()
        });
        let modele = api(&f).get_lignes();
        for (i, l) in montrees.into_iter().enumerate() {
            modele.set_row_data(i, l);
        }
        montrer_selection(&f);
    });
    quand!(on_lettrer, |f| {
        let ids: Vec<IdLigne> = etat(|e| e.choisies.iter().copied().collect());
        ecrire(&f, "Lettrage enregistré.", move |d, u, c| {
            d.lettrer(u, c, &ids).map(|_| ())
        });
    });
    quand!(on_accepter, |f, rang| {
        let ids = etat(|e| e.propositions.get(usize::try_from(rang).ok()?).cloned());
        let Some(ids) = ids else { return };
        ecrire(&f, "Lettrage enregistré.", move |d, u, c| {
            d.lettrer(u, c, &ids).map(|_| ())
        });
    });
    quand!(on_delettrer, |f, rang| {
        let lettrage = etat(|e| e.lignes.get(usize::try_from(rang).ok()?)?.lettrage);
        let Some(lettrage) = lettrage else { return };
        ecrire(&f, "Lettrage défait.", move |d, u, _| {
            d.delettrer(u, lettrage)
        });
    });
    quand!(on_proposer, |_f| {
        let Some(compte) = compte_choisi() else {
            return;
        };
        let tour = etat(|e| e.tour);
        travailler(
            envoi(),
            move |d, u| d.proposer_lettrages(u, &compte),
            move |f, r| {
                if etat(|e| e.tour) != tour {
                    return;
                }
                match r {
                    Ok(p) => recevoir_propositions(f, p),
                    Err(e) => dire(f, &e, true),
                }
            },
        );
    });
    quand!(on_balance, |f| { balance(&f) });
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn les_tranches_se_lisent_et_se_nomment() {
        assert_eq!(bornes("30, 60, 90"), Some(vec![30, 60, 90]));
        assert_eq!(bornes(" 45 "), Some(vec![45]));
        for faux in ["", "60, 30", "30, 30", "a", "1,2,3,4,5", "-1"] {
            assert_eq!(bornes(faux), None, "{faux}");
        }
        assert_eq!(
            titres_tranches(&[30, 60]),
            ["0 à 30 j", "31 à 60 j", "Plus de 60 j"]
        );
    }
}
