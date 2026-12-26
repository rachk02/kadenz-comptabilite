//! Journal d'audit à l'écran : lecture seule, par pages, réservée à
//! l'administrateur par le stockage. Des valeurs enregistrées, seuls les champs
//! nommés dans [`element`] sont montrés : rien d'autre ne sort de la base.

use std::cell::RefCell;
use std::sync::mpsc::Sender;

use chrono::NaiveDate;
use compta_stockage::{
    Dossier, EntreeAudit, FiltreAudit, LigneAudit, PageAudit, Resultat, Role, Utilisateur,
};
use serde_json::Value;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::lettrage::{textes, travailler};
use crate::saisie::{date, ecrire_date};
use crate::session::Ordre;
use crate::{AuditApi, FenetrePrincipale, LigneAuditUi};

const PAR_PAGE: usize = 100;

/// Ce que le logiciel inscrit : (entité, action, libellé).
const OPERATIONS: &[(&str, &str, &str)] = &[
    ("utilisateur", "connexion", "Connexion"),
    (
        "utilisateur",
        "creation",
        "Création d'un compte utilisateur",
    ),
    (
        "utilisateur",
        "modification",
        "Modification d'un compte utilisateur",
    ),
    (
        "utilisateur",
        "changement_mot_de_passe",
        "Changement de mot de passe",
    ),
    (
        "utilisateur",
        "reinitialisation_mot_de_passe",
        "Réinitialisation d'un mot de passe",
    ),
    ("brouillon", "creation", "Brouillard enregistré"),
    ("brouillon", "modification", "Brouillard modifié"),
    ("brouillon", "suppression", "Brouillard supprimé"),
    ("brouillon", "validation", "Brouillard validé"),
    ("ecriture", "validation", "Validation d'une écriture"),
    ("ecriture", "correction", "Correction d'une écriture"),
    ("ecriture", "report_a_nouveaux", "Report des à-nouveaux"),
    ("piece_jointe", "ajout", "Ajout d'une pièce jointe"),
    ("piece_jointe", "retrait", "Retrait d'une pièce jointe"),
    ("piece_jointe", "validation", "Pièce jointe validée"),
    (
        "ventilation_smt",
        "modification",
        "Ventilation d'une écriture par rubrique",
    ),
    (
        "ventilation_smt",
        "ajout sur exercice clos",
        "Ventilation ajoutée sur un exercice clos",
    ),
    ("lettrage", "creation", "Lettrage"),
    ("lettrage", "annulation", "Annulation d'un lettrage"),
    ("releve", "import", "Import d'un relevé bancaire"),
    ("releve", "annulation", "Annulation d'un relevé bancaire"),
    ("pointage", "creation", "Pointage bancaire"),
    ("pointage", "annulation", "Annulation d'un pointage"),
    ("tiers", "enregistrement", "Enregistrement d'un tiers"),
    ("compte", "creation", "Création d'un compte comptable"),
    (
        "compte",
        "modification",
        "Modification d'un compte comptable",
    ),
    ("compte", "suppression", "Suppression d'un compte comptable"),
    ("compte", "fermeture", "Fermeture d'un compte comptable"),
    ("compte", "reouverture", "Réouverture d'un compte comptable"),
    (
        "journal",
        "enregistrement",
        "Enregistrement d'un code de journal",
    ),
    ("modele", "creation", "Création d'un modèle d'écriture"),
    (
        "modele",
        "modification",
        "Modification d'un modèle d'écriture",
    ),
    (
        "modele",
        "suppression",
        "Suppression d'un modèle d'écriture",
    ),
    ("exercice", "creation", "Création d'un exercice"),
    ("exercice", "cloture", "Clôture d'un exercice"),
    ("periode", "cloture", "Clôture d'une période"),
    (
        "horloge",
        "confirmation_cloture",
        "Date du poste confirmée à la clôture",
    ),
    ("import", "import", "Import d'écritures"),
    ("edition", "production", "Édition ou export d'un document"),
    ("sauvegarde", "reglage", "Réglage des sauvegardes"),
    ("sauvegarde", "sauvegarde_manuelle", "Sauvegarde manuelle"),
    (
        "sauvegarde",
        "restauration",
        "Restauration d'une sauvegarde",
    ),
    ("dossier", "creation", "Création du dossier"),
    (
        "dossier",
        "modification",
        "Modification de la fiche de l'entreprise",
    ),
    ("parametre", "modification", "Modification d'un réglage"),
];

