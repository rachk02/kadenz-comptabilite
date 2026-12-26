//! Exercices, périodes, plan de comptes et journaux.

use chrono::{Datelike, NaiveDate};
use compta_domaine::{Calendrier, CodeExercice, CodeJournal, Exercice, NumeroCompte, Periode};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::audit::{journaliser, maintenant};
use crate::cloture::controle_ouverture;
use crate::comptes::{Utilisateur, exiger};
use crate::dossier::{Dossier, ecrire};
use crate::droits::Droit;
use crate::erreur::{Resultat, refus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compte {
    pub numero: NumeroCompte,
    pub libelle: String,
    /// Du plan officiel : non modifiable.
    pub officiel: bool,
    pub ferme: bool,
    /// Sans subdivision : seul un compte de détail reçoit une écriture.
    pub detail: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    pub code: CodeJournal,
    pub libelle: String,
}

/// Journaux de tout nouveau dossier ; leurs libellés se modifient.
pub const JOURNAUX_PAR_DEFAUT: [(&str, &str); 6] = [
    ("VT", "Ventes"),
    ("AC", "Achats"),
    ("BQ", "Banque"),
    ("CA", "Caisse"),
    ("OD", "Opérations diverses"),
    ("AN", "À-nouveaux"),
];

/// Ajoute les journaux par défaut absents, sans toucher aux autres.
pub(crate) fn inserer_journaux(conn: &Connection) -> Resultat<()> {
    for (code, libelle) in JOURNAUX_PAR_DEFAUT {
        conn.execute(
            "INSERT OR IGNORE INTO journal VALUES (?1, ?2)",
            [code, libelle],
        )?;
    }
    Ok(())
}

pub(crate) fn date(texte: &str) -> Resultat<NaiveDate> {
    NaiveDate::parse_from_str(texte, "%Y-%m-%d")
        .map_err(|_| refus("Date illisible dans la base : {}.", &[&texte]))
}

pub(crate) fn iso(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

/// Le premier compte en sommeil dont `numero` prolonge le numéro.
fn dormant_au_dessus(conn: &Connection, numero: &str) -> Resultat<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT numero FROM compte WHERE ferme = 1 AND length(numero) < length(?1)
                 AND substr(?1, 1, length(numero)) = numero ORDER BY numero LIMIT 1",
            [numero],
            |r| r.get(0),
        )
        .optional()?)
}

pub(crate) fn copier_plan(conn: &Connection) -> Resultat<()> {
    let plan = compta_plan::plan_officiel()
        .map_err(|e| refus("Plan de comptes illisible : {}.", &[&e]))?;
    let mut requete = conn.prepare("INSERT INTO compte VALUES (?1, ?2, 1, 0)")?;
    for c in plan {
        requete.execute([&c.compte, &c.libelle])?;
    }
    Ok(())
}

/// Calendrier conservé, avec ses périodes closes.
pub(crate) fn calendrier(conn: &Connection) -> Resultat<Calendrier> {
    let mut requete = conn.prepare(
        "SELECT e.code, e.debut, e.fin,
             (SELECT count(*) FROM periode p WHERE p.exercice = e.code AND p.close_le IS NOT NULL)
         FROM exercice e ORDER BY e.debut",
    )?;
    let lignes = requete
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut exercices = Vec::new();
    for (code, debut, fin, closes) in lignes {
        exercices.push(Exercice::reprendre(
            CodeExercice::try_from(code)?,
            date(&debut)?,
            date(&fin)?,
            closes as usize,
        )?);
    }
    Ok(Calendrier::nouveau(exercices)?)
}

/// Ajoute un exercice et ses périodes, après contrôle du calendrier entier.
pub(crate) fn inserer_exercice(
    conn: &Connection,
    code: &CodeExercice,
    debut: NaiveDate,
    fin: NaiveDate,
) -> Resultat<()> {
    let nouveau = Exercice::nouveau(code.clone(), debut, fin)?;
    let mut tous = calendrier(conn)?.exercices().to_vec();
    // Tout exercice qui devient le premier, même ajouté après coup.
    if tous.iter().all(|e| debut < e.debut()) {
        Exercice::verifier_debut_premier(debut, chrono::Local::now().year())?;
    }
    tous.push(nouveau.clone());
    Calendrier::nouveau(tous)?;
    conn.execute(
        "INSERT INTO exercice VALUES (?1, ?2, ?3)",
        params![code.as_str(), iso(debut), iso(fin)],
    )?;
    let mut requete =
        conn.prepare("INSERT INTO periode (debut, exercice, fin) VALUES (?1, ?2, ?3)")?;
    for p in nouveau.periodes() {
        requete.execute(params![iso(p.debut), code.as_str(), iso(p.fin)])?;
    }
    Ok(())
}

