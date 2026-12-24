//! Classeur xlsx d'un livre, sur le modèle de Kadenz (`crates/export`) :
//! montants et dates en vraies valeurs, une ligne par ligne d'écriture.

use rust_xlsxwriter::{
    DocProperties, Format, FormatAlign, FormatBorder, Workbook, Worksheet, XlsxError,
};

use crate::{Corps, Edition, Erreur, Genre, Livre, MENTION_COMPTABLE, Valeur, empreinte, mentions};

/// Au-delà, Excel n'est plus exact : le montant est écrit en texte.
/// Plus long texte d'une cellule Excel.
const MAX_CELLULE: usize = 32_767;
const EXACT: u128 = 999_999_999_999_999;
const MAX_TEXTE: usize = 60;

/// Un texte trop long pour une cellule est tronqué et le dit.
fn borner(t: &str) -> std::borrow::Cow<'_, str> {
    if t.encode_utf16().count() <= MAX_CELLULE {
        return t.into();
    }
    let avis = " [texte tronqué : entier dans le PDF et le CSV]";
    let mut reste = MAX_CELLULE - avis.encode_utf16().count();
    let debut: String = t
        .chars()
        .take_while(|c| {
            let tient = c.len_utf16() <= reste;
            reste = reste.saturating_sub(c.len_utf16());
            tient
        })
        .collect();
    (debut + avis).into()
}

struct Formats {
    titre: Format,
    gras: Format,
    entete: Format,
    texte: Format,
    texte_gras: Format,
    montant: Format,
    montant_gras: Format,
    date: Format,
}

impl Formats {
    fn new() -> Self {
        let montant = Format::new()
            .set_num_format("#,##0")
            .set_align(FormatAlign::Top);
        Formats {
            titre: Format::new().set_bold().set_font_size(14),
            gras: Format::new().set_bold(),
            entete: Format::new()
                .set_bold()
                .set_text_wrap()
                .set_align(FormatAlign::VerticalCenter)
                .set_border_bottom(FormatBorder::Thin),
            texte: Format::new().set_text_wrap().set_align(FormatAlign::Top),
            texte_gras: Format::new().set_bold(),
            montant_gras: montant.clone().set_bold(),
            montant,
            date: Format::new()
                .set_num_format("dd/mm/yyyy")
                .set_align(FormatAlign::Left)
                .set_align(FormatAlign::Top),
        }
    }
}

fn ecrire(
    f: &mut Worksheet,
    ligne: u32,
    col: u16,
    v: &Valeur,
    texte: &Format,
    montant: &Format,
    date: &Format,
) -> Result<(), XlsxError> {
    match v {
        Valeur::Vide => {}
        Valeur::Texte(t) => {
            f.write_string_with_format(ligne, col, borner(t), texte)?;
        }
        // Excel ne connaît que les nombres à virgule : la conversion est exacte
        // jusqu'à quinze chiffres.
        Valeur::Montant(m) if m.unsigned_abs() <= EXACT => {
            f.write_number_with_format(ligne, col, *m as f64, montant)?;
        }
        Valeur::Montant(m) => {
            f.write_string_with_format(ligne, col, m.to_string(), texte)?;
        }
        Valeur::Date(d) => {
            f.write_date_with_format(ligne, col, d, date)?;
        }
    }
    Ok(())
}

pub(crate) fn titre_de_colonne(titre: &str, genre: Genre) -> String {
    if genre == Genre::Solde {
        format!("{titre} (débiteur +, créditeur -)")
    } else {
        titre.to_owned()
    }
}

fn longueur(v: &Valeur) -> usize {
    match v {
        Valeur::Vide => 0,
        Valeur::Texte(t) => t.chars().count().min(MAX_TEXTE),
        Valeur::Date(_) => 10,
        // Chiffres, séparateurs de milliers et signe.
        Valeur::Montant(m) => {
            let chiffres = m.unsigned_abs().to_string().len();
            chiffres + (chiffres - 1) / 3 + 1
        }
    }
}

