//! Saisie d'une écriture, brouillard et journaux. L'état de la pièce en cours est
//! gardé ici, sur le fil de l'interface ; toute lecture et écriture de la base
//! passe par le fil de travail (session.rs).

mod modeles;
mod pieces;

pub(crate) use pieces::{ouvrir_validee, purger_copies};

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use chrono::NaiveDate;
use compta_domaine::{
    Brouillard, Calendrier, CodeJournal, Ligne, Montant, NumeroCompte, RefEcriture, Sens,
};
use compta_stockage::{
    Dossier, Droit, JOURNAL_A_NOUVEAUX, Modele, PieceJointe, PlanCorrection, Resultat, Suivi,
    Utilisateur,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};

use crate::session::{Ordre, Retour, Travail};
use crate::{FenetrePrincipale, LigneBrouillard, LigneJournal, LigneSaisie, Page, SaisieApi};

/// Origine proposée d'une écriture tapée ici (article 17), modifiable.
const ORIGINE: &str = "Saisie manuelle";
const PROPOSITIONS: usize = 50;
/// Brouillards lus à la fois.
const TRANCHE: usize = 200;
/// Espace insécable entre les milliers.
const MILLIERS: char = '\u{a0}';

const JOURNAL: i32 = 0;
const DATE: i32 = 1;
const REFERENCE: i32 = 2;
const COMPTE: i32 = 5;
const DEBIT: i32 = 6;
const CREDIT: i32 = 7;

/// Montant tapé : des chiffres, des espaces entre les milliers et, au plus, des
/// décimales nulles (le franc CFA n'en a pas). `None` si le champ est vide.
fn montant(texte: &str) -> Result<Option<i64>, &'static str> {
    const ILLISIBLE: &str = "Le montant s'écrit en chiffres, par exemple 150 000.";
    let net: String = texte.chars().filter(|c| !c.is_whitespace()).collect();
    if net.is_empty() {
        return Ok(None);
    }
    let entier = match net.split_once(',') {
        None => net.as_str(),
        Some((entier, "0" | "00")) => entier,
        Some(_) => {
            return Err(
                "Le franc CFA n'a pas de décimales : seuls ,0 ou ,00 sont acceptés. \
                        Séparez les milliers par une espace.",
            );
        }
    };
    if entier.is_empty() || !entier.chars().all(|c| c.is_ascii_digit()) {
        return Err(ILLISIBLE);
    }
    match entier.parse::<i64>() {
        Ok(0) => Err("Le montant ne peut pas être nul."),
        Ok(n) => Ok(Some(n)),
        Err(_) => Err("Ce montant est trop grand."),
    }
}

pub(crate) fn ecrire_montant(n: i64) -> String {
    let chiffres = n.unsigned_abs().to_string();
    let mut texte = String::from(if n < 0 { "-" } else { "" });
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            texte.push(MILLIERS);
        }
        texte.push(c);
    }
    texte
}

/// `JJ/MM/AAAA` ou `JJMMAAAA`.
pub(crate) fn date(texte: &str) -> Option<NaiveDate> {
    let t = texte.trim();
    if t.len() == 8 && t.chars().all(|c| c.is_ascii_digit()) {
        return NaiveDate::parse_from_str(t, "%d%m%Y").ok();
    }
    if t.rsplit('/').next()?.len() != 4 {
        return None;
    }
    NaiveDate::parse_from_str(t, "%d/%m/%Y").ok()
}

pub(crate) fn ecrire_date(d: NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}

/// Minuscules sans accents, pour chercher.
pub(crate) fn pli(texte: &str) -> String {
    let mut net = String::with_capacity(texte.len());
    for c in texte.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' => net.push('a'),
            'é' | 'è' | 'ê' | 'ë' => net.push('e'),
            'î' | 'ï' => net.push('i'),
            'ô' | 'ö' => net.push('o'),
            'ù' | 'û' | 'ü' => net.push('u'),
            'ç' => net.push('c'),
            'œ' => net.push_str("oe"),
            '’' => net.push('\''),
            autre => net.push(autre),
        }
    }
    net
}

/// Rangs des couples (code, libellé) qui répondent au texte : début du code
/// d'abord, puis tous les mots dans le libellé.
pub(crate) fn chercher(liste: &[(String, String)], texte: &str) -> Vec<usize> {
    let texte = pli(texte.trim());
    let mots: Vec<&str> = texte.split_whitespace().collect();
    let mut trouves: Vec<usize> = (0..liste.len())
        .filter(|&i| pli(&liste[i].0).starts_with(&texte))
        .collect();
    if !texte.is_empty() {
        for (i, (code, libelle)) in liste.iter().enumerate() {
            let libelle = pli(libelle);
            if !pli(code).starts_with(&texte) && mots.iter().all(|m| libelle.contains(m)) {
                trouves.push(i);
            }
        }
    }
    trouves.truncate(PROPOSITIONS);
    trouves
}

pub(crate) fn etiquette((code, libelle): &(String, String)) -> String {
    format!("{code}  {libelle}")
}

#[derive(Clone)]
struct LignePiece {
    compte: String,
    debit: bool,
    montant: i64,
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    journaux: Vec<(String, String)>,
    /// Comptes de détail ouverts : les seuls qui reçoivent une écriture.
    comptes: Vec<(String, String)>,
    journaux_proposes: Vec<usize>,
    comptes_proposes: Vec<usize>,
    journal: String,
    compte: String,
    lignes: Vec<LignePiece>,
    /// Brouillard repris ; absent pour une écriture neuve.
    repris: Option<i64>,
    brouillons: Vec<(i64, Brouillard)>,
    total: usize,
    choisies: HashSet<i64>,
    /// Brouillards d'écriture exacte, et l'écriture que chacun doit remplacer.
    de_correction: HashMap<i64, RefEcriture>,
    refus: HashMap<i64, String>,
    arret: Arc<AtomicBool>,
    /// Une tranche est demandée.
    lecture: bool,
    /// Change à chaque pièce neuve : une lecture tardive ne l'écrase pas.
    tour: u64,
    /// Change quand on quitte le dossier.
    ouverture: u64,
    calendrier: Option<Calendrier>,
    /// Dernière date de valeur de chaque exercice du calendrier.
    dernieres: Vec<Option<NaiveDate>>,
    /// Date posée par l'application : reproposée tant qu'elle reste telle.
    proposee: String,
    /// Le brouillard ne montre que les refusées.
    filtre: bool,
    /// Ce qui est cherché au brouillard ; `total` compte les réponses.
    recherche: String,
    total_general: usize,
    /// Change à chaque relecture : une réponse dépassée est jetée.
    lecture_tour: u64,
    /// Pièce de la grille en cours de validation.
    en_lot: Option<i64>,
    modeles: Vec<Modele>,
    /// Pièces déjà jointes au brouillard repris, et fichiers choisis qui
    /// seront joints à l'enregistrement.
    jointes: Vec<PieceJointe>,
    a_joindre: Vec<PathBuf>,
    /// Fichiers qui n'ont pu être joints à un brouillard quitté : ils
    /// l'attendent.
    en_attente: HashMap<i64, Vec<PathBuf>>,
    /// Fichiers que la fermeture a déjà annoncés comme abandonnés.
    averti: Vec<PathBuf>,
    /// Modèle dont le nouveau nom est demandé.
    renomme: Option<i64>,
    /// Retour d'une correction : redit à chaque retour sur la page, jusqu'à la
    /// pièce suivante.
    annonce: Option<String>,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

/// L'état n'est emprunté que le temps de `f`, qui ne rappelle pas l'interface.
fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> SaisieApi<'_> {
    f.global::<SaisieApi>()
}

fn dire(f: &FenetrePrincipale, message: &str, erreur: bool) {
    api(f).set_message(message.into());
    api(f).set_erreur(erreur);
    api(f).set_message_onglet(api(f).get_onglet());
}

