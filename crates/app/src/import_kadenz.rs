//! Écran « Import de Kadenz » (J7). Le calcul est celui de `compta-import` : ici, le
//! choix du fichier, les textes à montrer et les gestes. Le fichier est lu par un fil
//! à part, la base par le fil de travail.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use chrono::{NaiveDate, NaiveDateTime};
use compta_domaine::{CodeJournal, EcritureValidee, Montant, NumeroCompte};
use compta_import::{Apercu, Correspondances, ErreurImport, PieceApercue, Refus, apercu, importer};
use compta_stockage::{Dossier, Droit, Suivi, Utilisateur, est_un_reglement};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};

use crate::cloture::Garde;
use crate::session::{Ordre, Retour, Travail};
use crate::{
    CompteImportUi, FenetrePrincipale, ImportKadenzApi, JournalImportUi, LigneImportUi, Page,
    PieceImportUi, SessionApi,
};

const VIDE: i32 = 0;
const LECTURE: i32 = 1;
const APERCU: i32 = 2;
const IMPORT: i32 = 3;
const FINI: i32 = 4;
const CHOISIR_JOURNAL: &str = "Choisir un journal";
/// Motifs montrés au-dessus de la liste ; les suivants sont comptés.
const MOTIFS: usize = 4;

const PANNE_APERCU: &str = "La préparation de l'aperçu s'est arrêtée sur une erreur. Fermez le \
     logiciel puis rouvrez-le.";
const PANNE_IMPORT: &str = "L'import s'est arrêté sur une erreur : il a pu aboutir ou non. Fermez \
     le logiciel, rouvrez-le et vérifiez les journaux avant de recommencer.";

struct Fichier {
    nom: String,
    octets: Vec<u8>,
}

/// Ce que l'écran a besoin de savoir du dossier.
#[derive(Debug, Default)]
struct Referentiels {
    journaux: Vec<(CodeJournal, String)>,
    /// Comptes qui reçoivent une écriture : numéro et libellé affiché.
    comptes: BTreeMap<String, String>,
    peut_valider: bool,
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    /// Fichier choisi en cours ; une réponse d'un autre est jetée.
    tour: u64,
    /// Dernier aperçu demandé ; seul le dernier s'affiche.
    calcul: u64,
    fichier: Option<Arc<Fichier>>,
    correspondances: Correspondances,
    apercu: Option<Apercu>,
    lus: Referentiels,
    /// Lignes de la partie des correspondances, fixées pour le fichier : une
    /// ligne remplie reste à l'écran et se reprend.
    comptes: Vec<(String, String)>,
    journaux: Vec<String>,
    modele_comptes: Rc<VecModel<CompteImportUi>>,
    modele_journaux: Rc<VecModel<JournalImportUi>>,
    arret: Arc<AtomicBool>,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

/// L'état n'est emprunté que le temps de `f`, qui ne rappelle pas l'interface.
fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> ImportKadenzApi<'_> {
    f.global::<ImportKadenzApi>()
}

fn modele<T: Clone + 'static>(lignes: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(lignes))
}

fn textes(lignes: Vec<String>) -> ModelRc<SharedString> {
    modele(lignes.into_iter().map(SharedString::from).collect())
}

/// Milliers séparés par une espace insécable ; franc CFA sans décimales.
fn montant(unites: i64) -> String {
    let chiffres = unites.unsigned_abs().to_string();
    let mut texte = String::from(if unites < 0 { "-" } else { "" });
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            texte.push('\u{a0}');
        }
        texte.push(c);
    }
    texte
}

fn case(m: Montant) -> String {
    if m == Montant::ZERO {
        String::new()
    } else {
        montant(m.unites())
    }
}

