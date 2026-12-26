//! Brouillards, validation, correction et relecture des écritures.

use chrono::{Datelike, Months, NaiveDate};
use compta_domaine::tva::NatureTva;
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, CodeJournal, DonneesEcriture, EcritureControlee,
    EcritureValidee, Empreinte, Ligne, Montant, NumeroCompte, RefEcriture, Registre, Sens,
    TeteChaine,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;

use crate::audit::{journaliser, maintenant};
use crate::base::plie;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Erreur, Resultat, refus};
use crate::rapprochement::MARQUE_REPORT;
use crate::structure::{calendrier, date, iso};
use crate::suivi::Suivi;

/// Sort d'un brouillard d'un lot : son identifiant et l'écriture ou le refus.
pub type SortBrouillon = (i64, Resultat<EcritureValidee>);

/// Ce que « Corriger » ferait d'une écriture validée, et les liens qu'elle a déjà.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanCorrection {
    /// Pourquoi la correction n'est pas possible ; absent si elle l'est.
    pub refus: Option<String>,
    /// Date d'enregistrement qu'auraient la correction et l'écriture exacte.
    pub date: Option<NaiveDate>,
    /// Un lettrage ou un pointage actif serait défait.
    pub rapprochee: bool,
    /// La correction écrit de la TVA dans un mois dont la liquidation est déjà
    /// passée : elle est permise, la liquidation est à revoir.
    pub tva_liquidee: bool,
    /// Corrigée, et plus aucune écriture exacte n'est attendue ni validée.
    pub sans_remplacante: bool,
    /// L'inscription en négatif déjà passée.
    pub corrigee_par: Option<RefEcriture>,
    /// L'écriture exacte validée depuis le brouillard de la correction.
    pub exacte: Option<RefEcriture>,
    /// Pour une écriture exacte : l'écriture corrigée qu'elle remplace.
    pub remplace: Option<RefEcriture>,
}

/// Résultat de [`Dossier::corriger_et_reprendre`].
#[derive(Debug, Clone)]
pub struct Reprise {
    pub correction: EcritureValidee,
    /// Brouillard de l'écriture exacte, à relire puis valider.
    pub brouillon: i64,
    pub saisie: Brouillard,
}

/// Mention d'origine de l'écriture exacte, pour la lire : le lien avec
/// l'écriture corrigée vient de l'audit. Courte : le champ Origine de la saisie
/// la montre entière.
fn origine_exacte(cible: &RefEcriture) -> String {
    format!("Rectifie {} n° {}", cible.journal, cible.numero)
}

const REPORT_ANTERIEUR: &str = "À-nouveaux reportés par la clôture : une erreur d'un exercice \
     antérieur ne se corrige pas ici, passez une écriture d'ajustement au compte report à \
     nouveau (article 20).";

const PLAN_CHANGE: &str = "La situation de l'écriture a changé depuis la question : \
     relisez la fiche et confirmez de nouveau.";

fn report_de_cloture(conn: &Connection, rang: u64) -> Resultat<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM audit
             WHERE entite = 'ecriture' AND entite_id = ?1 AND action = ?2)",
        params![rang.to_string(), MARQUE_REPORT],
        |r| r.get(0),
    )?)
}

fn entier(conn: &Connection, sql: &str, valeur: &dyn rusqlite::ToSql) -> Resultat<Option<i64>> {
    Ok(conn.query_row(sql, [valeur], |r| r.get(0)).optional()?)
}

/// Brouillard de l'écriture exacte que « Corriger » a préparé pour ce rang.
fn brouillon_prepare(conn: &Connection, rang: i64) -> Resultat<Option<i64>> {
    entier(
        conn,
        "SELECT json_extract(apres, '$.brouillon') FROM audit
         WHERE entite = 'ecriture' AND entite_id = ?1 AND action = 'correction'",
        &rang.to_string(),
    )
}

/// Rang de l'écriture née de la validation de ce brouillard.
fn rang_du_brouillon(conn: &Connection, brouillon: i64) -> Resultat<Option<i64>> {
    entier(
        conn,
        "SELECT json_extract(apres, '$.rang') FROM audit
         WHERE entite = 'brouillon' AND entite_id = ?1 AND action = 'validation'",
        &brouillon.to_string(),
    )
}

/// Pour une écriture exacte : le rang de l'écriture corrigée qu'elle remplace.
fn rang_remplace(conn: &Connection, rang: i64) -> Resultat<Option<i64>> {
    let Some(brouillon) = entier(
        conn,
        "SELECT CAST(entite_id AS INTEGER) FROM audit
         WHERE entite = 'brouillon' AND action = 'validation'
             AND json_extract(apres, '$.rang') = ?1",
        &rang,
    )?
    else {
        return Ok(None);
    };
    entier(
        conn,
        "SELECT CAST(entite_id AS INTEGER) FROM audit
         WHERE entite = 'ecriture' AND action = 'correction'
             AND json_extract(apres, '$.brouillon') = ?1",
        &brouillon,
    )
}

