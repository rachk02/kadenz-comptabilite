//! Correspondance du bilan : chaque compte de détail des classes 1 à 5 tombe dans un poste et un
//! seul, pour un solde débiteur comme pour un solde créditeur. Les exceptions sont listées en
//! entier : rien n'est rangé au hasard, et tout changement de la table casse l'essai.
//!
//! Lecture de la table, telle qu'écrite par la source :
//! - « Soldes débiteurs » ou « soldes créditeurs » limite la mention, et toute la suite de la
//!   case, à ce sens ; sans mention, les deux sens ;
//! - « 12 (121 ou 129) » désigne 121 et 129 seulement, « 101 à 104 » les quatre comptes ;
//! - « p » : le compte est partagé entre plusieurs postes, sans règle de partage ;
//! - entre deux mentions qui couvrent un compte, la plus précise (le numéro le plus long)
//!   l'emporte : 478 va en BU et non avec « 47 » en DM, 479 en DV et non avec « 47 » en BJ.

use std::collections::{BTreeMap, BTreeSet};

use compta_plan::plan_officiel;

const TABLE: &str = include_str!("../donnees/etats/correspondance.csv");

#[derive(Debug)]
struct Mention {
    poste: String,
    prefixe: String,
    sauf: Vec<String>,
    /// `None` : les deux sens.
    sens: Option<char>,
    partiel: bool,
}

/// Découpe aux virgules qui ne sont pas entre parenthèses.
fn morceaux(case: &str) -> Vec<String> {
    let mut sortie = vec![String::new()];
    let mut profondeur = 0;
    for c in case.chars() {
        match c {
            '(' => profondeur += 1,
            ')' => profondeur -= 1,
            ',' if profondeur == 0 => {
                sortie.push(String::new());
                continue;
            }
            _ => {}
        }
        sortie.last_mut().unwrap().push(c);
    }
    sortie
}

fn numeros(texte: &str) -> Vec<String> {
    texte
        .split(|c: char| !c.is_ascii_digit())
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect()
}

fn mentions(poste: &str, case: &str) -> Vec<Mention> {
    let mut sens = None;
    let mut sortie = Vec::new();
    let case = case.replace("(-)", "");
    let case = match case.split_once(':') {
        Some((entete, reste)) => {
            let entete = entete.to_lowercase();
            assert!(entete.starts_with("soldes "), "{poste} : {case}");
            sens = Some(if entete.contains("débiteurs") {
                'D'
            } else {
                'C'
            });
            reste.to_string()
        }
        None => case,
    };
    for morceau in morceaux(&case) {
        let morceau = morceau.trim();
        if morceau.is_empty() {
            continue;
        }
        let (tete, parenthese) = match morceau.split_once('(') {
            Some((t, p)) => (t.trim(), p.trim_end_matches(')')),
            None => (morceau, ""),
        };
        let mention = |prefixe: String, sauf: Vec<String>| Mention {
            poste: poste.to_string(),
            prefixe,
            sauf,
            sens,
            partiel: tete.ends_with('p'),
        };
        if parenthese.starts_with("sauf") {
            sortie.push(mention(numeros(tete)[0].clone(), numeros(parenthese)));
        } else if !parenthese.is_empty() {
            sortie.extend(numeros(parenthese).into_iter().map(|n| mention(n, vec![])));
        } else if tete.contains('à') {
            let bornes: Vec<u32> = numeros(tete).iter().map(|n| n.parse().unwrap()).collect();
            sortie.extend((bornes[0]..=bornes[1]).map(|n| mention(n.to_string(), vec![])));
        } else {
            let n = numeros(tete);
            assert_eq!(n.len(), 1, "{poste} : « {morceau} »");
            sortie.push(mention(n[0].clone(), vec![]));
        }
    }
    sortie
}

fn table() -> Vec<Mention> {
    let mut lecteur = csv::ReaderBuilder::new()
        .delimiter(b';')
        .from_reader(TABLE.as_bytes());
    let mut sortie = Vec::new();
    for ligne in lecteur.records() {
        let l = ligne.unwrap();
        if l[0].starts_with("bilan-") {
            sortie.extend(mentions(&l[1], &l[2]));
            sortie.extend(mentions(&l[1], &l[3]));
        }
    }
    sortie
}

