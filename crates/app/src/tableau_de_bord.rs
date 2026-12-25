//! Tableau de bord : trésorerie, créances, dettes, résultat provisoire et alertes,
//! chaque montant ouvrant les lignes qui le composent. Les chiffres et l'échéance
//! viennent de compta-stockage et compta-domaine, lus par le fil de travail.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::mpsc::Sender;

use chrono::{Datelike, NaiveDate};
use compta_domaine::chiffre::{Chiffre, LigneSource, Orientation};
use compta_domaine::ecriture::RefEcriture;
use compta_domaine::tableau_de_bord::{COMPTES_TRESORERIE, EcheanceCloture, EtatEcheance};
use compta_domaine::{CodeExercice, CodeJournal, Montant, NumeroCompte, Sens};
use compta_stockage::{
    DerniereSauvegarde, Dossier, Filtre, JOURNAL_A_NOUVEAUX, Resultat, TableauDeBord, Utilisateur,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::cloture::{FERME, jour, mois};
use crate::session::{Lecteur, Ordre};
use crate::{
    AlerteTdbUi, CarteTdbUi, ClotureApi, DetailTdbUi, FenetrePrincipale, LigneFicheUi, Page,
    PointTdbUi, TableauDeBordApi,
};

mod courbe;

/// Comptes d'attente et de virement qui doivent être soldés. Choix du logiciel,
/// non cité par le texte officiel (direction, 2026-12-25 03:19, point 3).
const COMPTES_A_SOLDER: &[&str] = &["585", "588", "186", "187", "188"];
const MENTION_A_SOLDER: &str =
    "Comptes 585, 588 et 186 à 188 : choix du logiciel, non cité par le texte officiel.";

/// Page ouverte par le lien d'une alerte.
const VERS_BROUILLARD: i32 = 1;
const VERS_PERIODES: i32 = 2;
const VERS_EXERCICE: i32 = 3;

/// Les deux montants de tiers disent ce que les comptes 40 et 41 y mettent,
/// selon le signe de leur solde.
const NOTE_CREANCES: &str = "Clients et avances aux fournisseurs, nets des dépréciations (soldes débiteurs des comptes 40 et 41)";
const NOTE_DETTES: &str =
    "Fournisseurs et avances des clients (soldes créditeurs des comptes 40 et 41)";

/// La date qui place une ligne dans les soldes : la valeur pour les à-nouveaux,
/// l'enregistrement sinon, comme dans le domaine.
fn date_retenue(journal: &CodeJournal, enregistrement: NaiveDate, valeur: NaiveDate) -> NaiveDate {
    if journal.to_string() == JOURNAL_A_NOUVEAUX {
        valeur
    } else {
        enregistrement
    }
}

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

fn francs(m: Montant) -> String {
    format!("{}\u{a0}FCFA", montant(m))
}

/// Une référence longue ne passe à la ligne qu'après un tiret, une barre ou un
/// souligné : une espace de largeur nulle y ouvre la coupure. Affichage seul.
fn coupable(reference: &str) -> String {
    let mut texte = String::new();
    for c in reference.chars() {
        texte.push(c);
        if matches!(c, '-' | '/' | '_') {
            texte.push('\u{200b}');
        }
    }
    texte
}

/// Solde de trésorerie à la fin de chaque mois de l'exercice : jusqu'à la fin de
/// la période choisie (`fin_choisie`), sinon jusqu'au mois d'aujourd'hui, donc
/// jusqu'au dernier pour un exercice terminé. Un exercice pas encore commencé va
/// jusqu'à sa dernière ligne. Un mois sans écriture garde le solde précédent.
/// Vide sans aucune ligne.
fn serie(
    mois_de_l_exercice: &[(NaiveDate, NaiveDate)],
    mouvements: &[(NaiveDate, i128)],
    derniere_ligne: Option<NaiveDate>,
    fin_choisie: Option<NaiveDate>,
    aujourd_hui: NaiveDate,
) -> Vec<(NaiveDate, Montant)> {
    if mouvements.is_empty() {
        return Vec::new();
    }
    let commence = mois_de_l_exercice
        .first()
        .is_some_and(|(debut, _)| *debut <= aujourd_hui);
    let limite = fin_choisie
        .or_else(|| commence.then_some(aujourd_hui))
        .or(derniere_ligne)
        .unwrap_or(aujourd_hui);
    mois_de_l_exercice
        .iter()
        .take_while(|(debut, _)| *debut <= limite)
        .map(|(debut, fin)| {
            let solde: i128 = mouvements
                .iter()
                .filter(|(date, _)| date <= fin)
                .map(|(_, v)| v)
                .sum();
            let borne = if solde < 0 { i64::MIN } else { i64::MAX };
            (*debut, Montant::new(i64::try_from(solde).unwrap_or(borne)))
        })
        .collect()
}

/// Référence de pièce et libellé d'une ligne.
type Pieces = HashMap<(RefEcriture, NumeroCompte), (String, String)>;

pub(crate) struct Lu {
    exercices: Vec<String>,
    exercice: usize,
    periodes: Vec<String>,
    periode: usize,
    tableau: TableauDeBord,
    /// Soldes non nuls des comptes à solder, compte par compte, avec leur libellé.
    a_solder: Vec<(String, Chiffre)>,
    pieces: Pieces,
    /// Premier jour du mois et trésorerie à la fin de ce mois.
    tendance: Vec<(NaiveDate, Montant)>,
}

/// `exercice` négatif : celui à clore, sinon le dernier. `periode` 0 : tout
/// l'exercice, sinon son mois de ce rang.
pub(crate) fn lire(
    d: &Dossier,
    u: &Utilisateur,
    exercice: i32,
    periode: i32,
    aujourd_hui: NaiveDate,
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
    let ouverture = CodeJournal::nouveau(JOURNAL_A_NOUVEAUX)?;
    let tableau = d.tableau_de_bord(
        u,
        code,
        bornes.map(|b| b.0),
        bornes.map(|b| b.1),
        std::slice::from_ref(&ouverture),
        aujourd_hui,
    )?;

    let filtre = Filtre {
        exercice: Some(code.clone()),
        ..Filtre::default()
    };
    let au = tableau.indicateurs.au;
    let mut pieces = Pieces::new();
    let mut soldes: BTreeMap<NumeroCompte, Vec<LigneSource>> = BTreeMap::new();
    let mut mouvements = Vec::new();
    let mut derniere_ligne = None;
    for l in d.journal(u, &filtre, 0, i64::MAX as usize)?.lignes {
        let date = date_retenue(&l.ecriture.journal, l.date_enregistrement, l.date_valeur);
        derniere_ligne = derniere_ligne.max(Some(date));
        if COMPTES_TRESORERIE
            .iter()
            .any(|p| l.compte.as_str().starts_with(p))
        {
            let valeur = i128::from(l.montant.unites());
            mouvements.push((
                date,
                if l.sens == Sens::Debit {
                    valeur
                } else {
                    -valeur
                },
            ));
        }
        if date <= au
            && COMPTES_A_SOLDER
                .iter()
                .any(|p| l.compte.as_str().starts_with(p))
        {
            soldes
                .entry(l.compte.clone())
                .or_default()
                .push(LigneSource {
                    ecriture: l.ecriture.clone(),
                    date_enregistrement: l.date_enregistrement,
                    date_valeur: l.date_valeur,
                    compte: l.compte.clone(),
                    sens: l.sens,
                    montant: l.montant,
                });
        }
        pieces.insert((l.ecriture, l.compte), (l.reference_piece, l.libelle));
    }
    let libelles: HashMap<NumeroCompte, String> = d
        .comptes(u)?
        .into_iter()
        .map(|c| (c.numero, c.libelle))
        .collect();
    let mut a_solder = Vec::new();
    for (compte, lignes) in soldes {
        let chiffre = Chiffre::de(Orientation::Debit, lignes)?;
        if chiffre.montant != Montant::ZERO {
            let libelle = libelles.get(&compte).cloned().unwrap_or_default();
            a_solder.push((format!("{} {libelle}", compte.as_str()), chiffre));
        }
    }

    let bornes_des_mois: Vec<_> = mois_de_l_exercice
        .iter()
        .map(|p| (p.debut, p.fin))
        .collect();
    let tendance = serie(
        &bornes_des_mois,
        &mouvements,
        derniere_ligne,
        bornes.map(|b| b.1),
        aujourd_hui,
    );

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
        tableau,
        a_solder,
        pieces,
        tendance,
    }))
}