fn activer(f: &FenetrePrincipale, champ: i32) {
    let a = api(f);
    a.set_focus_cible(champ);
    a.set_focus_tour(a.get_focus_tour().wrapping_add(1));
}

fn textes(lignes: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        lignes
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// Envoie un travail au fil qui tient le dossier ; `suite` affiche sa réponse.
fn travailler<T: Send + 'static>(
    travail: impl FnOnce(&mut Dossier, &Utilisateur) -> Resultat<T> + Send + 'static,
    suite: impl FnOnce(&FenetrePrincipale, Result<T, String>) + Send + 'static,
) {
    let ordre = Ordre::Travail(emballer(travail, suite));
    etat(|e| {
        if let Some(envoi) = &e.envoi {
            // Fil arrêté : la fenêtre se ferme.
            let _ = envoi.send(ordre);
        }
    });
}

pub(crate) fn emballer<T: Send + 'static>(
    travail: impl FnOnce(&mut Dossier, &Utilisateur) -> Resultat<T> + Send + 'static,
    suite: impl FnOnce(&FenetrePrincipale, Result<T, String>) + Send + 'static,
) -> Travail {
    Box::new(move |ouvert| {
        let resultat = match ouvert {
            Some((d, u)) => travail(d, u).map_err(|e| e.to_string()),
            None => Err("Aucun dossier n'est ouvert.".into()),
        };
        Box::new(move |f: &FenetrePrincipale| suite(f, resultat)) as Retour
    })
}

// La pièce en cours.

fn totaux(lignes: &[LignePiece]) -> (i64, i64) {
    let somme = |debit| {
        lignes
            .iter()
            .filter(|l| l.debit == debit)
            .fold(0i64, |t, l| t.saturating_add(l.montant))
    };
    (somme(true), somme(false))
}

/// Ce qui manque : positif au crédit, négatif au débit. La ligne en cours de
/// reprise ne compte pas.
fn solde(e: &Etat, sauf: i32) -> i64 {
    let autres: Vec<LignePiece> = e
        .lignes
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as i32 != sauf)
        .map(|(_, l)| l.clone())
        .collect();
    let (d, c) = totaux(&autres);
    d - c
}

fn montrer_lignes(f: &FenetrePrincipale) {
    let (lignes, d, c, nombre) = etat(|e| {
        let lignes: Vec<LigneSaisie> = e
            .lignes
            .iter()
            .map(|l| {
                let intitule = e
                    .comptes
                    .iter()
                    .find(|c| c.0 == l.compte)
                    .map_or("", |c| &c.1);
                let montant = SharedString::from(ecrire_montant(l.montant));
                LigneSaisie {
                    compte: l.compte.as_str().into(),
                    intitule: intitule.into(),
                    debit: if l.debit { montant.clone() } else { "".into() },
                    credit: if l.debit { "".into() } else { montant },
                }
            })
            .collect();
        let (d, c) = totaux(&e.lignes);
        (lignes, d, c, e.lignes.len())
    });
    let a = api(f);
    // Les lignes changées seulement : la place et le choix restent.
    let modele = a.get_lignes();
    match modele.as_any().downcast_ref::<VecModel<LigneSaisie>>() {
        Some(m) => {
            while m.row_count() > lignes.len() {
                m.remove(m.row_count() - 1);
            }
            for (i, l) in lignes.into_iter().enumerate() {
                if i >= m.row_count() {
                    m.push(l);
                } else if m.row_data(i).as_ref() != Some(&l) {
                    m.set_row_data(i, l);
                }
            }
        }
        None => a.set_lignes(ModelRc::new(VecModel::from(lignes))),
    }
    a.set_total_debit(ecrire_montant(d).into());
    a.set_total_credit(ecrire_montant(c).into());
    a.set_equilibre(nombre >= 2 && d == c);
    let ecart = match d - c {
        0 if nombre == 0 => "Aucune ligne.".into(),
        0 => "Une écriture a au moins deux lignes.".into(),
        n if n > 0 => format!("Il manque {} au crédit.", ecrire_montant(n)),
        n => format!("Il manque {} au débit.", ecrire_montant(-n)),
    };
    a.set_ecart(ecart.into());
}

fn vider_ligne(f: &FenetrePrincipale) {
    etat(|e| e.compte.clear());
    let a = api(f);
    a.set_compte("".into());
    a.set_debit("".into());
    a.set_credit("".into());
    a.set_ligne_choisie(-1);
}

/// Pièce suivante : le journal et la date restent.
fn piece_neuve(f: &FenetrePrincipale) {
    etat(|e| {
        e.lignes.clear();
        e.repris = None;
        e.tour = e.tour.wrapping_add(1);
        e.jointes.clear();
        e.a_joindre.clear();
        e.annonce = None;
    });
    let a = api(f);
    a.set_reference("".into());
    a.set_libelle("".into());
    a.set_origine(ORIGINE.into());
    a.set_reprise(false);
    vider_ligne(f);
    montrer_lignes(f);
    pieces::montrer(f);
}

/// Rien du dossier précédent ne reste.
pub(crate) fn vider(f: &FenetrePrincipale) -> Option<String> {
    let perdus = etat(|e| {
        let mut perdus: Vec<PathBuf> = e.en_attente.drain().flat_map(|(_, v)| v).collect();
        perdus.append(&mut e.a_joindre);
        (!perdus.is_empty()).then(|| {
            format!(
                "Fichiers non joints, à rechoisir : {}.",
                pieces::noms(&perdus)
            )
        })
    });
    etat(|e| {
        let envoi = e.envoi.take();
        let tour = e.tour;
        let ouverture = e.ouverture.wrapping_add(1);
        *e = Etat {
            envoi,
            tour,
            ouverture,
            ..Etat::default()
        };
    });
    piece_neuve(f);
    modeles::vider(f);
    purger_copies();
    let a = api(f);
    a.set_journal("".into());
    a.set_date("".into());
    a.set_message("".into());
    a.set_bilan("".into());
    a.set_validation(false);
    a.set_journaux(ModelRc::default());
    a.set_brouillards(ModelRc::default());
    a.set_total_brouillards(0);
    a.set_choisies(0);
    perdus
}

/// Ces fichiers restent à joindre à ce brouillard : dans la grille s'il y est,
/// sinon ils l'y attendent.
fn garder_en_attente(f: &FenetrePrincipale, id: i64, fichiers: Vec<PathBuf>) {
    if fichiers.is_empty() {
        return;
    }
    etat(|e| {
        let ou = match e.repris == Some(id) {
            true => &mut e.a_joindre,
            false => e.en_attente.entry(id).or_default(),
        };
        for fichier in fichiers {
            if !ou.contains(&fichier) {
                ou.push(fichier);
            }
        }
    });
    pieces::montrer(f);
}

/// Dit ce qui n'a pas été gardé, là où l'on est : saisie et brouillard.
fn alerter(f: &FenetrePrincipale, texte: &str) {
    crate::donnees::consigner_erreur(texte);
    dire(f, texte, true);
    bilan(f, texte, true);
}

/// La pièce affichée, telle quelle, peut-être incomplète.
fn piece(f: &FenetrePrincipale, auteur: &str) -> Result<Brouillard, String> {
    let a = api(f);
    let (journal, lignes) = etat(|e| (e.journal.clone(), e.lignes.clone()));
    let lignes = lignes
        .into_iter()
        .map(|l| {
            let compte = NumeroCompte::nouveau(&l.compte).map_err(|e| e.message().to_string())?;
            let sens = if l.debit { Sens::Debit } else { Sens::Credit };
            Ok(Ligne::new(compte, sens, Montant::new(l.montant)))
        })
        .collect::<Result<_, String>>()?;
    Ok(Brouillard {
        journal,
        date_valeur: date(&a.get_date()),
        reference_piece: a.get_reference().trim().into(),
        libelle: a.get_libelle().trim().into(),
        origine: a.get_origine().trim().into(),
        auteur: auteur.into(),
        lignes,
    })
}

