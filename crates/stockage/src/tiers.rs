//! Fiches clients et fournisseurs, leurs comptes 40 et 41, et la balance âgée
//! par tiers. Une ligne d'écriture ne nomme pas de tiers : le rattachement passe
//! par le compte.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use compta_domaine::message::MessageCompose;
use compta_domaine::{Montant, NumeroCompte};
use rusqlite::{OptionalExtension, params};
use serde_json::json;

use crate::audit::journaliser;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TypeTiers {
    #[default]
    Client,
    Fournisseur,
    LesDeux,
}

impl TypeTiers {
    pub fn code(self) -> &'static str {
        match self {
            TypeTiers::Client => "client",
            TypeTiers::Fournisseur => "fournisseur",
            TypeTiers::LesDeux => "les_deux",
        }
    }

    fn depuis_code(code: &str) -> Self {
        match code {
            "fournisseur" => TypeTiers::Fournisseur,
            "les_deux" => TypeTiers::LesDeux,
            _ => TypeTiers::Client,
        }
    }

    /// Racines des comptes qui se rattachent à ce type.
    pub fn racines(self) -> &'static [&'static str] {
        match self {
            TypeTiers::Client => &["41"],
            TypeTiers::Fournisseur => &["40"],
            TypeTiers::LesDeux => &["40", "41"],
        }
    }
}

/// Champs de la fiche de Kadenz.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FicheTiers {
    pub nom: String,
    pub type_tiers: TypeTiers,
    pub adresse: String,
    pub telephone: String,
    pub localisation: String,
    pub ifu: String,
    pub rccm: String,
    pub regime_imposition: String,
    pub actif: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tiers {
    pub id: i64,
    pub fiche: FicheTiers,
    pub comptes: Vec<NumeroCompte>,
}

/// Une ligne de la balance âgée : un tiers, ou un compte sans fiche.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoldeTiers {
    /// Vide pour un compte sans fiche.
    pub nom: String,
    pub comptes: Vec<NumeroCompte>,
    pub tranches: Vec<Montant>,
    pub total: Montant,
    pub anomalie: Option<MessageCompose>,
}

impl Dossier {
    /// Les fiches, par nom.
    pub fn tiers(&self, acteur: &Utilisateur) -> Resultat<Vec<Tiers>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let mut comptes: BTreeMap<i64, Vec<NumeroCompte>> = BTreeMap::new();
        let mut requete = self
            .conn
            .prepare("SELECT tiers, compte FROM tiers_compte ORDER BY compte")?;
        let mut curseur = requete.query([])?;
        while let Some(r) = curseur.next()? {
            comptes
                .entry(r.get(0)?)
                .or_default()
                .push(NumeroCompte::nouveau(&r.get::<_, String>(1)?)?);
        }
        let mut requete = self.conn.prepare(
            "SELECT id, nom, type, adresse, telephone, localisation, ifu, rccm,
                 regime_imposition, actif FROM tiers",
        )?;
        let mut fiches = requete
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    FicheTiers {
                        nom: r.get(1)?,
                        type_tiers: TypeTiers::depuis_code(&r.get::<_, String>(2)?),
                        adresse: r.get(3)?,
                        telephone: r.get(4)?,
                        localisation: r.get(5)?,
                        ifu: r.get(6)?,
                        rccm: r.get(7)?,
                        regime_imposition: r.get(8)?,
                        actif: r.get(9)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        fiches.sort_by_key(|(_, f)| f.nom.to_lowercase());
        Ok(fiches
            .into_iter()
            .map(|(id, fiche)| Tiers {
                id,
                comptes: comptes.remove(&id).unwrap_or_default(),
                fiche,
            })
            .collect())
    }

