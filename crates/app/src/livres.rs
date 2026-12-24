//! Journaux, grand-livre et balance à l'écran. La base n'est lue que par le fil de
//! travail ([`Lecteur`]) ; le fil de l'interface reçoit des textes prêts, par tranches,
//! et jette toute réponse d'un choix abandonné.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use compta_domaine::livres::{Balance, Cumuls, LigneBalance};
use compta_domaine::{CodeJournal, Montant, RefEcriture, Sens};
use compta_stockage::{Dossier, Filtre, JOURNAL_A_NOUVEAUX, LigneLivre, Resultat, Utilisateur};
use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, VecModel};

use crate::session::Lecteur;
use crate::{FenetrePrincipale, LigneFicheUi, LivresApi, RangeeUi};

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
}

/// Une ligne prête à afficher, et ce qu'elle ouvre.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Rangee {
    cellules: Vec<String>,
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
    Ok(dossier
        .comptes(u)?
        .into_iter()
        .map(|c| (c.numero.as_str().to_string(), c.libelle))
        .collect())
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
    let Some(dernier) = exercices.len().checked_sub(1) else {
        return Ok(contenu);
    };
    let rang = usize::try_from(choix.exercice).map_or(dernier, |r| r.min(dernier));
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
        Vue::Journal | Vue::GrandLivre | Vue::Compte => {
            match choix.vue {
                Vue::Journal => filtre.journal = journal.map(|j| j.code.clone()),
                Vue::GrandLivre => filtre.compte = choix.compte.trim().to_string(),
                // Depuis la balance : de l'ouverture de l'exercice à la même date.
                _ => {
                    filtre.du = None;
                    filtre.compte = choix.compte.clone();
                }
            }
            let tranche = if choix.vue == Vue::Journal {
                dossier.journal(u, &filtre, debut, TRANCHE)?
            } else {
                dossier.grand_livre(u, &filtre, debut, TRANCHE)?
            };
            contenu.total = tranche.total;
            contenu.lignes = tranche.lignes.into_iter().map(ligne_livre).collect();
            if !entier {
                return Ok(contenu);
            }
            if contenu.total > 0 {
                let totaux = dossier.balance(u, &filtre)?.totaux()?;
                contenu.totaux = totaux_livre(totaux);
            }
            if choix.vue != Vue::Journal && !filtre.compte.is_empty() {
                let comptes = balance_generale()?.des_comptes(&[filtre.compte.as_str()]);
                if !comptes.0.is_empty() {
                    let t = comptes.totaux()?;
                    let difference = |c: Cumuls| c.solde();
                    let solde = solde_dit(difference(t.soldes)?);
                    let ouverture = solde_dit(difference(t.ouverture)?);
                    let nom = libelles(dossier, u)?
                        .remove(&filtre.compte)
                        .map_or_else(String::new, |n| format!("{n}. "));
                    contenu.resume = format!(
                        "{nom}Ouverture : {ouverture}. Depuis l'ouverture : débit {}, crédit {}. Solde au {} : {solde}.",
                        montant(t.mouvements.debit),
                        montant(t.mouvements.credit),
                        jour(date_fin),
                    );
                }
            }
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

#[derive(Debug, Default)]
struct FicheEcriture {
    titre: String,
    infos: Vec<String>,
    /// Compte, libellé, débit, crédit.
    lignes: Vec<[String; 4]>,
    total: String,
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
    Ok(Some(FicheEcriture {
        titre: format!("Écriture {} n° {}", cible.journal.as_str(), cible.numero),
        infos,
        lignes,
        total: format!("Total : {}", montant(total)),
    }))
}

/// Liste servie par tranches : la longueur est celle de la liste entière, les lignes
/// absentes sont demandées quand la liste les dessine.
struct Liste {
    total: Cell<usize>,
    tranches: RefCell<BTreeMap<usize, Vec<Rangee>>>,
    /// Dernière tranche demandée et pas encore lue.
    voulue: Cell<Option<usize>>,
    demander: Box<dyn Fn()>,
    notify: ModelNotify,
}

impl Liste {
    fn new(demander: impl Fn() + 'static) -> Self {
        Liste {
            total: Cell::new(0),
            tranches: RefCell::default(),
            voulue: Cell::new(None),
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
        self.voulue.set(None);
        self.total.set(total);
        self.notify.reset();
    }

    fn completer(&self, rang: usize, lignes: Vec<Rangee>) {
        let n = lignes.len();
        self.tranches.borrow_mut().insert(rang, lignes);
        for i in 0..n {
            self.notify.row_changed(rang * TRANCHE + i);
        }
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
                cellules: textes(r.cellules),
                fort: r.fort,
            },
            None => {
                if self.voulue.replace(Some(i / TRANCHE)) != Some(i / TRANCHE) {
                    (self.demander)();
                }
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
}

struct Ecrans {
    fenetre: slint::Weak<FenetrePrincipale>,
    lecteur: Lecteur,
    listes: [Rc<Liste>; 5],
    vues: [EtatVue; 5],
    courante: usize,
    fiche_generation: u64,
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
    f.global::<LivresApi>().set_fiche_ouverte(false);
}

/// Envoie une lecture au fil de travail ; la réponse revient à `recevoir`.
fn lire(e: &Ecrans, n: usize, debut: usize, entier: bool) {
    let choix = e.vues[n].choix.clone();
    let generation = e.vues[n].generation;
    let fenetre = e.fenetre.clone();
    e.lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.map(|(dossier, u)| {
            catch_unwind(AssertUnwindSafe(|| {
                consulter(dossier, u, &choix, debut, entier).map_err(|e| e.to_string())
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
                let listes = c.listes;
                api.set_exercices(textes(listes.exercices));
                api.set_periodes(textes(listes.periodes));
                api.set_journaux(textes(listes.journaux));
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
        // La liste a défilé pendant la lecture : lire la dernière tranche voulue.
        match liste.voulue.get() {
            Some(t) if t != debut / TRANCHE && !liste.tranches.borrow().contains_key(&t) => {
                e.vues[n].en_vol = true;
                lire(e, n, t * TRANCHE, false);
            }
            _ => liste.voulue.set(None),
        }
    }
    montrer(e, f);
}

/// Relit une vue avec les choix en cours. Le même choix garde la place et la ligne.
fn afficher(e: &mut Ecrans, f: &FenetrePrincipale, n: usize) {
    let api = f.global::<LivresApi>();
    let choix = choix_courant(&api, VUES[n]);
    e.courante = n;
    let vue = &mut e.vues[n];
    if vue.choix != choix {
        remettre_en_haut(&api, VUES[n]);
        vue.choix = choix;
        fermer_fiche(e, f);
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
            api.set_fiche_infos(textes(fiche.infos));
            api.set_fiche_lignes(ModelRc::new(VecModel::from(
                fiche
                    .lignes
                    .into_iter()
                    .map(|[compte, libelle, debit, credit]| LigneFicheUi {
                        compte: compte.into(),
                        libelle: libelle.into(),
                        debit: debit.into(),
                        credit: credit.into(),
                    })
                    .collect::<Vec<_>>(),
            )));
            api.set_fiche_total(fiche.total.into());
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
    api.set_exercice(-1);
    api.set_periode(0);
    api.set_journal(0);
    api.set_onglet_journaux(0);
    api.set_onglet_balance(0);
    api.set_compte_cherche("".into());
    api.set_compte_ouvert("".into());
    api.set_exercices(textes(Vec::new()));
    api.set_periodes(textes(Vec::new()));
    api.set_journaux(textes(Vec::new()));
    api.set_fiche_infos(textes(Vec::new()));
    api.set_fiche_lignes(ModelRc::default());
    montrer(e, f);
}

pub(crate) fn installer(f: &FenetrePrincipale, lecteur: Lecteur) {
    let listes: [Rc<Liste>; 5] = std::array::from_fn(|n| {
        Rc::new(Liste::new(move || {
            // La liste est en train d'être dessinée : la demande part juste après.
            slint::Timer::single_shot(Duration::ZERO, move || {
                avec(|e, _| {
                    let liste = e.listes[n].clone();
                    if let Some(t) = liste.voulue.get()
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
    let ecrans = Ecrans {
        fenetre: f.as_weak(),
        lecteur,
        listes,
        vues: Default::default(),
        courante: 0,
        fiche_generation: 0,
    };
    montrer(&ecrans, f);
    ECRANS.set(Some(ecrans));

    api.on_afficher(|vue| avec(|e, f| afficher(e, f, rang(vue))));
    api.on_ouvrir(|vue, ligne| avec(|e, f| ouvrir(e, f, rang(vue), ligne)));
    api.on_fermer_fiche(|| avec(fermer_fiche));
    api.on_oublier(|| avec(oublier));
}

#[cfg(test)]
mod essais {
    use super::*;
    use compta_domaine::{Brouillard, Ligne, NumeroCompte};
    use compta_stockage::{Depot, Suivi, demonstration};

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
        assert_eq!(journal.total, grand_livre.total);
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
        let cible = compte.lignes[0].ecriture.clone().unwrap();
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
        assert_eq!((demandes.get(), liste.voulue.get()), (1, Some(1)));
        liste.completer(1, vec![Rangee::default(); TRANCHE]);
        assert!(liste.rangee(199).is_some() && liste.rangee(200).is_none());
    }
}