fn reference_du_rang(conn: &Connection, rang: i64) -> Resultat<Option<RefEcriture>> {
    let lue: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT exercice, journal, numero FROM ecriture WHERE rang = ?1",
            [rang],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    lue.map(|(exercice, journal, numero)| {
        Ok(RefEcriture {
            exercice: CodeExercice::nouveau(&exercice)?,
            journal: CodeJournal::nouveau(&journal)?,
            numero: numero as u64,
        })
    })
    .transpose()
}

/// Ce qui tient la place d'une écriture corrigée.
pub(crate) enum Remplacante {
    Aucune,
    /// L'écriture exacte attend au brouillard.
    Brouillard,
    /// L'écriture exacte est validée et n'a pas été annulée à son tour.
    Ecriture,
}

/// Suit la chaîne des corrections depuis ce rang. Un brouillard supprimé, ou
/// une écriture exacte annulée sans reprise, ne laissent rien.
pub(crate) fn remplacante(conn: &Connection, mut rang: i64) -> Resultat<Remplacante> {
    while let Some(brouillon) = brouillon_prepare(conn, rang)? {
        if entier(conn, "SELECT id FROM brouillon WHERE id = ?1", &brouillon)?.is_some() {
            return Ok(Remplacante::Brouillard);
        }
        let Some(exacte) = rang_du_brouillon(conn, brouillon)? else {
            break;
        };
        let corrigee = entier(
            conn,
            "SELECT 1 FROM ecriture x
             JOIN ecriture c ON c.exercice = x.exercice AND c.journal = x.journal
             JOIN ligne l ON l.ecriture = c.rang AND l.corrige_numero = x.numero
             WHERE x.rang = ?1 LIMIT 1",
            &exacte,
        )?;
        if corrigee.is_none() {
            return Ok(Remplacante::Ecriture);
        }
        rang = exacte;
    }
    Ok(Remplacante::Aucune)
}

/// Une liquidation (journal désigné par l'utilisateur, ligne 443 ou 445, non
/// annulée) est-elle passée depuis la fin du mois de `date` ? Le logiciel ne
/// sait pas quel mois une liquidation solde : c'est le repère retenu.
fn liquidation_passee(conn: &Connection, date: NaiveDate) -> Resultat<bool> {
    let premier = date.with_day(1).unwrap_or(date);
    let fin = premier
        .checked_add_months(Months::new(1))
        .and_then(|d| d.pred_opt())
        .unwrap_or(date);
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ecriture e JOIN ligne l ON l.ecriture = e.rang
             WHERE e.date_enregistrement >= ?1 AND l.corrige_numero IS NULL
                 AND (l.compte LIKE '443%' OR l.compte LIKE '445%')
                 AND e.journal IN (SELECT j.value FROM parametre p, json_each(p.valeur) j
                                   WHERE p.cle = ?2)
                 AND NOT EXISTS (SELECT 1 FROM ecriture c JOIN ligne a ON a.ecriture = c.rang
                                 WHERE c.exercice = e.exercice AND c.journal = e.journal
                                     AND a.corrige_numero = e.numero))",
        params![iso(fin), crate::tva::PARAMETRE_LIQUIDATION],
        |r| r.get(0),
    )?)
}

/// La correction de cette écriture touche-t-elle un mois de TVA déjà liquidé ?
fn tva_liquidee(conn: &Connection, ecriture: &EcritureValidee, date: NaiveDate) -> Resultat<bool> {
    let tva = ecriture.lignes().iter().any(|l| {
        matches!(
            NatureTva::de(&l.compte),
            Some(NatureTva::Collectee | NatureTva::Deductible)
        )
    });
    Ok(tva && liquidation_passee(conn, date)?)
}

