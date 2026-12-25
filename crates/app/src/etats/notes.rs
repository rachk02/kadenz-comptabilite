//! Notes annexes en tableaux : lignes et colonnes du modèle officiel
//! (`plan/donnees/notes/notes-lignes.csv`, p. 1025 à 1034). Ne sont calculées
//! que les cases que les postes du bilan donnent avec certitude ; les autres se
//! saisissent. Un total incomplet reste vide.

use std::collections::{BTreeMap, BTreeSet};

use compta_domaine::Montant;
use compta_etats::{Bilan, Composant, Raison};

use super::lecture::{lire_montant, montant};

/// Lignes et colonnes des notes du modèle.
const MODELE: &str = include_str!("../../../plan/donnees/notes/notes-lignes.csv");

/// Notes présentées en tableau ; les autres se rédigent.
pub(crate) const EN_TABLEAU: [&str; 6] = ["3A", "3C", "4", "6", "7", "8"];

/// Comptes d'amortissements et de dépréciations, retranchés au bilan.
const DEDUCTIONS: [&str; 5] = ["28", "29", "39", "49", "59"];

/// Ce qu'une ligne du modèle reçoit.
#[derive(Debug, Clone, Copy)]
enum Regle {
    /// Comptes des `postes` du bilan : ceux qui commencent par `avec` (tous si
    /// vide) et pas par `sauf`. `deduction` : les amortissements ou
    /// dépréciations (comptes `avec`), montrés en positif.
    Comptes {
        postes: &'static [&'static str],
        avec: &'static [&'static str],
        sauf: &'static [&'static str],
        deduction: bool,
    },
    /// Somme d'autres lignes (ordres du modèle).
    Somme(&'static [u16]),
    /// Première ligne moins les suivantes.
    Moins(u16, &'static [u16]),
}

const fn brut(postes: &'static [&'static str], avec: &'static [&'static str]) -> Regle {
    Regle::Comptes {
        postes,
        avec,
        sauf: &[],
        deduction: false,
    }
}

const fn retrait(postes: &'static [&'static str], avec: &'static [&'static str]) -> Regle {
    Regle::Comptes {
        postes,
        avec,
        sauf: &[],
        deduction: true,
    }
}

const fn sauf(postes: &'static [&'static str], sauf: &'static [&'static str]) -> Regle {
    Regle::Comptes {
        postes,
        avec: &[],
        sauf,
        deduction: false,
    }
}

/// Comptes des immeubles de placement, tels que le plan les nomme.
const TERRAINS_PLACEMENT: &[&str] = &["2281"];
const BATIMENTS_PLACEMENT: &[&str] = &["2315", "2325"];

