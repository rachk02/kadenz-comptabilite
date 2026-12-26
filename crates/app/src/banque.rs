//! Rapprochement bancaire : import du relevé CSV ou Excel avec aperçu, pointage
//! et état.
//! Base et fichier passent par le fil de travail ; un résultat périmé est jeté.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use chrono::NaiveDate;
use compta_domaine::rapprochement::{Element, EtatRapprochement, IdElement, Releve, pointable};
use compta_domaine::{Montant, NumeroCompte};
use compta_import::{Analyse, Choix, ColonnesMontant, Doute, FormatReleve, analyser};
use compta_stockage::{Dossier, Resultat, Utilisateur};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::lettrage::{colonnes, referentiel, textes, travailler};
use crate::saisie::{chercher, date, ecrire_date, ecrire_montant, etiquette};
use crate::session::Ordre;
use crate::{BanqueApi, DouteUi, FenetrePrincipale, LigneSuivi};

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

/// Le fichier choisi, gardé tel quel : ce sont ces octets qui sont importés.
struct Fichier {
    nom: String,
    octets: Arc<Vec<u8>>,
    /// Le réglage retenu du compte, et les réponses de l'utilisateur.
    choix: Choix,
    /// Le relevé admis et le format qui l'a lu.
    admis: Option<(Releve, FormatReleve)>,
    doutes: Vec<Doute>,
    en_tete: Vec<String>,
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    comptes: Vec<(String, String)>,
    /// Numéros des comptes en sommeil.
    dormants: Vec<String>,
    proposes: Vec<usize>,
    compte: String,
    /// Les suspens montrés ; `None` sur un intertitre.
    elements: Vec<Option<Element>>,
    choisis: BTreeSet<IdElement>,
    fichier: Option<Fichier>,
    /// Rang de la dernière lecture du fichier : les précédentes sont jetées.
    lecture: u64,
    dernier_pointage: Option<i64>,
    voir_pointees: bool,
    /// Le relevé qui peut se retirer, lu dans le dossier avec l'état.
    dernier_releve: Option<i64>,
    /// Change quand l'état affiché est à relire.
    tour: u64,
    /// Change avec le dossier.
    dossier: u64,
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

/// L'avertissement de l'import : le compte suivi est-il en sommeil ?
fn montrer_sommeil(f: &FenetrePrincipale) {
    let dort = etat(|e| e.dormants.contains(&e.compte));
    api(f).set_compte_en_sommeil(dort);
}

fn reveiller(f: &FenetrePrincipale) {
    let Some(compte) = compte_choisi() else {
        return;
    };
    let a = api(f);
    if a.get_occupe() {
        return;
    }
    a.set_occupe(true);
    let dossier = etat(|e| e.dossier);
    travailler(
        envoi(),
        move |d, u| {
            d.fermer_compte(u, &compte, false)?;
            referentiel(d, u, &["5"], true)
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.dossier) != dossier {
                return;
            }
            match r {
                Ok(lu) => {
                    etat(|e| (e.comptes, e.dormants) = (lu.comptes.0, lu.dormants));
                    montrer_sommeil(f);
                    // Le champ perd la mention « en sommeil ».
                    let texte = etat(|e| {
                        e.comptes
                            .iter()
                            .find(|c| c.0 == e.compte)
                            .map(etiquette)
                            .unwrap_or_default()
                    });
                    api(f).set_compte(texte.into());
                    dire(f, "Compte réveillé.", false);
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Ce qui dépend du compte suivi.
fn oublier_compte(f: &FenetrePrincipale) {
    etat(|e| {
        e.tour = e.tour.wrapping_add(1);
        e.elements.clear();
        e.choisis.clear();
        e.fichier = None;
        e.lecture = e.lecture.wrapping_add(1);
        e.dernier_pointage = None;
        e.dernier_releve = None;
        e.voir_pointees = false;
    });
    let a = api(f);
    a.set_lu(false);
    a.set_sans_etat("".into());
    a.set_lignes(ModelRc::default());
    a.set_curseur(0);
    effacer_fichier(f);
    montrer_sommeil(f);
    a.set_pointage_a_annuler(false);
    a.set_releve_a_retirer(false);
    a.set_pointages_a_voir(false);
    a.set_voir_pointees(false);
    montrer_selection(f);
}

/// Rien du dossier précédent ne reste.
pub(crate) fn vider(f: &FenetrePrincipale) {
    etat(|e| {
        *e = Etat {
            envoi: e.envoi.take(),
            tour: e.tour,
            lecture: e.lecture,
            dossier: e.dossier.wrapping_add(1),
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
        marque: if pointe { "Incomplet" } else { "" }.into(),
        choisie,
        cochable: !pointe,
        defaisable: pointe,
        ..ligne_montant(e.date, &e.reference, &e.libelle, e.montant)
    }
}

/// Les lignes montrées, et pour chacune son élément (aucun pour un intertitre).
type Montrees = (Vec<Option<Element>>, Vec<LigneSuivi>);

/// Les lignes déjà pointées, groupées par pointage, chacune à défaire.
fn lignes_pointees(pointages: Vec<(NaiveDate, Vec<Element>)>) -> Montrees {
    let (mut elements, mut montrees) = Montrees::default();
    for (jour, lignes) in pointages {
        elements.push(None);
        montrees.push(intertitre(&format!("Pointage du {}", ecrire_date(jour))));
        for e in lignes {
            montrees.push(LigneSuivi {
                marque: "".into(),
                ..ligne_ui(&e, false)
            });
            elements.push(Some(e));
        }
    }
    (elements, montrees)
}

fn lignes_en_suspens(livres: Vec<Element>, banque: Vec<Element>) -> Montrees {
    let (mut elements, mut montrees) = Montrees::default();
    for (titre, suspens) in [
        ("Dans les livres, pas encore au relevé", livres),
        ("Au relevé, pas encore dans les livres", banque),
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
    (elements, montrees)
}

type Rapproche = Result<EtatRapprochement, String>;

/// L'état, et à côté le relevé retirable : il reste quand aucun relevé ne
/// couvre la date d'arrêté.
struct Lu {
    retirable: Option<i64>,
    rapproche: Rapproche,
    a_voir: bool,
    /// Lues seulement pour être montrées.
    pointees: Option<Vec<(NaiveDate, Vec<Element>)>>,
    /// Les pointages qui touchent un exercice clos.
    clos: Clos,
}

type Clos = BTreeMap<i64, BTreeSet<String>>;

/// La confirmation d'un dépointage ; elle nomme les exercices clos touchés.
fn question(geste: &str, clos: Option<&BTreeSet<String>>) -> String {
    let codes: Vec<&str> = clos.into_iter().flatten().map(String::as_str).collect();
    let touche = match codes[..] {
        [] => String::new(),
        [un] => format!("Il touche l'exercice {un}, clos. "),
        _ => format!("Il touche les exercices clos {}. ", codes.join(" et ")),
    };
    format!("{geste} {touche}Ses lignes redeviennent en suspens.")
}

fn lire_etat(
    d: &mut Dossier,
    u: &Utilisateur,
    c: &NumeroCompte,
    arrete: NaiveDate,
    voir: bool,
) -> Resultat<Lu> {
    let retirable = d.releve_retirable(u, c)?;
    let rapproche = d
        .etat_rapprochement(u, c, arrete)
        .map_err(|e| e.to_string());
    let a_voir = d.a_des_pointages(u, c)?;
    let pointees = (voir && a_voir).then(|| d.pointages(u, c)).transpose()?;
    let clos = if a_voir {
        d.pointages_en_exercice_clos(u, c)?
    } else {
        Clos::new()
    };
    Ok(Lu {
        retirable,
        rapproche,
        a_voir,
        pointees,
        clos,
    })
}

fn recevoir_etat(f: &FenetrePrincipale, lu: Lu) {
    let Lu {
        retirable,
        rapproche,
        a_voir,
        pointees,
        clos,
    } = lu;
    let a = api(f);
    a.set_lu(true);
    etat(|e| e.dernier_releve = retirable);
    a.set_releve_a_retirer(retirable.is_some());
    let dernier = etat(|e| e.dernier_pointage);
    a.set_pointage_a_annuler(dernier.is_some());
    a.set_question_dernier(
        question(
            "Annuler le dernier pointage ?",
            dernier.and_then(|p| clos.get(&p)),
        )
        .into(),
    );
    let r = match rapproche {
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
    a.set_pointages_a_voir(a_voir);
    // Le dernier pointage défait, la liste revient aux lignes en suspens.
    etat(|e| e.voir_pointees &= a_voir);
    a.set_voir_pointees(pointees.is_some());
    let (elements, mut montrees) = match pointees {
        Some(pointees) => lignes_pointees(pointees),
        None => lignes_en_suspens(r.livres_en_suspens, r.banque_en_suspens),
    };
    a.set_questions(textes(
        elements
            .iter()
            .map(|x| {
                x.as_ref()
                    .and_then(|x| x.pointage)
                    .map_or_else(String::new, |p| {
                        question("Défaire ce pointage ?", clos.get(&p))
                    })
            })
            .collect::<Vec<_>>(),
    ));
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
    let voir = etat(|e| e.voir_pointees);
    let tour = etat(|e| {
        e.tour = e.tour.wrapping_add(1);
        e.tour
    });
    travailler(
        envoi(),
        move |d, u| lire_etat(d, u, &compte, arrete, voir),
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
    // Le résultat d'une écriture se dit toujours, même si l'écran a relu entre-temps.
    let (tour, dossier, octets) = etat(|e| {
        (
            e.tour,
            e.dossier,
            e.fichier.as_ref().map(|x| x.octets.clone()),
        )
    });
    let suivi = compte.clone();
    let voir = etat(|e| e.voir_pointees);
    travailler(
        envoi(),
        move |d, u| {
            let rendu = geste(d, u, &compte)?;
            Ok((rendu, lire_etat(d, u, &compte, arrete, voir)?))
        },
        move |f, r| {
            api(f).set_occupe(false);
            if etat(|e| e.dossier) != dossier {
                return;
            }
            // Un autre compte est affiché : son fichier et son état ne bougent pas.
            if compte_choisi() != Some(suivi) {
                return match r {
                    Ok(_) => dire(f, reussite, false),
                    Err(e) => dire(f, &e, true),
                };
            }
            match r {
                Ok((rendu, lu)) => {
                    let (perime, meme_fichier) = etat(|e| {
                        e.choisis.clear();
                        apres(e, rendu);
                        let meme = e
                            .fichier
                            .as_ref()
                            .zip(octets.as_ref())
                            .is_some_and(|(x, o)| Arc::ptr_eq(&x.octets, o));
                        (e.tour != tour, meme)
                    });
                    if reussite == "Relevé importé." && meme_fichier {
                        etat(|e| {
                            e.fichier = None;
                            e.lecture = e.lecture.wrapping_add(1);
                        });
                        effacer_fichier(f);
                        api(f).set_vue(0);
                    }
                    if perime {
                        actualiser(f);
                    } else {
                        recevoir_etat(f, lu);
                    }
                    dire(f, reussite, false);
                }
                Err(e) => {
                    // Refusé : le fichier reste, avec son bouton.
                    api(f).set_importable(etat(|e| {
                        e.fichier.as_ref().is_some_and(|x| x.admis.is_some())
                    }));
                    dire(f, &e, true);
                }
            }
        },
    );
}

fn effacer_fichier(f: &FenetrePrincipale) {
    let a = api(f);
    a.set_fichier("".into());
    a.set_apercu(ModelRc::default());
    a.set_resume_apercu("".into());
    a.set_compris("".into());
    a.set_doutes(ModelRc::default());
    a.set_importable(false);
    a.set_raison("".into());
    a.set_ajuster(false);
    a.set_ouverture("".into());
    a.set_cloture("".into());
}

/// Les champs d'un choix, pour les retenir par compte de banque.
fn en_json(format: &FormatReleve) -> serde_json::Value {
    let c = *Choix::de(format).retenu.unwrap_or_default();
    serde_json::json!({
        "separateur": c.separateur, "format_date": c.format_date, "date": c.date,
        "libelle": c.libelle, "reference": c.reference, "debit_credit": c.debit_credit,
        "montant": c.montant, "debit": c.debit, "credit": c.credit, "inverse": c.inverse,
    })
}

fn de_json(v: &serde_json::Value) -> Choix {
    let texte = |c: &str| v[c].as_str().map(String::from);
    let retenu = Choix {
        separateur: v["separateur"].as_u64().and_then(|n| u8::try_from(n).ok()),
        format_date: texte("format_date"),
        date: texte("date"),
        libelle: texte("libelle"),
        reference: texte("reference"),
        debit_credit: v["debit_credit"].as_bool(),
        montant: texte("montant"),
        debit: texte("debit"),
        credit: texte("credit"),
        inverse: v["inverse"].as_bool(),
        retenu: None,
    };
    Choix {
        retenu: Some(Box::new(retenu)),
        ..Choix::default()
    }
}

/// Sous le pilote d'essai, le fichier vient de `COMPTA_ESSAI_FICHIER`.
fn choisir_fichier(f: &FenetrePrincipale) -> Option<PathBuf> {
    if std::env::var_os("COMPTA_ESSAI_PILOTE").is_some() {
        return std::env::var_os("COMPTA_ESSAI_FICHIER").map(PathBuf::from);
    }
    rfd::FileDialog::new()
        .set_parent(&f.window().window_handle())
        .set_title("Choisir le relevé")
        .add_filter("Relevé CSV ou Excel", &["csv", "txt", "xlsx", "xls"])
        .pick_file()
}

fn parcourir(f: &FenetrePrincipale) {
    let Some(compte) = compte_choisi() else {
        return;
    };
    let Some(chemin) = choisir_fichier(f) else {
        return;
    };
    etat(|e| {
        e.fichier = None;
        e.lecture = e.lecture.wrapping_add(1);
    });
    effacer_fichier(f);
    dire(f, "Lecture du fichier...", false);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        move |d, _| {
            // Ce que le réglage retenu vaut pour ce fichier, l'analyse le dit.
            let retenu = d.lecture_releve(&compte)?.map(|v| de_json(&v));
            let nom = chemin
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            Ok(std::fs::read(&chemin)
                .map_err(|e| format!("Fichier illisible : {e}"))
                .map(|octets| (nom, octets, retenu)))
        },
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            match r.and_then(|r| r) {
                Ok((nom, octets, retenu)) => {
                    api(f).set_fichier(nom.as_str().into());
                    etat(|e| {
                        e.fichier = Some(Fichier {
                            nom,
                            octets: Arc::new(octets),
                            choix: retenu.unwrap_or_default(),
                            admis: None,
                            doutes: Vec::new(),
                            en_tete: Vec::new(),
                        });
                    });
                    relire(f);
                }
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

/// Relit le fichier avec ce qui est fixé et les soldes tapés.
fn relire(f: &FenetrePrincipale) {
    let a = api(f);
    let lu = etat(|e| {
        let fichier = e.fichier.as_mut()?;
        fichier.admis = None;
        e.lecture = e.lecture.wrapping_add(1);
        Some((fichier.octets.clone(), fichier.choix.clone(), e.lecture))
    });
    let Some((octets, choix, lecture)) = lu else {
        return;
    };
    a.set_importable(false);
    let soldes = solde(&a.get_ouverture())
        .zip(solde(&a.get_cloture()))
        .map(|(o, c)| (Montant::new(o), Montant::new(c)));
    travailler(
        envoi(),
        move |_, _| Ok(analyser(&octets, &choix, soldes).map_err(|e| e.to_string())),
        move |f, r| {
            if etat(|e| e.lecture) != lecture {
                return;
            }
            match r.and_then(|r| r) {
                Ok(analyse) => montrer_apercu(f, analyse),
                Err(e) => dire(f, &e, true),
            }
        },
    );
}

fn rang(en_tete: &[String], nom: &str) -> i32 {
    en_tete
        .iter()
        .position(|c| c == nom)
        .map_or(-1, |i| i as i32)
}

fn montrer_apercu(f: &FenetrePrincipale, lu: Analyse) {
    let a = api(f);
    let format = &lu.format;
    let lignes: Vec<LigneSuivi> = lu
        .lignes
        .iter()
        .take(APERCU)
        .map(|l| ligne_montant(l.date, &l.reference, &l.libelle, l.montant))
        .collect();
    let total = lu.lignes.len();
    let suite = if total > APERCU {
        format!(" Les {APERCU} premières sont montrées.")
    } else {
        String::new()
    };
    let pluriel = if total > 1 { "s" } else { "" };
    a.set_resume_apercu(if total == 0 {
        "".into()
    } else {
        format!("{total} ligne{pluriel} lue{pluriel}.{suite}").into()
    });

    let source = if lu.classeur {
        "Classeur Excel, première feuille".to_string()
    } else {
        let s = match format.separateur {
            b';' => "point-virgule",
            b',' => "virgule",
            _ => "tabulation",
        };
        format!("Séparateur {s}")
    };
    let (montants, mode, colonne_montant, debit, credit, inverse) = match &format.montant {
        ColonnesMontant::Signe { colonne, inverse } => {
            let sens = if *inverse {
                "une sortie"
            } else {
                "une entrée"
            };
            (
                format!("montant « {colonne} », positif : {sens}"),
                0,
                colonne.as_str(),
                "",
                "",
                *inverse,
            )
        }
        ColonnesMontant::DebitCredit { debit, credit } => (
            format!("« {debit} » : sorties, « {credit} » : entrées"),
            1,
            "",
            debit.as_str(),
            credit.as_str(),
            false,
        ),
    };
    a.set_compris(
        format!(
            "{}{source} ; dates {} ; date « {} » ; libellé « {} » ; {montants}.",
            if lu.retenu {
                "Réglages retenus pour ce compte. "
            } else if lu.ecarte {
                "Les colonnes diffèrent du réglage retenu : il n'est pas repris. "
            } else {
                ""
            },
            lu.nom_date(),
            format.date,
            format.libelle,
        )
        .into(),
    );

    a.set_classeur(lu.classeur);
    // Un modèle remplacé sans raison ramènerait une colonne inconnue à la première.
    if a.get_entetes()
        .iter()
        .map(|s| s.to_string())
        .ne(lu.en_tete.iter().cloned())
    {
        a.set_entetes(textes(lu.en_tete.iter().cloned()));
        a.set_entetes_reference(textes(
            std::iter::once("Aucune".to_string()).chain(lu.en_tete.iter().cloned()),
        ));
    }
    a.set_separateur(match format.separateur {
        b';' => 0,
        b',' => 1,
        _ => 2,
    });
    a.set_format_date(
        Analyse::formats_de_date()
            .iter()
            .position(|(x, _)| *x == format.format_date)
            .map_or(0, |i| i as i32),
    );
    a.set_colonne_date(rang(&lu.en_tete, &format.date));
    a.set_colonne_libelle(rang(&lu.en_tete, &format.libelle));
    a.set_colonne_reference(
        format
            .reference
            .as_deref()
            .map_or(0, |r| rang(&lu.en_tete, r) + 1),
    );
    a.set_mode_montant(mode);
    a.set_colonne_montant(rang(&lu.en_tete, colonne_montant));
    a.set_colonne_debit(rang(&lu.en_tete, debit));
    a.set_colonne_credit(rang(&lu.en_tete, credit));
    a.set_inverse(inverse);

    a.set_doutes(ModelRc::new(VecModel::from(
        lu.doutes
            .iter()
            .map(|d| DouteUi {
                question: d.question.as_str().into(),
                reponses: textes(d.reponses.iter().map(|r| r.0.clone())),
            })
            .collect::<Vec<_>>(),
    )));
    // Une colonne introuvable se choisit dans les réglages.
    if lu.refus.is_some() {
        a.set_ajuster(true);
    }
    let releve = lu.releve();
    a.set_importable(releve.is_ok());
    a.set_raison(match &releve {
        Ok(_) => "".into(),
        Err(e) => e.to_string().into(),
    });
    // Des soldes qui ne concordent pas encore ne rougissent pas pendant la frappe.
    a.set_raison_erreur(lu.refus.is_some());
    a.set_apercu(ModelRc::new(VecModel::from(lignes)));
    etat(|e| {
        if let Some(fichier) = e.fichier.as_mut() {
            fichier.admis = releve.ok().map(|r| (r, lu.format.clone()));
            fichier.doutes = lu.doutes;
            fichier.en_tete = lu.en_tete;
        }
    });
    dire(f, "", false);
}

/// Fixe un réglage tapé ou choisi, puis relit.
fn fixer(f: &FenetrePrincipale, choix: impl FnOnce(&[String]) -> Choix) {
    let change = etat(|e| {
        let fichier = e.fichier.as_mut()?;
        let choix = choix(&fichier.en_tete);
        fichier.choix.completer(&choix);
        Some(())
    });
    if change.is_some() {
        relire(f);
    }
}

/// Un réglage de la partie « Ajuster la lecture » : son rang et la valeur choisie.
fn regler(f: &FenetrePrincipale, quoi: i32, valeur: i32) {
    fixer(f, |en_tete| {
        let colonne = |decalage: i32| {
            usize::try_from(valeur - decalage)
                .ok()
                .and_then(|i| en_tete.get(i))
                .cloned()
        };
        let mut c = Choix::default();
        match quoi {
            0 => c.separateur = b";,\t".get(valeur.max(0) as usize).copied(),
            1 => {
                c.format_date = Analyse::formats_de_date()
                    .get(valeur.max(0) as usize)
                    .map(|f| f.0.into());
            }
            2 => c.date = colonne(0),
            3 => c.libelle = colonne(0),
            4 => c.reference = Some(colonne(1).unwrap_or_default()),
            5 => c.debit_credit = Some(valeur == 1),
            6 => c.montant = colonne(0),
            7 => c.debit = colonne(0),
            8 => c.credit = colonne(0),
            _ => c.inverse = Some(valeur == 1),
        }
        c
    });
}

fn importer(f: &FenetrePrincipale) {
    let pret = etat(|e| {
        let fichier = e.fichier.as_ref()?;
        let (releve, format) = fichier.admis.clone()?;
        Some((
            fichier.nom.clone(),
            fichier.octets.clone(),
            releve,
            en_json(&format),
        ))
    });
    let Some((nom, octets, releve, lecture)) = pret else {
        return;
    };
    // L'état montré ensuite couvre tout le relevé.
    if let Some(fin) = releve.lignes.iter().map(|l| l.date).max()
        && arrete(f).is_none_or(|d| d < fin)
    {
        api(f).set_arrete(ecrire_date(fin).into());
    }
    api(f).set_importable(false);
    ecrire(
        f,
        "Relevé importé.",
        move |d, u, c| {
            let id = d.importer_releve(u, c, &nom, &octets, &releve)?;
            // Le relevé est écrit : un réglage non retenu ne le défait pas.
            let _ = d.regler_lecture_releve(u, c, &lecture);
            Ok(id)
        },
        |_, _| {},
    );
}

fn ouvrir(f: &FenetrePrincipale) {
    dire(f, "", false);
    let tour = etat(|e| e.tour);
    travailler(
        envoi(),
        |d, u| referentiel(d, u, &["5"], true),
        move |f, r| {
            if etat(|e| e.tour) != tour {
                return;
            }
            match r {
                Ok(lu) => {
                    let a = api(f);
                    a.set_peut_saisir(lu.peut_saisir);
                    a.set_monnaie(lu.monnaie.into());
                    a.set_peut_reveiller(lu.peut_parametrer);
                    etat(|e| (e.comptes, e.dormants) = (lu.comptes.0, lu.dormants));
                    montrer_sommeil(f);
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
    quand!(on_reveiller, |f| { reveiller(&f) });
    quand!(on_basculer_pointees, |f| {
        etat(|e| {
            e.voir_pointees = !e.voir_pointees;
            e.choisis.clear();
        });
        api(&f).set_curseur(0);
        actualiser(&f);
    });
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
            |_, ()| {},
        );
    });
    quand!(on_parcourir, |f| { parcourir(&f) });
    quand!(on_relire, |f| { relire(&f) });
    quand!(on_regler, |f, quoi, valeur| { regler(&f, quoi, valeur) });
    quand!(on_repondre, |f, doute, reponse| {
        let choix = etat(|e| {
            let d = e
                .fichier
                .as_ref()?
                .doutes
                .get(usize::try_from(doute).ok()?)?;
            Some(d.reponses.get(usize::try_from(reponse).ok()?)?.1.clone())
        });
        if let Some(choix) = choix {
            fixer(&f, |_| choix);
        }
    });
    quand!(on_importer, |f| { importer(&f) });
}

#[cfg(test)]
mod essais {
    use compta_stockage::{Depot, demonstration};

    use super::*;

    #[test]
    fn un_reglage_retenu_se_relit_a_l_identique() {
        for montant in [
            ColonnesMontant::Signe {
                colonne: "Montant".into(),
                inverse: true,
            },
            ColonnesMontant::DebitCredit {
                debit: "Débit".into(),
                credit: "Crédit".into(),
            },
        ] {
            let format = FormatReleve {
                separateur: b';',
                format_date: "%m/%d/%Y".into(),
                date: "Date opération".into(),
                libelle: "Libellé".into(),
                reference: None,
                montant,
            };
            assert_eq!(de_json(&en_json(&format)), Choix::de(&format));
        }
    }

    #[test]
    fn une_ligne_pointee_se_montre_avec_sa_date_et_se_defait() {
        let jour = |j| NaiveDate::from_ymd_opt(2027, 3, j).unwrap();
        let ligne = Element {
            id: IdElement::Banque {
                releve: 1,
                ordre: 1,
            },
            date: jour(6),
            libelle: "Virement reçu (fictif)".into(),
            reference: "n° 1".into(),
            montant: Montant::new(1_000),
            pointage: Some(7),
        };
        let (elements, montrees) = lignes_pointees(vec![(jour(9), vec![ligne])]);
        assert_eq!(montrees[0].titre, "Pointage du 09/03/2027");
        assert_eq!(montrees[1].date, "06/03/2027");
        assert_eq!(montrees[1].marque, "");
        assert!(montrees[1].defaisable && !montrees[1].cochable);
        // « Dépointer » retrouve le pointage par le rang de la ligne.
        assert_eq!(elements[1].as_ref().and_then(|e| e.pointage), Some(7));
    }

    #[test]
    fn la_confirmation_nomme_l_exercice_clos() {
        let clos = |codes: &[&str]| codes.iter().map(|c| c.to_string()).collect();
        assert_eq!(
            question("Défaire ce pointage ?", None),
            "Défaire ce pointage ? Ses lignes redeviennent en suspens."
        );
        assert_eq!(
            question("Défaire ce pointage ?", Some(&clos(&["2027"]))),
            "Défaire ce pointage ? Il touche l'exercice 2027, clos. \
             Ses lignes redeviennent en suspens."
        );
        assert!(question("?", Some(&clos(&["2026", "2027"]))).contains("2026 et 2027"));
    }

    #[test]
    fn un_solde_admet_zero_et_le_decouvert() {
        assert_eq!(solde("0"), Some(0));
        assert_eq!(solde("-5\u{a0}000"), Some(-5000));
        assert_eq!(solde("1 500 000,00"), Some(1_500_000));
        for faux in ["", "-", "1,5", "12.000", "abc"] {
            assert_eq!(solde(faux), None, "{faux}");
        }
    }

    #[test]
    fn un_compte_en_sommeil_recoit_son_releve_puis_se_reveille() {
        let base =
            std::env::temp_dir().join(format!("compta essai é banque {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let depot = Depot::new(&base);
        let nouveau = demonstration::nouveau_dossier("demonstration", "Essai-banque-2027").unwrap();
        let mut d = depot.creer(&nouveau).unwrap();
        let u = d.connecter("demonstration", "Essai-banque-2027").unwrap();
        let compte = d
            .comptes(&u)
            .unwrap()
            .into_iter()
            .find(|c| c.detail && c.numero.as_str().starts_with("521"))
            .unwrap()
            .numero;
        d.fermer_compte(&u, &compte, true).unwrap();
        let lu = referentiel(&mut d, &u, &["5"], true).unwrap();
        assert!(lu.peut_parametrer && lu.dormants.iter().any(|n| n == compte.as_str()));
        let releve = Releve {
            ouverture: Montant::new(0),
            cloture: Montant::new(1_000),
            lignes: vec![compta_domaine::rapprochement::LigneReleve {
                date: nouveau.debut,
                libelle: "Virement reçu (fictif)".into(),
                reference: String::new(),
                montant: Montant::new(1_000),
            }],
        };
        d.importer_releve(&u, &compte, "relevé.csv", b"r", &releve)
            .unwrap();
        d.fermer_compte(&u, &compte, false).unwrap();
        let lu = referentiel(&mut d, &u, &["5"], true).unwrap();
        assert!(!lu.dormants.iter().any(|n| n == compte.as_str()));
        drop(d);
        let _ = std::fs::remove_dir_all(&base);
    }
}
