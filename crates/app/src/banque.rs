//! Rapprochement bancaire : import du relevé CSV avec aperçu, pointage et état.
//! Base et fichier passent par le fil de travail ; un résultat périmé est jeté.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::mpsc::Sender;

use chrono::NaiveDate;
use compta_domaine::rapprochement::{Element, EtatRapprochement, IdElement, Releve, pointable};
use compta_domaine::{Montant, NumeroCompte};
use compta_import::{ColonnesMontant, FormatReleve, lire_releve};
use compta_stockage::{Dossier, Resultat, Utilisateur};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::lettrage::{colonnes, referentiel, textes, travailler};
use crate::saisie::{chercher, date, ecrire_date, ecrire_montant, etiquette};
use crate::session::Ordre;
use crate::{BanqueApi, FenetrePrincipale, LigneSuivi};

/// Lignes montrées par l'aperçu.
const APERCU: usize = 500;

/// Solde d'un relevé : zéro et découvert admis, pas de décimales.
fn solde(texte: &str) -> Option<i64> {
    let net: String = texte.chars().filter(|c| !c.is_whitespace()).collect();
    let (negatif, net) = match net.strip_prefix(['-', '\u{2212}']) {
        Some(reste) => (true, reste),
        None => (false, net.as_str()),
    };
    let entier = match net.split_once(',') {
        None => net,
        Some((entier, "0" | "00")) => entier,
        Some(_) => return None,
    };
    if entier.is_empty() || !entier.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = entier.parse().ok()?;
    Some(if negatif { -n } else { n })
}

/// Le relevé lu, gardé tel quel : ce sont ces octets qui sont importés.
struct Lu {
    signature: String,
    nom: String,
    octets: Vec<u8>,
    releve: Releve,
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    comptes: Vec<(String, String)>,
    proposes: Vec<usize>,
    compte: String,
    /// Les suspens montrés ; `None` sur un intertitre.
    elements: Vec<Option<Element>>,
    choisis: BTreeSet<IdElement>,
    lu: Option<Lu>,
    dernier_pointage: Option<i64>,
    dernier_releve: Option<i64>,
    tour: u64,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> BanqueApi<'_> {
    f.global::<BanqueApi>()
}

fn envoi() -> Option<Sender<Ordre>> {
    etat(|e| e.envoi.clone())
}

fn dire(f: &FenetrePrincipale, message: &str, erreur: bool) {
    api(f).set_message(message.into());
    api(f).set_erreur(erreur);
}

fn compte_choisi() -> Option<NumeroCompte> {
    etat(|e| NumeroCompte::nouveau(&e.compte).ok())
}

/// Ce qui dépend du compte suivi.
fn oublier_compte(f: &FenetrePrincipale) {
    etat(|e| {
        e.tour = e.tour.wrapping_add(1);
        e.elements.clear();
        e.choisis.clear();
        e.lu = None;
        e.dernier_pointage = None;
        e.dernier_releve = None;
    });
    let a = api(f);
    a.set_lu(false);
    a.set_sans_etat("".into());
    a.set_lignes(ModelRc::default());
    a.set_curseur(0);
    a.set_apercu(ModelRc::default());
    a.set_resume_apercu("".into());
    a.set_pointage_a_annuler(false);
    a.set_releve_a_retirer(false);
    montrer_selection(f);
}

/// Rien du dossier précédent ne reste.
pub(crate) fn vider(f: &FenetrePrincipale) {
    etat(|e| {
        *e = Etat {
            envoi: e.envoi.take(),
            tour: e.tour,
            ..Etat::default()
        };
    });
    oublier_compte(f);
    let a = api(f);
    a.set_compte("".into());
    a.set_compte_choisi(false);
    a.set_vue(0);
    a.set_occupe(false);
    a.set_arrete("".into());
    for effacer in [
        BanqueApi::set_chemin,
        BanqueApi::set_colonne_date,
        BanqueApi::set_colonne_libelle,
        BanqueApi::set_colonne_reference,
        BanqueApi::set_colonne_montant,
        BanqueApi::set_colonne_debit,
        BanqueApi::set_colonne_credit,
        BanqueApi::set_ouverture,
        BanqueApi::set_cloture,
    ] {
        effacer(&a, "".into());
    }
    a.set_message("".into());
}

