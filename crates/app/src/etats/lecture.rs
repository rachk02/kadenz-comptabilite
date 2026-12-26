//! Lecture des états sur le fil de travail : soldes par exercice, calcul par
//! `compta-etats`, saisies et notes gardées dans les paramètres du dossier.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::notes::{self, EN_TABLEAU, NoteEnTableaux};
use chrono::NaiveDate;
use compta_domaine::{CodeExercice, CodeJournal, Exercice, Montant, NumeroCompte, Sens};
use compta_editions::etats::raison;
use compta_etats::{
    A_SAISIR, Anomalie, Bilan, Composant, Etat, Exercices, Flux, Raison, Repartition, Saisies,
    Soldes, Statut, Tables, soldes_de,
};
use compta_stockage::{Dossier, Droit, Filtre, JOURNAL_A_NOUVEAUX, Resultat, Utilisateur};
use serde_json::{Map, Value};

/// Lignes d'écriture montrées au plus pour un compte.
const MONTREES: usize = 500;

/// Totaux des modèles du bilan, imprimés en gras.
const TOTAUX_BILAN: [&str; 14] = [
    "AD", "AI", "AQ", "AZ", "BG", "BK", "BT", "BZ", "CP", "DD", "DF", "DP", "DT", "DZ",
];

/// Numéro, titre et page des notes annexes.
const NOTES: &str = include_str!("../../../plan/donnees/notes/liste-notes.csv");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Onglet {
    Bilan,
    Resultat,
    Flux,
    Notes,
}

impl Onglet {
    pub(crate) fn depuis(rang: i32) -> Onglet {
        match rang {
            1 => Onglet::Resultat,
            2 => Onglet::Flux,
            3 => Onglet::Notes,
            _ => Onglet::Bilan,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Note {
    pub numero: &'static str,
    pub titre: &'static str,
    pub page: &'static str,
}

pub(crate) fn liste_des_notes() -> Vec<Note> {
    NOTES
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut champs = l.trim().split(';');
            Some(Note {
                numero: champs.next()?,
                titre: champs.next()?,
                page: champs.next()?,
            })
        })
        .collect()
}

/// Les notes citées par la colonne « note » d'une ligne (« 3C&28 », « 3 »,
/// « 3e »). Un numéro sans lettre qui n'existe pas seul désigne ses variantes.
fn notes_citees(colonne: &str, notes: &[Note]) -> Vec<&'static str> {
    colonne
        .split(['&', ',', '/'])
        .map(|t| t.trim().to_uppercase())
        .filter(|t| !t.is_empty())
        .flat_map(|t| {
            let exacte: Vec<_> = notes
                .iter()
                .filter(|n| n.numero == t)
                .map(|n| n.numero)
                .collect();
            if !exacte.is_empty() {
                return exacte;
            }
            notes
                .iter()
                .filter(|n| {
                    n.numero
                        .strip_prefix(&t)
                        .is_some_and(|suite| suite.starts_with(char::is_alphabetic))
                })
                .map(|n| n.numero)
                .collect()
        })
        .collect()
}

/// Tout ce qu'un exercice montre.
#[derive(Debug, Clone)]
pub(crate) struct Contenu {
    pub exercices: Vec<String>,
    pub rang: usize,
    pub exercice: Exercice,
    pub precedent: Option<CodeExercice>,
    pub bilan: Bilan,
    pub resultat: Etat,
    pub flux: Flux,
    pub saisies: Saisies,
    pub notes: BTreeMap<String, String>,
    pub libelles: HashMap<String, String>,
    /// Messages à lire avant les trois états.
    pub communs: Vec<String>,
    pub peut_saisir: bool,
    pub tableaux: BTreeMap<String, NoteEnTableaux>,
    pub sans_objet: BTreeSet<String>,
    pub questions_bilan: Vec<Question>,
    pub questions_flux: Vec<Question>,
    pub notes_bilan: Vec<String>,
    pub notes_flux: Vec<String>,
}

fn cle_flux(code: &CodeExercice) -> String {
    format!("etats.flux.{code}")
}

fn cle_notes(code: &CodeExercice) -> String {
    format!("etats.notes.{code}")
}

fn objet(dossier: &Dossier, cle: &str) -> Resultat<Map<String, Value>> {
    Ok(dossier
        .parametre(cle)?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default())
}

fn cle_repartition(code: &CodeExercice) -> String {
    format!("etats.repartition.{code}")
}

fn cle_tableaux(code: &CodeExercice) -> String {
    format!("etats.tableaux.{code}")
}

/// Garde les cases tapées d'une note ; une case vide se retire.
pub(crate) fn garder_cases(
    dossier: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    note: &str,
    cases: &BTreeMap<String, String>,
) -> Resultat<()> {
    modifier_tableaux(dossier, u, code, note, |g| {
        let mut gardees = g
            .get("cases")
            .and_then(|c| c.as_object().cloned())
            .unwrap_or_default();
        for (cle, texte) in cases {
            if texte.trim().is_empty() {
                gardees.remove(cle);
            } else {
                gardees.insert(cle.clone(), Value::from(texte.trim()));
            }
        }
        g.insert("cases".into(), Value::Object(gardees));
    })
}

/// Marque ou démarque une note « Sans objet » ; les cases saisies restent.
pub(crate) fn marquer_sans_objet(
    dossier: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    note: &str,
    sans_objet: bool,
) -> Resultat<()> {
    modifier_tableaux(dossier, u, code, note, |g| {
        g.insert("sans_objet".into(), Value::from(sans_objet));
    })
}

fn modifier_tableaux(
    dossier: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    note: &str,
    modifier: impl FnOnce(&mut Map<String, Value>),
) -> Resultat<()> {
    let cle = cle_tableaux(code);
    let mut notes = objet(dossier, &cle)?;
    let mut garde = notes
        .get(note)
        .and_then(|g| g.as_object().cloned())
        .unwrap_or_default();
    modifier(&mut garde);
    notes.insert(note.into(), Value::Object(garde));
    dossier.regler_parametre(u, &cle, &Value::Object(notes))
}

/// Réponses du dossier, pour tous les exercices.
const CLE_RATTACHEMENTS: &str = "etats.rattachements";

fn rattachements(dossier: &Dossier) -> Resultat<BTreeMap<String, bool>> {
    Ok(objet(dossier, CLE_RATTACHEMENTS)?
        .into_iter()
        .filter_map(|(k, v)| Some((k, v.as_bool()?)))
        .collect())
}

