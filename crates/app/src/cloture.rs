//! Écran Clôture : contrôles avec leur état et un lien vers ce qui bloque, clôture
//! informatique d'un mois, clôture d'exercice et à-nouveaux, alerte de
//! l'article 22. Aucune règle ici : tout vient de compta-stockage et
//! compta-domaine, lu et écrit par le fil de travail.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use chrono::{Datelike, NaiveDate};
use compta_domaine::tableau_de_bord::{EcheanceCloture, EtatEcheance, echeance_cloture};
use compta_domaine::{Calendrier, CodeExercice, Exercice, Periode};
use compta_stockage::{
    Controle, Dossier, Droit, EcartHorloge, Nature, Resultat, Suivi, Utilisateur,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::session::{Lecteur, Ordre};
use crate::{ClotureApi, ControleUi, FenetrePrincipale, MoisUi, Page};

pub(crate) const MOIS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

pub(crate) const FERME: &str = "Aucun dossier n'est ouvert.";

/// Un refus de relecture s'ajoute au message déjà là, sans l'écraser.
pub(crate) fn avec_refus(deja: &str, refus: &str) -> String {
    if deja.is_empty() || deja == refus {
        refus.into()
    } else {
        format!("{deja} {refus}")
    }
}

pub(crate) const SANS_REPONSE: &str = "Le travail n'a pas répondu : l'enregistrement a pu aboutir ou non. Vérifiez avant de recommencer.";

/// Se déclenche si le travail est abandonné ou panique avant d'avoir répondu.
pub(crate) struct Garde(Option<Box<dyn FnOnce() + Send>>);

impl Garde {
    pub(crate) fn new(sans_reponse: impl FnOnce() + Send + 'static) -> Self {
        Garde(Some(Box::new(sans_reponse)))
    }

    pub(crate) fn repondu(mut self) {
        self.0 = None;
    }
}

impl Drop for Garde {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

pub(crate) fn jour(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

pub(crate) fn mois(annee: i32, mois: u32) -> String {
    let nom = MOIS
        .get(mois.saturating_sub(1) as usize)
        .copied()
        .unwrap_or_default();
    format!("{nom} {annee}")
}

fn mois_de(periode: &Periode) -> String {
    mois(periode.debut.year(), periode.debut.month())
}

/// « de mars 2027 », « d'avril 2027 ».
fn de(mot: &str) -> String {
    if mot.starts_with(['a', 'o']) {
        format!("d'{mot}")
    } else {
        format!("de {mot}")
    }
}

// Lecture de la base, sur le fil de travail.

/// Ce qui se lit dans le dossier pour montrer l'écran.
pub(crate) struct Lu {
    peut_cloturer: bool,
    peut_parametrer: bool,
    peut_saisir: bool,
    calendrier: Calendrier,
    /// Dates de valeur des brouillards.
    brouillards: Vec<Option<NaiveDate>>,
    mensuels: Vec<Controle>,
    /// Absents tant que l'onglet Exercice n'est pas demandé.
    exercice: Option<Vec<Controle>>,
    /// Ce qui ferait refuser le report des à-nouveaux de l'exercice précédent.
    report: Vec<Controle>,
    echeance: Option<EcheanceCloture>,
    /// Horloge peut-être avancée : à dire avant de clore.
    ecart: Option<EcartHorloge>,
    /// Entreprise individuelle avec un résultat à virer au 103 : l'exercice, et
    /// ce qui empêche de proposer l'écriture (vide : elle se propose).
    affectation: Option<(CodeExercice, String)>,
}

pub(crate) fn lire(
    d: &Dossier,
    u: &Utilisateur,
    aujourd_hui: NaiveDate,
    avec_exercice: bool,
) -> Resultat<Lu> {
    let calendrier = d.calendrier(u)?;
    let total = d.brouillons(u, 0, 0)?.total;
    let brouillards = d
        .brouillons(u, 0, total)?
        .lignes
        .into_iter()
        .map(|(_, b)| b.date_valeur)
        .collect();
    let mensuels = d.controles_cloture_mensuelle(u, aujourd_hui)?;
    let exercice = match calendrier.exercice_a_clore() {
        Some(e) if avec_exercice => {
            let mut controles = d.controles_cloture_exercice(u, e.code(), aujourd_hui)?;
            controles.extend(a_ventiler(d, u, e.code()));
            Some(controles)
        }
        _ => None,
    };
    let precedent = calendrier.exercice_a_clore().and_then(|c| {
        calendrier
            .exercices()
            .iter()
            .rev()
            .find(|e| e.fin() < c.debut())
    });
    let report = match precedent {
        Some(p) if avec_exercice => d.controles_report_a_nouveaux(u, p.code())?,
        _ => Vec::new(),
    };
    let affectation = match calendrier.exercice_a_clore() {
        Some(e) if avec_exercice => match d.affectation_proposee(u, e.code()) {
            Ok(None) => None,
            Ok(Some(_)) => Some((e.code().clone(), String::new())),
            Err(refus) => Some((e.code().clone(), refus.to_string())),
        },
        _ => None,
    };
    Ok(Lu {
        affectation,
        report,
        peut_cloturer: u.role.autorise(Droit::Cloturer),
        peut_parametrer: u.role.autorise(Droit::Parametrer),
        peut_saisir: u.role.autorise(Droit::Saisir),
        echeance: echeance_cloture(&calendrier, aujourd_hui),
        ecart: d.ecart_horloge(u, aujourd_hui)?,
        calendrier,
        brouillards,
        mensuels,
        exercice,
    })
}

/// Avertissement du Système minimal, sans blocage.
fn a_ventiler(d: &Dossier, u: &Utilisateur, code: &CodeExercice) -> Option<Controle> {
    let message = match crate::etats::restant_a_ventiler(d, u, code) {
        Ok(0) => return None,
        Ok(n) => format!(
            "{n} écriture(s) de trésorerie restent à ventiler : le résultat de l'exercice \
             n'est pas calculé. Après la clôture, chacune pourra encore être ventilée une \
             fois, puis plus modifiée."
        ),
        Err(_) => "La ventilation des écritures n'a pas pu être vérifiée.".into(),
    };
    Some(Controle {
        nature: Nature::AVentiler,
        bloquant: false,
        message,
    })
}

// Présentation.

/// État d'un contrôle à l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Etat {
    Conforme,
    Bloque,
    ARevoir,
    NonVerifie,
}

/// Où mène le lien d'un contrôle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lien {
    Aucun,
    Brouillard,
    Balance,
    Periodes,
    Saisie,
    Journaux,
    /// Les écritures encore à ventiler, au système minimal de trésorerie.
    Ventiler,
}

impl Lien {
    fn code(self) -> i32 {
        self as i32
    }

    fn texte(self) -> &'static str {
        match self {
            Lien::Aucun => "",
            Lien::Brouillard => "Voir le brouillard",
            Lien::Balance => "Voir la balance",
            Lien::Periodes => "Voir les périodes",
            Lien::Saisie => "Saisir une écriture",
            Lien::Journaux => "Voir les journaux",
            Lien::Ventiler => "Voir les écritures à ventiler",
        }
    }
}

