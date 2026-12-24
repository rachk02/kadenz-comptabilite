//! Relevé bancaire en CSV. Aucun format de banque n'est relevé : colonnes,
//! séparateur, format de date et sens sont des paramètres, et les soldes
//! d'ouverture et de clôture sont donnés par l'utilisateur. Excel plus tard.

use chrono::{Datelike, NaiveDate};
use compta_domaine::Montant;
use compta_domaine::rapprochement::{LigneReleve, Releve};

use crate::Refus;

/// Où lire le montant, par nom de colonne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColonnesMontant {
    /// Une colonne signée ; `inverse` si la banque note ses crédits en négatif.
    Signe { colonne: String, inverse: bool },
    /// Deux colonnes, au sens du relevé ; le signe écrit est ignoré.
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
fn decoder(octets: &[u8]) -> String {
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

/// Lit le relevé entier ; la première faute le refuse, avec sa ligne. Deux
/// lignes identiques sont admises.
pub fn lire_releve(
    octets: &[u8],
    format: &FormatReleve,
    ouverture: Montant,
    cloture: Montant,
) -> Result<Releve, Refus> {
    let texte = decoder(octets);
    if let Some(ligne) = guillemet_fautif(&texte, format.separateur) {
        return Err(Refus::a_la_ligne(ligne, "Guillemet non refermé.", &[]));
    }
    let mut lecteur = csv::ReaderBuilder::new()
        .delimiter(format.separateur)
        .flexible(true)
        .from_reader(texte.as_bytes());
    let illisible = |ligne| Refus::a_la_ligne(ligne, "Ligne illisible.", &[]);
    let en_tete = lecteur.headers().map_err(|_| illisible(1))?.clone();
    let colonne = |nom: &str| {
        en_tete
            .iter()
            .position(|c| c.trim() == nom)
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
        let champ = |i: usize| r.get(i).unwrap_or("").trim();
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
            (_, (d, Some(c))) => match (champ(d).is_empty(), champ(c).is_empty()) {
                (false, true) => -lire(d)?.abs(),
                (true, false) => lire(c)?.abs(),
                (false, false) => {
                    let (debit, credit) = (lire(d)?.abs(), lire(c)?.abs());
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
    let releve = Releve {
        ouverture,
        cloture,
        lignes,
    };
    if releve.lignes.is_empty() {
        return Err(Refus::a_la_ligne(
            1,
            "Le relevé ne contient aucune ligne.",
            &[],
        ));
    }
    if releve.ecart() != Ok(Montant::ZERO) {
        return Err(Refus {
            ligne: None,
            message: compta_domaine::message::MessageCompose::new(
                "Le solde d'ouverture et les mouvements ne donnent pas le solde de clôture.",
                &[],
            ),
        });
    }
    Ok(releve)
}
