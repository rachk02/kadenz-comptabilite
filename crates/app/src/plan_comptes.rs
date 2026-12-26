//! Plan de comptes : arbre par classe, recherche, fiche, sous-compte, sommeil.
//! Les règles sont dans `compta-stockage` ; la base passe par le fil de travail.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::mpsc::Sender;

use compta_domaine::NumeroCompte;
use compta_stockage::{Compte, Dossier, Droit, Resultat, Utilisateur};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::lettrage::travailler;
use crate::saisie::pli;
use crate::session::Ordre;
use crate::{FenetrePrincipale, LigneCompteUi, Page, PlanApi};

/// En-têtes des classes du SYSCOHADA révisé, titre VII, chapitres par classe
/// (`syscohada-revise.pdf`, pages 223, 320, 354, 382, 414, 438, 471, 492, 509).
const CLASSES: [&str; 9] = [
    "Comptes de ressources durables",
    "Comptes d'actif immobilisé",
    "Comptes de stocks",
    "Comptes de tiers",
    "Comptes de trésorerie",
    "Comptes de charges des activités ordinaires",
    "Comptes de produits des activités ordinaires",
    "Comptes des autres charges et autres produits",
    "Comptes des engagements hors bilan et comptes de la comptabilité analytique de gestion",
];

/// Les comptes du dossier et le droit de les modifier.
struct Lu {
    comptes: Vec<Compte>,
    peut: bool,
}

fn lire(d: &mut Dossier, u: &Utilisateur) -> Resultat<Lu> {
    let mut comptes = d.comptes(u)?;
    let affiches = compta_plan::libelles_affiches(
        comptes
            .iter()
            .map(|c| (c.numero.as_str(), c.libelle.as_str())),
    );
    for c in &mut comptes {
        if let Some(l) = affiches.get(c.numero.as_str()) {
            c.libelle.clone_from(l);
        }
    }
    Ok(Lu {
        comptes,
        peut: u.role.autorise(Droit::Parametrer),
    })
}

/// Les numéros des comptes dont `numero` prolonge le sien, du plus court au plus long.
fn ascendants<'a>(
    numero: &'a str,
    plan: &'a BTreeMap<&str, &Compte>,
) -> impl Iterator<Item = &'a str> {
    (2..numero.len())
        .filter_map(|n| numero.get(..n))
        .filter(|p| plan.contains_key(p))
}

/// Les lignes visibles de l'arbre. `ouverts` : numéros des branches dépliées
/// (un chiffre pour une classe). Une recherche montre les comptes trouvés et
/// les branches qui y mènent, quel que soit le dépliage.
fn arbre(
    comptes: &[Compte],
    ouverts: &BTreeSet<String>,
    recherche: &str,
    choisi: Option<&str>,
) -> Vec<LigneCompteUi> {
    let plan: BTreeMap<&str, &Compte> = comptes.iter().map(|c| (c.numero.as_str(), c)).collect();
    let texte = pli(recherche.trim());
    let mots: Vec<&str> = texte.split_whitespace().collect();
    // Comptes à montrer pendant une recherche.
    let montres: Option<BTreeSet<&str>> = (!texte.is_empty()).then(|| {
        let mut montres = BTreeSet::new();
        for (&numero, c) in &plan {
            let libelle = pli(&c.libelle);
            if numero.starts_with(&texte) || mots.iter().all(|m| libelle.contains(m)) {
                montres.insert(numero);
                montres.extend(ascendants(numero, &plan));
            }
        }
        montres
    });
    let mut enfants: BTreeSet<&str> = BTreeSet::new();
    for &numero in plan.keys() {
        if let Some(parent) = ascendants(numero, &plan).last() {
            enfants.insert(parent);
        }
    }
    let mut lignes = Vec::new();
    for (classe, titre) in (1..=9).zip(CLASSES) {
        let classe = classe.to_string();
        let mut de_la_classe = plan
            .iter()
            .filter(|(n, _)| n.starts_with(&classe))
            .filter(|(n, _)| montres.as_ref().is_none_or(|m| m.contains(*n)))
            .peekable();
        if de_la_classe.peek().is_none() {
            continue;
        }
        let ouverte = montres.is_some() || ouverts.contains(&classe);
        lignes.push(LigneCompteUi {
            numero: classe.as_str().into(),
            libelle: titre.into(),
            classe: true,
            depliable: true,
            ouverte,
            ..LigneCompteUi::default()
        });
        if !ouverte {
            continue;
        }
        // Dans l'ordre des numéros, un compte vient avant ses subdivisions.
        for (&numero, c) in de_la_classe {
            let mut retrait = 1;
            let visible = ascendants(numero, &plan).all(|p| {
                retrait += 1;
                montres.is_some() || ouverts.contains(p)
            });
            if !visible {
                continue;
            }
            let depliable = enfants.contains(numero);
            lignes.push(LigneCompteUi {
                numero: numero.into(),
                libelle: c.libelle.as_str().into(),
                retrait,
                classe: false,
                depliable,
                ouverte: depliable && (montres.is_some() || ouverts.contains(numero)),
                sommeil: c.ferme,
                ajoute: !c.officiel,
                choisie: choisi == Some(numero),
            });
        }
    }
    lignes
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    comptes: Vec<Compte>,
    ouverts: BTreeSet<String>,
    /// Ligne choisie : un compte, ou une classe (un chiffre).
    choisi: Option<String>,
    /// Numéro proposé à l'ouverture de la saisie.
    propose: String,
    lignes: Rc<VecModel<LigneCompteUi>>,
    /// Change avec le dossier.
    tour: u64,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> PlanApi<'_> {
    f.global::<PlanApi>()
}

