//! Lettrage, balance âgée et rapprochement bancaire. Le domaine calcule ; ici
//! on lit les lignes validées et l'on garde lettrages, relevés et pointages
//! dans leurs tables, sans toucher aux écritures.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use compta_domaine::balance_agee::{LigneAgee, SoldeAge, balance_agee};
use compta_domaine::lettrage::{IdLigne, LigneTiers, Propositions, proposer, signe, solde_exact};
use compta_domaine::message::MessageCompose;
use compta_domaine::rapprochement::{
    Element, EtatRapprochement, IdElement, Releve, etat, pointable,
};
use compta_domaine::{EcritureValidee, Empreinte, Montant, NumeroCompte, Sens};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::audit::{journaliser, maintenant};
use crate::cloture::clos;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};
use crate::import::empreinte_fichier;
use crate::structure::{calendrier, date, iso};

/// Code du journal des à-nouveaux : convention du logiciel. Passé le premier
/// exercice du dossier, ses écritures reportent un détail déjà là : les compter
/// doublerait les soldes, et la ligne d'origine garde sa date.
pub const JOURNAL_A_NOUVEAUX: &str = "AN";

/// Action d'audit qui marque une écriture comme report d'à-nouveaux : seuls la
/// clôture et le report la posent. Une ouverture saisie à la main n'en a pas et
/// reste un solde d'ouverture, quoi qu'on ajoute avant elle.
pub(crate) const MARQUE_REPORT: &str = "report_a_nouveaux";

/// Rangs des reports et des corrections en négatif qui les annulent.
pub(crate) const REPORTS: &str = "WITH m AS (
        SELECT r.rang, r.exercice, r.journal, r.numero
        FROM audit a CROSS JOIN ecriture r ON r.rang = CAST(a.entite_id AS INTEGER)
        WHERE a.entite = 'ecriture' AND a.action = 'report_a_nouveaux')
    SELECT rang FROM m
    UNION ALL
    SELECT c.rang FROM m
        CROSS JOIN ecriture c ON c.exercice = m.exercice AND c.journal = m.journal
        CROSS JOIN ligne k ON k.ecriture = c.rang AND k.corrige_numero = m.numero";

/// Écriture désignée comme son numéro la désigne : exercice, journal, numéro.
type Cible = (String, String, i64);

/// Écritures inscrites en négatif (article 20), avec la date de l'inscription.
fn corrections(conn: &Connection) -> Resultat<BTreeMap<Cible, NaiveDate>> {
    let mut requete = conn.prepare(
        "SELECT DISTINCT e.exercice, e.journal, l.corrige_numero, e.date_enregistrement
         FROM ligne l JOIN ecriture e ON e.rang = l.ecriture
         WHERE l.corrige_numero IS NOT NULL",
    )?;
    let mut curseur = requete.query([])?;
    let mut sortie = BTreeMap::new();
    while let Some(r) = curseur.next()? {
        sortie.insert(
            (r.get(0)?, r.get(1)?, r.get(2)?),
            date(&r.get::<_, String>(3)?)?,
        );
    }
    Ok(sortie)
}

/// Une correction défait les lettrages et les pointages de l'écriture corrigée,
/// dans la transaction qui l'enregistre.
pub(crate) fn neutraliser(
    conn: &Connection,
    correction: &EcritureValidee,
    auteur: &str,
) -> Resultat<()> {
    let d = correction.donnees();
    let mut numeros: Vec<i64> = d
        .lignes
        .iter()
        .filter_map(|l| l.corrige.as_ref().map(|r| r.numero as i64))
        .collect();
    numeros.dedup();
    for numero in numeros {
        for (table, lien) in [
            (
                "lettrage",
                "SELECT t.lettrage FROM lettrage_ligne t JOIN ecriture e ON e.rang = t.ecriture
                 WHERE t.actif = 1",
            ),
            (
                "pointage",
                "SELECT t.pointage FROM pointage_element t JOIN ecriture e ON e.rang = t.piece
                 WHERE t.actif = 1 AND t.cote = 1",
            ),
        ] {
            let ids = conn
                .prepare(&format!(
                    "{lien} AND e.exercice = ?1 AND e.journal = ?2 AND e.numero = ?3"
                ))?
                .query_map(
                    params![d.exercice.as_str(), d.journal.as_str(), numero],
                    |r| r.get::<_, i64>(0),
                )?
                .collect::<rusqlite::Result<BTreeSet<_>>>()?;
            for id in ids {
                annuler_dans(conn, auteur, table, id)?;
            }
        }
    }
    Ok(())
}

