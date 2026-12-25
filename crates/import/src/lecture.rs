//! Lecture stricte du CSV : UTF-8 avec BOM, point-virgule, fin de ligne CRLF,
//! en-tête exact, dates JJ/MM/AAAA, montants entiers, chaque pièce équilibrée.
//! Une coupure entre deux pièces entières ne se voit pas : le format n'a pas de
//! ligne de total.

use std::collections::HashMap;

use chrono::NaiveDate;
use compta_domaine::Montant;

use crate::Refus;

const EN_TETE: [&str; 8] = [
    "Journal",
    "Date",
    "Pièce",
    "Compte",
    "Compte tiers",
    "Libellé",
    "Débit",
    "Crédit",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneCsv {
    /// Numéro de ligne dans le fichier, l'en-tête étant la première.
    pub ligne: u64,
    pub compte: String,
    pub compte_tiers: String,
    pub debit: Montant,
    pub credit: Montant,
}

/// Les lignes d'un même jour, numéro de pièce et libellé ; le journal est celui
/// de la première. Deux règlements identiques le même jour n'en font qu'une.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceCsv {
    pub journal: String,
    pub date: NaiveDate,
    pub piece: String,
    pub libelle: String,
    pub lignes: Vec<LigneCsv>,
}

/// Ce qui désigne une pièce telle qu'elle a été montrée : date, numéro, libellé
/// et toutes ses lignes (compte, tiers, débit, crédit), répétitions comprises.
pub type ClePiece = (NaiveDate, String, String, Vec<(String, String, i64, i64)>);

impl PieceCsv {
    pub fn cle(&self) -> ClePiece {
        let mut lignes: Vec<_> = self
            .lignes
            .iter()
            .map(|l| {
                (
                    l.compte.clone(),
                    l.compte_tiers.clone(),
                    l.debit.unites(),
                    l.credit.unites(),
                )
            })
            .collect();
        lignes.sort();
        (self.date, self.piece.clone(), self.libelle.clone(), lignes)
    }
}

fn date(texte: &str) -> Option<NaiveDate> {
    let d = NaiveDate::parse_from_str(texte, "%d/%m/%Y").ok()?;
    (d.format("%d/%m/%Y").to_string() == texte).then_some(d)
}

fn montant(texte: &str) -> Option<Montant> {
    if texte.is_empty() || !texte.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    texte.parse().ok().map(Montant::new)
}

fn numero_de_ligne(octets: &[u8]) -> u64 {
    octets.iter().filter(|&&b| b == b'\n').count() as u64 + 1
}

/// Retours à la ligne et tabulations deviennent une espace, le trait d'union
/// conditionnel disparaît : un nom de client de Kadenz peut en porter.
fn nettoyer(libelle: &str) -> String {
    libelle
        .replace("\r\n", " ")
        .replace(['\r', '\n', '\t'], " ")
        .replace('\u{ad}', "")
}