fn jour(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

fn chiffre(n: usize) -> String {
    montant(i64::try_from(n).unwrap_or(i64::MAX))
}

fn nombre(n: usize, un: &str, plusieurs: &str) -> String {
    format!("{} {}", chiffre(n), if n > 1 { plusieurs } else { un })
}

fn pieces_dites(n: usize) -> String {
    nombre(n, "pièce", "pièces")
}

/// Les dates ISO des messages du calcul, en JJ/MM/AAAA.
fn dates_fr(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    let mut reste = texte;
    while let Some(c) = reste.chars().next() {
        let date = reste.get(..10).and_then(|d| {
            NaiveDate::parse_from_str(d, "%Y-%m-%d")
                .ok()
                .filter(|_| d.len() == 10)
        });
        match date {
            Some(d) => {
                sortie.push_str(&jour(d));
                reste = &reste[10..];
            }
            None => {
                sortie.push(c);
                reste = &reste[c.len_utf8()..];
            }
        }
    }
    sortie
}

/// Rien de la pièce ne s'écrira : elle est au dossier, ou tout le fichier l'est.
fn deja(a: &Apercu, p: &PieceApercue) -> bool {
    p.deja_presente || a.deja_importe.is_some()
}

/// Premières lignes des pièces refusées par les règles comptables.
fn refusees(a: &Apercu) -> HashSet<u64> {
    a.refus.iter().filter_map(|r| r.ligne).collect()
}

fn ligne_piece(a: &Apercu, p: &PieceApercue, refusees: &HashSet<u64>) -> PieceImportUi {
    let (etat, ton) = if deja(a, p) {
        ("Déjà enregistrée, ignorée".to_string(), 1)
    } else if p.a_confirmer {
        ("À confirmer".into(), 2)
    } else if p.saisie.is_none() {
        ("À compléter".into(), 4)
    } else if p
        .piece
        .lignes
        .first()
        .is_some_and(|l| refusees.contains(&l.ligne))
    {
        ("Refusée".into(), 4)
    } else if p.lignes_ignorees > 0 {
        let lignes = nombre(p.lignes_ignorees, "ligne déjà là", "lignes déjà là");
        (format!("À écrire, {lignes}"), 0)
    } else if p.lignes_repetees && !est_un_reglement(&p.piece.libelle) {
        ("Confirmée".into(), 3)
    } else {
        ("À écrire".into(), 0)
    };
    let total = p
        .piece
        .lignes
        .iter()
        .fold(0i64, |t, l| t.saturating_add(l.debit.unites()));
    // Le journal de destination se lit quand il n'est pas celui du fichier.
    let journal = match &p.saisie {
        Some(s) if s.journal != p.piece.journal => {
            format!("{} vers {}", p.piece.journal, s.journal)
        }
        _ => p.piece.journal.clone(),
    };
    PieceImportUi {
        date: jour(p.piece.date).into(),
        journal: journal.into(),
        piece: p.piece.piece.as_str().into(),
        libelle: p.piece.libelle.as_str().into(),
        montant: montant(total).into(),
        etat: etat.into(),
        ton,
    }
}

fn resume(a: &Apercu) -> String {
    let presentes = a.pieces.iter().filter(|p| deja(a, p)).count();
    let incompletes = a
        .pieces
        .iter()
        .filter(|p| !deja(a, p) && p.saisie.is_none())
        .count();
    let neuves = a.pieces.len() - presentes - incompletes;
    let mut texte = format!(
        "{} dans le fichier : {} à écrire, {} déjà dans le dossier",
        pieces_dites(a.pieces.len()),
        chiffre(neuves),
        chiffre(presentes)
    );
    if incompletes > 0 {
        texte.push_str(&format!(
            ", {} à compléter avant de savoir",
            chiffre(incompletes)
        ));
    }
    texte.push('.');
    let closes = a
        .pieces
        .iter()
        .filter(|p| !deja(a, p) && p.date_enregistrement.is_some_and(|d| d != p.piece.date))
        .count();
    if closes > 0 {
        texte.push_str(&format!(
            " {} d'une période close : la date d'enregistrement est reportée (article 22).",
            pieces_dites(closes)
        ));
    }
    texte
}

fn totaux(a: &Apercu) -> String {
    format!(
        "Total du fichier (F CFA) : débit {}, crédit {}.",
        montant(a.total_debit.unites()),
        montant(a.total_credit.unites())
    )
}

/// Ce qui refuse l'import et ne se règle pas sur cet écran. Les correspondances
/// et les confirmations ont leur propre partie.
fn motifs(a: &Apercu) -> Vec<String> {
    let mut reste = a.clone();
    reste.comptes_sans_correspondance.clear();
    reste.journaux_absents.clear();
    for p in &mut reste.pieces {
        p.a_confirmer = false;
    }
    // Le dossier note l'heure sous sa forme de machine.
    if let Some(le) = &mut reste.deja_importe
        && let Ok(t) =
            NaiveDateTime::parse_from_str(le.get(..19).unwrap_or(le), "%Y-%m-%dT%H:%M:%S")
    {
        *le = t.format("%d/%m/%Y à %H:%M").to_string();
    }
    let tous: Vec<Refus> = reste.empechements();
    // « Rien de neuf » ne se dit que si tout est déjà là.
    let mut lignes: Vec<String> = tous
        .iter()
        .take(MOTIFS)
        .map(|r| dates_fr(&r.to_string()))
        .collect();
    if tous.len() > MOTIFS {
        lignes.push(format!(
            "Et {}.",
            nombre(tous.len() - MOTIFS, "autre refus", "autres refus")
        ));
    }
    lignes
}

fn a_confirmer(a: &Apercu) -> usize {
    a.pieces
        .iter()
        .filter(|p| p.a_confirmer && !deja(a, p))
        .count()
}

/// Pièces nommées dans la confirmation de « Tout accepter » ; les suivantes sont comptées.
const NOMMEES: usize = 10;

fn question_tout(a: &Apercu) -> String {
    let pieces: Vec<String> = a
        .pieces
        .iter()
        .filter(|p| p.a_confirmer)
        .map(|p| format!("{} du {}", p.piece.piece, jour(p.piece.date)))
        .collect();
    let mut liste = pieces[..pieces.len().min(NOMMEES)].join(", ");
    if pieces.len() > NOMMEES {
        liste.push_str(&format!(" et {} de plus", chiffre(pieces.len() - NOMMEES)));
    }
    format!(
        "Accepter {} à ligne répétée ? Pièces concernées : {liste}.",
        pieces_dites(pieces.len())
    )
}

/// Ce que l'utilisateur doit encore faire avant d'importer.
fn a_faire(a: &Apercu) -> String {
    // Fichier déjà importé : il n'y a rien à préparer.
    if a.deja_importe.is_some() {
        return String::new();
    }
    let mut phrases = Vec::new();
    let comptes = a.comptes_sans_correspondance.len();
    if comptes > 0 {
        phrases.push(nombre(comptes, "compte", "comptes") + " à faire correspondre");
    }
    let journaux = a.journaux_absents.len();
    if journaux > 0 {
        phrases.push(nombre(journaux, "journal", "journaux") + " à faire correspondre");
    }
    let pieces = a_confirmer(a);
    if pieces > 0 {
        phrases.push(pieces_dites(pieces) + " à confirmer (une ligne répétée)");
    }
    if phrases.is_empty() {
        String::new()
    } else {
        format!("Reste : {}.", phrases.join(", "))
    }
}

/// Correspondances nommées dans la confirmation ; les suivantes sont comptées.
const APPLIQUEES: usize = 8;

/// Ce que ce fichier reprend d'une correspondance, choisie pour lui ou avant lui.
fn appliquees(a: &Apercu, c: &Correspondances) -> Vec<String> {
    let mut vues = BTreeSet::new();
    for p in a.pieces.iter().filter(|p| !deja(a, p)) {
        if let Some(j) = c.journaux.get(&p.piece.journal)
            && j.to_string() != p.piece.journal
        {
            vues.insert(format!("journal {} vers {j}", p.piece.journal));
        }
        for l in &p.piece.lignes {
            let cle = (l.compte.clone(), l.compte_tiers.clone());
            if let Some(n) = c.comptes.get(&cle) {
                let tiers = if cle.1.is_empty() {
                    String::new()
                } else {
                    format!(" tiers {}", cle.1)
                };
                vues.insert(format!("compte {}{tiers} vers {}", cle.0, n.as_str()));
            }
        }
    }
    vues.into_iter().rev().collect()
}

/// La confirmation dit ce qui s'écrit et ce qui est laissé de côté.
fn question(a: &Apercu, c: &Correspondances) -> String {
    let ecrites = a.pieces.iter().filter(|p| !deja(a, p)).count();
    let ignorees = a.pieces.len() - ecrites;
    let lignes: usize = a
        .pieces
        .iter()
        .filter(|p| !deja(a, p))
        .map(|p| p.lignes_ignorees)
        .sum();
    let mut texte = format!(
        "Importer {} ? {}",
        nombre(ecrites, "écriture", "écritures"),
        if ecrites > 1 {
            "Ces écritures seront validées et numérotées, sans pouvoir être modifiées ni \
             supprimées."
        } else {
            "Cette écriture sera validée et numérotée, sans pouvoir être modifiée ni supprimée."
        }
    );
    if ignorees > 0 {
        texte.push_str(&format!(
            " Déjà dans le dossier, {} : rien n'en sera réimporté.",
            pieces_dites(ignorees)
        ));
    }
    if lignes > 0 {
        texte.push_str(&format!(
            " {}.",
            nombre(
                lignes,
                "ligne déjà enregistrée sera aussi laissée de côté",
                "lignes déjà enregistrées seront aussi laissées de côté"
            )
        ));
    }
    let reprises = appliquees(a, c);
    if !reprises.is_empty() {
        let mut liste = reprises[..reprises.len().min(APPLIQUEES)].join(", ");
        if reprises.len() > APPLIQUEES {
            liste.push_str(&format!(
                " et {} de plus",
                chiffre(reprises.len() - APPLIQUEES)
            ));
        }
        texte.push_str(&format!(" Correspondances appliquées : {liste}."));
    }
    texte
}

fn compte_rendu(validees: &[EcritureValidee], a: &Apercu, nom: &str) -> Vec<String> {
    let mut phrases = vec![format!(
        "{}.",
        nombre(
            validees.len(),
            "écriture validée et numérotée",
            "écritures validées et numérotées"
        )
    )];
    let mut numeros: BTreeMap<(String, String), (u64, u64)> = BTreeMap::new();
    for e in validees {
        let r = e.reference();
        let bornes = numeros
            .entry((r.exercice.to_string(), r.journal.to_string()))
            .or_insert((r.numero, r.numero));
        *bornes = (bornes.0.min(r.numero), bornes.1.max(r.numero));
    }
    for ((exercice, journal), (premier, dernier)) in numeros {
        phrases.push(if premier == dernier {
            format!("Journal {journal}, exercice {exercice} : numéro {premier}.")
        } else {
            format!("Journal {journal}, exercice {exercice} : numéros {premier} à {dernier}.")
        });
    }
    let ignorees = a.pieces.len().saturating_sub(validees.len());
    if ignorees > 0 {
        phrases.push(format!(
            "Déjà dans le dossier, non réimporté : {}.",
            pieces_dites(ignorees)
        ));
    }
    let lignes: usize = a
        .pieces
        .iter()
        .filter(|p| !p.deja_presente)
        .map(|p| p.lignes_ignorees)
        .sum();
    if lignes > 0 {
        phrases.push(format!(
            "Déjà dans le dossier, laissé de côté : {}.",
            nombre(lignes, "ligne de règlement", "lignes de règlement")
        ));
    }
    phrases.push(format!(
        "Le fichier {nom} est gardé dans le dossier, avec son empreinte, comme pièce \
         justificative (article 22)."
    ));
    phrases
}

/// Tout ce que l'aperçu montre, préparé hors du fil de l'interface.
struct Presentation {
    pieces: Vec<PieceImportUi>,
    resume: String,
    totaux: String,
    motifs: Vec<String>,
    reste: String,
    question: String,
    question_tout: String,
    a_confirmer: usize,
}

fn presenter(a: &Apercu, c: &Correspondances) -> Presentation {
    let refusees = refusees(a);
    Presentation {
        pieces: a
            .pieces
            .iter()
            .map(|p| ligne_piece(a, p, &refusees))
            .collect(),
        resume: resume(a),
        totaux: totaux(a),
        motifs: motifs(a),
        reste: a_faire(a),
        question: question(a, c),
        question_tout: question_tout(a),
        a_confirmer: a_confirmer(a),
    }
}

/// Comptes et libellés affichés, journaux et droit de l'utilisateur.
fn referentiels(d: &Dossier, u: &Utilisateur) -> Result<Referentiels, compta_stockage::Erreur> {
    let comptes = d.comptes(u)?;
    let noms: BTreeMap<String, String> = compta_plan::libelles_affiches(
        comptes
            .iter()
            .map(|c| (c.numero.as_str(), c.libelle.as_str())),
    )
    .into_iter()
    .collect();
    Ok(Referentiels {
        journaux: d
            .journaux(u)?
            .into_iter()
            .map(|j| (j.code, j.libelle))
            .collect(),
        comptes: comptes
            .iter()
            .filter(|c| c.detail && !c.ferme)
            .map(|c| {
                let numero = c.numero.as_str();
                let nom = noms.get(numero).cloned().unwrap_or_default();
                (numero.to_string(), nom)
            })
            .collect(),
        peut_valider: u.role.autorise(Droit::Valider),
    })
}

fn source_compte((compte, tiers): &(String, String)) -> String {
    if tiers.is_empty() {
        format!("Compte {compte} du fichier")
    } else {
        format!("Compte {compte}, tiers {tiers}")
    }
}

fn ligne_compte(cle: &(String, String), saisi: &str, lus: &Referentiels) -> CompteImportUi {
    let nom = lus.comptes.get(saisi.trim());
    let suite = match nom {
        Some(nom) => nom.as_str(),
        None if saisi.trim().is_empty() => "Numéro d'un compte de détail du dossier.",
        None => "Ce n'est pas un compte de détail ouvert du dossier.",
    };
    CompteImportUi {
        source: source_compte(cle).into(),
        saisi: saisi.into(),
        suite: suite.into(),
        retenu: nom.is_some(),
    }
}

/// Envoie un travail au fil qui tient le dossier ; `suite` affiche sa réponse.
fn travailler<T: Send + 'static>(
    travail: impl FnOnce(&mut Dossier, &Utilisateur) -> T + Send + 'static,
    suite: impl FnOnce(&FenetrePrincipale, Option<T>) + Send + 'static,
) {
    let travail: Travail = Box::new(move |ouvert| {
        let resultat = ouvert.map(|(d, u)| travail(d, u));
        Box::new(move |f: &FenetrePrincipale| suite(f, resultat)) as Retour
    });
    etat(|e| {
        if let Some(envoi) = &e.envoi {
            // Fil arrêté : la fenêtre se ferme.
            let _ = envoi.send(Ordre::Travail(travail));
        }
    });
}