/// Choix du filtre « Action », après « Toutes les actions » : libellé, puis les
/// entités retenues et, si la liste n'est pas vide, les seules actions.
const FAMILLES: &[(&str, &[&str], &[&str])] = &[
    ("Connexions", &["utilisateur"], &["connexion"]),
    (
        "Comptes utilisateurs",
        &["utilisateur"],
        &[
            "creation",
            "modification",
            "changement_mot_de_passe",
            "reinitialisation_mot_de_passe",
        ],
    ),
    (
        "Brouillard et écritures",
        &["brouillon", "ecriture", "piece_jointe", "ventilation_smt"],
        &[],
    ),
    (
        "Validations",
        &["brouillon", "ecriture", "piece_jointe"],
        &["validation"],
    ),
    (
        "Lettrage et banque",
        &["lettrage", "releve", "pointage"],
        &[],
    ),
    (
        "Plan, journaux et modèles",
        &["compte", "journal", "modele"],
        &[],
    ),
    ("Tiers", &["tiers"], &[]),
    (
        "Clôtures et exercices",
        &["periode", "exercice", "horloge"],
        &[],
    ),
    ("Imports et éditions", &["import", "edition"], &[]),
    ("Sauvegardes", &["sauvegarde"], &[]),
    ("Dossier et réglages", &["dossier", "parametre"], &[]),
];

/// Couples retenus par le choix `rang` du filtre ; vide pour « Toutes ».
fn operations(rang: i32) -> Vec<(String, String)> {
    let Some((_, entites, actions)) = usize::try_from(rang - 1).ok().and_then(|r| FAMILLES.get(r))
    else {
        return Vec::new();
    };
    OPERATIONS
        .iter()
        .filter(|(e, a, _)| entites.contains(e) && (actions.is_empty() || actions.contains(a)))
        .map(|(e, a, _)| (e.to_string(), a.to_string()))
        .collect()
}

fn libelle(entite: &str, action: &str) -> &'static str {
    OPERATIONS
        .iter()
        .find(|(e, a, _)| *e == entite && *a == action)
        .map_or("Autre opération", |o| o.2)
}

fn role(code: &str) -> &'static str {
    match Role::depuis_code(code) {
        Some(Role::Administrateur) => "Administrateur",
        Some(Role::Comptable) => "Comptable",
        Some(Role::Saisie) => "Saisie",
        Some(Role::Consultation) => "Consultation",
        None => "",
    }
}

/// « 2027-03-05 » ou « 2027-03-05T10:00:00 » écrit à la française.
fn jour(iso: &str) -> String {
    iso.get(..10)
        .and_then(|t| NaiveDate::parse_from_str(t, "%Y-%m-%d").ok())
        .map_or_else(String::new, ecrire_date)
}

