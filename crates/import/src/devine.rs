//! Devine la lecture d'un relevé : séparateur, colonnes, format des dates et
//! sens. Ce qui admet deux lectures est un doute, que seul un choix de
//! l'utilisateur lève ; tant qu'il en reste un, rien ne s'importe.

use chrono::{Datelike, NaiveDate};
use compta_domaine::Montant;
use compta_domaine::message::MessageCompose;
use compta_domaine::rapprochement::{LigneReleve, Releve};

use crate::Refus;
use crate::releve::{
    ColonnesMontant, FormatReleve, Table, equilibrer, est_classeur, lignes, table_classeur,
    table_csv,
};

/// Formats de date essayés, avec le nom montré.
const DATES: [(&str, &str); 6] = [
    ("%d/%m/%Y", "JJ/MM/AAAA"),
    ("%m/%d/%Y", "MM/JJ/AAAA"),
    ("%Y-%m-%d", "AAAA-MM-JJ"),
    ("%d-%m-%Y", "JJ-MM-AAAA"),
    ("%m-%d-%Y", "MM-JJ-AAAA"),
    ("%d.%m.%Y", "JJ.MM.AAAA"),
];

/// Ce que l'utilisateur a répondu ou réglé, qui fait autorité ; `retenu`, le
/// réglage du compte, ne vaut que ce que le fichier confirme. Le reste se
/// devine. `reference` vide : aucune colonne de référence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choix {
    pub separateur: Option<u8>,
    pub format_date: Option<String>,
    pub date: Option<String>,
    pub libelle: Option<String>,
    pub reference: Option<String>,
    /// Vrai : colonnes débit et crédit ; faux : une colonne signée.
    pub debit_credit: Option<bool>,
    pub montant: Option<String>,
    pub debit: Option<String>,
    pub credit: Option<String>,
    pub inverse: Option<bool>,
    pub retenu: Option<Box<Choix>>,
}

impl Choix {
    /// Les champs fixés par `autre` l'emportent.
    pub fn completer(&mut self, autre: &Choix) {
        macro_rules! prendre {
            ($($c:ident),*) => {$( if autre.$c.is_some() { self.$c = autre.$c.clone(); } )*};
        }
        prendre!(
            separateur,
            format_date,
            date,
            libelle,
            reference,
            debit_credit,
            montant,
            debit,
            credit,
            inverse
        );
    }

    /// Le réglage retenu après un import lu avec ce format.
    pub fn de(f: &FormatReleve) -> Choix {
        Choix {
            retenu: Some(Box::new(Choix::champs(f))),
            ..Choix::default()
        }
    }

    fn champs(f: &FormatReleve) -> Choix {
        let mut c = Choix {
            separateur: Some(f.separateur),
            format_date: Some(f.format_date.clone()),
            date: Some(f.date.clone()),
            libelle: Some(f.libelle.clone()),
            reference: Some(f.reference.clone().unwrap_or_default()),
            ..Choix::default()
        };
        match &f.montant {
            ColonnesMontant::Signe { colonne, inverse } => {
                c.debit_credit = Some(false);
                c.montant = Some(colonne.clone());
                c.inverse = Some(*inverse);
            }
            ColonnesMontant::DebitCredit { debit, credit } => {
                c.debit_credit = Some(true);
                c.debit = Some(debit.clone());
                c.credit = Some(credit.clone());
            }
        }
        c
    }
}

/// Une question, et ce que chaque réponse fixe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doute {
    pub question: String,
    pub reponses: Vec<(String, Choix)>,
}

/// Ce qui a été compris du fichier.
#[derive(Debug)]
pub struct Analyse {
    pub classeur: bool,
    pub en_tete: Vec<String>,
    pub format: FormatReleve,
    pub lignes: Vec<LigneReleve>,
    /// Pourquoi les lignes ne se lisent pas.
    pub refus: Option<Refus>,
    pub doutes: Vec<Doute>,
    /// Les colonnes du réglage retenu ont servi.
    pub retenu: bool,
    /// Le réglage retenu ne correspond pas à ce fichier : il n'est pas repris.
    pub ecarte: bool,
    soldes: Option<(Montant, Montant)>,
}

fn refus(modele: &'static str) -> Refus {
    Refus {
        ligne: None,
        message: MessageCompose::new(modele, &[]),
    }
}