type Calcul = Result<(Apercu, Referentiels, Presentation), ErreurImport>;

/// Rend la main à l'écran si le travail panique avant de répondre : le retour,
/// lui, ne viendra pas.
fn garder(f: &FenetrePrincipale, panne: impl FnOnce(&FenetrePrincipale) + Send + 'static) -> Garde {
    let faible = f.as_weak();
    Garde::new(move || {
        // Fenêtre déjà fermée : rien à rendre.
        let _ = faible.upgrade_in_event_loop(move |f| panne(&f));
    })
}

/// Demande l'aperçu du fichier avec les correspondances du moment.
fn calculer(f: &FenetrePrincipale) {
    let Some((fichier, correspondances, tour, calcul)) = etat(|e| {
        let fichier = e.fichier.clone()?;
        e.calcul = e.calcul.wrapping_add(1);
        Some((fichier, e.correspondances.clone(), e.tour, e.calcul))
    }) else {
        return;
    };
    api(f).set_calcul(true);
    let garde = garder(f, move |f| {
        if etat(|e| (e.tour, e.calcul) == (tour, calcul)) {
            api(f).set_calcul(false);
            refuser(f, PANNE_APERCU.into());
        }
    });
    travailler(
        move |d, u| -> Calcul {
            let calculer = || {
                let lus = referentiels(d, u)?;
                let a = apercu(d, u, &fichier.nom, &fichier.octets, &correspondances)?;
                let p = presenter(&a, &correspondances);
                Ok((a, lus, p))
            };
            let resultat = calculer();
            garde.repondu();
            resultat
        },
        move |f, r| {
            if etat(|e| (e.tour, e.calcul) != (tour, calcul)) {
                return;
            }
            api(f).set_calcul(false);
            match r {
                Some(Ok((a, lus, p))) => montrer(f, a, lus, p),
                Some(Err(e)) => refuser(f, dates_fr(&e.to_string())),
                None => refuser(f, "Aucun dossier n'est ouvert.".into()),
            }
        },
    );
}