/// Lit le fichier entier ; la première faute le refuse, avec sa ligne.
pub fn lire(octets: &[u8]) -> Result<Vec<PieceCsv>, Refus> {
    let Some(corps) = octets.strip_prefix("\u{feff}".as_bytes()) else {
        return Err(Refus::a_la_ligne(
            1,
            "Le fichier ne commence pas par la marque UTF-8 d'un export Kadenz.",
            &[],
        ));
    };
    if let Err(e) = std::str::from_utf8(corps) {
        return Err(Refus::a_la_ligne(
            numero_de_ligne(&corps[..e.valid_up_to()]),
            "Le texte n'est pas en UTF-8.",
            &[],
        ));
    }
    if !corps.ends_with(b"\r\n") {
        return Err(Refus::a_la_ligne(
            numero_de_ligne(corps),
            "Le fichier est coupé : la dernière ligne n'est pas terminée.",
            &[],
        ));
    }

    let mut lecteur = csv::ReaderBuilder::new()
        .delimiter(b';')
        .has_headers(false)
        .flexible(true)
        .from_reader(corps);
    let mut pieces: Vec<PieceCsv> = Vec::new();
    let mut rangs: HashMap<(NaiveDate, String, String), usize> = HashMap::new();
    let mut en_tete_lue = false;
    let mut enregistrement = csv::StringRecord::new();
    // Fins de ligne déjà comptées : le numéro avance sans relire le début.
    let (mut compte, mut numero) = (0, 1u64);
    loop {
        let debut = lecteur.position().byte() as usize;
        match lecteur.read_record(&mut enregistrement) {
            Ok(false) => break,
            Ok(true) => {}
            Err(_) => {
                return Err(Refus::a_la_ligne(
                    numero_de_ligne(&corps[..debut]),
                    "Ligne illisible.",
                    &[],
                ));
            }
        }
        // La position précède la fin de la ligne d'avant : on la saute.
        let blancs = corps[debut..]
            .iter()
            .take_while(|&&b| b == b'\r' || b == b'\n')
            .count();
        let jusque = debut + blancs;
        numero += corps[compte..jusque]
            .iter()
            .filter(|&&b| b == b'\n')
            .count() as u64;
        compte = jusque;
        let ligne = numero;
        let champs: Vec<&str> = enregistrement.iter().collect();
        if !en_tete_lue {
            if champs != EN_TETE {
                return Err(Refus::a_la_ligne(
                    ligne,
                    "L'en-tête n'est pas celui d'un export Kadenz.",
                    &[],
                ));
            }
            en_tete_lue = true;
            continue;
        }
        let [
            journal,
            jour,
            piece,
            compte,
            compte_tiers,
            libelle,
            debit,
            credit,
        ] = champs[..]
        else {
            return Err(Refus::a_la_ligne(
                ligne,
                "La ligne compte {} champs au lieu de 8.",
                &[&champs.len()],
            ));
        };
        let libelle = nettoyer(libelle);
        let libelle = libelle.as_str();
        for (valeur, nom) in [
            (journal, EN_TETE[0]),
            (piece, EN_TETE[2]),
            (compte, EN_TETE[3]),
            (libelle, EN_TETE[5]),
        ] {
            if valeur.trim().is_empty() {
                return Err(Refus::a_la_ligne(ligne, "Champ vide : {}.", &[&nom]));
            }
        }
        let Some(jour) = date(jour) else {
            return Err(Refus::a_la_ligne(
                ligne,
                "Date refusée : « {} » (JJ/MM/AAAA attendu).",
                &[&jour],
            ));
        };
        let (Some(debit), Some(credit)) = (montant(debit), montant(credit)) else {
            return Err(Refus::a_la_ligne(
                ligne,
                "Montant refusé : un nombre entier sans séparateur est attendu.",
                &[],
            ));
        };
        if (debit == Montant::ZERO) == (credit == Montant::ZERO) {
            return Err(Refus::a_la_ligne(
                ligne,
                "Un seul des deux montants, débit ou crédit, doit être différent de zéro.",
                &[],
            ));
        }
        let cle = (jour, piece.into(), libelle.into());
        let rang = *rangs.entry(cle).or_insert_with(|| {
            pieces.push(PieceCsv {
                journal: journal.into(),
                date: jour,
                piece: piece.into(),
                libelle: libelle.into(),
                lignes: Vec::new(),
            });
            pieces.len() - 1
        });
        pieces[rang].lignes.push(LigneCsv {
            ligne,
            compte: compte.into(),
            compte_tiers: compte_tiers.into(),
            debit,
            credit,
        });
    }
    if pieces.is_empty() {
        return Err(Refus::a_la_ligne(
            1,
            "Le fichier ne contient aucune écriture.",
            &[],
        ));
    }
    for p in &pieces {
        let ligne = p.lignes[0].ligne;
        let depassement = |_| Refus::a_la_ligne(ligne, "Montants trop grands.", &[]);
        let debit = Montant::somme(p.lignes.iter().map(|l| l.debit)).map_err(depassement)?;
        let credit = Montant::somme(p.lignes.iter().map(|l| l.credit)).map_err(depassement)?;
        if debit != credit {
            return Err(Refus::a_la_ligne(
                ligne,
                "Pièce {} déséquilibrée : débit {}, crédit {}.",
                &[&p.piece, &debit.unites(), &credit.unites()],
            ));
        }
    }
    Ok(pieces)
}
