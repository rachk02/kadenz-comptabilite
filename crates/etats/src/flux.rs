//! Tableau des flux de trésorerie (modèle p. 1018, règles p. 987 à 995 du texte
//! intégral, note 34 p. 1043). Aucun tableau officiel ne rattache les lignes aux
//! comptes : FA à FE sont déduites des règles écrites (statut `deduit` au
//! moins) ; FF à FQ demandent des mouvements et sont données par l'appelant,
//! jamais remplies ni déduites de l'écart de contrôle.

use std::collections::BTreeMap;

use compta_domaine::{Montant, NumeroCompte};

use crate::{Anomalie, Bilan, Composant, ErreurEtat, Etat, Modele, Raison, Soldes, Statut, Tables};

/// Lignes que l'appelant saisit : montant signé tel qu'il entre dans les totaux
/// (un décaissement est négatif).
pub const A_SAISIR: [&str; 12] = [
    "FF", "FG", "FH", "FI", "FJ", "FK", "FL", "FM", "FN", "FO", "FP", "FQ",
];

pub type Saisies = BTreeMap<String, Montant>;

/// Un exercice : ses soldes, ceux d'avant et ses lignes saisies.
#[derive(Debug, Clone, Copy)]
pub struct Exercices<'a> {
    pub soldes: &'a Soldes,
    pub precedents: Option<&'a Soldes>,
    pub saisies: &'a Saisies,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LigneFlux {
    pub modele: Modele,
    /// `None` : intertitre, ligne à saisir ou total incomplet. Jamais zéro par
    /// défaut.
    pub montant: Option<Montant>,
    pub precedent: Option<Montant>,
    pub composants: Vec<Composant>,
    pub statut: Statut,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Flux {
    pub lignes: Vec<LigneFlux>,
    pub anomalies: Vec<Anomalie>,
    pub anomalies_precedent: Vec<Anomalie>,
    /// Trésorerie actif moins trésorerie passif à la clôture.
    pub controle: Option<Montant>,
    /// ZH moins le contrôle : nul si le tableau est juste.
    pub ecart: Option<Montant>,
}

impl Flux {
    pub fn ligne(&self, reference: &str) -> Option<&LigneFlux> {
        self.lignes.iter().find(|l| l.modele.reference == reference)
    }

    pub fn statut(&self) -> Statut {
        self.lignes
            .iter()
            .map(|l| l.statut)
            .max()
            .unwrap_or_default()
    }
}

/// Variation d'une ligne : (postes du bilan, comptes exclus, signe).
/// Les exclusions sont les créances et dettes d'investissement et de
/// financement (note (1), p. 991) : cessions et acquisitions d'immobilisations,
/// subventions à recevoir, apporteurs, dividendes, titres non libérés.
const VARIATIONS: [(&str, &[&str], &[&str], bool); 4] = [
    ("FB", &["BA"], &["485"], true),
    ("FC", &["BB"], &[], true),
    (
        "FD",
        &["BH", "BI", "BJ"],
        &["414", "4494", "461", "467"],
        true,
    ),
    (
        "FE",
        &["DH", "DI", "DJ", "DK", "DM", "DN"],
        &["404", "461", "465", "467", "4726", "481", "482"],
        false,
    ),
];

/// Intérêts courus ajoutés à une ligne (p. 991) : (ligne, poste, compte, signe).
const INTERETS: [(&str, &str, &str, bool); 4] = [
    ("FD", "AS", "276", true),
    ("FE", "DA", "166", false),
    ("FE", "DB", "176", false),
    ("FE", "DA", "183", false),
];

fn commence(compte: &NumeroCompte, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| compte.as_str().starts_with(p))
}

/// Une ligne calculée pour un exercice : montant et part de chaque compte.
#[derive(Debug, Clone, Default)]
struct Case {
    montant: Option<Montant>,
    parts: BTreeMap<NumeroCompte, Montant>,
    statut: Statut,
}

impl Case {
    fn de(parts: BTreeMap<NumeroCompte, Montant>, statut: Statut) -> Result<Self, ErreurEtat> {
        Ok(Case {
            montant: Some(Montant::somme(parts.values().copied())?),
            parts,
            statut,
        })
    }
}

