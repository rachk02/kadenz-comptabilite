//! Bilan, compte de résultat, flux de trésorerie et notes annexes en PDF et Excel.
//! Les montants viennent de `compta-etats` : rien n'est recalculé ici.
//!
//! Chaque ligne du modèle, intertitres et totaux compris, est une ligne de détail :
//! Excel garde ainsi les références et les notes dans leurs colonnes. Une valeur
//! absente reste vide, jamais zéro.

use compta_domaine::Montant;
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
