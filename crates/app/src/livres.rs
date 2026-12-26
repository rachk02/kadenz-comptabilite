//! Journaux, grand-livre et balance à l'écran. La base n'est lue que par le fil de
//! travail ([`Lecteur`]) ; le fil de l'interface reçoit des textes prêts, par tranches,
//! et jette toute réponse d'un choix abandonné.

mod export;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use compta_domaine::livres::{Balance, BalanceGenerale, Cumuls, LigneBalance};
use compta_domaine::{CodeJournal, Erreur, Montant, NumeroCompte, RefEcriture, Sens};
use compta_stockage::{
    Dossier, Droit, Filtre, JOURNAL_A_NOUVEAUX, LigneLivre, PlanCorrection, Resultat, Utilisateur,
};
use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, VecModel};

use crate::session::Lecteur;
use crate::{FenetrePrincipale, LigneFicheUi, LivresApi, PieceFicheUi, RangeeUi};

/// Lignes lues à la fois.
const TRANCHE: usize = 100;
const PANNE: &str = "La lecture s'est arrêtée sur une erreur inattendue.";
const MOIS: [&str; 12] = [
    "Janvier",
    "Février",
    "Mars",
    "Avril",
    "Mai",
    "Juin",
    "Juillet",
    "Août",
    "Septembre",
    "Octobre",
    "Novembre",
    "Décembre",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Vue {
    #[default]
    Journal,
    GrandLivre,
    Balance,
    Compte,
    Centralisation,
}

const VUES: [Vue; 5] = [
    Vue::Journal,
    Vue::GrandLivre,
    Vue::Balance,
    Vue::Compte,
    Vue::Centralisation,
];

/// Ce qu'on veut lire : les rangs des listes déroulantes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Choix {
    vue: Vue,
    /// -1 : le dernier exercice.
    exercice: i32,
    /// 0 : tout l'exercice ; sinon le rang de la période, à partir de 1.
    periode: usize,
    /// 0 : tous les journaux.
    journal: usize,
    /// Début de numéro cherché (grand-livre) ou compte ouvert (compte).
    compte: String,
    tiers: bool,
    /// Cherché dans le journal : libellé, pièce, compte, montant.
    recherche: String,
}

/// Une ligne prête à afficher, et ce qu'elle ouvre.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Rangee {
    cellules: Vec<String>,
    titre: String,
    fort: bool,
    ecriture: Option<RefEcriture>,
    compte: String,
}

#[derive(Debug, Default)]
struct Listes {
    exercices: Vec<String>,
    exercice: usize,
    periodes: Vec<String>,
    journaux: Vec<String>,
}

#[derive(Debug, Default)]
struct Contenu {
    listes: Listes,
    total: usize,
    lignes: Vec<Rangee>,
    totaux: Vec<String>,
    resume: String,
    /// Rang de la ligne choisie avant la relecture.
    choisie: Option<usize>,
}

/// La ligne choisie, par ce qu'elle montre et non par son rang.
#[derive(Debug, Clone)]
struct Cle {
    ecriture: Option<RefEcriture>,
    compte: String,
    titre: String,
    rang: usize,
}

impl Cle {
    fn est(&self, r: &Rangee) -> bool {
        r.ecriture == self.ecriture && r.compte == self.compte && r.titre == self.titre
    }
}

/// Milliers séparés par une espace insécable ; franc CFA sans décimales.
fn montant(m: Montant) -> String {
    let unites = m.unites();
    let chiffres = unites.unsigned_abs().to_string();
    let mut texte = String::from(if unites < 0 { "-" } else { "" });
    for (i, c) in chiffres.chars().enumerate() {
        if i > 0 && (chiffres.len() - i).is_multiple_of(3) {
            texte.push('\u{a0}');
        }
        texte.push(c);
    }
    texte
}

/// Une case de colonne débit ou crédit : vide quand il n'y a rien.
fn case(m: Montant) -> String {
    if m == Montant::ZERO {
        String::new()
    } else {
        montant(m)
    }
}

fn jour(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

fn mois(annee: i32, mois: u32) -> String {
    let nom = MOIS
        .get(mois.saturating_sub(1) as usize)
        .copied()
        .unwrap_or_default();
    format!("{nom} {annee}")
}

fn solde_dit(solde: Montant) -> String {
    match solde.unites() {
        0 => "soldé".into(),
        u if u > 0 => format!("{} débiteur", montant(solde)),
        u => format!("{} créditeur", montant(Montant::new(u.saturating_neg()))),
    }
}

fn ligne_livre(l: LigneLivre) -> Rangee {
    let (debit, credit) = match l.sens {
        Sens::Debit => (montant(l.montant), String::new()),
        Sens::Credit => (String::new(), montant(l.montant)),
    };
    Rangee {
        cellules: vec![
            jour(l.date_enregistrement),
            l.ecriture.journal.as_str().into(),
            l.reference_piece,
            l.compte.as_str().into(),
            l.libelle,
            debit,
            credit,
        ],
        titre: String::new(),
        fort: false,
        ecriture: Some(l.ecriture),
        compte: l.compte.as_str().into(),
    }
}

fn totaux_livre(c: Cumuls) -> Vec<String> {
    let mut totaux = vec![String::new(); 7];
    totaux[4] = "Totaux".into();
    totaux[5] = montant(c.debit);
    totaux[6] = montant(c.credit);
    totaux
}

fn libelles(dossier: &Dossier, u: &Utilisateur) -> Resultat<HashMap<String, String>> {
    let comptes = dossier.comptes(u)?;
    Ok(compta_plan::libelles_affiches(
        comptes
            .iter()
            .map(|c| (c.numero.as_str(), c.libelle.as_str())),
    )
    .into_iter()
    .collect())
}

/// Grand-livre : par compte, solde à l'ouverture, mouvements avec solde progressif et
/// total. Les à-nouveaux font l'ouverture et ne sont pas des mouvements. `debut` est le
/// premier jour montré, `avant` la balance à la veille quand il suit celui de
/// l'exercice. Rend aussi le résumé quand un seul compte ou début de numéro est cherché.
struct GrandLivre<'a> {
    noms: &'a HashMap<String, String>,
    balance: BalanceGenerale,
    avant: BalanceGenerale,
    debut: NaiveDate,
    fin: NaiveDate,
}

fn solde_court(solde: i128) -> Resultat<String> {
    let valeur = i64::try_from(solde.unsigned_abs()).map_err(|_| Erreur::Depassement)?;
    let cote = match solde.signum() {
        1 => "\u{a0}D",
        -1 => "\u{a0}C",
        _ => "",
    };
    Ok(format!("{}{cote}", montant(Montant::new(valeur))))
}

fn somme(valeur: i128) -> Resultat<Montant> {
    Ok(Montant::new(
        i64::try_from(valeur).map_err(|_| Erreur::Depassement)?,
    ))
}