fn regle(note: &str, ordre: u16) -> Option<Regle> {
    use Regle::{Moins, Somme};
    Some(match (note, ordre) {
        ("3A", 1) => Somme(&[2, 3, 4, 5]),
        ("3A", 2) => brut(&["AE"], &[]),
        ("3A", 3) => brut(&["AF"], &[]),
        ("3A", 4) => brut(&["AG"], &[]),
        ("3A", 5) => brut(&["AH"], &[]),
        ("3A", 6) => Somme(&[7, 8, 9, 10, 11, 12, 13]),
        ("3A", 7) => sauf(&["AJ"], TERRAINS_PLACEMENT),
        ("3A", 8) => brut(&["AJ"], TERRAINS_PLACEMENT),
        ("3A", 9) => sauf(&["AK"], BATIMENTS_PLACEMENT),
        ("3A", 10) => brut(&["AK"], BATIMENTS_PLACEMENT),
        ("3A", 11) => brut(&["AL"], &[]),
        ("3A", 12) => brut(&["AM"], &[]),
        ("3A", 13) => brut(&["AN"], &[]),
        ("3A", 14) => Somme(&[15, 16]),
        ("3A", 15) => brut(&["AP"], &["251"]),
        ("3A", 16) => brut(&["AP"], &["252"]),
        ("3A", 17) => Somme(&[18, 19]),
        ("3A", 18) => brut(&["AR"], &[]),
        ("3A", 19) => brut(&["AS"], &[]),
        ("3A", 20) => Somme(&[1, 6, 14, 17]),
        ("3C", 1) => retrait(&["AE"], &["28"]),
        ("3C", 2) => retrait(&["AF"], &["28"]),
        ("3C", 3) => retrait(&["AG"], &["28"]),
        ("3C", 4) => retrait(&["AH"], &["28"]),
        ("3C", 5) => Somme(&[1, 2, 3, 4]),
        // Le 282 et le 283 ne distinguent pas les immeubles de placement : la
        // répartition n'est sûre que s'il n'y en a pas (voir `indistinct`).
        ("3C", 6) => retrait(&["AJ"], &["28"]),
        ("3C", 7) => retrait(&[], &["28"]),
        ("3C", 8) => retrait(&["AK"], &["28"]),
        ("3C", 9) => retrait(&[], &["28"]),
        ("3C", 10) => retrait(&["AL"], &["28"]),
        ("3C", 11) => retrait(&["AM"], &["28"]),
        ("3C", 12) => retrait(&["AN"], &["28"]),
        ("3C", 13) => Somme(&[6, 7, 8, 9, 10, 11, 12]),
        ("3C", 14) => Somme(&[5, 13]),
        ("4", 1) => brut(&["AR"], &[]),
        ("4", 2) => brut(&["AS"], &["271"]),
        ("4", 3) => brut(&["AS"], &["272"]),
        ("4", 4) => brut(&["AS"], &["273"]),
        ("4", 5) => brut(&["AS"], &["274"]),
        ("4", 6) => brut(&["AS"], &["275"]),
        ("4", 7) => brut(&["AS"], &["276"]),
        ("4", 8) => Somme(&[1, 2, 3, 4, 5, 6, 7]),
        ("4", 9) => retrait(&["AR"], &["296"]),
        ("4", 10) => retrait(&["AS"], &["297"]),
        ("4", 11) => Moins(8, &[9, 10]),
        ("6", 1..=8) => brut(
            &["BB"],
            match ordre {
                1 => &["31"],
                2 => &["32"],
                3 => &["33"],
                4 => &["34"],
                5 => &["35"],
                6 => &["36"],
                7 => &["37"],
                _ => &["38"],
            },
        ),
        ("6", 9) => Somme(&[1, 2, 3, 4, 5, 6, 7, 8]),
        ("6", 10) => retrait(&["BB"], &["39"]),
        ("6", 11) => Moins(9, &[10]),
        ("7", 1) => Regle::Comptes {
            postes: &["BI"],
            avec: &["411"],
            sauf: &["4112", "4116"],
            deduction: false,
        },
        ("7", 2) => Regle::Comptes {
            postes: &["BI"],
            avec: &["412"],
            sauf: &["4122"],
            deduction: false,
        },
        ("7", 3) => brut(&["BI"], &["4116"]),
        ("7", 4) => brut(&["BI"], &["4112", "4122"]),
        ("7", 5) => brut(&["BI"], &["414"]),
        ("7", 6) => brut(&["BI"], &["415"]),
        ("7", 7) => brut(&["BI"], &["416"]),
        ("7", 8) => brut(&["BI"], &["418"]),
        ("7", 9) => Somme(&[1, 2, 3, 4, 5, 6, 7, 8]),
        ("7", 10) => retrait(&["BI"], &["491"]),
        ("7", 11) => Moins(9, &[10]),
        ("7", 12) => brut(&["DI"], &["4191"]),
        ("7", 13) => brut(&["DI"], &["4192"]),
        ("7", 14) => sauf(&["DI"], &["4191", "4192"]),
        ("7", 15) => Somme(&[12, 13, 14]),
        ("8", 1) => brut(&["BJ"], &["42"]),
        ("8", 2) => brut(&["BJ"], &["43"]),
        ("8", 3) => brut(&["BJ"], &["44"]),
        ("8", 4) => brut(&["BJ"], &["45"]),
        ("8", 5) => brut(&["BJ"], &["46"]),
        ("8", 6) => brut(&["BJ"], &["475"]),
        ("8", 7) => Regle::Comptes {
            postes: &["BJ"],
            avec: &["47"],
            sauf: &["475", "478"],
            deduction: false,
        },
        ("8", 8) => brut(&["BJ"], &["185"]),
        // Comptes de liaison (186 à 188) : sans poste au bilan, nuls s'ils ne
        // sont pas signalés (voir `incertaines`).
        ("8", 9 | 10) => brut(&[], &[]),
        ("8", 11) => Somme(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
        ("8", 12) => retrait(&["BJ"], &["49"]),
        ("8", 13) => Moins(11, &[12]),
        _ => return None,
    })
}

/// Rôle d'une colonne de valeurs (rang à partir de 0, après le libellé).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Colonne {
    /// Solde à la clôture de l'exercice.
    Cloture,
    /// Solde à la clôture précédente, qui ouvre l'exercice.
    Ouverture,
    Variation,
    Libre,
}

