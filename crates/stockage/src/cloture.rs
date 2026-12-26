//! Contrôles avant clôture, clôture d'exercice avec report des à-nouveaux, et
//! contre-passation. Tout tient dans une transaction : rien n'est à moitié
//! fait. Aucune clôture ne se défait et rien ne s'efface.

use chrono::NaiveDate;
use compta_domaine::cloture::{Report, contre_passation, report_a_nouveaux};
use compta_domaine::livres::{Balance, Cumuls};
use compta_domaine::{
    Brouillard, Calendrier, CodeExercice, EcritureValidee, Exercice, Ligne, Montant, NumeroCompte,
    Periode, RefEcriture, Sens,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::audit::journaliser;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::Dossier;
use crate::droits::Droit;
use crate::ecritures::reprendre;
use crate::ecritures::{Remplacante, remplacante};
use crate::erreur::{Erreur, Resultat, refus};
use crate::rapprochement::{JOURNAL_A_NOUVEAUX, MARQUE_REPORT};
use crate::structure::{
    EcartHorloge, brouillards_jusqu_au, calendrier, confirmer_horloge, fermer_periode, horloge, iso,
};
use crate::suivi::Suivi;

/// Ce que vérifie un point de contrôle : l'écran en tire la ligne et le lien,
/// sans lire le message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nature {
    /// Aucun mois à clore de cette façon.
    Calendrier,
    PeriodeNonTerminee,
    Brouillards,
    BrouillardsSansDate,
    ExercicesPrecedents,
    MoisOuverts,
    ExerciceSuivant,
    /// Ouverture que le report doublerait.
    OuvertureDoublee,
    /// Bilan d'ouverture différent de la clôture précédente (article 34).
    Ouverture,
    BrouillardsANouveaux,
    Classe9,
    Comptes,
    Affectation,
    SuivantClos,
    /// Virements internes et comptes de liaison pas soldés.
    ASolder,
    /// Vérification de la chaîne des écritures.
    Chaine,
    /// Système minimal : écritures sans ventilation. Relevé par l'application,
    /// jamais bloquant.
    AVentiler,
}

/// Un point relevé avant clôture. Bloquant : la clôture sera refusée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controle {
    pub nature: Nature,
    pub bloquant: bool,
    pub message: String,
}

fn bloque(nature: Nature, message: impl Into<String>) -> Controle {
    Controle {
        nature,
        bloquant: true,
        message: message.into(),
    }
}

fn signale(nature: Nature, message: impl Into<String>) -> Controle {
    Controle {
        nature,
        bloquant: false,
        message: message.into(),
    }
}

/// Réglage du dossier (`regler_parametre`, valeur `true`) : l'entité est une
/// entreprise individuelle. La forme juridique est un texte libre : elle n'est
/// pas devinée.
pub const ENTREPRISE_INDIVIDUELLE: &str = "entreprise_individuelle";

/// Compte « Capital personnel » (p. 219 et 297 du scan officiel).
const CAPITAL_PERSONNEL: &str = "103";

/// Résultat d'une clôture d'exercice ou d'un report.
#[derive(Debug, Clone)]
pub struct Cloture {
    /// Dernier mois fermé ; absent pour un report seul.
    pub periode: Option<Periode>,
    /// Écriture d'à-nouveaux ; absente si aucun compte n'est à reprendre.
    pub a_nouveaux: Option<EcritureValidee>,
    /// Solde net des classes 6 à 8 : bénéfice positif, perte négative. Nul si
    /// l'utilisateur les a déjà soldées au compte 13.
    pub resultat: Montant,
}