impl GrandLivre<'_> {
    fn ouverture(&self, compte: &str) -> Resultat<i128> {
        let lire = |b: &BalanceGenerale| -> Resultat<LigneBalance> {
            Ok(b.0
                .get(&NumeroCompte::try_from(compte.to_string())?)
                .copied()
                .unwrap_or_default())
        };
        let (ici, avant) = (lire(&self.balance)?, lire(&self.avant)?);
        Ok(
            i128::from(ici.ouverture.unites()) + i128::from(avant.mouvements.debit.unites())
                - i128::from(avant.mouvements.credit.unites()),
        )
    }

    /// `lignes` : celles des comptes montrés, compte par compte puis dans l'ordre du
    /// livre-journal ; `retenu` dit les comptes montrés.
    fn rangees(
        &self,
        lignes: Vec<LigneLivre>,
        retenu: impl Fn(&str) -> bool,
    ) -> Resultat<(Vec<Rangee>, Vec<String>, i128, Cumuls)> {
        let mut comptes: BTreeMap<String, (Vec<LigneLivre>, Option<RefEcriture>)> = BTreeMap::new();
        for numero in self.balance.0.keys() {
            if retenu(numero.as_str()) && self.ouverture(numero.as_str())? != 0 {
                comptes.entry(numero.as_str().into()).or_default();
            }
        }
        for l in lignes {
            let numero = l.compte.as_str().to_string();
            if !retenu(&numero) {
                continue;
            }
            let compte = comptes.entry(numero).or_default();
            if l.ecriture.journal.as_str() == JOURNAL_A_NOUVEAUX {
                compte.1 = Some(l.ecriture);
            } else {
                compte.0.push(l);
            }
        }
        let mut rangees = Vec::new();
        let (mut total_debit, mut total_credit, mut total_solde) = (0_i128, 0_i128, 0_i128);
        let mut ouvertures = 0_i128;
        let huit = |cellules: [&str; 4], debit: String, credit: String, solde: String| {
            let [date, journal, piece, libelle] = cellules.map(String::from);
            vec![
                date,
                journal,
                piece,
                String::new(),
                libelle,
                debit,
                credit,
                solde,
            ]
        };
        for (numero, (mouvements, a_nouveau)) in comptes {
            let nom = self.noms.get(&numero).map_or("", String::as_str);
            rangees.push(Rangee {
                titre: format!("{numero} {nom}").trim_end().to_string(),
                fort: true,
                compte: numero.clone(),
                ..Rangee::default()
            });
            let mut solde = self.ouverture(&numero)?;
            ouvertures += solde;
            rangees.push(Rangee {
                cellules: huit(
                    [&jour(self.debut), "", "", "Solde à l'ouverture"],
                    String::new(),
                    String::new(),
                    solde_court(solde)?,
                ),
                ecriture: a_nouveau,
                compte: numero.clone(),
                ..Rangee::default()
            });
            let (mut debit, mut credit) = (0_i128, 0_i128);
            for l in mouvements {
                let valeur = i128::from(l.montant.unites());
                match l.sens {
                    Sens::Debit => {
                        debit += valeur;
                        solde += valeur;
                    }
                    Sens::Credit => {
                        credit += valeur;
                        solde -= valeur;
                    }
                }
                let mut rangee = ligne_livre(l);
                rangee.cellules[3] = String::new();
                rangee.cellules.push(solde_court(solde)?);
                rangees.push(rangee);
            }
            rangees.push(Rangee {
                cellules: huit(
                    ["", "", "", &format!("Total du compte {numero}")],
                    montant(somme(debit)?),
                    montant(somme(credit)?),
                    solde_court(solde)?,
                ),
                fort: true,
                compte: numero,
                ..Rangee::default()
            });
            total_debit += debit;
            total_credit += credit;
            total_solde += solde;
        }
        let cumuls = Cumuls {
            debit: somme(total_debit)?,
            credit: somme(total_credit)?,
        };
        let mut totaux = Vec::new();
        if !rangees.is_empty() {
            totaux = totaux_livre(cumuls);
            totaux[4] = "Totaux des mouvements".into();
            totaux.push(solde_court(total_solde)?);
        }
        Ok((rangees, totaux, ouvertures, cumuls))
    }
}

/// Lit une vue. `entier` : listes, total et totaux avec la première tranche ; sinon la
/// seule tranche qui commence à `debut`.
fn consulter(
    dossier: &Dossier,
    u: &Utilisateur,
    choix: &Choix,
    debut: usize,
    entier: bool,
) -> Resultat<Contenu> {
    let calendrier = dossier.calendrier(u)?;
    let exercices = calendrier.exercices();
    let mut contenu = Contenu::default();
    let Some(rang) = crate::exercice::rang(&calendrier, choix.exercice) else {
        return Ok(contenu);
    };
    let exercice = &exercices[rang];
    let periodes = exercice.periodes();
    let periode = choix.periode.checked_sub(1).and_then(|p| periodes.get(p));
    let journaux = dossier.journaux(u)?;
    let journal = choix.journal.checked_sub(1).and_then(|j| journaux.get(j));
    if entier {
        contenu.listes = Listes {
            exercices: exercices.iter().map(|e| e.code().to_string()).collect(),
            exercice: rang,
            periodes: std::iter::once("Tout l'exercice".to_string())
                .chain(
                    periodes
                        .iter()
                        .map(|p| mois(p.debut.year(), p.debut.month())),
                )
                .collect(),
            journaux: std::iter::once("Tous les journaux".to_string())
                .chain(
                    journaux
                        .iter()
                        .map(|j| format!("{} {}", j.code.as_str(), j.libelle)),
                )
                .collect(),
        };
    }
    let au = periode.map(|p| p.fin);
    let date_fin = au.unwrap_or(exercice.fin());
    let mut filtre = Filtre {
        exercice: Some(exercice.code().clone()),
        du: periode.map(|p| p.debut),
        au,
        ..Filtre::default()
    };
    // Les écritures du journal des à-nouveaux font le solde d'ouverture.
    let a_nouveaux = [CodeJournal::nouveau(JOURNAL_A_NOUVEAUX)?];
    let balance_generale = || dossier.balance_generale(u, exercice.code(), au, &a_nouveaux);

    match choix.vue {
        Vue::Journal => {
            filtre.journal = journal.map(|j| j.code.clone());
            filtre.texte.clone_from(&choix.recherche);
            let tranche = dossier.journal(u, &filtre, debut, TRANCHE)?;
            contenu.total = tranche.total;
            contenu.lignes = tranche.lignes.into_iter().map(ligne_livre).collect();
            if !entier {
                return Ok(contenu);
            }
            if contenu.total > 0 {
                contenu.totaux = totaux_livre(dossier.balance(u, &filtre)?.totaux()?);
            }
        }
        Vue::GrandLivre | Vue::Compte => {
            // Depuis la balance : de l'ouverture de l'exercice à la même date, le seul
            // compte choisi. Le grand-livre cherche un début de numéro.
            let exact = choix.vue == Vue::Compte;
            if exact {
                filtre.du = None;
            }
            filtre.compte = choix.compte.trim().to_string();
            let debut_montre = filtre.du.unwrap_or(exercice.debut());
            let veille = debut_montre
                .pred_opt()
                .filter(|_| debut_montre > exercice.debut());
            let noms = libelles(dossier, u)?;
            let livre = GrandLivre {
                noms: &noms,
                balance: balance_generale()?,
                avant: match veille {
                    Some(v) => {
                        dossier.balance_generale(u, exercice.code(), Some(v), &a_nouveaux)?
                    }
                    None => BalanceGenerale::default(),
                },
                debut: debut_montre,
                fin: date_fin,
            };
            let lignes = dossier
                .grand_livre(u, &filtre, 0, i64::MAX as usize)?
                .lignes;
            let cherche = filtre.compte.as_str();
            let (rangees, totaux, ouvertures, cumuls) = livre.rangees(lignes, |numero| {
                if exact {
                    numero == cherche
                } else {
                    numero.starts_with(cherche)
                }
            })?;
            if !cherche.is_empty() && !rangees.is_empty() {
                let solde = ouvertures + i128::from(cumuls.debit.unites())
                    - i128::from(cumuls.credit.unites());
                contenu.resume = format!(
                    "Ouverture au {} : {}. Mouvements hors à-nouveaux : débit {}, crédit {}. Solde au {} : {}.",
                    jour(livre.debut),
                    solde_dit(somme(ouvertures)?),
                    montant(cumuls.debit),
                    montant(cumuls.credit),
                    jour(livre.fin),
                    solde_dit(somme(solde)?),
                );
            }
            contenu.total = rangees.len();
            contenu.lignes = rangees;
            contenu.totaux = totaux;
        }
        Vue::Balance => {
            let mut balance = balance_generale()?;
            if choix.tiers {
                balance = balance.des_comptes_de_tiers();
            }
            let noms = libelles(dossier, u)?;
            let t = balance.totaux()?;
            contenu.lignes = balance
                .0
                .iter()
                .map(|(numero, l)| ligne_balance(numero.as_str(), &noms, *l))
                .collect::<Resultat<_>>()?;
            contenu.total = contenu.lignes.len();
            if contenu.total > 0 {
                contenu.totaux = vec![
                    String::new(),
                    "Totaux".into(),
                    montant(t.ouverture.debit),
                    montant(t.ouverture.credit),
                    montant(t.mouvements.debit),
                    montant(t.mouvements.credit),
                    montant(t.soldes.debit),
                    montant(t.soldes.credit),
                ];
            }
            contenu.resume = format!(
                "Exercice {} : mouvements depuis le {}, soldes au {}.",
                exercice.code(),
                jour(exercice.debut()),
                jour(date_fin)
            );
        }
        Vue::Centralisation => {
            let noms = libelles(dossier, u)?;
            let mut general: Vec<Balance> = Vec::new();
            let mut lignes = Vec::new();
            for (cle, balance) in dossier.centralisation(u, exercice.code())? {
                let hors_periode = periode
                    .is_some_and(|p| (p.debut.year(), p.debut.month()) != (cle.annee, cle.mois));
                if hors_periode || journal.is_some_and(|j| j.code != cle.journal) {
                    continue;
                }
                let t = balance.totaux()?;
                lignes.push(Rangee {
                    cellules: vec![
                        format!("{}, {}", mois(cle.annee, cle.mois), cle.journal.as_str()),
                        String::new(),
                        String::new(),
                        montant(t.debit),
                        montant(t.credit),
                    ],
                    fort: true,
                    ..Rangee::default()
                });
                for (numero, c) in &balance.0 {
                    lignes.push(Rangee {
                        cellules: vec![
                            String::new(),
                            numero.as_str().into(),
                            noms.get(numero.as_str()).cloned().unwrap_or_default(),
                            case(c.debit),
                            case(c.credit),
                        ],
                        ..Rangee::default()
                    });
                }
                general.push(balance);
            }
            if !lignes.is_empty() {
                let mut total = Cumuls::default();
                for b in &general {
                    let t = b.totaux()?;
                    total.debit = total.debit.plus(t.debit)?;
                    total.credit = total.credit.plus(t.credit)?;
                }
                contenu.totaux = vec![
                    "Totaux".into(),
                    String::new(),
                    String::new(),
                    montant(total.debit),
                    montant(total.credit),
                ];
            }
            contenu.total = lignes.len();
            contenu.lignes = lignes;
        }
    }
    Ok(contenu)
}