/// Règles de « Corriger » (article 20, page 23 du PDF) et liens existants.
fn planifier(
    conn: &Connection,
    ecriture: &EcritureValidee,
    calendrier: &Calendrier,
) -> Resultat<PlanCorrection> {
    let cible = ecriture.reference();
    let d = ecriture.donnees();
    let rang = ecriture.rang() as i64;
    let corrigee_par: Option<RefEcriture> = {
        let lue: Option<i64> = conn
            .query_row(
                "SELECT e.numero FROM ecriture e JOIN ligne l ON l.ecriture = e.rang
                 WHERE e.exercice = ?1 AND e.journal = ?2 AND l.corrige_numero = ?3 LIMIT 1",
                params![
                    cible.exercice.as_str(),
                    cible.journal.as_str(),
                    cible.numero as i64
                ],
                |r| r.get(0),
            )
            .optional()?;
        lue.map(|n| RefEcriture {
            numero: n as u64,
            ..cible.clone()
        })
    };
    let exacte = match brouillon_prepare(conn, rang)? {
        Some(brouillon) => match rang_du_brouillon(conn, brouillon)? {
            Some(rang) => reference_du_rang(conn, rang)?,
            None => None,
        },
        None => None,
    };
    let remplace = match rang_remplace(conn, rang)? {
        Some(rang) => reference_du_rang(conn, rang)?,
        None => None,
    };
    let report = report_de_cloture(conn, ecriture.rang())?;
    let rapprochee: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM lettrage_ligne WHERE actif = 1 AND ecriture = ?1)
             OR EXISTS (SELECT 1 FROM pointage_element
                        WHERE actif = 1 AND cote = 1 AND piece = ?1)",
        [ecriture.rang() as i64],
        |r| r.get(0),
    )?;
    let prevue = calendrier.date_enregistrement(d.date_valeur);
    let raison = if ecriture.est_correction() {
        Some(
            compta_domaine::Erreur::CorrectionDUneCorrection
                .message()
                .to_string(),
        )
    } else if let Some(par) = &corrigee_par {
        Some(format!(
            "Déjà corrigée par {} n° {} : une écriture ne se corrige qu'une fois.",
            par.journal, par.numero
        ))
    } else if report {
        Some(REPORT_ANTERIEUR.into())
    } else {
        match &prevue {
            Ok((exercice, _)) if **exercice != d.exercice => Some(
                compta_domaine::Erreur::CorrectionAutreExercice
                    .message()
                    .to_string(),
            ),
            Ok(_) => None,
            Err(e) => Some(e.message().to_string()),
        }
    };
    let date = match raison {
        None => prevue.ok().map(|(_, date)| date),
        Some(_) => None,
    };
    let tva_liquidee = match date {
        Some(date) => tva_liquidee(conn, ecriture, date)?,
        None => false,
    };
    let sans_remplacante = corrigee_par.is_some()
        && brouillon_prepare(conn, rang)?.is_some()
        && matches!(remplacante(conn, rang)?, Remplacante::Aucune);
    Ok(PlanCorrection {
        date,
        tva_liquidee,
        sans_remplacante,
        refus: raison,
        rapprochee,
        corrigee_par,
        exacte,
        remplace,
    })
}

fn empreinte_de(octets: Vec<u8>) -> Resultat<Empreinte> {
    octets
        .try_into()
        .map(Empreinte)
        .map_err(|_| refus("Empreinte illisible dans la base.", &[]))
}

