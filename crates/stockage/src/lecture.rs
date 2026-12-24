//! Journaux, grand-livre et balance, servis par tranches avec le total connu,
//! et vérification du dossier. Les soldes se recalculent à chaque lecture.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use compta_domaine::livres::{Balance, Cumuls};
use compta_domaine::{
    CodeExercice, CodeJournal, Montant, NumeroCompte, RefEcriture, Sens, TeteChaine,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};

use crate::base::{self, plie};
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::Dossier;
use crate::droits::Droit;
use crate::ecritures::reprendre;
use crate::erreur::{Erreur, Resultat, refus};
use crate::structure::{date, iso};
use crate::suivi::Suivi;

/// Ce qu'on veut voir ; un champ vide ne filtre pas.
#[derive(Debug, Clone, Default)]
pub struct Filtre {
    pub exercice: Option<CodeExercice>,
    pub journal: Option<CodeJournal>,
    /// Début de numéro de compte : « 41 » prend toutes ses subdivisions.
    pub compte: String,
    /// Bornes sur la date d'enregistrement, comprises.
    pub du: Option<NaiveDate>,
    pub au: Option<NaiveDate>,
    /// Cherché dans le libellé, la référence de pièce et le numéro de compte,
    /// sans tenir compte de la casse ni des accents.
    pub texte: String,
}

/// Une partie d'une liste, et la longueur de la liste entière.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tranche<T> {
    pub total: usize,
    pub lignes: Vec<T>,
}

/// Une ligne d'écriture, pour le journal et le grand-livre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LigneLivre {
    pub date_enregistrement: NaiveDate,
    pub date_valeur: NaiveDate,
    pub ecriture: RefEcriture,
    pub reference_piece: String,
    pub libelle: String,
    pub compte: NumeroCompte,
    pub sens: Sens,
    pub montant: Montant,
}

fn conditions(f: &Filtre) -> (String, Vec<Value>) {
    // CROSS JOIN fixe l'ordre : les en-têtes d'abord, leurs lignes ensuite, à
    // la suite sur le disque. Parti de l'index des comptes, chaque ligne coûte
    // une lecture dispersée (dix fois plus lent sur 200 000 lignes).
    let mut sql =
        String::from(" FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang WHERE 1");
    let mut valeurs: Vec<Value> = Vec::new();
    let mut ajouter = |clause: &str, valeur: String| {
        valeurs.push(valeur.into());
        sql.push_str(&clause.replace('#', &format!("?{}", valeurs.len())));
    };
    if let Some(exercice) = &f.exercice {
        ajouter(" AND e.exercice = #", exercice.as_str().into());
    }
    if let Some(journal) = &f.journal {
        ajouter(" AND e.journal = #", journal.as_str().into());
    }
    if !f.compte.is_empty() {
        // « : » suit « 9 » : la borne prend toutes les subdivisions.
        ajouter(" AND l.compte >= #", f.compte.clone());
        ajouter(" AND l.compte < #", format!("{}:", f.compte));
    }
    if let Some(du) = f.du {
        ajouter(" AND e.date_enregistrement >= #", iso(du));
    }
    if let Some(au) = f.au {
        ajouter(" AND e.date_enregistrement <= #", iso(au));
    }
    let texte = f.texte.trim();
    if !texte.is_empty() {
        ajouter(
            " AND instr(plie(e.libelle || char(10) || e.reference_piece || char(10) || l.compte), #)",
            plie(texte),
        );
    }
    (sql, valeurs)
}

const COLONNES: &str = "SELECT e.date_enregistrement, e.date_valeur, e.exercice, e.journal,
     e.numero, e.reference_piece, e.libelle, l.compte, l.sens, l.montant";

/// Ordre du livre-journal (article 22, 4°).
const ORDRE_JOURNAL: &str = "e.date_enregistrement, e.date_valeur, e.rang, l.ordre";

type Brut = ([String; 2], (String, String, i64), [String; 3], (i64, i64));

fn brute(r: &Row<'_>) -> rusqlite::Result<Brut> {
    Ok((
        [r.get(0)?, r.get(1)?],
        (r.get(2)?, r.get(3)?, r.get(4)?),
        [r.get(5)?, r.get(6)?, r.get(7)?],
        (r.get(8)?, r.get(9)?),
    ))
}