fn ajouter(
    parts: &mut BTreeMap<NumeroCompte, Montant>,
    compte: &NumeroCompte,
    montant: Montant,
) -> Result<(), ErreurEtat> {
    let part = parts.entry(compte.clone()).or_default();
    *part = part.plus(montant)?;
    Ok(())
}

/// Capacité d'autofinancement globale : EBE, moins les cessions courantes (654,
/// 754), plus produits et moins charges encaissables restants.
fn cafg(resultat: &Etat) -> Result<Case, ErreurEtat> {
    let mut parts = BTreeMap::new();
    let mut statut = Statut::Deduit;
    for (reference, exclus) in [
        ("XD", &["654", "754"][..]),
        ("TK", &[]),
        ("TM", &[]),
        // Produits HAO et transferts, sans les reprises 86. Les 849, à court
        // terme, restent : FB et FE, nets, les compensent.
        ("TO", &["86"]),
        ("RM", &[]),
        ("RQ", &[]),
        ("RS", &[]),
    ] {
        let poste = resultat
            .poste(reference)
            .ok_or_else(|| ErreurEtat::Table(format!("poste {reference} absent")))?;
        statut = statut.max(poste.statut);
        for c in poste
            .composants
            .iter()
            .filter(|c| !commence(&c.compte, exclus))
        {
            ajouter(&mut parts, &c.compte, c.montant)?;
        }
    }
    Case::de(parts, statut)
}

fn variations(
    bilan: &Bilan,
    ligne: &str,
    postes: &[&str],
    exclus: &[&str],
    a_l_actif: bool,
) -> Result<Case, ErreurEtat> {
    let mut parts = BTreeMap::new();
    let mut statut = Statut::Deduit;
    let interets = INTERETS
        .iter()
        .filter(|i| i.0 == ligne)
        .map(|&(_, poste, compte, actif)| (poste, Some(compte), actif));
    let entiers = postes.iter().map(|&p| (p, None, a_l_actif));
    for (reference, seul, actif) in entiers.chain(interets) {
        let poste = bilan
            .actif
            .poste(reference)
            .or_else(|| bilan.passif.poste(reference))
            .ok_or_else(|| ErreurEtat::Table(format!("poste {reference} absent")))?;
        statut = statut.max(poste.statut);
        for c in &poste.composants {
            let retenu = match seul {
                Some(s) => c.compte.as_str().starts_with(s),
                None => !commence(&c.compte, exclus),
            };
            if retenu {
                // Actif qui augmente : trésorerie en moins.
                let variation = c.montant.moins(c.precedent)?;
                let flux = if actif {
                    variation.oppose()?
                } else {
                    variation
                };
                ajouter(&mut parts, &c.compte, flux)?;
            }
        }
    }
    Case::de(parts, statut)
}

struct Colonne {
    cases: Vec<Case>,
    controle: Option<Montant>,
    anomalies: Vec<Anomalie>,
}