fn repartition(dossier: &Dossier, code: &CodeExercice) -> Resultat<Repartition> {
    Ok(objet(dossier, &cle_repartition(code))?
        .into_iter()
        .filter_map(|(compte, v)| {
            let parts = v
                .as_object()?
                .iter()
                .filter_map(|(r, m)| Some((r.clone(), Montant::new(m.as_i64()?))))
                .collect();
            Some((compte, parts))
        })
        .collect())
}

/// Sous le bilan : les tiers portés du côté inverse, et les avances de sens
/// contraire, laissées en négatif.
fn notes_des_tiers(
    bilan: &Bilan,
    code: &CodeExercice,
    avant: Option<&CodeExercice>,
) -> Vec<String> {
    let mut notes = Vec::new();
    for (etat, poste, tiers, avances) in [
        (&bilan.actif, "BH", "40", "409"),
        (&bilan.passif, "DI", "41", "419"),
    ] {
        for c in etat.poste(poste).into_iter().flat_map(|p| &p.composants) {
            let compte = c.compte.as_str();
            if !compte.starts_with(tiers) {
                continue;
            }
            let avance = compte.starts_with(avances);
            let concerne = |m: Montant| {
                if avance {
                    m.unites() < 0
                } else {
                    m != Montant::ZERO
                }
            };
            let exercices: Vec<String> = [
                avant.filter(|_| concerne(c.precedent)),
                concerne(c.montant).then_some(code),
            ]
            .into_iter()
            .flatten()
            .map(ToString::to_string)
            .collect();
            let exercices = match exercices.len() {
                0 => continue,
                1 => format!("Exercice {}", exercices[0]),
                _ => format!("Exercices {}", exercices.join(" et ")),
            };
            notes.push(if avance {
                format!(
                    "{exercices} : compte {compte} à solde de sens contraire, laissé en négatif \
                     au poste {poste}."
                )
            } else {
                format!(
                    "{exercices} : compte {compte} à solde inversé porté au poste {poste}, la \
                     compensation étant interdite (p. 382 et 386). Seul ce poste est déduit par \
                     le logiciel : avis d'un comptable attendu."
                )
            });
        }
    }
    notes
}

/// Ce qui peut empêcher ZH de rejoindre la trésorerie du bilan.
fn causes_de_l_ecart(
    exercice: &CodeExercice,
    soldes: &Soldes,
    ouverture: Option<&Soldes>,
) -> Vec<String> {
    let mut causes = Vec::new();
    if soldes.iter().any(|(c, m)| {
        c.as_str().starts_with("83") && !c.as_str().starts_with("839") && *m != Montant::ZERO
    }) {
        causes.push(format!(
            "Exercice {exercice}, cause possible de l'écart : une charge HAO (compte 83) passée \
             face à un compte exclu des variations, par exemple 834 ou 836 sur 485, réduit la \
             CAFG sans décaissement."
        ));
    }
    for compte in ["4751", "4752"] {
        if [Some(soldes), ouverture]
            .into_iter()
            .flatten()
            .any(|s| s.keys().any(|c| c.as_str().starts_with(compte)))
        {
            causes.push(format!(
                "Exercice {exercice}, cause possible de l'écart : la reprise du compte {compte}, \
                 hors de FD et de FE, par un compte qui entre dans la CAFG."
            ));
        }
    }
    causes
}

/// Retient pour le dossier si un compte compte dans les variations d'exploitation.
pub(crate) fn garder_rattachement(
    dossier: &mut Dossier,
    u: &Utilisateur,
    compte: &str,
    exploitation: bool,
) -> Resultat<()> {
    let mut valeurs = objet(dossier, CLE_RATTACHEMENTS)?;
    valeurs.insert(compte.into(), Value::from(exploitation));
    dossier.regler_parametre(u, CLE_RATTACHEMENTS, &Value::Object(valeurs))
}

/// Retient la répartition d'un compte partagé pour l'exercice ; vide la retire.
pub(crate) fn garder_repartition(
    dossier: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    compte: &str,
    parts: &BTreeMap<String, Montant>,
) -> Resultat<()> {
    let cle = cle_repartition(code);
    let mut valeurs = objet(dossier, &cle)?;
    if parts.is_empty() {
        valeurs.remove(compte);
    } else {
        let parts = parts
            .iter()
            .map(|(r, m)| (r.clone(), Value::from(m.unites())))
            .collect();
        valeurs.insert(compte.into(), Value::Object(parts));
    }
    dossier.regler_parametre(u, &cle, &Value::Object(valeurs))
}

/// Une question que seul l'utilisateur tranche, sous l'état concerné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Question {
    pub compte: String,
    pub texte: String,
    /// Deux réponses au choix ; vide pour une répartition.
    pub choix: Vec<String>,
    pub choisi: Option<usize>,
    /// Postes d'une répartition et montants enregistrés.
    pub champs: Vec<(String, String)>,
    /// Solde à répartir, dans le signe des postes.
    pub a_repartir: Montant,
    /// Réponse gardée et, pour une répartition, toujours égale au solde.
    pub repondue: bool,
}

fn saisies(dossier: &Dossier, code: &CodeExercice) -> Resultat<Saisies> {
    Ok(objet(dossier, &cle_flux(code))?
        .into_iter()
        .filter_map(|(k, v)| Some((k, Montant::new(v.as_i64()?))))
        .collect())
}

/// Garde une ligne saisie du tableau des flux ; `None` la retire, sans écrire zéro.
pub(crate) fn garder_saisie(
    dossier: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    reference: &str,
    montant: Option<Montant>,
) -> Resultat<()> {
    let cle = cle_flux(code);
    let mut valeurs = objet(dossier, &cle)?;
    match montant {
        Some(m) if A_SAISIR.contains(&reference) => {
            valeurs.insert(reference.into(), Value::from(m.unites()));
        }
        _ => {
            valeurs.remove(reference);
        }
    }
    dossier.regler_parametre(u, &cle, &Value::Object(valeurs))
}

/// Les textes de notes gardés pour un exercice.
pub(crate) fn notes_saisies(
    dossier: &Dossier,
    code: &CodeExercice,
) -> Resultat<BTreeMap<String, String>> {
    Ok(objet(dossier, &cle_notes(code))?
        .into_iter()
        .filter_map(|(k, v)| Some((k, v.as_str()?.to_owned())))
        .collect())
}

