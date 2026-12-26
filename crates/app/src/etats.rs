//! Écran « États financiers ». La base n'est lue et écrite que par le fil de travail
//! ([`Lecteur`]) ; le fil de l'interface reçoit un contenu calculé et jette toute
//! réponse d'un choix abandonné.

mod export;
mod lecture;
mod notes;
#[cfg(test)]
mod relecture;
#[cfg(test)]
mod relecture_notes;
mod smt;
pub(crate) use smt::{montrer_a_ventiler, restant_a_ventiler};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::mpsc::Sender;

use compta_domaine::{CodeExercice, Montant, NumeroCompte, Sens};
use compta_stockage::{Dossier, Resultat, Systeme, Utilisateur};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};

use crate::session::{Lecteur, Ordre};
use crate::{
    CaseNoteUi, ChampRepartitionUi, CompteEtatUi, EtatsApi, FenetrePrincipale, LigneEtatUi,
    LigneNoteUi, MouvementUi, NoteUi, QuestionUi, TableauNoteUi,
};
use lecture::{Contenu, Detail, Ligne, Note, Onglet, consulter, montant};

const PANNE: &str = "La lecture s'est arrêtée sur une erreur inattendue.";
const FERME: &str = "Le dossier n'est plus ouvert.";
/// Plus grand montant saisi accepté, en valeur absolue.
const SAISIE_MAX: u64 = 999_999_999_999_999;
/// Ce que la lecture rend selon le système du dossier.
enum Recu {
    Normal(Box<Contenu>),
    MinimalTresorerie(Box<smt::Contenu>),
}

const SEUL: &str = "Votre rôle permet de lire, pas de modifier.";