/// Le fichier ne donne pas d'aperçu : il est abandonné et le motif reste.
fn refuser(f: &FenetrePrincipale, motif: String) {
    let nom = etat(|e| e.fichier.take().map(|x| x.nom.clone()));
    etat(|e| e.apercu = None);
    let a = api(f);
    a.set_etape(VIDE);
    a.set_choisie(-1);
    let motif = motif.trim_end();
    a.set_erreur(match nom {
        Some(nom) => format!("{nom} : {motif}").into(),
        None => motif.into(),
    });
}

fn montrer(f: &FenetrePrincipale, a: Apercu, lus: Referentiels, p: Presentation) {
    let api = api(f);
    let nom = etat(|e| e.fichier.as_ref().map(|x| x.nom.clone())).unwrap_or_default();
    // Les lignes des correspondances ne changent pas de place : ce qui se tape reste.
    let (comptes, journaux) = etat(|e| {
        let avant = (e.comptes.len(), e.journaux.len());
        for cle in &a.comptes_sans_correspondance {
            if !e.comptes.contains(cle) {
                e.comptes.push(cle.clone());
            }
        }
        for code in &a.journaux_absents {
            if !e.journaux.contains(code) {
                e.journaux.push(code.clone());
            }
        }
        // Ce qui a été choisi pour un fichier précédent se montre et se reprend.
        for p in &a.pieces {
            let code = &p.piece.journal;
            if e.correspondances.journaux.contains_key(code) && !e.journaux.contains(code) {
                e.journaux.push(code.clone());
            }
            for l in &p.piece.lignes {
                let cle = (l.compte.clone(), l.compte_tiers.clone());
                if e.correspondances.comptes.contains_key(&cle) && !e.comptes.contains(&cle) {
                    e.comptes.push(cle);
                }
            }
        }
        if avant.0 != e.comptes.len() {
            let lignes = e
                .comptes
                .iter()
                .map(|cle| {
                    let saisi = e.correspondances.comptes.get(cle);
                    ligne_compte(cle, saisi.map_or("", |c| c.as_str()), &lus)
                })
                .collect::<Vec<_>>();
            e.modele_comptes = Rc::new(VecModel::from(lignes));
        }
        if avant.1 != e.journaux.len() {
            let lignes = e
                .journaux
                .iter()
                .map(|code| {
                    let retenu = e.correspondances.journaux.get(code);
                    let rang =
                        retenu.and_then(|r| lus.journaux.iter().position(|(code, _)| code == r));
                    JournalImportUi {
                        source: format!("Journal {code} du fichier").into(),
                        choix: rang.and_then(|r| i32::try_from(r + 1).ok()).unwrap_or(0),
                    }
                })
                .collect::<Vec<_>>();
            e.modele_journaux = Rc::new(VecModel::from(lignes));
        }
        (e.modele_comptes.clone(), e.modele_journaux.clone())
    });
    // Fichier déjà importé : rien à faire correspondre.
    if a.deja_importe.is_some() {
        api.set_comptes(ModelRc::default());
        api.set_journaux(ModelRc::default());
    }
    if a.deja_importe.is_none() && api.get_comptes() != ModelRc::from(comptes.clone()) {
        api.set_comptes(comptes.into());
    }
    let mut codes = vec![CHOISIR_JOURNAL.to_string()];
    codes.extend(lus.journaux.iter().map(|(c, l)| format!("{c} - {l}")));
    // La liste des journaux ne bouge que si le dossier a changé.
    let presents: Vec<String> = api.get_journaux_dossier().iter().map(Into::into).collect();
    if presents != codes {
        api.set_journaux_dossier(textes(codes));
    }
    if a.deja_importe.is_none() && api.get_journaux() != ModelRc::from(journaux.clone()) {
        api.set_journaux(journaux.into());
    }

    api.set_fichier(format!("Fichier : {nom}").into());
    api.set_resume(p.resume.into());
    api.set_totaux(p.totaux.into());
    let raison = if !lus.peut_valider {
        "Votre rôle ne permet pas de valider des écritures.".to_string()
    } else if a.importable() {
        String::new()
    } else {
        p.motifs.first().cloned().unwrap_or_else(|| p.reste.clone())
    };
    api.set_peut_importer(raison.is_empty());
    api.set_raison(raison.into());
    api.set_empechements(textes(p.motifs));
    api.set_reste(p.reste.into());
    api.set_a_confirmer(i32::try_from(p.a_confirmer).unwrap_or(i32::MAX));
    api.set_question(p.question.into());
    api.set_question_tout(p.question_tout.into());

    let lignes = p.pieces;
    // Les lignes changées seulement : la liste garde sa place.
    let presentes = api.get_pieces();
    if presentes.row_count() == lignes.len() {
        for (i, ligne) in lignes.into_iter().enumerate() {
            if presentes.row_data(i).as_ref() != Some(&ligne) {
                presentes.set_row_data(i, ligne);
            }
        }
    } else {
        api.set_pieces(modele(lignes));
    }
    etat(|e| {
        e.apercu = Some(a);
        e.lus = lus;
    });
    api.set_etape(APERCU);
    detailler(f, api.get_choisie());
}