fn ligne_balance(
    numero: &str,
    noms: &HashMap<String, String>,
    l: LigneBalance,
) -> Resultat<Rangee> {
    // Un solde signé se range d'un côté : débiteur s'il est positif.
    let cotes = |m: Montant| -> Resultat<[String; 2]> {
        Ok(if m < Montant::ZERO {
            [String::new(), montant(m.oppose()?)]
        } else {
            [case(m), String::new()]
        })
    };
    let [od, oc] = cotes(l.ouverture)?;
    let [sd, sc] = cotes(l.solde)?;
    Ok(Rangee {
        cellules: vec![
            numero.into(),
            noms.get(numero).cloned().unwrap_or_default(),
            od,
            oc,
            case(l.mouvements.debit),
            case(l.mouvements.credit),
            sd,
            sc,
        ],
        compte: numero.into(),
        ..Rangee::default()
    })
}

/// Rang de la ligne `cle` dans la vue relue : à son ancienne place, sinon cherchée.
fn retrouver(
    dossier: &Dossier,
    u: &Utilisateur,
    choix: &Choix,
    contenu: &Contenu,
    cle: &Cle,
) -> Resultat<Option<usize>> {
    if choix.vue != Vue::Journal {
        let ancienne = contenu.lignes.get(cle.rang).is_some_and(|r| cle.est(r));
        return Ok(if ancienne {
            Some(cle.rang)
        } else {
            contenu.lignes.iter().position(|r| cle.est(r))
        });
    }
    // Le journal est lu par tranches : la sienne d'abord, puis les autres.
    let anciennes = cle.rang - cle.rang % TRANCHE;
    let autres = (0..contenu.total)
        .step_by(TRANCHE)
        .filter(|&d| d != anciennes);
    for debut in std::iter::once(anciennes).chain(autres) {
        let lu = consulter(dossier, u, choix, debut, false)?;
        if let Some(i) = lu.lignes.iter().position(|r| cle.est(r)) {
            return Ok(Some(debut + i));
        }
    }
    Ok(None)
}

#[derive(Debug, Default)]
struct FicheEcriture {
    cible: Option<RefEcriture>,
    /// Pourquoi « Corriger » ne répond pas ; vide s'il répond.
    raison: String,
    /// Question de confirmation de « Corriger ».
    question: String,
    titre: String,
    infos: Vec<String>,
    /// Compte, libellé, débit, crédit.
    lignes: Vec<[String; 4]>,
    total: String,
    /// Identifiant et nom des pièces jointes.
    pieces: Vec<(i64, String)>,
    plan: PlanCorrection,
}

fn fiche(
    dossier: &Dossier,
    u: &Utilisateur,
    cible: &RefEcriture,
) -> Resultat<Option<FicheEcriture>> {
    let Some(ecriture) = dossier.ecriture(u, cible)? else {
        return Ok(None);
    };
    let noms = libelles(dossier, u)?;
    let d = ecriture.donnees();
    let mut total = Montant::ZERO;
    let mut lignes = Vec::new();
    for l in ecriture.lignes() {
        let compte = l.compte.as_str();
        let nom = noms.get(compte).cloned().unwrap_or_default();
        let (debit, credit) = match l.sens {
            Sens::Debit => {
                total = total.plus(l.montant)?;
                (montant(l.montant), String::new())
            }
            Sens::Credit => (String::new(), montant(l.montant)),
        };
        lignes.push([compte.to_string(), nom, debit, credit]);
    }
    let mut infos = vec![
        d.libelle.clone(),
        format!("Pièce {}", d.reference_piece),
        format!("Enregistrée le {}", jour(d.date_enregistrement)),
        format!("Date de valeur : {}", jour(d.date_valeur)),
    ];
    if !d.auteur.is_empty() {
        infos.push(format!("Validée par {}", d.auteur));
    }
    let Some(plan) = dossier.plan_de_correction(u, cible)? else {
        return Ok(None);
    };
    // Les liens entre l'écriture, son inscription en négatif et l'écriture exacte.
    if let Some(annulee) = ecriture.lignes().first().and_then(|l| l.corrige.as_ref()) {
        infos.push(format!(
            "Annule en négatif {} n° {}",
            annulee.journal, annulee.numero
        ));
    }
    if let Some(corrigee) = &plan.remplace {
        infos.push(format!(
            "Écriture exacte qui remplace {} n° {}",
            corrigee.journal, corrigee.numero
        ));
    }
    if let Some(par) = &plan.corrigee_par {
        infos.push(format!(
            "Corrigée en négatif par {} n° {}",
            par.journal, par.numero
        ));
    }
    if let Some(exacte) = &plan.exacte {
        infos.push(format!(
            "Écriture exacte : {} n° {}",
            exacte.journal, exacte.numero
        ));
    }
    if plan.sans_remplacante {
        infos.push(
            "Annulée sans écriture de remplacement : le brouillard de l'écriture exacte a été \
             supprimé."
                .into(),
        );
    }
    let raison = if u.role.autorise(Droit::Valider) {
        plan.refus.clone().unwrap_or_default()
    } else {
        "Votre rôle ne permet pas de corriger : il faut le droit de valider.".into()
    };
    let question = match plan.date {
        Some(date) => format!(
            "Corriger l'écriture {} n° {} ? Elle reste au journal. Une inscription en \
             négatif l'annule, enregistrée le {} (la date de valeur ne change pas), puis \
             l'écriture exacte s'ouvre dans la saisie, avec les mêmes lignes et pièces \
             jointes : rectifiez l'erreur et validez-la.{}{}{}",
            cible.journal,
            cible.numero,
            jour(date),
            if plan.rapprochee {
                " Ses lettrages et pointages seront défaits."
            } else {
                ""
            },
            if cible.journal.as_str() == JOURNAL_A_NOUVEAUX {
                " Si le report des à-nouveaux doit la remplacer, supprimez l'écriture exacte \
                 du brouillard au lieu de la valider."
            } else {
                ""
            },
            if plan.tva_liquidee {
                avertissement_tva(date)
            } else {
                String::new()
            }
        ),
        None => String::new(),
    };
    Ok(Some(FicheEcriture {
        cible: Some(cible.clone()),
        raison,
        question,
        plan,
        titre: format!("Écriture {} n° {}", cible.journal.as_str(), cible.numero),
        infos,
        lignes,
        total: format!("Total : {}", montant(total)),
        pieces: dossier
            .pieces_de_l_ecriture(u, cible)?
            .into_iter()
            .map(|p| (p.id, p.nom))
            .collect(),
    }))
}