fn fr(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

/// Cumuls par compte des écritures d'un exercice, ou de l'un de ses journaux.
/// Même somme en deux moitiés que la balance.
fn cumuls(conn: &Connection, exercice: &CodeExercice, journal: Option<&str>) -> Resultat<Balance> {
    let mut requete = conn.prepare(
        "SELECT l.compte, l.sens, sum(l.montant >> 32), sum(l.montant & 4294967295)
         FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang
         WHERE e.exercice = ?1 AND (?2 IS NULL OR e.journal = ?2) GROUP BY 1, 2",
    )?;
    let mut lignes = requete.query(params![exercice.as_str(), journal])?;
    let mut balance = Balance::default();
    while let Some(r) = lignes.next()? {
        let total = (i128::from(r.get::<_, i64>(2)?) << 32) + i128::from(r.get::<_, i64>(3)?);
        let total =
            Montant::new(i64::try_from(total).map_err(|_| compta_domaine::Erreur::Depassement)?);
        let c: &mut Cumuls = balance
            .0
            .entry(NumeroCompte::nouveau(&r.get::<_, String>(0)?)?)
            .or_default();
        if r.get::<_, i64>(1)? == 1 {
            c.debit = total;
        } else {
            c.credit = total;
        }
    }
    Ok(balance)
}

/// Soldes non nuls, débit moins crédit.
fn soldes(balance: &Balance) -> Resultat<Vec<(NumeroCompte, Montant)>> {
    let mut sortie = Vec::new();
    for (compte, c) in &balance.0 {
        let solde = c.solde()?;
        if solde != Montant::ZERO {
            sortie.push((compte.clone(), solde));
        }
    }
    Ok(sortie)
}

/// Sans la classe 9, que le report ne reprend pas : l'utilisateur la saisit.
fn hors_classe_9(mut soldes: Vec<(NumeroCompte, Montant)>) -> Vec<(NumeroCompte, Montant)> {
    soldes.retain(|(n, _)| !n.as_str().starts_with('9'));
    soldes
}

/// Les soldes qu'un report donne à l'exercice suivant.
fn soldes_du_report(report: &Report) -> Resultat<Vec<(NumeroCompte, Montant)>> {
    report
        .lignes
        .iter()
        .map(|l| {
            let solde = match l.sens {
                compta_domaine::Sens::Debit => l.montant,
                compta_domaine::Sens::Credit => l.montant.oppose()?,
            };
            Ok((l.compte.clone(), solde))
        })
        .collect()
}

/// Exercice demandé, avec son précédent et son suivant.
fn voisins<'a>(
    calendrier: &'a Calendrier,
    code: &CodeExercice,
) -> Resultat<(Option<&'a Exercice>, &'a Exercice, Option<&'a Exercice>)> {
    let tous = calendrier.exercices();
    let rang = tous
        .iter()
        .position(|e| e.code() == code)
        .ok_or_else(|| refus("L'exercice {} n'existe pas.", &[code]))?;
    Ok((
        rang.checked_sub(1).map(|i| &tous[i]),
        &tous[rang],
        tous.get(rang + 1),
    ))
}

pub(crate) fn clos(exercice: &Exercice) -> bool {
    exercice.periodes().iter().all(|p| p.close)
}

/// Article 34 : l'ouverture d'un exercice est la clôture du précédent.
pub(crate) fn controle_ouverture(
    conn: &Connection,
    calendrier: &Calendrier,
    code: &CodeExercice,
) -> Resultat<Option<Controle>> {
    let (Some(p), _, _) = voisins(calendrier, code)? else {
        return Ok(None);
    };
    let attendu = soldes_du_report(&report_a_nouveaux(&cumuls(conn, p.code(), None)?)?)?;
    // Rien à reporter : une ouverture saisie à la main reste le solde d'ouverture.
    if attendu.is_empty() {
        return Ok(None);
    }
    let present = hors_classe_9(soldes(&cumuls(conn, code, Some(JOURNAL_A_NOUVEAUX))?)?);
    if present == attendu {
        return Ok(None);
    }
    let remede = if present.is_empty() {
        "reportez d'abord ses à-nouveaux."
    } else {
        "corrigez en négatif les écritures saisies au journal AN (et supprimez du brouillard leurs écritures exactes), puis reportez ses à-nouveaux s'ils manquent."
    };
    Ok(Some(bloque(
        Nature::Ouverture,
        format!(
            "Le bilan d'ouverture de l'exercice {code} n'est pas le bilan de clôture de l'exercice {} (article 34) : {remede}",
            p.code()
        ),
    )))
}

/// Le résultat antérieur doit avoir été affecté par une écriture saisie : le
/// logiciel ne décide d'aucune affectation. Les écritures qui soldent les
/// classes 6 à 8 portent le résultat de l'exercice et ne comptent pas. Ne vaut
/// que pour clore : un report reste possible, le solde passe à la suite.
fn controle_affectation(conn: &Connection, code: &CodeExercice) -> Resultat<Option<Controle>> {
    let ouvert_13 = soldes(&cumuls(conn, code, Some(JOURNAL_A_NOUVEAUX))?)?
        .iter()
        .any(|(n, _)| n.as_str().starts_with("13"));
    if !ouvert_13 {
        return Ok(None);
    }
    let reste = reste_a_affecter(conn, code)?;
    Ok((reste != 0).then(|| {
        bloque(Nature::Affectation,
            "Le résultat antérieur reste au compte 13 : saisissez son affectation avant de clôturer.",
        )
    }))
}