struct Ecran {
    fenetre: Weak<FenetrePrincipale>,
    lecteur: Lecteur,
    /// Numéro de la dernière lecture demandée.
    generation: u64,
    detail_generation: u64,
    contenu: Option<Rc<Contenu>>,
    lignes: [Vec<Ligne>; 3],
    notes: Vec<Note>,
    /// Ligne dont la fiche est ouverte.
    ligne: Option<Ligne>,
    /// Textes de notes tapés et pas encore enregistrés, par exercice et numéro.
    brouillons: BTreeMap<(CodeExercice, &'static str), String>,
    /// Montants tapés et pas encore enregistrés, par exercice et référence.
    montants: BTreeMap<(CodeExercice, String), String>,
    /// Répartition en cours de frappe : (compte, poste) et texte.
    parts: BTreeMap<(CodeExercice, String, String), String>,
    /// Cases de notes tapées et pas enregistrées, par exercice et note.
    cases: BTreeMap<(CodeExercice, &'static str), BTreeMap<String, String>>,
}

/// Les questions d'un état, avec les montants en cours de frappe.
fn questions_ui(e: &Ecran, questions: &[lecture::Question]) -> ModelRc<QuestionUi> {
    let Some(contenu) = e.contenu.as_ref() else {
        return ModelRc::default();
    };
    let code = contenu.exercice.code().clone();
    let libelle = |reference: &str| -> SharedString {
        [&contenu.bilan.actif, &contenu.bilan.passif]
            .into_iter()
            .flat_map(|e| &e.postes)
            .find(|p| p.modele.reference == reference)
            .map(|p| p.modele.libelle.as_str().into())
            .unwrap_or_default()
    };
    modele(
        questions
            .iter()
            .map(|q| QuestionUi {
                compte: q.compte.as_str().into(),
                texte: q.texte.as_str().into(),
                choix: modele(q.choix.iter().map(|c| c.as_str().into()).collect()),
                choisi: q.choisi.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1),
                champs: modele(
                    q.champs
                        .iter()
                        .map(|(r, m)| ChampRepartitionUi {
                            reference: r.as_str().into(),
                            libelle: libelle(r),
                            texte: e
                                .parts
                                .get(&(code.clone(), q.compte.clone(), r.clone()))
                                .unwrap_or(m)
                                .as_str()
                                .into(),
                        })
                        .collect(),
                ),
            })
            .collect(),
    )
}

fn repondre(e: &mut Ecran, compte: String, exploitation: bool) {
    ecrire(
        e,
        Box::new(move |d, u| lecture::garder_rattachement(d, u, &compte, exploitation)),
        |e, f, fait| match fait {
            Ok(()) => afficher(e, f),
            Err(message) => f
                .global::<EtatsApi>()
                .set_question_erreur(message.as_str().into()),
        },
    );
}

/// Garde un montant de répartition tapé s'il diffère de l'enregistré.
fn taper_part(e: &mut Ecran, f: &FenetrePrincipale, compte: &str, reference: &str, texte: &str) {
    let Some(c) = e.contenu.clone() else { return };
    let enregistre = c
        .questions_bilan
        .iter()
        .find(|q| q.compte == compte)
        .and_then(|q| q.champs.iter().find(|(r, _)| r == reference))
        .map_or("", |(_, m)| m.as_str());
    let cle = (
        c.exercice.code().clone(),
        compte.to_string(),
        reference.to_string(),
    );
    if texte == enregistre {
        e.parts.remove(&cle);
    } else {
        e.parts.insert(cle, texte.into());
    }
    compter(e, f);
}

/// Enregistre la répartition tapée ; sa somme doit être le solde du compte.
fn repartir(e: &mut Ecran, f: &FenetrePrincipale, compte: String) {
    let api = f.global::<EtatsApi>();
    api.set_question_erreur("".into());
    let Some(c) = e.contenu.clone() else { return };
    let Some(q) = c.questions_bilan.iter().find(|q| q.compte == compte) else {
        return;
    };
    let mut parts = BTreeMap::new();
    for (reference, enregistre) in &q.champs {
        let tape = e
            .parts
            .get(&(c.exercice.code().clone(), compte.clone(), reference.clone()))
            .unwrap_or(enregistre);
        match lecture::lire_montant(tape) {
            Some(Some(m)) if m.unites().unsigned_abs() <= SAISIE_MAX => {
                parts.insert(reference.clone(), m);
            }
            Some(None) => {}
            _ => {
                api.set_question_erreur(format!("{reference} : montant illisible.").into());
                return;
            }
        }
    }
    if !parts.is_empty() && !compta_etats::repartition_valide(&parts, q.a_repartir) {
        api.set_question_erreur(
            format!(
                "La somme des postes doit être {} pour le compte {compte}, sans part de signe contraire.",
                montant(q.a_repartir)
            )
            .into(),
        );
        return;
    }
    let code = c.exercice.code().clone();
    let cle = compte.clone();
    let exercice = code.clone();
    ecrire(
        e,
        Box::new(move |d, u| lecture::garder_repartition(d, u, &code, &cle, &parts)),
        move |e, f, fait| match fait {
            Ok(()) => {
                e.parts.retain(|k, _| k.0 != exercice || k.1 != compte);
                compter(e, f);
                afficher(e, f);
            }
            Err(message) => f
                .global::<EtatsApi>()
                .set_question_erreur(message.as_str().into()),
        },
    );
}

/// Ce que le fichier exporté ne contient pas, faute d'enregistrement.
fn non_enregistres(onglet: Onglet) -> String {
    let mut absents = Vec::new();
    avec(|e, _| {
        let Some(code) = e.contenu.as_ref().map(|c| c.exercice.code().clone()) else {
            return;
        };
        absents = match onglet {
            Onglet::Notes => e
                .brouillons
                .keys()
                .filter(|k| k.0 == code)
                .chain(e.cases.keys().filter(|k| k.0 == code))
                .map(|k| format!("note {}", k.1))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
            Onglet::Flux => e
                .montants
                .keys()
                .filter(|k| k.0 == code)
                .map(|k| k.1.clone())
                .collect(),
            Onglet::Bilan => e
                .parts
                .keys()
                .filter(|k| k.0 == code)
                .map(|k| format!("répartition du compte {}", k.1))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
            Onglet::Resultat => Vec::new(),
        };
    });
    if absents.is_empty() {
        String::new()
    } else {
        format!(
            ". Non enregistré, absent du fichier : {}.",
            absents.join(", ")
        )
    }
}

/// Garde le montant tapé dans la fiche ouverte s'il diffère de l'enregistré.
fn garder_brouillon(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let Some(reference) = e.ligne.as_ref().map(|l| l.reference.clone()) else {
        return;
    };
    if !api.get_fiche_a_saisir() {
        return;
    }
    let tape = api.get_saisie_texte().to_string();
    let cle = (c.exercice.code().clone(), reference.clone());
    if tape
        == c.saisies
            .get(&reference)
            .map(|m| montant(*m))
            .unwrap_or_default()
    {
        e.montants.remove(&cle);
    } else {
        e.montants.insert(cle, tape);
    }
    compter(e, f);
}

/// Nombre de textes et de montants tapés et pas enregistrés.
fn compter(e: &Ecran, f: &FenetrePrincipale) {
    let nombre = e.brouillons.len()
        + e.montants.len()
        + e.cases.len()
        + smt::non_enregistrees()
        + e.parts
            .keys()
            .map(|k| (&k.0, &k.1))
            .collect::<std::collections::BTreeSet<_>>()
            .len();
    f.global::<EtatsApi>()
        .set_non_enregistres(i32::try_from(nombre).unwrap_or(i32::MAX));
}

thread_local! {
    static ECRAN: RefCell<Option<Ecran>> = const { RefCell::new(None) };
}

fn avec(action: impl FnOnce(&mut Ecran, &FenetrePrincipale)) {
    ECRAN.with(|e| {
        if let Ok(mut e) = e.try_borrow_mut()
            && let Some(e) = e.as_mut()
            && let Some(f) = e.fenetre.upgrade()
        {
            action(e, &f);
        }
    });
}

fn textes(valeurs: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        valeurs
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

fn modele<T: Clone + 'static>(valeurs: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(valeurs))
}

fn lignes_ui(lignes: &[Ligne]) -> ModelRc<LigneEtatUi> {
    modele(
        lignes
            .iter()
            .map(|l| LigneEtatUi {
                cellules: textes(l.cellules.iter().cloned()),
                fort: l.fort,
                ouvrable: l.ouvrable,
            })
            .collect(),
    )
}

/// Envoie la lecture de l'exercice choisi.
fn afficher(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    e.generation += 1;
    let generation = e.generation;
    let choix = crate::exercice::choisi();
    api.set_exercice(choix);
    // Autre exercice : rien des anciens chiffres ne reste à l'écran.
    // Sans choix (retour à l'exercice par défaut), celui qui est montré n'est
    // plus forcément le bon.
    let autre = choix < 0
        || if api.get_smt() {
            !api.get_code().is_empty()
                && usize::try_from(choix)
                    .ok()
                    .and_then(|r| api.get_exercices().row_data(r))
                    .is_some_and(|c| c != api.get_code())
        } else {
            e.contenu
                .as_ref()
                .is_some_and(|c| i32::try_from(c.rang).ok() != Some(choix))
        };
    if autre {
        vider(e, f);
    }
    api.set_occupe(true);
    api.set_erreur("".into());
    api.set_export_message("".into());
    let journal = smt::choix_du_journal(f);
    let fenetre = e.fenetre.clone();
    e.lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.map(|(dossier, u)| {
            catch_unwind(AssertUnwindSafe(|| {
                selon_systeme(dossier, u, choix, (journal.0.as_deref(), journal.1))
                    .map_err(|e| e.to_string())
            }))
            .unwrap_or_else(|_| Err(PANNE.into()))
        });
        let Some(lu) = lu else { return };
        let _ = fenetre.upgrade_in_event_loop(move |_| {
            avec(|e, f| recevoir(e, f, generation, lu));
        });
    }));
}