// Présentation, sur le fil de travail.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Carte {
    titre: &'static str,
    montant: String,
    periode: String,
    note: &'static str,
    /// Rang du détail que la carte ouvre ; -1 : aucune écriture.
    id: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Alerte {
    titre: &'static str,
    texte: String,
    /// Au survol.
    survol: String,
    grave: bool,
    lien: &'static str,
    /// Page du lien ; 0 : le lien ouvre le détail `id`.
    code: i32,
    id: i32,
}

pub(crate) struct Detail {
    titre: String,
    total: String,
    /// Date, écriture, pièce, compte, libellé, montant.
    lignes: Vec<[String; 6]>,
    /// L'écriture de chaque ligne, dans le même ordre.
    ecritures: Vec<RefEcriture>,
}

#[derive(Default)]
pub(crate) struct Tendance {
    courbe: courbe::Courbe,
    /// Mois et solde, au survol de chaque point.
    textes: Vec<String>,
    maximum: String,
    debut: String,
    fin: String,
}

fn tracer(mois_lus: &[(NaiveDate, Montant)]) -> Tendance {
    let nom = |d: &NaiveDate| mois(d.year(), d.month());
    let valeurs: Vec<i64> = mois_lus.iter().map(|(_, m)| m.unites()).collect();
    Tendance {
        courbe: courbe::courbe(&valeurs),
        textes: mois_lus
            .iter()
            .map(|(d, m)| format!("{} : {}", nom(d), francs(*m)))
            .collect(),
        maximum: valeurs
            .iter()
            .max()
            .map(|m| format!("Plus haut : {}", francs(Montant::new(*m))))
            .unwrap_or_default(),
        debut: mois_lus.first().map(|(d, _)| nom(d)).unwrap_or_default(),
        fin: mois_lus.last().map(|(d, _)| nom(d)).unwrap_or_default(),
    }
}

