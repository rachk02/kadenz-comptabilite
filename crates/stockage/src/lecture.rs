//! Journaux, grand-livre et balance, servis par tranches avec le total connu,
//! et vérification du dossier. Les soldes se recalculent à chaque lecture.

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use compta_domaine::livres::{Balance, BalanceGenerale, CleCentralisation, Cumuls};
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
use crate::import::verifier_pieces;
use crate::rapprochement::{JOURNAL_A_NOUVEAUX, REPORTS};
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
    /// sans tenir compte de la casse ni des accents ; des chiffres, avec ou sans
    /// espaces, sont aussi cherchés dans le montant.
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

/// `an_par_valeur` : les bornes prennent la date de valeur des à-nouveaux, comme le
/// solde d'ouverture de la balance ; sinon leur date d'enregistrement.
fn conditions(f: &Filtre, an_par_valeur: bool) -> (String, Vec<Value>) {
    let date_bornee = if an_par_valeur {
        format!(
            "CASE WHEN e.journal = '{JOURNAL_A_NOUVEAUX}' THEN e.date_valeur
                 ELSE e.date_enregistrement END"
        )
    } else {
        "e.date_enregistrement".to_string()
    };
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
    } else if f.journal.is_none() {
        // Sur plusieurs exercices, un report redirait le bilan déjà compté. Il
        // ne reste que pour l'exercice où commence la plage demandée.
        ajouter(
            &format!(
                " AND NOT (e.journal = '{JOURNAL_A_NOUVEAUX}' AND e.rang IN ({REPORTS})
                     AND e.exercice IN (SELECT code FROM exercice WHERE debut > #))"
            ),
            f.du.map(iso).unwrap_or_default(),
        );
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
        ajouter(&format!(" AND {date_bornee} >= #"), iso(du));
    }
    if let Some(au) = f.au {
        ajouter(&format!(" AND {date_bornee} <= #"), iso(au));
    }
    let texte = f.texte.trim();
    if !texte.is_empty() {
        let chiffres: String = texte.split_whitespace().collect();
        let montant = chiffres.bytes().all(|c| c.is_ascii_digit());
        ajouter(
            " AND (instr(plie(e.libelle || char(10) || e.reference_piece || char(10) || l.compte), #) > 0",
            plie(texte),
        );
        if montant {
            ajouter(" OR instr(CAST(l.montant AS TEXT), #) > 0", chiffres);
        }
        sql.push(')');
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
        an_par_valeur: bool,
    ) -> Resultat<Tranche<LigneLivre>> {
        let (conditions, mut valeurs) = conditions(f, an_par_valeur);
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
        self.lignes_livre(filtre, ORDRE_JOURNAL, sauter, limite, false)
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
        self.lignes_livre(filtre, &ordre, sauter, limite, true)
    }

    /// Cumuls par compte des lignes retenues. La balance entière est petite
    /// (un compte par ligne) : l'écran en prend les tranches qu'il veut.
    pub fn balance(&self, acteur: &Utilisateur, filtre: &Filtre) -> Resultat<Balance> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        // La jointure écarte toute ligne sans en-tête.
        let (conditions, valeurs) = conditions(filtre, false);
        self.cumuls_par_compte(&conditions, &valeurs)
    }

    fn cumuls_par_compte(&self, conditions: &str, valeurs: &[Value]) -> Resultat<Balance> {
        // Somme en deux moitiés de 32 bits : un cumul intermédiaire hors bornes
        // qu'une correction ramène n'est pas une erreur, comme dans le domaine.
        let sql = format!(
            "SELECT l.compte, l.sens, sum(l.montant >> 32), sum(l.montant & 4294967295)\
             {conditions} GROUP BY l.compte, l.sens"
        );
        let mut requete = self.conn.prepare(&sql)?;
        let mut lignes = requete.query(params_from_iter(valeurs))?;
        let mut comptes: BTreeMap<NumeroCompte, Cumuls> = BTreeMap::new();
        while let Some(r) = lignes.next()? {
            let compte = NumeroCompte::try_from(r.get::<_, String>(0)?)?;
            let cumuls = comptes.entry(compte).or_default();
            let montant = somme_des_moities(r.get(2)?, r.get(3)?)?;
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
        None => {
            verifier_pieces(tx)?;
            crate::pieces::verifier_pieces_jointes(tx)?;
            Ok(tete)
        }
    }
}