/// Montre à côté de la liste la pièce de ce rang ; hors de la liste, rien.
fn detailler(f: &FenetrePrincipale, rang: i32) {
    let api = api(f);
    let detail = etat(|e| {
        let a = e.apercu.as_ref()?;
        let p = a.pieces.get(usize::try_from(rang).ok()?)?;
        let mut infos = vec![
            p.piece.libelle.clone(),
            format!(
                "Date de la pièce : {}. Journal du fichier : {}.",
                jour(p.piece.date),
                p.piece.journal
            ),
        ];
        if let Some(d) = p.date_enregistrement.filter(|d| *d != p.piece.date) {
            infos.push(format!(
                "Période close : enregistrement au {} (article 22).",
                jour(d)
            ));
        }
        infos.push(ligne_piece(a, p, &refusees(a)).etat.into());
        if let Some(premiere) = p.piece.lignes.first() {
            infos.extend(
                a.refus
                    .iter()
                    .filter(|r| r.ligne == Some(premiere.ligne))
                    .map(|r| dates_fr(&r.to_string())),
            );
        }
        if p.lignes_repetees {
            infos.push("Une même ligne revient dans cette pièce : vérifiez-la.".into());
        }
        let lignes = p
            .piece
            .lignes
            .iter()
            .map(|l| {
                let cle = (l.compte.clone(), l.compte_tiers.clone());
                let retenu = e
                    .correspondances
                    .comptes
                    .get(&cle)
                    .map(|c| c.as_str())
                    .or_else(|| l.compte_tiers.is_empty().then_some(l.compte.as_str()))
                    .and_then(|n| e.lus.comptes.get_key_value(n));
                let compte = match retenu {
                    Some((n, nom)) if *n == l.compte && l.compte_tiers.is_empty() => {
                        format!("{n} {nom}")
                    }
                    Some((n, nom)) => format!("{} vers {n} {nom}", source_compte(&cle)),
                    None => format!("{}, à faire correspondre", source_compte(&cle)),
                };
                LigneImportUi {
                    ligne: format!("Ligne {}", l.ligne).into(),
                    compte: compte.into(),
                    debit: case(l.debit).into(),
                    credit: case(l.credit).into(),
                }
            })
            .collect::<Vec<_>>();
        Some((
            p.piece.piece.clone(),
            infos,
            lignes,
            p.a_confirmer && !deja(a, p),
        ))
    });
    let Some((titre, infos, lignes, confirmable)) = detail else {
        api.set_choisie(-1);
        return;
    };
    api.set_detail_titre(format!("Pièce {titre}").into());
    api.set_detail_infos(textes(infos));
    api.set_detail_lignes(modele(lignes));
    api.set_detail_confirmable(confirmable);
    api.set_choisie(rang);
}