/// Le mois liquidé est nommé ; rien n'est recalculé.
fn avertissement_tva(date: NaiveDate) -> String {
    let mois = crate::cloture::MOIS[date.month0() as usize];
    let de = if mois.starts_with(['a', 'o']) {
        "d'"
    } else {
        "de "
    };
    format!(
        " La TVA du mois {de}{mois} {} est déjà liquidée : la liquidation est à revoir, \
         le logiciel ne la recalcule pas.",
        date.year()
    )
}

/// Un guillemet ne reste pas seul en début ou en fin de ligne. À l'affichage
/// seulement : ni la base ni les exports ne changent.
pub(crate) fn insecables(texte: String) -> String {
    texte.replace("« ", "«\u{a0}").replace(" »", "\u{a0}»")
}

/// Liste servie par tranches : la longueur est celle de la liste entière, les lignes
/// absentes sont demandées quand la liste les dessine.
struct Liste {
    total: Cell<usize>,
    tranches: RefCell<BTreeMap<usize, Vec<Rangee>>>,
    /// Tranches dessinées et pas encore lues, la dernière demandée à la fin. L'écran
    /// en montre deux au plus : les plus anciennes s'oublient quand la barre glisse.
    voulues: RefCell<Vec<usize>>,
    demander: Box<dyn Fn()>,
    notify: ModelNotify,
}

impl Liste {
    fn new(demander: impl Fn() + 'static) -> Self {
        Liste {
            total: Cell::new(0),
            tranches: RefCell::default(),
            voulues: RefCell::default(),
            demander: Box::new(demander),
            notify: ModelNotify::default(),
        }
    }

    /// Toute la liste est remplacée ; `lignes` commence à la première.
    fn remplacer(&self, total: usize, lignes: Vec<Rangee>) {
        let mut tranches = self.tranches.borrow_mut();
        tranches.clear();
        let mut reste = lignes.into_iter().peekable();
        let mut rang = 0;
        while reste.peek().is_some() {
            tranches.insert(rang, reste.by_ref().take(TRANCHE).collect());
            rang += 1;
        }
        drop(tranches);
        self.voulues.borrow_mut().clear();
        self.total.set(total);
        self.notify.reset();
    }

    fn completer(&self, rang: usize, lignes: Vec<Rangee>) {
        let n = lignes.len();
        self.tranches.borrow_mut().insert(rang, lignes);
        self.voulues.borrow_mut().retain(|&t| t != rang);
        for i in 0..n {
            self.notify.row_changed(rang * TRANCHE + i);
        }
    }

    fn prochaine(&self) -> Option<usize> {
        self.voulues.borrow().last().copied()
    }

    fn vouloir(&self, tranche: usize) {
        let mut voulues = self.voulues.borrow_mut();
        if voulues.contains(&tranche) {
            return;
        }
        voulues.push(tranche);
        if voulues.len() > 3 {
            voulues.remove(0);
        }
        drop(voulues);
        (self.demander)();
    }

    fn rangee(&self, i: usize) -> Option<Rangee> {
        self.tranches
            .borrow()
            .get(&(i / TRANCHE))
            .and_then(|t| t.get(i % TRANCHE))
            .cloned()
    }
}

impl Model for Liste {
    type Data = RangeeUi;

    fn row_count(&self) -> usize {
        self.total.get()
    }

