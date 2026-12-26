//! Bilan, compte de résultat, flux de trésorerie et notes annexes en PDF et Excel.
//! Les montants viennent de `compta-etats` : rien n'est recalculé ici.
//!
//! Chaque ligne du modèle, intertitres et totaux compris, est une ligne de détail :
//! Excel garde ainsi les références et les notes dans leurs colonnes. Une valeur
//! absente reste vide, jamais zéro.

use compta_domaine::Montant;
use compta_etats::smt::{Case, EtatVentilation, JournalSmt, LigneSmt, Motif, NoteSmt, Smt};
use compta_etats::{A_SAISIR, Anomalie, Bilan, Etat, Flux, Poste, Raison};

use crate::{Colonne, Corps, Genre, Livre, Rangee, Valeur};

/// Pourquoi un compte est signalé.
pub fn raison(r: Raison) -> &'static str {
    match r {
        Raison::SansPoste => "aucun poste ne reçoit ce compte",
        Raison::PlusieursPostes => "plusieurs postes reçoivent ce compte",
        Raison::NonReparti => {
            "compte partagé entre des postes, sans clé de répartition : compté au sous-total"
        }
        Raison::HorsFormule => "charges HAO absentes de la formule officielle de la CAFG",
        Raison::ResultatNonAffecte => {
            "résultat antérieur non affecté, présent avec des comptes de gestion"
        }
        Raison::ATrancher => "traitement non précisé par la source : à trancher",
    }
}

/// Une ligne signalée dans le fichier : un contrôle ou un compte.
#[derive(Debug, Clone, Default)]
pub struct Signalement {
    pub texte: String,
    pub montant: Option<Montant>,
    pub precedent: Option<Montant>,
}

/// Les comptes signalés, avec leur solde ; sans exercice précédent, sa colonne
/// reste vide.
pub fn signalements<'a>(
    anomalies: impl IntoIterator<Item = &'a Anomalie>,
    avec_precedent: bool,
) -> Vec<Signalement> {
    anomalies
        .into_iter()
        .map(|a| Signalement {
            texte: format!(
                "Anomalie, compte {} : {}",
                a.compte.as_str(),
                raison(a.raison)
            ),
            montant: Some(a.solde),
            precedent: avec_precedent.then_some(a.solde_precedent),
        })
        .collect()
}

fn texte(t: impl Into<String>) -> Valeur {
    Valeur::Texte(t.into())
}

fn montant(m: Option<Montant>) -> Valeur {
    m.map_or(Valeur::Vide, |m| Valeur::Montant(m.unites().into()))
}

fn colonne(titre: &'static str, genre: Genre, part: f32) -> Colonne {
    Colonne {
        titre,
        genre,
        pdf: true,
        part,
    }
}

fn detail(cellules: Vec<Valeur>) -> Rangee {
    Rangee {
        corps: Corps::Detail(cellules),
        report: None,
    }
}

/// Ajoute les signalements : libellé en deuxième colonne, soldes dans les
/// colonnes `rang` et `rang + 1`.
fn annexer(rangees: &mut Vec<Rangee>, largeur: usize, rang: usize, lignes: &[Signalement]) {
    for s in lignes {
        let mut cellules = vec![Valeur::Vide; largeur];
        cellules[1] = texte(&s.texte);
        cellules[rang] = montant(s.montant);
        cellules[rang + 1] = montant(s.precedent);
        rangees.push(detail(cellules));
    }
}

fn livre(titre: &str, edition_debut: chrono::NaiveDate, colonnes: Vec<Colonne>) -> Livre {
    Livre {
        titre: titre.into(),
        debut: edition_debut,
        paysage: false,
        colonnes,
        rangees: Vec::new(),
    }
}

fn intertitre(largeur: usize, libelle: &str) -> Rangee {
    let mut cellules = vec![Valeur::Vide; largeur];
    cellules[1] = texte(libelle);
    detail(cellules)
}