fn annuler_dans(conn: &Connection, auteur: &str, table: &str, id: i64) -> Resultat<bool> {
    let n = conn.execute(
        &format!(
            "UPDATE {table} SET annule_le = ?1, annule_par = ?2
             WHERE id = ?3 AND annule_le IS NULL"
        ),
        params![maintenant(), auteur, id],
    )?;
    if n > 0 {
        journaliser(
            conn,
            auteur,
            (table, &id.to_string(), "annulation"),
            None,
            None,
        )?;
    }
    Ok(n > 0)
}

/// Une ligne lue, et la date à partir de laquelle une correction la neutralise
/// (sa propre date si elle est elle-même la correction).
struct Lue {
    ligne: LigneAgee,
    neutralisee_le: Option<NaiveDate>,
}

/// L'empreinte d'un relevé ignore la marque UTF-8 et les fins de ligne : le même
/// fichier réenregistré reste le même.
fn empreinte_releve(contenu: &[u8]) -> Empreinte {
    let corps = contenu.strip_prefix(b"\xef\xbb\xbf").unwrap_or(contenu);
    let mut net: Vec<u8> = corps.iter().copied().filter(|&b| b != b'\r').collect();
    while net.last() == Some(&b'\n') {
        net.pop();
    }
    empreinte_fichier(&net)
}

/// Un relevé de ce compte, non retiré, a les mêmes soldes et les mêmes lignes
/// (date, montant, libellé aux espaces près). La référence dépend de la colonne
/// choisie : elle ne compte pas.
fn contenu_deja_la(conn: &Connection, compte: &str, releve: &Releve) -> Resultat<bool> {
    let net = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lues: Vec<(String, i64, String)> = releve
        .lignes
        .iter()
        .map(|l| (iso(l.date), l.montant.unites(), net(&l.libelle)))
        .collect();
    lues.sort();
    let mut memes = conn.prepare(
        "SELECT id FROM releve
         WHERE compte = ?1 AND annule_le IS NULL AND ouverture = ?2 AND cloture = ?3",
    )?;
    let ids = memes
        .query_map(
            params![compte, releve.ouverture.unites(), releve.cloture.unites()],
            |r| r.get::<_, i64>(0),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        // La ligne 0 est le solde d'ouverture ajouté au premier relevé.
        let mut requete = conn.prepare(
            "SELECT date, montant, libelle FROM releve_ligne WHERE releve = ?1 AND ordre > 0",
        )?;
        let mut gardees = requete
            .query_map([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    net(&r.get::<_, String>(2)?),
                ))
            })?
            .collect::<rusqlite::Result<Vec<(String, i64, String)>>>()?;
        gardees.sort();
        if gardees == lues {
            return Ok(true);
        }
    }
    Ok(false)
}

fn numero(texte: String) -> Resultat<NumeroCompte> {
    Ok(NumeroCompte::nouveau(&texte)?)
}