    /// Crée (`id` absent) ou modifie une fiche et ses comptes rattachés.
    pub fn enregistrer_tiers(
        &mut self,
        acteur: &Utilisateur,
        id: Option<i64>,
        fiche: &FicheTiers,
        comptes: &[NumeroCompte],
    ) -> Resultat<i64> {
        let nom = fiche.nom.trim();
        if nom.is_empty() {
            return Err(refus("Le nom du tiers est obligatoire.", &[]));
        }
        ecrire(&mut self.conn, acteur, Droit::Saisir, |tx, a| {
            let valeurs = params![
                nom,
                fiche.type_tiers.code(),
                fiche.adresse.trim(),
                fiche.telephone.trim(),
                fiche.localisation.trim(),
                fiche.ifu.trim(),
                fiche.rccm.trim(),
                fiche.regime_imposition.trim(),
                fiche.actif,
            ];
            let id = match id {
                None => {
                    tx.execute(
                        "INSERT INTO tiers (nom, type, adresse, telephone, localisation, ifu,
                             rccm, regime_imposition, actif)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        valeurs,
                    )?;
                    tx.last_insert_rowid()
                }
                Some(id) => {
                    let n = tx.execute(
                        &format!(
                            "UPDATE tiers SET nom = ?1, type = ?2, adresse = ?3, telephone = ?4,
                                 localisation = ?5, ifu = ?6, rccm = ?7, regime_imposition = ?8,
                                 actif = ?9 WHERE id = {id}"
                        ),
                        valeurs,
                    )?;
                    if n == 0 {
                        return Err(refus("Fiche introuvable.", &[]));
                    }
                    id
                }
            };
            // Un compte subdivisé depuis son rattachement reste sur sa fiche.
            let rattaches = tx
                .prepare("SELECT compte FROM tiers_compte WHERE tiers = ?1")?
                .query_map([id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            tx.execute("DELETE FROM tiers_compte WHERE tiers = ?1", [id])?;
            for compte in comptes {
                let numero = compte.as_str();
                if !fiche
                    .type_tiers
                    .racines()
                    .iter()
                    .any(|r| numero.starts_with(r))
                {
                    return Err(refus(
                        "Le compte {} ne convient pas à ce type de tiers (41 pour un client, 40 pour un fournisseur).",
                        &[&numero],
                    ));
                }
                let connu: Option<bool> = tx
                    .query_row(
                        "SELECT NOT EXISTS (SELECT 1 FROM compte s WHERE s.numero > c.numero
                             AND s.numero < c.numero || ':')
                         FROM compte c WHERE c.numero = ?1",
                        [numero],
                        |r| r.get(0),
                    )
                    .optional()?;
                if connu != Some(true) && !rattaches.iter().any(|c| c == numero) {
                    return Err(refus(
                        "Le compte {} n'est pas un compte de détail du plan.",
                        &[&numero],
                    ));
                }
                let autre: Option<String> = tx
                    .query_row(
                        "SELECT t.nom FROM tiers_compte c JOIN tiers t ON t.id = c.tiers
                         WHERE c.compte = ?1",
                        [numero],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(autre) = autre {
                    return Err(refus(
                        "Le compte {} est déjà rattaché à « {} ».",
                        &[&numero, &autre],
                    ));
                }
                tx.execute(
                    "INSERT INTO tiers_compte VALUES (?1, ?2)",
                    params![numero, id],
                )?;
            }
            let numeros: Vec<&str> = comptes.iter().map(NumeroCompte::as_str).collect();
            journaliser(
                tx,
                &a.identifiant,
                ("tiers", &id.to_string(), "enregistrement"),
                None,
                Some(json!({ "nom": nom, "type": fiche.type_tiers.code(),
                    "adresse": fiche.adresse.trim(), "telephone": fiche.telephone.trim(),
                    "localisation": fiche.localisation.trim(), "ifu": fiche.ifu.trim(),
                    "rccm": fiche.rccm.trim(), "regime": fiche.regime_imposition.trim(),
                    "actif": fiche.actif, "comptes": numeros })),
            )?;
            Ok(id)
        })
    }

    /// La balance âgée des comptes 40 ou 41, réunie par tiers : les comptes sans
    /// fiche gardent leur propre ligne, les totaux ne changent pas.
    pub fn balance_agee_par_tiers(
        &self,
        acteur: &Utilisateur,
        prefixe: &str,
        arrete: NaiveDate,
        bornes: &[u32],
    ) -> Resultat<Vec<SoldeTiers>> {
        let soldes = self.balance_agee(acteur, prefixe, arrete, bornes)?;
        let mut de: BTreeMap<NumeroCompte, (i64, String)> = BTreeMap::new();
        for t in self.tiers(acteur)? {
            for c in t.comptes {
                de.insert(c, (t.id, t.fiche.nom.clone()));
            }
        }
        let mut sortie: Vec<SoldeTiers> = Vec::new();
        let mut rangs: BTreeMap<i64, usize> = BTreeMap::new();
        for s in soldes {
            let fiche = de.get(&s.compte);
            match fiche.and_then(|(id, _)| rangs.get(id)) {
                Some(&i) => {
                    let ligne = &mut sortie[i];
                    for (t, m) in ligne.tranches.iter_mut().zip(&s.tranches) {
                        *t = t.plus(*m)?;
                    }
                    ligne.total = ligne.total.plus(s.total)?;
                    ligne.comptes.push(s.compte);
                    ligne.anomalie = ligne.anomalie.take().or(s.anomalie);
                }
                None => {
                    if let Some((id, _)) = fiche {
                        rangs.insert(*id, sortie.len());
                    }
                    sortie.push(SoldeTiers {
                        nom: fiche.map(|(_, n)| n.clone()).unwrap_or_default(),
                        comptes: vec![s.compte],
                        tranches: s.tranches,
                        total: s.total,
                        anomalie: s.anomalie,
                    });
                }
            }
        }
        Ok(sortie)
    }
}
