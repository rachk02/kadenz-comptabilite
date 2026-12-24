//! Validation : numéro continu par journal et exercice, et chaîne d'empreintes
//! SHA-256 unique pour le dossier.
//!
//! Forme canonique, version 1, dans cet ordre : le texte `compta-ecriture-1`,
//! rang, exercice, journal, numéro, date de valeur, date d'enregistrement,
//! référence de pièce, libellé, origine, auteur, nombre de lignes ; puis pour
//! chaque ligne : compte, sens (1 débit, 2 crédit), montant, correction (0 si
//! aucune ; sinon 1, puis exercice, journal et numéro corrigés).
//!
//! Un texte est précédé de sa longueur en octets ; un nombre tient sur 8 octets
//! gros boutistes (le montant et l'année sont signés) ; une date est faite de
//! trois nombres (année, mois, jour). L'empreinte est le SHA-256 de l'empreinte
//! précédente (32 octets nuls au début) suivie de cette forme. La changer rompt
//! les chaînes déjà écrites.

use std::collections::BTreeMap;
use std::fmt;

use chrono::{Datelike, NaiveDate};
use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};

use crate::compte::Sens;
use crate::ecriture::{
    CodeExercice, CodeJournal, DonneesEcriture, EcritureControlee, EcritureValidee, Ligne,
    RefEcriture,
};
use crate::erreur::Erreur;
use crate::exercice::Calendrier;

const ETIQUETTE: &str = "compta-ecriture-1";

/// Empreinte SHA-256, écrite en hexadécimal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Empreinte(pub [u8; 32]);

impl Empreinte {
    pub fn depuis_hexa(texte: &str) -> Option<Self> {
        if texte.len() != 64 || !texte.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut octets = [0; 32];
        for (i, octet) in octets.iter_mut().enumerate() {
            *octet = u8::from_str_radix(&texte[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Empreinte(octets))
    }
}

impl fmt::Display for Empreinte {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|o| write!(f, "{o:02x}"))
    }
}

impl Serialize for Empreinte {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[derive(Default)]
struct Canonique(Vec<u8>);

impl Canonique {
    fn nombre(&mut self, n: u64) {
        self.0.extend(n.to_be_bytes());
    }

    fn entier(&mut self, n: i64) {
        self.0.extend(n.to_be_bytes());
    }

    fn texte(&mut self, t: &str) {
        self.nombre(t.len() as u64);
        self.0.extend(t.as_bytes());
    }

    fn date(&mut self, d: NaiveDate) {
        self.entier(d.year().into());
        self.nombre(d.month().into());
        self.nombre(d.day().into());
    }
}

fn empreinte(precedente: Empreinte, d: &DonneesEcriture, numero: u64, rang: u64) -> Empreinte {
    let mut c = Canonique::default();
    c.texte(ETIQUETTE);
    c.nombre(rang);
    c.texte(d.exercice.as_str());
    c.texte(d.journal.as_str());
    c.nombre(numero);
    c.date(d.date_valeur);
    c.date(d.date_enregistrement);
    c.texte(&d.reference_piece);
    c.texte(&d.libelle);
    c.texte(&d.origine);
    c.texte(&d.auteur);
    c.nombre(d.lignes.len() as u64);
    for l in &d.lignes {
        c.texte(l.compte.as_str());
        c.nombre(match l.sens {
            Sens::Debit => 1,
            Sens::Credit => 2,
        });
        c.entier(l.montant.unites());
        match &l.corrige {
            None => c.nombre(0),
            Some(r) => {
                c.nombre(1);
                c.texte(r.exercice.as_str());
                c.texte(r.journal.as_str());
                c.nombre(r.numero);
            }
        }
    }
    let mut sha = Sha256::new();
    sha.update(precedente.0);
    sha.update(&c.0);
    Empreinte(sha.finalize().into())
}

/// Dernier maillon : à conserver à part pour voir une fin de chaîne coupée.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TeteChaine {
    pub rang: u64,
    pub empreinte: Empreinte,
}

/// Ce qu'il faut garder d'une écriture pour juger sa correction.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Trace {
    date_valeur: NaiveDate,
    date_enregistrement: NaiveDate,
    lignes: Vec<Ligne>,
    /// Faux pour une correction et pour une écriture déjà corrigée.
    corrigeable: bool,
}