fn selon_systeme(
    dossier: &Dossier,
    u: &Utilisateur,
    choix: i32,
    journal: (Option<&str>, Option<usize>),
) -> lecture::Lu<Option<Recu>> {
    Ok(
        if dossier.pays_et_systeme()?.1 == Systeme::MinimalTresorerie {
            smt::consulter(dossier, u, choix, journal)?
                .map(|c| Recu::MinimalTresorerie(Box::new(c)))
        } else {
            consulter(dossier, u, choix)?.map(|c| Recu::Normal(Box::new(c)))
        },
    )
}

fn recevoir(
    e: &mut Ecran,
    f: &FenetrePrincipale,
    generation: u64,
    lu: Result<Option<Recu>, String>,
) {
    if e.generation != generation {
        return;
    }
    let api = f.global::<EtatsApi>();
    api.set_occupe(false);
    match lu {
        Ok(Some(Recu::MinimalTresorerie(c))) => {
            api.set_smt(true);
            smt::montrer(f, *c);
            if smt::suivre_demande(f) {
                afficher(e, f);
            }
        }
        Ok(Some(Recu::Normal(c))) => {
            let c = *c;
            api.set_smt(false);
            e.lignes = [Onglet::Bilan, Onglet::Resultat, Onglet::Flux].map(|o| c.lignes(o));
            api.set_exercices(textes(c.exercices.iter().cloned()));
            crate::exercice::retenir(c.rang);
            api.set_exercice(i32::try_from(c.rang).unwrap_or(0));
            api.set_code(c.exercice.code().to_string().into());
            api.set_precedent(
                c.precedent
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default()
                    .into(),
            );
            e.contenu = Some(Rc::new(c));
            montrer(e, f);
        }
        Ok(None) => vider(e, f),
        Err(message) => {
            vider(e, f);
            api.set_erreur(message.into());
        }
    }
}

/// Recopie le contenu lu à l'écran.
fn montrer(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    api.set_bilan_lignes(lignes_ui(&e.lignes[0]));
    api.set_resultat_lignes(lignes_ui(&e.lignes[1]));
    api.set_flux_lignes(lignes_ui(&e.lignes[2]));
    let fg = e.lignes[2].iter().position(|l| l.reference == "FG");
    api.set_flux_rang_fg(fg.map_or(-1, |i| i as i32));
    let alertes = |o| textes(c.controles(o));
    api.set_bilan_alertes(alertes(Onglet::Bilan));
    api.set_resultat_alertes(alertes(Onglet::Resultat));
    api.set_flux_alertes(alertes(Onglet::Flux));
    let anomalies = |o| {
        modele(
            c.anomalies(o)
                .iter()
                .map(|a| {
                    let precedent = c.precedent.is_some() && a.solde_precedent != Montant::ZERO;
                    CompteEtatUi {
                        compte: a.compte.as_str().into(),
                        libelle: c.libelle(a.compte.as_str()).into(),
                        montant: montant(a.solde).into(),
                        precedent: if precedent {
                            montant(a.solde_precedent).into()
                        } else {
                            "".into()
                        },
                        raison: c.raison(a).into(),
                        avant: precedent && a.solde == Montant::ZERO,
                    }
                })
                .collect(),
        )
    };
    api.set_bilan_anomalies(anomalies(Onglet::Bilan));
    api.set_resultat_anomalies(anomalies(Onglet::Resultat));
    api.set_flux_anomalies(anomalies(Onglet::Flux));
    api.set_bilan_questions(questions_ui(e, &c.questions_bilan));
    api.set_flux_questions(questions_ui(e, &c.questions_flux));
    let attend = |q: &[lecture::Question]| {
        i32::try_from(q.iter().filter(|q| !q.repondue).count()).unwrap_or(i32::MAX)
    };
    api.set_bilan_a_repondre(attend(&c.questions_bilan));
    api.set_flux_a_repondre(attend(&c.questions_flux));
    api.set_lecture_seule(if c.peut_saisir { "" } else { SEUL }.into());
    montrer_notes(e, f);
}