/// Ajoute à la pièce la ligne en cours, si un montant y est tapé. Illisible ou
/// sans compte, elle reste à l'écran et la raison est rendue : rien n'est perdu
/// ni validé sans elle.
fn poser_ligne(f: &FenetrePrincipale) -> Result<(), String> {
    let a = api(f);
    if a.get_debit().trim().is_empty() && a.get_credit().trim().is_empty() {
        return Ok(());
    }
    ajouter(f).map_err(|e| format!("Ligne en cours non ajoutée. {e}"))
}

/// Montre la pièce et dit ce qui empêche de la quitter.
pub(crate) fn retenir(f: &FenetrePrincipale, raison: &str) {
    f.set_page(Page::SaisirEcriture);
    api(f).set_onglet(0);
    dire(f, raison, true);
}

/// Ce qui empêche de fermer le logiciel, s'il y a lieu.
pub(crate) fn empechement(f: &FenetrePrincipale) -> Option<String> {
    if let Err(e) = poser_ligne(f) {
        return Some(e);
    }
    etat(|e| {
        if !e.a_joindre.is_empty() {
            return Some(format!(
                "Pas encore joint : {}. Enregistrez la pièce, ou retirez le fichier.",
                pieces::noms(&e.a_joindre)
            ));
        }
        let fichiers: Vec<PathBuf> = e.en_attente.values().flatten().cloned().collect();
        // Tout a déjà été dit : la seconde fermeture passe.
        if fichiers.iter().all(|c| e.averti.contains(c)) {
            return None;
        }
        e.averti.clone_from(&fichiers);
        Some(format!(
            "Pas encore joint : {}. Reprenez la pièce au brouillard, ou fermez à nouveau pour abandonner.",
            pieces::noms(&fichiers)
        ))
    })
}

/// Une pièce est dans la grille : la remplacer perdrait ce qui y est.
fn commencee(f: &FenetrePrincipale) -> bool {
    let a = api(f);
    etat(|e| e.repris.is_some() || !e.lignes.is_empty() || !e.a_joindre.is_empty())
        || !a.get_reference().trim().is_empty()
        || !a.get_libelle().trim().is_empty()
}

/// Avant de quitter la pièce : commencée, elle reste au brouillard, jamais de
/// perte muette.
pub(crate) fn garder(f: &FenetrePrincipale) -> Result<Option<Travail>, String> {
    // Pièce en cours de validation : son contenu est déjà parti.
    if etat(|e| e.en_lot.is_some() && e.en_lot == e.repris) {
        return Ok(None);
    }
    poser_ligne(f)?;
    if !commencee(f) {
        return Ok(None);
    }
    let brouillard = piece(f, "")?;
    let (repris, fichiers) = etat(|e| (e.repris, std::mem::take(&mut e.a_joindre)));
    piece_neuve(f);
    let restants = pieces::confier(fichiers);
    let pour_le_fil = restants.clone();
    let garde = brouillard.clone();
    Ok(Some(emballer(
        move |d, u| {
            let id = d.enregistrer_brouillon(u, repris, &garde)?;
            let refus = pieces::joindre_tout(d, u, id, &pour_le_fil);
            // La fenêtre peut se fermer avant la réponse : noté dès ici.
            for raison in &refus {
                crate::donnees::consigner_erreur(&format!("Pièce non jointe : {raison}"));
            }
            Ok((id, refus))
        },
        move |f, r| {
            let reste = pieces::reprendre_restants(&restants);
            let reference = brouillard.reference_piece.clone();
            match r {
                Ok((_, refus)) if refus.is_empty() => {}
                Ok((id, refus)) => {
                    garder_en_attente(f, id, reste);
                    alerter(
                        f,
                        &format!(
                            "Fichier non joint à la pièce {reference} : {}. Reprenez-la au brouillard : il y attend.",
                            refus.join(" ; ")
                        ),
                    );
                }
                Err(e) => {
                    let a = api(f);
                    let libre = etat(|e| {
                        e.repris.is_none() && e.lignes.is_empty() && e.a_joindre.is_empty()
                    }) && a.get_reference().is_empty()
                        && a.get_libelle().is_empty();
                    // La grille est libre : la pièce y revient avec ses fichiers.
                    // Sinon rien d'elle ne se mêle à la pièce en cours.
                    let suite = if libre {
                        charger(f, repris, brouillard);
                        etat(|e| e.a_joindre.extend(reste));
                        pieces::montrer(f);
                        "Elle revient dans la saisie.".to_string()
                    } else if let Some(id) = repris {
                        garder_en_attente(f, id, reste);
                        "Ses changements sont à ressaisir.".to_string()
                    } else if reste.is_empty() {
                        "Elle est à ressaisir.".to_string()
                    } else {
                        format!(
                            "Elle est à ressaisir, avec ses fichiers : {}.",
                            pieces::noms(&reste)
                        )
                    };
                    alerter(f, &format!("Pièce {reference} non gardée. {suite} {e}"));
                }
            }
        },
    )))
}

fn poster(travail: Travail) {
    etat(|e| {
        if let Some(envoi) = &e.envoi {
            let _ = envoi.send(Ordre::Travail(travail));
        }
    });
}

fn enregistrer(f: &FenetrePrincipale) {
    if !api(f).get_peut_saisir() {
        return;
    }
    let a = api(f);
    if etat(|e| e.en_lot.is_some() && e.en_lot == e.repris) {
        return dire(f, "Cette pièce est en cours de validation.", true);
    }
    if !a.get_debit().trim().is_empty() || !a.get_credit().trim().is_empty() {
        dire(
            f,
            "La ligne en cours n'est pas ajoutée : appuyez sur Entrée dans son montant.",
            true,
        );
        return;
    }
    if etat(|e| e.journal.is_empty()) {
        dire(f, "Choisissez le journal.", true);
        activer(f, JOURNAL);
        return;
    }
    if date(&a.get_date()).is_none() {
        dire(f, "La date s'écrit JJ/MM/AAAA.", true);
        activer(f, DATE);
        return;
    }
    let brouillard = match piece(f, "") {
        Ok(b) => b,
        Err(e) => return dire(f, &e, true),
    };
    // Contrôlée ici, la pièce laisse aussitôt la place à la suivante : rien de
    // ce qui se tape pendant l'écriture ne peut être effacé par sa réponse.
    let Some(calendrier) = etat(|e| e.calendrier.clone()) else {
        return dire(f, "Le dossier se lit encore : recommencez.", true);
    };
    let mut complet = brouillard.clone();
    complet.auteur = "saisie".into();
    if let Err(e) = complet.controler(&calendrier) {
        return dire(f, &e.message().to_string(), true);
    }
    let (repris, ouverture) = etat(|e| (e.repris, e.ouverture));
    let fichiers = etat(|e| std::mem::take(&mut e.a_joindre));
    piece_neuve(f);
    dire(f, "", false);
    activer(f, REFERENCE);
    let envoye = brouillard.clone();
    let restants = pieces::confier(fichiers);
    let pour_le_fil = restants.clone();
    travailler(
        move |d, u| {
            let id = d.enregistrer_brouillon(u, repris, &envoye)?;
            Ok((id, pieces::joindre_tout(d, u, id, &pour_le_fil)))
        },
        move |f, r| {
            let reference = brouillard.reference_piece.clone();
            let fichiers = pieces::reprendre_restants(&restants);
            match r {
                Ok((id, refus)) if etat(|e| e.ouverture == ouverture) => match refus.is_empty() {
                    true => dire(
                        f,
                        &format!("Pièce {reference} enregistrée au brouillard."),
                        false,
                    ),
                    false => {
                        garder_en_attente(f, id, fichiers);
                        dire(
                            f,
                            &format!(
                                "Pièce {reference} au brouillard, mais fichier non joint : {}. Reprenez-la : il y attend.",
                                refus.join(" ; ")
                            ),
                            true,
                        );
                    }
                },
                Ok(_) => {}
                Err(e) if etat(|e| e.ouverture == ouverture) => {
                    rendre(f, repris, brouillard, fichiers, &e)
                }
                Err(e) => crate::donnees::consigner_erreur(&format!(
                    "Pièce {reference} non enregistrée : {e}"
                )),
            }
        },
    );
}

