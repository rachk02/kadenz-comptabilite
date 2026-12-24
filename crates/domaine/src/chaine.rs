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
    CodeExercice, CodeJournal, DonneesEcriture, EcritureControlee, EcritureValidee,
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

/// Derniers numéros donnés et tête de la chaîne. Le stockage le reprend et le
/// conserve dans la transaction de validation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registre {
    tete: TeteChaine,
    numeros: BTreeMap<(CodeExercice, CodeJournal), u64>,
}

impl Registre {
    pub fn reprendre(
        tete: TeteChaine,
        numeros: BTreeMap<(CodeExercice, CodeJournal), u64>,
    ) -> Self {
        Registre { tete, numeros }
    }

    pub fn tete(&self) -> TeteChaine {
        self.tete
    }

    pub fn dernier_numero(&self, exercice: &CodeExercice, journal: &CodeJournal) -> u64 {
        let cle = (exercice.clone(), journal.clone());
        self.numeros.get(&cle).copied().unwrap_or(0)
    }

    /// Donne numéro, rang et empreinte. Refuse une écriture dont la période a
    /// été close depuis son contrôle ; un refus ne consomme aucun numéro.
    pub fn valider(
        &mut self,
        ecriture: EcritureControlee,
        calendrier: &Calendrier,
    ) -> Result<EcritureValidee, Erreur> {
        let d = ecriture.en_donnees();
        if calendrier.date_enregistrement(d.date_valeur)? != (&d.exercice, d.date_enregistrement) {
            return Err(Erreur::PeriodeChangee);
        }
        let numero = self
            .dernier_numero(&d.exercice, &d.journal)
            .checked_add(1)
            .ok_or(Erreur::Depassement)?;
        let rang = self.tete.rang.checked_add(1).ok_or(Erreur::Depassement)?;
        let empreinte = empreinte(self.tete.empreinte, &d, numero, rang);
        self.numeros
            .insert((d.exercice.clone(), d.journal.clone()), numero);
        self.tete = TeteChaine { rang, empreinte };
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
    /// La chaîne ne finit pas sur la tête conservée.
    Fin,
}

/// Première rupture trouvée, au rang attendu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rupture {
    pub rang: u64,
    pub motif: MotifRupture,
}

/// Refait toute la chaîne, les écritures étant données dans l'ordre des rangs.
/// Sans `attendue`, des écritures retirées à la fin ne se voient pas.
pub fn verifier_chaine<'a>(
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
    attendue: Option<TeteChaine>,
) -> Result<TeteChaine, Rupture> {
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
        registre
            .numeros
            .insert((d.exercice.clone(), d.journal.clone()), numero);
        registre.tete = TeteChaine {
            rang,
            empreinte: e.empreinte(),
        };
    }
    match attendue {
        Some(tete) if tete != registre.tete => Err(Rupture {
            rang: registre.tete.rang + 1,
            motif: MotifRupture::Fin,
        }),
        _ => Ok(registre.tete),
    }
}