/// Ce qui reste au 13 du résultat antérieur : toutes les écritures de
/// l'exercice, sauf celles qui soldent les classes 6 à 8. Un virement d'un
/// compte 13 à l'autre ne le change pas.
fn reste_a_affecter(conn: &Connection, code: &CodeExercice) -> Resultat<i64> {
    Ok(conn.query_row(
        "SELECT coalesce(sum(iif(l.sens = 1, l.montant, -l.montant)), 0)
         FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang
         WHERE e.exercice = ?1 AND l.compte >= '13' AND l.compte < '14'
             AND NOT EXISTS (SELECT 1 FROM ligne g WHERE g.ecriture = e.rang
                             AND g.compte >= '6' AND g.compte < '9')",
        [code.as_str()],
        |r| r.get(0),
    )?)
}

/// Les comptes 13 à solder et leurs montants (débit moins crédit), dont la
/// somme est `reste`. `None` si rien ne les désigne sûrement.
fn porteurs(
    conn: &Connection,
    code: &CodeExercice,
    ouverture: &[(NumeroCompte, Montant)],
    reste: Montant,
) -> Resultat<Option<Vec<(NumeroCompte, Montant)>>> {
    let mut requete = conn.prepare(
        "SELECT l.compte, sum(iif(l.sens = 1, l.montant, -l.montant))
         FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang
         WHERE e.exercice = ?1 AND l.compte >= '13' AND l.compte < '14'
             AND NOT EXISTS (SELECT 1 FROM ligne g WHERE g.ecriture = e.rang
                             AND g.compte >= '6' AND g.compte < '9')
         GROUP BY l.compte ORDER BY l.compte",
    )?;
    let mut soldes = Vec::new();
    let mut lignes = requete.query([code.as_str()])?;
    while let Some(r) = lignes.next()? {
        let solde = Montant::new(r.get(1)?);
        if solde != Montant::ZERO {
            soldes.push((NumeroCompte::nouveau(&r.get::<_, String>(0)?)?, solde));
        }
    }
    let sens = |m: Montant| m.unites().signum();
    let memes: Vec<_> = soldes
        .iter()
        .filter(|(_, s)| sens(*s) == sens(reste))
        .cloned()
        .collect();
    // Une ouverture avec bénéfice et perte reste telle quelle.
    let de_l_ouverture = soldes.iter().all(|(compte, solde)| {
        ouverture.iter().any(|(o, montant)| {
            o == compte
                && sens(*montant) == sens(*solde)
                && solde.unites().unsigned_abs() <= montant.unites().unsigned_abs()
        })
    });
    if memes.len() == soldes.len() || de_l_ouverture {
        return Ok(Some(soldes));
    }
    // Un seul compte du bon côté et assez garni ; les autres viennent du
    // résultat de l'exercice viré d'un compte 13 à l'autre.
    Ok(match memes.as_slice() {
        [(compte, solde)] if solde.unites().unsigned_abs() >= reste.unites().unsigned_abs() => {
            Some(vec![(compte.clone(), reste)])
        }
        _ => None,
    })
}