fn colonne(note: &str, rang: usize) -> Colonne {
    match (note, rang) {
        ("3A", 0) | ("3C", 0) => Colonne::Ouverture,
        ("3A", 6) | ("3C", 3) => Colonne::Cloture,
        ("4" | "6" | "7" | "8", 0) => Colonne::Cloture,
        ("4" | "6" | "7" | "8", 1) => Colonne::Ouverture,
        ("4" | "6" | "7" | "8", 2) => Colonne::Variation,
        _ => Colonne::Libre,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Case {
    pub texte: String,
    pub editable: bool,
    /// Clé de saisie : « ordre.colonne ».
    pub cle: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LigneNote {
    pub libelle: String,
    pub total: bool,
    /// Comptes dont viennent les montants calculés.
    pub source: String,
    pub cases: Vec<Case>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tableau {
    /// En-tête du libellé puis des valeurs.
    pub colonnes: Vec<String>,
    pub lignes: Vec<LigneNote>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NoteEnTableaux {
    pub tableaux: Vec<Tableau>,
    /// Ce qui empêche des totaux ou des cases.
    pub avertissements: Vec<String>,
}

/// Lignes d'une note : (ordre, libellé, colonnes).
fn modele(note: &str) -> Vec<(u16, &'static str, &'static str)> {
    MODELE
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut champs = l.split(';');
            let (n, ordre, libelle, colonnes) = (
                champs.next()?,
                champs.next()?,
                champs.next()?,
                champs.next()?,
            );
            let commentaire = libelle.starts_with(['"', '(']) || libelle.starts_with("Commentaire");
            (n == note && colonnes.contains('|') && !commentaire)
                .then(|| Some((ordre.parse().ok()?, libelle, colonnes)))
                .flatten()
        })
        .collect()
}

fn commence(compte: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| compte.starts_with(p))
}

/// Les comptes d'un poste du bilan.
fn composants<'a>(bilan: &'a Bilan, poste: &str) -> &'a [Composant] {
    bilan
        .actif
        .poste(poste)
        .or_else(|| bilan.passif.poste(poste))
        .map_or(&[], |p| p.composants.as_slice())
}

/// Montants (clôture, ouverture) d'une règle sur les comptes, et comptes lus.
fn somme_des_comptes(bilan: &Bilan, regle: Regle) -> Option<(Montant, Montant, Vec<String>)> {
    let Regle::Comptes {
        postes,
        avec,
        sauf,
        deduction,
    } = regle
    else {
        return None;
    };
    let (mut n, mut p, mut lus) = (Montant::ZERO, Montant::ZERO, Vec::new());
    for c in postes.iter().flat_map(|r| composants(bilan, r)) {
        let compte = c.compte.as_str();
        if commence(compte, &DEDUCTIONS) != deduction
            || (!avec.is_empty() && !commence(compte, avec))
            || commence(compte, sauf)
        {
            continue;
        }
        // Les déductions sont négatives dans les composants du poste.
        let (a, b) = if deduction {
            (c.montant.oppose().ok()?, c.precedent.oppose().ok()?)
        } else {
            (c.montant, c.precedent)
        };
        n = n.plus(a).ok()?;
        p = p.plus(b).ok()?;
        lus.push(compte.to_string());
    }
    Some((n, p, lus))
}