/// L'écriture a échoué : la pièce revient à l'écran, avec la raison. Une pièce
/// commencée entre-temps reste au brouillard.
fn rendre(
    f: &FenetrePrincipale,
    repris: Option<i64>,
    b: Brouillard,
    fichiers: Vec<PathBuf>,
    erreur: &str,
) {
    let reference = b.reference_piece.clone();
    match garder(f) {
        Ok(autre) => {
            if let Some(travail) = autre {
                poster(travail);
            }
            charger(f, repris, b);
            etat(|e| e.a_joindre.extend(fichiers));
            pieces::montrer(f);
            dire(
                f,
                &format!("Pièce {reference} non enregistrée. {erreur}"),
                true,
            );
        }
        Err(_) => {
            let choisis = match fichiers.is_empty() {
                true => String::new(),
                false => format!(" Fichiers à rechoisir : {}.", pieces::noms(&fichiers)),
            };
            if let Some(id) = repris {
                garder_en_attente(f, id, fichiers);
            }
            dire(
                f,
                &format!("Pièce {reference} non enregistrée, à ressaisir. {erreur}{choisis}"),
                true,
            );
        }
    }
}

fn ajouter(f: &FenetrePrincipale) -> Result<(), &'static str> {
    let a = api(f);
    let compte = etat(|e| e.compte.clone());
    if compte.is_empty() {
        return Err("Choisissez d'abord le compte.");
    }
    let ligne = match (montant(&a.get_debit())?, montant(&a.get_credit())?) {
        (Some(_), Some(_)) => return Err("Un montant au débit ou au crédit, pas les deux."),
        (None, None) => return Err("Saisissez le montant au débit ou au crédit."),
        (Some(montant), None) => LignePiece {
            compte,
            debit: true,
            montant,
        },
        (None, Some(montant)) => LignePiece {
            compte,
            debit: false,
            montant,
        },
    };
    let rang = a.get_ligne_choisie();
    let trop = etat(|e| {
        let mut autres = e
            .lignes
            .iter()
            .enumerate()
            .filter(|(i, l)| *i as i32 != rang && l.debit == ligne.debit);
        if autres
            .try_fold(ligne.montant, |t, (_, l)| t.checked_add(l.montant))
            .is_none()
        {
            return true;
        }
        match usize::try_from(rang).ok().filter(|&r| r < e.lignes.len()) {
            Some(r) => e.lignes[r] = ligne,
            None => e.lignes.push(ligne),
        }
        false
    });
    if trop {
        return Err("Le total de l'écriture dépasse le plus grand montant.");
    }
    vider_ligne(f);
    montrer_lignes(f);
    Ok(())
}

fn ajouter_ligne(f: &FenetrePrincipale) {
    let sans_compte = etat(|e| e.compte.is_empty());
    match ajouter(f) {
        Ok(()) => {
            dire(f, "", false);
            activer(f, COMPTE);
        }
        Err(e) => {
            dire(f, e, true);
            if sans_compte {
                activer(f, COMPTE);
            }
        }
    }
}