/// La chaîne vue par la validation : tête, derniers numéros et écritures.
///
/// Il se relit des écritures conservées ([`Registre::reprendre`]). Si la
/// transaction qui conserve une écriture échoue après [`Registre::valider`], le
/// stockage reprend le registre : celui en mémoire a déjà avancé.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registre {
    tete: TeteChaine,
    numeros: BTreeMap<(CodeExercice, CodeJournal), u64>,
    traces: BTreeMap<RefEcriture, Trace>,
}

impl Registre {
    /// Relit toute la chaîne, dans l'ordre des rangs, et s'arrête à la première
    /// rupture : rang, numéro en double ou à trou, empreinte, correction.
    /// Sans `attendue`, des écritures retirées à la fin ne se voient pas.
    pub fn reprendre<'a>(
        ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
        attendue: Option<TeteChaine>,
    ) -> Result<Self, Rupture> {
        let mut registre = Registre::default();
        for e in ecritures {
            let d = e.donnees();
            let rang = registre.tete.rang + 1;
            let rupture = |motif| Rupture { rang, motif };
            if e.rang() != rang {
                return Err(rupture(MotifRupture::Rang));
            }
            let numero = registre.dernier_numero(&d.exercice, &d.journal) + 1;
            if e.numero() != numero {
                return Err(rupture(MotifRupture::Numero));
            }
            if empreinte(registre.tete.empreinte, d, numero, rang) != e.empreinte() {
                return Err(rupture(MotifRupture::Empreinte));
            }
            if !registre.correction_admise(d) {
                return Err(rupture(MotifRupture::Correction));
            }
            registre.inscrire(d, numero, rang, e.empreinte());
        }
        match attendue {
            Some(tete) if tete != registre.tete => Err(Rupture {
                rang: registre.tete.rang + 1,
                motif: MotifRupture::Fin,
            }),
            _ => Ok(registre),
        }
    }

    pub fn tete(&self) -> TeteChaine {
        self.tete
    }

    pub fn dernier_numero(&self, exercice: &CodeExercice, journal: &CodeJournal) -> u64 {
        let cle = (exercice.clone(), journal.clone());
        self.numeros.get(&cle).copied().unwrap_or(0)
    }

    /// Vrai pour une écriture ordinaire. Une correction cite une écriture
    /// antérieure de la chaîne, encore corrigeable, datée au plus tard comme
    /// elle, et en oppose exactement les lignes.
    fn correction_admise(&self, d: &DonneesEcriture) -> bool {
        let Some(cible) = d.lignes.first().and_then(|l| l.corrige.as_ref()) else {
            return true;
        };
        self.traces.get(cible).is_some_and(|t| {
            t.corrigeable
                && d.date_valeur >= t.date_valeur
                && d.date_enregistrement >= t.date_enregistrement
                && d.lignes.len() == t.lignes.len()
                && d.lignes.iter().zip(&t.lignes).all(|(n, o)| {
                    n.compte == o.compte && n.sens == o.sens && o.montant.oppose() == Ok(n.montant)
                })
        })
    }

    fn inscrire(&mut self, d: &DonneesEcriture, numero: u64, rang: u64, empreinte: Empreinte) {
        let cible = d.lignes.first().and_then(|l| l.corrige.as_ref());
        if let Some(trace) = cible.and_then(|c| self.traces.get_mut(c)) {
            trace.corrigeable = false;
        }
        let trace = Trace {
            date_valeur: d.date_valeur,
            date_enregistrement: d.date_enregistrement,
            lignes: d.lignes.clone(),
            corrigeable: cible.is_none(),
        };
        let reference = RefEcriture {
            exercice: d.exercice.clone(),
            journal: d.journal.clone(),
            numero,
        };
        self.traces.insert(reference, trace);
        self.numeros
            .insert((d.exercice.clone(), d.journal.clone()), numero);
        self.tete = TeteChaine { rang, empreinte };
    }

    /// Donne numéro, rang et empreinte. Refuse une écriture dont la période a
    /// été close depuis son contrôle, et une correction qui n'annule pas une
    /// écriture de la chaîne ; un refus ne consomme aucun numéro.
    pub fn valider(
        &mut self,
        ecriture: EcritureControlee,
        calendrier: &Calendrier,
    ) -> Result<EcritureValidee, Erreur> {
        let d = ecriture.en_donnees();
        if calendrier.date_enregistrement(d.date_valeur)? != (&d.exercice, d.date_enregistrement) {
            return Err(Erreur::PeriodeChangee);
        }
        if !self.correction_admise(&d) {
            return Err(Erreur::CorrectionRefusee);
        }
        let numero = self
            .dernier_numero(&d.exercice, &d.journal)
            .checked_add(1)
            .ok_or(Erreur::Depassement)?;
        let rang = self.tete.rang.checked_add(1).ok_or(Erreur::Depassement)?;
        let empreinte = empreinte(self.tete.empreinte, &d, numero, rang);
        self.inscrire(&d, numero, rang, empreinte);
        Ok(EcritureValidee::assembler(d, numero, rang, empreinte))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotifRupture {
    /// Rang qui ne suit pas le précédent.
    Rang,
    /// Numéro qui ne suit pas le précédent dans son journal et son exercice.
    Numero,
    /// Contenu ou chaînage modifié.
    Empreinte,
    /// Correction qui n'annule pas une écriture antérieure encore corrigeable.
    Correction,
    /// La chaîne ne finit pas sur la tête conservée.
    Fin,
}

/// Première rupture trouvée, au rang attendu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rupture {
    pub rang: u64,
    pub motif: MotifRupture,
}

