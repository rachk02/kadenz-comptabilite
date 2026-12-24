//! CSV d'un livre, au format du journal de Kadenz (spécification de l'export,
//! 4.8) : UTF-8 avec BOM, point-virgule, fin de ligne CRLF, dates JJ/MM/AAAA,
//! montants entiers sans séparateur. S'y ajoutent les mentions de tête, les
//! totaux et la mention comptable, propres à un livre numéroté.

use csv::{Terminator, WriterBuilder};

use crate::excel::titre_de_colonne;
use crate::{Corps, Edition, Erreur, Livre, MENTION_COMPTABLE, Valeur, date, empreinte, mentions};

/// Un texte saisi ne doit pas devenir une formule à l'ouverture dans un tableur.
fn champ(v: &Valeur) -> String {
    match v {
        Valeur::Vide => String::new(),
        Valeur::Texte(t) if t.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) => {
            format!("'{t}")
        }
        Valeur::Texte(t) => t.clone(),
        Valeur::Date(d) => date(*d),
        Valeur::Montant(m) => m.to_string(),
    }
}

pub fn csv(livre: &Livre, edition: &Edition) -> Result<Vec<u8>, Erreur> {
    let erreur = |e: csv::Error| Erreur::Fichier(e.to_string());
    let mut w = WriterBuilder::new()
        .delimiter(b';')
        .terminator(Terminator::CRLF)
        .flexible(true)
        .from_writer("\u{feff}".as_bytes().to_vec());
    w.write_record(["Livre", &champ(&Valeur::Texte(livre.titre.clone()))])
        .map_err(erreur)?;
    for (libelle, valeur) in mentions(livre, edition) {
        w.write_record([libelle, &champ(&valeur)]).map_err(erreur)?;
    }
    let empreinte = empreinte(livre, edition).to_string();
    w.write_record(["Empreinte de l'édition", &empreinte])
        .map_err(erreur)?;
    w.write_record(
        livre
            .colonnes
            .iter()
            .map(|c| titre_de_colonne(c.titre, c.genre)),
    )
    .map_err(erreur)?;
    for r in &livre.rangees {
        let ligne = match &r.corps {
            Corps::Titre(_) => continue,
            Corps::Detail(cellules) => cellules.iter().map(champ).collect(),
            Corps::Total(total) => {
                let mut ligne = vec![String::new(); livre.colonnes.len()];
                ligne[0] = total.libelle.clone();
                for (i, m) in &total.montants {
                    ligne[*i] = m.to_string();
                }
                ligne
            }
        };
        w.write_record(&ligne).map_err(erreur)?;
    }
    w.write_record([MENTION_COMPTABLE]).map_err(erreur)?;
    w.into_inner().map_err(|e| Erreur::Fichier(e.to_string()))
}