/// Lignes validées dont le compte commence par `prefixe`, avec leur lettrage,
/// à-nouveaux de report écartés.
fn lignes(conn: &Connection, prefixe: &str) -> Resultat<Vec<Lue>> {
    let corrigees = corrections(conn)?;
    let mut requete = conn.prepare(&format!(
        "SELECT l.ecriture, l.ordre, e.date_enregistrement, e.date_valeur, e.reference_piece,
             e.libelle, l.compte, l.sens, l.montant,
             (SELECT t.lettrage FROM lettrage_ligne t
              WHERE t.ecriture = l.ecriture AND t.ordre = l.ordre AND t.actif = 1),
             e.exercice, e.journal, e.numero, l.corrige_numero IS NOT NULL
         FROM ligne l JOIN ecriture e ON e.rang = l.ecriture
         WHERE l.compte >= ?1 AND l.compte < ?1 || ':'
             AND NOT (e.journal = ?2 AND l.ecriture IN ({REPORTS}))
         ORDER BY e.date_valeur, l.ecriture, l.ordre",
    ))?;
    let mut curseur = requete.query([prefixe, JOURNAL_A_NOUVEAUX])?;
    let mut sortie = Vec::new();
    while let Some(r) = curseur.next()? {
        let sens = if r.get::<_, i64>(7)? == 1 {
            Sens::Debit
        } else {
            Sens::Credit
        };
        let enregistrement = date(&r.get::<_, String>(2)?)?;
        let valeur = date(&r.get::<_, String>(3)?)?;
        let journal: String = r.get(11)?;
        let neutralisee_le = if r.get(13)? {
            Some(enregistrement)
        } else {
            corrigees
                .get(&(r.get(10)?, journal.clone(), r.get(12)?))
                .copied()
        };
        sortie.push(Lue {
            neutralisee_le,
            ligne: LigneAgee {
                compte: numero(r.get(6)?)?,
                lettrage: r.get(9)?,
                ligne: LigneTiers {
                    id: IdLigne {
                        rang: r.get::<_, i64>(0)? as u64,
                        ordre: r.get(1)?,
                    },
                    // Date d'arrêté : un à-nouveau, saisi après coup, vaut à
                    // sa date de valeur.
                    date_enregistrement: if journal == JOURNAL_A_NOUVEAUX {
                        valeur
                    } else {
                        enregistrement
                    },
                    date_valeur: valeur,
                    reference: r.get(4)?,
                    libelle: r.get(5)?,
                    solde: signe(sens, Montant::new(r.get(8)?))?,
                },
            },
        });
    }
    Ok(sortie)
}

/// Comptes qui commencent par `prefixe` et portent, au journal AN, une ouverture
/// saisie à la main (non corrigée) après un exercice où ils ont mouvementé :
/// elle s'ajoute à ces écritures au lieu de les reporter.
fn ouvertures_doublees(
    conn: &Connection,
    prefixe: &str,
    arrete: NaiveDate,
) -> Resultat<Vec<String>> {
    let mut requete = conn.prepare(&format!(
        "SELECT DISTINCT l.compte
         FROM ecriture e JOIN ligne l ON l.ecriture = e.rang
             JOIN exercice x ON x.code = e.exercice
         WHERE e.journal = ?1 AND l.ecriture NOT IN ({REPORTS}) AND x.debut <= ?2
             AND l.compte >= ?3 AND l.compte < ?3 || ':'
             AND EXISTS (SELECT 1 FROM ligne m JOIN ecriture f ON f.rang = m.ecriture
                             JOIN exercice y ON y.code = f.exercice
                         WHERE m.compte = l.compte AND y.debut < x.debut)
         GROUP BY e.exercice, l.compte
         HAVING sum(iif(l.sens = 1, l.montant, -l.montant)) <> 0"
    ))?;
    let comptes = requete
        .query_map(params![JOURNAL_A_NOUVEAUX, iso(arrete), prefixe], |r| {
            r.get(0)
        })?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(comptes)
}

fn anomalie_d_ouverture() -> MessageCompose {
    MessageCompose::new(
        "Une ouverture saisie au journal AN s'ajoute aux écritures d'un exercice antérieur : le solde peut être compté deux fois. Corrigez-la en négatif ; le report de la clôture la remplace.",
        &[],
    )
}

fn lignes_du_compte(conn: &Connection, compte: &NumeroCompte) -> Resultat<Vec<Lue>> {
    let mut l = lignes(conn, compte.as_str())?;
    l.retain(|l| l.ligne.compte == *compte);
    Ok(l)
}

