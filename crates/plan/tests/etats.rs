//! Cohérence des tables des états : références uniques, formules sur des postes connus, page source.

use std::collections::HashSet;

const ETATS: [(&str, &str); 4] = [
    (
        "bilan-actif",
        include_str!("../donnees/etats/bilan-actif.csv"),
    ),
    (
        "bilan-passif",
        include_str!("../donnees/etats/bilan-passif.csv"),
    ),
    ("resultat", include_str!("../donnees/etats/resultat.csv")),
    ("flux", include_str!("../donnees/etats/flux.csv")),
];

fn lignes(texte: &str) -> Vec<csv::StringRecord> {
    csv::ReaderBuilder::new()
        .delimiter(b';')
        .from_reader(texte.as_bytes())
        .records()
        .map(|l| l.unwrap())
        .collect()
}

#[test]
fn references_uniques_formules_connues_et_pages() {
    for (nom, texte) in ETATS {
        let lignes = lignes(texte);
        let mut refs = HashSet::new();
        for l in &lignes {
            if !l[1].is_empty() {
                assert!(refs.insert(l[1].to_string()), "{nom} : {} en double", &l[1]);
            }
            assert!(l[6].parse::<u16>().is_ok(), "{nom} : page de {}", &l[1]);
        }
        for l in &lignes {
            let formule = &l[5];
            for r in formule
                .split(['=', '+', '-'])
                .map(str::trim)
                .filter(|r| !r.is_empty())
            {
                assert!(refs.contains(r), "{nom} : {r} inconnu dans {formule}");
            }
        }
    }
}