fn remplir(f: &mut Worksheet, livre: &Livre, edition: &Edition) -> Result<(), XlsxError> {
    let formats = Formats::new();
    let nom: String = livre
        .titre
        .chars()
        .filter(|c| !"[]:*?/\\'".contains(*c))
        .take(31)
        .collect();
    if !nom.trim().is_empty() {
        f.set_name(nom.trim())?;
    }
    let mut largeurs: Vec<usize> = livre
        .colonnes
        .iter()
        .map(|c| {
            c.titre
                .split(' ')
                .map(|mot| mot.chars().count())
                .max()
                .unwrap_or(0)
                .max(10)
        })
        .collect();
    let mut ligne = 0;
    f.write_string_with_format(ligne, 0, &livre.titre, &formats.titre)?;
    let mut tete = mentions(livre, edition);
    tete.push((
        "Empreinte de l'édition",
        Valeur::Texte(empreinte(livre, edition).to_string()),
    ));
    for (libelle, valeur) in &tete {
        ligne += 1;
        f.write_string_with_format(ligne, 0, *libelle, &formats.gras)?;
        largeurs[0] = largeurs[0].max(libelle.chars().count() + 2);
        // Sans retour à la ligne : le texte déborde sur les cellules vides.
        let simple = Format::new();
        ecrire(
            f,
            ligne,
            1,
            valeur,
            &simple,
            &formats.montant,
            &formats.date,
        )?;
    }
    ligne += 2;
    let entete = ligne;
    for (i, c) in livre.colonnes.iter().enumerate() {
        let titre = titre_de_colonne(c.titre, c.genre);
        f.write_string_with_format(ligne, i as u16, titre, &formats.entete)?;
    }
    for r in &livre.rangees {
        match &r.corps {
            Corps::Titre(_) => continue,
            Corps::Detail(cellules) => {
                ligne += 1;
                for (i, v) in cellules.iter().enumerate() {
                    largeurs[i] = largeurs[i].max(longueur(v));
                    ecrire(
                        f,
                        ligne,
                        i as u16,
                        v,
                        &formats.texte,
                        &formats.montant,
                        &formats.date,
                    )?;
                }
            }
            Corps::Total(total) => {
                ligne += 1;
                // Le libellé, non coupé, déborde sur les cellules vides.
                f.write_string_with_format(ligne, 0, &total.libelle, &formats.texte_gras)?;
                for (i, m) in &total.montants {
                    let v = Valeur::Montant(*m);
                    largeurs[*i] = largeurs[*i].max(longueur(&v));
                    ecrire(
                        f,
                        ligne,
                        *i as u16,
                        &v,
                        &formats.texte_gras,
                        &formats.montant_gras,
                        &formats.date,
                    )?;
                }
            }
        }
    }
    f.write_string(ligne + 2, 0, MENTION_COMPTABLE)?;
    for (i, l) in largeurs.iter().enumerate() {
        f.set_column_width(i as u16, *l as f64 + 2.0)?;
    }
    f.set_freeze_panes(entete + 1, 0)?;
    f.set_repeat_rows(entete, entete)?;
    f.set_landscape();
    f.set_paper_size(9);
    f.set_print_fit_to_pages(1, 0);
    Ok(())
}

/// Octets du classeur ; sa date de création est la date d'édition, pour que la
/// même demande redonne les mêmes octets.
pub fn xlsx(livre: &Livre, edition: &Edition) -> Result<Vec<u8>, Erreur> {
    let erreur = |e: XlsxError| Erreur::Fichier(e.to_string());
    let mut classeur = Workbook::new();
    classeur.set_properties(&DocProperties::new().set_creation_datetime(&edition.date));
    remplir(classeur.add_worksheet(), livre, edition).map_err(erreur)?;
    classeur.save_to_buffer().map_err(erreur)
}