/// Garde le texte d'une note ; un texte vide la retire.
pub(crate) fn garder_note(
    dossier: &mut Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    numero: &str,
    texte: &str,
) -> Resultat<()> {
    let cle = cle_notes(code);
    let mut valeurs = objet(dossier, &cle)?;
    if texte.trim().is_empty() {
        valeurs.remove(numero);
    } else {
        valeurs.insert(numero.into(), Value::from(texte));
    }
    dossier.regler_parametre(u, &cle, &Value::Object(valeurs))
}

/// Montant tapé : chiffres, espaces de milliers, signe en tête. Vide : `Some(None)`.
pub(crate) fn lire_montant(texte: &str) -> Option<Option<Montant>> {
    let propre: String = texte.chars().filter(|c| !c.is_whitespace()).collect();
    if propre.is_empty() {
        return Some(None);
    }
    propre.parse().ok().map(|m| Some(Montant::new(m)))
}

/// Soldes d'un exercice ; `None` sans aucune écriture : une absence, pas un zéro.
fn soldes(dossier: &Dossier, u: &Utilisateur, code: &CodeExercice) -> Lu<Option<Soldes>> {
    let filtre = Filtre {
        exercice: Some(code.clone()),
        ..Filtre::default()
    };
    let balance = dossier.balance(u, &filtre)?;
    if balance.0.is_empty() {
        return Ok(None);
    }
    Ok(Some(soldes_de(&balance)?))
}

/// Une erreur du stockage, du domaine ou des tables, en phrase.
pub(crate) type Lu<T> = Result<T, Box<dyn std::error::Error>>;