fn envoi() -> Option<Sender<Ordre>> {
    etat(|e| e.envoi.clone())
}

fn dire(f: &FenetrePrincipale, message: &str, erreur: bool) {
    api(f).set_message(message.into());
    api(f).set_erreur(erreur);
}

/// Ne touche que les lignes qui changent : la place dans la liste reste.
fn remplacer(modele: &VecModel<LigneCompteUi>, neuves: Vec<LigneCompteUi>) {
    let meme = |i: usize, l: &LigneCompteUi| {
        modele
            .row_data(i)
            .is_some_and(|v| v.numero == l.numero && v.classe == l.classe)
    };
    let debut = neuves
        .iter()
        .enumerate()
        .take_while(|(i, l)| meme(*i, l))
        .count();
    let anciennes = modele.row_count();
    let fin = (0..(anciennes.min(neuves.len()) - debut))
        .take_while(|k| meme(anciennes - 1 - k, &neuves[neuves.len() - 1 - k]))
        .count();
    for i in (debut..anciennes - fin).rev() {
        modele.remove(i);
    }
    let total = neuves.len();
    for (i, ligne) in neuves.into_iter().enumerate() {
        if i >= debut && i < total - fin {
            modele.insert(i, ligne);
        } else if modele.row_data(i).as_ref() != Some(&ligne) {
            modele.set_row_data(i, ligne);
        }
    }
}

fn montrer(f: &FenetrePrincipale) {
    let a = api(f);
    let recherche = a.get_recherche();
    let (lignes, modele) = etat(|e| {
        (
            arbre(&e.comptes, &e.ouverts, &recherche, e.choisi.as_deref()),
            e.lignes.clone(),
        )
    });
    remplacer(&modele, lignes);
    montrer_fiche(f);
}

/// La fiche suit le compte choisi ; une saisie en cours reste.
fn montrer_fiche(f: &FenetrePrincipale) {
    let a = api(f);
    if a.get_nouveau() {
        return;
    }
    let compte = etat(|e| {
        let choisi = e.choisi.as_deref()?;
        e.comptes
            .iter()
            .find(|c| c.numero.as_str() == choisi)
            .cloned()
    });
    let Some(c) = compte else {
        a.set_ouverte(false);
        return;
    };
    a.set_numero(c.numero.as_str().into());
    a.set_libelle(c.libelle.as_str().into());
    a.set_origine(
        if c.officiel {
            "Compte du plan officiel SYSCOHADA."
        } else {
            "Sous-compte ajouté par l'entreprise."
        }
        .into(),
    );
    a.set_officiel(c.officiel);
    a.set_sommeil(c.ferme);
    a.set_ouverte(true);
}