impl Analyse {
    /// Le nom montré du format de date.
    pub fn nom_date(&self) -> &'static str {
        DATES
            .iter()
            .find(|(f, _)| *f == self.format.format_date)
            .map_or("", |(_, n)| n)
    }

    /// Les formats de date proposés au réglage : (format, nom montré).
    pub fn formats_de_date() -> &'static [(&'static str, &'static str)] {
        &DATES
    }

    /// Le relevé à importer : refusé tant qu'un doute reste, sans les soldes,
    /// ou si les soldes ne concordent pas.
    pub fn releve(&self) -> Result<Releve, Refus> {
        if let Some(r) = &self.refus {
            return Err(r.clone());
        }
        if !self.doutes.is_empty() {
            return Err(refus("Répondez d'abord aux questions sur la lecture."));
        }
        let Some((ouverture, cloture)) = self.soldes else {
            return Err(refus(
                "Donnez les soldes d'ouverture et de clôture du relevé.",
            ));
        };
        equilibrer(self.lignes.clone(), ouverture, cloture)
    }
}

/// Minuscules sans accents.
fn simple(texte: &str) -> String {
    texte
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            _ => c,
        })
        .collect()
}

/// Les colonnes dont le nom contient un des mots, hors soldes.
fn nommees<'a>(en_tete: &'a [String], mots: &[&str]) -> Vec<&'a String> {
    en_tete
        .iter()
        .filter(|c| {
            let n = simple(c);
            !n.contains("solde") && mots.iter().any(|m| n.contains(m))
        })
        .collect()
}

struct Colonnes<'a> {
    dates: Vec<&'a String>,
    montants: Vec<&'a String>,
    debits: Vec<&'a String>,
    credits: Vec<&'a String>,
    libelles: Vec<&'a String>,
    references: Vec<&'a String>,
}

fn colonnes(en_tete: &[String]) -> Colonnes<'_> {
    let dates = nommees(en_tete, &["date"]);
    let hors_dates = |v: Vec<&'_ String>| -> Vec<String> {
        v.into_iter()
            .filter(|c| !dates.contains(c))
            .cloned()
            .collect()
    };
    let retrouver = |v: Vec<String>| -> Vec<&String> {
        v.iter()
            .filter_map(|n| en_tete.iter().find(|c| *c == n))
            .collect()
    };
    let debits = retrouver(hors_dates(nommees(en_tete, &["debit"])));
    let credits = retrouver(hors_dates(nommees(en_tete, &["credit"])));
    // « Montant débit » est un débit, pas un second montant.
    let montants: Vec<&String> = retrouver(hors_dates(nommees(en_tete, &["montant", "amount"])))
        .into_iter()
        .filter(|c| !debits.contains(c) && !credits.contains(c))
        .collect();
    // L'ordre des mots dit la préférence.
    let mut libelles: Vec<&String> = Vec::new();
    for mot in [
        "libelle",
        "description",
        "intitule",
        "designation",
        "motif",
        "nature",
        "detail",
        "operation",
    ] {
        for c in retrouver(hors_dates(nommees(en_tete, &[mot]))) {
            if !libelles.contains(&c)
                && !montants.contains(&c)
                && !debits.contains(&c)
                && !credits.contains(&c)
            {
                libelles.push(c);
            }
        }
    }
    let references = retrouver(hors_dates(nommees(en_tete, &["ref", "piece", "numero"])))
        .into_iter()
        .filter(|c| !libelles.contains(c))
        .collect();
    Colonnes {
        dates,
        montants,
        debits,
        credits,
        libelles,
        references,
    }
}

fn score(t: &Table) -> (usize, usize) {
    let c = colonnes(&t.en_tete);
    let reconnues = usize::from(!c.dates.is_empty())
        + usize::from(!c.libelles.is_empty())
        + usize::from(!c.montants.is_empty() || (!c.debits.is_empty() && !c.credits.is_empty()));
    (reconnues, t.en_tete.len())
}

fn nom_separateur(s: u8) -> &'static str {
    match s {
        b';' => "Point-virgule",
        b',' => "Virgule",
        _ => "Tabulation",
    }
}