/// Lignes d'un tableau dont le calcul n'est pas sûr, et pourquoi.
fn incertaines(note: &str, bilan: &Bilan) -> (BTreeSet<u16>, Vec<String>) {
    let mut lignes = BTreeSet::new();
    let mut raisons = Vec::new();
    // Un compte partagé sans répartition n'est dans aucun poste.
    let non_repartis: Vec<&str> = bilan
        .anomalies
        .iter()
        .filter(|a| a.raison == Raison::NonReparti)
        .map(|a| a.compte.as_str())
        .collect();
    if note == "3C" && non_repartis.iter().any(|c| c.starts_with("28")) {
        lignes.extend([1, 4]);
        raisons.push(format!(
            "Amortissements à répartir (bilan) : {}. Les lignes incorporelles se saisissent.",
            non_repartis.join(", ")
        ));
    }
    if note == "3C" {
        for (poste, placement, ordres) in [
            ("AJ", TERRAINS_PLACEMENT, [6, 7]),
            ("AK", BATIMENTS_PLACEMENT, [8, 9]),
        ] {
            let c = composants(bilan, poste);
            if c.iter().any(|c| commence(c.compte.as_str(), placement)) {
                lignes.extend(ordres);
                raisons.push(format!(
                    "Immeubles de placement présents au poste {poste} : les amortissements ne \
                     les distinguent pas, à saisir."
                ));
            }
        }
    }
    if note == "8" {
        for (ordre, prefixes) in [(9, &["186", "187"][..]), (10, &["188"])] {
            if bilan
                .anomalies
                .iter()
                .any(|a| commence(a.compte.as_str(), prefixes))
            {
                raisons.push(format!(
                    "Choix du logiciel, non cité par le texte officiel : comptes de liaison {} \
                     sans poste au bilan, non compris dans la note comme dans BJ.",
                    prefixes.join(" et ")
                ));
            }
        }
    }
    (lignes, raisons)
}

