//! Lettrage, balance âgée et rapprochement bancaire. Le domaine calcule ; ici
//! on lit les lignes validées et l'on garde lettrages, relevés et pointages
//! dans leurs tables, sans toucher aux écritures.

use chrono::NaiveDate;
use compta_domaine::balance_agee::{LigneAgee, SoldeAge, balance_agee};
use compta_domaine::lettrage::{IdLigne, LigneTiers, Propositions, proposer, signe, solde_exact};
use compta_domaine::rapprochement::{
    Element, EtatRapprochement, IdElement, Releve, etat, pointable,
};
use compta_domaine::{Montant, NumeroCompte, Sens};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::audit::{journaliser, maintenant};
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};
use crate::import::empreinte_fichier;
use crate::structure::{date, iso};

fn numero(texte: String) -> Resultat<NumeroCompte> {
    Ok(NumeroCompte::nouveau(&texte)?)
}

/// Lignes validées dont le compte commence par `prefixe`, avec leur lettrage.
fn lignes(conn: &Connection, prefixe: &str) -> Resultat<Vec<LigneAgee>> {
    let mut requete = conn.prepare(
        "SELECT l.ecriture, l.ordre, e.date_enregistrement, e.date_valeur, e.reference_piece,
             e.libelle, l.compte, l.sens, l.montant,
             (SELECT t.lettrage FROM lettrage_ligne t
              WHERE t.ecriture = l.ecriture AND t.ordre = l.ordre AND t.actif = 1)
         FROM ligne l JOIN ecriture e ON e.rang = l.ecriture
         WHERE l.compte >= ?1 AND l.compte < ?1 || ':'
         ORDER BY e.date_valeur, l.ecriture, l.ordre",
    )?;
    let mut curseur = requete.query([prefixe])?;
    let mut sortie = Vec::new();
    while let Some(r) = curseur.next()? {
        let sens = if r.get::<_, i64>(7)? == 1 {
            Sens::Debit
        } else {
            Sens::Credit
        };
        sortie.push(LigneAgee {
            compte: numero(r.get(6)?)?,
            lettrage: r.get(9)?,
            ligne: LigneTiers {
                id: IdLigne {
                    rang: r.get::<_, i64>(0)? as u64,
                    ordre: r.get(1)?,
                },
                date_enregistrement: date(&r.get::<_, String>(2)?)?,
                date_valeur: date(&r.get::<_, String>(3)?)?,
                reference: r.get(4)?,
                libelle: r.get(5)?,
                solde: signe(sens, Montant::new(r.get(8)?))?,
            },
        });
    }
    Ok(sortie)
}

fn lignes_du_compte(conn: &Connection, compte: &NumeroCompte) -> Resultat<Vec<LigneAgee>> {
    let mut l = lignes(conn, compte.as_str())?;
    l.retain(|l| l.compte == *compte);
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
    for l in lignes_du_compte(conn, compte)? {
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

impl Dossier {
    /// Toutes les lignes d'un compte de tiers, avec leur lettrage.
    pub fn lignes_a_lettrer(
        &self,
        acteur: &Utilisateur,
        compte: &NumeroCompte,
    ) -> Resultat<Vec<LigneAgee>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        lignes_du_compte(&self.conn, compte)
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
            if !["40", "41"].iter().any(|p| compte.as_str().starts_with(p)) {
                return Err(refus("Seuls les comptes 40 et 41 se lettrent.", &[]));
            }
            let toutes = lignes_du_compte(tx, compte)?;
            let mut choisies = Vec::new();
            for id in ids {
                let Some(l) = toutes
                    .iter()
                    .find(|l| l.ligne.id == *id && l.lettrage.is_none())
                else {
                    return Err(refus(
                        "Une ligne est déjà lettrée ou n'est pas de ce compte.",
                        &[],
                    ));
                };
                choisies.push(&l.ligne);
            }
            if !solde_exact(&choisies)? {
                return Err(refus(
                    "Un lettrage réunit au moins deux lignes différentes qui se soldent exactement.",
                    &[],
                ));
            }
            tx.execute(
                "INSERT INTO lettrage (compte, cree_le, cree_par) VALUES (?1, ?2, ?3)",
                params![compte.as_str(), maintenant(), a.identifiant],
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
                &a.identifiant,
                ("lettrage", &lettrage.to_string(), "creation"),
                None,
                Some(json!({ "compte": compte.as_str(), "lignes": lignes })),
            )?;
            Ok(lettrage)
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
        Ok(balance_agee(&lignes(&self.conn, prefixe)?, arrete, bornes)?)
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
        let empreinte = empreinte_fichier(contenu);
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
            tx.execute(
                "INSERT INTO releve (compte, empreinte, nom, contenu, debut, fin, ouverture,
                     cloture, importe_le, importe_par)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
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
                ],
            )?;
            let id = tx.last_insert_rowid();
            let mut requete =
                tx.prepare("INSERT INTO releve_ligne VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
            if dernier.is_none() && releve.ouverture != Montant::ZERO {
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
        Ok(etat(&elements(&self.conn, compte)?, arrete)?)
    }

    fn annuler(
        &mut self,
        acteur: &Utilisateur,
        table: &'static str,
        id: i64,
        absent: &'static str,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let n = tx.execute(
                &format!(
                    "UPDATE {table} SET annule_le = ?1, annule_par = ?2
                     WHERE id = ?3 AND annule_le IS NULL"
                ),
                params![maintenant(), a.identifiant, id],
            )?;
            if n == 0 {
                return Err(refus(absent, &[]));
            }
            journaliser(
                tx,
                &a.identifiant,
                (table, &id.to_string(), "annulation"),
                None,
                None,
            )
        })
    }
}