/// Bilan : l'actif puis le passif, dans l'ordre des modèles.
pub fn bilan(debut: chrono::NaiveDate, bilan: &Bilan, signales: &[Signalement]) -> Livre {
    let mut l = livre(
        "Bilan",
        debut,
        vec![
            colonne("Réf", Genre::Texte, 0.0),
            colonne("Libellé", Genre::Texte, 1.0),
            colonne("Note", Genre::Texte, 0.0),
            colonne("Brut N", Genre::Montant, 0.0),
            colonne("Amort.\u{a0}et dépréc.\u{a0}N", Genre::Montant, 0.0),
            colonne("Net N", Genre::Montant, 0.0),
            colonne("Net N-1", Genre::Montant, 0.0),
        ],
    );
    l.paysage = true;
    let ligne = |p: &Poste, actif: bool| {
        detail(vec![
            texte(&p.modele.reference),
            texte(&p.modele.libelle),
            texte(&p.modele.note),
            montant(actif.then_some(p.brut)),
            montant(actif.then_some(p.deductions)),
            montant(Some(p.montant)),
            montant(p.precedent),
        ])
    };
    l.rangees.push(intertitre(7, "ACTIF"));
    l.rangees
        .extend(bilan.actif.postes.iter().map(|p| ligne(p, true)));
    l.rangees.push(intertitre(7, "PASSIF"));
    l.rangees
        .extend(bilan.passif.postes.iter().map(|p| ligne(p, false)));
    annexer(&mut l.rangees, 7, 5, signales);
    l
}

pub fn resultat(debut: chrono::NaiveDate, etat: &Etat, signales: &[Signalement]) -> Livre {
    let mut l = livre(
        "Compte de résultat",
        debut,
        vec![
            colonne("Réf", Genre::Texte, 0.0),
            colonne("Libellé", Genre::Texte, 1.0),
            colonne("Signe", Genre::Texte, 0.0),
            colonne("Note", Genre::Texte, 0.0),
            colonne("Exercice N", Genre::Montant, 0.0),
            colonne("Exercice N-1", Genre::Montant, 0.0),
        ],
    );
    l.rangees.extend(etat.postes.iter().map(|p| {
        detail(vec![
            texte(&p.modele.reference),
            texte(&p.modele.libelle),
            texte(&p.modele.signe),
            texte(&p.modele.note),
            montant(Some(p.montant)),
            montant(p.precedent),
        ])
    }));
    annexer(&mut l.rangees, 6, 4, signales);
    l
}

/// Une ligne à saisir sans valeur le dit ; un total incomplet reste vide.
pub fn flux(debut: chrono::NaiveDate, flux: &Flux, signales: &[Signalement]) -> Livre {
    let mut l = livre(
        "Tableau des flux de trésorerie",
        debut,
        vec![
            colonne("Réf", Genre::Texte, 0.0),
            colonne("Libellé", Genre::Texte, 1.0),
            colonne("Note", Genre::Texte, 0.0),
            colonne("Exercice N", Genre::Montant, 0.0),
            colonne("Exercice N-1", Genre::Montant, 0.0),
        ],
    );
    l.rangees.extend(flux.lignes.iter().map(|f| {
        let reference = f.modele.reference.as_str();
        let n = match f.montant {
            None if A_SAISIR.contains(&reference) => texte("À saisir"),
            m => montant(m),
        };
        detail(vec![
            texte(reference),
            texte(&f.modele.libelle),
            texte(&f.modele.note),
            n,
            montant(f.precedent),
        ])
    }));
    annexer(&mut l.rangees, 5, 3, signales);
    l
}

/// Un tableau d'une note : en-têtes (libellé puis valeurs) et lignes.
#[derive(Debug, Clone, Default)]
pub struct TableauEdite {
    pub colonnes: Vec<String>,
    pub lignes: Vec<(String, Vec<Valeur>)>,
}

#[derive(Debug, Clone, Default)]
pub struct NoteEditee<'a> {
    pub numero: &'a str,
    pub titre: &'a str,
    pub texte: &'a str,
    pub sans_objet: bool,
    pub tableaux: Vec<TableauEdite>,
    /// Ce qui empêche des totaux, dit sous la note.
    pub avertissements: Vec<String>,
}

/// Colonnes de valeurs d'un tableau de note, au plus (note 3A).
const VALEURS: [&str; 7] = ["(1)", "(2)", "(3)", "(4)", "(5)", "(6)", "(7)"];