/// `choix` : rang de l'exercice, ou -1 pour celui par défaut.
pub(crate) fn consulter(dossier: &Dossier, u: &Utilisateur, choix: i32) -> Lu<Option<Contenu>> {
    let calendrier = dossier.calendrier(u)?;
    let exercices = calendrier.exercices();
    let Some(rang) = crate::exercice::rang(&calendrier, choix) else {
        return Ok(None);
    };
    let exercice = exercices[rang].clone();
    let code = exercice.code().clone();
    let avant = rang.checked_sub(1).map(|r| exercices[r].code().clone());
    let avant_avant = rang.checked_sub(2).map(|r| exercices[r].code().clone());

    let courants = soldes(dossier, u, &code)?;
    let precedents = match &avant {
        Some(c) => soldes(dossier, u, c)?,
        None => None,
    };
    let anterieurs = match &avant_avant {
        Some(c) => soldes(dossier, u, c)?,
        None => None,
    };
    let saisies_n = saisies(dossier, &code)?;
    let saisies_avant = match &avant {
        Some(c) => saisies(dossier, c)?,
        None => Saisies::new(),
    };
    let mut tables = Tables::avec_choix()?;
    let mut reponses = rattachements(dossier)?;
    // Le 4794 est une dette financière : une ancienne réponse ne compte plus.
    reponses.retain(|c, _| !c.starts_with("4794"));
    tables.rattacher(reponses.clone());
    let mut reparties = Repartition::new();
    for (rang_precedent, c) in [Some(&code), avant.as_ref(), avant_avant.as_ref()]
        .into_iter()
        .enumerate()
    {
        if let Some(c) = c {
            let r = repartition(dossier, c)?;
            if rang_precedent == 0 {
                reparties.clone_from(&r);
            }
            tables.repartir(rang_precedent, r);
        }
    }
    let vides = Soldes::new();
    let n = courants.as_ref().unwrap_or(&vides);
    let bilan = tables.bilan(n, precedents.as_ref())?;
    let resultat = tables.compte_de_resultat(n, precedents.as_ref())?;
    let flux = tables.flux(
        Exercices {
            soldes: n,
            precedents: precedents.as_ref(),
            saisies: &saisies_n,
        },
        avant
            .as_ref()
            .map(|_| (anterieurs.as_ref(), &saisies_avant)),
    )?;

    let mut questions_bilan = Vec::new();
    for (compte, solde) in n {
        let postes = tables.postes_partages(compte.as_str());
        if postes.is_empty() || *solde == Montant::ZERO {
            continue;
        }
        // Les comptes partagés du modèle sont des amortissements et
        // dépréciations : leur crédit se montre en positif.
        let a_repartir = solde.oppose()?;
        let saisie = reparties.get(compte.as_str());
        let propose = tables.poste_propose(compte.as_str());
        questions_bilan.push(Question {
            compte: compte.as_str().to_string(),
            texte: format!(
                "Compte {} : {}\u{a0}FCFA à répartir entre les postes {}.{}",
                compte.as_str(),
                montant(a_repartir),
                postes.join(", "),
                match (saisie, propose) {
                    (None, Some(p)) => format!(
                        " Proposé d'après son numéro : {p}. Confirmez avec « Répartir » ou changez."
                    ),
                    _ => String::new(),
                }
            ),
            choix: Vec::new(),
            choisi: None,
            champs: postes
                .iter()
                .map(|p| {
                    let m = match saisie {
                        Some(s) => s.get(*p).copied(),
                        None => (propose == Some(*p)).then_some(a_repartir),
                    };
                    (p.to_string(), m.map(montant).unwrap_or_default())
                })
                .collect(),
            a_repartir,
            repondue: saisie.is_some_and(|s| compta_etats::repartition_valide(s, a_repartir)),
        });
    }
    let mut a_demander: BTreeSet<String> = flux
        .anomalies
        .iter()
        .chain(&flux.anomalies_precedent)
        .filter(|a| a.raison == Raison::ATrancher)
        .map(|a| a.compte.as_str().to_string())
        .collect();
    // Un compte présent seulement en N-1 reste listé et sa réponse modifiable.
    let present = |c: &str| {
        n.keys()
            .chain(precedents.iter().flat_map(|p| p.keys()))
            .any(|k| k.as_str() == c)
    };
    a_demander.extend(reponses.keys().filter(|c| present(c)).cloned());
    let questions_flux = a_demander
        .into_iter()
        .map(|compte| Question {
            texte: format!(
                "Compte {compte} : entre-t-il dans les variations d'exploitation \
                 (FD à l'actif, FE au passif) ?"
            ),
            choix: vec!["Exploitation".into(), "Hors exploitation".into()],
            choisi: reponses.get(&compte).map(|oui| usize::from(!oui)),
            champs: Vec::new(),
            a_repartir: Montant::ZERO,
            repondue: reponses.contains_key(&compte),
            compte,
        })
        .collect();

    let mut tableaux = BTreeMap::new();
    let mut sans_objet = BTreeSet::new();
    let gardes = objet(dossier, &cle_tableaux(&code))?;
    for note in EN_TABLEAU {
        let garde = gardes.get(note);
        if garde.and_then(|g| g["sans_objet"].as_bool()) == Some(true) {
            sans_objet.insert(note.to_string());
        }
        let cases = garde
            .and_then(|g| g["cases"].as_object())
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect();
        if let Some(mut n) = notes::composer(
            note,
            &bilan,
            courants.is_some(),
            precedents.is_some(),
            &cases,
        ) {
            if note == "3A" {
                let comptes = courants
                    .iter()
                    .chain(precedents.iter())
                    .flat_map(|s| s.keys().map(NumeroCompte::as_str))
                    .collect::<BTreeSet<_>>();
                n.avertissements.extend(
                    tables
                        .places_par_choix(comptes.into_iter())
                        .into_iter()
                        .filter(|(_, poste)| *poste == "AL")
                        .map(|(compte, poste)| {
                            format!(
                                "Choix du logiciel, non cité par le texte officiel : compte \
                                 {compte} au poste {poste}."
                            )
                        }),
                );
            }
            tableaux.insert(note.to_string(), n);
        }
    }

    // Ce que le texte officiel ne dit pas et que l'état montre quand même.
    const CHOIX: &str = "Choix du logiciel, non cité par le texte officiel";
    let mut notes_bilan: Vec<String> = tables
        .places_par_choix(
            n.keys()
                .chain(precedents.iter().flat_map(|p| p.keys()))
                .map(NumeroCompte::as_str)
                .collect::<BTreeSet<_>>()
                .into_iter(),
        )
        .into_iter()
        .filter(|(compte, _)| !reparties.contains_key(*compte))
        .map(|(compte, poste)| format!("{CHOIX} : compte {compte} au poste {poste}."))
        .collect();
    notes_bilan.extend(notes_des_tiers(&bilan, &code, avant.as_ref()));
    let comptes_de_tiers = n
        .keys()
        .chain(precedents.iter().flat_map(|p| p.keys()))
        .any(|c| c.as_str().starts_with("40") || c.as_str().starts_with("41"));
    if comptes_de_tiers {
        notes_bilan.push(
            "Des clients ou des fournisseurs réunis dans un même compte restent compensés : \
             une ligne d'écriture ne nomme pas de tiers."
                .into(),
        );
    }
    notes_bilan.extend(reparties.iter().map(|(compte, parts)| {
        let solde = n
            .iter()
            .find(|(k, _)| k.as_str() == compte.as_str())
            .and_then(|(_, m)| m.oppose().ok());
        if !solde.is_some_and(|s| compta_etats::repartition_valide(parts, s)) {
            return format!(
                "La répartition enregistrée du compte {compte} ne correspond plus au solde : \
                 elle n'est pas appliquée."
            );
        }
        let parts: Vec<String> = parts
            .iter()
            .map(|(r, m)| format!("{r} {}", montant(*m)))
            .collect();
        format!(
            "Répartition saisie par le dossier, compte {compte} : {}.",
            parts.join(", ")
        )
    }));
    let mut notes_flux: Vec<String> = reponses
        .iter()
        .filter(|(c, _)| present(c))
        .map(|(compte, oui)| {
            format!(
                "Réponse du dossier : compte {compte} {} d'exploitation.",
                if *oui {
                    "compté dans les variations"
                } else {
                    "hors des variations"
                }
            )
        })
        .collect();
    // Un mouvement contre-passé laisse le solde inchangé : rien à annuler.
    let net_4794 = |s: &Soldes| -> i64 {
        s.iter()
            .filter(|(c, _)| c.as_str().starts_with("4794"))
            .map(|(_, m)| m.unites())
            .sum()
    };
    let colonnes = [
        (Some(&code), courants.as_ref(), precedents.as_ref()),
        (avant.as_ref(), precedents.as_ref(), anterieurs.as_ref()),
    ];
    for (exercice, soldes, ouverture) in colonnes {
        if let (Some(exercice), Some(soldes), Some(ouverture)) = (exercice, soldes, ouverture)
            && net_4794(soldes) != net_4794(ouverture)
        {
            notes_flux.push(format!(
                "Compte 4794, exercice {exercice} : diminution des dettes financières (p. 403 ; \
                 le plan de comptes, p. 246, imprime « d'exploitation »). Il n'entre pas dans FE. \
                 Annulez cet écart de conversion dans les montants des lignes FO à FQ saisis."
            ));
        }
    }
    let ecarts = [
        (
            Some(&code),
            courants.as_ref(),
            precedents.as_ref(),
            flux.ecart,
        ),
        (
            avant.as_ref(),
            precedents.as_ref(),
            anterieurs.as_ref(),
            flux.ecart_precedent,
        ),
    ];
    let mut causes = Vec::new();
    for (exercice, soldes, ouverture, ecart) in ecarts {
        if let (Some(exercice), Some(soldes)) = (exercice, soldes)
            && ecart.is_some_and(|e| e != Montant::ZERO)
        {
            causes.extend(causes_de_l_ecart(exercice, soldes, ouverture));
        }
    }
    notes_flux.splice(0..0, causes);
    let mut communs = Vec::new();
    if courants.is_none() {
        communs.push(format!(
            "Aucune écriture validée dans l'exercice {code} : les états sont vides."
        ));
    }
    let fiche = dossier.fiche(u)?;
    let manques: Vec<_> = [
        ("RCCM", &fiche.immatriculation),
        ("IFU", &fiche.numero_fiscal),
    ]
    .into_iter()
    .filter(|(_, v)| v.trim().is_empty())
    .map(|(n, _)| n)
    .collect();
    if !manques.is_empty() {
        communs.push(format!(
            "Non renseigné : {}. À compléter dans Paramètres avant les états officiels.",
            manques.join(" et ")
        ));
    }
    if precedents.is_some() {
        let reports = dossier.journal(
            u,
            &Filtre {
                exercice: Some(code.clone()),
                journal: Some(CodeJournal::nouveau(JOURNAL_A_NOUVEAUX)?),
                ..Filtre::default()
            },
            0,
            1,
        )?;
        if reports.total == 0 {
            communs.push(format!(
                "L'exercice {code} n'a pas d'à-nouveaux : les soldes d'ouverture manquent."
            ));
        }
    }

    let comptes = dossier.comptes(u)?;
    let libelles = compta_plan::libelles_affiches(
        comptes
            .iter()
            .map(|c| (c.numero.as_str(), c.libelle.as_str())),
    )
    .into_iter()
    .collect();
    let notes = notes_saisies(dossier, &code)?;
    Ok(Some(Contenu {
        exercices: exercices.iter().map(|e| e.code().to_string()).collect(),
        rang,
        exercice,
        precedent: avant.filter(|_| precedents.is_some()),
        bilan,
        resultat,
        flux,
        saisies: saisies_n,
        notes,
        libelles,
        communs,
        tableaux,
        sans_objet,
        questions_bilan,
        questions_flux,
        notes_bilan,
        notes_flux,
        peut_saisir: u.role.autorise(Droit::Parametrer),
    }))
}

