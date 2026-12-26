//! États du Système minimal de trésorerie dans la page des états financiers :
//! lecture et calcul sur le fil de travail, ventilations et notes gardées.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use chrono::Datelike;
use compta_domaine::{
    CodeExercice, EcritureValidee, Exercice, Montant, NumeroCompte, RefEcriture, Sens,
};
use compta_editions::Livre;
use compta_editions::etats::{self as modeles, Signalement, VENTILATIONS_SMT};
use compta_etats::smt::{
    Case, EtatVentilation, HORS_RESULTAT_NOTE_4, JournalSmt, LigneSmt, Motif, NoteSmt, Rubrique,
    Smt, Ventilations, calculer, journal_tresorerie, mouvement_tresorerie, notes,
    ventilation_acceptee,
};
use compta_stockage::{Dossier, Droit, ENTREPRISE_INDIVIDUELLE, Systeme, Utilisateur};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use super::lecture::{self, Lu, montant};
use super::{afficher, avec, ecrire, modele, textes};
use crate::{
    ChampVentilationUi, ElementSmtUi, EtatsApi, FenetrePrincipale, LigneEtatUi, ListeSmtUi,
    MouvementUi, NoteSmtUi, Page, SmtApi, TotalSmtUi,
};

/// Dit sous chaque état : le texte officiel ne rattache aucun compte.
const CHOIX: &str = "Choix du logiciel, non cité par le texte officiel : le rattachement des \
                     comptes aux lignes et la ventilation des recettes et des dépenses.";
/// Rubriques d'une ventilation, dans l'ordre de la fiche ; 0 : hors résultat.
const SANS_VENTILER: &str = "Votre rôle ne permet ni de ventiler ni de modifier les notes : il faut \
                             le droit de paramétrer le dossier.";
/// Code gardé des achats de matières et fournitures (ligne 5).
const MATIERES: u8 = 11;
const RUBRIQUES: [u8; 10] = [2, 3, 5, MATIERES, 6, 7, 8, 9, 10, 0];

fn rubrique(code: u8) -> Rubrique {
    if code == 0 {
        Rubrique::Hors
    } else if code == MATIERES {
        Rubrique::Matieres
    } else {
        Rubrique::Ligne(code)
    }
}

/// Tout ce qu'un exercice montre au Système minimal.
#[derive(Debug, Clone)]
pub(crate) struct Contenu {
    pub exercices: Vec<String>,
    pub rang: usize,
    pub exercice: Exercice,
    pub precedent: Option<CodeExercice>,
    pub smt: Smt,
    /// Comptes de trésorerie mouvementés, un journal chacun.
    pub comptes: Vec<NumeroCompte>,
    pub compte: usize,
    pub mois: Vec<chrono::NaiveDate>,
    pub mois_choisi: usize,
    pub journal: JournalSmt,
    pub notes: Vec<NoteSmt>,
    pub saisies: BTreeMap<String, String>,
    pub ventilations: Ventilations,
    /// Écritures de l'exercice et du précédent.
    pub ecritures: BTreeMap<RefEcriture, EcritureValidee>,
    pub libelles: HashMap<String, String>,
    pub peut_saisir: bool,
    /// Exercices clos : leurs ventilations ne se modifient plus.
    pub clos: BTreeSet<CodeExercice>,
    /// Pas d'à-nouveaux, fiche incomplète, exercice vide.
    pub communs: Vec<String>,
}

fn nom_du_mois(d: chrono::NaiveDate) -> String {
    const MOIS: [&str; 12] = [
        "Janvier",
        "Février",
        "Mars",
        "Avril",
        "Mai",
        "Juin",
        "Juillet",
        "Août",
        "Septembre",
        "Octobre",
        "Novembre",
        "Décembre",
    ];
    format!("{} {}", MOIS[d.month0() as usize], d.year())
}