fn choisir(f: &FenetrePrincipale, rang: i32) {
    let Ok(rang) = usize::try_from(rang) else {
        return;
    };
    let Some(ligne) = etat(|e| e.lignes.row_data(rang)) else {
        return;
    };
    let numero = ligne.numero.to_string();
    let a = api(f);
    a.set_nouveau(false);
    a.set_modifiee(false);
    dire(f, "", false);
    etat(|e| {
        // Un second clic sur le compte choisi replie sa branche.
        if ligne.depliable && a.get_recherche().trim().is_empty() {
            let deja = e.choisi.as_ref() == Some(&numero) || ligne.classe;
            if !ligne.ouverte {
                e.ouverts.insert(numero.clone());
            } else if deja {
                e.ouverts.remove(&numero);
            }
        }
        e.choisi = Some(numero.clone());
    });
    montrer(f);
}

fn deplacer(f: &FenetrePrincipale, pas: i32) {
    let modele = etat(|e| e.lignes.clone());
    let choisi = etat(|e| e.choisi.clone());
    let rang = choisi.and_then(|n| modele.iter().position(|l| l.numero == n.as_str()));
    // Une saisie en cours ne se quitte pas au clavier.
    if api(f).get_modifiee() || modele.row_count() == 0 {
        return;
    }
    if pas.abs() == 2 {
        let Some(l) = rang.and_then(|r| modele.row_data(r)) else {
            return;
        };
        etat(|e| {
            if pas > 0 && l.depliable {
                e.ouverts.insert(l.numero.to_string());
            } else {
                e.ouverts.remove(l.numero.as_str());
            }
        });
        return montrer(f);
    }
    let dernier = modele.row_count() - 1;
    let suivant = match rang {
        Some(r) if pas < 0 => r.saturating_sub(1),
        Some(r) => (r + 1).min(dernier),
        None => 0,
    };
    if let Some(l) = modele.row_data(suivant) {
        api(f).set_nouveau(false);
        dire(f, "", false);
        etat(|e| e.choisi = Some(l.numero.to_string()));
        montrer(f);
    }
}

fn creer(f: &FenetrePrincipale) {
    let a = api(f);
    // Le compte choisi est proposé comme début du numéro.
    let propose = etat(|e| {
        e.propose = e
            .choisi
            .clone()
            .filter(|n| n.len() >= 2)
            .unwrap_or_default();
        e.propose.clone()
    });
    a.set_nouveau_numero(propose.into());
    a.set_nouveau_libelle("".into());
    a.set_modifiee(false);
    a.set_nouveau(true);
    a.set_ouverte(true);
    dire(f, "", false);
}

fn fermer(f: &FenetrePrincipale) {
    let a = api(f);
    let saisie = a.get_nouveau();
    a.set_nouveau(false);
    a.set_modifiee(false);
    dire(f, "", false);
    // Annuler une saisie revient au compte choisi ; Fermer une fiche la referme.
    if !saisie {
        etat(|e| e.choisi = None);
        a.set_ouverte(false);
    }
    montrer(f);
}