impl Dossier {
    /// Balance générale d'un exercice à la date `au` (fin de l'exercice si
    /// absente). Les écritures des `journaux_d_ouverture` (à-nouveaux) donnent
    /// le solde d'ouverture : elles comptent selon leur date de valeur, même
    /// enregistrées après `au`. Toutes les autres sont des mouvements, selon
    /// leur date d'enregistrement.
    pub fn balance_generale(
        &self,
        acteur: &Utilisateur,
        exercice: &CodeExercice,
        au: Option<NaiveDate>,
        journaux_d_ouverture: &[CodeJournal],
    ) -> Resultat<BalanceGenerale> {
        // Lecture cohérente même si une validation arrive entre-temps.
        let tx = self.conn.unchecked_transaction()?;
        let filtre = Filtre {
            exercice: Some(exercice.clone()),
            au,
            ..Filtre::default()
        };
        exiger(&self.conn, acteur, Droit::Consulter)?;
        // Les mouvements sont les lignes hors journaux d'ouverture : un compte
        // mouvementé y reste, même si ses cumuls s'annulent.
        let (mut hors, mut retenues) = conditions(&filtre, false);
        for journal in journaux_d_ouverture {
            retenues.push(journal.as_str().to_owned().into());
            hors += &format!(" AND e.journal <> ?{}", retenues.len());
        }
        let mouvements = self.cumuls_par_compte(&hors, &retenues)?;
        let mut ouverture = Balance::default();
        for (i, journal) in journaux_d_ouverture.iter().enumerate() {
            if journaux_d_ouverture[..i].contains(journal) {
                continue;
            }
            let enregistrees = Filtre {
                journal: Some(journal.clone()),
                ..filtre.clone()
            };
            let (mut conditions, mut valeurs) = conditions(
                &Filtre {
                    au: None,
                    ..enregistrees
                },
                false,
            );
            if let Some(au) = au {
                valeurs.push(iso(au).into());
                conditions += &format!(" AND e.date_valeur <= ?{}", valeurs.len());
            }
            for (compte, c) in self.cumuls_par_compte(&conditions, &valeurs)?.0 {
                let cumul = ouverture.0.entry(compte).or_default();
                cumul.debit = cumul.debit.plus(c.debit)?;
                cumul.credit = cumul.credit.plus(c.credit)?;
            }
        }
        drop(tx);
        Ok(BalanceGenerale::nouvelle(&ouverture, &mouvements)?)
    }

    /// Centralisation mensuelle des journaux auxiliaires d'un exercice.
    pub fn centralisation(
        &self,
        acteur: &Utilisateur,
        exercice: &CodeExercice,
    ) -> Resultat<BTreeMap<CleCentralisation, Balance>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let mut requete = self.conn.prepare(
            "SELECT substr(e.date_enregistrement, 1, 7), e.journal, l.compte, l.sens,
                 sum(l.montant >> 32), sum(l.montant & 4294967295)
             FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang
             WHERE e.exercice = ?1 GROUP BY 1, 2, 3, 4",
        )?;
        let mut lignes = requete.query([exercice.as_str()])?;
        let mut mois: BTreeMap<CleCentralisation, Balance> = BTreeMap::new();
        while let Some(r) = lignes.next()? {
            let debut = date(&format!("{}-01", r.get::<_, String>(0)?))?;
            let cle = CleCentralisation {
                annee: debut.year(),
                mois: debut.month(),
                journal: CodeJournal::try_from(r.get::<_, String>(1)?)?,
            };
            let compte = NumeroCompte::try_from(r.get::<_, String>(2)?)?;
            let cumuls = mois.entry(cle).or_default().0.entry(compte).or_default();
            let montant = somme_des_moities(r.get(4)?, r.get(5)?)?;
            if r.get::<_, i64>(3)? == 1 {
                cumuls.debit = montant;
            } else {
                cumuls.credit = montant;
            }
        }
        Ok(mois)
    }
}

fn somme_des_moities(haute: i64, basse: i64) -> Resultat<Montant> {
    let total = (i128::from(haute) << 32) + i128::from(basse);
    let total = i64::try_from(total).map_err(|_| compta_domaine::Erreur::Depassement)?;
    Ok(Montant::new(total))
}