    fn row_data(&self, i: usize) -> Option<RangeeUi> {
        if i >= self.total.get() {
            return None;
        }
        Some(match self.rangee(i) {
            Some(r) => RangeeUi {
                cellules: textes(r.cellules.into_iter().map(insecables).collect()),
                titre: insecables(r.titre).into(),
                fort: r.fort,
            },
            None => {
                self.vouloir(i / TRANCHE);
                RangeeUi::default()
            }
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn textes(valeurs: Vec<String>) -> ModelRc<slint::SharedString> {
    ModelRc::new(VecModel::from(
        valeurs
            .into_iter()
            .map(Into::into)
            .collect::<Vec<slint::SharedString>>(),
    ))
}

#[derive(Default)]
struct EtatVue {
    /// Choix affiché ou en cours de lecture.
    choix: Choix,
    /// Change à chaque nouveau choix : une réponse plus ancienne est jetée.
    generation: u64,
    /// Une tranche est en route : une seule à la fois.
    en_vol: bool,
    occupe: bool,
    totaux: Vec<String>,
    resume: String,
    erreur: String,
    cle: Option<Cle>,
}

struct Ecrans {
    fenetre: slint::Weak<FenetrePrincipale>,
    lecteur: Lecteur,
    listes: [Rc<Liste>; 5],
    vues: [EtatVue; 5],
    courante: usize,
    fiche_generation: u64,
    /// Ce que la fiche affichée propose de corriger.
    fiche_prete: Option<Demande>,
    /// Ce qui a été confirmé : figé à la question, pris une seule fois.
    correction_demandee: Option<Demande>,
    /// Refus à redire sur la fiche relue.
    fiche_refus: String,
}

#[derive(Clone)]
struct Demande {
    generation: u64,
    cible: RefEcriture,
    plan: PlanCorrection,
}

/// La demande confirmée, si la fiche est restée celle de la question.
fn confirmee(demande: Option<Demande>, generation: u64) -> Option<Demande> {
    demande.filter(|d| d.generation == generation)
}

thread_local! {
    /// Sur le fil de l'interface seulement : les réponses du fil de travail y reviennent.
    static ECRANS: RefCell<Option<Ecrans>> = const { RefCell::new(None) };
}

fn avec(action: impl FnOnce(&mut Ecrans, &FenetrePrincipale)) {
    ECRANS.with_borrow_mut(|ecrans| {
        if let Some(e) = ecrans
            && let Some(f) = e.fenetre.upgrade()
        {
            action(e, &f);
        }
    });
}

fn rang(vue: i32) -> usize {
    usize::try_from(vue).map_or(0, |v| v.min(VUES.len() - 1))
}

fn choix_courant(api: &LivresApi<'_>, vue: Vue) -> Choix {
    let positif = |v: i32| usize::try_from(v).unwrap_or(0);
    Choix {
        vue,
        exercice: api.get_exercice(),
        periode: positif(api.get_periode()),
        journal: match vue {
            Vue::Journal | Vue::Centralisation => positif(api.get_journal()),
            _ => 0,
        },
        compte: match vue {
            Vue::GrandLivre => api.get_compte_cherche().into(),
            Vue::Compte => api.get_compte_ouvert().into(),
            _ => String::new(),
        },
        tiers: vue == Vue::Balance && api.get_onglet_balance() == 1,
        recherche: match vue {
            Vue::Journal => api.get_recherche().into(),
            _ => String::new(),
        },
    }
}

/// Totaux, résumés et longueurs des cinq vues, et l'état de la vue montrée.
fn montrer(e: &Ecrans, f: &FenetrePrincipale) {
    let api = f.global::<LivresApi>();
    api.set_totaux(ModelRc::new(VecModel::from(
        e.vues
            .iter()
            .map(|v| textes(v.totaux.clone()))
            .collect::<Vec<_>>(),
    )));
    api.set_resumes(textes(e.vues.iter().map(|v| v.resume.clone()).collect()));
    api.set_nombres(ModelRc::new(VecModel::from(
        e.listes
            .iter()
            .map(|l| i32::try_from(l.total.get()).unwrap_or(i32::MAX))
            .collect::<Vec<_>>(),
    )));
    let vue = &e.vues[e.courante];
    api.set_occupe(vue.occupe);
    api.set_erreur(vue.erreur.as_str().into());
}

fn choisie(api: &LivresApi<'_>, vue: Vue) -> Option<usize> {
    usize::try_from(match vue {
        Vue::Journal => api.get_journal_choisie(),
        Vue::GrandLivre => api.get_grand_livre_choisie(),
        Vue::Balance => api.get_balance_choisie(),
        Vue::Compte => api.get_compte_choisie(),
        Vue::Centralisation => api.get_centralisation_choisie(),
    })
    .ok()
}

fn choisir(api: &LivresApi<'_>, vue: Vue, rang: Option<usize>) {
    let rang = rang.and_then(|r| i32::try_from(r).ok()).unwrap_or(-1);
    match vue {
        Vue::Journal => api.set_journal_choisie(rang),
        Vue::GrandLivre => api.set_grand_livre_choisie(rang),
        Vue::Balance => api.set_balance_choisie(rang),
        Vue::Compte => api.set_compte_choisie(rang),
        Vue::Centralisation => api.set_centralisation_choisie(rang),
    }
}

fn remettre_en_haut(api: &LivresApi<'_>, vue: Vue) {
    match vue {
        Vue::Journal => {
            api.set_journal_choisie(-1);
            api.set_journal_defile(0.);
        }
        Vue::GrandLivre => {
            api.set_grand_livre_choisie(-1);
            api.set_grand_livre_defile(0.);
        }
        Vue::Balance => {
            api.set_balance_choisie(-1);
            api.set_balance_defile(0.);
        }
        Vue::Compte => {
            api.set_compte_choisie(-1);
            api.set_compte_defile(0.);
        }
        Vue::Centralisation => {
            api.set_centralisation_choisie(-1);
            api.set_centralisation_defile(0.);
        }
    }
}

fn fermer_fiche(e: &mut Ecrans, f: &FenetrePrincipale) {
    e.fiche_generation += 1;
    e.fiche_prete = None;
    e.correction_demandee = None;
    e.fiche_refus.clear();
    f.global::<LivresApi>().set_fiche_ouverte(false);
}

/// Envoie une lecture au fil de travail ; la réponse revient à `recevoir`.
fn lire(e: &Ecrans, n: usize, debut: usize, entier: bool) {
    let choix = e.vues[n].choix.clone();
    let cle = e.vues[n].cle.clone().filter(|_| entier);
    let generation = e.vues[n].generation;
    let fenetre = e.fenetre.clone();
    e.lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.map(|(dossier, u)| {
            catch_unwind(AssertUnwindSafe(|| {
                consulter(dossier, u, &choix, debut, entier)
                    .and_then(|mut c| {
                        if let Some(cle) = &cle {
                            c.choisie = retrouver(dossier, u, &choix, &c, cle)?;
                        }
                        Ok(c)
                    })
                    .map_err(|e| e.to_string())
            }))
            .unwrap_or_else(|_| Err(PANNE.into()))
        });
        let Some(lu) = lu else { return };
        let _ = fenetre.upgrade_in_event_loop(move |_| {
            avec(|e, f| recevoir(e, f, n, generation, debut, entier, lu));
        });
    }));
}

fn recevoir(
    e: &mut Ecrans,
    f: &FenetrePrincipale,
    n: usize,
    generation: u64,
    debut: usize,
    entier: bool,
    lu: Result<Contenu, String>,
) {
    if e.vues[n].generation != generation {
        return;
    }
    let api = f.global::<LivresApi>();
    let liste = e.listes[n].clone();
    let vue = &mut e.vues[n];
    if entier {
        vue.occupe = false;
        match lu {
            Ok(c) => {
                vue.erreur.clear();
                vue.totaux = c.totaux;
                vue.resume = c.resume;
                liste.remplacer(c.total, c.lignes);
                if vue.cle.take().is_some() {
                    choisir(&api, VUES[n], c.choisie);
                }
                let listes = c.listes;
                api.set_exercices(textes(listes.exercices));
                api.set_periodes(textes(listes.periodes));
                api.set_journaux(textes(listes.journaux));
                crate::exercice::retenir(listes.exercice);
                if api.get_exercice() < 0 {
                    let choisi = i32::try_from(listes.exercice).unwrap_or(0);
                    api.set_exercice(choisi);
                    e.vues[n].choix.exercice = choisi;
                }
            }
            Err(message) => {
                vue.erreur = message;
                vue.totaux.clear();
                vue.resume.clear();
                liste.remplacer(0, Vec::new());
            }
        }
    } else {
        vue.en_vol = false;
        match lu {
            Ok(c) => {
                vue.erreur.clear();
                liste.completer(debut / TRANCHE, c.lignes);
            }
            Err(message) => vue.erreur = message,
        }
        // Une tranche refusée ne se redemande pas seule ; les autres voulues suivent.
        liste.voulues.borrow_mut().retain(|&t| t != debut / TRANCHE);
        if let Some(t) = liste.prochaine() {
            e.vues[n].en_vol = true;
            lire(e, n, t * TRANCHE, false);
        }
    }
    montrer(e, f);
}

/// Relit une vue avec les choix en cours. Le même choix garde la place et la ligne.
fn afficher(e: &mut Ecrans, f: &FenetrePrincipale, n: usize) {
    let api = f.global::<LivresApi>();
    let exercice = crate::exercice::choisi();
    if exercice != api.get_exercice() {
        api.set_exercice(exercice);
        api.set_periode(0);
    }
    let choix = choix_courant(&api, VUES[n]);
    e.courante = n;
    api.set_export_message("".into());
    let vue = &mut e.vues[n];
    if vue.choix != choix {
        // Autre choix : rien des anciens chiffres ne reste à l'écran.
        remettre_en_haut(&api, VUES[n]);
        vue.choix = choix;
        vue.cle = None;
        vue.totaux.clear();
        vue.resume.clear();
        e.listes[n].remplacer(0, Vec::new());
        fermer_fiche(e, f);
    } else if let Some(rang) = choisie(&api, VUES[n])
        && let Some(r) = e.listes[n].rangee(rang)
    {
        vue.cle = Some(Cle {
            ecriture: r.ecriture,
            compte: r.compte,
            titre: r.titre,
            rang,
        });
    }
    let vue = &mut e.vues[n];
    vue.generation += 1;
    vue.occupe = true;
    vue.en_vol = false;
    vue.erreur.clear();
    montrer(e, f);
    lire(e, n, 0, true);
}

fn ouvrir(e: &mut Ecrans, f: &FenetrePrincipale, n: usize, ligne: i32) {
    let api = f.global::<LivresApi>();
    let Some(rangee) = usize::try_from(ligne)
        .ok()
        .and_then(|i| e.listes[n].rangee(i))
    else {
        return;
    };
    if VUES[n] == Vue::Balance {
        api.set_compte_ouvert(rangee.compte.into());
        // La page passe au compte dès maintenant, l'ancien compte est vidé.
        let compte = Vue::Compte as usize;
        e.listes[compte].remplacer(0, Vec::new());
        e.vues[compte] = EtatVue {
            generation: e.vues[compte].generation,
            ..EtatVue::default()
        };
        afficher(e, f, compte);
        return;
    }
    let Some(cible) = rangee.ecriture else { return };
    e.fiche_refus.clear();
    lire_fiche(e, cible);
}

fn lire_fiche(e: &mut Ecrans, cible: RefEcriture) {
    e.fiche_generation += 1;
    let generation = e.fiche_generation;
    let fenetre = e.fenetre.clone();
    e.lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.map(|(dossier, u)| fiche(dossier, u, &cible).map_err(|e| e.to_string()));
        let Some(lu) = lu else { return };
        let _ = fenetre.upgrade_in_event_loop(move |_| {
            avec(|e, f| montrer_fiche(e, f, generation, lu));
        });
    }));
}