pub(crate) struct Vue {
    exercices: Vec<String>,
    exercice: usize,
    periodes: Vec<String>,
    periode: usize,
    cartes: Vec<Carte>,
    alertes: Vec<Alerte>,
    details: Vec<Detail>,
    sauvegarde: String,
    tendance: Tendance,
}

/// Ajoute le détail d'un chiffre et rend son rang.
fn ranger(details: &mut Vec<Detail>, titre: String, chiffre: &Chiffre, pieces: &Pieces) -> i32 {
    let mut lignes: Vec<&LigneSource> = chiffre.lignes.iter().collect();
    let date =
        |l: &LigneSource| date_retenue(&l.ecriture.journal, l.date_enregistrement, l.date_valeur);
    lignes.sort_by_key(|l| (date(l), l.ecriture.clone()));
    let ecritures = lignes.iter().map(|l| l.ecriture.clone()).collect();
    let lignes = lignes
        .into_iter()
        .map(|l| {
            let (piece, libelle) = pieces
                .get(&(l.ecriture.clone(), l.compte.clone()))
                .cloned()
                .unwrap_or_default();
            let signe = chiffre.orientation.valeur(l);
            [
                jour(date(l)),
                format!("{} n° {}", l.ecriture.journal, l.ecriture.numero),
                coupable(&piece),
                l.compte.as_str().into(),
                libelle,
                montant(Montant::new(i64::try_from(signe).unwrap_or(i64::MAX))),
            ]
        })
        .collect();
    let id = i32::try_from(details.len()).unwrap_or(-1);
    details.push(Detail {
        titre,
        total: francs(chiffre.montant),
        lignes,
        ecritures,
    });
    id
}