/// Les deux côtés d'un compte de banque, avec leurs pointages.
fn elements(conn: &Connection, compte: &NumeroCompte) -> Resultat<Vec<Element>> {
    let pointage = |cote: i64, piece: i64, ordre: u32| -> Resultat<Option<i64>> {
        Ok(conn
            .prepare_cached(
                "SELECT pointage FROM pointage_element
                 WHERE cote = ?1 AND piece = ?2 AND ordre = ?3 AND actif = 1",
            )?
            .query_row(params![cote, piece, ordre], |r| r.get(0))
            .optional()?)
    };
    let mut sortie = Vec::new();
    for Lue { ligne: l, .. } in lignes_du_compte(conn, compte)? {
        let id = l.ligne.id;
        sortie.push(Element {
            pointage: pointage(1, id.rang as i64, id.ordre)?,
            id: IdElement::Livres(id),
            date: l.ligne.date_enregistrement,
            libelle: l.ligne.libelle,
            reference: l.ligne.reference,
            montant: l.ligne.solde,
        });
    }
    let mut requete = conn.prepare(
        "SELECT l.releve, l.ordre, l.date, l.libelle, l.reference, l.montant
         FROM releve_ligne l JOIN releve r ON r.id = l.releve
         WHERE r.compte = ?1 AND r.annule_le IS NULL ORDER BY l.releve, l.ordre",
    )?;
    let mut curseur = requete.query([compte.as_str()])?;
    while let Some(r) = curseur.next()? {
        let (releve, ordre): (i64, u32) = (r.get(0)?, r.get(1)?);
        sortie.push(Element {
            id: IdElement::Banque { releve, ordre },
            date: date(&r.get::<_, String>(2)?)?,
            libelle: r.get(3)?,
            reference: r.get(4)?,
            montant: Montant::new(r.get(5)?),
            pointage: pointage(2, releve, ordre)?,
        });
    }
    Ok(sortie)
}

fn cle_lecture(compte: &NumeroCompte) -> String {
    format!("releve_lecture_{}", compte.as_str())
}

fn lettrer_dans(
    tx: &Connection,
    auteur: &str,
    compte: &NumeroCompte,
    ids: &[IdLigne],
) -> Resultat<i64> {
    if !["40", "41"].iter().any(|p| compte.as_str().starts_with(p)) {
        return Err(refus("Seuls les comptes 40 et 41 se lettrent.", &[]));
    }
    let toutes = lignes_du_compte(tx, compte)?;
    let mut choisies = Vec::new();
    for id in ids {
        let Some(l) = toutes.iter().find(|l| {
            l.neutralisee_le.is_none() && l.ligne.ligne.id == *id && l.ligne.lettrage.is_none()
        }) else {
            return Err(refus(
                "Une ligne est déjà lettrée ou n'est pas de ce compte.",
                &[],
            ));
        };
        choisies.push(&l.ligne.ligne);
    }
    if !solde_exact(&choisies)? {
        return Err(refus(
            "Un lettrage réunit au moins deux lignes différentes qui se soldent exactement.",
            &[],
        ));
    }
    tx.execute(
        "INSERT INTO lettrage (compte, cree_le, cree_par) VALUES (?1, ?2, ?3)",
        params![compte.as_str(), maintenant(), auteur],
    )?;
    let lettrage = tx.last_insert_rowid();
    for id in ids {
        tx.execute(
            "INSERT INTO lettrage_ligne VALUES (?1, ?2, ?3, 1)",
            params![lettrage, id.rang as i64, id.ordre],
        )?;
    }
    let lignes: Vec<_> = ids.iter().map(|i| json!([i.rang, i.ordre])).collect();
    journaliser(
        tx,
        auteur,
        ("lettrage", &lettrage.to_string(), "creation"),
        None,
        Some(json!({ "compte": compte.as_str(), "lignes": lignes })),
    )?;
    Ok(lettrage)
}