/// Une affectation, proposée ou saisie à la main, attend déjà au brouillard :
/// elle touche le 13 sans toucher aux classes 6 à 8.
fn affectation_au_brouillard(conn: &Connection, exercice: &Exercice) -> Resultat<bool> {
    let calendrier = calendrier(conn)?;
    let mut requete = conn.prepare("SELECT contenu FROM brouillon")?;
    let mut lignes = requete.query([])?;
    while let Some(r) = lignes.next()? {
        let Ok(b) = serde_json::from_str::<Brouillard>(&r.get::<_, String>(0)?) else {
            continue;
        };
        // Daté d'un exercice déjà clos, il s'enregistrera dans celui-ci.
        let ailleurs = b.date_valeur.is_some_and(|d| {
            d > exercice.fin()
                || (d < exercice.debut()
                    && calendrier
                        .exercices()
                        .iter()
                        .any(|x| x.contient(d) && !clos(x)))
        });
        let gestion = b
            .lignes
            .iter()
            .any(|l| l.compte.as_str().starts_with(['6', '7', '8']));
        // Un virement d'un compte 13 à l'autre aussi : il change le compte à
        // débiter.
        let sur_13 = b.lignes.iter().any(|l| l.compte.as_str().starts_with("13"));
        if b.journal != JOURNAL_A_NOUVEAUX && !ailleurs && !gestion && sur_13 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Contrôles propres au report de `code` vers l'exercice suivant.
fn controles_report(
    conn: &Connection,
    calendrier: &Calendrier,
    code: &CodeExercice,
) -> Resultat<(Vec<Controle>, Report)> {
    let (_, exercice, suivant) = voisins(calendrier, code)?;
    let balance = cumuls(conn, code, None)?;
    let report = report_a_nouveaux(&balance)?;
    let mut c = Vec::new();

    match suivant {
        None => c.push(bloque(
            Nature::ExerciceSuivant,
            "Créez l'exercice suivant : les à-nouveaux s'y enregistrent.",
        )),
        Some(s) => {
            let deja = soldes(&cumuls(conn, s.code(), Some(JOURNAL_A_NOUVEAUX))?)?;
            // Sans rien à reporter, une ouverture saisie ne double rien.
            if !report.lignes.is_empty() && !hors_classe_9(deja).is_empty() {
                // Un exercice déjà clos ne se reclôt pas : le report se refait seul.
                let remede = if clos(exercice) {
                    "corrigez-les en négatif (article 20) depuis leur fiche, supprimez du brouillard les écritures exactes, puis reportez les à-nouveaux."
                } else {
                    "corrigez-la en négatif depuis sa fiche, supprimez du brouillard l'écriture exacte, puis clôturez, le report la remplace."
                };
                c.push(bloque(Nature::OuvertureDoublee, format!(
                    "L'exercice {} porte une ouverture au journal {JOURNAL_A_NOUVEAUX} que le report doublerait : {remede}",
                    s.code()
                )));
            }
        }
    }

    c.extend(controle_ouverture(conn, calendrier, code)?);

    // Un brouillard d'à-nouveaux en attente doublerait le report une fois validé.
    if let Some(s) = suivant {
        let attend: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM brouillon
             WHERE json_extract(contenu, '$.journal') = ?1
                 AND coalesce(json_extract(contenu, '$.date_valeur'), ?2)
                     BETWEEN ?2 AND ?3)",
            params![JOURNAL_A_NOUVEAUX, iso(s.debut()), iso(s.fin())],
            |r| r.get(0),
        )?;
        if attend {
            c.push(bloque(Nature::BrouillardsANouveaux, format!(
                "Des brouillards du journal {JOURNAL_A_NOUVEAUX} attendent dans l'exercice {} : supprimez-les.",
                s.code()
            )));
        }
    }

    if report.classe_9_desequilibree {
        c.push(bloque(
            Nature::Classe9,
            "Les comptes de la classe 9 ne s'équilibrent pas.",
        ));
    } else if !report.non_repris.is_empty() {
        c.push(signale(
            Nature::Classe9,
            "Les soldes de la classe 9 ne sont pas reportés : saisissez-les si nécessaire.",
        ));
    }

    // Choix du logiciel : ces comptes n'ont aucun poste au bilan. Des fonds
    // peuvent être en route : signalé, jamais bloquant.
    let mut non_soldes = conn.prepare_cached(
        "SELECT l.compte FROM ecriture e CROSS JOIN ligne l ON l.ecriture = e.rang
         WHERE e.exercice = ?1
             AND (l.compte LIKE '585%' OR l.compte LIKE '588%' OR l.compte LIKE '186%'
                 OR l.compte LIKE '187%' OR l.compte LIKE '188%')
         GROUP BY l.compte
         HAVING sum(iif(l.sens = 1, l.montant, -l.montant)) <> 0
         ORDER BY l.compte",
    )?;
    let comptes: Vec<String> = non_soldes
        .query_map(params![code.as_str()], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    if !comptes.is_empty() {
        c.push(signale(
            Nature::ASolder,
            format!(
                "Comptes à solder avant la clôture, sans poste au bilan : {}. Choix du logiciel, \
                 non cité par le texte officiel.",
                comptes.join(", ")
            ),
        ));
    }

    let mut etat = conn.prepare_cached(
        "SELECT ferme,
             EXISTS (SELECT 1 FROM compte WHERE numero > ?1 AND numero < ?1 || ':')
         FROM compte WHERE numero = ?1",
    )?;
    for l in &report.lignes {
        let numero = l.compte.as_str();
        match etat
            .query_row([numero], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
        {
            None => c.push(bloque(Nature::Comptes, format!("Compte absent du plan : {numero}."))),
            Some((true, _)) => c.push(bloque(Nature::Comptes, format!(
                "Le compte {numero} est fermé mais garde un solde à reporter : rouvrez-le ou soldez-le."
            ))),
            Some((_, true)) => c.push(bloque(Nature::Comptes, format!(
                "Le compte {numero} a des subdivisions : le report ne peut pas l'imputer."
            ))),
            Some((false, false)) => {}
        }
    }
    Ok((c, report))
}

/// Contrôles de la clôture d'exercice : calendrier, brouillards, puis report.
fn controles_exercice(
    conn: &Connection,
    code: &CodeExercice,
    aujourd_hui: NaiveDate,
) -> Resultat<(Vec<Controle>, Report)> {
    let calendrier = calendrier(conn)?;
    let (_, exercice, suivant) = voisins(&calendrier, code)?;
    if clos(exercice) {
        return Err(refus(
            "L'exercice {} est déjà clos : une clôture ne se refait ni ne se défait.",
            &[code],
        ));
    }
    let mut c = Vec::new();
    if calendrier.exercice_a_clore().map(Exercice::code) != Some(code) {
        c.push(bloque(
            Nature::ExercicesPrecedents,
            "Clôturez d'abord les exercices précédents.",
        ));
    }
    let ouvertes = exercice.periodes().iter().filter(|p| !p.close).count();
    if ouvertes > 1 {
        c.push(bloque(
            Nature::MoisOuverts,
            "Clôturez d'abord les mois qui précèdent le dernier mois de l'exercice.",
        ));
    }
    if exercice.fin() >= aujourd_hui {
        c.push(bloque(
            Nature::PeriodeNonTerminee,
            format!(
                "L'exercice qui finit le {} n'est pas terminé.",
                fr(exercice.fin())
            ),
        ));
    }
    if brouillards_jusqu_au(conn, exercice.fin())? {
        c.push(bloque(
            Nature::Brouillards,
            format!(
                "Des brouillards sont datés au plus tard du {} : validez-les ou supprimez-les.",
                fr(exercice.fin())
            ),
        ));
    }
    let sans_date: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM brouillon
         WHERE json_extract(contenu, '$.date_valeur') IS NULL)",
        [],
        |r| r.get(0),
    )?;
    if sans_date {
        c.push(signale(
            Nature::BrouillardsSansDate,
            "Des brouillards n'ont pas de date de valeur.",
        ));
    }
    let (autres, report) = controles_report(conn, &calendrier, code)?;
    c.extend(autres);
    c.extend(controle_affectation(conn, code)?);
    if let Some(s) = suivant
        && s.periodes_closes() > 0
    {
        c.push(bloque(
            Nature::SuivantClos,
            "L'exercice suivant a déjà des périodes closes.",
        ));
    }
    Ok((c, report))
}