/// Refait toute la chaîne : voir [`Registre::reprendre`].
pub fn verifier_chaine<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
    attendue: Option<TeteChaine>,
) -> Result<TeteChaine, Rupture> {
    Registre::reprendre(ecritures, attendue).map(|r| r.tete)
}

#[cfg(test)]
mod essais {
    use super::*;
    use crate::compte::NumeroCompte;
    use crate::montant::Montant;

    fn donnees(montant: i64, cible: Option<u64>) -> DonneesEcriture {
        let exercice = CodeExercice::nouveau("2027").unwrap();
        let journal = CodeJournal::nouveau("VT").unwrap();
        let date = NaiveDate::from_ymd_opt(2027, 3, 5).unwrap();
        let ligne = |compte, sens| Ligne {
            compte: NumeroCompte::nouveau(compte).unwrap(),
            sens,
            montant: Montant::new(montant),
            corrige: cible.map(|numero| RefEcriture {
                exercice: exercice.clone(),
                journal: journal.clone(),
                numero,
            }),
        };
        DonneesEcriture {
            lignes: vec![ligne("4111", Sens::Debit), ligne("701", Sens::Credit)],
            exercice: exercice.clone(),
            journal: journal.clone(),
            date_valeur: date,
            date_enregistrement: date,
            reference_piece: "Pièce n°1".into(),
            libelle: "Essai".into(),
            origine: "saisie".into(),
            auteur: "Démo".into(),
        }
    }

    /// Une chaîne aux empreintes justes, comme écrite hors de `valider`.
    fn forger(contenus: Vec<DonneesEcriture>) -> Vec<EcritureValidee> {
        let mut precedente = Empreinte::default();
        (1..)
            .zip(contenus)
            .map(|(n, d)| {
                precedente = empreinte(precedente, &d, n, n);
                EcritureValidee::reconstruire(d, n, n, precedente).unwrap()
            })
            .collect()
    }

    #[test]
    fn la_verification_refuse_une_correction_forgee() {
        let vente = || donnees(1_000, None);
        let juste = || donnees(-1_000, Some(1));
        assert!(verifier_chaine(&forger(vec![vente(), juste()]), None).is_ok());
        for (rang, contenus) in [
            (3, vec![vente(), juste(), juste()]),
            (2, vec![vente(), donnees(-5_000, Some(1))]),
            (2, vec![vente(), donnees(-1_000, Some(9))]),
        ] {
            let motif = MotifRupture::Correction;
            assert_eq!(
                verifier_chaine(&forger(contenus), None),
                Err(Rupture { rang, motif })
            );
        }
    }
}
