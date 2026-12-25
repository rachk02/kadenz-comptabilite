//! Les états en PDF et Excel : mêmes références et même ordre que les modèles,
//! valeur absente laissée vide, accents et anomalies présents.

use std::collections::BTreeMap;

use calamine::{Data, Reader, Xlsx};
use chrono::NaiveDate;
use compta_domaine::{CodeExercice, Exercice, Monnaie, Montant, NumeroCompte};
use compta_editions::etats::{self, Signalement};
use compta_editions::texte::Polices;
use compta_editions::{Corps, Dossier, Edition, Livre, Valeur, excel, pdf};
use compta_etats::{Exercices, Saisies, Soldes, Tables};

fn jour(mois: u32, jour: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, mois, jour).unwrap()
}

fn soldes() -> Soldes {
    [("101", -5_000_000), ("521", 5_900_000), ("701", -900_000)]
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(m)))
        .into()
}

fn references(livre: &Livre) -> Vec<String> {
    livre
        .rangees
        .iter()
        .filter_map(|r| match &r.corps {
            Corps::Detail(c) => match &c[0] {
                Valeur::Texte(t) if !t.is_empty() => Some(t.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn les_etats_suivent_les_modeles_en_pdf_et_excel() {
    let exercice = Exercice::nouveau(
        CodeExercice::nouveau("2027").unwrap(),
        jour(1, 1),
        jour(12, 31),
    )
    .unwrap();
    let monnaie = Monnaie::nouvelle("XOF", "F CFA").unwrap();
    let intitules = BTreeMap::new();
    let edition = Edition {
        numero: 7,
        date: jour(12, 31),
        dossier: Dossier {
            raison_sociale: "Voltania Génie Électrique SARL".into(),
            ..Dossier::default()
        },
        exercice: &exercice,
        debut: jour(1, 1),
        fin: jour(12, 31),
        monnaie: &monnaie,
        intitules: &intitules,
    };
    let tables = Tables::officielles().unwrap();
    let (soldes, saisies) = (soldes(), Saisies::new());
    let bilan = tables.bilan(&soldes, None).unwrap();
    let resultat = tables.compte_de_resultat(&soldes, None).unwrap();
    let flux = tables
        .flux(
            Exercices {
                soldes: &soldes,
                precedents: None,
                saisies: &saisies,
            },
            None,
        )
        .unwrap();
    let signale = [Signalement {
        texte: "Anomalie, compte 2394 : œuvre n° 1".into(),
        montant: Some(Montant::new(12)),
        precedent: None,
    }];

    let livres = [
        etats::bilan(exercice.debut(), &bilan, &signale),
        etats::resultat(exercice.debut(), &resultat, &signale),
        etats::flux(exercice.debut(), &flux, &signale),
    ];
    let attendues: [Vec<&str>; 3] = [
        bilan
            .actif
            .postes
            .iter()
            .chain(&bilan.passif.postes)
            .map(|p| p.modele.reference.as_str())
            .collect(),
        resultat
            .postes
            .iter()
            .map(|p| p.modele.reference.as_str())
            .collect(),
        flux.lignes
            .iter()
            .map(|l| l.modele.reference.as_str())
            .filter(|r| !r.is_empty())
            .collect(),
    ];
    for (livre, attendu) in livres.iter().zip(&attendues) {
        assert_eq!(&references(livre), attendu, "{}", livre.titre);
        assert!(
            !pdf::pdf(livre, &edition, &Polices::embarquees())
                .unwrap()
                .is_empty()
        );
        let octets = excel::xlsx(livre, &edition).unwrap();
        let mut classeur: Xlsx<_> = Xlsx::new(std::io::Cursor::new(octets)).unwrap();
        let feuille = classeur.worksheet_range_at(0).unwrap().unwrap();
        let textes: Vec<String> = feuille
            .rows()
            .flat_map(|r| r.iter())
            .filter_map(|c| match c {
                Data::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect();
        for r in attendu {
            assert!(textes.iter().any(|t| t == r), "{r} absent d'Excel");
        }
        assert!(textes.iter().any(|t| t.contains("œuvre n° 1")));
    }

    // Sans exercice précédent, la colonne N-1 est vide ; la ligne à saisir le dit.
    let cellules = |livre: &Livre, reference: &str| {
        livre
            .rangees
            .iter()
            .find_map(|r| match &r.corps {
                Corps::Detail(c) if c[0] == Valeur::Texte(reference.into()) => Some(c.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(cellules(&livres[1], "XI")[5], Valeur::Vide);
    assert_eq!(cellules(&livres[1], "XI")[4], Valeur::Montant(900_000));
    assert_eq!(
        cellules(&livres[2], "FF")[3],
        Valeur::Texte("À saisir".into())
    );
    assert_eq!(cellules(&livres[2], "ZC")[3], Valeur::Vide);

    let notes = etats::notes(
        exercice.debut(),
        [etats::NoteEditee {
            numero: "3A",
            titre: "IMMOBILISATION BRUTE",
            texte: "é\nè",
            tableaux: vec![etats::TableauEdite {
                colonnes: vec!["Rubriques".into(), "Montant brut à la clôture".into()],
                lignes: vec![("Matériel de transport".into(), vec![Valeur::Montant(900)])],
            }],
            ..etats::NoteEditee::default()
        }],
    );
    // Titre, noms des colonnes, une ligne, deux paragraphes.
    assert_eq!(notes.rangees.len(), 5);
    assert!(
        !pdf::pdf(&notes, &edition, &Polices::embarquees())
            .unwrap()
            .is_empty()
    );
}