fn refuser_si_bloque(geste: &str, controles: &[Controle]) -> Resultat<()> {
    let motifs: Vec<&str> = controles
        .iter()
        .filter(|c| c.bloquant)
        .map(|c| c.message.as_str())
        .collect();
    if motifs.is_empty() {
        Ok(())
    } else {
        Err(refus("{} {}", &[&geste, &motifs.join(" ")]))
    }
}

/// Valide l'écriture d'à-nouveaux au premier jour de l'exercice suivant.
fn passer_report(
    tx: &Connection,
    auteur: &str,
    code: &CodeExercice,
    report: &Report,
    valider: &mut dyn FnMut(&[Brouillard]) -> Resultat<Vec<EcritureValidee>>,
) -> Resultat<Option<EcritureValidee>> {
    if report.lignes.is_empty() {
        return Ok(None);
    }
    let calendrier = calendrier(tx)?;
    let (_, _, suivant) = voisins(&calendrier, code)?;
    let suivant = suivant.ok_or_else(|| refus("Créez l'exercice suivant.", &[]))?;
    let existe: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM journal WHERE code = ?1)",
        [JOURNAL_A_NOUVEAUX],
        |r| r.get(0),
    )?;
    if !existe {
        tx.execute(
            "INSERT INTO journal VALUES (?1, 'À-nouveaux')",
            [JOURNAL_A_NOUVEAUX],
        )?;
        journaliser(
            tx,
            auteur,
            ("journal", JOURNAL_A_NOUVEAUX, "enregistrement"),
            None,
            Some(json!({ "libelle": "À-nouveaux" })),
        )?;
    }
    let ecriture = valider(&[Brouillard {
        journal: JOURNAL_A_NOUVEAUX.into(),
        date_valeur: Some(suivant.debut()),
        reference_piece: format!("AN-{}", suivant.code()),
        libelle: format!("À-nouveaux de l'exercice {code}"),
        origine: format!("report à-nouveau de l'exercice {code}"),
        auteur: String::new(),
        lignes: report.lignes.clone(),
    }])?
    .pop()
    .ok_or_else(|| refus("À-nouveaux non enregistrés.", &[]))?;
    // Un exercice suivant entièrement clos les repousserait plus loin.
    if ecriture.donnees().exercice != *suivant.code() {
        return Err(refus(
            "L'exercice {} n'a plus de période ouverte pour les à-nouveaux.",
            &[suivant.code()],
        ));
    }
    journaliser(
        tx,
        auteur,
        ("ecriture", &ecriture.rang().to_string(), MARQUE_REPORT),
        None,
        Some(json!({ "exercice_reporte": code.as_str() })),
    )?;
    Ok(Some(ecriture))
}