fn montrer_fiche(
    e: &mut Ecrans,
    f: &FenetrePrincipale,
    generation: u64,
    lu: Result<Option<FicheEcriture>, String>,
) {
    if e.fiche_generation != generation {
        return;
    }
    let api = f.global::<LivresApi>();
    match lu {
        Ok(Some(fiche)) => {
            api.set_fiche_titre(fiche.titre.into());
            api.set_fiche_infos(textes(fiche.infos.into_iter().map(insecables).collect()));
            api.set_fiche_lignes(ModelRc::new(VecModel::from(
                fiche
                    .lignes
                    .into_iter()
                    .map(|[compte, libelle, debit, credit]| LigneFicheUi {
                        compte: compte.into(),
                        libelle: insecables(libelle).into(),
                        debit: debit.into(),
                        credit: credit.into(),
                    })
                    .collect::<Vec<_>>(),
            )));
            api.set_fiche_total(fiche.total.into());
            api.set_fiche_raison(fiche.raison.into());
            api.set_fiche_question(fiche.question.into());
            let plan = fiche.plan;
            e.fiche_prete = fiche.cible.map(|cible| Demande {
                generation,
                cible,
                plan,
            });
            e.correction_demandee = None;
            api.set_fiche_erreur(std::mem::take(&mut e.fiche_refus).into());
            api.set_fiche_pieces(ModelRc::new(VecModel::from(
                fiche
                    .pieces
                    .into_iter()
                    .map(|(id, nom)| PieceFicheUi {
                        id: id as i32,
                        nom: nom.into(),
                    })
                    .collect::<Vec<_>>(),
            )));
            api.set_fiche_ouverte(true);
        }
        Ok(None) => api.set_erreur("Écriture introuvable.".into()),
        Err(message) => api.set_erreur(message.into()),
    }
}

/// Dossier refermé : rien de lui ne reste, ni à l'écran ni dans les choix.
fn oublier(e: &mut Ecrans, f: &FenetrePrincipale) {
    let api = f.global::<LivresApi>();
    fermer_fiche(e, f);
    for (n, vue) in VUES.into_iter().enumerate() {
        e.vues[n] = EtatVue {
            generation: e.vues[n].generation + 1,
            ..EtatVue::default()
        };
        e.listes[n].remplacer(0, Vec::new());
        remettre_en_haut(&api, vue);
    }
    crate::exercice::choisir(-1);
    api.set_exercice(-1);
    api.set_periode(0);
    api.set_journal(0);
    api.set_onglet_journaux(0);
    api.set_onglet_balance(0);
    api.set_compte_cherche("".into());
    api.set_recherche("".into());
    api.set_export_message("".into());
    api.set_compte_ouvert("".into());
    api.set_exercices(textes(Vec::new()));
    api.set_periodes(textes(Vec::new()));
    api.set_journaux(textes(Vec::new()));
    api.set_fiche_infos(textes(Vec::new()));
    api.set_fiche_lignes(ModelRc::default());
    api.set_fiche_pieces(ModelRc::default());
    api.set_correction_en_cours(false);
    montrer(e, f);
}

/// Exporte le livre que la vue montre : le dialogue, le rendu et l'écriture du
/// fichier se font sur un fil à part.
fn exporter(f: &FenetrePrincipale, lecteur: &Lecteur, n: usize, format: i32) {
    let api = f.global::<LivresApi>();
    // Pendant la lecture, l'écran ne dit pas encore quel exercice partirait.
    if api.get_export_en_cours() || api.get_occupe() {
        return;
    }
    let choix = choix_courant(&api, VUES[n]);
    let format = export::Format::depuis(format);
    let exercice = usize::try_from(api.get_exercice())
        .ok()
        .and_then(|r| api.get_exercices().row_data(r))
        .unwrap_or_default();
    let nom = export::nom_propose(&choix, &exercice, format);
    api.set_export_en_cours(true);
    api.set_export_message("".into());
    let (faible, lecteur) = (f.as_weak(), lecteur.clone());
    std::thread::spawn(move || {
        let recherche = !choix.recherche.is_empty();
        let suite = catch_unwind(AssertUnwindSafe(|| {
            let origine = match lecteur.origine() {
                Ok(o) => o,
                Err(message) => return Some(Err(message)),
            };
            export::choisir_fichier(&nom, format)
                .map(|chemin| export::exporter(&lecteur, &origine, choix, format, &chemin))
        }))
        .unwrap_or_else(|_| {
            Some(Err(
                "L'export s'est arrêté sur une erreur inattendue.".into()
            ))
        });
        let _ = faible.upgrade_in_event_loop(move |f| {
            let api = f.global::<LivresApi>();
            api.set_export_en_cours(false);
            // Dialogue refermé : rien à dire.
            let Some(suite) = suite else {
                return;
            };
            api.set_export_echec(suite.is_err());
            let mut message = suite.unwrap_or_else(|e| e);
            if recherche && !api.get_export_echec() {
                message.push_str(". La recherche n'est pas reprise : le livre est complet.");
            }
            api.set_export_message(message.into());
        });
    });
}

pub(crate) fn installer(f: &FenetrePrincipale, lecteur: Lecteur) {
    let listes: [Rc<Liste>; 5] = std::array::from_fn(|n| {
        Rc::new(Liste::new(move || {
            // La liste est en train d'être dessinée : la demande part juste après.
            slint::Timer::single_shot(Duration::ZERO, move || {
                avec(|e, _| {
                    let liste = e.listes[n].clone();
                    if let Some(t) = liste.prochaine()
                        && !e.vues[n].en_vol
                        && !e.vues[n].occupe
                    {
                        e.vues[n].en_vol = true;
                        lire(e, n, t * TRANCHE, false);
                    }
                });
            });
        }))
    });
    let api = f.global::<LivresApi>();
    api.set_journal_lignes(ModelRc::from(listes[0].clone()));
    api.set_grand_livre_lignes(ModelRc::from(listes[1].clone()));
    api.set_balance_lignes(ModelRc::from(listes[2].clone()));
    api.set_compte_lignes(ModelRc::from(listes[3].clone()));
    api.set_centralisation_lignes(ModelRc::from(listes[4].clone()));
    let pour_export = lecteur.clone();
    api.on_exporter(move |vue, format| {
        if let Some(f) = ECRANS.with_borrow(|e| e.as_ref().and_then(|e| e.fenetre.upgrade())) {
            exporter(&f, &pour_export, rang(vue), format);
        }
    });
    let ecrans = Ecrans {
        fenetre: f.as_weak(),
        lecteur,
        listes,
        vues: Default::default(),
        courante: 0,
        fiche_generation: 0,
        fiche_prete: None,
        correction_demandee: None,
        fiche_refus: String::new(),
    };
    montrer(&ecrans, f);
    ECRANS.set(Some(ecrans));

    api.on_afficher(|vue| avec(|e, f| afficher(e, f, rang(vue))));
    api.on_ouvrir(|vue, ligne| avec(|e, f| ouvrir(e, f, rang(vue), ligne)));
    api.on_fermer_fiche(|| avec(fermer_fiche));
    api.on_preparer_correction(|| {
        avec(|e, _| e.correction_demandee = e.fiche_prete.clone());
    });
    api.on_corriger(|| {
        let mut demande = None;
        avec(|e, f| {
            let api = f.global::<LivresApi>();
            let prise = e.correction_demandee.take();
            if api.get_correction_en_cours() || !api.get_fiche_ouverte() || prise.is_none() {
                return;
            }
            let Some(d) = confirmee(prise, e.fiche_generation) else {
                api.set_fiche_erreur(
                    "La fiche a changé depuis la question : relisez-la et confirmez de nouveau."
                        .into(),
                );
                return;
            };
            api.set_correction_en_cours(true);
            api.set_fiche_erreur("".into());
            demande = Some((f.as_weak(), d));
        });
        // Hors de l'emprunt : la saisie change de page.
        let Some(f) = demande.as_ref().and_then(|(f, _)| f.upgrade()) else {
            return;
        };
        let Some((_, demande)) = demande else { return };
        let (generation, cible) = (demande.generation, demande.cible.clone());
        crate::saisie::corriger(&f, demande.cible, demande.plan, move |f, refus| {
            let api = f.global::<LivresApi>();
            api.set_correction_en_cours(false);
            avec(|e, f| {
                // Une autre fiche ouverte entre-temps reste telle qu'elle est.
                let meme = e.fiche_generation == generation;
                match refus {
                    None if meme => fermer_fiche(e, f),
                    None => {}
                    // Relue : la prochaine question sera à jour.
                    Some(message) if meme => {
                        e.fiche_refus = message;
                        lire_fiche(e, cible);
                    }
                    Some(message) => f.global::<LivresApi>().set_erreur(message.into()),
                }
            });
        });
    });
    api.on_ouvrir_piece(|id| {
        let mut generation = 0;
        avec(|e, _| generation = e.fiche_generation);
        crate::saisie::ouvrir_validee(id.into(), move |_, r| {
            // La fiche a changé entre-temps : l'erreur n'est plus la sienne.
            avec(|e, f| {
                if e.fiche_generation == generation {
                    f.global::<LivresApi>()
                        .set_fiche_erreur(r.err().unwrap_or_default().into());
                }
            });
        });
    });
    api.on_oublier(|| avec(oublier));
}