fn montrer_notes(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let code = c.exercice.code().clone();
    api.set_notes(modele(
        e.notes
            .iter()
            .map(|n| NoteUi {
                numero: n.numero.into(),
                titre: n.titre.into(),
                saisie: c.notes.contains_key(n.numero),
                sans_objet: c.sans_objet.contains(n.numero),
                brouillon: e.brouillons.contains_key(&(code.clone(), n.numero))
                    || e.cases.contains_key(&(code.clone(), n.numero)),
            })
            .collect(),
    ));
    choisir_note(e, f, api.get_note_choisie());
}

fn choisir_note(e: &mut Ecran, f: &FenetrePrincipale, rang: i32) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let Some(note) = usize::try_from(rang).ok().and_then(|r| e.notes.get(r)) else {
        return;
    };
    api.set_note_choisie(rang);
    api.set_note_titre(format!("Note {} : {}", note.numero, note.titre).into());
    api.set_note_page(note.page.into());
    api.set_note_citations(textes(c.citations(note.numero, &e.notes)));
    let portes = c.montants_cites(note.numero, &e.notes);
    api.set_note_question(
        if portes.is_empty() {
            String::new()
        } else {
            // Un poste par ligne : le dessin coupe aussi à l'espace insécable des
            // milliers, un montant ne doit pas finir une ligne.
            format!(
                "Marquer la note {} sans objet ? Les états portent pourtant un montant :\n{}",
                note.numero,
                portes.join("\n")
            )
        }
        .into(),
    );
    let enregistre = c.notes.get(note.numero).cloned().unwrap_or_default();
    let brouillon = e.brouillons.get(&(c.exercice.code().clone(), note.numero));
    let cle = (c.exercice.code().clone(), note.numero);
    api.set_note_modifiee(brouillon.is_some() || e.cases.contains_key(&cle));
    let sans_objet = c.sans_objet.contains(note.numero);
    api.set_note_sans_objet(sans_objet);
    let en_tableau = c.tableaux.get(note.numero);
    api.set_note_en_tableau(en_tableau.is_some());
    api.set_note_avertissements(textes(
        en_tableau
            .filter(|_| !sans_objet)
            .map(|t| t.avertissements.clone())
            .unwrap_or_default(),
    ));
    let tapees = e.cases.get(&cle);
    api.set_note_tableaux(modele(
        en_tableau
            .filter(|_| !sans_objet)
            .into_iter()
            .flat_map(|t| &t.tableaux)
            .map(|t| TableauNoteUi {
                colonnes: textes(t.colonnes.clone()),
                lignes: modele(
                    t.lignes
                        .iter()
                        .map(|l| LigneNoteUi {
                            libelle: l.libelle.as_str().into(),
                            source: l.source.as_str().into(),
                            total: l.total,
                            cases: modele(
                                l.cases
                                    .iter()
                                    .map(|k| CaseNoteUi {
                                        cle: k.cle.as_str().into(),
                                        editable: k.editable,
                                        texte: tapees
                                            .and_then(|t| t.get(&k.cle))
                                            .unwrap_or(&k.texte)
                                            .as_str()
                                            .into(),
                                    })
                                    .collect(),
                            ),
                        })
                        .collect(),
                ),
            })
            .collect(),
    ));
    api.set_note_texte(brouillon.cloned().unwrap_or(enregistre).into());
    api.set_note_message("".into());
}

/// Le texte tapé reste, enregistré ou non.
fn modifier_note(e: &mut Ecran, f: &FenetrePrincipale, texte: &str) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let rang = usize::try_from(api.get_note_choisie()).unwrap_or(usize::MAX);
    let Some(note) = e.notes.get(rang) else {
        return;
    };
    let cle = (c.exercice.code().clone(), note.numero);
    let modifiee = c.notes.get(note.numero).map_or("", String::as_str) != texte;
    if modifiee {
        e.brouillons.insert(cle, texte.into());
    } else {
        e.brouillons.remove(&cle);
    }
    let modifiee_ou_cases = modifiee
        || e.cases
            .contains_key(&(c.exercice.code().clone(), note.numero));
    api.set_note_modifiee(modifiee_ou_cases);
    api.set_note_message("".into());
    compter(e, f);
    let ui = api.get_notes();
    if let Some(mut n) = ui.row_data(rang) {
        n.brouillon = modifiee_ou_cases;
        ui.set_row_data(rang, n);
    }
}