/// Les postes d'un compte pour un sens de solde, et s'ils se le partagent.
fn postes<'a>(table: &'a [Mention], compte: &str, sens: char) -> (BTreeSet<&'a str>, bool) {
    let couvrent: Vec<&Mention> = table
        .iter()
        .filter(|m| {
            compte.starts_with(&m.prefixe)
                && !m.sauf.iter().any(|s| compte.starts_with(s.as_str()))
                && m.sens.is_none_or(|s| s == sens)
        })
        .collect();
    let precision = couvrent.iter().map(|m| m.prefixe.len()).max().unwrap_or(0);
    let retenues = couvrent.iter().filter(|m| m.prefixe.len() == precision);
    let partiel = retenues.clone().all(|m| m.partiel);
    (retenues.map(|m| m.poste.as_str()).collect(), partiel)
}

/// Les comptes de détail du bilan (classes 1 à 5).
fn feuilles() -> Vec<String> {
    let plan = plan_officiel().unwrap();
    let parents: BTreeSet<_> = plan.iter().filter_map(|c| c.parent.as_deref()).collect();
    plan.iter()
        .filter(|c| c.compte.as_str() < "6" && !parents.contains(c.compte.as_str()))
        .map(|c| c.compte.clone())
        .collect()
}

/// Comptes sans poste dans la source, par sens du solde (D, C ou DC).
const SANS_POSTE: &str = "\
    1301:DC 1309:DC 132:DC 133:DC 134:DC 135:DC 136:DC 137:DC 1381:DC 1382:DC \
    1383:DC 1384:DC 186:DC 187:DC 188:DC 2394:DC 2395:DC 2398:DC 541:C 542:C 543:C \
    544:C 545:C 551:C 552:C 553:C 554:C 558:C 561:D 566:D 5711:C 5712:C 5721:C \
    5722:C 5731:C 5732:C 581:C 582:C 585:DC 588:DC";

/// Comptes marqués « p » dans la source, partagés entre plusieurs postes.
const PARTAGES: &str = "2818:AE+AH 2918:AE+AH 2919:AE+AF+AH 2939:AK+AL 2949:AM+AN";

#[test]
fn chaque_compte_de_bilan_a_un_poste_et_un_seul() {
    let table = table();
    let mut sans: BTreeMap<String, String> = BTreeMap::new();
    let mut partages: BTreeMap<String, String> = BTreeMap::new();
    let mut conflits = Vec::new();
    for compte in feuilles() {
        for sens in ['D', 'C'] {
            let (postes, partiel) = postes(&table, &compte, sens);
            if postes.is_empty() {
                sans.entry(compte.clone()).or_default().push(sens);
            } else if postes.len() > 1 {
                let liste = postes.iter().copied().collect::<Vec<_>>().join("+");
                if partiel {
                    partages.insert(compte.clone(), liste);
                } else {
                    conflits.push(format!("{compte} {sens} {liste}"));
                }
            }
        }
    }
    let texte = |m: &BTreeMap<String, String>| {
        m.iter()
            .map(|(c, v)| format!("{c}:{v}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(conflits, Vec::<String>::new());
    assert_eq!(texte(&sans), SANS_POSTE, "comptes sans poste");
    assert_eq!(texte(&partages), PARTAGES, "comptes partagés");
}

#[test]
fn les_lectures_de_la_table() {
    let table = table();
    let poste = |compte: &str, sens| {
        let (p, _) = postes(&table, compte, sens);
        p.into_iter().collect::<Vec<_>>().join("+")
    };
    assert_eq!(
        (poste("4781", 'D'), poste("4781", 'C')),
        ("BU".into(), "BU".into())
    );
    assert_eq!(
        (poste("4791", 'D'), poste("4791", 'C')),
        ("DV".into(), "DV".into())
    );
    assert_eq!(
        (poste("5211", 'D'), poste("5211", 'C')),
        ("BS".into(), "DR".into())
    );
    assert_eq!(poste("4998", 'C'), "DH");
    assert_eq!(poste("4991", 'C'), "DN");
}