/// La table et son séparateur ; un doute si deux séparateurs se valent.
fn table(octets: &[u8], choix: Option<u8>) -> Result<(Table, u8, Option<Doute>), Refus> {
    if let Some(s) = choix {
        return Ok((table_csv(octets, s)?, s, None));
    }
    let mut essais: Vec<(u8, Table)> = (*b";,\t")
        .into_iter()
        .filter_map(|s| table_csv(octets, s).ok().map(|t| (s, t)))
        .collect();
    // Tri stable : à égalité, le point-virgule reste devant.
    essais.sort_by_key(|(_, t)| std::cmp::Reverse(score(t)));
    if essais.is_empty() {
        return Ok((table_csv(octets, b';')?, b';', None));
    }
    let meilleur = score(&essais[0].1).0;
    let rivaux: Vec<u8> = essais
        .iter()
        .filter(|(_, t)| meilleur >= 2 && score(t).0 == meilleur)
        .map(|(s, _)| *s)
        .collect();
    let doute = (rivaux.len() > 1).then(|| Doute {
        question: "Le fichier se découpe de deux façons : quel est le séparateur ?".into(),
        reponses: rivaux
            .iter()
            .map(|&s| {
                (
                    nom_separateur(s).to_string(),
                    Choix {
                        separateur: Some(s),
                        ..Choix::default()
                    },
                )
            })
            .collect(),
    });
    let (s, t) = essais.swap_remove(0);
    Ok((t, s, doute))
}

fn valeurs<'a>(t: &'a Table, nom: &str) -> Vec<&'a str> {
    let Some(i) = t.en_tete.iter().position(|c| c == nom) else {
        return Vec::new();
    };
    t.lignes
        .iter()
        .map(|(_, l)| l.get(i).map_or("", String::as_str))
        .collect()
}

fn dates_lues(t: &Table, colonne: &str, format: &str) -> Option<Vec<NaiveDate>> {
    valeurs(t, colonne)
        .into_iter()
        .map(|v| {
            NaiveDate::parse_from_str(v, format)
                .ok()
                .filter(|d| d.year() >= 1900)
        })
        .collect()
}

/// Une colonne fixée qui existe, sinon la première candidate, avec un doute
/// quand plusieurs candidates ne disent pas la même chose.
fn choisir(
    t: &Table,
    fixee: &Option<String>,
    candidates: &[&String],
    question: &str,
    fixer: impl Fn(String) -> Choix,
    doutes: &mut Vec<Doute>,
) -> String {
    if let Some(f) = fixee {
        // Absente : vide, donc à choisir dans les réglages.
        return if t.en_tete.contains(f) {
            f.clone()
        } else {
            String::new()
        };
    }
    let Some(premiere) = candidates.first() else {
        return String::new();
    };
    if candidates
        .iter()
        .any(|c| valeurs(t, c) != valeurs(t, premiere))
    {
        doutes.push(Doute {
            question: question.into(),
            reponses: candidates
                .iter()
                .map(|c| ((*c).clone(), fixer((*c).clone())))
                .collect(),
        });
    }
    (*premiere).clone()
}