/// Confirme les pièces à ligne répétée de ces rangs (toutes : `None`).
fn confirmer(f: &FenetrePrincipale, rang: Option<usize>) {
    if api(f).get_calcul() || api(f).get_etape() != APERCU {
        return;
    }
    let change = etat(|e| {
        let Some(a) = &e.apercu else { return false };
        let cles: Vec<_> = a
            .pieces
            .iter()
            .enumerate()
            .filter(|(i, p)| p.a_confirmer && rang.is_none_or(|r| r == *i))
            .map(|(_, p)| p.piece.cle())
            .collect();
        let change = !cles.is_empty();
        e.correspondances.pieces_confirmees.extend(cles);
        change
    });
    if change {
        api(f).set_erreur("".into());
        calculer(f);
    }
}

fn associer_compte(f: &FenetrePrincipale, rang: usize, texte: &str) {
    if api(f).get_etape() != APERCU {
        return;
    }
    let (change, ligne, lignes) = etat(|e| {
        let Some(cle) = e.comptes.get(rang).cloned() else {
            return (false, None, e.modele_comptes.clone());
        };
        let retenu = e
            .lus
            .comptes
            .contains_key(texte.trim())
            .then(|| NumeroCompte::nouveau(texte.trim()).ok())
            .flatten();
        let change = e.correspondances.comptes.get(&cle) != retenu.as_ref();
        if change {
            // Une pièce confirmée dont un compte change se revérifie.
            e.correspondances
                .pieces_confirmees
                .retain(|k| !k.3.iter().any(|l| l.0 == cle.0 && l.1 == cle.1));
        }
        match retenu {
            Some(c) => e.correspondances.comptes.insert(cle.clone(), c),
            None => e.correspondances.comptes.remove(&cle),
        };
        let ligne = ligne_compte(&cle, texte, &e.lus);
        (change, Some(ligne), e.modele_comptes.clone())
    });
    if let Some(ligne) = ligne {
        lignes.set_row_data(rang, ligne);
    }
    if change {
        api(f).set_erreur("".into());
        calculer(f);
    }
}