/// Une case tapée reste, enregistrée ou non.
fn modifier_case(e: &mut Ecran, f: &FenetrePrincipale, cle: String, texte: String) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let rang = usize::try_from(api.get_note_choisie()).unwrap_or(usize::MAX);
    let Some(numero) = e.notes.get(rang).map(|n| n.numero) else {
        return;
    };
    // Le modèle suit la frappe : une case redessinée (fenêtre redimensionnée)
    // montre ce qui a été tapé.
    for t in api.get_note_tableaux().iter() {
        for l in t.lignes.iter() {
            for (rang, mut k) in l.cases.iter().enumerate() {
                if k.cle == cle.as_str() {
                    k.texte = texte.as_str().into();
                    l.cases.set_row_data(rang, k);
                }
            }
        }
    }
    e.cases
        .entry((c.exercice.code().clone(), numero))
        .or_default()
        .insert(cle, texte);
    api.set_note_modifiee(true);
    api.set_note_message("".into());
    compter(e, f);
}

fn basculer_sans_objet(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let rang = usize::try_from(api.get_note_choisie()).unwrap_or(usize::MAX);
    let Some(numero) = e.notes.get(rang).map(|n| n.numero) else {
        return;
    };
    let code = c.exercice.code().clone();
    let marque = !c.sans_objet.contains(numero);
    ecrire(
        e,
        Box::new(move |d, u| lecture::marquer_sans_objet(d, u, &code, numero, marque)),
        |e, f, fait| match fait {
            Ok(()) => afficher(e, f),
            Err(message) => f
                .global::<EtatsApi>()
                .set_note_message(message.as_str().into()),
        },
    );
}

type Modification = Box<dyn FnOnce(&mut Dossier, &Utilisateur) -> Resultat<()> + Send>;

/// Écrit sur le fil de travail puis rend la main à `suite` sur celui de l'interface.
fn ecrire(
    e: &Ecran,
    modification: Modification,
    suite: impl FnOnce(&mut Ecran, &FenetrePrincipale, Result<(), String>) + Send + 'static,
) {
    let fenetre = e.fenetre.clone();
    e.lecteur.ecrire(Box::new(move |ouvert| {
        let fait = match ouvert {
            Some((dossier, u)) => modification(dossier, u).map_err(|e| e.to_string()),
            None => Err(FERME.into()),
        };
        let _ = fenetre.upgrade_in_event_loop(move |_| {
            avec(|e, f| suite(e, f, fait));
        });
    }));
}

fn enregistrer_note(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let rang = usize::try_from(api.get_note_choisie()).unwrap_or(usize::MAX);
    let Some(numero) = e.notes.get(rang).map(|n| n.numero) else {
        return;
    };
    let code = c.exercice.code().clone();
    let cle = (code.clone(), numero);
    let texte = e.brouillons.get(&cle).cloned();
    let cases = e.cases.get(&cle).cloned().unwrap_or_default();
    if texte.is_none() && cases.is_empty() {
        return;
    }
    let (garde, gardees) = (texte.clone(), cases.clone());
    ecrire(
        e,
        Box::new(move |d, u| {
            if let Some(garde) = garde {
                lecture::garder_note(d, u, &code, numero, &garde)?;
            }
            if gardees.is_empty() {
                return Ok(());
            }
            lecture::garder_cases(d, u, &code, numero, &gardees)
        }),
        move |e, f, fait| match fait {
            Ok(()) => {
                // Retapé entre-temps : le nouveau texte reste à enregistrer.
                if e.brouillons.get(&cle) == texte.as_ref() {
                    e.brouillons.remove(&cle);
                }
                if e.cases.get(&cle) == Some(&cases) {
                    e.cases.remove(&cle);
                }
                compter(e, f);
                afficher(e, f);
            }
            Err(message) => f.global::<EtatsApi>().set_note_message(message.into()),
        },
    );
}

fn fermer_fiche(e: &mut Ecran, f: &FenetrePrincipale) {
    garder_brouillon(e, f);
    let api = f.global::<EtatsApi>();
    e.detail_generation += 1;
    e.ligne = None;
    api.set_fiche_ouverte(false);
    api.set_fiche_rang(-1);
}