fn installer_piece(f: &FenetrePrincipale) {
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
    quand!(on_chercher_journal, |f, texte| {
        let propositions = etat(|e| {
            e.journaux_proposes = chercher(&e.journaux, &texte);
            e.journaux_proposes
                .iter()
                .map(|&i| etiquette(&e.journaux[i]))
                .collect::<Vec<_>>()
        });
        api(&f).set_journaux_proposes(textes(propositions));
    });
    quand!(on_choisir_journal, |f, rang| {
        let choisi = etat(|e| {
            let i = *e.journaux_proposes.get(usize::try_from(rang).ok()?)?;
            e.journal = e.journaux[i].0.clone();
            Some(etiquette(&e.journaux[i]))
        });
        if let Some(texte) = choisi {
            api(&f).set_journal(texte.into());
            activer(&f, DATE);
        }
    });
    quand!(on_quitter_journal, |f| {
        let texte = etat(|e| {
            e.journaux
                .iter()
                .find(|j| j.0 == e.journal)
                .map(etiquette)
                .unwrap_or_default()
        });
        api(&f).set_journal(texte.into());
    });
    quand!(on_valider_date, |f| match date(&api(&f).get_date()) {
        Some(d) => {
            api(&f).set_date(ecrire_date(d).into());
            dire(&f, "", false);
            activer(&f, REFERENCE);
        }
        None => dire(&f, "La date s'écrit JJ/MM/AAAA.", true),
    });
    quand!(on_chercher_compte, |f, texte| {
        let propositions = etat(|e| {
            e.comptes_proposes = chercher(&e.comptes, &texte);
            e.comptes_proposes
                .iter()
                .map(|&i| etiquette(&e.comptes[i]))
                .collect::<Vec<_>>()
        });
        api(&f).set_comptes_proposes(textes(propositions));
    });
    quand!(on_choisir_compte, |f, rang| {
        let a = api(&f);
        let choisi = etat(|e| {
            let i = *e.comptes_proposes.get(usize::try_from(rang).ok()?)?;
            e.compte = e.comptes[i].0.clone();
            Some((etiquette(&e.comptes[i]), solde(e, a.get_ligne_choisie())))
        });
        let Some((texte, manque)) = choisi else {
            return;
        };
        a.set_compte(texte.into());
        dire(&f, "", false);
        // Montants vides : le solde restant se propose en contrepartie.
        if a.get_debit().is_empty() && a.get_credit().is_empty() && manque != 0 {
            let propose = SharedString::from(ecrire_montant(manque.saturating_abs()));
            if manque > 0 {
                a.set_credit(propose);
            } else {
                a.set_debit(propose);
            }
        }
        activer(
            &f,
            if a.get_credit().is_empty() {
                DEBIT
            } else {
                CREDIT
            },
        );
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
    quand!(on_valider_compte, |f| {
        let a = api(&f);
        if !etat(|e| e.compte.is_empty()) {
            return activer(
                &f,
                if a.get_credit().is_empty() {
                    DEBIT
                } else {
                    CREDIT
                },
            );
        }
        if etat(|e| e.lignes.is_empty()) {
            return;
        }
        if a.get_equilibre() {
            enregistrer(&f);
        } else {
            let manque = format!("{} Choisissez un compte.", a.get_ecart());
            dire(&f, &manque, true);
        }
    });
    quand!(on_valider_debit, |f| {
        if api(&f).get_debit().trim().is_empty() {
            activer(&f, CREDIT);
        } else {
            ajouter_ligne(&f);
        }
    });
    quand!(on_valider_credit, |f| ajouter_ligne(&f));
    quand!(on_reprendre_ligne, |f, rang| {
        // La ligne en cours ne s'efface pas en changeant de ligne.
        if let Err(e) = poser_ligne(&f) {
            return dire(&f, &e, true);
        }
        let lue = etat(|e| {
            let l = e.lignes.get(usize::try_from(rang).ok()?)?.clone();
            e.compte = l.compte.clone();
            let texte = e.comptes.iter().find(|c| c.0 == l.compte).map(etiquette);
            Some((l, texte.unwrap_or_default()))
        });
        let a = api(&f);
        let Some((l, texte)) = lue else {
            vider_ligne(&f);
            return activer(&f, COMPTE);
        };
        let montant = SharedString::from(ecrire_montant(l.montant));
        a.set_compte(texte.into());
        a.set_debit(if l.debit { montant.clone() } else { "".into() });
        a.set_credit(if l.debit { "".into() } else { montant });
        a.set_ligne_choisie(rang);
        activer(&f, if l.debit { DEBIT } else { CREDIT });
    });
    quand!(on_supprimer_ligne, |f| {
        let rang = api(&f).get_ligne_choisie();
        etat(|e| match usize::try_from(rang) {
            Ok(r) if r < e.lignes.len() => {
                e.lignes.remove(r);
            }
            _ => {
                e.lignes.pop();
            }
        });
        vider_ligne(&f);
        montrer_lignes(&f);
        activer(&f, COMPTE);
    });
    quand!(on_retirer_ligne, |f, rang| {
        // Une autre ligne en cours de frappe s'ajoute d'abord.
        if api(&f).get_ligne_choisie() != rang
            && let Err(e) = poser_ligne(&f)
        {
            return dire(&f, &e, true);
        }
        etat(|e| {
            if let Ok(r) = usize::try_from(rang)
                && r < e.lignes.len()
            {
                e.lignes.remove(r);
            }
        });
        vider_ligne(&f);
        montrer_lignes(&f);
        dire(&f, "", false);
        activer(&f, COMPTE);
    });
    quand!(on_enregistrer, |f| enregistrer(&f));
    quand!(on_nouvelle, |f| {
        match garder(&f) {
            Err(e) => return dire(&f, &e, true),
            Ok(Some(travail)) => poster(travail),
            Ok(None) => {}
        }
        piece_neuve(&f);
        dire(&f, "", false);
        activer(&f, REFERENCE);
    });
    quand!(on_ouvrir, |f| ouvrir(&f));
}

// Référentiels et journaux.

type Referentiels = (
    Vec<(String, String)>,
    Vec<(String, String)>,
    [bool; 3],
    String,
    Calendrier,
    Vec<Option<NaiveDate>>,
);

fn referentiels(d: &mut Dossier, u: &Utilisateur) -> Resultat<Referentiels> {
    let journaux = d
        .journaux(u)?
        .into_iter()
        .map(|j| (j.code.to_string(), j.libelle))
        .collect();
    let tous = d.comptes(u)?;
    let affiches = compta_plan::libelles_affiches(
        tous.iter().map(|c| (c.numero.as_str(), c.libelle.as_str())),
    );
    let comptes = tous
        .into_iter()
        .filter(|c| c.detail && !c.ferme)
        .map(|c| {
            let numero = c.numero.as_str().to_string();
            let libelle = affiches.get(&numero).cloned().unwrap_or(c.libelle);
            (numero, libelle)
        })
        .collect();
    let droits =
        [Droit::Saisir, Droit::Valider, Droit::Parametrer].map(|droit| u.role.autorise(droit));
    let monnaie = d.pays_et_systeme()?.0.monnaie().symbole().to_string();
    let calendrier = d.calendrier(u)?;
    let mut dernieres = Vec::new();
    for e in calendrier.exercices() {
        dernieres.push(d.derniere_date_de_valeur(u, e.code())?);
    }
    for (_, b) in d.brouillons(u, 0, u32::MAX as usize)?.lignes {
        let Some(date) = b.date_valeur else { continue };
        for (e, derniere) in calendrier.exercices().iter().zip(&mut dernieres) {
            if (e.debut()..=e.fin()).contains(&date) {
                *derniere = (*derniere).max(Some(date));
            }
        }
    }
    Ok((journaux, comptes, droits, monnaie, calendrier, dernieres))
}

fn recevoir(
    f: &FenetrePrincipale,
    (journaux, comptes, droits, monnaie, calendrier, dernieres): Referentiels,
) {
    let a = api(f);
    a.set_monnaie(monnaie.into());
    a.set_peut_saisir(droits[0]);
    a.set_peut_valider(droits[1]);
    a.set_peut_parametrer(droits[2]);
    a.set_journaux(ModelRc::new(VecModel::from(
        journaux
            .iter()
            .map(|(code, libelle)| LigneJournal {
                code: code.into(),
                libelle: libelle.into(),
            })
            .collect::<Vec<_>>(),
    )));
    etat(|e| {
        e.journaux = journaux;
        e.comptes = comptes;
        e.calendrier = Some(calendrier);
        e.dernieres = dernieres;
    });
    proposer_date(f);
    montrer_lignes(f);
}

/// Propose la date dans l'exercice choisi s'il est ouvert, sinon dans celui à
/// clore ; une date tapée ou une saisie commencée ne sont pas touchées.
fn proposer_date(f: &FenetrePrincipale) {
    let a = api(f);
    let actuelle = a.get_date();
    let intacte = etat(|e| actuelle == e.proposee.as_str()) && !commencee(f);
    if !actuelle.is_empty() && !intacte {
        return;
    }
    let date = etat(|e| {
        let calendrier = e.calendrier.as_ref()?;
        let ouvert = crate::exercice::rang(calendrier, -1)?;
        let rang = usize::try_from(crate::exercice::choisi())
            .ok()
            .filter(|&r| r >= ouvert && r < calendrier.exercices().len())
            .unwrap_or(ouvert);
        let exercice = &calendrier.exercices()[rang];
        Some(crate::exercice::date_proposee(
            chrono::Local::now().date_naive(),
            (exercice.debut(), exercice.fin()),
            e.dernieres.get(rang).copied().flatten(),
        ))
    });
    if let Some(date) = date {
        let date = ecrire_date(date);
        a.set_date(date.as_str().into());
        etat(|e| e.proposee = date);
    }
}

fn ouvrir(f: &FenetrePrincipale) {
    let a = api(f);
    if a.get_origine().is_empty() {
        a.set_origine(ORIGINE.into());
    }
    a.set_nommer(0);
    dire(f, &etat(|e| e.annonce.clone()).unwrap_or_default(), false);
    travailler(referentiels, |f, r| match r {
        Ok(lus) => {
            recevoir(f, lus);
            // Au retour sur la page, on reprend où l'on en était.
            let champ = if etat(|e| e.journal.is_empty()) {
                JOURNAL
            } else if etat(|e| !e.lignes.is_empty()) {
                COMPTE
            } else {
                REFERENCE
            };
            activer(f, champ);
            if etat(|e| e.journaux.is_empty()) {
                dire(
                    f,
                    "Aucun journal : créez-les dans Paramètres, Codes des journaux.",
                    true,
                );
            }
        }
        Err(e) => dire(f, &e, true),
    });
}

/// Change les journaux puis les relit.
fn changer_journaux(
    changement: impl FnOnce(&mut Dossier, &Utilisateur) -> Resultat<()> + Send + 'static,
) {
    travailler(
        move |d, u| {
            changement(d, u)?;
            referentiels(d, u)
        },
        |f, r| match r {
            Ok(lus) => {
                recevoir(f, lus);
                api(f).set_nouveau_code("".into());
                api(f).set_nouveau_libelle("".into());
                dire(f, "Journaux enregistrés.", false);
            }
            Err(e) => dire(f, &e, true),
        },
    );
}

// Le brouillard.

fn ligne_brouillard(e: &Etat, (id, b): &(i64, Brouillard)) -> LigneBrouillard {
    let debit = b
        .lignes
        .iter()
        .filter(|l| l.sens == Sens::Debit)
        .fold(0i64, |t, l| t.saturating_add(l.montant.unites()));
    LigneBrouillard {
        date: b.date_valeur.map(ecrire_date).unwrap_or_default().into(),
        journal: b.journal.as_str().into(),
        reference: b.reference_piece.as_str().into(),
        libelle: crate::livres::insecables(b.libelle.clone()).into(),
        montant: ecrire_montant(debit).into(),
        choisie: e.choisies.contains(id),
        refus: e
            .refus
            .get(id)
            .map(String::as_str)
            .unwrap_or_default()
            .into(),
    }
}

/// Rangs, dans ce qui est chargé, des lignes à l'écran.
fn visibles(e: &Etat) -> Vec<usize> {
    (0..e.brouillons.len())
        .filter(|&i| !e.filtre || e.refus.contains_key(&e.brouillons[i].0))
        .collect()
}

/// Brouillard à l'écran au rang donné.
fn identifiant(rang: i32) -> Option<i64> {
    etat(|e| {
        let i = *visibles(e).get(usize::try_from(rang).ok()?)?;
        Some(e.brouillons[i].0)
    })
}

/// Ce que la suppression d'écritures exactes laisse derrière elle.
fn avertissement_suppression(annulees: &[RefEcriture]) -> String {
    const NOMMEES: usize = 5;
    let mut noms: Vec<String> = annulees
        .iter()
        .take(NOMMEES)
        .map(|r| format!("{} n° {}", r.journal, r.numero))
        .collect();
    if annulees.len() > NOMMEES {
        noms.push(format!("{} autres", annulees.len() - NOMMEES));
    }
    match annulees.len() {
        0 => String::new(),
        1 => format!(" L'écriture {} restera annulée sans remplaçante.", noms[0]),
        _ => format!(
            " Les écritures {} resteront annulées sans remplaçante.",
            noms.join(", ")
        ),
    }
}

/// Redessine les lignes changées et les compteurs.
fn montrer_brouillard(f: &FenetrePrincipale) {
    let (lignes, total, trouves, choisies, refusees, filtre) = etat(|e| {
        let lignes: Vec<LigneBrouillard> = visibles(e)
            .into_iter()
            .map(|i| ligne_brouillard(e, &e.brouillons[i]))
            .collect();
        (
            lignes,
            e.total_general,
            e.total,
            e.choisies.len(),
            e.refus.len(),
            e.filtre,
        )
    });
    let annulees = etat(|e| {
        let mut ids: Vec<i64> = e.choisies.iter().copied().collect();
        ids.sort_unstable();
        ids.iter()
            .filter_map(|id| e.de_correction.get(id).cloned())
            .collect::<Vec<_>>()
    });
    let a = api(f);
    a.set_avertissement_suppression(avertissement_suppression(&annulees).into());
    a.set_total_brouillards(total as i32);
    a.set_trouves(trouves as i32);
    a.set_choisies(choisies as i32);
    a.set_refusees(refusees as i32);
    a.set_filtre_refusees(filtre);
    a.set_curseur(a.get_curseur().min(lignes.len() as i32 - 1).max(0));
    let modele = a.get_brouillards();
    match modele.as_any().downcast_ref::<VecModel<LigneBrouillard>>() {
        Some(m) => {
            while m.row_count() > lignes.len() {
                m.remove(m.row_count() - 1);
            }
            for (i, l) in lignes.into_iter().enumerate() {
                if i >= m.row_count() {
                    m.push(l);
                } else if m.row_data(i).as_ref() != Some(&l) {
                    m.set_row_data(i, l);
                }
            }
        }
        None => a.set_brouillards(ModelRc::new(VecModel::from(lignes))),
    }
}

/// Résultat d'un geste du brouillard.
fn bilan(f: &FenetrePrincipale, texte: &str, erreur: bool) {
    api(f).set_bilan(texte.into());
    api(f).set_bilan_erreur(erreur);
}

/// Relit le début du brouillard, au moins `voulu` lignes.
fn relire(voulu: usize) {
    let (recherche, tour) = etat(|e| {
        e.lecture_tour = e.lecture_tour.wrapping_add(1);
        e.lecture = true;
        (e.recherche.clone(), e.lecture_tour)
    });
    travailler(
        move |d, u| {
            let tranche = d.brouillons_cherches(u, &recherche, 0, voulu)?;
            let general = d.brouillons(u, 0, 0)?.total;
            let de_correction = d.brouillons_de_correction(u)?;
            Ok((tranche, general, de_correction, referentiels(d, u)?))
        },
        move |f, r| {
            if etat(|e| e.lecture_tour != tour) {
                return;
            }
            etat(|e| e.lecture = false);
            match r {
                Ok((tranche, general, de_correction, lus)) => {
                    recevoir(f, lus);
                    etat(|e| {
                        e.de_correction = de_correction.into_iter().collect();
                        e.total = tranche.total;
                        e.total_general = general;
                        e.brouillons = tranche.lignes;
                    });
                    montrer_brouillard(f);
                    api(f).set_lu(true);
                }
                Err(e) => {
                    api(f).set_lu(true);
                    bilan(f, &e, true);
                }
            }
        },
    );
}

fn suite() {
    let demande = etat(|e| {
        let utile = !e.filtre && !e.lecture && e.brouillons.len() < e.total;
        e.lecture |= utile;
        utile.then(|| (e.brouillons.len(), e.recherche.clone(), e.lecture_tour))
    });
    let Some((deja, recherche, tour)) = demande else {
        return;
    };
    travailler(
        move |d, u| d.brouillons_cherches(u, &recherche, deja, TRANCHE),
        move |f, r| {
            if etat(|e| e.lecture_tour != tour) {
                return;
            }
            etat(|e| e.lecture = false);
            match r {
                Ok(tranche) => {
                    etat(|e| {
                        e.total = tranche.total;
                        e.brouillons.extend(tranche.lignes);
                    });
                    montrer_brouillard(f);
                }
                Err(e) => bilan(f, &e, true),
            }
        },
    );
}

/// Nouvelle recherche : les choix sont défaits, pour ne jamais valider une
/// pièce que la liste ne montre pas.
fn chercher_brouillons(f: &FenetrePrincipale, texte: &str) {
    if api(f).get_validation() {
        return;
    }
    etat(|e| {
        e.recherche = texte.to_string();
        e.choisies.clear();
    });
    api(f).set_curseur(0);
    bilan(f, "", false);
    montrer_brouillard(f);
    relire(if etat(|e| e.filtre) {
        etat(|e| e.total_general).max(TRANCHE)
    } else {
        TRANCHE
    });
}

fn valider(f: &FenetrePrincipale) {
    let (mut ids, arret, repris) = etat(|e| {
        e.arret.store(false, Ordering::Relaxed);
        let ids: Vec<i64> = e.choisies.iter().copied().collect();
        (ids, e.arret.clone(), e.repris)
    });
    ids.sort_unstable();
    let a = api(f);
    if ids.is_empty() || a.get_validation() {
        return;
    }
    // La pièce reprise dans la grille fait partie du lot : ce qui s'y lit
    // s'enregistre dans le même travail, avant de valider.
    let grille = match repris.filter(|r| ids.contains(r)) {
        None => None,
        Some(id) => match poser_ligne(f).and_then(|()| piece(f, "")) {
            Ok(b) => Some((id, b)),
            Err(e) => {
                let texte = format!("Rien n'a été validé : la pièce ouverte dans la saisie. {e}");
                return bilan(f, &texte, true);
            }
        },
    };
    etat(|e| e.en_lot = grille.as_ref().map(|g| g.0));
    // Les fichiers choisis pour les pièces du lot se joignent avant de valider.
    let fichiers: Vec<(i64, pieces::Restants)> = etat(|e| {
        ids.iter()
            .filter_map(|&id| {
                let mut v = e.en_attente.remove(&id).unwrap_or_default();
                if e.en_lot == Some(id) {
                    v.append(&mut e.a_joindre);
                }
                (!v.is_empty()).then(|| (id, pieces::confier(v)))
            })
            .collect()
    });
    let pour_le_fil = fichiers.clone();
    a.set_validation(true);
    a.set_bilan("".into());
    a.set_avancement("Validation en cours...".into());
    let faible = f.as_weak();
    travailler(
        move |d, u| {
            let avancement = move |fait: u64, total: u64| {
                if fait.is_multiple_of(20) {
                    let _ = faible.upgrade_in_event_loop(move |f| {
                        api(&f).set_avancement(
                            format!("Validation en cours : {fait} sur {total}.").into(),
                        );
                    });
                }
            };
            let suivi = Suivi {
                arret: Some(&arret),
                avancement: Some(&avancement),
            };
            if let Some((id, b)) = &grille {
                d.enregistrer_brouillon(u, Some(*id), b)?;
            }
            // Après la validation, plus rien ne se joint.
            let mut refus = Vec::new();
            for (id, restants) in &pour_le_fil {
                refus.extend(pieces::joindre_tout(d, u, *id, restants));
            }
            if !refus.is_empty() {
                return Ok(Err(refus.join(" ; ")));
            }
            let sorts = d.valider_brouillons(u, &ids, &suivi)?;
            Ok(Ok(sorts
                .into_iter()
                .map(|(id, sort)| (id, sort.err().map(|e| e.to_string())))
                .collect::<Vec<_>>()))
        },
        move |f, r| {
            api(f).set_validation(false);
            for (id, restants) in &fichiers {
                garder_en_attente(f, *id, pieces::reprendre_restants(restants));
            }
            let en_lot = etat(|e| e.en_lot.take());
            let r = r.and_then(|r| {
                r.map_err(|e| {
                    format!(
                        "Fichier non joint : {e}. Rétablissez-le, ou ouvrez la pièce et retirez-le."
                    )
                })
            });
            // Ce qui a été joint avant un échec se relit.
            if let Some(id) = etat(|e| e.repris) {
                pieces::relire_jointes(id);
            }
            // La pièce de la grille est validée : elle n'y reste pas.
            if let (Some(id), Ok(sorts)) = (en_lot, &r)
                && sorts.iter().any(|(i, refus)| *i == id && refus.is_none())
                && etat(|e| e.repris == Some(id))
            {
                piece_neuve(f);
            }
            let erreur = !matches!(&r, Ok(s) if s.iter().all(|(_, refus)| refus.is_none()));
            let texte = match r {
                Ok(sorts) => etat(|e| {
                    e.refus.clear();
                    let mut validees = 0;
                    for (id, refus) in sorts {
                        match refus {
                            None => {
                                validees += 1;
                                e.choisies.remove(&id);
                            }
                            Some(raison) => {
                                e.refus.insert(id, raison);
                            }
                        }
                    }
                    match (validees, e.refus.len()) {
                        (1, 0) => "1 écriture validée.".to_string(),
                        (n, 0) => format!("{n} écritures validées."),
                        (n, r) => format!("Validées : {n}. Refusées : {r}."),
                    }
                }),
                Err(e) => format!("Rien n'a été validé. {e}"),
            };
            bilan(f, &texte, erreur);
            relire(
                etat(|e| {
                    // Filtre : les refusées peuvent être au-delà de la tranche.
                    if e.filtre {
                        e.total
                    } else {
                        e.brouillons.len()
                    }
                })
                .max(TRANCHE),
            );
        },
    );
}

fn reprendre(f: &FenetrePrincipale, rang: i32) {
    if api(f).get_validation() || !api(f).get_peut_saisir() {
        return;
    }
    let Some(id) = identifiant(rang) else {
        return;
    };
    // Reprise pour correction : son refus ne vaut plus.
    etat(|e| e.refus.remove(&id));
    // Déjà dans la grille, avec ses changements : ne rien recharger.
    if etat(|e| e.repris == Some(id)) {
        api(f).set_onglet(0);
        return f.set_page(Page::SaisirEcriture);
    }
    // Une autre pièce commencée reste au brouillard.
    match garder(f) {
        Err(e) => return retenir(f, &e),
        Ok(Some(travail)) => poster(travail),
        Ok(None) => {}
    }
    piece_neuve(f);
    let tour = etat(|e| e.tour);
    travailler(
        move |d, u| d.brouillon(u, id),
        move |f, r| match r {
            Ok(b) if etat(|e| e.tour == tour) => charger(f, Some(id), b),
            Ok(_) => {}
            Err(e) => bilan(f, &e, true),
        },
    );
}

/// « Corriger » une écriture validée : la pièce commencée reste au brouillard,
/// puis l'inscription en négatif est passée et l'écriture exacte s'ouvre ici.
/// `suite` reçoit le refus, ou rien.
pub(crate) fn corriger(
    f: &FenetrePrincipale,
    cible: RefEcriture,
    confirme: PlanCorrection,
    suite: impl FnOnce(&FenetrePrincipale, Option<String>) + 'static + Send,
) {
    match garder(f) {
        Err(e) => {
            suite(f, Some(e.clone()));
            return retenir(f, &e);
        }
        Ok(Some(travail)) => poster(travail),
        Ok(None) => {}
    }
    let ouverture = etat(|e| e.ouverture);
    travailler(
        move |d, u| {
            let reprise = d.corriger_et_reprendre(u, &cible, &confirme)?;
            // La correction est passée : une liste illisible ne la fait pas
            // passer pour refusée.
            let lus = referentiels(d, u).ok();
            Ok((cible, reprise, lus))
        },
        move |f, r| match r {
            Err(e) => suite(f, Some(e)),
            Ok((cible, reprise, lus)) => {
                suite(f, None);
                // Autre dossier entre-temps : le brouillard attend dans le sien.
                if etat(|e| e.ouverture != ouverture) {
                    return;
                }
                let annulee = format!(
                    "{} n° {} annulée en négatif par le n° {}.",
                    cible.journal,
                    cible.numero,
                    reprise.correction.numero()
                );
                let ouverture_an = if cible.journal.as_str() == JOURNAL_A_NOUVEAUX {
                    " Si le report des à-nouveaux doit la remplacer, supprimez-la du brouillard."
                } else {
                    ""
                };
                // Une pièce commencée entre-temps garde sa place.
                let occupee = commencee(f)
                    || !api(f).get_compte().is_empty()
                    || !api(f).get_debit().is_empty()
                    || !api(f).get_credit().is_empty();
                let annonce = if occupee {
                    format!("{annulee} L'écriture exacte attend au brouillard.{ouverture_an}")
                } else {
                    format!(
                        "{annulee} Rectifiez l'écriture exacte, puis validez-la : elle attend au brouillard.{ouverture_an}"
                    )
                };
                if occupee {
                    bilan(f, &annonce, false);
                } else {
                    if let Some(lus) = lus {
                        recevoir(f, lus);
                    }
                    charger(f, Some(reprise.brouillon), reprise.saisie);
                }
                dire(f, &annonce, false);
                etat(|e| e.annonce = Some(annonce));
            }
        },
    );
}

fn charger(f: &FenetrePrincipale, id: Option<i64>, b: Brouillard) {
    let libelle_journal = etat(|e| {
        e.repris = id;
        if let Some(attente) = id.and_then(|id| e.en_attente.remove(&id)) {
            e.a_joindre = attente;
        }
        e.journal = b.journal.clone();
        e.lignes = b
            .lignes
            .iter()
            .map(|l| LignePiece {
                compte: l.compte.as_str().into(),
                debit: l.sens == Sens::Debit,
                montant: l.montant.unites(),
            })
            .collect();
        e.journaux
            .iter()
            .find(|j| j.0 == e.journal)
            .map(etiquette)
            .unwrap_or_default()
    });
    let a = api(f);
    a.set_journal(libelle_journal.into());
    a.set_date(b.date_valeur.map(ecrire_date).unwrap_or_default().into());
    a.set_reference(b.reference_piece.into());
    a.set_libelle(b.libelle.into());
    a.set_origine(b.origine.into());
    a.set_reprise(id.is_some());
    montrer_lignes(f);
    pieces::montrer(f);
    a.set_onglet(0);
    f.set_page(Page::SaisirEcriture);
    if let Some(id) = id {
        pieces::relire_jointes(id);
    }
}

fn installer_brouillard(f: &FenetrePrincipale) {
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
    quand!(on_ouvrir_brouillard, |f| {
        etat(|e| {
            e.choisies.clear();
            e.filtre = false;
            e.recherche.clear();
        });
        api(&f).set_recherche("".into());
        bilan(&f, "", false);
        api(&f).set_lu(false);
        api(&f).set_curseur(0);
        relire(TRANCHE);
    });
    a.on_suite(suite);
    quand!(on_basculer, |f, rang| {
        if api(&f).get_validation() {
            return;
        }
        let id = identifiant(rang);
        etat(|e| {
            if let Some(id) = id
                && !e.choisies.remove(&id)
            {
                e.choisies.insert(id);
            }
        });
        montrer_brouillard(&f);
    });
    a.on_tout_choisir(|| {
        let (recherche, tour) = etat(|e| (e.recherche.clone(), e.lecture_tour));
        travailler(
            move |d, u| d.brouillons_cherches(u, &recherche, 0, usize::MAX),
            move |f, r| match r {
                // La recherche a changé entre-temps : rien n'est choisi.
                Ok(_) if etat(|e| e.lecture_tour != tour) => {}
                Ok(tranche) => {
                    etat(|e| {
                        e.choisies = tranche
                            .lignes
                            .iter()
                            .map(|b| b.0)
                            .filter(|id| !e.filtre || e.refus.contains_key(id))
                            .collect();
                        e.total = tranche.total;
                    });
                    montrer_brouillard(f);
                }
                Err(e) => bilan(f, &e, true),
            },
        );
    });
    quand!(on_reprendre, |f, rang| reprendre(&f, rang));
    quand!(on_filtrer, |f, filtre| {
        let total = etat(|e| {
            e.filtre = filtre;
            e.total
        });
        api(&f).set_curseur(0);
        montrer_brouillard(&f);
        if filtre {
            relire(total.max(TRANCHE));
        }
    });
    quand!(on_chercher_brouillons, |f, texte| chercher_brouillons(
        &f, &texte
    ));
    quand!(on_tout_decocher, |f| {
        etat(|e| e.choisies.clear());
        montrer_brouillard(&f);
    });
    quand!(on_supprimer, |f| {
        let mut ids: Vec<i64> = etat(|e| e.choisies.drain().collect());
        ids.sort_unstable();
        bilan(&f, "", false);
        etat(|e| {
            for id in &ids {
                e.en_attente.remove(id);
            }
        });
        // Supprimée, la pièce reprise ne doit pas revenir par la grille.
        if etat(|e| e.repris.is_some_and(|r| ids.contains(&r))) {
            piece_neuve(&f);
        }
        let voulu = etat(|e| e.brouillons.len()).max(TRANCHE);
        travailler(
            move |d, u| {
                for id in ids {
                    d.supprimer_brouillon(u, id)?;
                }
                Ok(())
            },
            move |f, r| {
                if let Err(e) = r {
                    bilan(f, &e, true);
                }
                relire(voulu);
            },
        );
    });
    quand!(on_valider, |f| valider(&f));
    a.on_annuler(|| etat(|e| e.arret.store(true, Ordering::Relaxed)));
}

pub(crate) fn installer(f: &FenetrePrincipale, envoi: Sender<Ordre>) {
    etat(|e| e.envoi = Some(envoi));
    installer_piece(f);
    installer_brouillard(f);
    modeles::installer(f);
    pieces::installer(f);
    let a = api(f);
    a.set_lignes(ModelRc::from(Rc::new(VecModel::<LigneSaisie>::default())));
    a.set_origine(ORIGINE.into());
    let w = f.as_weak();
    a.on_lire_journaux(move || {
        if let Some(f) = w.upgrade() {
            dire(&f, "", false);
        }
        travailler(referentiels, |f, r| match r {
            Ok(lus) => recevoir(f, lus),
            Err(e) => dire(f, &e, true),
        });
    });
    a.on_journaux_par_defaut(|| changer_journaux(|d, u| d.creer_journaux_par_defaut(u)));
    let w = f.as_weak();
    a.on_enregistrer_journal(move || {
        let Some(f) = w.upgrade() else { return };
        let a = api(&f);
        let code = match CodeJournal::nouveau(&a.get_nouveau_code().to_uppercase()) {
            Ok(code) => code,
            Err(_) => return dire(&f, "Le code du journal est obligatoire.", true),
        };
        let libelle = a.get_nouveau_libelle().to_string();
        changer_journaux(move |d, u| d.enregistrer_journal(u, &code, &libelle));
    });
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn les_montants_avec_espaces_et_virgule_sont_lus() {
        assert_eq!(montant(""), Ok(None));
        assert_eq!(montant("1 500 000"), Ok(Some(1_500_000)));
        assert_eq!(montant("1\u{a0}500\u{202f}000,00"), Ok(Some(1_500_000)));
        assert_eq!(montant(" 25 "), Ok(Some(25)));
        for faux in [
            "0",
            "-5",
            "1,5",
            "150,000",
            "1,000",
            "12,",
            "2 000 F",
            "12.000",
            "abc",
            ",00",
            "99999999999999999999",
        ] {
            assert!(montant(faux).is_err(), "{faux}");
        }
        assert_eq!(ecrire_montant(1_500_000), "1\u{a0}500\u{a0}000");
        assert_eq!(ecrire_montant(-999), "-999");
    }

    #[test]
    fn dates_en_toutes_lettres_ou_en_huit_chiffres() {
        let d = NaiveDate::from_ymd_opt(2027, 3, 5);
        assert_eq!(date("05/03/2027"), d);
        assert_eq!(date("05032027"), d);
        assert_eq!(date("05/03/27"), None);
        assert_eq!(date("31/02/2027"), None);
    }

    #[test]
    fn les_comptes_se_trouvent_par_numero_et_par_mot_sans_accents() {
        let comptes: Vec<(String, String)> = [
            ("401100", "Fournisseurs"),
            ("411100", "Clients"),
            ("701100", "Ventes de marchandises « œuvres »"),
            ("781000", "Transferts de charges d'exploitation"),
        ]
        .map(|(a, b)| (a.into(), b.into()))
        .into();
        assert_eq!(chercher(&comptes, "411"), [1]);
        assert_eq!(chercher(&comptes, "OEUVRE vent"), [2]);
        assert_eq!(chercher(&comptes, "éxploitation"), [3]);
        assert_eq!(chercher(&comptes, "zzz"), [0usize; 0]);
        assert_eq!(chercher(&comptes, "").len(), 4);
    }
}

#[cfg(test)]
mod relecture_seconde {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use std::rc::Rc;

    struct P(Rc<MinimalSoftwareWindow>);
    impl slint::platform::Platform for P {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn la_suppression_nomme_les_ecritures_laissees_sans_remplacante() {
        let r = |numero| RefEcriture {
            exercice: compta_domaine::CodeExercice::nouveau("2027").unwrap(),
            journal: CodeJournal::nouveau("VT").unwrap(),
            numero,
        };
        assert_eq!(avertissement_suppression(&[]), "");
        assert_eq!(
            avertissement_suppression(&[r(1)]),
            " L'écriture VT n° 1 restera annulée sans remplaçante."
        );
        let sept: Vec<RefEcriture> = (1..=7).map(r).collect();
        assert!(avertissement_suppression(&sept).contains("VT n° 5, 2 autres resteront"));
    }

    /// Ce qui se tape pendant qu'une correction passe n'est pas écrasé.
    #[test]
    fn une_saisie_commencee_se_reconnait() {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        slint::platform::set_platform(Box::new(P(w))).unwrap();
        let f = FenetrePrincipale::new().unwrap();
        assert!(!commencee(&f));
        api(&f).set_libelle("é".into());
        assert!(commencee(&f));
        api(&f).set_libelle("".into());
        api(&f).set_reference("F-1".into());
        assert!(commencee(&f));
        api(&f).set_reference("".into());
        etat(|e| e.a_joindre.push("Reçu.pdf".into()));
        assert!(commencee(&f));
    }

    /// Averti une fois, le logiciel doit encore dire les fichiers choisis après.
    #[test]
    fn un_nouveau_fichier_en_attente_est_encore_annonce_a_la_fermeture() {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        slint::platform::set_platform(Box::new(P(w))).unwrap();
        let f = FenetrePrincipale::new().unwrap();
        etat(|e| e.en_attente.insert(1, vec!["premier.pdf".into()]));
        assert!(empechement(&f).is_some());
        // Il ne ferme pas : la pièce 1 est reprise, puis un autre fichier est refusé.
        etat(|e| {
            e.en_attente.clear();
            e.en_attente.insert(2, vec!["second.pdf".into()]);
        });
        let dit = empechement(&f);
        assert!(
            dit.is_some(),
            "second.pdf abandonné à la fermeture sans un mot"
        );
    }
}