/// `choix` : 0 aucun, sinon rang + 1 du journal du dossier.
fn associer_journal(f: &FenetrePrincipale, rang: usize, choix: i32) {
    if api(f).get_etape() != APERCU {
        return;
    }
    let (ligne, lignes) = etat(|e| {
        let Some(source) = e.journaux.get(rang).cloned() else {
            return (None, e.modele_journaux.clone());
        };
        let journal = usize::try_from(choix - 1)
            .ok()
            .and_then(|i| e.lus.journaux.get(i))
            .map(|(c, _)| c.clone());
        match journal {
            Some(j) => e.correspondances.journaux.insert(source.clone(), j),
            None => e.correspondances.journaux.remove(&source),
        };
        let ligne = JournalImportUi {
            source: format!("Journal {source} du fichier").into(),
            choix,
        };
        (Some(ligne), e.modele_journaux.clone())
    });
    if let Some(ligne) = ligne {
        lignes.set_row_data(rang, ligne);
        api(f).set_erreur("".into());
        calculer(f);
    }
}

/// Boîte de Windows. Sous le pilote d'essai, aucune ne s'ouvre : la réponse
/// vient de `COMPTA_ESSAI_CHOIX`.
fn choisir(f: &FenetrePrincipale) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if std::env::var_os("COMPTA_ESSAI_PILOTE").is_some() {
        return std::env::var_os("COMPTA_ESSAI_CHOIX").map(PathBuf::from);
    }
    rfd::FileDialog::new()
        .set_parent(&f.window().window_handle())
        .set_title("Choisir le journal exporté par Kadenz")
        .add_filter("Fichiers CSV", &["csv"])
        .pick_file()
}

fn lire(chemin: &std::path::Path) -> Result<Fichier, String> {
    let nom = chemin
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match std::fs::read(chemin) {
        Ok(octets) => Ok(Fichier { nom, octets }),
        Err(e) => Err(format!("Le fichier {nom} n'a pas pu être lu : {e}.")),
    }
}

/// Vide l'aperçu et le compte rendu : rien d'un autre fichier ne reste, sauf,
/// avec `garder`, les correspondances déjà choisies dans ce dossier.
fn vider(f: &FenetrePrincipale, garder: bool) {
    etat(|e| {
        let mut correspondances = Correspondances::default();
        if garder {
            correspondances = std::mem::take(&mut e.correspondances);
            correspondances.pieces_confirmees.clear();
        }
        e.arret.store(true, Ordering::Relaxed);
        let envoi = e.envoi.take();
        let tour = e.tour.wrapping_add(1);
        *e = Etat {
            envoi,
            tour,
            correspondances,
            ..Etat::default()
        };
    });
    let a = api(f);
    a.set_etape(VIDE);
    a.set_choisie(-1);
    a.set_defile(0.0);
    a.set_calcul(false);
    a.set_peut_importer(false);
    a.set_a_confirmer(0);
    a.set_annulation(false);
    a.set_question_tout("".into());
    for vide in [
        ImportKadenzApi::set_fichier,
        ImportKadenzApi::set_erreur,
        ImportKadenzApi::set_resume,
        ImportKadenzApi::set_totaux,
        ImportKadenzApi::set_reste,
        ImportKadenzApi::set_raison,
        ImportKadenzApi::set_question,
        ImportKadenzApi::set_avancement,
        ImportKadenzApi::set_detail_titre,
    ] {
        vide(&a, SharedString::default());
    }
    a.set_empechements(ModelRc::default());
    a.set_pieces(ModelRc::default());
    a.set_comptes(ModelRc::default());
    a.set_journaux(ModelRc::default());
    a.set_journaux_dossier(ModelRc::default());
    a.set_compte_rendu(ModelRc::default());
    a.set_detail_infos(ModelRc::default());
    a.set_detail_lignes(ModelRc::default());
}

fn parcourir(f: &FenetrePrincipale) {
    if matches!(api(f).get_etape(), LECTURE | IMPORT) {
        return;
    }
    // Choix abandonné : rien ne change.
    let Some(chemin) = choisir(f) else { return };
    vider(f, true);
    let tour = etat(|e| e.tour);
    api(f).set_etape(LECTURE);
    let faible: Weak<FenetrePrincipale> = f.as_weak();
    std::thread::spawn(move || {
        let lu = lire(&chemin);
        // Boucle finie : la fenêtre se ferme.
        let _ = faible.upgrade_in_event_loop(move |f| {
            if etat(|e| e.tour != tour) {
                return;
            }
            match lu {
                Ok(fichier) => {
                    etat(|e| e.fichier = Some(Arc::new(fichier)));
                    calculer(&f);
                }
                Err(e) => refuser(&f, e),
            }
        });
    });
}