/// La fiche d'une ligne : ses comptes, ou sa saisie.
fn ouvrir(e: &mut Ecran, f: &FenetrePrincipale, onglet: i32, rang: i32) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let Some(ligne) = usize::try_from(onglet)
        .ok()
        .and_then(|o| e.lignes.get(o))
        .and_then(|l| l.get(usize::try_from(rang).ok()?))
        .filter(|l| l.ouvrable)
        .cloned()
    else {
        return;
    };
    garder_brouillon(e, f);
    let flux = Onglet::depuis(onglet) == Onglet::Flux;
    let a_saisir = flux && compta_etats::A_SAISIR.contains(&ligne.reference.as_str());
    // Le titre ne porte que la référence : le libellé entier se lit dessous.
    let mut infos = vec![ligne.cellules[1].clone()];
    if a_saisir {
        let brouillon = e
            .montants
            .get(&(c.exercice.code().clone(), ligne.reference.clone()));
        if brouillon.is_some() {
            infos.push("Montant tapé, pas encore enregistré.".into());
        }
        infos.push(
            "Montant saisi, non calculé. Un décaissement se tape avec le signe moins. \
             Champ vidé : la ligne redevient à saisir."
                .to_string(),
        );
        api.set_saisie_texte(
            brouillon
                .cloned()
                .or_else(|| c.saisies.get(&ligne.reference).map(|m| montant(*m)))
                .unwrap_or_default()
                .into(),
        );
        api.set_saisie_erreur("".into());
    } else {
        if flux {
            infos.push("Part de chaque compte dans le flux (variation ou résultat).".into());
        }
        if ligne.statut != compta_etats::Statut::Lu {
            infos.push(
                "Rattachement des comptes déduit ou incertain dans la source : à faire relire \
                 par un comptable."
                    .into(),
            );
        }
    }
    api.set_fiche_a_saisir(a_saisir);
    let titre = if ligne.reference.is_empty() {
        "Total"
    } else {
        ligne.reference.as_str()
    };
    api.set_fiche_titre(titre.into());
    api.set_fiche_infos(textes(infos));
    // Flux précédent non calculé : ses parts ne valent pas 0, elles manquent.
    let avec_precedent = c.precedent.is_some()
        && !(flux && ligne.cellules.last().is_some_and(|v| v == "Non calculé"));
    api.set_fiche_comptes(modele(
        ligne
            .composants
            .iter()
            .map(|p| CompteEtatUi {
                compte: p.compte.as_str().into(),
                libelle: c.libelle(p.compte.as_str()).into(),
                montant: montant(p.montant).into(),
                precedent: if avec_precedent {
                    montant(p.precedent).into()
                } else {
                    "".into()
                },
                raison: "".into(),
                avant: avec_precedent && p.montant == Montant::ZERO,
            })
            .chain(ligne.saisis.iter().map(|s| CompteEtatUi {
                compte: "".into(),
                libelle: s.titre.as_str().into(),
                montant: montant(s.montant).into(),
                precedent: match s.precedent {
                    Some(p) if avec_precedent => montant(p).into(),
                    _ => "".into(),
                },
                raison: "montant saisi".into(),
                avant: false,
            }))
            .collect(),
    ));
    api.set_fiche_compte("".into());
    api.set_fiche_rang(rang);
    api.set_fiche_ouverte(true);
    e.detail_generation += 1;
    e.ligne = Some(ligne);
}

/// Les écritures d'un compte, de l'exercice montré ou du précédent.
fn ouvrir_compte(e: &mut Ecran, f: &FenetrePrincipale, compte: &str, precedent: bool) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let code = match (&c.precedent, precedent) {
        (Some(code), true) => code.clone(),
        (None, true) => return,
        (_, false) => c.exercice.code().clone(),
    };
    let Ok(numero) = NumeroCompte::nouveau(compte) else {
        return;
    };
    // Compte étranger à la ligne ouverte (signalé sous l'état) : « Revenir » ferme.
    if e.ligne
        .as_ref()
        .is_some_and(|l| l.composants.iter().all(|p| p.compte != numero))
    {
        fermer_fiche(e, f);
    }
    api.set_fiche_compte(compte.into());
    api.set_fiche_compte_titre(format!("{compte} {}", c.libelle(compte)).into());
    api.set_fiche_precedent(precedent);
    api.set_fiche_resume("Lecture des écritures...".into());
    api.set_fiche_mouvements(ModelRc::default());
    if !api.get_fiche_ouverte() {
        api.set_fiche_titre("Écritures du compte".into());
        api.set_fiche_infos(ModelRc::default());
        api.set_fiche_comptes(ModelRc::default());
        api.set_fiche_a_saisir(false);
        api.set_fiche_ouverte(true);
    }
    e.detail_generation += 1;
    let generation = e.detail_generation;
    let fenetre = e.fenetre.clone();
    e.lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.map(|(dossier, u)| {
            lecture::ecritures(dossier, u, &code, &numero).map_err(|e| e.to_string())
        });
        let Some(lu) = lu else { return };
        let _ = fenetre.upgrade_in_event_loop(move |_| {
            avec(|e, f| montrer_detail(e, f, generation, lu));
        });
    }));
}