/// Comptes d'un poste couvert qu'aucune ligne du tableau ne reçoit.
fn sans_ligne(note: &str, ordres: &[u16], bilan: &Bilan) -> Vec<(&'static str, bool, String)> {
    let regles: Vec<Regle> = ordres.iter().filter_map(|&o| regle(note, o)).collect();
    let mut postes: BTreeSet<(&'static str, bool)> = BTreeSet::new();
    let mut pris: BTreeSet<String> = BTreeSet::new();
    for r in &regles {
        if let Regle::Comptes {
            postes: p,
            deduction,
            ..
        } = r
        {
            postes.extend(p.iter().map(|p| (*p, *deduction)));
            if let Some((_, _, lus)) = somme_des_comptes(bilan, *r) {
                pris.extend(lus);
            }
        }
    }
    // La note 3C ne suit que les amortissements : les dépréciations n'y entrent pas.
    let retranches: &[&str] = if note == "3C" { &["28"] } else { &DEDUCTIONS };
    let mut oublies = Vec::new();
    for (poste, deduction) in postes {
        oublies.extend(
            composants(bilan, poste)
                .iter()
                .map(|c| c.compte.as_str())
                .filter(|c| {
                    let voulu = if deduction {
                        commence(c, retranches)
                    } else {
                        !commence(c, &DEDUCTIONS)
                    };
                    voulu && !pris.contains(*c)
                })
                .map(|c| (poste, deduction, c.to_string())),
        );
    }
    oublies
}

/// Les postes (et leur colonne) dont une ligne dépend, par elle ou ses termes.
fn sources(note: &str, ordre: u16, profondeur: u8) -> Vec<(&'static str, bool)> {
    let termes: Vec<u16> = match regle(note, ordre) {
        Some(Regle::Comptes {
            postes, deduction, ..
        }) => return postes.iter().map(|p| (*p, deduction)).collect(),
        Some(Regle::Somme(s)) => s.to_vec(),
        Some(Regle::Moins(a, m)) => m.iter().copied().chain([a]).collect(),
        None => Vec::new(),
    };
    if profondeur == 0 {
        return Vec::new();
    }
    termes
        .into_iter()
        .flat_map(|o| sources(note, o, profondeur - 1))
        .collect()
}

/// Variation en % de N-1 à N, à une décimale ; vide sans base.
fn variation(n: &str, p: &str) -> String {
    let lire = |t: &str| lire_montant(t).flatten().map(|m| i128::from(m.unites()));
    match (lire(n), lire(p)) {
        // Sur une base négative, un pourcentage se lirait à l'envers : vide.
        (Some(n), Some(p)) if p > 0 => {
            let dixiemes = ((n - p) * 2000 / p + if n >= p { 1 } else { -1 }) / 2;
            let signe = if dixiemes < 0 { "-" } else { "" };
            let d = dixiemes.unsigned_abs();
            format!("{signe}{},{} %", d / 10, d % 10)
        }
        _ => String::new(),
    }
}

/// Les tableaux d'une note, saisies comprises. `saisies` : « ordre.colonne ».
pub(crate) fn composer(
    note: &str,
    bilan: &Bilan,
    avec_courant: bool,
    avec_precedent: bool,
    saisies: &BTreeMap<String, String>,
) -> Option<NoteEnTableaux> {
    if !EN_TABLEAU.contains(&note) {
        return None;
    }
    let mut groupes: Vec<(&str, Vec<(u16, &str)>)> = Vec::new();
    for (ordre, libelle, colonnes) in modele(note) {
        match groupes.last_mut() {
            Some((c, lignes)) if *c == colonnes => lignes.push((ordre, libelle)),
            _ => groupes.push((colonnes, vec![(ordre, libelle)])),
        }
    }
    let (incertaines, mut avertissements) = incertaines(note, bilan);
    // Liste des filiales : ni libellé fixe ni total, cinq lignes du modèle.
    if let Some((_, lignes)) = groupes
        .iter_mut()
        .find(|(c, _)| c.starts_with("Dénomination sociale|"))
    {
        *lignes = (101..106).map(|ordre| (ordre, "")).collect();
    }
    let mut tableaux = Vec::new();
    for (colonnes, lignes) in groupes {
        let colonnes: Vec<String> = colonnes.split('|').map(str::to_string).collect();
        // Sans libellé fixe, la première colonne se saisit aussi.
        let libre = lignes.iter().all(|l| l.1.is_empty());
        let valeurs = colonnes.len().saturating_sub(usize::from(!libre));
        let ordres: Vec<u16> = lignes.iter().map(|l| l.0).collect();
        // Le tableau des filiales de la note 4 n'a pas de colonnes d'exercice.
        let par_exercice = note.starts_with('3') || colonnes.iter().any(|c| c == "Année N");
        let role = |k| {
            if par_exercice {
                colonne(note, k)
            } else {
                Colonne::Libre
            }
        };
        let oublies = sans_ligne(note, &ordres, bilan);
        if !oublies.is_empty() {
            avertissements.push(format!(
                "Comptes sans ligne dans le modèle : {}. Les totaux qui les concernent ne se \
                 calculent pas.",
                oublies
                    .iter()
                    .map(|o| o.2.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let mut textes: BTreeMap<(u16, usize), String> = BTreeMap::new();
        let mut editables: BTreeSet<(u16, usize)> = BTreeSet::new();
        let mut comptes: BTreeMap<u16, String> = BTreeMap::new();
        // Les lignes de comptes d'abord, les totaux ensuite, dans leur ordre de
        // dépendance (au plus trois niveaux).
        for &(ordre, _) in &lignes {
            let r = regle(note, ordre);
            if matches!(r, Some(Regle::Somme(_) | Regle::Moins(..))) {
                continue;
            }
            let lu = r
                .filter(|_| !incertaines.contains(&ordre))
                .and_then(|r| somme_des_comptes(bilan, r));
            if let Some((_, _, lus)) = &lu
                && !lus.is_empty()
            {
                comptes.insert(ordre, lus.join(", "));
            }
            for k in 0..valeurs {
                let calcule = lu.as_ref().and_then(|(n, p, _)| match role(k) {
                    Colonne::Cloture if avec_courant => Some(montant(*n)),
                    Colonne::Ouverture if avec_precedent => Some(montant(*p)),
                    _ => None,
                });
                match calcule {
                    Some(t) => {
                        textes.insert((ordre, k), t);
                    }
                    None if role(k) != Colonne::Variation => {
                        editables.insert((ordre, k));
                        if let Some(t) = saisies.get(&format!("{ordre}.{k}")) {
                            textes.insert((ordre, k), t.clone());
                        }
                    }
                    None => {}
                }
            }
        }
        for _ in 0..3 {
            for &(ordre, _) in &lignes {
                let (plus, moins): (&[u16], &[u16]) = match regle(note, ordre) {
                    Some(Regle::Somme(s)) => (s, &[]),
                    Some(Regle::Moins(a, m)) => {
                        let premier: &[u16] = match a {
                            8 => &[8],
                            9 => &[9],
                            _ => &[11],
                        };
                        (premier, m)
                    }
                    _ => continue,
                };
                let dependances = sources(note, ordre, 3);
                if oublies.iter().any(|o| dependances.contains(&(o.0, o.1))) {
                    continue;
                }
                for k in 0..valeurs {
                    if role(k) == Colonne::Variation {
                        continue;
                    }
                    let valeur =
                        |o: &u16| textes.get(&(*o, k)).and_then(|t| lire_montant(t).flatten());
                    let somme = |ordres: &[u16]| {
                        ordres
                            .iter()
                            .try_fold(Montant::ZERO, |s, o| s.plus(valeur(o)?).ok())
                    };
                    if let Some(total) = somme(plus).and_then(|a| a.moins(somme(moins)?).ok()) {
                        textes.insert((ordre, k), montant(total));
                    }
                }
            }
        }
        for &(ordre, _) in &lignes {
            for k in 0..valeurs {
                if role(k) == Colonne::Variation {
                    let texte = |k: usize| textes.get(&(ordre, k)).map_or("", String::as_str);
                    let v = variation(texte(0), texte(1));
                    textes.insert((ordre, k), v);
                }
            }
        }
        if par_exercice {
            for &(ordre, libelle) in &lignes {
                let lire = |k: usize| {
                    textes
                        .get(&(ordre, k))
                        .and_then(|t| lire_montant(t).flatten())
                        .map(|m| i128::from(m.unites()))
                };
                for k in (0..valeurs).filter(|&k| role(k) != Colonne::Variation) {
                    if let Some(t) = textes.get(&(ordre, k))
                        && lire_montant(t).is_none()
                    {
                        avertissements
                            .push(format!("{libelle} : « {t} » n'est pas un montant entier."));
                    }
                }
                // Échéances : elles font l'année N.
                if matches!(note, "4" | "7" | "8")
                    && let (Some(n), Some(a), Some(b), Some(c)) =
                        (lire(0), lire(3), lire(4), lire(5))
                    && a + b + c != n
                {
                    avertissements
                        .push(format!("{libelle} : les échéances ne font pas l'année N."));
                }
                // 3C : D = A + B - C.
                if note == "3C"
                    && let (Some(a), Some(b), Some(c), Some(d)) =
                        (lire(0), lire(1), lire(2), lire(3))
                    && a + b - c != d
                {
                    avertissements.push(format!("{libelle} : D diffère de A + B - C."));
                }
            }
        }
        tableaux.push(Tableau {
            lignes: lignes
                .iter()
                .map(|&(ordre, libelle)| LigneNote {
                    libelle: libelle.to_string(),
                    total: matches!(regle(note, ordre), Some(Regle::Somme(_) | Regle::Moins(..))),
                    source: comptes.remove(&ordre).unwrap_or_default(),
                    cases: (0..valeurs)
                        .map(|k| Case {
                            texte: textes.remove(&(ordre, k)).unwrap_or_default(),
                            editable: editables.contains(&(ordre, k)),
                            cle: format!("{ordre}.{k}"),
                        })
                        .collect(),
                })
                .collect(),
            colonnes,
        });
    }
    Some(NoteEnTableaux {
        tableaux,
        avertissements,
    })
}

#[cfg(test)]
mod essais {
    use compta_domaine::NumeroCompte;
    use compta_etats::{Soldes, Tables};

    use super::*;

    fn soldes(lignes: &[(&str, i64)]) -> Soldes {
        lignes
            .iter()
            .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
            .collect()
    }

    fn case(n: &NoteEnTableaux, libelle: &str, colonne: usize) -> Case {
        n.tableaux
            .iter()
            .flat_map(|t| &t.lignes)
            .find(|l| l.libelle == libelle)
            .unwrap()
            .cases[colonne]
            .clone()
    }

    #[test]
    fn les_notes_en_tableaux_reprennent_les_postes_du_bilan() {
        // Voltania Génie Électrique SARL, données fictives.
        let s = soldes(&[
            ("2441", 900),
            ("2844", -300),
            // Une dépréciation d'immobilisation ne vide pas la note 3C.
            ("2941", -20),
            ("311", 80),
            ("391", -10),
            ("4111", 500),
            ("491", -40),
            ("4191", -70),
            ("5211", 40),
            ("1013", -1_100),
        ]);
        let bilan = Tables::avec_choix().unwrap().bilan(&s, None).unwrap();
        let aucune = BTreeMap::new();
        let note = |n| composer(n, &bilan, true, false, &aucune).unwrap();
        let brut = |r: &str| montant(bilan.actif.poste(r).unwrap().brut);

        let a = note("3A");
        assert_eq!(
            case(&a, "Matériel, mobilier et actifs biologiques", 6).texte,
            "900"
        );
        assert_eq!(case(&a, "TOTAL GENERAL", 6).texte, brut("AZ"));
        // Sans exercice précédent, l'ouverture et les mouvements se saisissent.
        assert!(case(&a, "Matériel de transport", 0).editable);
        assert!(case(&a, "Matériel de transport", 1).editable);

        assert_eq!(case(&note("3C"), "TOTAL GENERAL", 3).texte, "300");
        assert!(note("3C").avertissements.is_empty());
        assert_eq!(case(&note("8"), "TOTAL BRUT AUTRES CREANCES", 0).texte, "0");
        assert_eq!(case(&note("8"), "TOTAL NET DE DEPRECIATION", 0).texte, "0");
        assert_eq!(case(&note("6"), "TOTAL NET DE DEPRECIATION", 0).texte, "70");
        let clients = note("7");
        assert_eq!(case(&clients, "TOTAL NET DE DEPRECIATION", 0).texte, "460");
        assert_eq!(case(&clients, "TOTAL CLIENTS CREDITEURS", 0).texte, "70");
        for n in EN_TABLEAU {
            assert!(!note(n).tableaux.is_empty(), "{n}");
        }
    }

    #[test]
    fn les_saisies_completent_les_totaux_et_une_variation_se_calcule() {
        let bilan = Tables::avec_choix()
            .unwrap()
            .bilan(
                &soldes(&[("311", 150), ("5211", -150)]),
                Some(&soldes(&[("311", 100)])),
            )
            .unwrap();
        let n = composer("6", &bilan, true, true, &BTreeMap::new()).unwrap();
        assert_eq!(case(&n, "Marchandises", 2).texte, "50,0 %");
        assert!(!case(&n, "Marchandises", 0).editable);
        let filiales = composer("4", &bilan, true, true, &BTreeMap::new()).unwrap();
        let liste = &filiales.tableaux[1];
        assert_eq!(liste.lignes.len(), 5);
        assert!(liste.lignes[0].cases.len() == 6 && liste.lignes[0].cases[0].editable);
    }
}