impl Dossier {
    /// Les lignes d'un compte de tiers, avec leur lettrage ; une ligne corrigée
    /// et sa correction (article 20) n'y sont plus.
    pub fn lignes_a_lettrer(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
    ) -> Resultat<Vec<LigneAgee>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        Ok(lignes_du_compte(&self.conn, compte)?
            .into_iter()
            .filter(|l| l.neutralisee_le.is_none())
            .map(|l| l.ligne)
            .collect())
    }

    /// Lettrages à confirmer un par un ; rien n'est écrit.
    pub fn proposer_lettrages(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
    ) -> Resultat<Propositions> {
        let libres: Vec<LigneTiers> = self
            .lignes_a_lettrer(acteur, compte)?
            .into_iter()
            .filter(|l| l.lettrage.is_none())
            .map(|l| l.ligne)
            .collect();
        Ok(proposer(&libres)?)
    }

    /// Lettre des lignes libres d'un compte 40 ou 41 qui se soldent, et rend
    /// l'identifiant du lettrage.
    pub fn lettrer(
        &mut self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
        ids: &[IdLigne],
    ) -> Resultat<i64> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            lettrer_dans(tx, &a.identifiant, compte, ids)
        })
    }

    /// Plusieurs lettrages d'un coup, tous ou aucun.
    pub fn lettrer_groupes(
        &mut self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
        groupes: &[Vec<IdLigne>],
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            for ids in groupes {
                lettrer_dans(tx, &a.identifiant, compte, ids)?;
            }
            Ok(())
        })
    }

    /// La lecture du relevé retenue pour un compte de banque.
    pub fn lecture_releve(&self, compte: &NumeroCompte) -> Resultat<Option<serde_json::Value>> {
        self.parametre(&cle_lecture(compte))
    }

    /// Retenue par qui importe : le droit de saisir suffit.
    pub fn regler_lecture_releve(
        &mut self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
        lecture: &serde_json::Value,
    ) -> Resultat<()> {
        let cle = cle_lecture(compte);
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            tx.execute(
                "INSERT INTO parametre VALUES (?1, ?2)
                 ON CONFLICT (cle) DO UPDATE SET valeur = excluded.valeur",
                params![cle, lecture.to_string()],
            )?;
            journaliser(
                tx,
                &a.identifiant,
                ("parametre", &cle, "modification"),
                None,
                Some(lecture.clone()),
            )
        })
    }

    pub fn delettrer(&mut self, acteur: &Utilisateur, lettrage: i64) -> Resultat<()> {
        self.annuler(
            acteur,
            "lettrage",
            lettrage,
            "Lettrage introuvable ou déjà annulé.",
        )
    }

    /// Balance âgée des comptes qui commencent par `prefixe` (40 ou 41).
    pub fn balance_agee(
        &self,
        acteur: &Utilisateur,
        prefixe: &str,
        arrete: NaiveDate,
        bornes: &[u32],
    ) -> Resultat<Vec<SoldeAge>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        if !(prefixe.starts_with("40") || prefixe.starts_with("41")) {
            return Err(refus(
                "La balance âgée porte sur les comptes 40 ou 41.",
                &[],
            ));
        }
        if !bornes.windows(2).all(|b| b[0] < b[1]) {
            return Err(refus(
                "Les bornes des tranches doivent être croissantes et distinctes.",
                &[],
            ));
        }
        let presentes: Vec<LigneAgee> = lignes(&self.conn, prefixe)?
            .into_iter()
            .filter(|l| l.neutralisee_le.is_none_or(|d| d > arrete))
            .map(|l| l.ligne)
            .collect();
        let mut soldes = balance_agee(&presentes, arrete, bornes)?;
        let doubles = ouvertures_doublees(&self.conn, prefixe, arrete)?;
        for s in &mut soldes {
            if doubles.iter().any(|c| c == s.compte.as_str()) {
                s.anomalie = Some(anomalie_d_ouverture());
            }
        }
        Ok(soldes)
    }

    /// Garde un relevé lu et son fichier. Il prend la suite du précédent : même
    /// solde, dates qui ne reculent pas.
    pub fn importer_releve(
        &mut self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
        nom: &str,
        contenu: &[u8],
        releve: &Releve,
    ) -> Resultat<i64> {
        let empreinte = empreinte_releve(contenu);
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            if !compte.as_str().starts_with('5') {
                return Err(refus(
                    "Le relevé se rattache à un compte de la classe 5.",
                    &[],
                ));
            }
            let dates = || releve.lignes.iter().map(|l| l.date);
            let (Some(debut), Some(fin)) = (dates().min(), dates().max()) else {
                return Err(refus("Le relevé ne contient aucune ligne.", &[]));
            };
            if releve.ecart()? != Montant::ZERO {
                return Err(refus(
                    "Le solde d'ouverture et les mouvements ne donnent pas le solde de clôture.",
                    &[],
                ));
            }
            let deja: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM releve WHERE empreinte = ?1 AND annule_le IS NULL)",
                [empreinte.0.as_slice()],
                |r| r.get(0),
            )?;
            if deja {
                return Err(refus("Ce fichier de relevé est déjà importé.", &[]));
            }
            // Le même relevé réenregistré change d'octets, pas de contenu.
            if contenu_deja_la(tx, compte.as_str(), releve)? {
                return Err(refus(
                    "Ce relevé est déjà importé : mêmes soldes et mêmes lignes.",
                    &[],
                ));
            }
            let dernier: Option<(String, i64)> = tx
                .query_row(
                    "SELECT fin, cloture FROM releve WHERE compte = ?1 AND annule_le IS NULL
                     ORDER BY id DESC LIMIT 1",
                    [compte.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((fin_precedente, cloture)) = &dernier
                && (*cloture != releve.ouverture.unites() || iso(debut) < *fin_precedente)
            {
                return Err(refus(
                    "Le relevé ne suit pas le précédent, arrêté au {} avec un solde de {}.",
                    &[&date(fin_precedente)?.format("%d/%m/%Y"), cloture],
                ));
            }
            let ouverture_gardee = dernier.is_none() && releve.ouverture != Montant::ZERO;
            tx.execute(
                "INSERT INTO releve (compte, empreinte, nom, contenu, debut, fin, ouverture,
                     cloture, importe_le, importe_par, nombre_lignes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    compte.as_str(),
                    empreinte.0.as_slice(),
                    nom,
                    contenu,
                    iso(debut),
                    iso(fin),
                    releve.ouverture.unites(),
                    releve.cloture.unites(),
                    maintenant(),
                    a.identifiant,
                    (releve.lignes.len() + usize::from(ouverture_gardee)) as i64,
                ],
            )?;
            let id = tx.last_insert_rowid();
            let mut requete =
                tx.prepare("INSERT INTO releve_ligne VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            if ouverture_gardee {
                requete.execute(params![
                    id,
                    0,
                    iso(debut),
                    "Solde d'ouverture du premier relevé",
                    "",
                    releve.ouverture.unites(),
                ])?;
            }
            for (i, l) in releve.lignes.iter().enumerate() {
                requete.execute(params![
                    id,
                    i as i64 + 1,
                    iso(l.date),
                    l.libelle,
                    l.reference,
                    l.montant.unites(),
                ])?;
            }
            journaliser(
                tx,
                &a.identifiant,
                ("releve", &id.to_string(), "import"),
                None,
                Some(json!({ "compte": compte.as_str(), "nom": nom,
                    "empreinte": empreinte.to_string() })),
            )?;
            Ok(id)
        })
    }

    /// Le relevé que `annuler_releve` accepterait pour ce compte.
    pub fn releve_retirable(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
    ) -> Resultat<Option<i64>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let dernier: Option<(i64, bool)> = self
            .conn
            .query_row(
                "SELECT r.id, EXISTS (SELECT 1 FROM pointage_element e
                     WHERE e.cote = 2 AND e.piece = r.id AND e.actif = 1)
                 FROM releve r WHERE r.compte = ?1 AND r.annule_le IS NULL
                 ORDER BY r.id DESC LIMIT 1",
                [compte.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(dernier.filter(|(_, pointe)| !pointe).map(|(id, _)| id))
    }

    /// Retire le dernier relevé d'un compte, s'il n'est pas pointé.
    pub fn annuler_releve(&mut self, acteur: &Utilisateur, releve: i64) -> Resultat<()> {
        self.annuler(
            acteur,
            "releve",
            releve,
            "Relevé introuvable ou déjà annulé.",
        )
    }

    pub fn pointer(
        &mut self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
        ids: &[IdElement],
    ) -> Resultat<i64> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let tous = elements(tx, compte)?;
            let mut choisis = Vec::new();
            for (i, id) in ids.iter().enumerate() {
                let Some(e) = tous
                    .iter()
                    .find(|e| e.id == *id && e.pointage.is_none() && !ids[..i].contains(id))
                else {
                    return Err(refus(
                        "Une ligne est déjà pointée ou n'est pas de ce compte.",
                        &[],
                    ));
                };
                choisis.push(e);
            }
            if !pointable(&choisis)? {
                return Err(refus(
                    "Les montants pointés des livres et du relevé ne sont pas égaux.",
                    &[],
                ));
            }
            tx.execute(
                "INSERT INTO pointage (compte, cree_le, cree_par) VALUES (?1, ?2, ?3)",
                params![compte.as_str(), maintenant(), a.identifiant],
            )?;
            let pointage = tx.last_insert_rowid();
            let mut trace = Vec::new();
            for id in ids {
                let (cote, piece, ordre) = match *id {
                    IdElement::Livres(l) => (1, l.rang as i64, l.ordre),
                    IdElement::Banque { releve, ordre } => (2, releve, ordre),
                };
                tx.execute(
                    "INSERT INTO pointage_element VALUES (?1, ?2, ?3, ?4, 1)",
                    params![pointage, cote, piece, ordre],
                )?;
                trace.push(json!([cote, piece, ordre]));
            }
            journaliser(
                tx,
                &a.identifiant,
                ("pointage", &pointage.to_string(), "creation"),
                None,
                Some(json!({ "compte": compte.as_str(), "elements": trace })),
            )?;
            Ok(pointage)
        })
    }

    pub fn depointer(&mut self, acteur: &Utilisateur, pointage: i64) -> Resultat<()> {
        self.annuler(
            acteur,
            "pointage",
            pointage,
            "Pointage introuvable ou déjà annulé.",
        )
    }

    /// Un compte a-t-il un pointage en place ? Sans lire ses lignes.
    pub fn a_des_pointages(&self, acteur: &Utilisateur, compte: &NumeroCompte) -> Resultat<bool> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pointage WHERE compte = ?1 AND annule_le IS NULL)",
            [compte.as_str()],
            |r| r.get(0),
        )?)
    }

    /// Les pointages en place qui touchent un exercice clos, et les codes de
    /// ces exercices. Les défaire reste permis : l'écran les nomme avant.
    pub fn pointages_en_exercice_clos(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
    ) -> Resultat<BTreeMap<i64, BTreeSet<String>>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let calendrier = calendrier(&self.conn)?;
        let mut requete = self.conn.prepare(
            "SELECT p.id, CASE e.cote
                 WHEN 1 THEN (SELECT date_enregistrement FROM ecriture WHERE rang = e.piece)
                 ELSE (SELECT date FROM releve_ligne WHERE releve = e.piece AND ordre = e.ordre)
             END
             FROM pointage p JOIN pointage_element e ON e.pointage = p.id
             WHERE p.compte = ?1 AND p.annule_le IS NULL AND e.actif = 1",
        )?;
        let mut curseur = requete.query([compte.as_str()])?;
        let mut touches = BTreeMap::<i64, BTreeSet<String>>::new();
        while let Some(r) = curseur.next()? {
            let jour = date(&r.get::<_, String>(1)?)?;
            if let Some(x) = calendrier.exercices().iter().find(|x| x.contient(jour))
                && clos(x)
            {
                touches
                    .entry(r.get(0)?)
                    .or_default()
                    .insert(x.code().as_str().to_string());
            }
        }
        Ok(touches)
    }

    /// Les pointages en place d'un compte, le plus récent d'abord : le jour du
    /// pointage et les lignes qu'il réunit.
    pub fn pointages(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
    ) -> Resultat<Vec<(NaiveDate, Vec<Element>)>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let mut groupes: BTreeMap<i64, Vec<Element>> = BTreeMap::new();
        for e in elements(&self.conn, compte)? {
            if let Some(pointage) = e.pointage {
                groupes.entry(pointage).or_default().push(e);
            }
        }
        groupes
            .into_iter()
            .rev()
            .map(|(id, lignes)| {
                let cree: String = self.conn.query_row(
                    "SELECT cree_le FROM pointage WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )?;
                // « AAAA-MM-JJTHH:MM:SS » : le jour suffit.
                Ok((date(cree.get(..10).unwrap_or(&cree))?, lignes))
            })
            .collect()
    }

    /// État de rapprochement à une date ; toujours recalculé.
    pub fn etat_rapprochement(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
        arrete: NaiveDate,
    ) -> Resultat<EtatRapprochement> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let couvert: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM releve
             WHERE compte = ?1 AND annule_le IS NULL AND debut <= ?2)",
            params![compte.as_str(), iso(arrete)],
            |r| r.get(0),
        )?;
        if !couvert {
            return Err(refus(
                "Aucun relevé de ce compte ne commence au plus tard le {}.",
                &[&arrete.format("%d/%m/%Y")],
            ));
        }
        let mut etat = etat(&elements(&self.conn, compte)?, arrete)?;
        if ouvertures_doublees(&self.conn, compte.as_str(), arrete)?
            .iter()
            .any(|c| c == compte.as_str())
        {
            etat.anomalie = Some(anomalie_d_ouverture());
        }
        Ok(etat)
    }

    fn annuler(
        &mut self,
        acteur: &Utilisateur,
        table: &'static str,
        id: i64,
        absent: &'static str,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            if !annuler_dans(tx, &a.identifiant, table, id)? {
                return Err(refus(absent, &[]));
            }
            Ok(())
        })
    }
}