/// Sur quoi porte la ligne. Liste fermée des champs montrés.
fn element(e: &EntreeAudit) -> String {
    let champ = |v: &Option<Value>, cle: &str| -> Option<String> {
        match v.as_ref()?.get(cle)? {
            Value::String(t) if !t.is_empty() => Some(t.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    };
    let apres = |cle: &str| champ(&e.apres, cle);
    let joint = |parties: &[Option<String>]| {
        parties
            .iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    };
    let id = &e.entite_id;
    match (e.entite.as_str(), e.action.as_str()) {
        ("utilisateur", "connexion") => String::new(),
        ("utilisateur", _) => {
            let actif = e.apres.as_ref().and_then(|v| v.get("actif")?.as_bool());
            joint(&[
                Some(id.clone()),
                apres("nom_complet"),
                apres("role").map(|r| format!("rôle {}", role(&r))),
                (actif == Some(false)).then(|| "compte désactivé".to_string()),
            ])
        }
        ("brouillon", _) => format!("Brouillard n° {id}"),
        ("ecriture", _) => match (apres("journal"), apres("numero"), apres("exercice")) {
            (Some(j), Some(n), Some(x)) => format!("Journal {j}, n° {n}, exercice {x}"),
            _ => String::new(),
        },
        // La clé est « exercice journal numéro ».
        ("ventilation_smt", _) => match id.split(' ').collect::<Vec<_>>()[..] {
            [x, j, n] => format!("Journal {j}, n° {n}, exercice {x}"),
            _ => String::new(),
        },
        ("piece_jointe", _) => apres("nom")
            .or_else(|| champ(&e.avant, "nom"))
            .unwrap_or_default(),
        // L'annulation n'inscrit que le numéro.
        ("lettrage", "annulation") => format!("Lettrage n° {id}"),
        ("pointage", "annulation") => format!("Pointage n° {id}"),
        ("releve", "annulation") => format!("Relevé n° {id}"),
        ("lettrage" | "pointage", _) => {
            apres("compte").map_or_else(String::new, |c| format!("Compte {c}"))
        }
        ("releve", _) => joint(&[apres("nom"), apres("compte").map(|c| format!("compte {c}"))]),
        ("tiers", _) => apres("nom").unwrap_or_default(),
        ("compte", _) => joint(&[
            Some(id.clone()),
            apres("libelle").or_else(|| champ(&e.avant, "libelle")),
        ]),
        ("journal", _) if id == "defaut" => "Journaux par défaut".to_string(),
        ("journal", _) => joint(&[Some(id.clone()), apres("libelle")]),
        ("modele", _) => apres("nom")
            .or_else(|| apres("libelle"))
            .or_else(|| champ(&e.avant, "nom"))
            .unwrap_or_default(),
        ("exercice", _) => format!("Exercice {id}"),
        ("periode", _) => {
            let fin = apres("fin").map(|f| format!(" au {}", jour(&f)));
            format!("Période du {}{}", jour(id), fin.unwrap_or_default())
        }
        ("horloge", _) => format!("Date du poste : {}", jour(id)),
        ("import", _) => joint(&[
            apres("nom"),
            apres("ecritures").map(|n| format!("écritures : {n}")),
        ]),
        ("edition", _) => joint(&[apres("titre"), apres("format")]),
        ("sauvegarde", "reglage") => String::new(),
        ("sauvegarde", _) => apres("fichier").unwrap_or_default(),
        ("dossier", _) => apres("raison_sociale").unwrap_or_default(),
        ("parametre", _) => reglage(id),
        _ => String::new(),
    }
}

/// Nom d'un réglage connu ; vide pour les autres.
fn reglage(cle: &str) -> String {
    let fixe = match cle {
        compta_stockage::ENTREPRISE_INDIVIDUELLE => "Entreprise individuelle",
        "tva.taux" => "Taux de TVA",
        "tva.journaux_de_liquidation" => "Journaux de liquidation de la TVA",
        "etats.rattachements" => "Rattachements des états",
        _ => "",
    };
    if !fixe.is_empty() {
        return fixe.to_string();
    }
    if let Some(compte) = cle.strip_prefix("releve_lecture_") {
        return format!("Lecture des relevés du compte {compte}");
    }
    [
        ("etats.flux.", "Tableau des flux"),
        ("etats.notes.", "Notes annexes"),
        ("etats.repartition.", "Répartition pour les états"),
        ("etats.tableaux.", "Tableaux des notes annexes"),
    ]
    .iter()
    .find_map(|(prefixe, nom)| Some(format!("{nom}, exercice {}", cle.strip_prefix(prefixe)?)))
    .unwrap_or_default()
}

/// Une restauration est inscrite hors de tout compte, sous le nom Windows.
fn nom_hors_compte(auteur: &str) -> String {
    match auteur.strip_prefix("Windows : ") {
        Some(nom) => format!("Session Windows {nom}"),
        None => auteur.to_string(),
    }
}

/// (nom inscrit au journal, nom montré), les comptes puis les autres auteurs.
fn auteurs(d: &Dossier, u: &Utilisateur) -> Resultat<Vec<(String, String)>> {
    let mut auteurs: Vec<(String, String)> = d
        .utilisateurs(u)?
        .into_iter()
        .map(|c| {
            let montre = format!("{} ({})", c.nom_complet, c.identifiant);
            (c.identifiant, montre)
        })
        .collect();
    for inscrit in d.auteurs_audit(u)? {
        if !auteurs.iter().any(|a| a.0 == inscrit) {
            let montre = nom_hors_compte(&inscrit);
            auteurs.push((inscrit, montre));
        }
    }
    Ok(auteurs)
}

/// La correction et le report ne gardent que le rang de l'écriture : sa
/// désignation vient de la ligne lue.
fn sur_quoi(e: &EntreeAudit, ecriture: Option<&(String, u32, String)>) -> String {
    let Some((journal, numero, exercice)) = ecriture else {
        return element(e);
    };
    let designation = format!("Journal {journal}, n° {numero}, exercice {exercice}");
    match e
        .apres
        .as_ref()
        .and_then(|v| v.get("exercice_reporte")?.as_str())
    {
        Some(reporte) => format!("{designation}, exercice reporté : {reporte}"),
        None => designation,
    }
}

fn ligne_lue(l: &LigneAudit, auteurs: &[(String, String)]) -> (String, String, String, String) {
    let (date, nom, operation, _) = ligne(&l.entree, auteurs);
    (
        date,
        nom,
        operation,
        sur_quoi(&l.entree, l.ecriture.as_ref()),
    )
}

fn ligne(e: &EntreeAudit, auteurs: &[(String, String)]) -> (String, String, String, String) {
    let heure = e.date.get(11..).unwrap_or_default();
    let nom = auteurs
        .iter()
        .find(|a| a.0 == e.utilisateur)
        .map_or_else(|| nom_hors_compte(&e.utilisateur), |a| a.1.clone());
    (
        format!("{}\n{heure}", jour(&e.date)),
        nom,
        libelle(&e.entite, &e.action).to_string(),
        element(e),
    )
}

/// Filtre saisi ; le message si une date ne se lit pas.
fn filtre(
    du: &str,
    au: &str,
    utilisateur: Option<String>,
    action: i32,
) -> Result<FiltreAudit, &'static str> {
    let lire = |texte: &str| {
        if texte.trim().is_empty() {
            Ok(None)
        } else {
            date(texte)
                .map(Some)
                .ok_or("Écrivez la date sous la forme jj/mm/aaaa.")
        }
    };
    let (du, au) = (lire(du)?, lire(au)?);
    if du.zip(au).is_some_and(|(du, au)| du > au) {
        return Err("La date « Du » doit précéder la date « Au ».");
    }
    Ok(FiltreAudit {
        du,
        au,
        utilisateur,
        operations: operations(action),
    })
}

#[derive(Default)]
struct Etat {
    envoi: Option<Sender<Ordre>>,
    /// (nom inscrit, nom montré), dans l'ordre du filtre après « Tous ».
    auteurs: Vec<(String, String)>,
    filtre: FiltreAudit,
    /// Repère de chaque page ouverte, la première comprise.
    reperes: Vec<Option<i64>>,
    /// Repère de la page suivante, s'il y en a une.
    suivant: Option<i64>,
    /// Change à chaque demande : une réponse périmée est jetée.
    tour: u64,
    /// Change avec le dossier.
    dossier: u64,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

fn etat<T>(f: impl FnOnce(&mut Etat) -> T) -> T {
    ETAT.with_borrow_mut(f)
}

fn api(f: &FenetrePrincipale) -> AuditApi<'_> {
    f.global::<AuditApi>()
}

fn nouveau_tour() -> u64 {
    etat(|e| {
        e.tour += 1;
        e.tour
    })
}

/// Lit la page du dernier repère.
fn charger(f: &FenetrePrincipale) {
    let tour = nouveau_tour();
    let (envoi, filtre, repere) = etat(|e| {
        (
            e.envoi.clone(),
            e.filtre.clone(),
            e.reperes.last().copied().flatten(),
        )
    });
    api(f).set_attente(true);
    travailler(
        envoi,
        move |d, u| d.journal_audit(u, &filtre, repere, PAR_PAGE),
        move |f, resultat| {
            if etat(|e| e.tour) == tour {
                montrer(f, resultat);
            }
        },
    );
}

fn montrer(f: &FenetrePrincipale, resultat: Result<PageAudit, String>) {
    let a = api(f);
    a.set_attente(false);
    a.set_lu(true);
    let page = match resultat {
        Ok(page) => page,
        Err(message) => {
            a.set_message(message.into());
            a.set_lignes(ModelRc::new(VecModel::default()));
            a.set_anciennes(false);
            return;
        }
    };
    a.set_message("".into());
    let lignes = etat(|e| {
        // La première page fige le haut du journal : les lignes écrites
        // ensuite ne décalent pas les suivantes.
        if e.reperes.len() == 1
            && e.reperes[0].is_none()
            && let Some(premiere) = page.lignes.first()
        {
            e.reperes[0] = Some(premiere.id + 1);
        }
        e.suivant = page.lignes.last().map(|l| l.id).filter(|_| page.suite);
        a.set_page(e.reperes.len() as i32);
        page.lignes
            .iter()
            .map(|l| {
                let (date, utilisateur, operation, element) = ligne_lue(l, &e.auteurs);
                LigneAuditUi {
                    date: date.into(),
                    utilisateur: utilisateur.into(),
                    operation: operation.into(),
                    element: element.into(),
                }
            })
            .collect::<Vec<_>>()
    });
    a.set_anciennes(page.suite);
    a.set_lignes(ModelRc::new(VecModel::from(lignes)));
}

/// Applique les filtres à l'écran et revient à la première page. Pendant la
/// frappe (`valide` faux), une date incomplète attend sans rien dire.
fn filtrer(f: &FenetrePrincipale, valide: bool) {
    let a = api(f);
    let (du, au) = (a.get_du(), a.get_au());
    let utilisateur = usize::try_from(a.get_compte() - 1)
        .ok()
        .and_then(|r| etat(|e| e.auteurs.get(r).map(|x| x.0.clone())));
    match filtre(&du, &au, utilisateur, a.get_action()) {
        Ok(voulu) => {
            a.set_erreur_date("".into());
            let change = etat(|e| {
                let change = voulu != e.filtre;
                if change {
                    e.filtre = voulu;
                    e.reperes = vec![None];
                }
                change
            });
            if change {
                charger(f);
            }
        }
        Err(message) => {
            let fini = |t: &str| t.trim().is_empty() || t.trim().len() >= 10;
            let dit = if valide || (fini(&du) && fini(&au)) {
                message
            } else {
                ""
            };
            a.set_erreur_date(dit.into());
        }
    }
}

/// À l'ouverture de la page : les comptes, puis les lignes les plus récentes.
fn ouvrir(f: &FenetrePrincipale) {
    let envoi = etat(|e| e.envoi.clone());
    api(f).set_actions(textes(
        std::iter::once("Toutes les actions")
            .chain(FAMILLES.iter().map(|x| x.0))
            .map(String::from),
    ));
    let dossier = etat(|e| e.dossier);
    travailler(
        envoi,
        |d, u| auteurs(d, u),
        move |f, resultat| {
            if etat(|e| e.dossier) != dossier {
                return;
            }
            let a = api(f);
            let liste = match resultat {
                Ok(liste) => liste,
                Err(message) => {
                    montrer(f, Err(message));
                    return;
                }
            };
            // Le compte choisi reste choisi si la liste a changé.
            let choisi = etat(|e| e.filtre.utilisateur.clone());
            a.set_comptes(textes(
                std::iter::once("Tous les utilisateurs".to_string())
                    .chain(liste.iter().map(|x| x.1.clone())),
            ));
            let rang = choisi
                .and_then(|c| liste.iter().position(|x| x.0 == c))
                .map_or(0, |r| r as i32 + 1);
            etat(|e| {
                e.auteurs = liste;
                e.reperes = vec![None];
            });
            a.set_compte(rang);
            charger(f);
        },
    );
}

fn oublier(f: &FenetrePrincipale) {
    etat(|e| {
        *e = Etat {
            envoi: e.envoi.take(),
            tour: e.tour + 1,
            dossier: e.dossier + 1,
            ..Etat::default()
        }
    });
    let a = api(f);
    a.set_du("".into());
    a.set_au("".into());
    a.set_compte(0);
    a.set_action(0);
    a.set_comptes(textes(Vec::new()));
    a.set_lignes(ModelRc::new(VecModel::default()));
    a.set_page(1);
    a.set_anciennes(false);
    a.set_attente(false);
    a.set_lu(false);
    a.set_erreur_date("".into());
    a.set_message("".into());
}

pub(crate) fn installer(f: &FenetrePrincipale, envoi: Sender<Ordre>) {
    etat(|e| e.envoi = Some(envoi));
    let faible = f.as_weak();
    let avec = move |geste: fn(&FenetrePrincipale)| {
        let faible = faible.clone();
        move || {
            if let Some(f) = faible.upgrade() {
                geste(&f);
            }
        }
    };
    let a = api(f);
    a.on_ouvrir(avec(ouvrir));
    a.on_oublier(avec(oublier));
    a.on_voir_anciennes(avec(|f| {
        if !api(f).get_attente()
            && let Some(suivant) = etat(|e| e.suivant.take())
        {
            etat(|e| e.reperes.push(Some(suivant)));
            charger(f);
        }
    }));
    a.on_voir_recentes(avec(|f| {
        let recule =
            !api(f).get_attente() && etat(|e| e.reperes.len() > 1 && e.reperes.pop().is_some());
        if recule {
            charger(f);
        }
    }));
    a.on_effacer(avec(|f| {
        let a = api(f);
        a.set_du("".into());
        a.set_au("".into());
        a.set_compte(0);
        a.set_action(0);
        filtrer(f, true);
    }));
    let faible = f.as_weak();
    a.on_filtrer(move |valide| {
        if let Some(f) = faible.upgrade() {
            filtrer(&f, valide);
        }
    });
}

#[cfg(test)]
mod essais {
    use serde_json::json;

    use super::*;

    fn entree(entite: &str, action: &str, id: &str, apres: Value) -> EntreeAudit {
        EntreeAudit {
            date: "2027-03-05T09:08:07".into(),
            utilisateur: "aïcha".into(),
            entite: entite.into(),
            entite_id: id.into(),
            action: action.into(),
            avant: None,
            apres: Some(apres),
        }
    }

    #[test]
    fn aucun_champ_hors_liste_ne_sort() {
        let secrets = json!({ "mot_de_passe": "sésame", "empreinte": "abc123",
            "dossier": "C:/secret", "valeur": "clé" });
        let entites = OPERATIONS
            .iter()
            .map(|o| (o.0, o.1))
            .chain([("inconnue", "inconnue")]);
        for (entite, action) in entites {
            let (date, nom, operation, element) =
                ligne(&entree(entite, action, "7", secrets.clone()), &[]);
            let tout = format!("{date}{nom}{operation}{element}");
            for secret in ["sésame", "abc123", "secret", "clé"] {
                assert!(!tout.contains(secret), "{entite} {action} : {tout}");
            }
        }
    }

    #[test]
    fn lignes_en_langage_courant() {
        let auteurs = [("aïcha".to_string(), "Aïcha Traoré (aïcha)".to_string())];
        let e = entree(
            "ecriture",
            "validation",
            "12",
            json!({ "journal": "VT", "numero": 3, "exercice": "2027" }),
        );
        assert_eq!(
            ligne(&e, &auteurs),
            (
                "05/03/2027\n09:08:07".into(),
                "Aïcha Traoré (aïcha)".into(),
                "Validation d'une écriture".into(),
                "Journal VT, n° 3, exercice 2027".into()
            )
        );
        let e = entree(
            "periode",
            "cloture",
            "2027-01-01",
            json!({ "fin": "2027-01-31" }),
        );
        assert_eq!(element(&e), "Période du 01/01/2027 au 31/01/2027");
        assert_eq!(libelle("nouveau", "genre"), "Autre opération");
        assert_eq!(nom_hors_compte("Windows : Élise"), "Session Windows Élise");
    }

    #[test]
    fn chaque_ligne_dit_sur_quoi_elle_porte() {
        let nom = |entite, action, id| element(&entree(entite, action, id, json!({})));
        assert_eq!(
            libelle("utilisateur", "reinitialisation_mot_de_passe"),
            "Réinitialisation d'un mot de passe"
        );
        assert!(
            operations(2)
                .iter()
                .any(|o| o.1 == "reinitialisation_mot_de_passe")
        );
        assert_eq!(nom("lettrage", "annulation", "4"), "Lettrage n° 4");
        assert_eq!(nom("pointage", "annulation", "5"), "Pointage n° 5");
        assert_eq!(nom("releve", "annulation", "6"), "Relevé n° 6");
        assert_eq!(
            nom("journal", "enregistrement", "defaut"),
            "Journaux par défaut"
        );
        assert_eq!(nom("parametre", "modification", "tva.taux"), "Taux de TVA");
        assert_eq!(
            nom("parametre", "modification", "etats.notes.2027"),
            "Notes annexes, exercice 2027"
        );
        let ecriture = ("AN".to_string(), 1, "2028".to_string());
        let report = entree(
            "ecriture",
            "report_a_nouveaux",
            "9",
            json!({ "exercice_reporte": "2027" }),
        );
        assert_eq!(
            sur_quoi(&report, Some(&ecriture)),
            "Journal AN, n° 1, exercice 2028, exercice reporté : 2027"
        );
        let correction = entree("ecriture", "correction", "9", json!({ "correction": 10 }));
        assert_eq!(
            sur_quoi(&correction, Some(&ecriture)),
            "Journal AN, n° 1, exercice 2028"
        );
    }

    #[test]
    fn chaque_action_se_filtre() {
        for (entite, action, _) in OPERATIONS {
            let couple = (entite.to_string(), action.to_string());
            assert!(
                (1..=FAMILLES.len() as i32).any(|r| operations(r).contains(&couple)),
                "{couple:?}"
            );
        }
        assert!((1..=FAMILLES.len() as i32).all(|r| !operations(r).is_empty()));
        assert!(operations(0).is_empty());
    }

    #[test]
    fn filtres_saisis() {
        let f = filtre("01/03/2027", "05032027", None, 0).unwrap();
        assert_eq!(f.du, NaiveDate::from_ymd_opt(2027, 3, 1));
        assert_eq!(f.au, NaiveDate::from_ymd_opt(2027, 3, 5));
        assert!(filtre("31/02/2027", "", None, 0).is_err());
        assert!(filtre("05/03/2027", "01/03/2027", None, 0).is_err());
    }
}