/// Notes annexes : un titre par note, ses tableaux (chacun précédé du nom de
/// ses colonnes), puis son texte, un paragraphe par ligne.
pub fn notes<'a>(
    debut: chrono::NaiveDate,
    notes: impl IntoIterator<Item = NoteEditee<'a>>,
) -> Livre {
    let mut colonnes = vec![
        colonne("Note", Genre::Texte, 0.0),
        colonne("Libellé", Genre::Texte, 1.0),
    ];
    colonnes.extend(VALEURS.map(|t| colonne(t, Genre::Montant, 0.0)));
    let largeur = colonnes.len();
    let mut l = livre("Notes annexes", debut, colonnes);
    l.paysage = true;
    for n in notes {
        let mut titre = intertitre(largeur, n.titre);
        if let Corps::Detail(cellules) = &mut titre.corps {
            cellules[0] = texte(n.numero);
        }
        l.rangees.push(titre);
        if n.sans_objet {
            l.rangees.push(intertitre(largeur, "Sans objet"));
        }
        for t in n.tableaux {
            let legende: Vec<String> = t
                .colonnes
                .iter()
                .skip(1)
                .enumerate()
                .map(|(i, c)| format!("({}) {c}", i + 1))
                .collect();
            l.rangees.push(intertitre(largeur, &legende.join(" ; ")));
            for (libelle, valeurs) in t.lignes {
                let mut cellules = vec![Valeur::Vide, texte(libelle)];
                cellules.extend(valeurs);
                cellules.resize(largeur, Valeur::Vide);
                l.rangees.push(detail(cellules));
            }
        }
        l.rangees
            .extend(n.avertissements.iter().map(|a| intertitre(largeur, a)));
        l.rangees
            .extend(n.texte.lines().map(|p| intertitre(largeur, p)));
    }
    l
}

/// Une case du Système minimal : un montant non calculé le dit, jamais zéro.
fn case(c: &Case) -> Valeur {
    match c {
        Ok(m) => montant(Some(*m)),
        Err(Motif::SansExercicePrecedent) => Valeur::Vide,
        Err(Motif::ASaisir) => texte("À saisir"),
        Err(_) => texte("Non calculé"),
    }
}

fn colonnes_smt(libelle: &'static str) -> Vec<Colonne> {
    vec![
        colonne("Réf", Genre::Texte, 0.0),
        colonne(libelle, Genre::Texte, 1.0),
        colonne("Note", Genre::Texte, 0.0),
        colonne("Exercice N", Genre::Montant, 0.0),
        colonne("Exercice N-1", Genre::Montant, 0.0),
    ]
}

fn ligne_smt(l: &LigneSmt) -> Rangee {
    detail(vec![
        Valeur::Vide,
        texte(&l.libelle),
        texte(&l.note),
        case(&l.montant),
        case(&l.precedent),
    ])
}

/// Bilan du Système minimal de trésorerie.
pub fn smt_bilan(debut: chrono::NaiveDate, smt: &Smt, signales: &[Signalement]) -> Livre {
    let mut l = livre("Bilan SMT", debut, colonnes_smt("Libellé"));
    l.rangees.push(intertitre(5, "ACTIF"));
    l.rangees.extend(smt.actif.iter().map(ligne_smt));
    let (n, n1) = smt
        .total_actif
        .map_or((None, None), |(n, n1)| (Some(n), n1));
    l.rangees.push(detail(vec![
        Valeur::Vide,
        texte("Total actif"),
        Valeur::Vide,
        n.map_or_else(|| texte("Non calculé"), |m| montant(Some(m))),
        montant(n1),
    ]));
    l.rangees.push(intertitre(5, "PASSIF"));
    l.rangees.extend(smt.passif.iter().map(ligne_smt));
    l.rangees.push(detail(vec![
        Valeur::Vide,
        texte("Total passif"),
        Valeur::Vide,
        texte("Non calculé"),
        texte("Non calculé"),
    ]));
    annexer(&mut l.rangees, 5, 3, signales);
    l
}

pub fn smt_resultat(debut: chrono::NaiveDate, smt: &Smt, signales: &[Signalement]) -> Livre {
    let mut l = livre("Compte de résultat SMT", debut, colonnes_smt("Rubriques"));
    l.rangees.extend(smt.resultat.iter().map(ligne_smt));
    annexer(&mut l.rangees, 5, 3, signales);
    l
}

/// Colonnes de ventilation de la note 4 : les neuf imprimées (p. 1086), puis celle
/// que le logiciel ajoute, comme le NB de la page le permet.
pub const VENTILATIONS_SMT: [&str; 10] = [
    "Ventes",
    "Autres recettes",
    "Matériel et mobilier",
    "Achats marchandises",
    "Achats matières et fournitures",
    "Loyers",
    "Salaires",
    "Impôts et taxes",
    "Autres dépenses",
    "Hors résultat (exploitant, emprunt, immobilisation)",
];

