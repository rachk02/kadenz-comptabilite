//! Écritures fictives (Voltania Génie Électrique SARL), validées par le domaine.

#![allow(dead_code)]

use std::collections::BTreeMap;

use chrono::{Days, NaiveDate};
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, EcritureValidee, Exercice, Ligne, Monnaie, Montant,
    NumeroCompte, Registre, Sens,
};
use compta_editions::{Dossier, Edition};

pub fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

pub fn compte(n: &str) -> NumeroCompte {
    NumeroCompte::nouveau(n).unwrap()
}

pub struct Jeu {
    pub exercice: Exercice,
    pub monnaie: Monnaie,
    pub intitules: BTreeMap<NumeroCompte, String>,
    pub ecritures: Vec<EcritureValidee>,
    calendrier: Calendrier,
    registre: Registre,
}

impl Jeu {
    pub fn nouveau() -> Jeu {
        let exercice = Exercice::nouveau(
            CodeExercice::nouveau("2027").unwrap(),
            jour(2027, 1, 1),
            jour(2027, 12, 31),
        )
        .unwrap();
        let intitules = [
            (
                "411100",
                "Clients : Société d'Énergie du Faso, « Kôrô » n° 1",
            ),
            ("443100", "État, TVA facturée sur ventes"),
            ("521000", "Banques locales, œuvres et façades (€)"),
            ("701100", "Ventes de marchandises dans la Région"),
        ]
        .into_iter()
        .map(|(n, l)| (compte(n), l.to_owned()))
        .collect();
        Jeu {
            monnaie: Monnaie::nouvelle("XOF", "F CFA").unwrap(),
            intitules,
            ecritures: Vec::new(),
            calendrier: Calendrier::nouveau(vec![exercice.clone()]).unwrap(),
            registre: Registre::default(),
            exercice,
        }
    }

    pub fn ecrire(
        &mut self,
        journal: &str,
        date_valeur: NaiveDate,
        piece: &str,
        libelle: &str,
        lignes: &[(&str, Sens, i64)],
    ) {
        let controlee = Brouillard {
            journal: journal.into(),
            date_valeur: Some(date_valeur),
            reference_piece: piece.into(),
            libelle: libelle.into(),
            origine: "Saisie".into(),
            auteur: "Awa Ouédraogo".into(),
            lignes: lignes
                .iter()
                .map(|(c, s, m)| Ligne::new(compte(c), *s, Montant::new(*m)))
                .collect(),
        }
        .controler(&self.calendrier)
        .unwrap();
        let validee = self.registre.valider(controlee, &self.calendrier).unwrap();
        self.ecritures.push(validee);
    }

    pub fn vente(&mut self, date_valeur: NaiveDate, piece: &str, libelle: &str, ht: i64) {
        let tva = ht / 100 * 18;
        self.ecrire(
            "VE",
            date_valeur,
            piece,
            libelle,
            &[
                ("411100", Sens::Debit, ht + tva),
                ("701100", Sens::Credit, ht),
                ("443100", Sens::Credit, tva),
            ],
        );
    }

    /// Correction en négatif de l'écriture de rang donné, le même jour.
    pub fn corriger(&mut self, rang: usize) {
        let cible = &self.ecritures[rang];
        let controlee = cible
            .correction(
                &self.calendrier,
                cible.donnees().date_valeur,
                "COR-1",
                "Annulation de la pièce erronée",
                "Saisie",
                "Awa Ouédraogo",
            )
            .unwrap();
        let validee = self.registre.valider(controlee, &self.calendrier).unwrap();
        self.ecritures.push(validee);
    }

    /// `n` ventes réparties sur l'année.
    pub fn ventes(&mut self, n: u64) {
        for i in 0..n {
            let date = jour(2027, 1, 1)
                .checked_add_days(Days::new(i * 360 / n))
                .unwrap();
            self.vente(
                date,
                &format!("FA-2027-{i:05}"),
                &format!("Vente de câbles et équipements électriques n° {i}"),
                100_000 + 100 * i as i64,
            );
        }
    }

    pub fn edition(&self) -> Edition<'_> {
        Edition {
            numero: 3,
            date: jour(2028, 1, 15),
            dossier: Dossier {
                raison_sociale: "Voltania Génie Électrique SARL".into(),
                adresse: "Secteur 15, rue 15.21, Ouagadougou".into(),
                immatriculation: "BF-OUA-2027-B-0000".into(),
                numero_fiscal: "00000000X".into(),
            },
            exercice: &self.exercice,
            debut: jour(2027, 1, 1),
            fin: jour(2027, 12, 31),
            monnaie: &self.monnaie,
            intitules: &self.intitules,
        }
    }
}