impl Dossier {
    /// Ce qui empêche ou mérite d'être vu avant la prochaine clôture mensuelle
    /// ([`Dossier::clore_periode`]).
    pub fn controles_cloture_mensuelle(
        &self,
        acteur: &Utilisateur,
        aujourd_hui: NaiveDate,
    ) -> Resultat<Vec<Controle>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let aujourd_hui = horloge(aujourd_hui);
        let mut calendrier = calendrier(&self.conn)?;
        let periode = match calendrier.clore_periode_suivante() {
            Ok(periode) => periode,
            Err(e) => return Ok(vec![bloque(Nature::Calendrier, e.to_string())]),
        };
        let mut c = Vec::new();
        if periode.fin >= aujourd_hui {
            c.push(bloque(
                Nature::PeriodeNonTerminee,
                format!(
                    "La période qui finit le {} n'est pas terminée.",
                    fr(periode.fin)
                ),
            ));
        }
        if brouillards_jusqu_au(&self.conn, periode.fin)? {
            c.push(bloque(
                Nature::Brouillards,
                format!(
                    "Des brouillards sont datés au plus tard du {} : validez-les ou supprimez-les.",
                    fr(periode.fin)
                ),
            ));
        }
        Ok(c)
    }

    /// Ce qui empêche ou mérite d'être vu avant de clore l'exercice `code`,
    /// vérification de la chaîne comprise.
    pub fn controles_cloture_exercice(
        &self,
        acteur: &Utilisateur,
        code: &CodeExercice,
        aujourd_hui: NaiveDate,
    ) -> Resultat<Vec<Controle>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let tx = self.conn.unchecked_transaction()?;
        let (mut c, _) = controles_exercice(&tx, code, horloge(aujourd_hui))?;
        match reprendre(&tx, &Suivi::default()) {
            Ok(_) => {}
            Err(Erreur::Annule) => return Err(Erreur::Annule),
            Err(e) => c.push(bloque(Nature::Chaine, e.to_string())),
        }
        Ok(c)
    }

    /// Ce qui ferait refuser le report des à-nouveaux de `code`, sans rien écrire.
    pub fn controles_report_a_nouveaux(
        &self,
        acteur: &Utilisateur,
        code: &CodeExercice,
    ) -> Resultat<Vec<Controle>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let tx = self.conn.unchecked_transaction()?;
        let calendrier = calendrier(&tx)?;
        let (mut c, _) = controles_report(&tx, &calendrier, code)?;
        // Le report refuse une chaîne rompue : l'annoncer d'avance.
        match reprendre(&tx, &Suivi::default()) {
            Ok(_) => {}
            Err(Erreur::Annule) => return Err(Erreur::Annule),
            Err(e) => c.push(bloque(Nature::Chaine, e.to_string())),
        }
        Ok(c)
    }

    /// Clôture d'exercice complète, en une transaction : contrôles, à-nouveaux
    /// au premier jour de l'exercice suivant, fermeture du dernier mois. Le
    /// résultat reste au compte 131 ou 139 : son affectation se saisit. Aucune
    /// écriture n'est passée dans l'exercice clos.
    pub fn cloturer_exercice(
        &mut self,
        acteur: &Utilisateur,
        code: &CodeExercice,
        aujourd_hui: NaiveDate,
        suivi: &Suivi<'_>,
    ) -> Resultat<Cloture> {
        self.clore_l_exercice(acteur, code, aujourd_hui, None, suivi)
    }

    /// [`Dossier::cloturer_exercice`] pour l'application, avec l'écart d'horloge
    /// confirmé à l'écran (voir [`Dossier::clore_periode_confirmee`]).
    pub fn cloturer_exercice_confirme(
        &mut self,
        acteur: &Utilisateur,
        code: &CodeExercice,
        aujourd_hui: NaiveDate,
        confirme: Option<EcartHorloge>,
        suivi: &Suivi<'_>,
    ) -> Resultat<Cloture> {
        self.clore_l_exercice(acteur, code, aujourd_hui, Some(confirme), suivi)
    }

    /// `confirmation` absente : l'écart d'horloge n'est pas contrôlé.
    fn clore_l_exercice(
        &mut self,
        acteur: &Utilisateur,
        code: &CodeExercice,
        aujourd_hui: NaiveDate,
        confirmation: Option<Option<EcartHorloge>>,
        suivi: &Suivi<'_>,
    ) -> Resultat<Cloture> {
        let aujourd_hui = horloge(aujourd_hui);
        self.importer_dans(acteur, suivi, |tx, auteur, valider| {
            exiger(tx, acteur, Droit::Cloturer)?;
            // Avant les à-nouveaux, qui s'inscrivent eux aussi à l'audit.
            if let Some(confirme) = confirmation {
                confirmer_horloge(tx, auteur, aujourd_hui, confirme, Some(code))?;
            }
            // Toute la chaîne, dans la transaction : les à-nouveaux en sortent.
            reprendre(tx, suivi)?;
            let (controles, report) = controles_exercice(tx, code, aujourd_hui)?;
            refuser_si_bloque("Clôture refusée.", &controles)?;
            let a_nouveaux = passer_report(tx, auteur, code, &report, valider)?;
            crate::coupure("apres_a_nouveaux");
            let periode = fermer_periode(tx, auteur, aujourd_hui, true)?;
            Ok(Cloture {
                periode: Some(periode),
                a_nouveaux,
                resultat: report.resultat,
            })
        })
    }

    /// À-nouveaux d'un exercice déjà clos sans eux. Refusé s'ils sont déjà là.
    pub fn reporter_a_nouveaux(
        &mut self,
        acteur: &Utilisateur,
        code: &CodeExercice,
        suivi: &Suivi<'_>,
    ) -> Resultat<Cloture> {
        self.importer_dans(acteur, suivi, |tx, auteur, valider| {
            exiger(tx, acteur, Droit::Cloturer)?;
            reprendre(tx, suivi)?;
            let calendrier = calendrier(tx)?;
            if !clos(voisins(&calendrier, code)?.1) {
                return Err(refus("L'exercice {} n'est pas clos.", &[code]));
            }
            let (controles, report) = controles_report(tx, &calendrier, code)?;
            refuser_si_bloque("Report refusé.", &controles)?;
            Ok(Cloture {
                periode: None,
                a_nouveaux: passer_report(tx, auteur, code, &report, valider)?,
                resultat: report.resultat,
            })
        })
    }

    /// Entreprise individuelle : l'écriture qui vire au compte 103 le résultat
    /// resté au 131 ou au 139 à l'ouverture de l'exercice `code`. **Rien n'est
    /// écrit** : l'utilisateur la relit puis la valide lui-même. `None` hors
    /// entreprise individuelle, sans résultat à affecter, ou si elle attend
    /// déjà au brouillard. Choix du logiciel (compte 103 d'après la p. 297).
    pub fn affectation_proposee(
        &self,
        acteur: &Utilisateur,
        code: &CodeExercice,
    ) -> Resultat<Option<Brouillard>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        if self.parametre(ENTREPRISE_INDIVIDUELLE)? != Some(json!(true)) {
            return Ok(None);
        }
        let tx = self.conn.unchecked_transaction()?;
        let calendrier = calendrier(&tx)?;
        let exercice = voisins(&calendrier, code)?.1;
        let mut ouverture = soldes(&cumuls(&tx, code, Some(JOURNAL_A_NOUVEAUX))?)?;
        ouverture.retain(|(n, _)| n.as_str().starts_with("13"));
        let reste = Montant::new(reste_a_affecter(&tx, code)?);
        if clos(exercice) || ouverture.is_empty() || reste == Montant::ZERO {
            return Ok(None);
        }
        let origine = format!("affectation du résultat proposée, exercice {code}");
        if affectation_au_brouillard(&tx, exercice)? {
            return Ok(None);
        }
        let ligne = |compte: &str, solde: Montant| -> Resultat<Ligne> {
            // `solde` : montant à passer, au débit s'il est positif.
            let (sens, montant) = if solde > Montant::ZERO {
                (Sens::Debit, solde)
            } else {
                (Sens::Credit, solde.oppose()?)
            };
            Ok(Ligne::new(NumeroCompte::nouveau(compte)?, sens, montant))
        };
        // Débiter les comptes 13 qui portent le solde aujourd'hui : le résultat
        // peut avoir été viré au 130 ou au 1301.
        let restes = porteurs(&tx, code, &ouverture, reste)?.ok_or_else(|| {
            refus(
                "Les comptes 13 ne disent pas lequel porte le résultat à affecter : saisissez l'affectation à la main.",
                &[],
            )
        })?;
        let mut lignes = Vec::new();
        for (compte, solde) in &restes {
            lignes.push(ligne(compte.as_str(), solde.oppose()?)?);
        }
        let capital = reste;
        if lignes.is_empty() {
            return Ok(None);
        }
        if capital != Montant::ZERO {
            let utilisable: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM compte WHERE numero = ?1 AND ferme = 0)
                     AND NOT EXISTS (SELECT 1 FROM compte
                                     WHERE numero > ?1 AND numero < ?1 || ':')",
                [CAPITAL_PERSONNEL],
                |r| r.get(0),
            )?;
            if !utilisable {
                return Err(refus(
                    "Le compte {} est fermé ou subdivisé : saisissez l'affectation à la main.",
                    &[&CAPITAL_PERSONNEL],
                ));
            }
            lignes.push(ligne(CAPITAL_PERSONNEL, capital)?);
        }
        Ok(Some(Brouillard {
            journal: "OD".into(),
            date_valeur: Some(exercice.debut()),
            reference_piece: format!("AFF-{code}"),
            libelle: "Affectation du résultat au capital personnel".into(),
            origine,
            auteur: String::new(),
            lignes,
        }))
    }

    /// Contre-passe, au premier jour de l'exercice suivant, l'écriture de
    /// régularisation désignée d'un exercice clos (SYSCOHADA : contre-passation
    /// à la réouverture). Sens inversés ; une erreur se corrige autrement
    /// ([`Dossier::corriger`], article 20).
    pub fn extourner(
        &mut self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
        reference_piece: &str,
        libelle: &str,
        suivi: &Suivi<'_>,
    ) -> Resultat<EcritureValidee> {
        let origine = format!(
            "extourne de {} n° {} de l'exercice {}",
            cible.journal, cible.numero, cible.exercice
        );
        let ecriture = self.ecriture(acteur, cible)?.ok_or_else(|| {
            refus(
                "Écriture introuvable : {} {}.",
                &[&cible.journal, &cible.numero],
            )
        })?;
        if cible.journal.as_str() == JOURNAL_A_NOUVEAUX || ecriture.est_correction() {
            return Err(refus(
                "Ni un à-nouveau ni une correction ne s'extournent.",
                &[],
            ));
        }
        self.importer_dans(acteur, suivi, |tx, _, valider| {
            let calendrier = calendrier(tx)?;
            let (_, exercice, suivant) = voisins(&calendrier, &cible.exercice)?;
            let (true, Some(suivant)) = (clos(exercice), suivant) else {
                return Err(refus(
                    "L'extourne se passe après la clôture de l'exercice {}, dans le suivant.",
                    &[&cible.exercice],
                ));
            };
            // Corrigée en négatif : plus rien à contre-passer. Une extourne
            // elle-même corrigée se refait, sauf si une écriture exacte la
            // remplace.
            let vivante = |e: &str| {
                format!(
                    "NOT EXISTS (SELECT 1 FROM ecriture c JOIN ligne l ON l.ecriture = c.rang
                     WHERE c.exercice = {e}.exercice AND c.journal = {e}.journal
                         AND l.corrige_numero = {e}.numero)"
                )
            };
            let corrigee: bool = tx.query_row(
                &format!(
                    "SELECT NOT {} FROM ecriture x
                     WHERE x.exercice = ?1 AND x.journal = ?2 AND x.numero = ?3",
                    vivante("x")
                ),
                params![
                    cible.exercice.as_str(),
                    cible.journal.as_str(),
                    cible.numero as i64
                ],
                |r| r.get(0),
            )?;
            if corrigee {
                return Err(refus("Cette écriture a été corrigée en négatif.", &[]));
            }
            let deja: bool = tx.query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM ecriture x WHERE x.exercice = ?1
                         AND x.origine = ?2 AND {})",
                    vivante("x")
                ),
                [suivant.code().as_str(), origine.as_str()],
                |r| r.get(0),
            )?;
            if deja {
                return Err(refus("Cette écriture est déjà extournée.", &[]));
            }
            let extournes = tx
                .prepare("SELECT rang FROM ecriture WHERE exercice = ?1 AND origine = ?2")?
                .query_map([suivant.code().as_str(), origine.as_str()], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<i64>>>()?;
            for rang in extournes {
                match remplacante(tx, rang)? {
                    Remplacante::Aucune => {}
                    Remplacante::Brouillard => {
                        return Err(refus(
                            "Son extourne a été corrigée et l'écriture exacte attend au brouillard : validez-la, ou supprimez-la pour extourner de nouveau.",
                            &[],
                        ));
                    }
                    Remplacante::Ecriture => {
                        return Err(refus("Cette écriture est déjà extournée.", &[]));
                    }
                }
            }
            let inverse = valider(&[Brouillard {
                journal: cible.journal.to_string(),
                date_valeur: Some(suivant.debut()),
                reference_piece: reference_piece.into(),
                libelle: libelle.into(),
                origine: origine.clone(),
                auteur: String::new(),
                lignes: contre_passation(ecriture.lignes()),
            }])?
            .pop()
            .ok_or_else(|| refus("Extourne non enregistrée.", &[]))?;
            // Plus loin, elle échapperait au contrôle de double extourne.
            if inverse.donnees().exercice != *suivant.code() {
                return Err(refus(
                    "L'exercice {} n'a plus de période ouverte pour l'extourne.",
                    &[suivant.code()],
                ));
            }
            Ok(inverse)
        })
    }
}