pub(crate) fn tete(conn: &Connection) -> Resultat<TeteChaine> {
    let (rang, octets): (i64, Vec<u8>) =
        conn.query_row("SELECT rang, empreinte FROM chaine", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    Ok(TeteChaine {
        rang: rang as u64,
        empreinte: empreinte_de(octets)?,
    })
}

/// Écritures de rang `du` à `au` compris, relues en deux requêtes ordonnées.
/// Les codes et les montants repassent par les contrôles du domaine.
pub(crate) fn charger(
    conn: &Connection,
    du: i64,
    au: i64,
    suivi: &Suivi<'_>,
) -> Resultat<Vec<EcritureValidee>> {
    let total: i64 = conn.query_row(
        "SELECT count(*) FROM ecriture WHERE rang BETWEEN ?1 AND ?2",
        [du, au],
        |r| r.get(0),
    )?;
    let mut entetes = conn.prepare(
        "SELECT rang, exercice, journal, numero, date_valeur, date_enregistrement,
             reference_piece, libelle, origine, auteur, empreinte
         FROM ecriture WHERE rang BETWEEN ?1 AND ?2 ORDER BY rang",
    )?;
    let mut requete = conn.prepare(
        "SELECT ecriture, compte, sens, montant, corrige_numero
         FROM ligne WHERE ecriture BETWEEN ?1 AND ?2 ORDER BY ecriture, ordre",
    )?;
    let mut lignes = requete.query([du, au])?;
    let mut suivante = lignes.next()?;
    let mut ecritures = Vec::with_capacity(total as usize);
    let mut entetes = entetes.query([du, au])?;
    while let Some(e) = entetes.next()? {
        let rang: i64 = e.get(0)?;
        if ecritures.len() % 1000 == 0 {
            suivi.etape(ecritures.len() as u64, total as u64)?;
        }
        let illisible = |_| refus("Écriture illisible au rang {}.", &[&rang]);
        let exercice = CodeExercice::try_from(e.get::<_, String>(1)?).map_err(illisible)?;
        let journal = CodeJournal::try_from(e.get::<_, String>(2)?).map_err(illisible)?;
        let mut contenu = Vec::new();
        while let Some(l) = suivante {
            let de: i64 = l.get(0)?;
            if de > rang {
                break;
            }
            if de < rang {
                return Err(refus("Lignes sans écriture au rang {}.", &[&de]));
            }
            let sens = if l.get::<_, i64>(2)? == 1 {
                Sens::Debit
            } else {
                Sens::Credit
            };
            let corrige = l.get::<_, Option<i64>>(4)?.map(|numero| RefEcriture {
                exercice: exercice.clone(),
                journal: journal.clone(),
                numero: numero as u64,
            });
            contenu.push(Ligne {
                compte: NumeroCompte::try_from(l.get::<_, String>(1)?).map_err(illisible)?,
                sens,
                montant: Montant::new(l.get(3)?),
                corrige,
            });
            suivante = lignes.next()?;
        }
        let donnees = DonneesEcriture {
            date_valeur: date(&e.get::<_, String>(4)?)?,
            date_enregistrement: date(&e.get::<_, String>(5)?)?,
            reference_piece: e.get(6)?,
            libelle: e.get(7)?,
            origine: e.get(8)?,
            auteur: e.get(9)?,
            lignes: contenu,
            exercice,
            journal,
        };
        let numero: i64 = e.get(3)?;
        ecritures.push(
            EcritureValidee::reconstruire(
                donnees,
                numero as u64,
                rang as u64,
                empreinte_de(e.get(10)?)?,
            )
            .map_err(illisible)?,
        );
    }
    Ok(ecritures)
}

/// Refait toute la chaîne conservée et la compare à la tête gardée à part.
pub(crate) fn reprendre(conn: &Connection, suivi: &Suivi<'_>) -> Resultat<Registre> {
    let ecritures = charger(conn, 1, i64::MAX, suivi)?;
    Ok(Registre::reprendre(&ecritures, Some(tete(conn)?))?)
}

/// Journal existant ; comptes existants, ouverts et de détail. Une correction
/// reprend les comptes de l'écriture corrigée, quel que soit leur état.
fn verifier_imputations(conn: &Connection, d: &DonneesEcriture) -> Resultat<()> {
    let journal: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM journal WHERE code = ?1)")?
        .query_row([d.journal.as_str()], |r| r.get(0))?;
    if !journal {
        return Err(refus("Le journal {} n'existe pas.", &[&d.journal]));
    }
    let mut requete = conn.prepare_cached(
        "SELECT ferme,
             EXISTS (SELECT 1 FROM compte WHERE numero > ?1 AND numero < ?1 || ':')
         FROM compte WHERE numero = ?1",
    )?;
    for l in d.lignes.iter().filter(|l| l.corrige.is_none()) {
        let numero = l.compte.as_str();
        let etat: Option<(bool, bool)> = requete
            .query_row([numero], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match etat {
            None => return Err(refus("Compte absent du plan : {}.", &[&numero])),
            Some((true, _)) => return Err(refus("Le compte {} est fermé.", &[&numero])),
            Some((_, true)) => {
                return Err(refus(
                    "Le compte {} a des subdivisions : imputez l'une d'elles.",
                    &[&numero],
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Lignes puis en-tête (le sceau), puis audit, dans la transaction en cours.
fn inserer(tx: &Connection, e: &EcritureValidee, auteur: &str) -> Resultat<()> {
    crate::rapprochement::neutraliser(tx, e, auteur)?;
    let d = e.donnees();
    let rang = e.rang() as i64;
    crate::coupure("avant_lignes");
    let mut ligne = tx.prepare_cached("INSERT INTO ligne VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
    for (ordre, l) in d.lignes.iter().enumerate() {
        ligne.execute(params![
            rang,
            ordre as i64 + 1,
            l.compte.as_str(),
            match l.sens {
                Sens::Debit => 1,
                Sens::Credit => 2,
            },
            l.montant.unites(),
            l.corrige.as_ref().map(|r| r.numero as i64),
        ])?;
    }
    crate::coupure("apres_lignes");
    let total = |sens| {
        Montant::somme(
            d.lignes
                .iter()
                .filter(|l| l.sens == sens)
                .map(|l| l.montant),
        )
    };
    tx.prepare_cached(
        "INSERT INTO ecriture VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
    )?
    .execute(params![
        rang,
        d.exercice.as_str(),
        d.journal.as_str(),
        e.numero() as i64,
        iso(d.date_valeur),
        iso(d.date_enregistrement),
        d.reference_piece,
        d.libelle,
        d.origine,
        d.auteur,
        d.lignes.len() as i64,
        total(Sens::Debit)?.unites(),
        total(Sens::Credit)?.unites(),
        e.empreinte().0.as_slice(),
    ])?;
    crate::coupure("apres_entete");
    journaliser(
        tx,
        auteur,
        ("ecriture", &rang.to_string(), "validation"),
        None,
        Some(json!({
            "exercice": d.exercice.as_str(),
            "journal": d.journal.as_str(),
            "numero": e.numero(),
            "empreinte": e.empreinte().to_string(),
        })),
    )
}

fn enregistrer(
    tx: &Connection,
    registre: &mut Registre,
    calendrier: &Calendrier,
    ecriture: EcritureControlee,
    auteur: &str,
) -> Resultat<EcritureValidee> {
    verifier_imputations(tx, ecriture.donnees())?;
    let validee = registre.valider(ecriture, calendrier)?;
    inserer(tx, &validee, auteur)?;
    Ok(validee)
}

fn controler_et_enregistrer(
    tx: &Connection,
    registre: &mut Registre,
    calendrier: &Calendrier,
    brouillard: &Brouillard,
    auteur: &str,
) -> Resultat<EcritureValidee> {
    let mut brouillard = brouillard.clone();
    // L'auteur est le compte connecté, jamais un texte reçu.
    brouillard.auteur = auteur.into();
    let controlee = brouillard.controler(calendrier)?;
    enregistrer(tx, registre, calendrier, controlee, auteur)
}

fn lire_brouillon(conn: &Connection, id: i64) -> Resultat<Brouillard> {
    let contenu: Option<String> = conn
        .query_row("SELECT contenu FROM brouillon WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let contenu = contenu.ok_or_else(|| refus("Brouillard introuvable.", &[]))?;
    serde_json::from_str(&contenu).map_err(|e| refus("Brouillard illisible : {}.", &[&e]))
}

impl Dossier {
    /// Transaction de validation : le registre en mémoire sert s'il est à jour,
    /// et il est jeté si l'échec le laisse en avance sur la base.
    fn valider_dans<T>(
        &mut self,
        acteur: &Utilisateur,
        suivi: &Suivi<'_>,
        action: impl FnOnce(&Transaction<'_>, &str, &mut Registre, &Calendrier) -> Resultat<T>,
    ) -> Resultat<T> {
        let mut registre = self.registre.take();
        let mut tete_avant = None;
        let resultat = ecrire(&mut self.conn, acteur, Droit::Valider, |tx, a| {
            let conservee = tete(tx)?;
            tete_avant = Some(conservee);
            if registre.as_ref().map(Registre::tete) != Some(conservee) {
                registre = Some(reprendre(tx, suivi)?);
            }
            let registre = registre.as_mut().ok_or(Erreur::Annule)?;
            action(tx, &a.identifiant, registre, &calendrier(tx)?)
        });
        if resultat.is_ok() || registre.as_ref().map(Registre::tete) == tete_avant {
            self.registre = registre;
        }
        resultat
    }

    /// Comme [`Dossier::valider`], avec des contrôles et des écritures en plus
    /// dans la même transaction : `action` reçoit de quoi valider des saisies.
    pub(crate) fn importer_dans<T>(
        &mut self,
        acteur: &Utilisateur,
        suivi: &Suivi<'_>,
        action: impl FnOnce(
            &Connection,
            &str,
            &mut dyn FnMut(&[Brouillard]) -> Resultat<Vec<EcritureValidee>>,
        ) -> Resultat<T>,
    ) -> Resultat<T> {
        self.valider_dans(acteur, suivi, |tx, auteur, registre, calendrier| {
            action(tx, auteur, &mut |saisies| {
                let mut validees = Vec::with_capacity(saisies.len());
                for (i, saisie) in saisies.iter().enumerate() {
                    suivi.etape(i as u64, saisies.len() as u64)?;
                    validees.push(controler_et_enregistrer(
                        tx, registre, calendrier, saisie, auteur,
                    )?);
                }
                Ok(validees)
            })
        })
    }

    /// Valide des saisies en une transaction, toutes ou aucune (import).
    pub fn valider(
        &mut self,
        acteur: &Utilisateur,
        saisies: &[Brouillard],
        suivi: &Suivi<'_>,
    ) -> Resultat<Vec<EcritureValidee>> {
        self.valider_dans(acteur, suivi, |tx, auteur, registre, calendrier| {
            let mut validees = Vec::with_capacity(saisies.len());
            for (i, saisie) in saisies.iter().enumerate() {
                suivi.etape(i as u64, saisies.len() as u64)?;
                validees.push(controler_et_enregistrer(
                    tx, registre, calendrier, saisie, auteur,
                )?);
            }
            Ok(validees)
        })
    }

    /// Valide les brouillards choisis : un refus laisse ce brouillard en place,
    /// dit pourquoi et n'arrête pas les autres. Une annulation n'en valide
    /// aucun.
    pub fn valider_brouillons(
        &mut self,
        acteur: &Utilisateur,
        identifiants: &[i64],
        suivi: &Suivi<'_>,
    ) -> Resultat<Vec<SortBrouillon>> {
        self.valider_dans(acteur, suivi, |tx, auteur, registre, calendrier| {
            let mut sorts = Vec::with_capacity(identifiants.len());
            for (i, &id) in identifiants.iter().enumerate() {
                suivi.etape(i as u64, identifiants.len() as u64)?;
                let avant = registre.tete();
                let sort = lire_brouillon(tx, id)
                    .and_then(|b| controler_et_enregistrer(tx, registre, calendrier, &b, auteur));
                match &sort {
                    Ok(validee) => {
                        // L'auteur de l'écriture est le validateur : qui a
                        // saisi reste dans l'audit.
                        let saisi_par: String = tx.query_row(
                            "SELECT cree_par FROM brouillon WHERE id = ?1",
                            [id],
                            |r| r.get(0),
                        )?;
                        journaliser(
                            tx,
                            auteur,
                            ("brouillon", &id.to_string(), "validation"),
                            Some(json!({ "cree_par": saisi_par })),
                            Some(json!({ "rang": validee.rang() })),
                        )?;
                        crate::pieces::rattacher(tx, auteur, id, validee.rang())?;
                        tx.execute("DELETE FROM brouillon WHERE id = ?1", [id])?;
                    }
                    // Le registre a avancé sans que la base suive : tout arrêter.
                    // Annulation ou panne de la base : rien n'est un refus du
                    // brouillard, tout le lot s'arrête.
                    Err(Erreur::Annule | Erreur::Sqlite(_) | Erreur::Io(_)) => {
                        return sort.map(|_| sorts);
                    }
                    // Le registre a avancé sans que la base suive : tout arrêter.
                    Err(_) if registre.tete() != avant => return sort.map(|_| sorts),
                    Err(_) => {}
                }
                sorts.push((id, sort));
            }
            Ok(sorts)
        })
    }

    /// Inscription en négatif de l'écriture désignée (article 20).
    pub fn corriger(
        &mut self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
        date_valeur: NaiveDate,
        reference_piece: &str,
        libelle: &str,
        origine: &str,
    ) -> Resultat<EcritureValidee> {
        let suivi = Suivi::default();
        self.valider_dans(acteur, &suivi, |tx, auteur, registre, calendrier| {
            let ecriture = lire_reference(tx, cible)?.ok_or_else(|| {
                refus(
                    "Écriture introuvable : {} {}.",
                    &[&cible.journal, &cible.numero],
                )
            })?;
            if report_de_cloture(tx, ecriture.rang())? {
                return Err(refus("{}", &[&REPORT_ANTERIEUR]));
            }
            let correction = ecriture.correction(
                calendrier,
                date_valeur,
                reference_piece,
                libelle,
                origine,
                auteur,
            )?;
            enregistrer(tx, registre, calendrier, correction, auteur)
        })
    }

    pub fn plan_de_correction(
        &self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
    ) -> Resultat<Option<PlanCorrection>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let Some(ecriture) = lire_reference(&self.conn, cible)? else {
            return Ok(None);
        };
        planifier(&self.conn, &ecriture, &calendrier(&self.conn)?).map(Some)
    }

    /// Brouillards d'écriture exacte encore en attente, avec l'écriture que
    /// chacun doit remplacer.
    pub fn brouillons_de_correction(
        &self,
        acteur: &Utilisateur,
    ) -> Resultat<Vec<(i64, RefEcriture)>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let brutes = self
            .conn
            .prepare(
                "SELECT b.id, e.rang FROM audit a
                 JOIN brouillon b ON b.id = json_extract(a.apres, '$.brouillon')
                 JOIN ecriture e ON e.rang = CAST(a.entite_id AS INTEGER)
                 WHERE a.entite = 'ecriture' AND a.action = 'correction' ORDER BY b.id",
            )?
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut lus = Vec::with_capacity(brutes.len());
        for (brouillon, rang) in brutes {
            if let Some(reference) = reference_du_rang(&self.conn, rang)? {
                lus.push((brouillon, reference));
            }
        }
        Ok(lus)
    }

    /// « Corriger » (article 20) : en une transaction, l'inscription en négatif
    /// de l'écriture, puis le brouillard de l'écriture exacte, repris de
    /// l'erronée avec ses pièces jointes. La validation de ce brouillard reste
    /// à faire par l'utilisateur, une fois l'erreur rectifiée. `confirme` est le
    /// plan montré avec la question : s'il n'est plus le même, rien n'est écrit.
    pub fn corriger_et_reprendre(
        &mut self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
        confirme: &PlanCorrection,
    ) -> Resultat<Reprise> {
        let suivi = Suivi::default();
        self.valider_dans(acteur, &suivi, |tx, auteur, registre, calendrier| {
            let ecriture = lire_reference(tx, cible)?.ok_or_else(|| {
                refus(
                    "Écriture introuvable : {} {}.",
                    &[&cible.journal, &cible.numero],
                )
            })?;
            let plan = planifier(tx, &ecriture, calendrier)?;
            if let Some(raison) = plan.refus {
                return Err(refus("{}", &[&raison]));
            }
            if (plan.date, plan.rapprochee, plan.tva_liquidee)
                != (confirme.date, confirme.rapprochee, confirme.tva_liquidee)
            {
                return Err(refus("{}", &[&PLAN_CHANGE]));
            }
            let d = ecriture.donnees();
            let correction = ecriture.correction(
                calendrier,
                d.date_valeur,
                &d.reference_piece,
                &format!(
                    "Correction de {} n° {} : {}",
                    cible.journal, cible.numero, d.libelle
                ),
                &format!(
                    "Correction en négatif de {} n° {}",
                    cible.journal, cible.numero
                ),
                auteur,
            )?;
            let correction = enregistrer(tx, registre, calendrier, correction, auteur)?;

            let saisie = Brouillard {
                journal: d.journal.to_string(),
                date_valeur: Some(d.date_valeur),
                reference_piece: d.reference_piece.clone(),
                libelle: d.libelle.clone(),
                origine: origine_exacte(cible),
                auteur: auteur.into(),
                lignes: d.lignes.clone(),
            };
            let contenu = serde_json::to_string(&saisie)
                .map_err(|e| refus("Brouillard illisible : {}.", &[&e]))?;
            tx.execute(
                "INSERT INTO brouillon (contenu, cree_par, modifie_le) VALUES (?1, ?2, ?3)",
                params![contenu, auteur, maintenant()],
            )?;
            let brouillon = tx.last_insert_rowid();
            journaliser(
                tx,
                auteur,
                ("brouillon", &brouillon.to_string(), "creation"),
                None,
                serde_json::to_value(&saisie).ok(),
            )?;
            let copiees = tx.execute(
                "INSERT INTO piece_jointe
                     (brouillon, nom, empreinte, taille, ajoutee_le, ajoutee_par, contenu)
                 SELECT ?1, nom, empreinte, taille, ?2, ?3, contenu
                 FROM piece_jointe WHERE ecriture = ?4 ORDER BY id",
                params![brouillon, maintenant(), auteur, ecriture.rang() as i64],
            )?;
            crate::pieces::noter_copies(tx, auteur, brouillon)?;
            journaliser(
                tx,
                auteur,
                ("ecriture", &ecriture.rang().to_string(), "correction"),
                None,
                Some(json!({
                    "correction": correction.rang(),
                    "brouillon": brouillon,
                    "pieces_reprises": copiees,
                })),
            )?;
            Ok(Reprise {
                correction,
                brouillon,
                saisie,
            })
        })
    }

    pub fn ecriture(
        &self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
    ) -> Resultat<Option<EcritureValidee>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        lire_reference(&self.conn, cible)
    }

    /// Écritures dans l'ordre de la chaîne, après le rang `apres`, au plus
    /// `limite`.
    pub fn ecritures_apres(
        &self,
        acteur: &Utilisateur,
        apres: u64,
        limite: u32,
    ) -> Resultat<Vec<EcritureValidee>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let du = i64::try_from(apres).unwrap_or(i64::MAX).saturating_add(1);
        let au = du.saturating_add(i64::from(limite) - 1);
        charger(&self.conn, du, au, &Suivi::default())
    }

    /// Date de valeur la plus récente des écritures validées d'un exercice.
    pub fn derniere_date_de_valeur(
        &self,
        acteur: &Utilisateur,
        exercice: &CodeExercice,
    ) -> Resultat<Option<NaiveDate>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let lue: Option<String> = self.conn.query_row(
            "SELECT max(date_valeur) FROM ecriture WHERE exercice = ?1",
            [exercice.to_string()],
            |r| r.get(0),
        )?;
        Ok(lue.and_then(|d| d.parse().ok()))
    }

    /// Crée (`id` absent) ou remplace un brouillard, peut-être incomplet.
    pub fn enregistrer_brouillon(
        &mut self,
        acteur: &Utilisateur,
        id: Option<i64>,
        brouillard: &Brouillard,
    ) -> Resultat<i64> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let mut brouillard = brouillard.clone();
            brouillard.auteur = a.identifiant.clone();
            let contenu = serde_json::to_string(&brouillard)
                .map_err(|e| refus("Brouillard illisible : {}.", &[&e]))?;
            let (id, avant, action) = match id {
                Some(id) => {
                    let avant = lire_brouillon(tx, id)?;
                    tx.execute(
                        "UPDATE brouillon SET contenu = ?1, modifie_le = ?2 WHERE id = ?3",
                        params![contenu, maintenant(), id],
                    )?;
                    (id, serde_json::to_value(avant).ok(), "modification")
                }
                None => {
                    tx.execute(
                        "INSERT INTO brouillon (contenu, cree_par, modifie_le) VALUES (?1, ?2, ?3)",
                        params![contenu, a.identifiant, maintenant()],
                    )?;
                    (tx.last_insert_rowid(), None, "creation")
                }
            };
            journaliser(
                tx,
                &a.identifiant,
                ("brouillon", &id.to_string(), action),
                avant,
                serde_json::to_value(&brouillard).ok(),
            )?;
            Ok(id)
        })
    }

    pub fn supprimer_brouillon(&mut self, acteur: &Utilisateur, id: i64) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let avant = lire_brouillon(tx, id)?;
            crate::pieces::supprimer_du_brouillon(tx, &a.identifiant, id)?;
            tx.execute("DELETE FROM brouillon WHERE id = ?1", [id])?;
            journaliser(
                tx,
                &a.identifiant,
                ("brouillon", &id.to_string(), "suppression"),
                serde_json::to_value(avant).ok(),
                None,
            )
        })
    }

    /// Un brouillard tel qu'il est gardé.
    pub fn brouillon(&self, acteur: &Utilisateur, id: i64) -> Resultat<Brouillard> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        lire_brouillon(&self.conn, id)
    }

    /// Brouillards qui répondent à la recherche, les plus anciens d'abord, par
    /// tranches ; le total est celui des réponses. Sans texte, tous.
    pub fn brouillons_cherches(
        &self,
        acteur: &Utilisateur,
        texte: &str,
        sauter: usize,
        limite: usize,
    ) -> Resultat<crate::lecture::Tranche<(i64, Brouillard)>> {
        if texte.trim().is_empty() {
            return self.brouillons(acteur, sauter, limite);
        }
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let identifiants = self
            .conn
            .prepare("SELECT id FROM brouillon ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let mut total = 0;
        let mut lignes = Vec::new();
        for id in identifiants {
            let brouillard = lire_brouillon(&self.conn, id)?;
            if repond(&brouillard, texte) {
                if total >= sauter && lignes.len() < limite {
                    lignes.push((id, brouillard));
                }
                total += 1;
            }
        }
        Ok(crate::lecture::Tranche { total, lignes })
    }

    /// Brouillards, les plus anciens d'abord, par tranches.
    pub fn brouillons(
        &self,
        acteur: &Utilisateur,
        sauter: usize,
        limite: usize,
    ) -> Resultat<crate::lecture::Tranche<(i64, Brouillard)>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let total: i64 = self
            .conn
            .query_row("SELECT count(*) FROM brouillon", [], |r| r.get(0))?;
        let identifiants = self
            .conn
            .prepare("SELECT id FROM brouillon ORDER BY id LIMIT ?1 OFFSET ?2")?
            .query_map(params![limite as i64, sauter as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let lignes = identifiants
            .into_iter()
            .map(|id| Ok((id, lire_brouillon(&self.conn, id)?)))
            .collect::<Resultat<_>>()?;
        Ok(crate::lecture::Tranche {
            total: total as usize,
            lignes,
        })
    }
}

/// Le brouillard répond-il à la recherche ? Tous les mots dans la date, le
/// journal, la référence, le libellé, l'origine ou les comptes, sans casse ni
/// accents ; ou un montant, tapé avec ou sans espaces entre les milliers.
/// Sans casse ni accents, même tapés décomposés (lettre puis accent).
fn plier(texte: &str) -> String {
    let net: String = texte
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    plie(&net)
}

/// `5/3/2027` s'écrit `05/03/2027`, comme les dates de la liste.
fn date_pleine(mot: &str) -> String {
    chrono::NaiveDate::parse_from_str(mot, "%d/%m/%Y")
        .ok()
        .filter(|_| mot.rsplit('/').next().is_some_and(|a| a.len() == 4))
        .map_or_else(|| mot.to_string(), |d| d.format("%d/%m/%Y").to_string())
}

fn repond(b: &Brouillard, texte: &str) -> bool {
    let cible = plier(&format!(
        "{} {} {} {} {} {}",
        b.date_valeur
            .map(|d| d.format("%d/%m/%Y").to_string())
            .unwrap_or_default(),
        b.journal,
        b.reference_piece,
        b.libelle,
        b.origine,
        b.lignes
            .iter()
            .map(|l| l.compte.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    ));
    let texte = plier(texte.trim());
    let net: String = texte.split_whitespace().collect();
    let net = net
        .strip_suffix(",00")
        .or_else(|| net.strip_suffix(",0"))
        .unwrap_or(&net);
    if net.is_empty() || !net.bytes().all(|o| o.is_ascii_digit()) {
        return texte
            .split_whitespace()
            .all(|mot| cible.contains(&date_pleine(mot)));
    }
    // Un nombre se cherche entier : un montant, ou, tapé d'un seul tenant, le
    // début d'un compte ou un mot de la référence ou du libellé. Jamais la date.
    let seul = texte.split_whitespace().count() == 1;
    if seul
        && (b.lignes.iter().any(|l| l.compte.as_str().starts_with(net))
            || format!("{} {}", b.reference_piece, b.libelle)
                .split(|c: char| !c.is_alphanumeric())
                .any(|mot| mot == net))
    {
        return true;
    }
    let Ok(voulu) = net.parse::<i64>() else {
        return false;
    };
    let total = |sens| {
        b.lignes
            .iter()
            .filter(|l| l.sens == sens)
            .fold(0i64, |t, l| t.saturating_add(l.montant.unites()))
    };
    b.lignes.iter().any(|l| l.montant.unites() == voulu)
        || total(Sens::Debit) == voulu
        || total(Sens::Credit) == voulu
}

fn lire_reference(conn: &Connection, cible: &RefEcriture) -> Resultat<Option<EcritureValidee>> {
    let rang: Option<i64> = conn
        .query_row(
            "SELECT rang FROM ecriture WHERE exercice = ?1 AND journal = ?2 AND numero = ?3",
            params![
                cible.exercice.as_str(),
                cible.journal.as_str(),
                cible.numero as i64
            ],
            |r| r.get(0),
        )
        .optional()?;
    match rang {
        Some(rang) => Ok(charger(conn, rang, rang, &Suivi::default())?.pop()),
        None => Ok(None),
    }
}