#[cfg(test)]
mod essais {
    use super::*;
    use compta_domaine::{Brouillard, Ligne, NumeroCompte};
    use compta_stockage::{Depot, Suivi, demonstration};

    #[test]
    fn le_mois_de_tva_est_nomme() {
        let mois = |m| avertissement_tva(NaiveDate::from_ymd_opt(2027, m, 9).unwrap());
        assert!(mois(3).contains("du mois de mars 2027 est déjà liquidée"));
        assert!(mois(8).contains("du mois d'août 2027"));
        assert!(mois(10).contains("du mois d'octobre 2027"));
    }

    /// La fiche relue entre la question et la réponse annule la confirmation.
    #[test]
    fn une_confirmation_ne_vaut_que_pour_sa_fiche() {
        let demande = || {
            Some(Demande {
                generation: 7,
                cible: RefEcriture {
                    exercice: compta_domaine::CodeExercice::nouveau("2027").unwrap(),
                    journal: CodeJournal::nouveau("VT").unwrap(),
                    numero: 1,
                },
                plan: PlanCorrection::default(),
            })
        };
        assert!(confirmee(demande(), 7).is_some());
        assert!(confirmee(demande(), 8).is_none());
        assert!(confirmee(None, 7).is_none());
    }

    const MDP: &str = "Mot-de-passe d'essai é1";

    fn choix(vue: Vue) -> Choix {
        Choix {
            vue,
            exercice: -1,
            ..Choix::default()
        }
    }

    #[test]
    fn montants_francais() {
        assert_eq!(montant(Montant::new(0)), "0");
        assert_eq!(montant(Montant::new(999)), "999");
        assert_eq!(montant(Montant::new(1_234_567)), "1\u{a0}234\u{a0}567");
        assert_eq!(montant(Montant::new(-1_000)), "-1\u{a0}000");
        assert_eq!(case(Montant::ZERO), "");
        assert_eq!(solde_dit(Montant::new(-5_000)), "5\u{a0}000 créditeur");
    }

