//! Relevé bancaire en CSV ou Excel. Aucun format de banque n'est relevé :
//! colonnes, séparateur, format de date et sens sont des paramètres (devinés
//! par `devine.rs`), et les soldes d'ouverture et de clôture sont donnés par
//! l'utilisateur.

use calamine::{Data, Reader};
use chrono::{Datelike, NaiveDate};
use compta_domaine::Montant;
use compta_domaine::message::MessageCompose;
use compta_domaine::rapprochement::{LigneReleve, Releve};

use crate::Refus;

/// Où lire le montant, par nom de colonne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColonnesMontant {
    /// Une colonne signée ; `inverse` si la banque note ses crédits en négatif.
    Signe { colonne: String, inverse: bool },
    /// Deux colonnes, au sens du relevé ; un montant négatif y est refusé.
    DebitCredit { debit: String, credit: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatReleve {
    pub separateur: u8,
    /// Format `chrono`, par exemple `%d/%m/%Y`.
    pub format_date: String,
    pub date: String,
    pub libelle: String,
    pub reference: Option<String>,
    pub montant: ColonnesMontant,
}

/// UTF-8, avec ou sans marque ; sinon Windows-1252.
pub(crate) fn decoder(octets: &[u8]) -> String {
    let corps = octets.strip_prefix(b"\xef\xbb\xbf").unwrap_or(octets);
    match std::str::from_utf8(corps) {
        Ok(t) => t.into(),
        Err(_) => {
            const HAUT: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–\u{2014}˜™š›œ\u{9d}žŸ";
            let haut: Vec<char> = HAUT.chars().collect();
            corps
                .iter()
                .map(|&b| match b {
                    0x80..=0x9f => haut[usize::from(b - 0x80)],
                    _ => char::from(b),
                })
                .collect()
        }
    }
}

/// Entier, espaces (insécables comprises) entre les milliers, décimales nulles
/// admises. Le point n'est pas un séparateur de milliers.
fn montant(texte: &str) -> Option<i64> {
    let t: String = texte.chars().filter(|c| !c.is_whitespace()).collect();
    let (negatif, t) = match t.strip_prefix(['-', '\u{2212}']) {
        Some(reste) => (true, reste),
        None => (false, t.strip_prefix('+').unwrap_or(&t)),
    };
    let (entier, decimales) = t.split_once([',', '.']).unwrap_or((t, ""));
    // Trois chiffres après le point seraient des milliers : refusés.
    if entier.is_empty()
        || !entier.bytes().all(|b| b.is_ascii_digit())
        || decimales.len() > 2
        || !decimales.bytes().all(|b| b == b'0')
    {
        return None;
    }
    let v: i64 = entier.parse().ok()?;
    Some(if negatif { -v } else { v })
}

/// Ligne d'un champ entre guillemets jamais refermé, ou refermé au milieu d'un
/// champ : le lecteur CSV avalerait les lignes suivantes sans rien dire.
fn guillemet_fautif(texte: &str, separateur: u8) -> Option<u64> {
    let fin_de_champ = |c: char| c == char::from(separateur) || c == '\r' || c == '\n';
    let (mut ligne, mut ouvert_a, mut debut_de_champ) = (1, None, true);
    let mut caracteres = texte.chars().peekable();
    while let Some(c) = caracteres.next() {
        if c == '\n' {
            ligne += 1;
        }
        if let Some(debut) = ouvert_a {
            if c == '"' && caracteres.next_if_eq(&'"').is_none() {
                if caracteres.peek().is_some_and(|&s| !fin_de_champ(s)) {
                    return Some(debut);
                }
                ouvert_a = None;
            }
        } else if c == '"' && debut_de_champ {
            ouvert_a = Some(ligne);
        }
        debut_de_champ = ouvert_a.is_none() && fin_de_champ(c);
    }
    ouvert_a
}

/// L'en-tête et les lignes non vides, numérotées comme dans le fichier.
pub(crate) struct Table {
    pub en_tete: Vec<String>,
    pub lignes: Vec<(u64, Vec<String>)>,
}

/// Classeur Excel (xlsx, ou xls ancien) reconnu à ses premiers octets.
pub(crate) fn est_classeur(octets: &[u8]) -> bool {
    octets.starts_with(b"PK\x03\x04") || octets.starts_with(b"\xd0\xcf\x11\xe0")
}

fn illisible(ligne: u64) -> Refus {
    Refus::a_la_ligne(ligne, "Ligne illisible.", &[])
}

pub(crate) fn table_csv(octets: &[u8], separateur: u8) -> Result<Table, Refus> {
    let texte = decoder(octets);
    if let Some(ligne) = guillemet_fautif(&texte, separateur) {
        return Err(Refus::a_la_ligne(ligne, "Guillemet non refermé.", &[]));
    }
    let mut lecteur = csv::ReaderBuilder::new()
        .delimiter(separateur)
        .flexible(true)
        .from_reader(texte.as_bytes());
    let en_tete: Vec<String> = lecteur
        .headers()
        .map_err(|_| illisible(1))?
        .iter()
        .map(|c| c.trim().to_string())
        .collect();
    let mut lignes = Vec::new();
    // La position précède la fin de la ligne d'avant : on la saute avant de
    // compter, comme pour l'export Kadenz.
    let numero = |position: Option<&csv::Position>| {
        let debut = position.map_or(0, |p| p.byte() as usize);
        let octets = texte.as_bytes();
        let blancs = octets[debut..]
            .iter()
            .take_while(|&&b| b == b'\r' || b == b'\n')
            .count();
        octets[..debut + blancs]
            .iter()
            .filter(|&&b| b == b'\n')
            .count() as u64
            + 1
    };
    for enregistrement in lecteur.records() {
        let r = enregistrement.map_err(|e| illisible(numero(e.position())))?;
        let ligne = numero(r.position());
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        if r.iter().skip(en_tete.len()).any(|c| !c.trim().is_empty()) {
            return Err(Refus::a_la_ligne(
                ligne,
                "La ligne compte plus de champs que l'en-tête.",
                &[],
            ));
        }
        lignes.push((ligne, r.iter().map(|c| c.trim().to_string()).collect()));
    }
    Ok(Table { en_tete, lignes })
}

/// Une date d'Excel s'écrit AAAA-MM-JJ ; un nombre garde toutes ses décimales,
/// que `montant` refuse si elles ne sont pas nulles.
fn cellule(c: &Data) -> String {
    match c {
        Data::DateTime(d) => d
            .as_datetime()
            .map_or_else(|| c.to_string(), |d| d.date().to_string()),
        Data::DateTimeIso(t) => t.chars().take(10).collect(),
        Data::Float(n) => n.to_string(),
        Data::Error(_) => "erreur Excel".into(),
        _ => c.to_string().trim().to_string(),
    }
}

/// La première feuille du classeur ; sa première ligne remplie est l'en-tête.
pub(crate) fn table_classeur(octets: &[u8]) -> Result<Table, Refus> {
    let refus = || Refus {
        ligne: None,
        message: MessageCompose::new("Classeur Excel illisible.", &[]),
    };
    let mut classeur =
        calamine::open_workbook_auto_from_rs(std::io::Cursor::new(octets)).map_err(|_| refus())?;
    let feuille = classeur
        .worksheet_range_at(0)
        .ok_or_else(refus)?
        .map_err(|_| refus())?;
    let premiere = u64::from(feuille.start().map_or(0, |d| d.0));
    let mut lignes = feuille
        .rows()
        .enumerate()
        .map(|(i, r)| (premiere + i as u64 + 1, r.iter().map(cellule).collect()))
        .filter(|(_, r): &(u64, Vec<String>)| r.iter().any(|c| !c.is_empty()));
    let en_tete = lignes.next().map(|(_, r)| r).unwrap_or_default();
    Ok(Table {
        en_tete,
        lignes: lignes.collect(),
    })
}

/// La première faute refuse le fichier, avec sa ligne. Deux lignes identiques
/// sont admises.
pub(crate) fn lignes(table: &Table, format: &FormatReleve) -> Result<Vec<LigneReleve>, Refus> {
    let colonne = |nom: &str| {
        table
            .en_tete
            .iter()
            .position(|c| c == nom)
            .ok_or_else(|| Refus::a_la_ligne(1, "Colonne absente : « {} ».", &[&nom]))
    };
    let date = colonne(&format.date)?;
    let libelle = colonne(&format.libelle)?;
    let reference = format.reference.as_deref().map(colonne).transpose()?;
    let montants = match &format.montant {
        ColonnesMontant::Signe { colonne: c, .. } => (colonne(c)?, None),
        ColonnesMontant::DebitCredit { debit, credit } => (colonne(debit)?, Some(colonne(credit)?)),
    };
    let mut lignes = Vec::new();
    for (ligne, r) in &table.lignes {
        let ligne = *ligne;
        let champ = |i: usize| r.get(i).map_or("", String::as_str);
        let lue = champ(date);
        let Some(jour) = NaiveDate::parse_from_str(lue, &format.format_date)
            .ok()
            .filter(|d| d.year() >= 1900)
        else {
            return Err(Refus::a_la_ligne(ligne, "Date refusée : « {} ».", &[&lue]));
        };
        let lire = |i: usize| {
            montant(champ(i)).ok_or_else(|| {
                Refus::a_la_ligne(
                    ligne,
                    "Montant refusé : « {} » (un nombre entier est attendu).",
                    &[&champ(i)],
                )
            })
        };
        let valeur = match (&format.montant, montants) {
            (ColonnesMontant::Signe { inverse, .. }, (c, _)) => {
                let v = lire(c)?;
                if *inverse { -v } else { v }
            }
            // Un signe moins peut rappeler le sens comme l'inverser (contre-passation) :
            // il ne se devine pas.
            (_, (d, Some(c))) => match (champ(d).is_empty(), champ(c).is_empty()) {
                (false, true) => -positif(lire(d)?, champ(d), ligne)?,
                (true, false) => positif(lire(c)?, champ(c), ligne)?,
                (false, false) => {
                    let debit = positif(lire(d)?, champ(d), ligne)?;
                    let credit = positif(lire(c)?, champ(c), ligne)?;
                    if debit != 0 && credit != 0 {
                        return Err(Refus::a_la_ligne(
                            ligne,
                            "Débit et crédit remplis sur la même ligne.",
                            &[],
                        ));
                    }
                    credit - debit
                }
                (true, true) => {
                    return Err(Refus::a_la_ligne(ligne, "Montant absent.", &[]));
                }
            },
            (_, (_, None)) => return Err(illisible(ligne)),
        };
        lignes.push(LigneReleve {
            date: jour,
            libelle: champ(libelle).into(),
            reference: reference.map_or_else(String::new, |i| champ(i).into()),
            montant: Montant::new(valeur),
        });
    }
    if lignes.is_empty() {
        return Err(Refus::a_la_ligne(
            1,
            "Le relevé ne contient aucune ligne.",
            &[],
        ));
    }
    Ok(lignes)
}

fn positif(valeur: i64, lue: &str, ligne: u64) -> Result<i64, Refus> {
    if valeur < 0 {
        return Err(Refus::a_la_ligne(
            ligne,
            "Montant négatif dans une colonne débit ou crédit : « {} ». Le sens ne se devine pas.",
            &[&lue],
        ));
    }
    Ok(valeur)
}

/// Le relevé n'est admis que si ouverture et mouvements donnent la clôture.
pub(crate) fn equilibrer(
    lignes: Vec<LigneReleve>,
    ouverture: Montant,
    cloture: Montant,
) -> Result<Releve, Refus> {
    let releve = Releve {
        ouverture,
        cloture,
        lignes,
    };
    if releve.ecart() != Ok(Montant::ZERO) {
        return Err(Refus {
            ligne: None,
            message: MessageCompose::new(
                "Le solde d'ouverture et les mouvements ne donnent pas le solde de clôture.",
                &[],
            ),
        });
    }
    Ok(releve)
}

/// Lit le relevé entier avec un format donné.
pub fn lire_releve(
    octets: &[u8],
    format: &FormatReleve,
    ouverture: Montant,
    cloture: Montant,
) -> Result<Releve, Refus> {
    let table = if est_classeur(octets) {
        table_classeur(octets)?
    } else {
        table_csv(octets, format.separateur)?
    };
    equilibrer(lignes(&table, format)?, ouverture, cloture)
}