/// L'horloge du poste fait foi : la date reçue ne peut que la retarder (les
/// essais unitaires, eux, l'injectent).
pub(crate) fn horloge(aujourd_hui: NaiveDate) -> NaiveDate {
    if cfg!(test) {
        aujourd_hui
    } else {
        aujourd_hui.min(chrono::Local::now().date_naive())
    }
}

/// Au-delà de cet écart entre deux dates successives (journal d'audit, puis date
/// du poste), une clôture demande à être confirmée.
const ECART_A_CONFIRMER_JOURS: i64 = 31;

/// Une horloge peut-être avancée : les dates à montrer avant de clore. Ce n'est
/// pas un blocage, un dossier peut rester longtemps sans écriture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EcartHorloge {
    pub date_du_poste: NaiveDate,
    /// Dernière date sûre : celle qui précède le plus ancien écart.
    pub derniere_operation: NaiveDate,
    /// Première date après cet écart : celle du poste, ou celle d'opérations déjà
    /// saisies depuis (avec une horloge peut-être avancée).
    pub reprise: NaiveDate,
}

/// Les écarts (avant, après) que la date du poste enjambe et qu'aucune clôture
/// n'a fait confirmer, du plus récent au plus ancien.
fn ecarts_horloge(conn: &Connection, poste: NaiveDate) -> Resultat<Vec<(NaiveDate, NaiveDate)>> {
    // Ni la session (connexion, mot de passe), ni les sauvegardes, ni les
    // éditions : la connexion précède toute clôture et masquerait l'écart.
    let mut requete = conn.prepare(
        "SELECT date, entite = 'horloge' AND action = 'confirmation_cloture' FROM audit
         WHERE entite NOT IN ('sauvegarde', 'edition')
           AND action NOT IN ('connexion', 'deconnexion', 'changement_mot_de_passe',
                              'reinitialisation_mot_de_passe')
         ORDER BY id DESC",
    )?;
    let mut lignes = requete.query([])?;
    // En remontant le journal : la plus ancienne date vue depuis la fin. Une
    // date postérieure à celle-ci (horloge corrigée depuis) ne compte pas.
    let mut reprise = poste;
    let mut ecarts = Vec::new();
    while let Some(ligne) = lignes.next()? {
        // L'horodatage commence par la date ISO.
        let date: String = ligne.get(0)?;
        if let Some(date) = date.get(..10).and_then(|d| d.parse::<NaiveDate>().ok()) {
            if (reprise - date).num_days() > ECART_A_CONFIRMER_JOURS {
                ecarts.push((date, reprise));
            }
            reprise = reprise.min(date);
        }
        // Une date du poste déjà confirmée couvre tout ce qui la précède.
        if ligne.get(1)? {
            break;
        }
    }
    Ok(ecarts)
}

/// Un seul écart se montre, le plus ancien : sa date d'avant est la dernière sûre.
fn ecart_horloge(conn: &Connection, aujourd_hui: NaiveDate) -> Resultat<Option<EcartHorloge>> {
    let poste = horloge(aujourd_hui);
    Ok(ecarts_horloge(conn, poste)?
        .last()
        .map(|&(derniere_operation, reprise)| EcartHorloge {
            date_du_poste: poste,
            derniere_operation,
            reprise,
        }))
}