    #[test]
    fn les_quatre_livres_concordent_et_les_tranches_se_suivent() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é livres {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let (dossier, u) =
            demonstration::creer(&depot, "demonstration", MDP, 260, &Suivi::default()).unwrap();

        let lu = |c: &Choix, debut, entier| consulter(&dossier, &u, c, debut, entier).unwrap();
        let journal = lu(&choix(Vue::Journal), 0, true);
        let grand_livre = lu(&choix(Vue::GrandLivre), 0, true);
        let balance = lu(&choix(Vue::Balance), 0, true);
        let centralisation = lu(&choix(Vue::Centralisation), 0, true);
        assert!(journal.total >= 260);
        // Le grand-livre porte les mêmes mouvements, plus intertitres, ouvertures et totaux.
        let mouvements = grand_livre
            .lignes
            .iter()
            .filter(|l| l.cellules.get(1).is_some_and(|j| !j.is_empty()))
            .count();
        assert_eq!(journal.total, mouvements);
        assert_eq!(grand_livre.total, grand_livre.lignes.len());
        assert!(!grand_livre.lignes[0].titre.is_empty());
        assert_eq!(grand_livre.lignes[1].cellules[7], "0");
        assert_eq!(
            grand_livre.lignes[2].cellules[7],
            format!("{}\u{a0}D", grand_livre.lignes[2].cellules[5])
        );
        assert_eq!(journal.lignes.len(), TRANCHE);
        let totaux = &journal.totaux[5..7];
        assert_eq!(totaux[0], totaux[1]);
        assert_eq!(totaux, &grand_livre.totaux[5..7]);
        assert_eq!(totaux, &balance.totaux[4..6]);
        assert_eq!(totaux, &centralisation.totaux[3..5]);

        // La tranche suivante prend la suite, sans listes ni totaux.
        let suite = lu(&choix(Vue::Journal), TRANCHE, false);
        assert_eq!(suite.lignes.len(), TRANCHE);
        assert!(suite.totaux.is_empty() && suite.listes.exercices.is_empty());
        assert_ne!(suite.lignes[0], journal.lignes[0]);

        // D'une ligne de la balance au compte, puis à l'écriture.
        let ligne = &balance.lignes[0];
        let compte = lu(
            &Choix {
                compte: ligne.compte.clone(),
                ..choix(Vue::Compte)
            },
            0,
            true,
        );
        assert_eq!(compte.totaux[5], ligne.cellules[4]);
        assert!(compte.resume.contains("Solde au 31/12/2027"));
        let cible = compte
            .lignes
            .iter()
            .find_map(|l| l.ecriture.clone())
            .unwrap();
        let fiche = fiche(&dossier, &u, &cible).unwrap().unwrap();
        assert!(fiche.lignes.len() >= 2 && fiche.total.starts_with("Total : "));

        // Une période : la balance s'arrête à sa fin, le journal s'y tient.
        let mars = |vue| Choix {
            periode: 3,
            ..choix(vue)
        };
        let journal = lu(&mars(Vue::Journal), 0, true);
        assert!(
            journal
                .lignes
                .iter()
                .all(|l| l.cellules[0].ends_with("/03/2027"))
        );
        assert!(
            lu(&mars(Vue::Balance), 0, true)
                .resume
                .contains("31/03/2027")
        );

        // La recherche du journal prend aussi le montant, saisi avec des espaces.
        let cherche = |recherche: String| Choix {
            recherche,
            ..choix(Vue::Journal)
        };
        let tout = lu(&choix(Vue::Journal), 0, true);
        let debit = tout
            .lignes
            .iter()
            .find(|l| !l.cellules[5].is_empty())
            .unwrap();
        let trouve = lu(&cherche(debit.cellules[5].clone()), 0, true);
        assert!(trouve.total > 0 && trouve.total < tout.total);
        assert!(trouve.lignes.iter().any(|l| l.cellules == debit.cellules));
        assert_eq!(lu(&cherche("aucune pièce é".into()), 0, true).total, 0);

        // Comptes de tiers seuls ; choix sans écriture : liste vide, sans totaux.
        let tiers = Choix {
            tiers: true,
            ..choix(Vue::Balance)
        };
        assert!(
            lu(&tiers, 0, true)
                .lignes
                .iter()
                .all(|l| l.compte.starts_with('4') && !l.compte.starts_with("44"))
        );
        let rien = Choix {
            compte: "999".into(),
            ..choix(Vue::GrandLivre)
        };
        let rien = lu(&rien, 0, true);
        assert!(rien.total == 0 && rien.totaux.is_empty() && rien.resume.is_empty());
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    /// Dossier de démonstration pour le pilote d'essai : `COMPTA_DEMO` (dossier des
    /// données) et `COMPTA_DEMO_LIGNES`. Lancé à la demande seulement.
    #[test]
    #[ignore = "écrit le dossier d'essai du pilote"]
    fn preparer_le_dossier_du_pilote() {
        let Some(racine) = std::env::var_os("COMPTA_DEMO").map(std::path::PathBuf::from) else {
            return;
        };
        let lignes = std::env::var("COMPTA_DEMO_LIGNES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(600);
        let depot = Depot::new(&racine);
        let (mut dossier, u) =
            demonstration::creer(&depot, "demonstration", MDP, lignes, &Suivi::default()).unwrap();
        // Un montant à treize chiffres, pour voir qu'aucune colonne ne le coupe.
        let plan = dossier.comptes(&u).unwrap();
        let detail = |prefixe: &str| {
            plan.iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
                .unwrap()
                .numero
                .clone()
        };
        let enorme = |c: NumeroCompte, sens| Ligne::new(c, sens, Montant::new(1_234_567_890_123));
        let apport = Brouillard {
            journal: "OD".into(),
            date_valeur: NaiveDate::from_ymd_opt(2027, 1, 1),
            reference_piece: "OD-1".into(),
            libelle: "Apport d'essai".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: vec![
                enorme(detail("521"), Sens::Debit),
                enorme(detail("101"), Sens::Credit),
            ],
        };
        dossier.valider(&u, &[apport], &Suivi::default()).unwrap();
        let copies = racine.with_extension("copies");
        std::fs::create_dir_all(&copies).unwrap();
        dossier.regler_sauvegarde(&u, &copies, MDP).unwrap();
        println!("identifiant : {}", u.identifiant);

        // Temps des lectures de l'écran sur ce dossier.
        for vue in VUES {
            let depart = std::time::Instant::now();
            consulter(&dossier, &u, &choix(vue), 0, true).unwrap();
            println!("{vue:?} : {} ms", depart.elapsed().as_millis());
        }
        let depart = std::time::Instant::now();
        consulter(&dossier, &u, &choix(Vue::Journal), lignes / 2, false).unwrap();
        println!("tranche du milieu : {} ms", depart.elapsed().as_millis());
    }

    #[test]
    fn les_a_nouveaux_font_l_ouverture_de_la_balance() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é ouverture {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let (mut dossier, u) =
            demonstration::creer(&depot, "demonstration", MDP, 20, &Suivi::default()).unwrap();
        let plan = dossier.comptes(&u).unwrap();
        let detail = |prefixe: &str| {
            plan.iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
                .unwrap()
                .numero
                .clone()
        };
        let (banque, capital) = (detail("521"), detail("101"));
        let ligne = |c: &NumeroCompte, sens| Ligne::new(c.clone(), sens, Montant::new(50_000));
        let ouverture = Brouillard {
            journal: JOURNAL_A_NOUVEAUX.into(),
            date_valeur: NaiveDate::from_ymd_opt(2027, 1, 1),
            reference_piece: "AN-2027".into(),
            libelle: "Ouverture d'essai".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: vec![ligne(&banque, Sens::Debit), ligne(&capital, Sens::Credit)],
        };
        dossier
            .valider(&u, &[ouverture], &Suivi::default())
            .unwrap();

        let balance = consulter(&dossier, &u, &choix(Vue::Balance), 0, true).unwrap();
        let de = |n: &NumeroCompte| {
            let rangee = balance.lignes.iter().find(|l| l.compte == n.as_str());
            rangee.unwrap().cellules.clone()
        };
        assert_eq!(de(&banque)[2], "50\u{a0}000");
        assert_eq!(de(&capital)[3], "50\u{a0}000");
        // Hors des mouvements, mais dans le solde.
        assert_eq!(de(&capital)[5], "");
        assert_eq!(de(&capital)[7], "50\u{a0}000");
        assert_eq!(balance.totaux[2], balance.totaux[3]);
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn la_liste_demande_la_tranche_manquante_une_fois() {
        let demandes = Rc::new(Cell::new(0));
        let compte = demandes.clone();
        let liste = Liste::new(move || compte.set(compte.get() + 1));
        liste.remplacer(250, vec![Rangee::default(); TRANCHE]);
        assert_eq!(liste.row_count(), 250);
        liste.row_data(0);
        assert_eq!(demandes.get(), 0);
        liste.row_data(150);
        liste.row_data(151);
        assert_eq!((demandes.get(), liste.prochaine()), (1, Some(1)));
        liste.completer(1, vec![Rangee::default(); TRANCHE]);
        assert!(liste.rangee(199).is_some() && liste.rangee(200).is_none());
    }

    /// Relecture : deux tranches manquantes à l'écran en même temps (lignes 195 à
    /// 208). Les réponses sont servies comme le fait `recevoir`.
    #[test]
    fn relecture_un_saut_a_cheval_sur_deux_tranches_sert_toutes_les_lignes() {
        let liste = Liste::new(|| {});
        liste.remplacer(600, vec![Rangee::default(); TRANCHE]);
        for i in 195..208 {
            liste.row_data(i);
        }
        while let Some(t) = liste.prochaine() {
            liste.completer(t, vec![Rangee::default(); TRANCHE]);
        }
        let blanches: Vec<usize> = (195..208).filter(|&i| liste.rangee(i).is_none()).collect();
        assert!(blanches.is_empty(), "lignes jamais lues : {blanches:?}");
    }

    fn relecture_dossier(nom: &str) -> (Dossier, Utilisateur, NumeroCompte) {
        let racine =
            std::env::temp_dir().join(format!("compta essai é {nom} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let (mut dossier, u) =
            demonstration::creer(&depot, "demonstration", MDP, 20, &Suivi::default()).unwrap();
        let plan = dossier.comptes(&u).unwrap();
        let detail = |prefixe: &str| {
            plan.iter()
                .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
                .unwrap()
                .numero
                .clone()
        };
        let (banque, capital) = (detail("521"), detail("101"));
        let ligne = |c: &NumeroCompte, sens| Ligne::new(c.clone(), sens, Montant::new(50_000));
        let ouverture = Brouillard {
            journal: JOURNAL_A_NOUVEAUX.into(),
            date_valeur: NaiveDate::from_ymd_opt(2027, 1, 1),
            reference_piece: "AN-2027".into(),
            libelle: "Ouverture d'essai".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: vec![ligne(&banque, Sens::Debit), ligne(&capital, Sens::Credit)],
        };
        dossier
            .valider(&u, &[ouverture], &Suivi::default())
            .unwrap();
        (dossier, u, capital)
    }

    #[test]
    fn relecture_le_total_du_compte_concorde_avec_son_resume() {
        let (dossier, u, capital) = relecture_dossier("total");
        let c = Choix {
            compte: capital.as_str().into(),
            ..choix(Vue::Compte)
        };
        let lu = consulter(&dossier, &u, &c, 0, true).unwrap();
        println!("{}", lu.resume);
        println!("{:?}", lu.totaux);
        assert!(lu.resume.contains("crédit 0."));
        assert_eq!(lu.totaux[6], "0");
    }
}