/// Alerte de l'article 22 : une seule date en tête, la plus proche, les deux
/// lectures au survol. Rien tant que l'échéance est lointaine.
fn alerte_cloture(e: &EcheanceCloture) -> Option<Alerte> {
    let proche = jour(e.limite_de_date_a_date.min(e.limite_trimestre_civil));
    let suite = match e.etat {
        EtatEcheance::Lointaine => return None,
        EtatEcheance::Approche => format!("approche de sa date limite, le {proche}."),
        EtatEcheance::DepasseeSelonUneLecture => {
            format!("a passé sa date limite du {proche}, selon une des deux lectures.")
        }
        EtatEcheance::Depassee => format!("a passé sa date limite du {proche}."),
    };
    let periode = mois(e.debut_periode.year(), e.debut_periode.month());
    let de = if periode.starts_with(['a', 'o']) {
        "d'"
    } else {
        "de "
    };
    Some(Alerte {
        titre: "Clôture informatique (article 22)",
        texte: format!("La clôture du mois {de}{periode} {suite}"),
        survol: format!(
            "Deux lectures du délai : {} de date à date, {} en trimestres civils.",
            jour(e.limite_de_date_a_date),
            jour(e.limite_trimestre_civil)
        ),
        grave: true,
        lien: "Voir les périodes",
        code: VERS_PERIODES,
        id: -1,
    })
}

pub(crate) fn presenter(lu: Lu) -> Vue {
    let i = &lu.tableau.indicateurs;
    let mut details = Vec::new();
    let au = format!("Au {}", jour(i.au));
    let du_au = format!("Du {} au {}", jour(i.du), jour(i.au));
    let sens = match i.resultat.montant.unites() {
        _ if i.resultat.lignes.is_empty() => "Produits moins charges",
        0 => "Ni bénéfice ni perte",
        m if m > 0 => "Bénéfice",
        _ => "Perte",
    };
    let cartes = [
        (
            "Trésorerie",
            &i.tresorerie,
            &au,
            if i.tresorerie.montant.unites() < 0 {
                "Négative en cas de découvert"
            } else {
                ""
            },
        ),
        ("Créances", &i.creances, &au, NOTE_CREANCES),
        ("Dettes", &i.dettes, &au, NOTE_DETTES),
        ("Résultat provisoire", &i.resultat, &du_au, sens),
    ]
    .into_iter()
    .map(|(titre, chiffre, periode, note)| {
        // Sans aucune ligne, ce n'est pas un zéro. Les tiers soldés ne laissent
        // aucune ligne non plus : on ne dit pas qu'il n'y a pas d'écriture.
        let (valeur, id) = if chiffre.lignes.is_empty() {
            let vide = match titre {
                "Créances" => "Aucune créance",
                "Dettes" => "Aucune dette",
                _ => "Aucune écriture",
            };
            (vide.into(), -1)
        } else {
            let entete = format!("{titre}, {}", periode.to_lowercase());
            let id = ranger(&mut details, entete, chiffre, &lu.pieces);
            (francs(chiffre.montant), id)
        };
        Carte {
            titre,
            montant: valeur,
            periode: periode.clone(),
            note,
            id,
        }
    })
    .collect();

    let mut alertes = Vec::new();
    if lu.tableau.a_nouveaux_absents {
        alertes.push(Alerte {
            titre: "À-nouveaux absents",
            texte: "Les à-nouveaux de cet exercice ne sont pas enregistrés : les soldes d'ouverture manquent.".into(),
            grave: true,
            lien: "Voir l'exercice",
            code: VERS_EXERCICE,
            id: -1,
            ..Alerte::default()
        });
    }
    let brouillards = lu.tableau.brouillards_en_attente;
    if brouillards > 0 {
        let texte = if brouillards == 1 {
            "1 brouillard dans le dossier, compté dans aucun montant.".into()
        } else {
            format!("{brouillards} brouillards dans le dossier, comptés dans aucun montant.")
        };
        alertes.push(Alerte {
            titre: "Écritures à valider",
            texte,
            lien: "Voir le brouillard",
            code: VERS_BROUILLARD,
            id: -1,
            ..Alerte::default()
        });
    }
    for (nom, chiffre) in &lu.a_solder {
        let entete = format!("{nom}, {}", au.to_lowercase());
        let id = ranger(&mut details, entete, chiffre, &lu.pieces);
        let cote = if chiffre.montant.unites() > 0 {
            "débiteur"
        } else {
            "créditeur"
        };
        let valeur = montant(chiffre.montant);
        alertes.push(Alerte {
            titre: "Compte d'attente non soldé",
            texte: format!(
                "{nom} : solde {cote} de {}.",
                valeur.trim_start_matches('-')
            ),
            survol: MENTION_A_SOLDER.into(),
            lien: "Voir les écritures",
            id,
            ..Alerte::default()
        });
    }
    alertes.extend(
        lu.tableau
            .echeance_cloture
            .as_ref()
            .and_then(alerte_cloture),
    );

    let sauvegarde = match lu.tableau.derniere_sauvegarde {
        DerniereSauvegarde::Le(d) => format!("Dernière sauvegarde : {}", jour(d.date())),
        // Le bandeau de la fenêtre dit déjà que les sauvegardes ne se font pas.
        _ => String::new(),
    };
    Vue {
        exercices: lu.exercices,
        exercice: lu.exercice,
        periodes: lu.periodes,
        periode: lu.periode,
        cartes,
        alertes,
        details,
        sauvegarde,
        tendance: tracer(&lu.tendance),
    }
}