/// Lit ce qu'on peut du fichier. `soldes` : ouverture et clôture tapées, qui
/// vérifient le sens sans jamais être tirées du fichier.
pub fn analyser(
    octets: &[u8],
    choix: &Choix,
    soldes: Option<(Montant, Montant)>,
) -> Result<Analyse, Refus> {
    let explicite = choix;
    let classeur = est_classeur(octets);
    let mut doutes = Vec::new();
    let (t, separateur) = if classeur {
        (table_classeur(octets)?, choix.separateur.unwrap_or(b';'))
    } else {
        let (t, s, doute) = table(octets, choix.separateur)?;
        doutes.extend(doute);
        (t, s)
    };
    let c = colonnes(&t.en_tete);

    // Le réglage retenu ne vaut que si toutes ses colonnes sont là.
    let retenu = explicite.retenu.as_deref();
    let applique = retenu.filter(|r| {
        [
            &r.date,
            &r.libelle,
            &r.reference,
            &r.montant,
            &r.debit,
            &r.credit,
        ]
        .into_iter()
        .flatten()
        .all(|n| n.is_empty() || t.en_tete.contains(n))
    });
    let (servi, ecarte) = (applique.is_some(), retenu.is_some() && applique.is_none());
    // Séparateur, date et sens se relisent toujours sur le fichier.
    let mut fixe = applique.map_or_else(Choix::default, |r| Choix {
        date: r.date.clone(),
        libelle: r.libelle.clone(),
        reference: r.reference.clone(),
        debit_credit: r.debit_credit,
        montant: r.montant.clone(),
        debit: r.debit.clone(),
        credit: r.credit.clone(),
        ..Choix::default()
    });
    fixe.completer(explicite);
    let choix = &fixe;

    let mut dates = c.dates.clone();
    if dates.is_empty() {
        dates = t
            .en_tete
            .iter()
            .filter(|n| {
                !t.lignes.is_empty() && DATES.iter().any(|(f, _)| dates_lues(&t, n, f).is_some())
            })
            .collect();
    }
    dates.sort_by_key(|d| !simple(d).contains("operation"));
    let date = choisir(
        &t,
        &choix.date,
        &dates,
        "Deux colonnes de date : laquelle est la date de l'opération ?",
        |n| Choix {
            date: Some(n),
            ..Choix::default()
        },
        &mut doutes,
    );

    let format_date = match &choix.format_date {
        Some(f) => f.clone(),
        None => {
            let mut lisibles: Vec<(&str, &str, Vec<NaiveDate>)> = DATES
                .iter()
                .filter_map(|&(f, n)| dates_lues(&t, &date, f).map(|d| (f, n, d)))
                .collect();
            // Deux formats qui donnent les mêmes dates ne sont pas un doute.
            lisibles.dedup_by(|a, b| a.2 == b.2);
            // Le format retenu vient en tête, sans lever la question.
            if let Some(r) = applique.and_then(|r| r.format_date.as_deref()) {
                lisibles.sort_by_key(|(f, ..)| *f != r);
            }
            if lisibles.len() > 1 && !t.lignes.is_empty() {
                doutes.push(Doute {
                    question: "Les dates se lisent de deux façons : comment sont-elles écrites ?"
                        .into(),
                    reponses: lisibles
                        .iter()
                        .map(|(f, n, d)| {
                            (
                                format!("{n} (première : {})", d[0].format("%d/%m/%Y")),
                                Choix {
                                    format_date: Some((*f).into()),
                                    ..Choix::default()
                                },
                            )
                        })
                        .collect(),
                });
            }
            lisibles.first().map_or(DATES[0].0, |l| l.0).into()
        }
    };

    let paire = !c.debits.is_empty() && !c.credits.is_empty();
    let debit_credit = choix.debit_credit.unwrap_or_else(|| {
        if paire && !c.montants.is_empty() {
            let fixer = |dc| Choix {
                debit_credit: Some(dc),
                ..Choix::default()
            };
            doutes.push(Doute {
                question: "Le fichier a un montant, et aussi un débit et un crédit : que lire ?"
                    .into(),
                reponses: vec![
                    ("La colonne du montant".into(), fixer(false)),
                    ("Les colonnes débit et crédit".into(), fixer(true)),
                ],
            });
        }
        paire && c.montants.is_empty()
    });
    let montant = if debit_credit {
        let debit = choisir(
            &t,
            &choix.debit,
            &c.debits,
            "Quelle est la colonne du débit ?",
            |n| Choix {
                debit: Some(n),
                ..Choix::default()
            },
            &mut doutes,
        );
        let credit = choisir(
            &t,
            &choix.credit,
            &c.credits,
            "Quelle est la colonne du crédit ?",
            |n| Choix {
                credit: Some(n),
                ..Choix::default()
            },
            &mut doutes,
        );
        ColonnesMontant::DebitCredit { debit, credit }
    } else {
        let colonne = choisir(
            &t,
            &choix.montant,
            &c.montants,
            "Quelle est la colonne du montant ?",
            |n| Choix {
                montant: Some(n),
                ..Choix::default()
            },
            &mut doutes,
        );
        ColonnesMontant::Signe {
            colonne,
            inverse: choix
                .inverse
                .or(applique.and_then(|r| r.inverse))
                .unwrap_or(false),
        }
    };

    let existe = |f: &Option<String>| f.as_ref().filter(|n| t.en_tete.contains(n)).cloned();
    // Une colonne fixée et absente se redemande, sans repli sur une autre.
    let libelle = match &choix.libelle {
        Some(_) => existe(&choix.libelle).unwrap_or_default(),
        None => c
            .libelles
            .first()
            .map_or_else(String::new, |s| (*s).clone()),
    };
    let reference = match &choix.reference {
        Some(r) if r.is_empty() => None,
        Some(_) => existe(&choix.reference),
        None => c.references.first().map(|s| (*s).clone()),
    };
    let mut format = FormatReleve {
        separateur,
        format_date,
        date,
        libelle,
        reference,
        montant,
    };

    let manque = |nom: &str, message| nom.is_empty().then(|| refus(message));
    let absente = manque(&format.date, "Choisissez la colonne de la date.")
        .or_else(|| manque(&format.libelle, "Choisissez la colonne du libellé."))
        .or_else(|| match &format.montant {
            ColonnesMontant::Signe { colonne, .. } => {
                manque(colonne, "Choisissez la colonne du montant.")
            }
            ColonnesMontant::DebitCredit { debit, credit } => {
                manque(debit, "Choisissez la colonne du débit.")
                    .or_else(|| manque(credit, "Choisissez la colonne du crédit."))
            }
        });
    let (mut lues, refus_lecture) = match absente {
        Some(r) => (Vec::new(), Some(r)),
        None => match lignes(&t, &format) {
            Ok(l) => (l, None),
            Err(r) => (Vec::new(), Some(r)),
        },
    };

    // Le sens, contre les soldes tapés.
    if let Some((ouverture, cloture)) = soldes
        && !lues.is_empty()
    {
        let somme: i128 = lues.iter().map(|l| i128::from(l.montant.unites())).sum();
        let ecart = i128::from(cloture.unites()) - i128::from(ouverture.unites());
        let (tel_quel, a_l_envers) = (somme == ecart, -somme == ecart);
        match &mut format.montant {
            // `tel_quel` et `a_l_envers` valent ici pour le sens montré.
            ColonnesMontant::Signe { inverse, .. } if choix.inverse.is_none() => {
                let retenu = applique.and_then(|r| r.inverse);
                let question = match (tel_quel, a_l_envers, retenu) {
                    (true, true, _) => Some(
                        "Les soldes ne disent pas le sens : un montant positif est-il une entrée ou une sortie ?",
                    ),
                    (false, true, _) => Some(
                        "Les soldes tapés contredisent le sens attendu, ou sont intervertis. Vérifiez-les : un montant positif est-il une entrée ou une sortie ?",
                    ),
                    _ => None,
                };
                // Sans réglage retenu, l'aperçu montre le sens que donnent les soldes.
                if a_l_envers && !tel_quel && retenu.is_none() {
                    *inverse = true;
                    for l in &mut lues {
                        l.montant = Montant::new(-l.montant.unites());
                    }
                }
                if let Some(question) = question {
                    let fixer = |i| Choix {
                        inverse: Some(i),
                        ..Choix::default()
                    };
                    let mut reponses = vec![
                        ("Positif : une entrée".into(), fixer(false)),
                        ("Positif : une sortie".into(), fixer(true)),
                    ];
                    if *inverse {
                        reponses.reverse();
                    }
                    doutes.push(Doute {
                        question: question.into(),
                        reponses,
                    });
                }
            }
            ColonnesMontant::DebitCredit { debit, credit } if a_l_envers && !tel_quel => {
                doutes.push(Doute {
                    question:
                        "Les soldes ne concordent que si les deux colonnes sont lues à l'envers, ou les soldes sont intervertis : vérifiez-les."
                            .into(),
                    reponses: vec![(
                        format!("« {debit} » : les entrées ; « {credit} » : les sorties"),
                        Choix {
                            debit: Some(credit.clone()),
                            credit: Some(debit.clone()),
                            ..Choix::default()
                        },
                    )],
                });
            }
            ColonnesMontant::DebitCredit { debit, credit }
                if tel_quel
                    && a_l_envers
                    && (explicite.debit.is_none() || explicite.credit.is_none()) =>
            {
                let fixer = |d: &str, c: &str| {
                    (
                        format!("« {d} » : les sorties ; « {c} » : les entrées"),
                        Choix {
                            debit: Some(d.into()),
                            credit: Some(c.into()),
                            ..Choix::default()
                        },
                    )
                };
                doutes.push(Doute {
                    question: "Les soldes ne disent pas le sens des deux colonnes : laquelle porte les sorties ?"
                        .into(),
                    reponses: vec![fixer(debit, credit), fixer(credit, debit)],
                });
            }
            _ => {}
        }
    }

    // Deux colonnes du même nom : on ne saurait pas laquelle est lue.
    let utilisees = match &format.montant {
        ColonnesMontant::Signe { colonne, .. } => vec![colonne],
        ColonnesMontant::DebitCredit { debit, credit } => vec![debit, credit],
    };
    let double = utilisees
        .into_iter()
        .chain([&format.date, &format.libelle])
        .find(|n| !n.is_empty() && t.en_tete.iter().filter(|c| c == n).count() > 1);
    let refus_lecture = double
        .map(|n| Refus {
            ligne: Some(1),
            message: MessageCompose::new(
                "Deux colonnes s'appellent « {} » : renommez-en une dans le fichier.",
                &[n],
            ),
        })
        .or(refus_lecture);

    Ok(Analyse {
        classeur,
        en_tete: t.en_tete,
        format,
        lignes: lues,
        refus: refus_lecture,
        doutes,
        retenu: servi,
        ecarte,
        soldes,
    })
}