pub(crate) struct Point {
    nature: Nature,
    libelle: &'static str,
    etat: Etat,
    message: String,
    lien: Lien,
}

type Attendu = (Nature, &'static str, Lien);

const MENSUELS: [Attendu; 2] = [
    (
        Nature::PeriodeNonTerminee,
        "La période est terminée",
        Lien::Aucun,
    ),
    (
        Nature::Brouillards,
        "Aucun brouillard à valider jusqu'à la fin de la période",
        Lien::Brouillard,
    ),
];

const ANNUELS: [Attendu; 15] = [
    (
        Nature::ExercicesPrecedents,
        "Les exercices précédents sont clos",
        Lien::Periodes,
    ),
    (
        Nature::MoisOuverts,
        "Les mois qui précèdent le dernier sont clos",
        Lien::Periodes,
    ),
    (
        Nature::PeriodeNonTerminee,
        "L'exercice est terminé",
        Lien::Aucun,
    ),
    (
        Nature::Brouillards,
        "Aucun brouillard à valider jusqu'à la fin de l'exercice",
        Lien::Brouillard,
    ),
    (
        Nature::BrouillardsSansDate,
        "Tous les brouillards ont une date de valeur",
        Lien::Brouillard,
    ),
    (
        Nature::ExerciceSuivant,
        "L'exercice suivant existe",
        Lien::Aucun,
    ),
    (
        Nature::SuivantClos,
        "L'exercice suivant n'a aucune période close",
        Lien::Periodes,
    ),
    (
        Nature::Ouverture,
        "Le bilan d'ouverture est le bilan de clôture précédent (article 34)",
        Lien::Journaux,
    ),
    (
        Nature::OuvertureDoublee,
        "Le report ne doublerait pas une ouverture déjà saisie",
        Lien::Journaux,
    ),
    (
        Nature::BrouillardsANouveaux,
        "Aucun brouillard d'à-nouveaux n'attend dans l'exercice suivant",
        Lien::Brouillard,
    ),
    (
        Nature::Comptes,
        "Les comptes à reporter sont ouverts et imputables",
        Lien::Balance,
    ),
    (Nature::Classe9, "Comptes de la classe 9", Lien::Balance),
    (
        Nature::ASolder,
        "Les virements internes et comptes de liaison sont soldés",
        Lien::Balance,
    ),
    (
        Nature::Affectation,
        "Le résultat antérieur est affecté",
        Lien::Saisie,
    ),
    (
        Nature::Chaine,
        "La chaîne des écritures est intacte",
        Lien::Aucun,
    ),
];

/// Les contrôles qui ne disent rien tant que l'exercice suivant n'existe pas.
const APRES_SUIVANT: [Nature; 3] = [
    Nature::SuivantClos,
    Nature::OuvertureDoublee,
    Nature::BrouillardsANouveaux,
];

/// La liste fixe des points, chacun avec ce que le stockage en a relevé.
fn points(liste: &[Attendu], releves: &[Controle]) -> Vec<Point> {
    // Calendrier : le stockage s'est arrêté là, rien d'autre n'a été vérifié.
    let arrete = releves.iter().find(|c| c.nature == Nature::Calendrier);
    let sans_suivant = releves.iter().any(|c| c.nature == Nature::ExerciceSuivant);
    let mut points: Vec<Point> = liste
        .iter()
        .map(|&(nature, libelle, lien)| {
            let siens: Vec<&Controle> = releves.iter().filter(|c| c.nature == nature).collect();
            let etat = if siens.iter().any(|c| c.bloquant) {
                Etat::Bloque
            } else if !siens.is_empty() {
                Etat::ARevoir
            } else if arrete.is_some() || (sans_suivant && APRES_SUIVANT.contains(&nature)) {
                Etat::NonVerifie
            } else {
                Etat::Conforme
            };
            Point {
                nature,
                libelle,
                etat,
                message: siens
                    .iter()
                    .map(|c| c.message.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                lien: if siens.is_empty() { Lien::Aucun } else { lien },
            }
        })
        .collect();
    // Propre au Système minimal : montré seulement s'il y a quelque chose.
    if let Some(c) = releves.iter().find(|c| c.nature == Nature::AVentiler) {
        points.push(Point {
            nature: c.nature,
            libelle: "Les écritures de trésorerie sont ventilées",
            etat: Etat::ARevoir,
            message: c.message.clone(),
            lien: Lien::Ventiler,
        });
    }
    if let Some(c) = arrete {
        points.insert(
            0,
            Point {
                nature: Nature::Calendrier,
                libelle: "Un mois reste à clore",
                etat: Etat::Bloque,
                message: c.message.clone(),
                lien: Lien::Aucun,
            },
        );
    }
    points
}

/// Alerte de l'article 22 : une seule date en tête, la plus proche, les deux
/// lectures au survol, et s'il faut la marquer. Elle n'empêche rien.
fn alerte(e: &EcheanceCloture) -> (String, String, bool) {
    let periode = de(&mois(e.debut_periode.year(), e.debut_periode.month()));
    let proche = jour(e.limite_de_date_a_date.min(e.limite_trimestre_civil));
    let detail = format!(
        "Deux lectures du délai : {} de date à date, {} en trimestres civils.",
        jour(e.limite_de_date_a_date),
        jour(e.limite_trimestre_civil)
    );
    let tete = format!("Article 22 : la clôture informatique du mois {periode}");
    let (suite, grave) = match e.etat {
        EtatEcheance::Lointaine => (format!("est à faire au plus tard le {proche}."), false),
        EtatEcheance::Approche => (format!("approche de sa date limite, le {proche}."), true),
        EtatEcheance::DepasseeSelonUneLecture => (
            format!("a passé sa date limite du {proche}, selon une des deux lectures."),
            true,
        ),
        EtatEcheance::Depassee => (format!("a passé sa date limite du {proche}."), true),
    };
    (format!("{tete} {suite}"), detail, grave)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LigneMois {
    exercice: String,
    periode: String,
    close: bool,
    prochain: bool,
    brouillards: usize,
}

/// Ce que le fil de l'interface garde et montre. Les cibles des gestes sont
/// celles que les questions de confirmation nomment.
#[derive(Default)]
pub(crate) struct Vue {
    titre_exercice: String,
    mois: Vec<LigneMois>,
    controles_mois: Vec<Point>,
    controles_exercice: Vec<Point>,
    alerte: String,
    alerte_detail: String,
    alerte_grave: bool,
    a_clore: Option<NaiveDate>,
    texte_mois: String,
    raison_mois: String,
    question_mois: String,
    code_exercice: Option<CodeExercice>,
    texte_exercice: String,
    raison_exercice: String,
    question_exercice: String,
    annee_a_creer: Option<i32>,
    raison_creer: String,
    question_creer: String,
    a_reporter: Option<CodeExercice>,
    raison_reporter: String,
    question_reporter: String,
    a_affecter: Option<CodeExercice>,
    raison_affecter: String,
    /// Celui que les deux confirmations de clôture annoncent.
    ecart: Option<EcartHorloge>,
    encart: Vec<String>,
}

/// L'encart des confirmations de clôture quand l'horloge paraît avancée :
/// intertitre, les deux dates, puis quoi faire.
fn avertir_horloge(e: &EcartHorloge) -> Vec<String> {
    let (apres, poste) = if e.reprise == e.date_du_poste {
        ("Date du poste", String::new())
    } else {
        (
            "Opération après l'écart",
            format!(", le {}", jour(e.date_du_poste)),
        )
    };
    vec![
        "Écart de plus de 31 jours".into(),
        format!("Opération avant l'écart : {}", jour(e.derniere_operation)),
        format!("{apres} : {}", jour(e.reprise)),
        format!(
            "Vérifiez la date du poste{poste}. Votre confirmation sera inscrite au journal d'audit."
        ),
    ]
}

fn refus_de_droit(droit: bool, geste: &str) -> Option<String> {
    (!droit).then(|| format!("Votre rôle ne permet pas de {geste}."))
}

/// La bulle tient sur une ligne : le détail est déjà dans la liste.
fn raison(points: &[Point]) -> Option<String> {
    match points.iter().filter(|p| p.etat == Etat::Bloque).count() {
        0 => None,
        1 => Some("1 point bloque : voir la liste.".into()),
        n => Some(format!("{n} points bloquent : voir la liste.")),
    }
}

/// Exercice à clore, sa première période ouverte, et si c'est la dernière.
fn periode_ouverte(calendrier: &Calendrier) -> Option<(&Exercice, Periode, bool)> {
    let exercice = calendrier.exercice_a_clore()?;
    let periodes = exercice.periodes();
    let rang = periodes.iter().position(|p| !p.close)?;
    Some((exercice, periodes[rang], rang + 1 == periodes.len()))
}

pub(crate) fn presenter(lu: &Lu) -> Vue {
    let mut vue = Vue::default();
    let ouverte = periode_ouverte(&lu.calendrier);
    for exercice in lu.calendrier.exercices() {
        for periode in exercice.periodes() {
            vue.mois.push(LigneMois {
                exercice: exercice.code().to_string(),
                periode: mois_de(&periode),
                close: periode.close,
                prochain: ouverte.is_some_and(|(_, p, _)| p.debut == periode.debut),
                brouillards: lu
                    .brouillards
                    .iter()
                    .flatten()
                    .filter(|d| periode.debut <= **d && **d <= periode.fin)
                    .count(),
            });
        }
    }
    if let Some(e) = &lu.echeance {
        (vue.alerte, vue.alerte_detail, vue.alerte_grave) = alerte(e);
    }

    // Clôture informatique d'un mois.
    vue.texte_mois = "Clôturer le mois".into();
    let droit_mois = refus_de_droit(lu.peut_cloturer, "clôturer");
    match ouverte {
        None => vue.raison_mois = "Tous les exercices sont clos.".into(),
        Some((_, _, true)) => {
            vue.raison_mois = droit_mois.unwrap_or_else(|| {
                "Le dernier mois d'un exercice se ferme par la clôture de l'exercice (onglet Exercice)."
                    .into()
            });
        }
        Some((_, periode, false)) => {
            vue.controles_mois = points(&MENSUELS, &lu.mensuels);
            vue.a_clore = Some(periode.debut);
            vue.raison_mois = droit_mois
                .or_else(|| raison(&vue.controles_mois))
                .unwrap_or_default();
            let nom = mois_de(&periode);
            vue.texte_mois = format!("Clôturer {nom}");
            vue.question_mois = format!(
                "Clôturer le mois {} ? Plus aucune écriture ne s'y enregistrera : une opération datée de ce mois ira au premier jour de la période ouverte, avec sa date de valeur. Cette clôture ne se défait pas.",
                de(&nom)
            );
        }
    }

    // Clôture de l'exercice.
    let exercices = lu.calendrier.exercices();
    let courant = lu.calendrier.exercice_a_clore();
    let suivant = courant.and_then(|c| exercices.iter().find(|e| c.fin() < e.debut()));
    vue.texte_exercice = "Clôturer l'exercice".into();
    match courant {
        None => {
            vue.titre_exercice = "Tous les exercices sont clos.".into();
            vue.raison_exercice = vue.titre_exercice.clone();
        }
        Some(e) => {
            let code = e.code();
            vue.titre_exercice = format!(
                "Exercice {code}, du {} au {}",
                jour(e.debut()),
                jour(e.fin())
            );
            vue.texte_exercice = format!("Clôturer l'exercice {code}");
            vue.code_exercice = Some(code.clone());
            if let Some(releves) = &lu.exercice {
                vue.controles_exercice = points(&ANNUELS, releves);
            }
            vue.raison_exercice = refus_de_droit(lu.peut_cloturer, "clôturer")
                .or_else(|| lu.exercice.is_none().then(|| "Contrôles en cours.".into()))
                .or_else(|| raison(&vue.controles_exercice))
                .unwrap_or_default();
            let report = match suivant {
                Some(s) => format!(
                    "Les à-nouveaux seront enregistrés au {} dans l'exercice {}, le",
                    jour(s.debut()),
                    s.code()
                ),
                None => "Le".into(),
            };
            vue.question_exercice = format!(
                "Clôturer l'exercice {code} ? {report} dernier mois sera fermé et le résultat restera au compte 131 ou 139 jusqu'à son affectation. Cette clôture ne se défait pas."
            );
        }
    }

    // Exercice suivant à créer.
    if let Some(dernier) = exercices.last()
        && suivant.is_none()
    {
        let annee = dernier.fin().year() + 1;
        vue.annee_a_creer = Some(annee);
        vue.raison_creer =
            refus_de_droit(lu.peut_parametrer, "créer un exercice").unwrap_or_default();
        vue.question_creer = format!(
            "Créer l'exercice {annee} ? Il ira du 01/01/{annee} au 31/12/{annee}. Un exercice créé ne se supprime pas."
        );
    }

    // À-nouveaux d'un exercice clos sans eux.
    let manquants = vue
        .controles_exercice
        .iter()
        .any(|p| p.nature == Nature::Ouverture && p.etat == Etat::Bloque);
    if manquants
        && let Some(c) = courant
        && let Some(p) = exercices.iter().rev().find(|e| e.fin() < c.debut())
    {
        vue.a_reporter = Some(p.code().clone());
        let motifs: Vec<&str> = lu
            .report
            .iter()
            .filter(|c| c.bloquant)
            .map(|c| c.message.as_str())
            .collect();
        vue.raison_reporter =
            refus_de_droit(lu.peut_cloturer, "clôturer").unwrap_or_else(|| motifs.join(" "));
        vue.question_reporter = format!(
            "Reporter les à-nouveaux de l'exercice {} ? Une écriture validée sera enregistrée dans l'exercice {} : elle ne pourra plus être ni modifiée ni supprimée.",
            p.code(),
            c.code()
        );
    }
    if let Some((code, motif)) = &lu.affectation {
        vue.a_affecter = Some(code.clone());
        vue.raison_affecter = if lu.peut_saisir {
            motif.clone()
        } else {
            "Votre rôle ne permet pas de saisir.".into()
        };
    }
    vue.ecart = lu.ecart;
    vue.encart = lu.ecart.as_ref().map(avertir_horloge).unwrap_or_default();
    vue
}

/// Met au brouillard l'affectation proposée ; rien n'est validé. Un second geste
/// ne trouve plus rien à proposer.
pub(crate) fn affecter(
    d: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
) -> Result<String, String> {
    let proposee = d
        .affectation_proposee(u, code)
        .map_err(|e| e.to_string())?
        .ok_or("Rien à affecter : l'écriture attend peut-être déjà au brouillard.")?;
    d.enregistrer_brouillon(u, None, &proposee)
        .map_err(|e| e.to_string())?;
    Ok("Affectation mise au brouillard : relisez-la, puis validez-la.".into())
}

// Gestes sans retour, sur le fil de travail.

/// Ferme le mois que la confirmation a nommé, et lui seul : un geste répété ou un
/// écran en retard ne fermerait pas le mois d'après.
pub(crate) fn clore_mois(
    d: &mut Dossier,
    u: &Utilisateur,
    attendu: NaiveDate,
    aujourd_hui: NaiveDate,
    confirme: Option<EcartHorloge>,
) -> Result<String, String> {
    let calendrier = d.calendrier(u).map_err(|e| e.to_string())?;
    match periode_ouverte(&calendrier) {
        Some((_, p, false)) if p.debut == attendu => {}
        _ => {
            return Err(format!(
                "Rien n'a été clos : le mois {} n'est plus le prochain à clore.",
                de(&mois(attendu.year(), attendu.month()))
            ));
        }
    }
    let periode = d
        .clore_periode_confirmee(u, aujourd_hui, confirme)
        .map_err(|e| e.to_string())?;
    Ok(format!("Mois {} clos.", de(&mois_de(&periode))))
}

pub(crate) fn clore_exercice(
    d: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    aujourd_hui: NaiveDate,
    confirme: Option<EcartHorloge>,
    suivi: &Suivi<'_>,
) -> Result<String, String> {
    let cloture = d
        .cloturer_exercice_confirme(u, code, aujourd_hui, confirme, suivi)
        .map_err(|e| e.to_string())?;
    Ok(match cloture.a_nouveaux {
        Some(_) => format!("Exercice {code} clos, à-nouveaux enregistrés."),
        None => format!("Exercice {code} clos. Aucun solde à reporter."),
    })
}

pub(crate) fn creer_exercice(
    d: &mut Dossier,
    u: &Utilisateur,
    annee: i32,
) -> Result<String, String> {
    let code = CodeExercice::nouveau(&annee.to_string()).map_err(|e| e.to_string())?;
    let (debut, fin) = NaiveDate::from_ymd_opt(annee, 1, 1)
        .zip(NaiveDate::from_ymd_opt(annee, 12, 31))
        .ok_or("Année hors du calendrier.")?;
    d.creer_exercice(u, &code, debut, fin)
        .map_err(|e| e.to_string())?;
    Ok(format!("Exercice {annee} créé."))
}

pub(crate) fn reporter(
    d: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    suivi: &Suivi<'_>,
) -> Result<String, String> {
    let cloture = d
        .reporter_a_nouveaux(u, code, suivi)
        .map_err(|e| e.to_string())?;
    Ok(match cloture.a_nouveaux {
        Some(_) => format!("À-nouveaux de l'exercice {code} enregistrés."),
        None => "Aucun solde à reporter.".into(),
    })
}

// Fil de l'interface.

enum Geste {
    // Avec l'écart d'horloge que la question confirmée annonçait.
    Mois(NaiveDate, Option<EcartHorloge>),
    Exercice(CodeExercice, Option<EcartHorloge>),
    Creer(i32),
    Reporter(CodeExercice),
    Affecter(CodeExercice),
}

#[derive(Default)]
struct Ecran {
    envoi: Option<Sender<Ordre>>,
    generation: u64,
    vue: Vue,
    arret: Arc<AtomicBool>,
}

thread_local! {
    static ECRAN: RefCell<Ecran> = RefCell::default();
}

fn ecran<T>(f: impl FnOnce(&mut Ecran) -> T) -> T {
    ECRAN.with_borrow_mut(f)
}

fn modele<T: Clone + 'static>(valeurs: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(valeurs))
}

fn points_ui(points: &[Point]) -> ModelRc<ControleUi> {
    modele(
        points
            .iter()
            .map(|p| {
                let (etat, rang) = match p.etat {
                    Etat::Conforme => ("Conforme", 0),
                    Etat::Bloque => ("Bloque la clôture", 1),
                    Etat::ARevoir => ("À voir", 2),
                    Etat::NonVerifie => ("Non vérifié", 3),
                };
                ControleUi {
                    libelle: p.libelle.into(),
                    etat: etat.into(),
                    rang,
                    message: p.message.as_str().into(),
                    lien: p.lien.texte().into(),
                    code: p.lien.code(),
                }
            })
            .collect(),
    )
}

fn mois_ui(lignes: &[LigneMois]) -> ModelRc<MoisUi> {
    let mut precedent = "";
    modele(
        lignes
            .iter()
            .map(|m| {
                let titre = if m.exercice == precedent {
                    SharedString::new()
                } else {
                    precedent = &m.exercice;
                    format!("Exercice {}", m.exercice).into()
                };
                let etat = if m.close {
                    "Close"
                } else if m.prochain {
                    "Prochaine à clore"
                } else {
                    "Ouverte"
                };
                let brouillards = match m.brouillards {
                    0 => String::new(),
                    1 => "1 brouillard à valider".into(),
                    n => format!("{n} brouillards à valider"),
                };
                MoisUi {
                    titre,
                    periode: m.periode.as_str().into(),
                    etat: etat.into(),
                    close: m.close,
                    brouillards: brouillards.into(),
                }
            })
            .collect(),
    )
}

fn montrer(f: &FenetrePrincipale) {
    let api = f.global::<ClotureApi>();
    ecran(|e| {
        let v = &e.vue;
        api.set_mois(mois_ui(&v.mois));
        api.set_controles_mois(points_ui(&v.controles_mois));
        api.set_controles_exercice(points_ui(&v.controles_exercice));
        api.set_titre_exercice(v.titre_exercice.as_str().into());
        api.set_alerte(v.alerte.as_str().into());
        api.set_alerte_detail(v.alerte_detail.as_str().into());
        api.set_alerte_grave(v.alerte_grave);
        api.set_texte_mois(v.texte_mois.as_str().into());
        api.set_raison_mois(v.raison_mois.as_str().into());
        api.set_question_mois(v.question_mois.as_str().into());
        api.set_texte_exercice(v.texte_exercice.as_str().into());
        api.set_raison_exercice(v.raison_exercice.as_str().into());
        api.set_question_exercice(v.question_exercice.as_str().into());
        // La dernière ligne, qui passe à la ligne, se dit sous le bloc : dedans,
        // la hauteur de la carte ne la compterait pas.
        let (conseil, bloc) = v
            .encart
            .split_last()
            .map_or(("", &[][..]), |(c, b)| (c.as_str(), b));
        api.set_encart(modele(bloc.iter().map(SharedString::from).collect()));
        api.set_conseil(conseil.into());
        let creer = v.annee_a_creer.map(|a| format!("Créer l'exercice {a}"));
        api.set_texte_creer(creer.unwrap_or_default().into());
        api.set_raison_creer(v.raison_creer.as_str().into());
        api.set_question_creer(v.question_creer.as_str().into());
        let report = v
            .a_reporter
            .as_ref()
            .map(|c| format!("Reporter les à-nouveaux de {c}"));
        api.set_texte_reporter(report.unwrap_or_default().into());
        api.set_raison_reporter(v.raison_reporter.as_str().into());
        api.set_question_reporter(v.question_reporter.as_str().into());
        api.set_affectable(v.a_affecter.is_some());
        api.set_raison_affecter(v.raison_affecter.as_str().into());
    });
}

fn aujourd_hui() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// Relit l'écran ; la réponse d'une lecture dépassée est jetée.
fn afficher(f: &FenetrePrincipale) {
    let api = f.global::<ClotureApi>();
    if api.get_occupe() {
        return;
    }
    let avec_exercice = api.get_onglet() == 1;
    let Some((envoi, generation)) = ecran(|e| {
        e.generation += 1;
        e.envoi.clone().map(|envoi| (envoi, e.generation))
    }) else {
        return;
    };
    api.set_lecture(true);
    let faible = f.as_weak();
    Lecteur::new(envoi).lire(Box::new(move |ouvert| {
        let lu = match ouvert {
            Some((d, u)) => lire(d, u, aujourd_hui(), avec_exercice).map_err(|e| e.to_string()),
            None => Err(FERME.into()),
        };
        let _ = faible.upgrade_in_event_loop(move |f| {
            if ecran(|e| e.generation != generation) {
                return;
            }
            let api = f.global::<ClotureApi>();
            api.set_lecture(false);
            match lu {
                Ok(lu) => ecran(|e| e.vue = presenter(&lu)),
                Err(message) => {
                    ecran(|e| e.vue = Vue::default());
                    api.set_message(avec_refus(&api.get_message(), &message).into());
                    api.set_erreur(true);
                }
            }
            montrer(&f);
        });
    }));
}

/// Envoie un geste confirmé. Un seul à la fois : l'écran est occupé jusqu'à sa fin.
fn agir(f: &FenetrePrincipale, geste: Geste) {
    let api = f.global::<ClotureApi>();
    if api.get_occupe() {
        return;
    }
    let arret = Arc::new(AtomicBool::new(false));
    let Some((envoi, generation)) = ecran(|e| {
        e.arret = arret.clone();
        e.generation += 1;
        e.envoi.clone().map(|envoi| (envoi, e.generation))
    }) else {
        return;
    };
    api.set_occupe(true);
    api.set_lecture(false);
    api.set_annulable(matches!(geste, Geste::Exercice(..) | Geste::Reporter(_)));
    api.set_message("".into());
    api.set_avancement("Enregistrement en cours.".into());
    let faible: Weak<FenetrePrincipale> = f.as_weak();
    let muet = faible.clone();
    let garde = Garde::new(move || {
        let _ = muet.upgrade_in_event_loop(move |f| {
            if ecran(|e| e.generation == generation) {
                rendre(&f, Err(SANS_REPONSE.into()));
            }
        });
    });
    Lecteur::new(envoi).ecrire(Box::new(move |ouvert| {
        let en_marche = faible.clone();
        let avancement = move |fait: u64, total: u64| {
            if fait.is_multiple_of(500) {
                let _ = en_marche.upgrade_in_event_loop(move |f| {
                    if ecran(|e| e.generation != generation) {
                        return;
                    }
                    f.global::<ClotureApi>().set_avancement(
                        format!("Vérification des écritures : {fait} sur {total}.").into(),
                    );
                });
            }
        };
        let suivi = Suivi {
            arret: Some(&arret),
            avancement: Some(&avancement),
        };
        let mut cree = None;
        let fait = match ouvert {
            Some((d, u)) => match &geste {
                Geste::Mois(debut, ecart) => clore_mois(d, u, *debut, aujourd_hui(), *ecart),
                Geste::Exercice(code, ecart) => {
                    clore_exercice(d, u, code, aujourd_hui(), *ecart, &suivi)
                }
                Geste::Creer(annee) => creer_exercice(d, u, *annee).inspect(|_| {
                    let rang = d.calendrier(u).ok().and_then(|c| {
                        c.exercices()
                            .iter()
                            .position(|e| e.code().to_string() == annee.to_string())
                    });
                    cree = rang.map(|r| (r, annee.to_string()));
                }),
                Geste::Reporter(code) => reporter(d, u, code, &suivi),
                Geste::Affecter(code) => affecter(d, u, code),
            },
            None => Err(FERME.into()),
        };
        garde.repondu();
        let _ = faible.upgrade_in_event_loop(move |f| {
            // Dossier refermé entre-temps : rien à dire ni à relire.
            if ecran(|e| e.generation == generation) {
                // Après une clôture, le choix revient à l'exercice par défaut.
                if fait.is_ok() && matches!(geste, Geste::Exercice(..)) {
                    crate::exercice::choisir(-1);
                }
                PROPOSE.set(cree.as_ref().map(|c| c.0));
                f.global::<ClotureApi>()
                    .set_propose(cree.map_or_else(Default::default, |c| c.1.into()));
                rendre(&f, fait);
            }
        });
    }));
}

thread_local! {
    /// Rang de l'exercice proposé après sa création.
    static PROPOSE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn passer(f: &FenetrePrincipale) {
    let api = f.global::<ClotureApi>();
    let Some(rang) = PROPOSE.take().and_then(|r| i32::try_from(r).ok()) else {
        return;
    };
    crate::exercice::choisir(rang);
    let code = api.get_propose();
    api.set_propose("".into());
    api.set_erreur(false);
    api.set_message_vu(false);
    api.set_message(format!("Exercice {code} affiché dans toute l'application.").into());
}

/// Rend la main après un geste et relit.
fn rendre(f: &FenetrePrincipale, fait: Result<String, String>) {
    let api = f.global::<ClotureApi>();
    api.set_occupe(false);
    api.set_annulable(false);
    api.set_avancement("".into());
    api.set_erreur(fait.is_err());
    // La page, si elle est là, le marque vu ; sinon il attend la prochaine visite.
    api.set_message_vu(false);
    api.set_message(fait.unwrap_or_else(|e| e).into());
    afficher(f);
}

fn oublier(f: &FenetrePrincipale) {
    ecran(|e| {
        e.arret.store(true, Ordering::Relaxed);
        e.generation += 1;
        e.vue = Vue::default();
    });
    let api = f.global::<ClotureApi>();
    api.set_onglet(0);
    api.set_occupe(false);
    api.set_lecture(false);
    api.set_annulable(false);
    api.set_avancement("".into());
    api.set_message("".into());
    api.set_propose("".into());
    api.set_erreur(false);
    montrer(f);
}

pub(crate) fn installer(fenetre: &FenetrePrincipale, envoi: Sender<Ordre>) {
    ecran(|e| e.envoi = Some(envoi));
    let api = fenetre.global::<ClotureApi>();
    let w = fenetre.as_weak();
    macro_rules! quand {
        ($methode:ident, |$f:ident $(, $arg:ident)*| $corps:expr) => {
            api.$methode({
                let w = w.clone();
                move |$($arg),*| {
                    if let Some($f) = w.upgrade() {
                        $corps
                    }
                }
            });
        };
    }
    quand!(on_afficher, |f| afficher(&f));
    quand!(on_oublier, |f| oublier(&f));
    quand!(on_passer, |f| passer(&f));
    // La cible est prise, pas copiée : le même geste ne part pas deux fois.
    quand!(on_clore_mois, |f| {
        if let Some((debut, ecart)) = ecran(|e| e.vue.a_clore.take().map(|d| (d, e.vue.ecart))) {
            agir(&f, Geste::Mois(debut, ecart));
        }
    });
    quand!(on_clore_exercice, |f| {
        if let Some((code, ecart)) = ecran(|e| e.vue.code_exercice.take().map(|c| (c, e.vue.ecart)))
        {
            agir(&f, Geste::Exercice(code, ecart));
        }
    });
    quand!(on_creer_exercice, |f| {
        if let Some(annee) = ecran(|e| e.vue.annee_a_creer.take()) {
            agir(&f, Geste::Creer(annee));
        }
    });
    quand!(on_reporter, |f| {
        if let Some(code) = ecran(|e| e.vue.a_reporter.take()) {
            agir(&f, Geste::Reporter(code));
        }
    });
    quand!(on_affecter, |f| {
        if let Some(code) = ecran(|e| e.vue.a_affecter.take()) {
            agir(&f, Geste::Affecter(code));
        }
    });
    api.on_annuler(|| ecran(|e| e.arret.store(true, Ordering::Relaxed)));
    quand!(on_aller, |f, code| {
        match code {
            1 => f.set_page(Page::Brouillard),
            2 => f.set_page(Page::Balance),
            3 => {
                f.global::<ClotureApi>().set_onglet(0);
                afficher(&f);
            }
            4 => f.set_page(Page::SaisirEcriture),
            5 => f.set_page(Page::Journaux),
            6 => {
                if let Some(code) = ecran(|e| e.vue.code_exercice.clone()) {
                    crate::etats::montrer_a_ventiler(&f, code.as_str());
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
pub(crate) mod essais;
#[cfg(test)]
mod relecture_ecran;