/// Un geste sur la base : un seul à la fois, puis le plan relu.
fn agir(
    f: &FenetrePrincipale,
    geste: impl FnOnce(&mut Dossier, &Utilisateur) -> Resultat<()> + Send + 'static,
    suite: impl FnOnce(&FenetrePrincipale) + Send + 'static,
) {
    let a = api(f);
    if a.get_occupe() {
        return;
    }
    a.set_occupe(true);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        move |d, u| {
            geste(d, u)?;
            lire(d, u)
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(lu) => {
                    etat(|e| e.comptes = lu.comptes);
                    suite(f);
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

fn enregistrer(f: &FenetrePrincipale) {
    let a = api(f);
    if !a.get_nouveau() {
        return;
    }
    let numero = match NumeroCompte::nouveau(a.get_nouveau_numero().trim()) {
        Ok(n) => n,
        Err(e) => return dire(f, &e.to_string(), true),
    };
    let libelle = a.get_nouveau_libelle().to_string();
    let cree = numero.as_str().to_string();
    agir(
        f,
        move |d, u| d.ajouter_compte(u, &numero, &libelle),
        move |f| {
            let a = api(f);
            a.set_nouveau(false);
            a.set_modifiee(false);
            // La recherche sur le numéro montre la ligne créée et ses branches.
            a.set_recherche(cree.as_str().into());
            etat(|e| {
                e.ouverts.insert(cree[..1].to_string());
                let parents: Vec<String> = e
                    .comptes
                    .iter()
                    .map(|c| c.numero.as_str().to_string())
                    .filter(|n| *n != cree && cree.starts_with(n.as_str()))
                    .collect();
                e.ouverts.extend(parents);
                e.choisi = Some(cree);
            });
            montrer(f);
            dire(f, "Sous-compte enregistré.", false);
        },
    );
}

fn choisi() -> Option<NumeroCompte> {
    etat(|e| e.choisi.clone()).and_then(|n| NumeroCompte::nouveau(&n).ok())
}

fn basculer_sommeil(f: &FenetrePrincipale) {
    let Some(numero) = choisi() else { return };
    let endormir = !api(f).get_sommeil();
    agir(
        f,
        move |d, u| d.fermer_compte(u, &numero, endormir),
        move |f| {
            montrer(f);
            let message = if endormir {
                "Compte mis en sommeil."
            } else {
                "Compte réveillé."
            };
            dire(f, message, false);
        },
    );
}

fn supprimer(f: &FenetrePrincipale) {
    let Some(numero) = choisi() else { return };
    let supprime = numero.as_str().to_string();
    agir(
        f,
        move |d, u| d.supprimer_compte(u, &numero),
        move |f| {
            etat(|e| e.choisi = None);
            api(f).set_ouverte(false);
            montrer(f);
            dire(f, &format!("Compte {supprime} supprimé."), false);
        },
    );
}

fn ouvrir(f: &FenetrePrincipale) {
    if !api(f).get_modifiee() {
        dire(f, "", false);
    }
    let (tour, modele) = etat(|e| (e.tour, e.lignes.clone()));
    api(f).set_lignes(ModelRc::from(modele));
    travailler(envoi(), lire, move |f, r| {
        if etat(|e| e.tour) != tour {
            return;
        }
        match r {
            Ok(lu) => {
                let a = api(f);
                a.set_peut_parametrer(lu.peut);
                a.set_lu(true);
                etat(|e| e.comptes = lu.comptes);
                montrer(f);
            }
            Err(e) => dire(f, &e, true),
        }
    });
}

fn vider(f: &FenetrePrincipale) {
    let modele = etat(|e| {
        *e = Etat {
            envoi: e.envoi.take(),
            tour: e.tour.wrapping_add(1),
            ..Etat::default()
        };
        e.lignes.clone()
    });
    let a = api(f);
    a.set_lignes(ModelRc::from(modele));
    a.set_recherche("".into());
    a.set_lu(false);
    a.set_occupe(false);
    a.set_peut_parametrer(false);
    a.set_ouverte(false);
    a.set_nouveau(false);
    a.set_modifiee(false);
    a.set_numero("".into());
    a.set_libelle("".into());
    a.set_nouveau_numero("".into());
    a.set_nouveau_libelle("".into());
    dire(f, "", false);
}

/// Un sous-compte commencé retient la fermeture du dossier ou du logiciel.
pub(crate) fn retenir(f: &FenetrePrincipale) -> bool {
    let modifiee = api(f).get_modifiee();
    if modifiee {
        f.set_page(Page::PlanComptes);
        dire(
            f,
            "Enregistrez le sous-compte ou annulez-le avant de quitter le dossier ou le logiciel.",
            true,
        );
    }
    modifiee
}

pub(crate) fn installer(f: &FenetrePrincipale, envoi_fil: Sender<Ordre>) {
    etat(|e| e.envoi = Some(envoi_fil));
    let a = api(f);
    macro_rules! quand {
        ($rappel:ident, |$f:ident $(, $x:ident)*| $corps:expr) => {{
            let faible = f.as_weak();
            a.$rappel(move |$($x),*| {
                if let Some($f) = faible.upgrade() {
                    $corps;
                }
            });
        }};
    }
    quand!(on_ouvrir, |f| ouvrir(&f));
    quand!(on_filtrer, |f| montrer(&f));
    quand!(on_choisir, |f, rang| choisir(&f, rang));
    quand!(on_deplacer, |f, pas| deplacer(&f, pas));
    quand!(on_creer, |f| creer(&f));
    quand!(on_fermer, |f| fermer(&f));
    quand!(on_enregistrer, |f| enregistrer(&f));
    quand!(on_basculer_sommeil, |f| basculer_sommeil(&f));
    quand!(on_supprimer, |f| supprimer(&f));
    quand!(on_oublier, |f| vider(&f));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compte(numero: &str, libelle: &str, ferme: bool) -> Compte {
        Compte {
            numero: NumeroCompte::nouveau(numero).unwrap(),
            libelle: libelle.into(),
            officiel: numero.len() < 5,
            ferme,
            detail: true,
        }
    }

    fn plan() -> Vec<Compte> {
        vec![
            compte("41", "Clients et comptes rattachés", false),
            compte("411", "Clients", false),
            compte("41101", "Société Œuvre « Éléphant » n° 1", true),
            compte("52", "Banques", false),
        ]
    }

    fn vues(recherche: &str, ouverts: &[&str]) -> Vec<(String, i32)> {
        let ouverts = ouverts.iter().map(|o| (*o).to_string()).collect();
        arbre(&plan(), &ouverts, recherche, None)
            .iter()
            .map(|l| (l.numero.to_string(), l.retrait))
            .collect()
    }

    fn attendu(lignes: &[(&str, i32)]) -> Vec<(String, i32)> {
        lignes.iter().map(|(n, r)| ((*n).to_string(), *r)).collect()
    }

    #[test]
    fn l_arbre_se_deplie_par_classe_puis_par_compte() {
        assert_eq!(vues("", &[]), attendu(&[("4", 0), ("5", 0)]));
        assert_eq!(vues("", &["4"]), attendu(&[("4", 0), ("41", 1), ("5", 0)]));
        assert_eq!(
            vues("", &["4", "41", "411"]),
            attendu(&[("4", 0), ("41", 1), ("411", 2), ("41101", 3), ("5", 0)])
        );
    }

    #[test]
    fn la_recherche_ouvre_les_branches_utiles_sans_tenir_aux_accents() {
        let branche = attendu(&[("4", 0), ("41", 1), ("411", 2), ("41101", 3)]);
        for texte in ["oeuvre elephant", "ŒUVRE ÉLÉPHANT", "societe n° 1", "4110"] {
            assert_eq!(vues(texte, &[]), branche, "{texte}");
        }
        assert!(vues("introuvable", &[]).is_empty());
    }

    #[test]
    fn un_compte_en_sommeil_reste_dans_le_plan() {
        let lignes = arbre(&plan(), &BTreeSet::new(), "41101", Some("41101"));
        let l = lignes.last().unwrap();
        assert!(l.sommeil && l.ajoute && l.choisie);
    }

    #[test]
    fn seules_les_lignes_changees_sont_remplacees() {
        let ligne = |n: &str| LigneCompteUi {
            numero: n.into(),
            ..LigneCompteUi::default()
        };
        let modele = VecModel::from(vec![ligne("4"), ligne("5")]);
        for voulu in [
            vec!["4", "41", "411", "5"],
            vec!["4", "5"],
            vec![],
            vec!["5"],
        ] {
            remplacer(&modele, voulu.iter().map(|n| ligne(n)).collect());
            let lu: Vec<String> = modele.iter().map(|l| l.numero.to_string()).collect();
            assert_eq!(lu, voulu);
        }
    }
}