fn montrer_selection(f: &FenetrePrincipale) {
    let (nombre, livres, banque, possible) = etat(|e| {
        let choisis: Vec<&Element> = e
            .elements
            .iter()
            .flatten()
            .filter(|x| e.choisis.contains(&x.id))
            .collect();
        let cote = |des_livres: bool| {
            choisis
                .iter()
                .filter(|x| matches!(x.id, IdElement::Livres(_)) == des_livres)
                .fold(0i64, |t, x| t.saturating_add(x.montant.unites()))
        };
        (
            choisis.len(),
            cote(true),
            cote(false),
            pointable(&choisis).unwrap_or(false),
        )
    });
    let a = api(f);
    a.set_pointable(possible);
    let texte = if nombre == 0 {
        String::new()
    } else {
        format!(
            "Choisies : {nombre}. Livres {}, relevé {}, différence {} {}.",
            ecrire_montant(livres),
            ecrire_montant(banque),
            ecrire_montant(livres.saturating_sub(banque)),
            a.get_monnaie()
        )
    };
    a.set_selection(texte.into());
}

fn intertitre(titre: &str) -> LigneSuivi {
    LigneSuivi {
        titre: titre.into(),
        ..LigneSuivi::default()
    }
}

fn ligne_montant(date: NaiveDate, reference: &str, libelle: &str, m: Montant) -> LigneSuivi {
    let (debit, credit) = colonnes(m);
    LigneSuivi {
        date: ecrire_date(date).into(),
        reference: reference.into(),
        libelle: libelle.into(),
        debit,
        credit,
        ..LigneSuivi::default()
    }
}

fn ligne_ui(e: &Element, choisie: bool) -> LigneSuivi {
    // Pointage incomplet à la date d'arrêté : à défaire, pas à pointer.
    let pointe = e.pointage.is_some();
    LigneSuivi {
        marque: if pointe { "Pointage incomplet" } else { "" }.into(),
        choisie,
        cochable: !pointe,
        defaisable: pointe,
        ..ligne_montant(e.date, &e.reference, &e.libelle, e.montant)
    }
}

type Rapproche = Result<EtatRapprochement, String>;

fn lire_etat(d: &mut Dossier, u: &Utilisateur, c: &NumeroCompte, arrete: NaiveDate) -> Rapproche {
    d.etat_rapprochement(u, c, arrete)
        .map_err(|e| e.to_string())
}

fn recevoir_etat(f: &FenetrePrincipale, lu: Rapproche) {
    let a = api(f);
    a.set_lu(true);
    let r = match lu {
        Ok(r) => r,
        Err(e) => {
            // Le plus souvent : aucun relevé à cette date. Un état vide.
            etat(|e| {
                e.elements.clear();
                e.choisis.clear();
            });
            a.set_lignes(ModelRc::default());
            a.set_sans_etat(e.into());
            return montrer_selection(f);
        }
    };
    a.set_sans_etat("".into());
    a.set_solde_livres(ecrire_montant(r.solde_livres.unites()).into());
    a.set_solde_banque(ecrire_montant(r.solde_banque.unites()).into());
    a.set_ecart(ecrire_montant(r.ecart.unites()).into());
    a.set_ecart_nul(r.ecart == Montant::ZERO);
    a.set_dernier_mouvement(
        r.dernier_mouvement_banque
            .map_or_else(|| "aucun".into(), ecrire_date)
            .into(),
    );
    a.set_anomalie(
        r.anomalie
            .map_or_else(String::new, |m| m.to_string())
            .into(),
    );
    let mut elements = Vec::new();
    let mut montrees = Vec::new();
    for (titre, suspens) in [
        ("Dans les livres, pas encore au relevé", r.livres_en_suspens),
        ("Au relevé, pas encore dans les livres", r.banque_en_suspens),
    ] {
        if suspens.is_empty() {
            continue;
        }
        elements.push(None);
        montrees.push(intertitre(titre));
        for e in suspens {
            montrees.push(ligne_ui(&e, false));
            elements.push(Some(e));
        }
    }
    etat(|e| {
        for (x, ligne) in elements.iter().zip(&mut montrees) {
            ligne.choisie = x.as_ref().is_some_and(|x| e.choisis.contains(&x.id));
        }
        e.choisis
            .retain(|id| elements.iter().flatten().any(|x| x.id == *id));
        e.elements = elements;
    });
    a.set_curseur(a.get_curseur().min(montrees.len() as i32 - 1).max(0));
    a.set_lignes(ModelRc::new(VecModel::from(montrees)));
    montrer_selection(f);
}