/// Milliers séparés par une espace insécable.
pub(crate) fn montant(m: Montant) -> String {
    let unites = m.unites();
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

/// Une ligne d'un état, prête à afficher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Ligne {
    pub cellules: Vec<String>,
    pub fort: bool,
    /// S'ouvre sur ses comptes, ou sur sa saisie.
    pub ouvrable: bool,
    /// Vide pour un intertitre.
    pub reference: String,
    pub titre: String,
    pub composants: Vec<Composant>,
    /// Parts d'un total qui ne viennent d'aucun compte : les lignes saisies.
    pub saisis: Vec<Saisi>,
    pub statut: Statut,
}

/// Un montant saisi qui entre dans un total.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Saisi {
    pub titre: String,
    pub montant: Montant,
    pub precedent: Option<Montant>,
}

fn intertitre(largeur: usize, libelle: &str) -> Ligne {
    let mut cellules = vec![String::new(); largeur];
    cellules[1] = libelle.into();
    Ligne {
        cellules,
        fort: true,
        ..Ligne::default()
    }
}

impl Contenu {
    pub(crate) fn lignes(&self, onglet: Onglet) -> Vec<Ligne> {
        match onglet {
            Onglet::Bilan => {
                let mut lignes = vec![intertitre(7, "ACTIF")];
                for (postes, actif) in [
                    (&self.bilan.actif.postes, true),
                    (&self.bilan.passif.postes, false),
                ] {
                    if !actif {
                        lignes.push(intertitre(7, "PASSIF"));
                    }
                    lignes.extend(postes.iter().map(|p| {
                        let colonne = |m: Montant| if actif { montant(m) } else { String::new() };
                        let reference = p.modele.reference.clone();
                        Ligne {
                            cellules: vec![
                                reference.clone(),
                                p.modele.libelle.clone(),
                                p.modele.note.clone(),
                                colonne(p.brut),
                                colonne(p.deductions),
                                montant(p.montant),
                                p.precedent.map(montant).unwrap_or_default(),
                            ],
                            fort: TOTAUX_BILAN.contains(&reference.as_str()),
                            ouvrable: !p.composants.is_empty(),
                            titre: format!("{reference} {}", p.modele.libelle),
                            reference,
                            composants: p.composants.clone(),
                            saisis: Vec::new(),
                            statut: p.statut,
                        }
                    }));
                }
                lignes
            }
            Onglet::Resultat => self
                .resultat
                .postes
                .iter()
                .map(|p| {
                    let reference = p.modele.reference.clone();
                    Ligne {
                        cellules: vec![
                            reference.clone(),
                            p.modele.libelle.clone(),
                            p.modele.signe.clone(),
                            p.modele.note.clone(),
                            montant(p.montant),
                            p.precedent.map(montant).unwrap_or_default(),
                        ],
                        fort: !p.modele.formule.is_empty(),
                        ouvrable: !p.composants.is_empty(),
                        titre: format!("{reference} {}", p.modele.libelle),
                        reference,
                        composants: p.composants.clone(),
                        saisis: Vec::new(),
                        statut: p.statut,
                    }
                })
                .collect(),
            Onglet::Flux => self
                .flux
                .lignes
                .iter()
                .map(|l| {
                    let reference = l.modele.reference.clone();
                    let a_saisir = A_SAISIR.contains(&reference.as_str());
                    // Une ligne sans référence ni formule est un intertitre.
                    let titre = reference.is_empty() && l.modele.formule.is_empty();
                    let valeur = |m: Option<Montant>, colonne_presente: bool| match m {
                        Some(m) => montant(m),
                        None if titre || !colonne_presente => String::new(),
                        None if a_saisir => "À saisir".into(),
                        None => "Non calculé".into(),
                    };
                    Ligne {
                        cellules: vec![
                            reference.clone(),
                            l.modele.libelle.clone(),
                            l.modele.note.clone(),
                            valeur(l.montant, true),
                            valeur(l.precedent, self.precedent.is_some()),
                        ],
                        fort: titre || !l.modele.formule.is_empty(),
                        ouvrable: a_saisir || !l.composants.is_empty(),
                        titre: format!("{reference} {}", l.modele.libelle)
                            .trim()
                            .to_string(),
                        reference,
                        composants: l.composants.clone(),
                        saisis: self.saisis(&l.modele.formule),
                        statut: l.statut,
                    }
                })
                .collect(),
            Onglet::Notes => Vec::new(),
        }
    }

    /// Les lignes saisies qu'une formule du tableau des flux additionne.
    fn saisis(&self, formule: &str) -> Vec<Saisi> {
        formule
            .split('+')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .filter_map(|t| self.flux.ligne(t))
            .flat_map(|l| {
                let reference = l.modele.reference.as_str();
                if A_SAISIR.contains(&reference) {
                    l.montant
                        .map(|montant| Saisi {
                            titre: format!("{reference} {}", l.modele.libelle),
                            montant,
                            precedent: l.precedent,
                        })
                        .into_iter()
                        .collect()
                } else {
                    self.saisis(&l.modele.formule)
                }
            })
            .collect()
    }

