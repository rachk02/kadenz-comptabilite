//! Écran TVA : état préparatoire par mois et par taux, chaque montant ouvrant les
//! lignes qui le composent, réglage des journaux de liquidation et des taux. Le
//! calcul est celui de compta-domaine, lu par le fil de travail.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::Sender;

use chrono::Datelike;
use compta_domaine::chiffre::{Chiffre, LigneSource, Orientation};
use compta_domaine::ecriture::RefEcriture;
use compta_domaine::tva::{CompteTva, EtatTva, NatureTva, TauxTva};
use compta_domaine::{CodeExercice, CodeJournal, Montant, NumeroCompte};
use compta_stockage::{
    Dossier, Droit, Filtre, JOURNAL_A_NOUVEAUX, Resultat, TvaDossier, Utilisateur,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::cloture::{FERME, Garde, SANS_REPONSE, avec_refus, jour, mois};
use crate::session::{Lecteur, Ordre};
use crate::{DetailTvaUi, FenetrePrincipale, JournalTvaUi, RangeeTvaUi, TauxTvaUi, TvaApi};

fn montant(m: Montant) -> String {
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

/// « 18 » ou « 17,5 » en centièmes de pour cent.
fn centiemes(texte: &str) -> Option<u32> {
    let texte = texte.trim().trim_end_matches('%').trim().replace(',', ".");
    let (entier, reste) = texte.split_once('.').unwrap_or((&texte, ""));
    if entier.is_empty() || reste.len() > 2 {
        return None;
    }
    let chiffres = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !chiffres(entier) || !chiffres(reste) {
        return None;
    }
    let total = entier.parse::<u32>().ok()?.checked_mul(100)?;
    let part = format!("{reste:0<2}").parse::<u32>().ok()?;
    total.checked_add(part).filter(|&v| v <= 10_000)
}

fn taux_dit(centiemes: u32) -> String {
    match (centiemes / 100, centiemes % 100) {
        (e, 0) => format!("{e} %"),
        (e, r) => format!("{e},{} %", format!("{r:02}").trim_end_matches('0')),
    }
}

// Lecture de la base, sur le fil de travail.

pub(crate) struct Lu {
    exercices: Vec<String>,
    exercice: usize,
    periodes: Vec<String>,
    periode: usize,
    tva: TvaDossier,
    /// Référence de pièce et libellé des écritures de TVA de l'exercice.
    pieces: HashMap<(RefEcriture, NumeroCompte), (String, String)>,
    journaux: Vec<(String, String)>,
    liquidation: Vec<CodeJournal>,
    taux: Vec<TauxTva>,
    peut_parametrer: bool,
}

/// `exercice` négatif : celui à clore, sinon le dernier. `periode` 0 : tout
/// l'exercice, sinon son mois de ce rang.
pub(crate) fn lire(
    d: &Dossier,
    u: &Utilisateur,
    exercice: i32,
    periode: i32,
) -> Resultat<Option<Lu>> {
    let calendrier = d.calendrier(u)?;
    let tous = calendrier.exercices();
    let a_clore = calendrier
        .exercice_a_clore()
        .and_then(|a| tous.iter().position(|e| e.code() == a.code()));
    let rang = usize::try_from(exercice)
        .ok()
        .filter(|&r| r < tous.len())
        .or(a_clore)
        .unwrap_or(tous.len().saturating_sub(1));
    let Some(choisi) = tous.get(rang) else {
        return Ok(None);
    };
    let mois_de_l_exercice = choisi.periodes();
    let periode = usize::try_from(periode)
        .ok()
        .filter(|&p| p <= mois_de_l_exercice.len())
        .unwrap_or(0);
    let bornes = periode
        .checked_sub(1)
        .map(|i| (mois_de_l_exercice[i].debut, mois_de_l_exercice[i].fin));
    let code: &CodeExercice = choisi.code();
    let tva = d.etat_tva(
        u,
        code,
        bornes.map(|b| b.0),
        bornes.map(|b| b.1),
        &[CodeJournal::nouveau(JOURNAL_A_NOUVEAUX)?],
    )?;
    let filtre = Filtre {
        exercice: Some(code.clone()),
        compte: "44".into(),
        ..Filtre::default()
    };
    let pieces = d
        .journal(u, &filtre, 0, i64::MAX as usize)?
        .lignes
        .into_iter()
        .map(|l| ((l.ecriture, l.compte), (l.reference_piece, l.libelle)))
        .collect();
    Ok(Some(Lu {
        exercices: tous
            .iter()
            .map(|e| format!("Exercice {}", e.code()))
            .collect(),
        exercice: rang,
        periodes: std::iter::once("Exercice entier".into())
            .chain(
                mois_de_l_exercice
                    .iter()
                    .map(|p| mois(p.debut.year(), p.debut.month())),
            )
            .collect(),
        periode,
        tva,
        pieces,
        journaux: d
            .journaux(u)?
            .into_iter()
            .map(|j| (j.code.to_string(), j.libelle))
            .collect(),
        liquidation: d.journaux_de_liquidation_tva()?,
        taux: d.taux_tva()?,
        peut_parametrer: u.role.autorise(Droit::Parametrer),
    }))
}

// Présentation.

const SECTION: i32 = 0;
const ENTETE: i32 = 1;
const LIGNE: i32 = 2;
const TOTAL: i32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rangee {
    genre: i32,
    titre: String,
    cellules: [String; 4],
    /// Rang du chiffre que la case ouvre ; -1 : la case ne s'ouvre pas.
    ids: [i32; 4],
}

#[derive(Default)]
pub(crate) struct Vue {
    rangees: Vec<Rangee>,
    /// Titre et lignes de chaque montant montré.
    chiffres: Vec<(String, Chiffre)>,
}

impl Vue {
    fn texte(&mut self, genre: i32, titre: impl Into<String>, cellules: [&str; 4]) {
        self.rangees.push(Rangee {
            genre,
            titre: titre.into(),
            cellules: cellules.map(String::from),
            ids: [-1; 4],
        });
    }

    /// Une case sans aucune ligne reste vide : ce n'est pas un zéro.
    fn montants(&mut self, genre: i32, titre: &str, cases: [Option<(&str, Chiffre)>; 4]) {
        let mut rangee = Rangee {
            genre,
            titre: titre.into(),
            cellules: Default::default(),
            ids: [-1; 4],
        };
        for (i, case) in cases.into_iter().enumerate() {
            let Some((colonne, chiffre)) = case else {
                continue;
            };
            if chiffre.lignes.is_empty() {
                continue;
            }
            rangee.cellules[i] = montant(chiffre.montant);
            rangee.ids[i] = i32::try_from(self.chiffres.len()).unwrap_or(-1);
            self.chiffres
                .push((format!("{titre} : {colonne}"), chiffre));
        }
        self.rangees.push(rangee);
    }
}

fn union<'a>(
    orientation: Orientation,
    parts: impl IntoIterator<Item = &'a Chiffre>,
) -> Result<Chiffre, compta_domaine::Erreur> {
    let lignes: Vec<LigneSource> = parts.into_iter().flat_map(|c| c.lignes.clone()).collect();
    Chiffre::de(orientation, lignes)
}

fn mouvements(etat: &EtatTva, nature: NatureTva) -> impl Iterator<Item = &Chiffre> {
    etat.comptes
        .iter()
        .filter(move |c| c.nature == nature)
        .map(|c| &c.mouvements)
}

pub(crate) fn presenter(lu: &Lu) -> Result<Vue, compta_domaine::Erreur> {
    let etat = &lu.tva.etat;
    let mut vue = Vue::default();
    if etat.comptes.is_empty() {
        return Ok(vue);
    }
    let periode = lu.periodes[lu.periode].as_str();

    vue.texte(
        SECTION,
        format!("Du {} au {}", jour(etat.du), jour(etat.au)),
        [""; 4],
    );
    vue.texte(
        ENTETE,
        "Période",
        ["Collectée", "Déductible", "Solde", "Due (444)"],
    );
    let collectee = union(Orientation::Credit, mouvements(etat, NatureTva::Collectee))?;
    let deductible = union(Orientation::Debit, mouvements(etat, NatureTva::Deductible))?;
    let solde = union(Orientation::Credit, [&collectee, &deductible])?;
    let du_444 = |partie: fn(&CompteTva) -> &Chiffre| {
        union(
            Orientation::Credit,
            etat.comptes
                .iter()
                .filter(|c| c.nature == NatureTva::Due)
                .map(partie),
        )
    };
    let (ouverture_444, passes_444) = (du_444(|c| &c.ouverture)?, du_444(|c| &c.mouvements)?);
    let due = union(
        Orientation::Credit,
        etat.comptes
            .iter()
            .filter(|c| c.nature == NatureTva::Due)
            .flat_map(|c| [&c.ouverture, &c.mouvements]),
    )?;
    let ecart = (due.montant != solde.montant).then(|| {
        let pourquoi = if due.lignes.is_empty() {
            "aucune écriture au 444, la TVA de la période n'y est pas passée".into()
        } else if ouverture_444.montant != Montant::ZERO {
            format!(
                "{} à l'ouverture du 444, {} passés au 444 sur la période",
                montant(ouverture_444.montant),
                montant(passes_444.montant)
            )
        } else {
            format!(
                "{} passés au 444 sur la période, pour un solde de {}",
                montant(passes_444.montant),
                montant(solde.montant)
            )
        };
        let causes = if due.lignes.is_empty() {
            solde.clone()
        } else {
            due.clone()
        };
        (
            format!("« Due (444) » diffère du solde : {pourquoi}."),
            causes,
        )
    });
    vue.montants(
        TOTAL,
        periode,
        [
            Some(("collectée", collectee)),
            Some(("déductible", deductible)),
            Some(("solde", solde)),
            Some(("due au 444", due)),
        ],
    );

    if let Some((phrase, causes)) = ecart {
        vue.texte(ENTETE, phrase, [""; 4]);
        vue.texte(LIGNE, "Écritures en cause", ["", "", "", "Voir"]);
        if let Some(r) = vue.rangees.last_mut() {
            r.ids[3] = i32::try_from(vue.chiffres.len()).unwrap_or(-1);
        }
        vue.chiffres
            .push(("Écart entre « Due (444) » et le solde".into(), causes));
    }

    // Par mois : sur l'exercice entier ; un seul mois choisi est déjà au-dessus.
    if lu.periode == 0 && !etat.mois.is_empty() {
        vue.texte(SECTION, "Par mois", [""; 4]);
        vue.texte(ENTETE, "Mois", ["Collectée", "Déductible", "Solde", ""]);
        for m in &etat.mois {
            let solde = union(Orientation::Credit, [&m.collectee, &m.deductible])?;
            vue.montants(
                LIGNE,
                &mois(m.annee, m.mois),
                [
                    Some(("collectée", m.collectee.clone())),
                    Some(("déductible", m.deductible.clone())),
                    Some(("solde", solde)),
                    None,
                ],
            );
        }
    }

    if !etat.taux.is_empty() {
        vue.texte(SECTION, "Par taux", [""; 4]);
        vue.texte(ENTETE, "Taux", ["Collectée", "Déductible", "Solde", ""]);
        let mut libelles: Vec<Option<&TauxTva>> = Vec::new();
        for t in &etat.taux {
            if !libelles.contains(&t.taux.as_ref()) {
                libelles.push(t.taux.as_ref());
            }
        }
        for taux in libelles {
            let de = |nature| {
                etat.taux
                    .iter()
                    .find(|t| t.nature == nature && t.taux.as_ref() == taux)
                    .map(|t| t.montant.clone())
            };
            let nom = match taux {
                Some(t) => format!("{} ({})", t.libelle, taux_dit(t.centiemes)),
                None => "Sans taux réglé".into(),
            };
            let (collectee, deductible) = (de(NatureTva::Collectee), de(NatureTva::Deductible));
            let solde = union(Orientation::Credit, collectee.iter().chain(&deductible))?;
            vue.montants(
                LIGNE,
                &nom,
                [
                    collectee.map(|c| ("collectée", c)),
                    deductible.map(|c| ("déductible", c)),
                    Some(("solde", solde)),
                    None,
                ],
            );
        }
    }

    vue.texte(SECTION, "Par compte", [""; 4]);
    vue.texte(
        ENTETE,
        "Compte",
        ["Ouverture", "Mouvements", "Liquidation", "Solde"],
    );
    for c in &etat.comptes {
        let orientation = c.mouvements.orientation;
        let solde = union(orientation, [&c.ouverture, &c.mouvements, &c.liquidation])?;
        vue.montants(
            LIGNE,
            c.compte.as_str(),
            [
                Some(("ouverture", c.ouverture.clone())),
                Some(("mouvements", c.mouvements.clone())),
                Some(("liquidation", c.liquidation.clone())),
                Some(("solde", solde)),
            ],
        );
    }

    if !etat.ressemblent_a_une_liquidation.is_empty() {
        vue.texte(
            SECTION,
            "Écritures qui ressemblent à une liquidation",
            [""; 4],
        );
        vue.texte(
            ENTETE,
            "Elles comptent en mouvements : leur journal n'est pas désigné comme journal de liquidation.",
            [""; 4],
        );
        for reference in &etat.ressemblent_a_une_liquidation {
            let lignes = etat
                .comptes
                .iter()
                .flat_map(|c| c.mouvements.lignes.iter())
                .filter(|l| &l.ecriture == reference)
                .cloned()
                .collect();
            let chiffre = Chiffre::de(Orientation::Debit, lignes)?;
            let nom = format!("{} n° {}", reference.journal, reference.numero);
            vue.texte(LIGNE, nom.clone(), ["", "", "", "Voir"]);
            if let Some(r) = vue.rangees.last_mut() {
                r.ids[3] = i32::try_from(vue.chiffres.len()).unwrap_or(-1);
            }
            vue.chiffres
                .push((format!("Écriture {nom} : débit moins crédit"), chiffre));
        }
    }
    Ok(vue)
}

/// Les lignes d'un montant : date, écriture, pièce, compte, libellé, montant.
fn detail(lu: &Lu, chiffre: &Chiffre) -> Vec<[String; 6]> {
    let mut lignes: Vec<&LigneSource> = chiffre.lignes.iter().collect();
    lignes.sort_by_key(|l| (l.date_enregistrement, l.ecriture.clone()));
    lignes
        .into_iter()
        .map(|l| {
            let (piece, libelle) = lu
                .pieces
                .get(&(l.ecriture.clone(), l.compte.clone()))
                .cloned()
                .unwrap_or_default();
            let signe = chiffre.orientation.valeur(l);
            [
                jour(l.date_enregistrement),
                format!("{} n° {}", l.ecriture.journal, l.ecriture.numero),
                piece,
                l.compte.as_str().into(),
                libelle,
                montant(Montant::new(i64::try_from(signe).unwrap_or(i64::MAX))),
            ]
        })
        .collect()
}

// Réglages, sur le fil de travail.

pub(crate) fn basculer_journal(
    d: &mut Dossier,
    u: &Utilisateur,
    code: &str,
) -> Result<String, String> {
    let code = CodeJournal::nouveau(code).map_err(|e| e.to_string())?;
    let mut journaux = d.journaux_de_liquidation_tva().map_err(|e| e.to_string())?;
    let retire = journaux.contains(&code);
    if retire {
        journaux.retain(|j| j != &code);
    } else {
        journaux.push(code.clone());
    }
    d.regler_journaux_de_liquidation_tva(u, &journaux)
        .map_err(|e| e.to_string())?;
    Ok(if retire {
        format!("Le journal {code} n'est plus un journal de liquidation.")
    } else {
        format!("Le journal {code} est un journal de liquidation.")
    })
}

/// `comptes` : numéros séparés par des espaces, virgules ou points-virgules.
pub(crate) fn ajouter_taux(
    d: &mut Dossier,
    u: &Utilisateur,
    libelle: &str,
    taux: &str,
    comptes: &str,
) -> Result<String, String> {
    let centiemes = centiemes(taux).ok_or("Le taux s'écrit en pour cent, par exemple 7 ou 7,5.")?;
    let comptes = comptes
        .split([' ', ',', ';'])
        .filter(|c| !c.is_empty())
        .map(|c| NumeroCompte::nouveau(c).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    if comptes.is_empty() {
        return Err("Indiquez au moins un compte 443 ou 445.".into());
    }
    let mut tous = d.taux_tva().map_err(|e| e.to_string())?;
    tous.push(TauxTva {
        libelle: libelle.trim().into(),
        centiemes,
        comptes,
    });
    d.regler_taux_tva(u, &tous).map_err(|e| e.to_string())?;
    Ok("Taux ajouté.".into())
}

pub(crate) fn retirer_taux(
    d: &mut Dossier,
    u: &Utilisateur,
    attendu: &TauxTva,
) -> Result<String, String> {
    let mut tous = d.taux_tva().map_err(|e| e.to_string())?;
    tous.retain(|t| t != attendu);
    d.regler_taux_tva(u, &tous).map_err(|e| e.to_string())?;
    Ok("Taux retiré.".into())
}

// Fil de l'interface.

#[derive(Default)]
struct Ecran {
    envoi: Option<Sender<Ordre>>,
    generation: u64,
    /// Change à la fermeture du dossier.
    dossier: u64,
    lu: Option<Lu>,
    vue: Vue,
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

fn textes(valeurs: &[String]) -> ModelRc<SharedString> {
    modele(valeurs.iter().map(SharedString::from).collect())
}

/// Ne remplace une liste de choix que si elle change : la case garde son choix.
fn choix(actuel: ModelRc<SharedString>, voulu: &[String]) -> Option<ModelRc<SharedString>> {
    let meme =
        actuel.row_count() == voulu.len() && actuel.iter().zip(voulu).all(|(a, b)| a == b.as_str());
    (!meme).then(|| textes(voulu))
}

fn montrer(f: &FenetrePrincipale) {
    let api = f.global::<TvaApi>();
    ecran(|e| {
        let rangees = e
            .vue
            .rangees
            .iter()
            .map(|r| RangeeTvaUi {
                genre: r.genre,
                titre: r.titre.as_str().into(),
                cellules: textes(&r.cellules),
                ids: modele(r.ids.to_vec()),
            })
            .collect();
        api.set_rangees(modele(rangees));
        let Some(lu) = &e.lu else {
            api.set_exercices(ModelRc::default());
            api.set_periodes(ModelRc::default());
            api.set_journaux(ModelRc::default());
            api.set_taux(ModelRc::default());
            api.set_avertissement("".into());
            api.set_peut_parametrer(false);
            return;
        };
        if let Some(m) = choix(api.get_exercices(), &lu.exercices) {
            api.set_exercices(m);
        }
        if let Some(m) = choix(api.get_periodes(), &lu.periodes) {
            api.set_periodes(m);
        }
        api.set_exercice(i32::try_from(lu.exercice).unwrap_or(0));
        api.set_periode(i32::try_from(lu.periode).unwrap_or(0));
        api.set_peut_parametrer(lu.peut_parametrer);
        api.set_avertissement(avertissement(lu).into());
        api.set_journaux(modele(
            lu.journaux
                .iter()
                .map(|(code, libelle)| JournalTvaUi {
                    code: code.into(),
                    libelle: libelle.into(),
                    liquidation: lu.liquidation.iter().any(|j| j.to_string() == *code),
                })
                .collect(),
        ));
        api.set_taux(modele(
            lu.taux
                .iter()
                .map(|t| TauxTvaUi {
                    libelle: t.libelle.as_str().into(),
                    taux: taux_dit(t.centiemes).into(),
                    comptes: t
                        .comptes
                        .iter()
                        .map(NumeroCompte::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                        .into(),
                })
                .collect(),
        ));
    });
}

/// Ce qui se lit avant les chiffres.
fn avertissement(lu: &Lu) -> String {
    let mut lignes = Vec::new();
    if !lu.tva.etat.ressemblent_a_une_liquidation.is_empty() {
        lignes.push(if lu.liquidation.is_empty() {
            "Aucun journal de liquidation de TVA n'est désigné et des écritures ressemblent à une liquidation : elles comptent en mouvements (liste en bas, réglage dans l'onglet Réglages)."
        } else {
            "Des écritures hors des journaux de liquidation ressemblent à une liquidation : elles comptent en mouvements (liste en bas, réglage dans l'onglet Réglages)."
        });
    }
    if lu.tva.a_nouveaux_absents {
        lignes.push("Les à-nouveaux de cet exercice ne sont pas enregistrés : les soldes d'ouverture manquent.");
    }
    lignes.join("\n")
}

fn fermer_detail(f: &FenetrePrincipale) {
    let api = f.global::<TvaApi>();
    api.set_detail_ouvert(false);
    api.set_detail_titre("".into());
    api.set_detail_total("".into());
    api.set_detail(ModelRc::default());
}

fn ouvrir(f: &FenetrePrincipale, id: i32) {
    let api = f.global::<TvaApi>();
    // Les montants encore affichés sont ceux de la période qu'on quitte.
    if api.get_lecture() {
        return;
    }
    ecran(|e| {
        let Some(lu) = &e.lu else { return };
        let Some((titre, chiffre)) = usize::try_from(id).ok().and_then(|i| e.vue.chiffres.get(i))
        else {
            return;
        };
        let lignes = detail(lu, chiffre)
            .into_iter()
            .map(
                |[date, ecriture, piece, compte, libelle, montant]| DetailTvaUi {
                    date: date.into(),
                    ecriture: ecriture.into(),
                    piece: piece.into(),
                    compte: compte.into(),
                    libelle: libelle.into(),
                    montant: montant.into(),
                },
            )
            .collect();
        api.set_detail(modele(lignes));
        api.set_detail_titre(titre.as_str().into());
        api.set_detail_total(montant(chiffre.montant).into());
        api.set_detail_ouvert(true);
    });
}

/// Relit l'écran ; la réponse d'une lecture dépassée est jetée.
fn afficher(f: &FenetrePrincipale) {
    let api = f.global::<TvaApi>();
    let Some((envoi, generation)) = ecran(|e| {
        e.generation += 1;
        e.envoi.clone().map(|envoi| (envoi, e.generation))
    }) else {
        return;
    };
    fermer_detail(f);
    api.set_lecture(true);
    let (exercice, periode) = (api.get_exercice(), api.get_periode());
    let faible = f.as_weak();
    Lecteur::new(envoi).lire(Box::new(move |ouvert| {
        // Lecture et présentation sur le fil de travail : les lignes sont copiées.
        let montre = match ouvert {
            Some((d, u)) => lire(d, u, exercice, periode)
                .map_err(|e| e.to_string())
                .and_then(|lu| match lu {
                    Some(lu) => presenter(&lu)
                        .map(|vue| Some((lu, vue)))
                        .map_err(|e| e.to_string()),
                    None => Ok(None),
                }),
            None => Err(FERME.into()),
        };
        let _ = faible.upgrade_in_event_loop(move |f| {
            if ecran(|e| e.generation != generation) {
                return;
            }
            let api = f.global::<TvaApi>();
            api.set_lecture(false);
            // Une lecture refusée ne laisse pas les anciens chiffres.
            ecran(|e| (e.lu, e.vue) = (None, Vue::default()));
            match montre {
                Ok(Some((lu, vue))) => ecran(|e| (e.lu, e.vue) = (Some(lu), vue)),
                Ok(None) => {}
                Err(message) => {
                    api.set_message(avec_refus(&api.get_message(), &message).into());
                    api.set_erreur(true);
                }
            }
            montrer(&f);
        });
    }));
}

/// Un réglage à la fois : l'écran est occupé jusqu'à sa fin.
fn regler(
    f: &FenetrePrincipale,
    reglage: impl FnOnce(&mut Dossier, &Utilisateur) -> Result<String, String> + Send + 'static,
    apres: impl FnOnce(&TvaApi<'_>) + Send + 'static,
) {
    let api = f.global::<TvaApi>();
    if api.get_occupe() {
        return;
    }
    let Some((envoi, dossier)) = ecran(|e| e.envoi.clone().map(|envoi| (envoi, e.dossier))) else {
        return;
    };
    api.set_occupe(true);
    api.set_message("".into());
    let faible = f.as_weak();
    let muet = faible.clone();
    let garde = Garde::new(move || {
        let _ = muet.upgrade_in_event_loop(move |f| {
            if ecran(|e| e.dossier == dossier) {
                let api = f.global::<TvaApi>();
                api.set_occupe(false);
                api.set_erreur(true);
                api.set_message_vu(false);
                api.set_message(SANS_REPONSE.into());
                afficher(&f);
            }
        });
    });
    Lecteur::new(envoi).ecrire(Box::new(move |ouvert| {
        let fait = match ouvert {
            Some((d, u)) => reglage(d, u),
            None => Err(FERME.into()),
        };
        garde.repondu();
        let _ = faible.upgrade_in_event_loop(move |f| {
            // Dossier refermé entre-temps : rien à dire ni à relire.
            if ecran(|e| e.dossier != dossier) {
                return;
            }
            let api = f.global::<TvaApi>();
            api.set_occupe(false);
            api.set_erreur(fait.is_err());
            if fait.is_ok() {
                apres(&api);
            }
            api.set_message_vu(false);
            api.set_message(fait.unwrap_or_else(|e| e).into());
            afficher(&f);
        });
    }));
}

fn oublier(f: &FenetrePrincipale) {
    ecran(|e| {
        e.generation += 1;
        e.dossier += 1;
        e.lu = None;
        e.vue = Vue::default();
    });
    let api = f.global::<TvaApi>();
    api.set_onglet(0);
    api.set_exercice(-1);
    api.set_periode(0);
    api.set_lecture(false);
    api.set_occupe(false);
    api.set_message("".into());
    api.set_erreur(false);
    api.set_nouveau_libelle("".into());
    api.set_nouveau_taux("".into());
    api.set_nouveaux_comptes("".into());
    fermer_detail(f);
    montrer(f);
}

pub(crate) fn installer(fenetre: &FenetrePrincipale, envoi: Sender<Ordre>) {
    ecran(|e| e.envoi = Some(envoi));
    let api = fenetre.global::<TvaApi>();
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
    quand!(on_ouvrir, |f, id| ouvrir(&f, id));
    quand!(on_fermer_detail, |f| fermer_detail(&f));
    quand!(on_basculer_journal, |f, code| regler(
        &f,
        move |d, u| basculer_journal(d, u, &code),
        |_| {}
    ));
    quand!(on_ajouter_taux, |f| {
        let api = f.global::<TvaApi>();
        let (libelle, taux, comptes) = (
            api.get_nouveau_libelle(),
            api.get_nouveau_taux(),
            api.get_nouveaux_comptes(),
        );
        regler(
            &f,
            move |d, u| ajouter_taux(d, u, &libelle, &taux, &comptes),
            |api| {
                api.set_nouveau_libelle("".into());
                api.set_nouveau_taux("".into());
                api.set_nouveaux_comptes("".into());
            },
        );
    });
    quand!(on_retirer_taux, |f, rang| {
        let taux = ecran(|e| {
            let rang = usize::try_from(rang).ok()?;
            e.lu.as_ref()?.taux.get(rang).cloned()
        });
        if let Some(taux) = taux {
            regler(&f, move |d, u| retirer_taux(d, u, &taux), |_| {});
        }
    });
}

#[cfg(test)]
mod essais;