fn arrete(f: &FenetrePrincipale) -> Option<NaiveDate> {
    let a = api(f);
    if a.get_arrete().is_empty() {
        a.set_arrete(ecrire_date(chrono::Local::now().date_naive()).into());
    }
    date(&a.get_arrete())
}

fn actualiser(f: &FenetrePrincipale) {
    let Some(compte) = compte_choisi() else {
        return;
    };
    let Some(arrete) = arrete(f) else {
        return dire(f, "La date d'arrêté s'écrit JJ/MM/AAAA.", true);
    };
    dire(f, "", false);
    api(f).set_lu(false);
    let tour = etat(|e| {
        e.tour = e.tour.wrapping_add(1);
        e.tour
    });
    travailler(
        envoi(),
        move |d, u| Ok(lire_etat(d, u, &compte, arrete)),
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(lu) => recevoir_etat(f, lu),
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Une écriture, puis l'état relu dans le même travail. `apres` note ce que
/// l'écriture a rendu, même si le compte affiché a changé entre-temps.
fn ecrire<T: Send + 'static>(
    f: &FenetrePrincipale,
    reussite: &'static str,
    geste: impl FnOnce(&mut Dossier, &Utilisateur, &NumeroCompte) -> Resultat<T> + Send + 'static,
    apres: impl FnOnce(&mut Etat, T) + Send + 'static,
) {
    let a = api(f);
    let Some(compte) = compte_choisi() else {
        return;
    };
    let Some(arrete) = arrete(f) else {
        return dire(f, "La date d'arrêté s'écrit JJ/MM/AAAA.", true);
    };
    if a.get_occupe() {
        return;
    }
    a.set_occupe(true);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        move |d, u| {
            let rendu = geste(d, u, &compte)?;
            Ok((rendu, lire_etat(d, u, &compte, arrete)))
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok((rendu, lu)) => {
                    let (pointage, releve) = etat(|e| {
                        e.choisis.clear();
                        apres(e, rendu);
                        (e.dernier_pointage.is_some(), e.dernier_releve.is_some())
                    });
                    api(f).set_pointage_a_annuler(pointage);
                    api(f).set_releve_a_retirer(releve);
                    recevoir_etat(f, lu);
                    dire(f, reussite, false);
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Tout ce qui change la lecture du fichier.
fn signature(f: &FenetrePrincipale) -> String {
    let a = api(f);
    [
        a.get_chemin().to_string(),
        a.get_separateur().to_string(),
        a.get_format_date().to_string(),
        a.get_colonne_date().to_string(),
        a.get_colonne_libelle().to_string(),
        a.get_colonne_reference().to_string(),
        a.get_mode_montant().to_string(),
        a.get_colonne_montant().to_string(),
        a.get_inverse().to_string(),
        a.get_colonne_debit().to_string(),
        a.get_colonne_credit().to_string(),
        a.get_ouverture().to_string(),
        a.get_cloture().to_string(),
    ]
    .join("\u{1f}")
}

fn format(f: &FenetrePrincipale) -> Result<FormatReleve, &'static str> {
    let a = api(f);
    let colonne = |texte: slint::SharedString| {
        let t = texte.trim().to_string();
        if t.is_empty() {
            Err("Donnez le nom de chaque colonne, tel qu'il est écrit dans l'en-tête du fichier.")
        } else {
            Ok(t)
        }
    };
    let reference = a.get_colonne_reference().trim().to_string();
    Ok(FormatReleve {
        separateur: match a.get_separateur() {
            0 => b';',
            1 => b',',
            _ => b'\t',
        },
        format_date: match a.get_format_date() {
            0 => "%d/%m/%Y",
            1 => "%Y-%m-%d",
            _ => "%d-%m-%Y",
        }
        .into(),
        date: colonne(a.get_colonne_date())?,
        libelle: colonne(a.get_colonne_libelle())?,
        reference: (!reference.is_empty()).then_some(reference),
        montant: if a.get_mode_montant() == 0 {
            ColonnesMontant::Signe {
                colonne: colonne(a.get_colonne_montant())?,
                inverse: a.get_inverse(),
            }
        } else {
            ColonnesMontant::DebitCredit {
                debit: colonne(a.get_colonne_debit())?,
                credit: colonne(a.get_colonne_credit())?,
            }
        },
    })
}

fn lire_apercu(f: &FenetrePrincipale) {
    let a = api(f);
    etat(|e| e.lu = None);
    a.set_apercu(ModelRc::default());
    a.set_resume_apercu("".into());
    let format = match format(f) {
        Ok(format) => format,
        Err(e) => return dire(f, e, true),
    };
    let (Some(ouverture), Some(cloture)) = (solde(&a.get_ouverture()), solde(&a.get_cloture()))
    else {
        return dire(
            f,
            "Les soldes d'ouverture et de clôture du relevé s'écrivent en chiffres, par exemple 150 000 ou -5 000.",
            true,
        );
    };
    // Un chemin copié depuis l'Explorateur arrive entre guillemets.
    let chemin = a.get_chemin().trim().trim_matches('"').to_string();
    if chemin.is_empty() {
        return dire(f, "Indiquez le chemin du fichier CSV.", true);
    }
    dire(f, "Lecture du fichier...", false);
    a.set_occupe(true);
    let tour = etat(|e| e.tour);
    let signature = signature(f);
    travailler(
        envoi(),
        move |_, _| {
            let nom = Path::new(&chemin)
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            Ok(std::fs::read(&chemin)
                .map_err(|e| format!("Fichier illisible : {e}"))
                .and_then(|octets| {
                    let releve = lire_releve(
                        &octets,
                        &format,
                        Montant::new(ouverture),
                        Montant::new(cloture),
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(Lu {
                        signature,
                        nom,
                        octets,
                        releve,
                    })
                }))
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.tour) != tour {
                return;
            }
            match r.and_then(|r| r) {
                Ok(lu) => montrer_apercu(f, lu),
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

fn montrer_apercu(f: &FenetrePrincipale, lu: Lu) {
    let lignes: Vec<LigneSuivi> = lu
        .releve
        .lignes
        .iter()
        .take(APERCU)
        .map(|l| ligne_montant(l.date, &l.reference, &l.libelle, l.montant))
        .collect();
    let a = api(f);
    let total = lu.releve.lignes.len();
    let suite = if total > APERCU {
        format!(" Les {APERCU} premières sont montrées.")
    } else {
        String::new()
    };
    let pluriel = if total > 1 { "s" } else { "" };
    a.set_resume_apercu(
        format!(
            "{} : {total} ligne{pluriel}, de {} à {} {}.{suite}",
            lu.nom,
            ecrire_montant(lu.releve.ouverture.unites()),
            ecrire_montant(lu.releve.cloture.unites()),
            a.get_monnaie()
        )
        .into(),
    );
    a.set_apercu(ModelRc::new(VecModel::from(lignes)));
    etat(|e| e.lu = Some(lu));
    dire(f, "", false);
}

fn importer(f: &FenetrePrincipale) {
    let Some(lu) = etat(|e| e.lu.take()) else {
        return;
    };
    // L'état montré ensuite couvre tout le relevé.
    if let Some(fin) = lu.releve.lignes.iter().map(|l| l.date).max()
        && arrete(f).is_none_or(|d| d < fin)
    {
        api(f).set_arrete(ecrire_date(fin).into());
    }
    api(f).set_apercu(ModelRc::default());
    api(f).set_resume_apercu("".into());
    api(f).set_vue(0);
    ecrire(
        f,
        "Relevé importé.",
        move |d, u, c| d.importer_releve(u, c, &lu.nom, &lu.octets, &lu.releve),
        |e, id| e.dernier_releve = Some(id),
    );
}

fn ouvrir(f: &FenetrePrincipale) {
    dire(f, "", false);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        |d, u| referentiel(d, u, &["5"]),
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(lu) => {
                    let a = api(f);
                    a.set_peut_saisir(lu.peut_saisir);
                    a.set_monnaie(lu.monnaie.into());
                    etat(|e| e.comptes = lu.comptes.0);
                    actualiser(f);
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
            Some(etiquette(&c))
        });
        let Some(texte) = choisi else { return };
        api(&f).set_compte(texte.into());
        api(&f).set_compte_choisi(true);
        oublier_compte(&f);
        actualiser(&f);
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
    quand!(on_actualiser, |f| { actualiser(&f) });
    quand!(on_basculer, |f, rang| {
        let change = etat(|e| {
            let i = usize::try_from(rang).ok()?;
            let x = e
                .elements
                .get(i)?
                .as_ref()
                .filter(|x| x.pointage.is_none())?;
            let choisie = !e.choisis.remove(&x.id);
            if choisie {
                e.choisis.insert(x.id);
            }
            Some((i, ligne_ui(x, choisie)))
        });
        if let Some((i, ligne)) = change {
            api(&f).get_lignes().set_row_data(i, ligne);
            montrer_selection(&f);
            dire(&f, "", false);
        }
    });
    quand!(on_decocher, |f| {
        etat(|e| e.choisis.clear());
        let modele = api(&f).get_lignes();
        for i in 0..modele.row_count() {
            if let Some(mut l) = modele.row_data(i)
                && l.choisie
            {
                l.choisie = false;
                modele.set_row_data(i, l);
            }
        }
        montrer_selection(&f);
    });
    quand!(on_pointer, |f| {
        let ids: Vec<IdElement> = etat(|e| e.choisis.iter().copied().collect());
        ecrire(
            &f,
            "Pointage enregistré.",
            move |d, u, c| d.pointer(u, c, &ids),
            |e, id| e.dernier_pointage = Some(id),
        );
    });
    quand!(on_depointer, |f, rang| {
        let pointage = etat(|e| {
            e.elements
                .get(usize::try_from(rang).ok()?)?
                .as_ref()?
                .pointage
        });
        let Some(pointage) = pointage else { return };
        ecrire(
            &f,
            "Pointage défait.",
            move |d, u, _| d.depointer(u, pointage),
            move |e, ()| {
                e.dernier_pointage.take_if(|p| *p == pointage);
            },
        );
    });
    quand!(on_annuler_pointage, |f| {
        let Some(pointage) = etat(|e| e.dernier_pointage) else {
            return;
        };
        ecrire(
            &f,
            "Pointage défait.",
            move |d, u, _| d.depointer(u, pointage),
            |e, ()| e.dernier_pointage = None,
        );
    });
    quand!(on_retirer_releve, |f| {
        let Some(releve) = etat(|e| e.dernier_releve) else {
            return;
        };
        ecrire(
            &f,
            "Relevé retiré.",
            move |d, u, _| d.annuler_releve(u, releve),
            |e, ()| e.dernier_releve = None,
        );
    });
    quand!(on_lire_apercu, |f| { lire_apercu(&f) });
    let faible = f.as_weak();
    a.on_apercu_a_jour(move || {
        let Some(f) = faible.upgrade() else {
            return false;
        };
        let actuelle = signature(&f);
        let a_jour = etat(|e| e.lu.as_ref().is_some_and(|l| l.signature == actuelle));
        if !a_jour {
            dire(&f, "Les réglages ont changé : refaites l'aperçu.", true);
        }
        a_jour
    });
    quand!(on_importer, |f| { importer(&f) });
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn un_solde_admet_zero_et_le_decouvert() {
        assert_eq!(solde("0"), Some(0));
        assert_eq!(solde("-5\u{a0}000"), Some(-5000));
        assert_eq!(solde("1 500 000,00"), Some(1_500_000));
        for faux in ["", "-", "1,5", "12.000", "abc"] {
            assert_eq!(solde(faux), None, "{faux}");
        }
    }
}