    /// Les comptes signalés d'un état.
    pub(crate) fn anomalies(&self, onglet: Onglet) -> Vec<Anomalie> {
        match onglet {
            Onglet::Bilan => self.bilan.anomalies.clone(),
            Onglet::Resultat => self.resultat.anomalies.clone(),
            Onglet::Flux => {
                // Celles du bilan et du résultat y sont déjà.
                let mut toutes = self.flux.anomalies.clone();
                for a in &self.flux.anomalies_precedent {
                    if !toutes
                        .iter()
                        .any(|b| b.compte == a.compte && b.raison == a.raison)
                    {
                        // Signalé sur le seul exercice précédent.
                        toutes.push(Anomalie {
                            compte: a.compte.clone(),
                            solde: Montant::ZERO,
                            solde_precedent: a.solde,
                            raison: a.raison,
                        });
                    }
                }
                toutes
            }
            Onglet::Notes => Vec::new(),
        }
    }

    /// Les écarts entre états, en plus des messages communs.
    pub(crate) fn controles(&self, onglet: Onglet) -> Vec<String> {
        let mut textes = self.communs.clone();
        let de = |etat: &Etat, r: &str| etat.poste(r).map(|p| (p.montant, p.precedent));
        let avant = self.precedent.as_ref().map(ToString::to_string);
        let mut comparer =
            |a: Option<Montant>, b: Option<Montant>, phrase: &str, exercice: &str| {
                if let (Some(a), Some(b)) = (a, b)
                    && a != b
                {
                    textes.push(format!(
                        "Exercice {exercice} : {phrase} ({} et {}).",
                        montant(a),
                        montant(b)
                    ));
                }
            };
        let code = self.exercice.code().to_string();
        match onglet {
            Onglet::Bilan => {
                let actif = de(&self.bilan.actif, "BZ");
                let passif = de(&self.bilan.passif, "DZ");
                let phrase = "le total de l'actif (BZ) diffère de celui du passif (DZ)";
                comparer(actif.map(|v| v.0), passif.map(|v| v.0), phrase, &code);
                if let Some(avant) = &avant {
                    comparer(
                        actif.and_then(|v| v.1),
                        passif.and_then(|v| v.1),
                        phrase,
                        avant,
                    );
                }
            }
            Onglet::Resultat => {
                let cj = de(&self.bilan.passif, "CJ");
                let xi = de(&self.resultat, "XI");
                let phrase =
                    "le résultat du bilan (CJ) diffère de celui du compte de résultat (XI)";
                comparer(cj.map(|v| v.0), xi.map(|v| v.0), phrase, &code);
                if let Some(avant) = &avant {
                    comparer(cj.and_then(|v| v.1), xi.and_then(|v| v.1), phrase, avant);
                }
            }
            Onglet::Flux => {
                let zh = |precedent: bool| {
                    self.flux
                        .ligne("ZH")
                        .and_then(|l| if precedent { l.precedent } else { l.montant })
                };
                let phrase = "la trésorerie du tableau (ZH) diffère de celle du bilan";
                comparer(zh(false), self.flux.controle, phrase, &code);
                if let Some(avant) = &avant {
                    comparer(zh(true), self.flux.controle_precedent, phrase, avant);
                }
                if zh(false).is_none() {
                    textes.extend(self.pourquoi_zh_manque());
                }
                textes.extend(self.signes_a_verifier());
            }
            Onglet::Notes => {}
        }
        match onglet {
            Onglet::Bilan => {
                textes.extend(self.notes_bilan.iter().cloned());
            }
            Onglet::Flux => {
                textes.extend(self.notes_flux.iter().cloned());
            }
            _ => {}
        }
        textes
    }

    fn pourquoi_zh_manque(&self) -> Vec<String> {
        let mut textes = Vec::new();
        let manquantes: Vec<&str> = A_SAISIR
            .into_iter()
            .filter(|r| !self.saisies.contains_key(*r))
            .collect();
        if !manquantes.is_empty() {
            textes.push(format!(
                "La trésorerie de fin (ZH) ne se calcule pas : lignes à saisir {}. Un montant \
                 à saisir se tape même quand il vaut 0.",
                manquantes.join(", ")
            ));
        }
        if self.precedent.is_none() {
            textes.push(
                "Sans exercice précédent, les variations (FB à FE) et la trésorerie d'ouverture \
                 (ZA) ne se calculent pas : ni ZG ni ZH."
                    .into(),
            );
        }
        if textes.is_empty() {
            textes.push(
                "La trésorerie de fin (ZH) ne se calcule pas : un total dépasse la capacité ou \
                 une ligne reste non calculée. Vérifiez les montants saisis."
                    .into(),
            );
        }
        textes
    }

    /// Un libellé en « - » attend un montant négatif, en « + » un montant positif.
    fn signes_a_verifier(&self) -> Vec<String> {
        self.flux
            .lignes
            .iter()
            .filter_map(|l| {
                let reference = l.modele.reference.as_str();
                let m = self.saisies.get(reference)?.unites();
                let libelle = l.modele.libelle.trim_start();
                let (signe, attendu) = match libelle.chars().next()? {
                    '-' if m > 0 => ("-", "négatif"),
                    '+' if m < 0 => ("+", "positif"),
                    _ => return None,
                };
                Some(format!(
                    "{reference} : libellé en « {signe} », montant attendu {attendu}. Vérifiez \
                     le signe saisi."
                ))
            })
            .collect()
    }

    /// Les lignes des états qui citent une note.
    pub(crate) fn citations(&self, numero: &str, notes: &[Note]) -> Vec<String> {
        let postes = [&self.bilan.actif, &self.bilan.passif, &self.resultat];
        postes
            .into_iter()
            .flat_map(|e| &e.postes)
            .filter(|p| notes_citees(&p.modele.note, notes).contains(&numero))
            .map(|p| {
                format!(
                    "{} {} : {}",
                    p.modele.reference,
                    p.modele.libelle,
                    montant(p.montant)
                )
            })
            .collect()
    }

    /// Les postes non nuls qui renvoient à la note.
    pub(crate) fn montants_cites(&self, numero: &str, notes: &[Note]) -> Vec<String> {
        [&self.bilan.actif, &self.bilan.passif, &self.resultat]
            .into_iter()
            .flat_map(|e| &e.postes)
            .filter(|p| p.montant != Montant::ZERO)
            .filter(|p| notes_citees(&p.modele.note, notes).contains(&numero))
            .map(|p| {
                format!(
                    "{} {} {}\u{a0}FCFA",
                    p.modele.reference,
                    p.modele.libelle,
                    montant(p.montant)
                )
            })
            .collect()
    }

    pub(crate) fn libelle(&self, compte: &str) -> &str {
        self.libelles.get(compte).map_or("", String::as_str)
    }