/// Dans la transaction de la clôture, avant toute écriture au journal d'audit :
/// l'écart confirmé à l'écran doit être celui d'aujourd'hui. La confirmation vaut
/// pour tous les écarts : ils s'y inscrivent, avec ce qui se clôt (`exercice`,
/// ou à défaut le mois).
pub(crate) fn confirmer_horloge(
    tx: &Connection,
    auteur: &str,
    aujourd_hui: NaiveDate,
    confirme: Option<EcartHorloge>,
    exercice: Option<&CodeExercice>,
) -> Resultat<()> {
    if ecart_horloge(tx, aujourd_hui)? != confirme {
        return Err(refus(
            "Rien n'a été clos : la date du poste ou le journal d'audit a changé. Relisez la confirmation.",
            &[],
        ));
    }
    let Some(e) = confirme else { return Ok(()) };
    let ecarts: Vec<_> = ecarts_horloge(tx, e.date_du_poste)?
        .iter()
        .rev()
        .map(|&(avant, apres)| json!({ "avant": iso(avant), "apres": iso(apres) }))
        .collect();
    let (nature, cloture) = match exercice {
        Some(code) => ("exercice", code.as_str().to_string()),
        None => ("mois", iso(calendrier(tx)?.clore_periode_suivante()?.debut)),
    };
    let mut apres = json!({
        "date_du_poste": iso(e.date_du_poste),
        "derniere_operation": iso(e.derniere_operation),
        "reprise": iso(e.reprise),
        "ecarts": ecarts,
    });
    apres[nature] = cloture.into();
    journaliser(
        tx,
        auteur,
        ("horloge", &iso(e.date_du_poste), "confirmation_cloture"),
        None,
        Some(apres),
    )
}

/// Vrai si un brouillard est daté au plus tard de `fin`.
pub(crate) fn brouillards_jusqu_au(conn: &Connection, fin: NaiveDate) -> Resultat<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM brouillon
         WHERE json_extract(contenu, '$.date_valeur') <= ?1)",
        [iso(fin)],
        |r| r.get(0),
    )?)
}

/// Clôt la plus ancienne période ouverte, dans la transaction en cours.
pub(crate) fn fermer_periode(
    tx: &Connection,
    auteur: &str,
    aujourd_hui: NaiveDate,
    de_l_exercice: bool,
) -> Resultat<Periode> {
    let mut calendrier = calendrier(tx)?;
    let exercice = calendrier.exercice_a_clore().map(|e| e.code().clone());
    if let Some(code) = exercice.as_ref().filter(|_| de_l_exercice)
        && let Some(controle) = controle_ouverture(tx, &calendrier, code)?
    {
        return Err(refus("Clôture refusée. {}", &[&controle.message]));
    }
    let periode = if de_l_exercice {
        calendrier.clore_exercice()?
    } else {
        calendrier.clore_periode_suivante()?
    };
    if periode.fin >= aujourd_hui {
        return Err(refus(
            "La période qui finit le {} n'est pas terminée.",
            &[&periode.fin.format("%d/%m/%Y")],
        ));
    }
    // Un brouillard d'un mois déjà clos compte aussi : il s'enregistrerait
    // ensuite dans la période suivante.
    if brouillards_jusqu_au(tx, periode.fin)? {
        return Err(refus(
            "Des brouillards sont datés au plus tard du {} : validez-les ou supprimez-les.",
            &[&periode.fin.format("%d/%m/%Y")],
        ));
    }
    let close_le = format!("{}T{}", iso(aujourd_hui), &maintenant()[11..]);
    tx.execute(
        "UPDATE periode SET close_le = ?1, close_par = ?2 WHERE debut = ?3",
        params![close_le, auteur, iso(periode.debut)],
    )?;
    journaliser(
        tx,
        auteur,
        ("periode", &iso(periode.debut), "cloture"),
        Some(json!({ "fin": iso(periode.fin), "close_le": null })),
        Some(json!({ "fin": iso(periode.fin), "close_le": close_le })),
    )?;
    if let Some(code) = exercice.filter(|_| de_l_exercice) {
        journaliser(
            tx,
            auteur,
            ("exercice", code.as_str(), "cloture"),
            None,
            Some(json!({ "fin": iso(periode.fin), "close_le": close_le })),
        )?;
    }
    Ok(periode)
}

fn a_des_mouvements(conn: &Connection, numero: &str) -> Resultat<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ligne WHERE compte = ?1)",
        [numero],
        |r| r.get(0),
    )?)
}

fn a_un_releve(conn: &Connection, numero: &str, condition: &str) -> Resultat<bool> {
    Ok(conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM releve WHERE compte = ?1 AND {condition})"),
        [numero],
        |r| r.get(0),
    )?)
}