impl Tables {
    fn colonne_de_flux(&self, e: Exercices) -> Result<Colonne, ErreurEtat> {
        let resultat = self.compte_de_resultat(e.soldes, None)?;
        let bilan = self.bilan(e.soldes, e.precedents)?;
        // Sans table du passif, ni variation du passif ni trésorerie nette.
        let avec_passif = self
            .regles
            .iter()
            .any(|r| r.etat == "bilan-passif" && !r.comptes.est_vide());
        let tresorerie = |precedente: bool| -> Result<Option<(Montant, Statut)>, ErreurEtat> {
            let (Some(a), Some(p)) = (bilan.actif.poste("BT"), bilan.passif.poste("DT")) else {
                return Ok(None);
            };
            let montants = if precedente {
                (a.precedent, p.precedent)
            } else {
                (Some(a.montant), Some(p.montant))
            };
            Ok(match montants {
                (Some(a_), Some(p_)) if avec_passif => {
                    Some((a_.moins(p_)?, a.statut.max(p.statut)))
                }
                _ => None,
            })
        };
        let mut cases: Vec<Case> = Vec::new();
        for modele in &self.flux {
            let reference = modele.reference.as_str();
            let case = if reference == "FA" {
                cafg(&resultat)?
            } else if reference == "ZA" {
                tresorerie(true)?.map_or_else(Case::default, |(m, statut)| Case {
                    montant: Some(m),
                    statut,
                    ..Case::default()
                })
            } else if let Some(&(ligne, postes, exclus, actif)) =
                VARIATIONS.iter().find(|v| v.0 == reference)
            {
                if e.precedents.is_some() && (ligne != "FE" || avec_passif) {
                    variations(&bilan, ligne, postes, exclus, actif)?
                } else {
                    Case::default()
                }
            } else if A_SAISIR.contains(&reference) {
                Case {
                    montant: e.saisies.get(reference).copied(),
                    ..Case::default()
                }
            } else if modele.formule.is_empty() {
                Case::default()
            } else {
                let mut montant = Some(Montant::ZERO);
                let mut parts = BTreeMap::new();
                let mut statut = Statut::Lu;
                for terme in crate::termes(&modele.formule) {
                    let i = self.flux[..cases.len()]
                        .iter()
                        .position(|m| m.reference == terme)
                        .ok_or_else(|| {
                            ErreurEtat::Table(format!("{reference} : {terme} inconnu"))
                        })?;
                    let source = &cases[i];
                    statut = statut.max(source.statut);
                    montant = match (montant, source.montant) {
                        (Some(a), Some(b)) => Some(a.plus(b)?),
                        _ => None,
                    };
                    for (compte, m) in &source.parts {
                        ajouter(&mut parts, compte, *m)?;
                    }
                }
                Case {
                    montant,
                    parts,
                    statut,
                }
            };
            cases.push(case);
        }
        let mut anomalies = bilan.anomalies.clone();
        anomalies.extend(resultat.anomalies.iter().cloned());
        // La formule imprimée (p. 989 et 1043) ne cite pas les charges HAO :
        // un solde au 83 est signalé, à confirmer par le comptable.
        for (compte, solde) in e.soldes {
            if commence(compte, &["83"]) && *solde != Montant::ZERO {
                anomalies.push(Anomalie {
                    compte: compte.clone(),
                    solde: *solde,
                    solde_precedent: Montant::ZERO,
                    raison: Raison::HorsFormule,
                });
            }
        }
        Ok(Colonne {
            cases,
            controle: tresorerie(false)?.map(|(m, _)| m),
            anomalies,
        })
    }

    /// `anterieurs` : soldes de l'exercice N-2 et lignes saisies de N-1, pour la
    /// colonne précédente ; sans eux elle reste vide.
    pub fn flux(
        &self,
        exercice: Exercices,
        anterieurs: Option<(&Soldes, &Saisies)>,
    ) -> Result<Flux, ErreurEtat> {
        let n = self.colonne_de_flux(exercice)?;
        let n1 = match (exercice.precedents, anterieurs) {
            (Some(soldes), Some((avant, saisies))) => Some(self.colonne_de_flux(Exercices {
                soldes,
                precedents: Some(avant),
                saisies,
            })?),
            _ => None,
        };
        let anomalies_precedent = n1.as_ref().map(|c| c.anomalies.clone());
        let mut lignes = Vec::new();
        for (i, (modele, case)) in self.flux.iter().zip(n.cases).enumerate() {
            let avant = n1.as_ref().map(|c| &c.cases[i]);
            let mut parts: BTreeMap<NumeroCompte, (Montant, Montant)> = BTreeMap::new();
            for (compte, m) in case.parts {
                parts.entry(compte).or_default().0 = m;
            }
            for (compte, m) in avant.into_iter().flat_map(|c| &c.parts) {
                parts.entry(compte.clone()).or_default().1 = *m;
            }
            lignes.push(LigneFlux {
                modele: modele.clone(),
                montant: case.montant,
                precedent: avant.and_then(|c| c.montant),
                composants: parts
                    .into_iter()
                    .map(|(compte, (montant, precedent))| Composant {
                        compte,
                        montant,
                        precedent,
                    })
                    .collect(),
                statut: case.statut,
            });
        }
        let zh = lignes
            .iter()
            .find(|l| l.modele.reference == "ZH")
            .and_then(|l| l.montant);
        let ecart = match (zh, n.controle) {
            (Some(zh), Some(c)) => Some(zh.moins(c)?),
            _ => None,
        };
        Ok(Flux {
            lignes,
            anomalies: n.anomalies,
            anomalies_precedent: anomalies_precedent.unwrap_or_default(),
            controle: n.controle,
            ecart,
        })
    }
}