    /// Phrase d'une anomalie, sans le compte ni le montant.
    pub(crate) fn raison(&self, a: &Anomalie) -> &'static str {
        raison(a.raison)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mouvement {
    pub date: NaiveDate,
    pub journal: String,
    pub piece: String,
    pub libelle: String,
    pub sens: Sens,
    pub montant: Montant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Detail {
    pub resume: String,
    pub mouvements: Vec<Mouvement>,
}

/// Les écritures d'un compte sur un exercice, à-nouveaux compris.
pub(crate) fn ecritures(
    dossier: &Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
    compte: &NumeroCompte,
) -> Resultat<Detail> {
    let filtre = Filtre {
        exercice: Some(code.clone()),
        compte: compte.as_str().into(),
        ..Filtre::default()
    };
    let lignes = dossier.journal(u, &filtre, 0, i64::MAX as usize)?.lignes;
    let (mut debit, mut credit) = (Montant::ZERO, Montant::ZERO);
    let mut mouvements = Vec::new();
    let mut nombre = 0;
    // Le filtre prend aussi les subdivisions : seul le compte demandé compte.
    for l in lignes.into_iter().filter(|l| l.compte == *compte) {
        match l.sens {
            Sens::Debit => debit = debit.plus(l.montant)?,
            Sens::Credit => credit = credit.plus(l.montant)?,
        }
        nombre += 1;
        if mouvements.len() < MONTREES {
            mouvements.push(Mouvement {
                date: l.date_enregistrement,
                journal: l.ecriture.journal.as_str().into(),
                piece: l.reference_piece,
                libelle: l.libelle,
                sens: l.sens,
                montant: l.montant,
            });
        }
    }
    let solde = debit.moins(credit)?;
    let cote = match solde.unites() {
        0 => "soldé".to_string(),
        s if s > 0 => format!("solde débiteur {}", montant(solde)),
        _ => format!("solde créditeur {}", montant(solde.oppose()?)),
    };
    let mut resume = format!(
        "Exercice {code}, à-nouveaux compris : débit {}, crédit {}, {cote}.",
        montant(debit),
        montant(credit)
    );
    if nombre > mouvements.len() {
        resume.push_str(&format!(
            " {} lignes sur {nombre} montrées : la suite est dans le Grand-livre.",
            mouvements.len()
        ));
    }
    Ok(Detail { resume, mouvements })
}

#[cfg(test)]
mod essais {
    use super::*;
    use compta_stockage::{Depot, Suivi, demonstration};

    fn compte(n: &str) -> NumeroCompte {
        NumeroCompte::nouveau(n).unwrap()
    }

    #[test]
    fn les_etats_se_lisent_et_les_saisies_se_gardent() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é états {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let mdp = "Mot-de-passe d'essai é1";
        let (mut dossier, u) =
            demonstration::creer(&depot, "demonstration", mdp, 60, &Suivi::default()).unwrap();

        let c = consulter(&dossier, &u, 1).unwrap().unwrap();
        assert_eq!(c.precedent, None);
        assert!(c.peut_saisir);
        // Pas d'exercice précédent : colonne vide, jamais zéro.
        let bilan = c.lignes(Onglet::Bilan);
        let bz = bilan.iter().find(|l| l.reference == "BZ").unwrap();
        assert_eq!(bz.cellules[6], "");
        assert!(bz.fort && bz.ouvrable);
        let flux = c.lignes(Onglet::Flux);
        let ff = flux.iter().find(|l| l.reference == "FF").unwrap();
        assert_eq!(ff.cellules[3], "À saisir");
        assert!(
            c.controles(Onglet::Flux)
                .iter()
                .any(|t| t.contains("ne se calcule pas"))
        );
        assert!(
            c.controles(Onglet::Bilan)
                .iter()
                .any(|t| t.contains("RCCM"))
        );

        // Saisie et note gardées, puis retirées.
        let code = c.exercice.code().clone();
        garder_saisie(&mut dossier, &u, &code, "FF", Some(Montant::new(-1_500))).unwrap();
        garder_note(&mut dossier, &u, &code, "3A", "Œuvre n° 1 « é »\nsuite").unwrap();
        let c = consulter(&dossier, &u, 1).unwrap().unwrap();
        assert_eq!(c.saisies.get("FF"), Some(&Montant::new(-1_500)));
        assert_eq!(c.notes["3A"], "Œuvre n° 1 « é »\nsuite");
        let flux = c.lignes(Onglet::Flux);
        let ff = flux.iter().find(|l| l.reference == "FF").unwrap();
        assert_eq!(ff.cellules[3], "-1\u{a0}500");
        garder_saisie(&mut dossier, &u, &code, "FF", None).unwrap();
        garder_note(&mut dossier, &u, &code, "3A", "  ").unwrap();
        let c = consulter(&dossier, &u, 1).unwrap().unwrap();
        assert!(c.saisies.is_empty() && c.notes.is_empty());

        // Le détail d'un compte retombe sur le solde du poste.
        let banque = c
            .lignes(Onglet::Bilan)
            .into_iter()
            .find(|l| l.reference == "BS")
            .unwrap();
        let premier = &banque.composants[0];
        let detail = ecritures(&dossier, &u, &code, &premier.compte).unwrap();
        assert!(detail.resume.contains(&montant(premier.montant)));
        assert!(!detail.mouvements.is_empty());
        // Le préfixe « 52 » ne ramène pas les subdivisions.
        assert!(
            ecritures(&dossier, &u, &code, &compte("52"))
                .unwrap()
                .mouvements
                .is_empty()
        );
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    /// Dossier d'essai à deux exercices, avec un compte sans poste (585).
    fn deux_exercices(depot: &Depot, mdp: &str) -> (Dossier, Utilisateur) {
        use compta_domaine::{Brouillard, Ligne};

        let (mut dossier, u) =
            demonstration::creer(depot, "demonstration", mdp, 300, &Suivi::default()).unwrap();
        let jour = |a, m, j| NaiveDate::from_ymd_opt(a, m, j).unwrap();
        dossier
            .creer_exercice(
                &u,
                &CodeExercice::nouveau("2028").unwrap(),
                jour(2028, 1, 1),
                jour(2028, 12, 31),
            )
            .unwrap();
        let plan = dossier.comptes(&u).unwrap();
        let detail = |prefixe: &str| {
            plan.iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
                .unwrap()
                .numero
                .clone()
        };
        let ecriture = |date, piece: &str, debit: &str, credit: &str, montant| Brouillard {
            journal: "VT".into(),
            date_valeur: Some(date),
            reference_piece: piece.into(),
            libelle: "Écriture d'essai, pièce n° 1".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: vec![
                Ligne::new(detail(debit), Sens::Debit, Montant::new(montant)),
                Ligne::new(detail(credit), Sens::Credit, Montant::new(montant)),
            ],
        };
        dossier
            .valider(
                &u,
                &[
                    ecriture(jour(2027, 6, 1), "X-1", "585", "521", 250_000),
                    ecriture(jour(2028, 1, 15), "X-2", "411", "701", 400_000),
                ],
                &Suivi::default(),
            )
            .unwrap();
        (dossier, u)
    }

    #[test]
    fn sans_choix_les_etats_montrent_l_exercice_a_clore() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é a clore {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let (dossier, u) = deux_exercices(&depot, "Mot-de-passe d'essai é1");
        let c = consulter(&dossier, &u, -1).unwrap().unwrap();
        assert_eq!(c.exercice.code().to_string(), "2027");
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn l_exercice_precedent_et_les_anomalies_se_voient() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é deux {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let (dossier, u) = deux_exercices(&depot, "Mot-de-passe d'essai é1");

        let avant = consulter(&dossier, &u, 0).unwrap().unwrap();
        let apres = consulter(&dossier, &u, 1).unwrap().unwrap();
        assert_eq!(
            apres.precedent.as_ref().map(ToString::to_string),
            Some("2027".into())
        );
        // La colonne précédente de 2028 est la colonne courante de 2027.
        let courante = |c: &Contenu, r: &str, colonne: usize| {
            c.lignes(Onglet::Resultat)
                .into_iter()
                .find(|l| l.reference == r)
                .unwrap()
                .cellules[colonne]
                .clone()
        };
        assert_eq!(courante(&apres, "XI", 5), courante(&avant, "XI", 4));
        assert_eq!(courante(&apres, "XI", 4), "400\u{a0}000");
        assert!(
            apres
                .controles(Onglet::Bilan)
                .iter()
                .any(|t| t.contains("à-nouveaux"))
        );
        // Le compte sans poste est signalé avec son montant.
        let anomalies = avant.anomalies(Onglet::Bilan);
        let sans_poste = anomalies
            .iter()
            .find(|a| a.compte.as_str().starts_with("585"))
            .unwrap();
        assert_eq!(sans_poste.solde, Montant::new(250_000));
        assert!(
            avant
                .controles(Onglet::Bilan)
                .iter()
                .any(|t| t.contains("BZ"))
        );
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    /// Prépare un dossier d'essai pour les captures d'écran, dans
    /// `COMPTA_BANC_ETATS`.
    #[test]
    #[ignore = "banc des captures"]
    fn banc_des_captures() {
        let racine = std::env::var("COMPTA_BANC_ETATS").unwrap();
        let (mut d, u) = deux_exercices(
            &Depot::new(std::path::Path::new(&racine)),
            "Essai-captures-2027",
        );
        // De quoi montrer les questions : un amortissement partagé et un 4582.
        let plan = d.comptes(&u).unwrap();
        let detail = |prefixe: &str| {
            plan.iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
                .unwrap()
                .numero
                .clone()
        };
        let passer = |debit: &str, credit: &str, piece: &str| compta_domaine::Brouillard {
            journal: "VT".into(),
            date_valeur: NaiveDate::from_ymd_opt(2028, 3, 1),
            reference_piece: piece.into(),
            libelle: "Écriture d'essai, pièce n° 2".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: vec![
                compta_domaine::Ligne::new(detail(debit), Sens::Debit, Montant::new(9_000)),
                compta_domaine::Ligne::new(detail(credit), Sens::Credit, Montant::new(9_000)),
            ],
        };
        d.valider(
            &u,
            &[passer("681", "2818", "X-3"), passer("4582", "521", "X-4")],
            &Suivi::default(),
        )
        .unwrap();
    }

    #[test]
    fn les_reponses_les_repartitions_et_les_cases_se_relisent() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é cases {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let (mut d, u) = deux_exercices(&depot, "Mot-de-passe d'essai é1");
        let code = CodeExercice::nouveau("2028").unwrap();
        let parts = BTreeMap::from([("AE".to_string(), Montant::new(40))]);
        let cases = BTreeMap::from([("101.0".to_string(), "Filiale n° 1 é".to_string())]);
        garder_rattachement(&mut d, &u, "4582", false).unwrap();
        garder_repartition(&mut d, &u, &code, "2818", &parts).unwrap();
        garder_cases(&mut d, &u, &code, "4", &cases).unwrap();
        marquer_sans_objet(&mut d, &u, &code, "6", true).unwrap();

        assert_eq!(rattachements(&d).unwrap().get("4582"), Some(&false));
        assert_eq!(repartition(&d, &code).unwrap().get("2818"), Some(&parts));
        let c = consulter(&d, &u, 1).unwrap().unwrap();
        assert!(c.sans_objet.contains("6"));
        assert!(
            c.tableaux["4"]
                .tableaux
                .iter()
                .flat_map(|t| &t.lignes)
                .flat_map(|l| &l.cases)
                .any(|k| k.cle == "101.0" && k.texte == "Filiale n° 1 é")
        );
        // Sans compte 2818 au solde, la répartition enregistrée se dit non appliquée.
        assert!(
            c.controles(Onglet::Bilan)
                .iter()
                .any(|t| t.contains("n'est pas appliquée"))
        );
        drop(d);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn les_montants_tapes_se_lisent() {
        assert_eq!(
            lire_montant(" -1\u{a0}250 000 "),
            Some(Some(Montant::new(-1_250_000)))
        );
        assert_eq!(lire_montant(""), Some(None));
        assert_eq!(lire_montant("12,5"), None);
        assert_eq!(lire_montant("douze"), None);
    }

    #[test]
    fn les_notes_citees_sont_retrouvees() {
        let notes = liste_des_notes();
        assert_eq!(notes.len(), 46);
        assert_eq!(notes_citees("3C&28", &notes), ["3C", "28"]);
        assert_eq!(notes_citees("3e", &notes), ["3E"]);
        assert_eq!(notes_citees("15", &notes), ["15A", "15B"]);
        assert_eq!(notes_citees("8", &notes), ["8"]);
        assert!(notes_citees("", &notes).is_empty());
    }
}