/// Ce qui, hors écritures, cite encore le compte.
fn usage_du_compte(conn: &Connection, numero: &str) -> Resultat<Option<&'static str>> {
    // Un relevé annulé reste dans la base et garde son compte.
    if a_un_releve(conn, numero, "1")? {
        return Ok(Some("à un relevé de banque"));
    }
    for (usage, sql) in [
        (
            "à un modèle d'écriture",
            "SELECT EXISTS (SELECT 1 FROM modele_ligne WHERE compte = ?1)",
        ),
        (
            "à un brouillard",
            "SELECT EXISTS (SELECT 1 FROM brouillon b, json_each(b.contenu, '$.lignes') l
                 WHERE json_extract(l.value, '$.compte') = ?1)",
        ),
        (
            "à un taux de TVA",
            "SELECT EXISTS (SELECT 1 FROM parametre p, json_each(p.valeur) t,
                     json_each(t.value, '$.comptes') c
                 WHERE p.cle = 'tva.taux' AND c.value = ?1)",
        ),
    ] {
        if conn.query_row(sql, [numero], |r| r.get(0))? {
            return Ok(Some(usage));
        }
    }
    Ok(None)
}

impl Dossier {
    pub fn calendrier(&self, acteur: &Utilisateur) -> Resultat<Calendrier> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        calendrier(&self.conn)
    }

    pub fn creer_exercice(
        &mut self,
        acteur: &Utilisateur,
        code: &CodeExercice,
        debut: NaiveDate,
        fin: NaiveDate,
    ) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            inserer_exercice(tx, code, debut, fin)?;
            journaliser(
                tx,
                &a.identifiant,
                ("exercice", code.as_str(), "creation"),
                None,
                Some(json!({ "debut": iso(debut), "fin": iso(fin) })),
            )
        })
    }

    /// Clôture mensuelle : clôt la plus ancienne période ouverte, si elle est
    /// terminée et qu'aucun brouillard n'a de date de valeur antérieure ou
    /// égale à sa fin. Le dernier mois d'un
    /// exercice ne se ferme que par [`Dossier::cloturer_exercice`]. L'horloge du
    /// poste fait foi : `aujourd_hui` ne peut que la retarder (les essais
    /// unitaires, eux, l'injectent).
    pub fn clore_periode(
        &mut self,
        acteur: &Utilisateur,
        aujourd_hui: NaiveDate,
    ) -> Resultat<Periode> {
        self.clore(acteur, aujourd_hui, false)
    }

    /// L'écart d'horloge à faire confirmer avant une clôture, s'il y en a un.
    pub fn ecart_horloge(
        &self,
        acteur: &Utilisateur,
        aujourd_hui: NaiveDate,
    ) -> Resultat<Option<EcartHorloge>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        ecart_horloge(&self.conn, aujourd_hui)
    }

    /// [`Dossier::clore_periode`] pour l'application : l'écart d'horloge montré
    /// à l'écran est vérifié puis inscrit à l'audit avec la clôture.
    pub fn clore_periode_confirmee(
        &mut self,
        acteur: &Utilisateur,
        aujourd_hui: NaiveDate,
        confirme: Option<EcartHorloge>,
    ) -> Resultat<Periode> {
        let poste = horloge(aujourd_hui);
        ecrire(&mut self.conn, acteur, Droit::Cloturer, |tx, a| {
            confirmer_horloge(tx, &a.identifiant, aujourd_hui, confirme, None)?;
            fermer_periode(tx, &a.identifiant, poste, false)
        })
    }

    /// Fermeture du dernier mois sans report, pour les essais seulement :
    /// l'application passe par [`Dossier::cloturer_exercice`].
    #[cfg(test)]
    pub(crate) fn clore_exercice(
        &mut self,
        acteur: &Utilisateur,
        aujourd_hui: NaiveDate,
    ) -> Resultat<Periode> {
        self.clore(acteur, aujourd_hui, true)
    }

    fn clore(
        &mut self,
        acteur: &Utilisateur,
        aujourd_hui: NaiveDate,
        de_l_exercice: bool,
    ) -> Resultat<Periode> {
        let aujourd_hui = horloge(aujourd_hui);
        ecrire(&mut self.conn, acteur, Droit::Cloturer, |tx, a| {
            fermer_periode(tx, &a.identifiant, aujourd_hui, de_l_exercice)
        })
    }

    /// Le plan du dossier, dans l'ordre des numéros.
    pub fn comptes(&self, acteur: &Utilisateur) -> Resultat<Vec<Compte>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let mut requete = self.conn.prepare(
            "SELECT c.numero, c.libelle, c.officiel, c.ferme,
                 NOT EXISTS (SELECT 1 FROM compte s
                             WHERE s.numero > c.numero AND s.numero < c.numero || ':')
             FROM compte c ORDER BY c.numero",
        )?;
        let lignes = requete
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        lignes
            .into_iter()
            .map(|(numero, libelle, officiel, ferme, detail)| {
                Ok(Compte {
                    numero: NumeroCompte::try_from(numero)?,
                    libelle,
                    officiel,
                    ferme,
                    detail,
                })
            })
            .collect()
    }

    /// Ajoute une subdivision sous un compte existant et sans mouvement.
    pub fn ajouter_compte(
        &mut self,
        acteur: &Utilisateur,
        numero: &NumeroCompte,
        libelle: &str,
    ) -> Resultat<()> {
        let numero = numero.as_str();
        let libelle = libelle.trim();
        if libelle.is_empty() {
            return Err(refus("Le libellé du compte est obligatoire.", &[]));
        }
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            let present = |n: &str| -> Resultat<bool> {
                Ok(tx
                    .query_row("SELECT 1 FROM compte WHERE numero = ?1", [n], |_| Ok(()))
                    .optional()?
                    .is_some())
            };
            if present(numero)? {
                return Err(refus("Le compte {} existe déjà.", &[&numero]));
            }
            let mut parents = Vec::new();
            for longueur in 2..numero.len() {
                if present(&numero[..longueur])? {
                    parents.push(&numero[..longueur]);
                }
            }
            if parents.is_empty() {
                return Err(refus(
                    "Le compte {} ne prolonge aucun compte existant.",
                    &[&numero],
                ));
            }
            if let Some(dormant) = dormant_au_dessus(tx, numero)? {
                return Err(refus(
                    "Le compte {} est en sommeil (fermé) : réveillez-le d'abord.",
                    &[&dormant],
                ));
            }
            // La clôture impute le résultat à ces deux comptes.
            if let Some(resultat) = ["131", "139"]
                .into_iter()
                .find(|r| numero.starts_with(r) && numero.len() > r.len())
            {
                return Err(refus(
                    "Le compte {} reçoit le résultat à la clôture : il ne se subdivise pas.",
                    &[&resultat],
                ));
            }
            for parent in parents {
                if a_un_releve(tx, parent, "annule_le IS NULL")? {
                    return Err(refus(
                        "Le compte {} porte un relevé de banque : il ne se subdivise pas.",
                        &[&parent],
                    ));
                }
                if a_des_mouvements(tx, parent)? {
                    return Err(refus(
                        "Le compte {} a déjà des écritures : il ne se subdivise plus.",
                        &[&parent],
                    ));
                }
            }
            tx.execute(
                "INSERT INTO compte VALUES (?1, ?2, 0, 0)",
                [numero, libelle],
            )?;
            journaliser(
                tx,
                &a.identifiant,
                ("compte", numero, "creation"),
                None,
                Some(json!({ "libelle": libelle })),
            )
        })
    }

    /// Mise en sommeil (`ferme`) ou réveil. Choix du logiciel : aucun compte
    /// ouvert sous un compte en sommeil, sans quoi le sommeil d'un compte
    /// subdivisé n'aurait aucun effet à la saisie.
    pub fn fermer_compte(
        &mut self,
        acteur: &Utilisateur,
        numero: &NumeroCompte,
        ferme: bool,
    ) -> Resultat<()> {
        let numero = numero.as_str();
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            let avant: Option<(String, bool, bool)> = tx
                .query_row(
                    "SELECT libelle, officiel, ferme FROM compte WHERE numero = ?1",
                    [numero],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((libelle, officiel, etait_ferme)) = avant else {
                return Err(refus("Compte absent du plan : {}.", &[&numero]));
            };
            // Un second envoi ne s'inscrit pas à l'audit.
            if etait_ferme == ferme {
                let message = if ferme {
                    "Le compte {} est déjà en sommeil (fermé)."
                } else {
                    "Le compte {} n'est pas en sommeil."
                };
                return Err(refus(message, &[&numero]));
            }
            if ferme {
                let ouvert: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM compte
                         WHERE numero > ?1 AND numero < ?1 || ':' AND ferme = 0)",
                    [numero],
                    |r| r.get(0),
                )?;
                if ouvert {
                    return Err(refus(
                        "Le compte {} a des sous-comptes actifs : mettez-les d'abord en sommeil.",
                        &[&numero],
                    ));
                }
            } else if let Some(dormant) = dormant_au_dessus(tx, numero)? {
                return Err(refus(
                    "Le compte {} est en sommeil (fermé) : réveillez-le d'abord.",
                    &[&dormant],
                ));
            }
            tx.execute(
                "UPDATE compte SET ferme = ?1 WHERE numero = ?2",
                params![ferme, numero],
            )?;
            let etat = |f: bool| json!({ "libelle": libelle, "officiel": officiel, "ferme": f });
            let action = if ferme { "fermeture" } else { "reouverture" };
            journaliser(
                tx,
                &a.identifiant,
                ("compte", numero, action),
                Some(etat(etait_ferme)),
                Some(etat(ferme)),
            )
        })
    }

    /// Supprime une subdivision de l'entreprise, jamais mouvementée.
    pub fn supprimer_compte(
        &mut self,
        acteur: &Utilisateur,
        numero: &NumeroCompte,
    ) -> Resultat<()> {
        let numero = numero.as_str();
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            let avant: Option<(String, bool)> = tx
                .query_row(
                    "SELECT libelle, ferme FROM compte WHERE numero = ?1 AND officiel = 0",
                    [numero],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let subdivise: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM compte WHERE numero > ?1 AND numero < ?1 || ':')",
                [numero],
                |r| r.get(0),
            )?;
            let (Some((libelle, ferme)), false) =
                (avant, subdivise || a_des_mouvements(tx, numero)?)
            else {
                return Err(refus(
                    "Le compte {} ne se supprime pas : fermez-le.",
                    &[&numero],
                ));
            };
            let rattache: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM tiers_compte WHERE compte = ?1)",
                [numero],
                |r| r.get(0),
            )?;
            if rattache {
                return Err(refus(
                    "Le compte {} est rattaché à un tiers : détachez-le d'abord.",
                    &[&numero],
                ));
            }
            if let Some(usage) = usage_du_compte(tx, numero)? {
                return Err(refus(
                    "Le compte {} sert {} : il ne se supprime pas.",
                    &[&numero, &usage],
                ));
            }
            tx.execute("DELETE FROM compte WHERE numero = ?1", [numero])?;
            journaliser(
                tx,
                &a.identifiant,
                ("compte", numero, "suppression"),
                Some(json!({ "libelle": libelle, "officiel": false, "ferme": ferme })),
                None,
            )
        })
    }

    pub fn journaux(&self, acteur: &Utilisateur) -> Resultat<Vec<Journal>> {
        exiger(&self.conn, acteur, Droit::Consulter)?;
        let mut requete = self
            .conn
            .prepare("SELECT code, libelle FROM journal ORDER BY code")?;
        let lignes = requete
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        lignes
            .into_iter()
            .map(|(code, libelle)| {
                Ok(Journal {
                    code: CodeJournal::try_from(code)?,
                    libelle,
                })
            })
            .collect()
    }

    /// Remet les journaux par défaut qui manquent (dossier créé sans eux).
    pub fn creer_journaux_par_defaut(&mut self, acteur: &Utilisateur) -> Resultat<()> {
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            inserer_journaux(tx)?;
            journaliser(
                tx,
                &a.identifiant,
                ("journal", "defaut", "enregistrement"),
                None,
                None,
            )
        })
    }

    /// Crée un journal, ou change le libellé d'un journal existant.
    pub fn enregistrer_journal(
        &mut self,
        acteur: &Utilisateur,
        code: &CodeJournal,
        libelle: &str,
    ) -> Resultat<()> {
        let libelle = libelle.trim();
        if libelle.is_empty() {
            return Err(refus("Le libellé du journal est obligatoire.", &[]));
        }
        ecrire(&mut self.conn, acteur, Droit::Parametrer, |tx, a| {
            let avant: Option<String> = tx
                .query_row(
                    "SELECT libelle FROM journal WHERE code = ?1",
                    [code.as_str()],
                    |r| r.get(0),
                )
                .optional()?;
            let sql = if avant.is_some() {
                "UPDATE journal SET libelle = ?2 WHERE code = ?1"
            } else {
                "INSERT INTO journal VALUES (?1, ?2)"
            };
            tx.execute(sql, [code.as_str(), libelle])?;
            journaliser(
                tx,
                &a.identifiant,
                ("journal", code.as_str(), "enregistrement"),
                avant.map(|l| json!({ "libelle": l })),
                Some(json!({ "libelle": libelle })),
            )
        })
    }
}