fn montrer_detail(
    e: &mut Ecran,
    f: &FenetrePrincipale,
    generation: u64,
    lu: Result<Detail, String>,
) {
    if e.detail_generation != generation {
        return;
    }
    let api = f.global::<EtatsApi>();
    match lu {
        Ok(detail) => {
            api.set_fiche_resume(detail.resume.into());
            api.set_fiche_mouvements(modele(
                detail
                    .mouvements
                    .into_iter()
                    .map(|m| MouvementUi {
                        entete: format!(
                            "{} · {} · {}",
                            m.date.format("%d/%m/%Y"),
                            m.journal,
                            m.piece
                        )
                        .into(),
                        libelle: m.libelle.into(),
                        montant: match m.sens {
                            Sens::Debit => format!("Débit {}", montant(m.montant)),
                            Sens::Credit => format!("Crédit {}", montant(m.montant)),
                        }
                        .into(),
                    })
                    .collect(),
            ));
        }
        Err(message) => api.set_fiche_resume(message.into()),
    }
}

/// Des écritures, revenir aux comptes de la ligne ; sans ligne, fermer.
fn retour(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    if e.ligne.is_some() && !api.get_fiche_compte().is_empty() {
        e.detail_generation += 1;
        api.set_fiche_compte("".into());
    } else {
        fermer_fiche(e, f);
    }
}

fn enregistrer_saisie(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    let Some(c) = e.contenu.clone() else { return };
    let Some(reference) = e.ligne.as_ref().map(|l| l.reference.clone()) else {
        return;
    };
    let Some(valeur) = lecture::lire_montant(&api.get_saisie_texte()) else {
        api.set_saisie_erreur(
            "Tapez un montant entier en chiffres, avec le signe moins pour un décaissement.".into(),
        );
        return;
    };
    if valeur.is_some_and(|m| m.unites().unsigned_abs() > SAISIE_MAX) {
        api.set_saisie_erreur("Montant trop grand : quinze chiffres au plus.".into());
        return;
    }
    let code = c.exercice.code().clone();
    let cle = (code.clone(), reference.clone());
    ecrire(
        e,
        Box::new(move |d, u| lecture::garder_saisie(d, u, &code, &reference, valeur)),
        move |e, f, fait| match fait {
            Ok(()) => {
                // Enregistré : plus rien à garder de la fiche.
                e.montants.remove(&cle);
                e.ligne = None;
                compter(e, f);
                fermer_fiche(e, f);
                afficher(e, f);
            }
            Err(message) => f.global::<EtatsApi>().set_saisie_erreur(message.into()),
        },
    );
}

/// Retire de l'écran tout ce qui a été lu.
fn vider(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    fermer_fiche(e, f);
    e.contenu = None;
    e.lignes = Default::default();
    api.set_code("".into());
    api.set_precedent("".into());
    api.set_bilan_lignes(ModelRc::default());
    api.set_resultat_lignes(ModelRc::default());
    api.set_flux_lignes(ModelRc::default());
    api.set_bilan_alertes(ModelRc::default());
    api.set_resultat_alertes(ModelRc::default());
    api.set_flux_alertes(ModelRc::default());
    api.set_bilan_anomalies(ModelRc::default());
    api.set_resultat_anomalies(ModelRc::default());
    api.set_flux_anomalies(ModelRc::default());
    api.set_bilan_questions(ModelRc::default());
    api.set_flux_questions(ModelRc::default());
    api.set_question_erreur("".into());
    api.set_volet(0);
    api.set_note_tableaux(ModelRc::default());
    api.set_note_avertissements(ModelRc::default());
    api.set_note_en_tableau(false);
    api.set_note_sans_objet(false);
    api.set_note_question("".into());
    api.set_notes(ModelRc::default());
    api.set_note_titre("".into());
    api.set_note_page("".into());
    api.set_note_citations(ModelRc::default());
    api.set_note_texte("".into());
    api.set_note_modifiee(false);
    api.set_note_message("".into());
    api.set_saisie_texte("".into());
    api.set_saisie_erreur("".into());
    api.set_fiche_titre("".into());
    api.set_fiche_infos(ModelRc::default());
    api.set_fiche_comptes(ModelRc::default());
    api.set_fiche_compte("".into());
    api.set_fiche_compte_titre("".into());
    api.set_fiche_resume("".into());
    api.set_fiche_mouvements(ModelRc::default());
    api.set_lecture_seule("".into());
    smt::vider(f);
}

/// Dossier refermé : rien de lui ne reste, ni à l'écran ni dans les choix.
fn oublier(e: &mut Ecran, f: &FenetrePrincipale) {
    let api = f.global::<EtatsApi>();
    e.generation += 1;
    vider(e, f);
    e.brouillons.clear();
    e.montants.clear();
    e.parts.clear();
    e.cases.clear();
    smt::oublier(f);
    api.set_smt(false);
    compter(e, f);
    api.set_exercices(ModelRc::default());
    crate::exercice::choisir(-1);
    api.set_exercice(-1);
    api.set_onglet(0);
    api.set_note_choisie(0);
    api.set_occupe(false);
    api.set_erreur("".into());
    api.set_export_message("".into());
}