fn lancer(f: &FenetrePrincipale) {
    let a = api(f);
    if a.get_etape() != APERCU || a.get_calcul() || !a.get_peut_importer() {
        return;
    }
    // Un autre travail du dossier est en cours.
    if f.global::<SessionApi>().get_occupe() {
        return;
    }
    let Some((fichier, correspondances, arret, tour, vu)) = etat(|e| {
        e.arret.store(false, Ordering::Relaxed);
        Some((
            e.fichier.clone()?,
            e.correspondances.clone(),
            e.arret.clone(),
            e.tour,
            e.apercu.clone()?,
        ))
    }) else {
        return;
    };
    // Jusqu'au compte rendu, le dossier ne se quitte pas.
    f.global::<SessionApi>().set_occupe(true);
    a.set_annulation(false);
    a.set_etape(IMPORT);
    a.set_choisie(-1);
    a.set_erreur("".into());
    a.set_avancement("Import en cours...".into());
    let faible = f.as_weak();
    let nom = fichier.nom.clone();
    let demande = arret.clone();
    // Ce total distingue l'avancement de l'import de celui de la relecture du
    // registre, qui passe par le même rappel.
    let attendues = vu.pieces.iter().filter(|p| !p.deja_presente).count() as u64;
    let garde = garder(f, move |f| {
        if etat(|e| e.tour == tour) {
            refuser(f, PANNE_IMPORT.into());
        }
    });
    travailler(
        move |d, u| {
            let avancement = move |fait: u64, total: u64| {
                if fait.is_multiple_of(20) {
                    let _ = faible.upgrade_in_event_loop(move |f| {
                        let a = api(&f);
                        if a.get_etape() == IMPORT && !a.get_annulation() {
                            a.set_avancement(
                                format!(
                                    "{} : {} sur {}.",
                                    if total == attendues {
                                        "Import en cours"
                                    } else {
                                        "Vérification du registre"
                                    },
                                    chiffre(usize::try_from(fait).unwrap_or(0)),
                                    chiffre(usize::try_from(total).unwrap_or(0))
                                )
                                .into(),
                            );
                        }
                    });
                }
            };
            let suivi = Suivi {
                arret: Some(&arret),
                avancement: Some(&avancement),
            };
            let resultat = importer(
                d,
                u,
                &fichier.nom,
                &fichier.octets,
                &correspondances,
                &suivi,
            );
            garde.repondu();
            resultat
        },
        move |f, r| {
            if etat(|e| e.tour != tour) {
                return;
            }
            let a = api(f);
            f.global::<SessionApi>().set_occupe(false);
            match r {
                Some(Ok(validees)) => {
                    let mut phrases = compte_rendu(&validees, &vu, &nom);
                    if demande.load(Ordering::Relaxed) {
                        phrases.insert(
                            0,
                            "L'annulation est arrivée trop tard : l'import est enregistré.".into(),
                        );
                    }
                    a.set_compte_rendu(textes(phrases));
                    etat(|e| {
                        e.fichier = None;
                        e.apercu = None;
                    });
                    a.set_etape(FINI);
                }
                Some(Err(e)) => {
                    a.set_etape(APERCU);
                    a.set_erreur(dates_fr(e.to_string().trim_end()).into());
                    // Le dossier a pu changer : l'aperçu est refait.
                    calculer(f);
                }
                None => refuser(f, "Aucun dossier n'est ouvert.".into()),
            }
        },
    );
}

/// Pendant un import, la fenêtre ne se ferme pas : on attend le compte rendu.
pub(crate) fn retenir(f: &FenetrePrincipale) -> bool {
    let a = api(f);
    // Après une panne, la session n'est plus occupée : la fenêtre se ferme.
    if a.get_etape() != IMPORT || !f.global::<SessionApi>().get_occupe() {
        return false;
    }
    if !a.get_annulation() {
        a.set_avancement("Import en cours : attendez le compte rendu, ou annulez.".into());
    }
    f.set_page(Page::ImportKadenz);
    true
}

pub(crate) fn installer(fenetre: &FenetrePrincipale, envoi: Sender<Ordre>) {
    etat(|e| e.envoi = Some(envoi));
    let a = api(fenetre);
    let geste = |action: fn(&FenetrePrincipale)| {
        let w = fenetre.as_weak();
        move || {
            if let Some(f) = w.upgrade() {
                action(&f);
            }
        }
    };
    a.on_parcourir(geste(parcourir));
    a.on_actualiser(geste(|f| {
        if api(f).get_etape() == APERCU {
            calculer(f);
        }
    }));
    a.on_tout_accepter(geste(|f| confirmer(f, None)));
    a.on_importer(geste(lancer));
    a.on_annuler(geste(|f| {
        etat(|e| e.arret.store(true, Ordering::Relaxed));
        api(f).set_annulation(true);
        api(f).set_avancement("Annulation demandée...".into());
    }));
    a.on_oublier(geste(|f| vider(f, false)));
    let w = fenetre.as_weak();
    a.on_confirmer(move |rang| {
        if let (Some(f), Ok(rang)) = (w.upgrade(), usize::try_from(rang)) {
            confirmer(&f, Some(rang));
        }
    });
    let w = fenetre.as_weak();
    a.on_ouvrir(move |rang| {
        if let Some(f) = w.upgrade() {
            detailler(&f, rang);
        }
    });
    let w = fenetre.as_weak();
    a.on_associer_compte(move |rang, texte| {
        if let (Some(f), Ok(rang)) = (w.upgrade(), usize::try_from(rang)) {
            associer_compte(&f, rang, &texte);
        }
    });
    let w = fenetre.as_weak();
    a.on_associer_journal(move |rang, choix| {
        if let (Some(f), Ok(rang)) = (w.upgrade(), usize::try_from(rang)) {
            associer_journal(&f, rang, choix);
        }
    });
}

#[cfg(test)]
#[path = "import_kadenz_essais.rs"]
mod essais;