impl Dossier {
    fn lignes_livre(
        &self,
        f: &Filtre,
        ordre: &str,
        sauter: usize,
        limite: usize,
    ) -> Resultat<Tranche<LigneLivre>> {
        let (conditions, mut valeurs) = conditions(f);
        let total: i64 = self.conn.query_row(
            &format!("SELECT count(*){conditions}"),
            params_from_iter(&valeurs),
            |r| r.get(0),
        )?;
        valeurs.push((limite as i64).into());
        valeurs.push((sauter as i64).into());
        let sql = format!(
            "{COLONNES}{conditions} ORDER BY {ordre} LIMIT ?{} OFFSET ?{}",
            valeurs.len() - 1,
            valeurs.len()
        );
        let brutes = self
            .conn
            .prepare(&sql)?
            .query_map(params_from_iter(&valeurs), brute)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let lignes = brutes
            .into_iter()
            .map(|([enregistrement, valeur], reference, textes, montant)| {
                let (exercice, journal, numero) = reference;
                let [reference_piece, libelle, compte] = textes;
                Ok(LigneLivre {
                    date_enregistrement: date(&enregistrement)?,
                    date_valeur: date(&valeur)?,
                    ecriture: RefEcriture {
                        exercice: CodeExercice::try_from(exercice)?,
                        journal: CodeJournal::try_from(journal)?,
                        numero: numero as u64,
                    },
                    reference_piece,
                    libelle,
                    compte: NumeroCompte::try_from(compte)?,
                    sens: if montant.0 == 1 {
                        Sens::Debit
                    } else {
                        Sens::Credit
                    },
                    montant: Montant::new(montant.1),
                })
            })
            .collect::<Resultat<_>>()?;
        Ok(Tranche {
            total: total as usize,
            lignes,
        })
    }

    /// Lignes du livre-journal ou d'un journal, dans l'ordre d'enregistrement.
    pub fn journal(
        &self,
        acteur: &Utilisateur,
        filtre: &Filtre,
        sauter: usize,
        limite: usize,
    ) -> Resultat<Tranche<LigneLivre>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        self.lignes_livre(filtre, ORDRE_JOURNAL, sauter, limite)
    }

    /// Lignes du grand-livre, compte par compte. Les soldes de chaque compte
    /// viennent de [`Dossier::balance`] avec le même filtre.
    pub fn grand_livre(
        &self,
        acteur: &Utilisateur,
        filtre: &Filtre,
        sauter: usize,
        limite: usize,
    ) -> Resultat<Tranche<LigneLivre>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let ordre = format!("l.compte, {ORDRE_JOURNAL}");
        self.lignes_livre(filtre, &ordre, sauter, limite)
    }

    /// Cumuls par compte des lignes retenues. La balance entière est petite
    /// (un compte par ligne) : l'écran en prend les tranches qu'il veut.
    pub fn balance(&self, acteur: &Utilisateur, filtre: &Filtre) -> Resultat<Balance> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        // La jointure écarte toute ligne sans en-tête.
        let (conditions, valeurs) = conditions(filtre);
        // Somme en deux moitiés de 32 bits : un cumul intermédiaire hors bornes
        // qu'une correction ramène n'est pas une erreur, comme dans le domaine.
        let sql = format!(
            "SELECT l.compte, l.sens, sum(l.montant >> 32), sum(l.montant & 4294967295)\
             {conditions} GROUP BY l.compte, l.sens"
        );
        let mut requete = self.conn.prepare(&sql)?;
        let mut lignes = requete.query(params_from_iter(&valeurs))?;
        let mut comptes: BTreeMap<NumeroCompte, Cumuls> = BTreeMap::new();
        while let Some(r) = lignes.next()? {
            let compte = NumeroCompte::try_from(r.get::<_, String>(0)?)?;
            let cumuls = comptes.entry(compte).or_default();
            let total = (i128::from(r.get::<_, i64>(2)?) << 32) + i128::from(r.get::<_, i64>(3)?);
            let montant = Montant::new(
                i64::try_from(total).map_err(|_| compta_domaine::Erreur::Depassement)?,
            );
            if r.get::<_, i64>(1)? == 1 {
                cumuls.debit = montant;
            } else {
                cumuls.credit = montant;
            }
        }
        Ok(Balance(comptes))
    }

    /// « Vérifier le dossier » : intégrité du fichier, structure et
    /// déclencheurs, puis toute la chaîne contre la tête conservée. Rend la
    /// tête, ou la première rupture.
    pub fn verifier(&self, acteur: &Utilisateur, suivi: &Suivi<'_>) -> Resultat<TeteChaine> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        base::liberer(&self.conn);
        base::verifier_base(&self.conn)?;
        // Lecture cohérente même si une validation arrive entre-temps.
        let tx = self.conn.unchecked_transaction()?;
        let resultat = croiser(&tx, suivi);
        drop(tx);
        base::liberer(&self.conn);
        resultat
    }
}

/// Chaîne relue contre la tête conservée, puis contre l'audit.
fn croiser(tx: &Connection, suivi: &Suivi<'_>) -> Resultat<TeteChaine> {
    let registre = reprendre(tx, suivi);
    if suivi.annule() {
        return Err(Erreur::Annule);
    }
    let tete = registre?.tete();
    // L'audit cite chaque validation : une chaîne recoupée à la fin, tête
    // comprise, ne correspond plus à lui.
    let ecart: Option<String> = tx
        .query_row(
            "SELECT a.entite_id FROM audit a
                 LEFT JOIN ecriture e ON e.rang = CAST(a.entite_id AS INTEGER)
                 WHERE a.entite = 'ecriture' AND a.action = 'validation'
                     AND (e.rang IS NULL
                         OR lower(hex(e.empreinte)) IS NOT json_extract(a.apres, '$.empreinte'))
                 LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match ecart {
        Some(rang) => Err(refus(
            "Le journal d'audit cite une écriture absente ou différente au rang {}.",
            &[&rang],
        )),
        None => Ok(tete),
    }
}
