//! Ventilations du Système minimal de trésorerie, gardées dans le dossier. Leur
//! validité comptable se juge dans `compta-etats` : une ventilation qui ne fait
//! plus le mouvement y reste sans effet. Une fois l'exercice clos, elles ne se
//! modifient ni ne s'effacent plus : refus ici et par la base. Une écriture
//! restée sans ventilation peut encore en recevoir une, une seule fois.

use std::collections::BTreeMap;

use compta_domaine::{CodeExercice, CodeJournal, Montant, RefEcriture};
use rusqlite::params;
use serde_json::{Value, json};

use crate::audit::journaliser;
use crate::cloture::clos;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};
use crate::structure::calendrier;

/// Par écriture : (rubrique, montant), rubrique 0 hors résultat.
pub type VentilationsSmt = BTreeMap<RefEcriture, Vec<(u8, Montant)>>;

fn trace(parts: &[(u8, Montant)]) -> Value {
    parts
        .iter()
        .map(|(r, m)| json!({ "rubrique": r, "montant": m.unites() }))
        .collect()
}

impl Dossier {
    pub fn ventilations_smt(&self, acteur: &Utilisateur) -> Resultat<VentilationsSmt> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let mut requete = self.conn.prepare(
            "SELECT exercice, journal, numero, rubrique, montant FROM ventilation_smt
             ORDER BY 1, 2, 3, 4",
        )?;
        let mut curseur = requete.query([])?;
        let mut toutes = VentilationsSmt::new();
        while let Some(r) = curseur.next()? {
            let cible = RefEcriture {
                exercice: CodeExercice::nouveau(&r.get::<_, String>(0)?)?,
                journal: CodeJournal::nouveau(&r.get::<_, String>(1)?)?,
                numero: r.get::<_, i64>(2)?.unsigned_abs(),
            };
            toutes
                .entry(cible)
                .or_default()
                .push((r.get(3)?, Montant::new(r.get(4)?)));
        }
        Ok(toutes)
    }

    /// Remplace la ventilation d'une écriture ; vide, elle se retire. Sur un
    /// exercice clos, seule une première ventilation est acceptée.
    pub fn regler_ventilation_smt(
        &mut self,
        acteur: &Utilisateur,
        cible: &RefEcriture,
        parts: &[(u8, Montant)],
    ) -> Resultat<()> {
        let avant = self.ventilations_smt(acteur)?.remove(cible);
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            let ferme = calendrier(tx)?
                .exercices()
                .iter()
                .any(|x| *x.code() == cible.exercice && clos(x));
            let existe: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM ventilation_smt
                 WHERE exercice = ?1 AND journal = ?2 AND numero = ?3)",
                params![
                    cible.exercice.as_str(),
                    cible.journal.as_str(),
                    cible.numero as i64
                ],
                |r| r.get(0),
            )?;
            if ferme && existe {
                return Err(refus(
                    "L'exercice {} est clos : ses ventilations ne se modifient plus.",
                    &[&cible.exercice.as_str()],
                ));
            }
            let cle = (
                cible.exercice.as_str(),
                cible.journal.as_str(),
                cible.numero as i64,
            );
            tx.execute(
                "DELETE FROM ventilation_smt WHERE exercice = ?1 AND journal = ?2 AND numero = ?3",
                params![cle.0, cle.1, cle.2],
            )?;
            for (rubrique, montant) in parts {
                tx.execute(
                    "INSERT INTO ventilation_smt VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        cle.0,
                        cle.1,
                        cle.2,
                        rubrique,
                        montant.unites(),
                        parts.len() as i64
                    ],
                )?;
            }
            journaliser(
                tx,
                &a.identifiant,
                (
                    "ventilation_smt",
                    &format!("{} {} {}", cle.0, cle.1, cle.2),
                    if ferme {
                        "ajout sur exercice clos"
                    } else {
                        "modification"
                    },
                ),
                avant.as_deref().map(trace),
                (!parts.is_empty()).then(|| trace(parts)),
            )
        })
    }
}