// Fil de l'interface.

#[derive(Default)]
struct Ecran {
    envoi: Option<Sender<Ordre>>,
    generation: u64,
    details: Vec<Detail>,
    /// Rang du détail montré.
    montre: usize,
    fiche_generation: u64,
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

/// Ne remplace une liste de choix que si elle change : la case garde son choix.
fn choix(actuel: ModelRc<SharedString>, voulu: &[String]) -> Option<ModelRc<SharedString>> {
    let meme =
        actuel.row_count() == voulu.len() && actuel.iter().zip(voulu).all(|(a, b)| a == b.as_str());
    (!meme).then(|| modele(voulu.iter().map(SharedString::from).collect()))
}

fn montrer(f: &FenetrePrincipale, vue: Option<Vue>) {
    let api = f.global::<TableauDeBordApi>();
    let Some(vue) = vue else {
        ecran(|e| e.details.clear());
        api.set_exercices(ModelRc::default());
        api.set_periodes(ModelRc::default());
        api.set_cartes(ModelRc::default());
        api.set_alertes(ModelRc::default());
        api.set_sauvegarde("".into());
        montrer_tendance(&api, Tendance::default());
        return;
    };
    if let Some(m) = choix(api.get_exercices(), &vue.exercices) {
        api.set_exercices(m);
    }
    if let Some(m) = choix(api.get_periodes(), &vue.periodes) {
        api.set_periodes(m);
    }
    api.set_exercice(i32::try_from(vue.exercice).unwrap_or(0));
    api.set_periode(i32::try_from(vue.periode).unwrap_or(0));
    api.set_cartes(modele(
        vue.cartes
            .iter()
            .map(|c| CarteTdbUi {
                titre: c.titre.into(),
                montant: c.montant.as_str().into(),
                periode: c.periode.as_str().into(),
                note: c.note.into(),
                id: c.id,
            })
            .collect(),
    ));
    api.set_alertes(modele(
        vue.alertes
            .iter()
            .map(|a| AlerteTdbUi {
                titre: a.titre.into(),
                texte: a.texte.as_str().into(),
                survol: a.survol.as_str().into(),
                grave: a.grave,
                lien: a.lien.into(),
                code: a.code,
                id: a.id,
            })
            .collect(),
    ));
    api.set_sauvegarde(vue.sauvegarde.as_str().into());
    montrer_tendance(&api, vue.tendance);
    ecran(|e| e.details = vue.details);
}

fn montrer_tendance(api: &TableauDeBordApi<'_>, t: Tendance) {
    api.set_tendance_points(modele(
        t.courbe
            .points
            .iter()
            .zip(&t.textes)
            .map(|(&(x, y), texte)| PointTdbUi {
                x,
                y,
                texte: texte.into(),
            })
            .collect(),
    ));
    api.set_tendance_trace(t.courbe.trace.into());
    api.set_tendance_aire(t.courbe.aire.into());
    api.set_tendance_trace_miroir(t.courbe.trace_miroir.into());
    api.set_tendance_aire_miroir(t.courbe.aire_miroir.into());
    api.set_tendance_zero(t.courbe.zero);
    api.set_tendance_max(t.maximum.into());
    api.set_tendance_debut(t.debut.into());
    api.set_tendance_fin(t.fin.into());
}

fn fermer_fiche(f: &FenetrePrincipale) {
    // Une lecture encore en route ne rouvrira pas la fiche.
    ecran(|e| e.fiche_generation += 1);
    let api = f.global::<TableauDeBordApi>();
    api.set_fiche_ouverte(false);
}

struct Fiche {
    titre: String,
    infos: Vec<String>,
    /// Compte, libellé, débit, crédit.
    lignes: Vec<[String; 4]>,
    total: String,
}

/// La fiche des livres (`livres::fiche`, privée), relue ici pour l'écriture cliquée.
fn lire_fiche(d: &Dossier, u: &Utilisateur, cible: &RefEcriture) -> Resultat<Option<Fiche>> {
    let Some(ecriture) = d.ecriture(u, cible)? else {
        return Ok(None);
    };
    let noms: HashMap<NumeroCompte, String> = d
        .comptes(u)?
        .into_iter()
        .map(|c| (c.numero, c.libelle))
        .collect();
    let donnees = ecriture.donnees();
    let mut total = Montant::ZERO;
    let mut lignes = Vec::new();
    for l in ecriture.lignes() {
        let (debit, credit) = match l.sens {
            Sens::Debit => {
                total = total.plus(l.montant)?;
                (montant(l.montant), String::new())
            }
            Sens::Credit => (String::new(), montant(l.montant)),
        };
        lignes.push([
            l.compte.as_str().into(),
            noms.get(&l.compte).cloned().unwrap_or_default(),
            debit,
            credit,
        ]);
    }
    let mut infos = vec![
        donnees.libelle.clone(),
        format!("Pièce {}", coupable(&donnees.reference_piece)),
        format!("Enregistrée le {}", jour(donnees.date_enregistrement)),
        format!("Date de valeur : {}", jour(donnees.date_valeur)),
    ];
    if !donnees.auteur.is_empty() {
        infos.push(format!("Validée par {}", donnees.auteur));
    }
    Ok(Some(Fiche {
        titre: format!("Écriture {} n° {}", cible.journal.as_str(), cible.numero),
        infos,
        lignes,
        total: format!("Total : {}", francs(total)),
    }))
}

fn montrer_fiche(f: &FenetrePrincipale, lu: Result<Option<Fiche>, String>) {
    let api = f.global::<TableauDeBordApi>();
    match lu {
        Ok(Some(fiche)) => {
            api.set_fiche_titre(fiche.titre.into());
            api.set_fiche_infos(modele(fiche.infos.into_iter().map(Into::into).collect()));
            api.set_fiche_lignes(modele(
                fiche
                    .lignes
                    .into_iter()
                    .map(|[compte, libelle, debit, credit]| LigneFicheUi {
                        compte: compte.into(),
                        libelle: libelle.into(),
                        debit: debit.into(),
                        credit: credit.into(),
                    })
                    .collect(),
            ));
            api.set_fiche_total(fiche.total.into());
            api.set_fiche_ouverte(true);
        }
        Ok(None) => api.set_message("Écriture introuvable.".into()),
        Err(message) => api.set_message(message.into()),
    }
}

/// L'écriture de la ligne cliquée dans le détail montré.
fn cible(ligne: i32) -> Option<RefEcriture> {
    ecran(|e| {
        let detail = e.details.get(e.montre)?;
        detail.ecritures.get(usize::try_from(ligne).ok()?).cloned()
    })
}

fn ouvrir_ecriture(f: &FenetrePrincipale, ligne: i32) {
    let (Some(cible), Some((envoi, generation))) = (
        cible(ligne),
        ecran(|e| {
            e.fiche_generation += 1;
            e.envoi.clone().map(|envoi| (envoi, e.fiche_generation))
        }),
    ) else {
        return;
    };
    let faible = f.as_weak();
    Lecteur::new(envoi).lire(Box::new(move |ouvert| {
        let lu = match ouvert {
            Some((d, u)) => lire_fiche(d, u, &cible).map_err(|e| e.to_string()),
            None => Err(FERME.into()),
        };
        let _ = faible.upgrade_in_event_loop(move |f| {
            if ecran(|e| e.fiche_generation == generation) {
                montrer_fiche(&f, lu);
            }
        });
    }));
}

fn fermer_detail(f: &FenetrePrincipale) {
    let api = f.global::<TableauDeBordApi>();
    api.set_detail_ouvert(false);
    api.set_detail_titre("".into());
    api.set_detail_total("".into());
    api.set_detail(ModelRc::default());
    fermer_fiche(f);
}

fn ouvrir(f: &FenetrePrincipale, id: i32) {
    let api = f.global::<TableauDeBordApi>();
    // Les montants encore affichés sont ceux de la période qu'on quitte.
    if api.get_lecture() {
        return;
    }
    // Une alerte ou une carte ouvre un autre détail : la fiche du précédent part.
    fermer_fiche(f);
    ecran(|e| {
        let Some(rang) = usize::try_from(id).ok().filter(|&i| i < e.details.len()) else {
            return;
        };
        e.montre = rang;
        let d = &e.details[rang];
        api.set_detail(modele(
            d.lignes
                .iter()
                .map(
                    |[date, ecriture, piece, compte, libelle, montant]| DetailTdbUi {
                        date: date.into(),
                        ecriture: ecriture.into(),
                        piece: piece.into(),
                        compte: compte.into(),
                        libelle: libelle.into(),
                        montant: montant.into(),
                    },
                )
                .collect(),
        ));
        api.set_detail_titre(d.titre.as_str().into());
        api.set_detail_total(d.total.as_str().into());
        api.set_detail_ouvert(true);
    });
}

/// -1 : l'exercice par défaut.
fn exercice_demande(api: &TableauDeBordApi<'_>) -> i32 {
    if api.get_choisi() {
        api.get_exercice()
    } else {
        -1
    }
}

/// Relit l'écran ; la réponse d'une lecture dépassée est jetée.
fn afficher(f: &FenetrePrincipale) {
    let api = f.global::<TableauDeBordApi>();
    let Some((envoi, generation)) = ecran(|e| {
        e.generation += 1;
        e.envoi.clone().map(|envoi| (envoi, e.generation))
    }) else {
        return;
    };
    fermer_detail(f);
    api.set_lecture(true);
    api.set_message("".into());
    let (exercice, periode) = (exercice_demande(&api), api.get_periode());
    let faible = f.as_weak();
    Lecteur::new(envoi).lire(Box::new(move |ouvert| {
        let montre = match ouvert {
            Some((d, u)) => {
                let aujourd_hui = chrono::Local::now().date_naive();
                lire(d, u, exercice, periode, aujourd_hui)
                    .map(|lu| lu.map(presenter))
                    .map_err(|e| e.to_string())
            }
            None => Err(FERME.into()),
        };
        let _ = faible.upgrade_in_event_loop(move |f| {
            if ecran(|e| e.generation != generation) {
                return;
            }
            let api = f.global::<TableauDeBordApi>();
            api.set_lecture(false);
            // Une lecture refusée ne laisse pas les anciens chiffres.
            match montre {
                Ok(vue) => montrer(&f, vue),
                Err(message) => {
                    montrer(&f, None);
                    api.set_message(message.into());
                }
            }
        });
    }));
}

fn oublier(f: &FenetrePrincipale) {
    ecran(|e| e.generation += 1);
    let api = f.global::<TableauDeBordApi>();
    api.set_exercice(-1);
    api.set_periode(0);
    api.set_choisi(false);
    api.set_lecture(false);
    api.set_message("".into());
    fermer_detail(f);
    api.set_fiche_titre("".into());
    api.set_fiche_total("".into());
    api.set_fiche_infos(ModelRc::default());
    api.set_fiche_lignes(ModelRc::default());
    montrer(f, None);
}

fn aller(f: &FenetrePrincipale, code: i32) {
    match code {
        VERS_BROUILLARD => f.set_page(Page::Brouillard),
        VERS_PERIODES | VERS_EXERCICE => {
            f.global::<ClotureApi>()
                .set_onglet(i32::from(code == VERS_EXERCICE));
            f.set_page(Page::Cloture);
        }
        _ => {}
    }
}

pub(crate) fn installer(fenetre: &FenetrePrincipale, envoi: Sender<Ordre>) {
    ecran(|e| e.envoi = Some(envoi));
    let api = fenetre.global::<TableauDeBordApi>();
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
    quand!(on_ouvrir_ecriture, |f, ligne| ouvrir_ecriture(&f, ligne));
    quand!(on_fermer_fiche, |f| fermer_fiche(&f));
    quand!(on_aller, |f, code| aller(&f, code));
}

#[cfg(test)]
mod essais;