/// `journal` : compte et rang du mois demandés ; absents, le premier compte et
/// son dernier mois mouvementé.
pub(crate) fn consulter(
    dossier: &Dossier,
    u: &Utilisateur,
    choix: i32,
    journal: (Option<&str>, Option<usize>),
) -> Lu<Option<Contenu>> {
    let calendrier = dossier.calendrier(u)?;
    let exercices = calendrier.exercices();
    let Some(rang) = crate::exercice::rang(&calendrier, choix) else {
        return Ok(None);
    };
    let exercice = exercices[rang].clone();
    let toutes = dossier.ecritures_apres(u, 0, u32::MAX)?;
    let de = |decalage: usize| -> Vec<EcritureValidee> {
        rang.checked_sub(decalage)
            .map(|r| {
                toutes
                    .iter()
                    .filter(|e| e.donnees().exercice == *exercices[r].code())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    };
    let (n, n1, n2) = (de(0), de(1), de(2));
    let avant = (!n1.is_empty()).then_some(n1.as_slice());
    let avant_avant = (!n2.is_empty()).then_some(n2.as_slice());

    let ventilations = ventilations_de(dossier, u)?;
    let smt = calculer(&n, avant, avant_avant, &ventilations)?;

    let mut comptes: Vec<NumeroCompte> = n
        .iter()
        .flat_map(EcritureValidee::lignes)
        .map(|l| &l.compte)
        .filter(|c| c.as_str().starts_with('5') && !c.as_str().starts_with("59"))
        .cloned()
        .collect();
    comptes.sort();
    comptes.dedup();
    let compte = journal
        .0
        .and_then(|c| comptes.iter().position(|x| x.as_str() == c))
        .unwrap_or(0);
    let mois: Vec<chrono::NaiveDate> = exercice.periodes().iter().map(|p| p.debut).collect();
    let dernier_mouvemente = comptes.get(compte).and_then(|c| {
        let date = n
            .iter()
            .filter(|e| e.lignes().iter().any(|l| l.compte == *c))
            .map(|e| e.donnees().date_enregistrement)
            .max()?;
        mois.iter()
            .position(|m| (m.year(), m.month()) == (date.year(), date.month()))
    });
    let mois_choisi = journal
        .1
        .filter(|m| *m < mois.len())
        .or(dernier_mouvemente)
        .unwrap_or_else(|| mois.len().saturating_sub(1));
    let lignes_du_journal = match (comptes.get(compte), mois.get(mois_choisi)) {
        (Some(c), Some(m)) => journal_tresorerie(&n, c, *m, &ventilations)?,
        _ => JournalSmt::default(),
    };

    let code = exercice.code().clone();
    let notes = notes(&n, avant)?;
    let saisies = lecture::notes_saisies(dossier, &code)?;
    let libelles = compta_plan::libelles_affiches(
        dossier
            .comptes(u)?
            .iter()
            .map(|c| (c.numero.as_str(), c.libelle.as_str())),
    )
    .into_iter()
    .collect();
    let mut communs = Vec::new();
    if n.is_empty() {
        communs.push(format!(
            "Aucune écriture validée dans l'exercice {code} : les états sont vides."
        ));
    }
    let fiche = dossier.fiche(u)?;
    if fiche.immatriculation.trim().is_empty() || fiche.numero_fiscal.trim().is_empty() {
        communs.push(
            "RCCM ou IFU non renseigné : à compléter dans Paramètres avant les états officiels."
                .into(),
        );
    }
    if avant.is_some() && !n.iter().any(|e| e.donnees().journal.as_str() == "AN") {
        communs.push(format!(
            "L'exercice {code} n'a pas d'à-nouveaux : les soldes d'ouverture manquent."
        ));
    }
    let precedent = avant.map(|_| exercices[rang - 1].code().clone());
    Ok(Some(Contenu {
        exercices: exercices.iter().map(|e| e.code().to_string()).collect(),
        rang,
        exercice,
        precedent,
        smt,
        comptes,
        compte,
        mois,
        mois_choisi,
        journal: lignes_du_journal,
        notes,
        saisies,
        ventilations,
        ecritures: n
            .into_iter()
            .chain(n1)
            .map(|e| (e.reference(), e))
            .collect(),
        libelles,
        peut_saisir: u.role.autorise(Droit::Parametrer),
        clos: exercices
            .iter()
            .filter(|x| x.periodes().iter().all(|p| p.close))
            .map(|x| x.code().clone())
            .collect(),
        communs,
    }))
}

fn case(c: &Case, precedent: bool) -> String {
    match c {
        Ok(m) => montant(*m),
        Err(Motif::SansExercicePrecedent) if precedent => String::new(),
        Err(Motif::ASaisir) => "À saisir".into(),
        Err(_) => "Non calculé".into(),
    }
}

/// Les raisons des cases non calculées, chacune une fois.
fn motifs(lignes: &[LigneSmt]) -> Vec<String> {
    let mut textes: Vec<String> = Vec::new();
    for c in lignes.iter().flat_map(|l| [&l.montant, &l.precedent]) {
        if let Err(m) = c
            && *m != Motif::SansExercicePrecedent
        {
            let texte = m.to_string();
            if !textes.contains(&texte) {
                textes.push(texte);
            }
        }
    }
    textes
}

impl Contenu {
    pub(crate) fn libelle(&self, compte: &str) -> &str {
        self.libelles.get(compte).map_or("", String::as_str)
    }

    fn anomalies(&self) -> Vec<String> {
        self.smt
            .anomalies
            .iter()
            .map(|a| {
                format!(
                    "Compte {} sans ligne au bilan : {}.",
                    a.compte.as_str(),
                    montant(a.solde)
                )
            })
            .collect()
    }

    /// Ce qui se dit sous un état, à l'écran comme dans le fichier : 0 bilan,
    /// 1 compte de résultat, 2 journal, 3 notes.
    pub(crate) fn messages(&self, onglet: usize) -> Vec<String> {
        let mut textes = self.communs.clone();
        let smt = &self.smt;
        match onglet {
            0 => {
                textes.extend(motifs(&smt.passif));
                textes.extend(self.anomalies());
                if smt.resultat_anterieur != Montant::ZERO {
                    let (cote, m) = if smt.resultat_anterieur.unites() < 0 {
                        (
                            "créditeur",
                            smt.resultat_anterieur.oppose().unwrap_or_default(),
                        )
                    } else {
                        ("débiteur", smt.resultat_anterieur)
                    };
                    textes.push(format!(
                        "Résultat antérieur resté au compte 13, non affecté : solde {cote} {}.",
                        montant(m)
                    ));
                }
            }
            1 => textes.extend(motifs(&smt.resultat)),
            _ => {}
        }
        if onglet < 3 {
            // Le renvoi (1) des immobilisations n'a de sens que sous le bilan.
            textes.extend(
                smt.mentions
                    .iter()
                    .filter(|m| onglet == 0 || !m.starts_with("(1)"))
                    .cloned(),
            );
        }
        if onglet == 2 {
            let lignes = |f: fn(&EtatVentilation) -> bool| {
                self.journal.lignes.iter().filter(|l| f(&l.etat)).count()
            };
            let a_ventiler = lignes(|e| *e == EtatVentilation::AVentiler);
            if a_ventiler > 0 {
                textes.push(format!(
                    "Journal : {a_ventiler} ligne(s) à ventiler, colonnes vides."
                ));
            }
            if lignes(|e| {
                matches!(
                    e,
                    EtatVentilation::Ailleurs(_) | EtatVentilation::NonRepartie
                )
            }) > 0
            {
                textes.push(
                    "Écriture à plusieurs comptes de trésorerie : le partage de sa ventilation \
                     entre leurs journaux est un choix du logiciel."
                        .into(),
                );
            }
            textes.push(
                "Un journal par compte : choix du logiciel. La NOTE 4 (p. 1077) parle d'un \
                 journal unique de trésorerie, le NB (p. 1086) d'un journal par banque et d'un \
                 journal pour la caisse."
                    .into(),
            );
            let servie = self
                .journal
                .lignes
                .iter()
                .any(|l| l.ventilation.iter().any(|v| v.0 == HORS_RESULTAT_NOTE_4));
            if servie {
                textes.push(format!(
                    "Colonne « {} » ajoutée par le logiciel, comme le permet le NB de la note 4.",
                    VENTILATIONS_SMT[9]
                ));
            }
        }
        textes.push(CHOIX.into());
        textes
    }

    fn bilan_lignes(&self) -> Vec<(Vec<String>, bool, bool)> {
        let ligne = |l: &LigneSmt| {
            (
                vec![
                    l.libelle.clone(),
                    l.note.clone(),
                    case(&l.montant, false),
                    case(&l.precedent, true),
                ],
                false,
                !l.comptes.is_empty(),
            )
        };
        let titre = |t: &str| (vec![t.to_string()], true, false);
        let (total, total1) = self
            .smt
            .total_actif
            .map_or((None, None), |(n, n1)| (Some(n), n1));
        let mut lignes = vec![titre("ACTIF")];
        lignes.extend(self.smt.actif.iter().map(ligne));
        lignes.push((
            vec![
                "Total actif".into(),
                String::new(),
                total.map_or_else(|| "Non calculé".into(), montant),
                total1.map(montant).unwrap_or_default(),
            ],
            true,
            false,
        ));
        lignes.push(titre("PASSIF"));
        lignes.extend(self.smt.passif.iter().map(ligne));
        lignes.push((
            vec![
                "Total passif".into(),
                String::new(),
                "Non calculé".into(),
                "Non calculé".into(),
            ],
            true,
            false,
        ));
        lignes
    }

    /// La ligne du modèle au rang `rang` de l'écran.
    fn ligne(&self, onglet: i32, rang: usize) -> Option<&LigneSmt> {
        match onglet {
            1 => self.smt.resultat.get(rang),
            0 => {
                let actif = self.smt.actif.len();
                if (1..=actif).contains(&rang) {
                    self.smt.actif.get(rang - 1)
                } else {
                    self.smt.passif.get(rang.checked_sub(actif + 3)?)
                }
            }
            _ => None,
        }
    }

    /// L'écriture d'une ligne du journal (la première est le report).
    fn ecriture_du_journal(&self, rang: usize) -> Option<&RefEcriture> {
        Some(&self.journal.lignes.get(rang.checked_sub(1)?)?.ecriture)
    }

    fn journal_lignes(&self) -> Vec<(Vec<String>, bool, bool)> {
        if self.comptes.is_empty() {
            return Vec::new();
        }
        let solde = |libelle: &str, m: Montant| {
            let mut c = vec![String::new(); 6];
            c[1] = libelle.into();
            c[4] = montant(m);
            (c, true, false)
        };
        let non_nul = |m: Montant| {
            if m == Montant::ZERO {
                String::new()
            } else {
                montant(m)
            }
        };
        let mut lignes = vec![solde("Report à nouveau", self.journal.report)];
        for l in &self.journal.lignes {
            let ventilation = l
                .ventilation
                .iter()
                .map(|(c, m)| {
                    let titre = VENTILATIONS_SMT
                        .get(usize::from(*c).wrapping_sub(1))
                        .map_or("", |t| t.split(" (").next().unwrap_or(t));
                    format!("{titre} {}", montant(*m))
                })
                .collect::<Vec<_>>()
                .join(" ; ");
            let ouvrable = self
                .ecritures
                .get(&l.ecriture)
                .is_some_and(|e| matches!(mouvement_tresorerie(e), Ok(Some(_))));
            lignes.push((
                vec![
                    l.date.format("%d/%m/%Y").to_string(),
                    l.libelle.clone(),
                    non_nul(l.recette),
                    non_nul(l.depense),
                    montant(l.solde),
                    modeles::etat_ventilation(&l.etat).unwrap_or(ventilation),
                ],
                false,
                ouvrable,
            ));
        }
        lignes.push(solde("Solde à reporter", self.journal.solde_a_reporter));
        lignes
    }

    /// Une écriture d'une liste : titre, détail et mouvement.
    fn element(&self, cible: &RefEcriture) -> Element {
        let e = self.ecritures.get(cible);
        let mouvement = e
            .and_then(|e| mouvement_tresorerie(e).ok().flatten())
            .map(montant)
            .unwrap_or_default();
        Element {
            titre: e.map_or_else(String::new, |e| e.donnees().libelle.clone()),
            detail: e.map_or_else(String::new, |e| {
                format!(
                    "{} · {} n° {} · {}",
                    e.donnees().date_enregistrement.format("%d/%m/%Y"),
                    cible.journal,
                    cible.numero,
                    e.donnees().reference_piece
                )
            }),
            montant: mouvement,
            cible: Cible::Ecriture(cible.clone()),
        }
    }

    fn compte_element(&self, compte: &NumeroCompte, m: Montant, detail: &str) -> Element {
        Element {
            titre: format!("{} {}", compte.as_str(), self.libelle(compte.as_str())),
            detail: detail.into(),
            montant: montant(m),
            cible: Cible::Compte(compte.clone()),
        }
    }

    /// Les listes repliées sous le titre, les vides omises.
    pub(crate) fn listes(&self) -> Vec<(String, Vec<Element>)> {
        let smt = &self.smt;
        // Celles de l'exercice précédent bloquent la colonne N-1 : liste à part.
        let (a_ventiler, avant): (Vec<_>, Vec<_>) = smt
            .a_ventiler
            .iter()
            .map(|a| &a.ecriture)
            .partition(|r| r.exercice == *self.exercice.code());
        let a_ventiler = a_ventiler.into_iter().map(|r| self.element(r)).collect();
        let avant = avant.into_iter().map(|r| self.element(r)).collect();
        let a_preciser = smt.a_preciser.iter().map(|r| self.element(r)).collect();
        let ventilees = self
            .ventilations
            .keys()
            .filter(|r| self.ecritures.contains_key(r))
            .map(|r| self.element(r))
            .collect();
        let mut hors: Vec<Element> = smt
            .hors_resultat
            .iter()
            .map(|(c, m)| self.compte_element(c, *m, "Entrée positive, sortie négative."))
            .collect();
        if smt.hors_resultat_saisi != Montant::ZERO {
            hors.push(Element {
                titre: "Part donnée par les ventilations saisies".into(),
                detail: String::new(),
                montant: montant(smt.hors_resultat_saisi),
                cible: Cible::Rien,
            });
        }
        let anomalies = smt
            .anomalies
            .iter()
            .map(|a| self.compte_element(&a.compte, a.solde, "Aucune ligne du bilan ne le reçoit."))
            .collect();
        [
            ("À ventiler", a_ventiler),
            ("À ventiler, exercice précédent", avant),
            ("À préciser", a_preciser),
            ("Ventilées", ventilees),
            ("Hors résultat", hors),
            ("Anomalies", anomalies),
        ]
        .into_iter()
        .filter(|(_, l): &(&str, Vec<Element>)| !l.is_empty())
        .map(|(nom, l)| (format!("{nom} ({})", l.len()), l))
        .collect()
    }

    /// Début et fin du mois du journal montré.
    pub(crate) fn periode_du_journal(&self) -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
        let debut = *self.mois.get(self.mois_choisi)?;
        let periode = self
            .exercice
            .periodes()
            .into_iter()
            .find(|p| p.debut == debut)?;
        Some((periode.debut, periode.fin))
    }

    pub(crate) fn livre(&self, onglet: usize) -> Livre {
        let debut = match onglet {
            2 => self.periode_du_journal().map(|p| p.0),
            _ => None,
        }
        .unwrap_or_else(|| self.exercice.debut());
        let signales: Vec<Signalement> = self
            .messages(onglet)
            .into_iter()
            .map(|texte| Signalement {
                texte,
                ..Signalement::default()
            })
            .collect();
        match onglet {
            0 => modeles::smt_bilan(debut, &self.smt, &signales),
            1 => modeles::smt_resultat(debut, &self.smt, &signales),
            2 => {
                let compte = self
                    .comptes
                    .get(self.compte)
                    .map_or("", NumeroCompte::as_str);
                let mois = self
                    .mois
                    .get(self.mois_choisi)
                    .map_or_else(String::new, |m| nom_du_mois(*m));
                let titre = format!("Journal de trésorerie, compte {compte}, {mois}");
                modeles::smt_journal(debut, &titre, &self.journal, &signales)
            }
            _ => modeles::smt_notes(
                debut,
                self.notes.iter().map(|n| {
                    let saisi = self.saisies.get(&n.titre).map_or("", String::as_str);
                    (n, saisi)
                }),
                &signales,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cible {
    Ecriture(RefEcriture),
    Compte(NumeroCompte),
    Rien,
}

#[derive(Debug, Clone)]
pub(crate) struct Element {
    pub titre: String,
    pub detail: String,
    pub montant: String,
    pub cible: Cible,
}

/// Contrôle puis garde une ventilation tapée, rubrique par rubrique ; toute vide,
/// elle se retire.
pub(crate) fn garder_ventilation(
    dossier: &mut Dossier,
    u: &Utilisateur,
    ecriture: &EcritureValidee,
    tapes: &[String],
) -> Result<(), String> {
    let mut parts = Vec::new();
    for (code, texte) in RUBRIQUES.iter().zip(tapes) {
        match lecture::lire_montant(texte) {
            Some(Some(m)) if m.unites().unsigned_abs() <= super::SAISIE_MAX => {
                if m != Montant::ZERO {
                    parts.push((*code, m));
                }
            }
            Some(None) => {}
            _ => return Err(format!("Montant illisible : {texte}.")),
        }
    }
    if !parts.is_empty() {
        let rubriques: Vec<_> = parts.iter().map(|(r, m)| (rubrique(*r), *m)).collect();
        if !ventilation_acceptee(ecriture, &rubriques).map_err(|e| e.to_string())? {
            let total = mouvement_tresorerie(ecriture)
                .map_err(|e| e.to_string())?
                .map(montant)
                .unwrap_or_default();
            return Err(format!(
                "Recettes moins dépenses, plus le hors résultat, doivent faire {total}. Une part \
                 de sens contraire n'est admise que pour les frais que l'écriture porte."
            ));
        }
    }
    dossier
        .regler_ventilation_smt(u, &ecriture.reference(), &parts)
        .map_err(|e| e.to_string())
}

// Fil de l'interface.

/// Ce que l'écran garde du dernier contenu lu.
#[derive(Default)]
struct Etat {
    contenu: Option<Rc<Contenu>>,
    listes: Vec<(String, Vec<Element>)>,
    /// Comptes de la fiche ouverte.
    comptes_fiche: Vec<NumeroCompte>,
    ventiler: Option<RefEcriture>,
    champs: Vec<String>,
    /// Les cases à l'ouverture de la fiche, avant toute frappe.
    champs_initiaux: Vec<String>,
    /// Ventilations tapées et pas enregistrées, par écriture.
    saisies_fiche: BTreeMap<RefEcriture, Vec<String>>,
    /// Compte dont la lecture est attendue par la fiche.
    compte_demande: Option<NumeroCompte>,
    /// Textes de notes tapés et pas enregistrés, par exercice et titre.
    brouillons: BTreeMap<(CodeExercice, String), String>,
}

thread_local! {
    static SMT: RefCell<Etat> = RefCell::default();
}

fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    SMT.with_borrow_mut(f)
}

/// Compte et mois choisis à l'écran, pour la prochaine lecture.
pub(super) fn choix_du_journal(f: &FenetrePrincipale) -> (Option<String>, Option<usize>) {
    let api = f.global::<SmtApi>();
    let c = etat(|e| e.contenu.clone());
    let compte = c.as_ref().and_then(|c| {
        let rang = usize::try_from(api.get_compte()).ok()?;
        Some(c.comptes.get(rang)?.as_str().to_string())
    });
    let mois = c.and_then(|_| usize::try_from(api.get_mois_choisi()).ok());
    (compte, mois)
}

fn lignes_ui(lignes: Vec<(Vec<String>, bool, bool)>) -> ModelRc<LigneEtatUi> {
    modele(
        lignes
            .into_iter()
            .map(|(cellules, fort, ouvrable)| LigneEtatUi {
                cellules: textes(cellules),
                fort,
                ouvrable,
            })
            .collect(),
    )
}

fn element_ui(e: &Element) -> ElementSmtUi {
    ElementSmtUi {
        titre: e.titre.as_str().into(),
        detail: e.detail.as_str().into(),
        montant: e.montant.as_str().into(),
        genre: match e.cible {
            Cible::Rien => 0,
            Cible::Ecriture(_) => 1,
            Cible::Compte(_) => 2,
        },
    }
}

pub(super) fn montrer(f: &FenetrePrincipale, c: Contenu) {
    let api = f.global::<EtatsApi>();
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
    let smt = f.global::<SmtApi>();
    smt.set_lecture_seule(if c.peut_saisir { "" } else { SANS_VENTILER }.into());
    smt.set_bilan_lignes(lignes_ui(c.bilan_lignes()));
    smt.set_resultat_lignes(lignes_ui(
        c.smt
            .resultat
            .iter()
            .map(|l| {
                (
                    vec![
                        l.libelle.clone(),
                        l.note.clone(),
                        case(&l.montant, false),
                        case(&l.precedent, true),
                    ],
                    matches!(l.ordre, 4 | 11 | 12 | 17),
                    !l.comptes.is_empty(),
                )
            })
            .collect(),
    ));
    smt.set_journal_lignes(lignes_ui(c.journal_lignes()));
    smt.set_bilan_messages(textes(c.messages(0)));
    smt.set_resultat_messages(textes(c.messages(1)));
    smt.set_journal_messages(textes(c.messages(2)));
    let listes = c.listes();
    smt.set_listes(modele(
        listes
            .iter()
            .map(|(nom, l)| ListeSmtUi {
                nom: nom.as_str().into(),
                elements: modele(l.iter().map(element_ui).collect()),
            })
            .collect(),
    ));
    smt.set_comptes(textes(
        c.comptes
            .iter()
            .map(|n| format!("{} {}", n.as_str(), c.libelle(n.as_str()))),
    ));
    smt.set_compte(i32::try_from(c.compte).unwrap_or(0));
    smt.set_mois(textes(c.mois.iter().map(|m| nom_du_mois(*m))));
    smt.set_mois_choisi(i32::try_from(c.mois_choisi).unwrap_or(0));
    etat(|e| {
        e.listes = listes;
        e.contenu = Some(Rc::new(c));
    });
    montrer_notes(f);
}

thread_local! {
    /// Exercice dont la clôture demande la liste des écritures à ventiler.
    static DEMANDE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Ouvre le journal de trésorerie sur la liste « À ventiler » de l'exercice.
pub(crate) fn montrer_a_ventiler(f: &FenetrePrincipale, code: &str) {
    DEMANDE.with_borrow_mut(|d| *d = Some(code.to_string()));
    f.global::<EtatsApi>().set_onglet(2);
    f.set_page(Page::EtatsFinanciers);
}

/// Sert la demande une fois les états reçus ; vrai s'il faut relire un autre
/// exercice que celui montré.
pub(super) fn suivre_demande(f: &FenetrePrincipale) -> bool {
    let Some(code) = DEMANDE.with_borrow(Clone::clone) else {
        return false;
    };
    let api = f.global::<EtatsApi>();
    let rang = api.get_exercices().iter().position(|c| c.as_str() == code);
    if api.get_code() != code.as_str()
        && let Some(rang) = rang.and_then(|r| i32::try_from(r).ok())
        && api.get_exercice() != rang
    {
        crate::exercice::choisir(rang);
        api.set_exercice(rang);
        return true;
    }
    DEMANDE.with_borrow_mut(|d| *d = None);
    let smt = f.global::<SmtApi>();
    let liste = smt
        .get_listes()
        .iter()
        .position(|l| l.nom.starts_with("À ventiler ("));
    if let Some(volet) = liste.and_then(|r| i32::try_from(r + 1).ok()) {
        smt.set_volet(volet);
    }
    false
}

fn montrer_notes(f: &FenetrePrincipale) {
    let smt = f.global::<SmtApi>();
    let Some(c) = etat(|e| e.contenu.clone()) else {
        return;
    };
    let rang = usize::try_from(smt.get_note_choisie())
        .unwrap_or(0)
        .min(c.notes.len().saturating_sub(1));
    let note_ui = |n: &NoteSmt| {
        let mut textes_note = n.textes.clone();
        textes_note.extend(
            n.colonnes
                .iter()
                .map(|col| format!("Colonnes du tableau : {}.", col.join(" ; "))),
        );
        textes_note.extend(n.mention.iter().cloned());
        textes_note.push(format!("Modèle officiel, page {}.", n.page_pdf));
        textes_note.extend(c.messages(3));
        NoteSmtUi {
            titre: n.titre.as_str().into(),
            textes: textes(textes_note),
            totaux: modele(
                n.lignes
                    .iter()
                    .map(|l| TotalSmtUi {
                        libelle: l.libelle.as_str().into(),
                        montant: case(&l.montant, false).into(),
                        precedent: match l.precedent {
                            Err(Motif::ASaisir) => SharedString::new(),
                            ref p => case(p, true).into(),
                        },
                    })
                    .collect(),
            ),
            entete_precedent: if n.lignes.iter().any(|l| l.precedent != Err(Motif::ASaisir)) {
                "Au 1er janvier".into()
            } else {
                SharedString::new()
            },
        }
    };
    smt.set_notes(modele(c.notes.iter().map(note_ui).collect()));
    smt.set_note_choisie(i32::try_from(rang).unwrap_or(0));
    let Some(note) = c.notes.get(rang) else {
        return;
    };
    smt.set_note(note_ui(note));
    let enregistre = c.saisies.get(&note.titre).cloned().unwrap_or_default();
    let tape = etat(|e| {
        e.brouillons
            .get(&(c.exercice.code().clone(), note.titre.clone()))
            .cloned()
    });
    smt.set_note_modifiee(tape.is_some());
    smt.set_note_texte(tape.unwrap_or(enregistre).into());
    smt.set_message("".into());
}

/// Nombre de notes tapées et pas enregistrées.
pub(super) fn non_enregistrees() -> usize {
    etat(|e| e.brouillons.len() + e.saisies_fiche.len())
}

/// Titres des notes de l'exercice tapées et pas enregistrées.
pub(super) fn notes_en_attente(code: &str) -> Vec<String> {
    etat(|e| {
        e.brouillons
            .keys()
            .filter(|k| k.0.to_string() == code)
            .map(|k| k.1.clone())
            .collect()
    })
}

pub(super) fn vider(f: &FenetrePrincipale) {
    etat(|e| {
        e.contenu = None;
        e.listes.clear();
        e.comptes_fiche.clear();
        e.ventiler = None;
        e.champs.clear();
    });
    let smt = f.global::<SmtApi>();
    smt.set_fiche(0);
    smt.set_volet(0);
    smt.set_bilan_lignes(ModelRc::default());
    smt.set_resultat_lignes(ModelRc::default());
    smt.set_journal_lignes(ModelRc::default());
    smt.set_bilan_messages(ModelRc::default());
    smt.set_resultat_messages(ModelRc::default());
    smt.set_journal_messages(ModelRc::default());
    smt.set_listes(ModelRc::default());
    smt.set_comptes(ModelRc::default());
    smt.set_mois(ModelRc::default());
    smt.set_notes(ModelRc::default());
    smt.set_note(NoteSmtUi::default());
    smt.set_note_texte("".into());
    smt.set_note_modifiee(false);
    smt.set_message("".into());
    smt.set_fiche_titre("".into());
    smt.set_fiche_infos(ModelRc::default());
    smt.set_fiche_comptes(ModelRc::default());
    smt.set_fiche_mouvements(ModelRc::default());
    smt.set_champs(ModelRc::default());
}

/// Dossier refermé : rien de lui ne reste.
pub(super) fn oublier(f: &FenetrePrincipale) {
    etat(|e| {
        e.brouillons.clear();
        e.saisies_fiche.clear();
    });
    vider(f);
    let smt = f.global::<SmtApi>();
    smt.set_individuelle(false);
    smt.set_individuelle_erreur("".into());
    smt.set_compte(-1);
    smt.set_mois_choisi(-1);
    smt.set_note_choisie(0);
}

/// Le libellé d'un champ de la fiche : la ligne du compte de résultat, sauf
/// les achats (deux champs pour la même ligne) et le hors résultat.
fn libelle_rubrique(resultat: &[LigneSmt], code: u8) -> String {
    match code {
        5 => "Dépenses sur achats de marchandises".into(),
        MATIERES => "Dépenses sur achats de matières et fournitures".into(),
        _ => resultat.iter().find(|l| l.ordre == code).map_or_else(
            || {
                "Hors résultat (exploitant, emprunt, immobilisation) : entrée positive, sortie \
                 négative"
                    .into()
            },
            |l| l.libelle.clone(),
        ),
    }
}

/// Mêmes cases aux espaces près : « 100000 » et « 100 000 » disent la même chose.
fn memes_cases(a: &[String], b: &[String]) -> bool {
    let nu = |t: &String| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| nu(a) == nu(b))
}

fn ouvrir_ventilation(f: &FenetrePrincipale, cible: &RefEcriture) {
    let Some(c) = etat(|e| e.contenu.clone()) else {
        return;
    };
    let Some(ecriture) = c.ecritures.get(cible) else {
        return;
    };
    let gardees = c.ventilations.get(cible);
    let initiaux: Vec<String> = RUBRIQUES
        .iter()
        .map(|code| {
            gardees
                .and_then(|g| g.iter().find(|p| p.0 == rubrique(*code)))
                .map(|p| montant(p.1))
                .unwrap_or_default()
        })
        .collect();
    let smt = f.global::<SmtApi>();
    let ferme = c.clos.contains(&cible.exercice);
    let saisie = etat(|e| e.saisies_fiche.get(cible).cloned());
    let reprise = saisie.is_some() && !(ferme && gardees.is_some());
    // Exercice clos et déjà ventilé : la saisie ne pourra plus s'enregistrer.
    if saisie.is_some() && !reprise {
        etat(|e| e.saisies_fiche.remove(cible));
        avec(|e, f| super::compter(e, f));
    }
    let champs = saisie
        .filter(|_| reprise)
        .unwrap_or_else(|| initiaux.clone());
    let element = c.element(cible);
    smt.set_fiche_titre("Ventilation".into());
    smt.set_ventilation_close(if ferme && gardees.is_some() {
        format!(
            "L'exercice {} est clos : ses ventilations ne se modifient plus.",
            cible.exercice.as_str()
        )
        .into()
    } else {
        "".into()
    });
    let lignes = ecriture.lignes().iter().map(|l| {
        let sens = match l.sens {
            Sens::Debit => "Débit",
            Sens::Credit => "Crédit",
        };
        format!(
            "{sens} {} {} : {}",
            l.compte.as_str(),
            c.libelle(l.compte.as_str()),
            montant(l.montant)
        )
    });
    smt.set_fiche_infos(textes(
        [
            element.titre,
            element.detail,
            format!("Mouvement de trésorerie : {}", element.montant),
        ]
        .into_iter()
        .chain(lignes)
        .chain((!(ferme && gardees.is_some())).then(|| {
            "Montants par rubrique ; une sortie se tape en positif dans les dépenses.".into()
        }))
        .chain((ferme && gardees.is_none()).then(|| {
            format!(
                "L'exercice {} est clos : une fois enregistrée, cette ventilation ne se \
                 modifiera plus.",
                cible.exercice.as_str()
            )
        }))
        .chain(reprise.then(|| "Saisie reprise, pas encore enregistrée.".into())),
    ));
    smt.set_champs(modele(
        RUBRIQUES
            .iter()
            .zip(&champs)
            .map(|(code, texte)| ChampVentilationUi {
                libelle: libelle_rubrique(&c.smt.resultat, *code).into(),
                texte: texte.as_str().into(),
            })
            .collect(),
    ));
    smt.set_fiche_erreur("".into());
    smt.set_ventilee(gardees.is_some());
    smt.set_fiche(3);
    etat(|e| {
        e.ventiler = Some(cible.clone());
        e.champs = champs;
        e.champs_initiaux = initiaux;
    });
    smt.set_fiche_ouverture(smt.get_fiche_ouverture().wrapping_add(1));
}

fn ouvrir_compte(f: &FenetrePrincipale, compte: NumeroCompte) {
    let smt = f.global::<SmtApi>();
    let Some(c) = etat(|e| e.contenu.clone()) else {
        return;
    };
    smt.set_fiche_titre(format!("Compte {}", compte.as_str()).into());
    smt.set_fiche_infos(textes(["Lecture des écritures...".to_string()]));
    smt.set_fiche_mouvements(ModelRc::default());
    smt.set_fiche(2);
    etat(|e| e.compte_demande = Some(compte.clone()));
    let code = c.exercice.code().clone();
    let libelle = c.libelle(compte.as_str()).to_string();
    let faible = f.as_weak();
    avec(|e, _| {
        e.lecteur.lire(Box::new(move |ouvert| {
            let lu = ouvert.map(|(dossier, u)| {
                lecture::ecritures(dossier, u, &code, &compte).map_err(|e| e.to_string())
            });
            let Some(lu) = lu else { return };
            let _ = faible.upgrade_in_event_loop(move |f| {
                let smt = f.global::<SmtApi>();
                if smt.get_fiche() != 2 || etat(|e| e.compte_demande.as_ref() != Some(&compte)) {
                    return;
                }
                match lu {
                    Ok(detail) => {
                        smt.set_fiche_infos(textes([libelle, detail.resume]));
                        smt.set_fiche_mouvements(modele(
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
                    Err(message) => smt.set_fiche_infos(textes([message])),
                }
            });
        }));
    });
}

/// Une ligne d'un état : ses comptes, ou pour le journal la ventilation.
fn ouvrir(f: &FenetrePrincipale, onglet: i32, rang: usize) {
    let Some(c) = etat(|e| e.contenu.clone()) else {
        return;
    };
    if onglet == 2 {
        if let Some(cible) = c.ecriture_du_journal(rang) {
            ouvrir_ventilation(f, &cible.clone());
        }
        return;
    }
    let Some(ligne) = c.ligne(onglet, rang).filter(|l| !l.comptes.is_empty()) else {
        return;
    };
    let smt = f.global::<SmtApi>();
    let comptes: Vec<Element> = ligne
        .comptes
        .iter()
        .map(|(n, m)| c.compte_element(n, *m, ""))
        .collect();
    smt.set_fiche_titre("Comptes de la ligne".into());
    smt.set_fiche_infos(textes([
        ligne.libelle.clone(),
        format!("Exercice : {}", case(&ligne.montant, false)),
        "Choix du logiciel, non cité par le texte officiel.".into(),
    ]));
    smt.set_fiche_comptes(modele(comptes.iter().map(element_ui).collect()));
    smt.set_fiche(1);
    let numeros = ligne.comptes.iter().map(|c| c.0.clone()).collect();
    etat(|e| e.comptes_fiche = numeros);
}

/// Une case tapée : le modèle affiché la suit, et la saisie se garde tant
/// qu'elle n'est pas enregistrée.
fn champ(f: &FenetrePrincipale, rang: i32, texte: &str) {
    let Ok(rang) = usize::try_from(rang) else {
        return;
    };
    let champs = f.global::<SmtApi>().get_champs();
    if let Some(mut c) = champs.row_data(rang) {
        c.texte = texte.into();
        champs.set_row_data(rang, c);
    }
    etat(|e| {
        let Some(c) = e.champs.get_mut(rang) else {
            return;
        };
        *c = texte.to_string();
        if let Some(cible) = e.ventiler.clone() {
            if memes_cases(&e.champs, &e.champs_initiaux) {
                e.saisies_fiche.remove(&cible);
            } else {
                e.saisies_fiche.insert(cible, e.champs.clone());
            }
        }
    });
    avec(|e, f| super::compter(e, f));
}

/// Enregistre la ventilation de la fiche ; `vide` la retire.
fn ventiler(f: &FenetrePrincipale, vide: bool) {
    let smt = f.global::<SmtApi>();
    smt.set_fiche_erreur("".into());
    let Some((c, cible, tapes)) =
        etat(|e| Some((e.contenu.clone()?, e.ventiler.clone()?, e.champs.clone())))
    else {
        return;
    };
    let Some(ecriture) = c.ecritures.get(&cible).cloned() else {
        return;
    };
    let tapes = if vide { Vec::new() } else { tapes };
    avec(|e, _| {
        let fenetre = e.fenetre.clone();
        e.lecteur.ecrire(Box::new(move |ouvert| {
            let fait = match ouvert {
                Some((d, u)) => garder_ventilation(d, u, &ecriture, &tapes),
                None => Err(super::FERME.into()),
            };
            let _ = fenetre.upgrade_in_event_loop(move |_| {
                avec(|e, f| {
                    // La fiche a pu changer d'écriture pendant l'enregistrement.
                    let smt = f.global::<SmtApi>();
                    let courante =
                        smt.get_fiche() == 3 && etat(|s| s.ventiler.as_ref() == Some(&cible));
                    match fait {
                        Ok(()) => {
                            etat(|s| s.saisies_fiche.remove(&cible));
                            if courante {
                                smt.set_fiche(0);
                            }
                            super::compter(e, f);
                            afficher(e, f);
                        }
                        Err(m) if courante => smt.set_fiche_erreur(m.into()),
                        Err(m) => smt.set_message(m.into()),
                    }
                });
            });
        }));
    });
}

fn modifier_note(f: &FenetrePrincipale, texte: &str) {
    let smt = f.global::<SmtApi>();
    let Some(c) = etat(|e| e.contenu.clone()) else {
        return;
    };
    let Some(note) = usize::try_from(smt.get_note_choisie())
        .ok()
        .and_then(|r| c.notes.get(r))
    else {
        return;
    };
    let modifiee = c.saisies.get(&note.titre).map_or("", String::as_str) != texte;
    let cle = (c.exercice.code().clone(), note.titre.clone());
    etat(|e| {
        if modifiee {
            e.brouillons.insert(cle, texte.into());
        } else {
            e.brouillons.remove(&cle);
        }
    });
    smt.set_note_modifiee(modifiee);
    avec(|e, f| super::compter(e, f));
}

fn enregistrer_note(f: &FenetrePrincipale) {
    let smt = f.global::<SmtApi>();
    let Some(c) = etat(|e| e.contenu.clone()) else {
        return;
    };
    let Some(titre) = usize::try_from(smt.get_note_choisie())
        .ok()
        .and_then(|r| c.notes.get(r))
        .map(|n| n.titre.clone())
    else {
        return;
    };
    let code = c.exercice.code().clone();
    let cle = (code.clone(), titre.clone());
    let Some(texte) = etat(|e| e.brouillons.get(&cle).cloned()) else {
        return;
    };
    let garde = texte.clone();
    avec(|e, _| {
        ecrire(
            e,
            Box::new(move |d, u| lecture::garder_note(d, u, &code, &titre, &garde)),
            move |e, f, fait| match fait {
                Ok(()) => {
                    etat(|s| {
                        if s.brouillons.get(&cle) == Some(&texte) {
                            s.brouillons.remove(&cle);
                        }
                    });
                    super::compter(e, f);
                    afficher(e, f);
                }
                Err(message) => f.global::<SmtApi>().set_message(message.into()),
            },
        );
    });
}

/// Lit le réglage « entreprise individuelle », après l'avoir changé s'il le faut.
fn individuelle(f: &FenetrePrincipale, nouveau: Option<bool>) {
    let faible = f.as_weak();
    avec(|e, _| {
        e.lecteur.ecrire(Box::new(move |ouvert| {
            let Some((d, u)) = ouvert else { return };
            let erreur = nouveau.and_then(|oui| {
                d.regler_parametre(u, ENTREPRISE_INDIVIDUELLE, &oui.into())
                    .err()
                    .map(|e| e.to_string())
            });
            let regle = d
                .parametre(ENTREPRISE_INDIVIDUELLE)
                .ok()
                .flatten()
                .and_then(|v| v.as_bool())
                == Some(true);
            let _ = faible.upgrade_in_event_loop(move |f| {
                let api = f.global::<SmtApi>();
                api.set_individuelle(regle);
                api.set_individuelle_erreur(erreur.unwrap_or_default().into());
            });
        }));
    });
}

pub(super) fn installer(f: &FenetrePrincipale) {
    let api = f.global::<SmtApi>();
    let w = f.as_weak();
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
    quand!(on_lire_individuelle, |f| individuelle(&f, None));
    quand!(on_regler_individuelle, |f, oui| individuelle(&f, Some(oui)));
    quand!(on_ouvrir, |f, onglet, rang| {
        if let Ok(rang) = usize::try_from(rang) {
            ouvrir(&f, onglet, rang);
        }
    });
    quand!(on_ouvrir_element, |f, liste, rang| {
        let cible = etat(|e| {
            let liste = e.listes.get(usize::try_from(liste).ok()?)?;
            Some(liste.1.get(usize::try_from(rang).ok()?)?.cible.clone())
        });
        match cible {
            Some(Cible::Ecriture(r)) => ouvrir_ventilation(&f, &r),
            Some(Cible::Compte(c)) => ouvrir_compte(&f, c),
            _ => {}
        }
    });
    quand!(on_ouvrir_compte, |f, rang| {
        let compte = etat(|e| e.comptes_fiche.get(usize::try_from(rang).ok()?).cloned());
        if let Some(c) = compte {
            ouvrir_compte(&f, c);
        }
    });
    quand!(on_choisir_journal, |f| {
        f.global::<SmtApi>().set_fiche(0);
        avec(afficher);
    });
    quand!(on_champ, |f, rang, texte| champ(&f, rang, &texte));
    quand!(on_ventiler, |f| ventiler(&f, false));
    quand!(on_retirer, |f| ventiler(&f, true));
    quand!(on_choisir_note, |f, rang| {
        f.global::<SmtApi>().set_note_choisie(rang);
        montrer_notes(&f);
    });
    quand!(on_modifier_note, |f, texte| modifier_note(&f, &texte));
    quand!(on_enregistrer_note, |f| enregistrer_note(&f));
}

#[cfg(test)]
mod essais;

/// Écritures de l'exercice `code` encore à ventiler, pour les contrôles de
/// clôture ; zéro hors du Système minimal.
pub(crate) fn restant_a_ventiler(
    dossier: &Dossier,
    u: &Utilisateur,
    code: &CodeExercice,
) -> Lu<usize> {
    if dossier.pays_et_systeme()?.1 != Systeme::MinimalTresorerie {
        return Ok(0);
    }
    let ecritures: Vec<_> = dossier
        .ecritures_apres(u, 0, u32::MAX)?
        .into_iter()
        .filter(|e| e.donnees().exercice == *code)
        .collect();
    Ok(
        calculer(&ecritures, None, None, &ventilations_de(dossier, u)?)?
            .a_ventiler
            .len(),
    )
}

fn ventilations_de(dossier: &Dossier, u: &Utilisateur) -> Lu<Ventilations> {
    Ok(dossier
        .ventilations_smt(u)?
        .into_iter()
        .map(|(cible, parts)| {
            let parts = parts.into_iter().map(|(r, m)| (rubrique(r), m)).collect();
            (cible, parts)
        })
        .collect())
}