/// Ce qu'une ligne du journal dit à la place de ses colonnes, s'il y a lieu.
pub fn etat_ventilation(etat: &EtatVentilation) -> Option<String> {
    match etat {
        EtatVentilation::Donnee => None,
        EtatVentilation::AVentiler => Some("À ventiler".into()),
        EtatVentilation::Ailleurs(compte) => Some(format!("Voir le journal {}", compte.as_str())),
        EtatVentilation::NonRepartie => Some("Non répartie entre les journaux".into()),
    }
}

/// Journal de trésorerie d'un compte et d'un mois : seules les colonnes de
/// ventilation qui portent un montant sont imprimées.
pub fn smt_journal(
    debut: chrono::NaiveDate,
    titre: &str,
    journal: &JournalSmt,
    signales: &[Signalement],
) -> Livre {
    let servies: Vec<u8> = (1..=10)
        .filter(|c| {
            journal
                .lignes
                .iter()
                .any(|l| l.ventilation.iter().any(|v| v.0 == *c))
        })
        .collect();
    let mut colonnes = vec![
        colonne("Date", Genre::Date, 0.0),
        colonne("Libellé", Genre::Texte, 1.0),
        colonne("Recettes", Genre::Montant, 0.0),
        colonne("Dépenses", Genre::Montant, 0.0),
        colonne("Solde", Genre::Montant, 0.0),
    ];
    colonnes.extend(servies.iter().map(|c| {
        let titre = VENTILATIONS_SMT[usize::from(*c) - 1];
        colonne(titre, Genre::Montant, 0.0)
    }));
    // Une ligne sans colonnes dit pourquoi, comme à l'écran.
    let explique = journal
        .lignes
        .iter()
        .any(|l| etat_ventilation(&l.etat).is_some());
    if explique {
        colonnes.push(colonne("Ventilation", Genre::Texte, 0.0));
    }
    let largeur = colonnes.len();
    let mut l = livre(titre, debut, colonnes);
    l.paysage = true;
    let solde = |libelle: &str, m: Montant| {
        let mut cellules = vec![Valeur::Vide; largeur];
        cellules[1] = texte(libelle);
        cellules[4] = montant(Some(m));
        detail(cellules)
    };
    l.rangees.push(solde("Report à nouveau", journal.report));
    for e in &journal.lignes {
        let mut cellules = vec![
            Valeur::Date(e.date),
            texte(&e.libelle),
            montant(Some(e.recette).filter(|m| *m != Montant::ZERO)),
            montant(Some(e.depense).filter(|m| *m != Montant::ZERO)),
            montant(Some(e.solde)),
        ];
        cellules.extend(
            servies
                .iter()
                .map(|c| montant(e.ventilation.iter().find(|v| v.0 == *c).map(|v| v.1))),
        );
        if explique {
            cellules.push(etat_ventilation(&e.etat).map_or(Valeur::Vide, |dit| texte(&dit)));
        }
        l.rangees.push(detail(cellules));
    }
    l.rangees
        .push(solde("Solde à reporter", journal.solde_a_reporter));
    annexer(&mut l.rangees, largeur, 2, signales);
    l
}

/// Notes du Système minimal : les textes imprimés du modèle, les totaux des
/// comptes et ce que le dossier a écrit.
pub fn smt_notes<'a>(
    debut: chrono::NaiveDate,
    notes: impl IntoIterator<Item = (&'a NoteSmt, &'a str)>,
    signales: &[Signalement],
) -> Livre {
    let mut l = livre("Notes SMT", debut, colonnes_smt("Libellé"));
    for (n, saisi) in notes {
        l.rangees.push(intertitre(5, &n.titre));
        l.rangees.extend(n.textes.iter().map(|t| intertitre(5, t)));
        l.rangees.extend(
            n.colonnes
                .iter()
                .map(|c| intertitre(5, &format!("Colonnes : {}", c.join(" ; ")))),
        );
        l.rangees.extend(n.lignes.iter().map(|ligne| {
            let mut r = ligne_smt(ligne);
            if let Corps::Detail(cellules) = &mut r.corps
                && ligne.precedent == Err(Motif::ASaisir)
            {
                cellules[4] = Valeur::Vide;
            }
            r
        }));
        l.rangees.extend(n.mention.iter().map(|m| intertitre(5, m)));
        l.rangees.extend(saisi.lines().map(|p| intertitre(5, p)));
    }
    annexer(&mut l.rangees, 5, 3, signales);
    l
}