/// Le dialogue, le rendu et l'écriture du fichier se font sur un fil à part.
fn exporter(f: &FenetrePrincipale, lecteur: &Lecteur, format: i32) {
    let api = f.global::<EtatsApi>();
    // Pendant la lecture, l'écran ne dit pas encore quel exercice partirait.
    if api.get_export_en_cours() || api.get_occupe() {
        return;
    }
    let rang_onglet = api.get_onglet();
    let onglet = Onglet::depuis(rang_onglet);
    let exercice = api.get_exercice();
    let format = export::Format::depuis(format);
    let (nom, absents) = if api.get_smt() {
        let absents = if onglet == Onglet::Notes {
            smt::notes_en_attente(&api.get_code())
        } else {
            Vec::new()
        };
        let absents = if absents.is_empty() {
            String::new()
        } else {
            format!(
                ". Non enregistré, absent du fichier : {}.",
                absents.join(", ")
            )
        };
        (export::nom_smt(onglet, &api.get_code(), format), absents)
    } else {
        (
            export::nom_propose(onglet, &api.get_code(), format),
            non_enregistres(onglet),
        )
    };
    let journal = smt::choix_du_journal(f);
    api.set_export_en_cours(true);
    api.set_export_message("".into());
    let (faible, lecteur) = (f.as_weak(), lecteur.clone());
    std::thread::spawn(move || {
        let suite = catch_unwind(AssertUnwindSafe(|| {
            let prepare = match export::lire(&lecteur, exercice, onglet, journal) {
                Ok(p) => p,
                Err(message) => return Some(Err(message)),
            };
            export::choisir_fichier(&nom, format).map(|chemin| {
                export::ecrire(&lecteur, &prepare, format, &chemin)
                    .map(|message| format!("{message}{absents}"))
            })
        }))
        .unwrap_or_else(|_| {
            Some(Err(
                "L'export s'est arrêté sur une erreur inattendue.".into()
            ))
        });
        let _ = faible.upgrade_in_event_loop(move |f| {
            let api = f.global::<EtatsApi>();
            api.set_export_en_cours(false);
            // Dialogue refermé : rien à dire.
            let Some(suite) = suite else {
                return;
            };
            api.set_export_echec(suite.is_err());
            api.set_export_message(suite.unwrap_or_else(|e| e).into());
        });
    });
}

/// Les valeurs tapées dans les cases, pour les essais à l'écran.
#[cfg(test)]
pub(crate) fn cases_tapees() -> Vec<String> {
    ECRAN.with(|e| {
        e.borrow().as_ref().map_or_else(Vec::new, |e| {
            e.cases.values().flat_map(|c| c.values().cloned()).collect()
        })
    })
}

pub(crate) fn installer(f: &FenetrePrincipale, envoi: Sender<Ordre>) {
    let lecteur = Lecteur::new(envoi);
    ECRAN.with(|e| {
        *e.borrow_mut() = Some(Ecran {
            fenetre: f.as_weak(),
            lecteur: lecteur.clone(),
            generation: 0,
            detail_generation: 0,
            contenu: None,
            lignes: Default::default(),
            notes: lecture::liste_des_notes(),
            ligne: None,
            brouillons: BTreeMap::new(),
            montants: BTreeMap::new(),
            parts: BTreeMap::new(),
            cases: BTreeMap::new(),
        });
    });
    smt::installer(f);
    let api = f.global::<EtatsApi>();
    api.on_afficher(|| {
        avec(|e, f| {
            fermer_fiche(e, f);
            afficher(e, f);
        })
    });
    api.on_ouvrir(|onglet, rang| avec(|e, f| ouvrir(e, f, onglet, rang)));
    api.on_ouvrir_compte(|compte, precedent| avec(|e, f| ouvrir_compte(e, f, &compte, precedent)));
    api.on_retour(|| avec(retour));
    api.on_fermer_fiche(|| avec(fermer_fiche));
    api.on_enregistrer_saisie(|| avec(enregistrer_saisie));
    api.on_choisir_note(|rang| avec(|e, f| choisir_note(e, f, rang)));
    api.on_modifier_note(|texte| avec(|e, f| modifier_note(e, f, &texte)));
    api.on_enregistrer_note(|| avec(enregistrer_note));
    api.on_modifier_case(|cle, texte| {
        avec(|e, f| modifier_case(e, f, cle.to_string(), texte.to_string()))
    });
    api.on_basculer_sans_objet(|| avec(basculer_sans_objet));
    api.on_oublier(|| avec(oublier));
    api.on_repondre(|compte, rang| avec(|e, _| repondre(e, compte.to_string(), rang == 0)));
    api.on_champ_reparti(|compte, reference, texte| {
        avec(|e, f| taper_part(e, f, compte.as_str(), reference.as_str(), texte.as_str()))
    });
    api.on_repartir(|compte| avec(|e, f| repartir(e, f, compte.to_string())));
    let faible = f.as_weak();
    api.on_exporter(move |format| {
        if let Some(f) = faible.upgrade() {
            exporter(&f, &lecteur, format);
        }
    });
}
