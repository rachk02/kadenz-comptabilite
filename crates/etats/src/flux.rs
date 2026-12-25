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
    pub controle_precedent: Option<Montant>,
    pub ecart_precedent: Option<Montant>,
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
/// Variation d'une ligne : (postes du bilan, comptes exclus, signe).
/// Les exclusions sont les créances et dettes d'investissement et de
/// financement (note (1), p. 991) : cessions et acquisitions d'immobilisations,
/// fonds de dotation et subventions à recevoir, apporteurs, dividendes, titres
/// non libérés. Le 4582 ne dit pas s'il s'agit d'une subvention
/// d'investissement : exclu et signalé.
const VARIATIONS: [(&str, &[&str], &[&str], bool); 4] = [
    ("FB", &["BA"], &["485"], true),
    ("FC", &["BB"], &[], true),
    (
        "FD",
        &["BH", "BI", "BJ"],
        &["414", "4493", "4494", "4581", "4582", "461", "467"],
        true,
    ),
    (
        "FE",
        &["DH", "DI", "DJ", "DK", "DM", "DN"],
        &["404", "461", "465", "467", "4726", "481", "482"],
        false,
    ),
];

/// Comptes d'un autre poste ajoutés à une ligne (p. 991) : (ligne, poste,
/// compte, à l'actif). Intérêts courus, puis écarts de conversion
/// d'exploitation, qui neutralisent la réévaluation des créances et des dettes.
const AJOUTS: [(&str, &str, &str, bool); 9] = [
    ("FD", "AS", "276", true),
    ("FE", "DA", "166", false),
    ("FE", "DB", "176", false),
    ("FE", "DA", "183", false),
    ("FD", "BU", "4781", true),
    ("FD", "DV", "4791", false),
    ("FE", "BU", "4783", true),
    ("FE", "DV", "4793", false),
    ("FE", "DV", "4794", false),
];

/// Le plan imprime deux fois « dettes d'exploitation » (4793, 4794) ; les 4786,
/// 4788, 4797 et 4798 ne sont rattachés à aucune activité par la source.
fn a_trancher(compte: &NumeroCompte) -> bool {
    let nets = ["4781", "4782", "4783", "4784", "4791", "4792", "4793"];
    commence(compte, &["4582"]) || (commence(compte, &["478", "479"]) && !commence(compte, &nets))
}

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
        // Dotations HAO à court terme, traitées comme les reprises 849.
        ("RP", &[]),
    ] {
        let poste = resultat
            .poste(reference)
            .ok_or_else(|| ErreurEtat::Table(format!("poste {reference} absent")))?;
        statut = statut.max(poste.statut);
        for c in poste
            .composants
            .iter()
            .filter(|c| !commence(&c.compte, exclus))
            .filter(|c| reference != "RP" || commence(&c.compte, &["839"]))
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
    let interets = AJOUTS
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
    /// Les réponses du dossier corrigent FD (comptes à l'actif) et FE (au
    /// passif) : le compte y entre ou en sort.
    fn appliquer_reponses(
        &self,
        bilan: &Bilan,
        ligne: &str,
        case: &mut Case,
    ) -> Result<(), ErreurEtat> {
        let (etat, actif) = match ligne {
            "FD" => (&bilan.actif, true),
            "FE" => (&bilan.passif, false),
            _ => return Ok(()),
        };
        if self.exploitation.is_empty() {
            return Ok(());
        }
        case.parts
            .retain(|c, _| !self.exploitation.contains_key(c.as_str()));
        // Les sous-totaux du bilan répètent les comptes : une part par compte.
        for c in etat.postes.iter().flat_map(|p| &p.composants) {
            if self.exploitation.get(c.compte.as_str()) == Some(&true) {
                let variation = c.montant.moins(c.precedent)?;
                let flux = if actif {
                    variation.oppose()?
                } else {
                    variation
                };
                case.parts.insert(c.compte.clone(), flux);
            }
        }
        case.montant = Some(Montant::somme(case.parts.values().copied())?);
        Ok(())
    }

    fn colonne_de_flux(&self, e: Exercices) -> Result<Colonne, ErreurEtat> {
        let resultat = self.compte_de_resultat(e.soldes, None)?;
        let bilan = self.bilan(e.soldes, e.precedents)?;
        // Sans table du passif, ni variation du passif ni trésorerie nette.
        let avec_passif = self
            .regles
            .iter()
            .any(|r| r.etat == "bilan-passif" && !r.comptes.est_vide());
        let parts_de_tresorerie = || -> Result<BTreeMap<NumeroCompte, Montant>, ErreurEtat> {
            let mut parts = BTreeMap::new();
            for (poste, actif) in [
                (bilan.actif.poste("BT"), true),
                (bilan.passif.poste("DT"), false),
            ] {
                for c in poste.into_iter().flat_map(|p| &p.composants) {
                    if c.precedent != Montant::ZERO {
                        let m = if actif {
                            c.precedent
                        } else {
                            c.precedent.oppose()?
                        };
                        ajouter(&mut parts, &c.compte, m)?;
                    }
                }
            }
            Ok(parts)
        };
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
                match tresorerie(true)? {
                    Some((m, statut)) => Case {
                        montant: Some(m),
                        statut,
                        parts: parts_de_tresorerie()?,
                    },
                    None => Case::default(),
                }
            } else if let Some(&(ligne, postes, exclus, actif)) =
                VARIATIONS.iter().find(|v| v.0 == reference)
            {
                if e.precedents.is_some() && (ligne != "FE" || avec_passif) {
                    let mut case = variations(&bilan, ligne, postes, exclus, actif)?;
                    self.appliquer_reponses(&bilan, ligne, &mut case)?;
                    case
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
                        // Un total hors capacité reste non calculé.
                        (Some(a), Some(b)) => a.plus(b).ok(),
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
            if commence(compte, &["83"]) && !commence(compte, &["839"]) && *solde != Montant::ZERO {
                anomalies.push(Anomalie {
                    compte: compte.clone(),
                    solde: *solde,
                    solde_precedent: e
                        .precedents
                        .and_then(|p| p.get(compte))
                        .copied()
                        .unwrap_or_default(),
                    raison: Raison::HorsFormule,
                });
            }
        }
        for (compte, solde, avant) in crate::comptes(e.soldes, e.precedents) {
            if a_trancher(compte) && !self.exploitation.contains_key(compte.as_str()) {
                anomalies.push(Anomalie {
                    compte: compte.clone(),
                    solde,
                    solde_precedent: avant,
                    raison: Raison::ATrancher,
                });
            }
        }
        Ok(Colonne {
            cases,
            controle: tresorerie(false)?.map(|(m, _)| m),
            anomalies,
        })
    }

    /// `anterieurs` : soldes de l'exercice N-2 s'il y en a, et lignes saisies de
    /// N-1, pour la colonne précédente ; sans eux elle reste vide. Sans soldes
    /// N-2, les variations et la trésorerie d'ouverture de N-1 ne se calculent pas.
    pub fn flux(
        &self,
        exercice: Exercices,
        anterieurs: Option<(Option<&Soldes>, &Saisies)>,
    ) -> Result<Flux, ErreurEtat> {
        let n = self.colonne_de_flux(exercice)?;
        // Pour la colonne précédente, les répartitions reculent d'un exercice.
        let mut reculees = self.clone();
        reculees.repartitions = [
            self.repartitions[1].clone(),
            self.repartitions[2].clone(),
            Default::default(),
        ];
        let n1 = match (exercice.precedents, anterieurs) {
            (Some(soldes), Some((avant, saisies))) => {
                Some(reculees.colonne_de_flux(Exercices {
                    soldes,
                    precedents: avant,
                    saisies,
                })?)
            }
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
        let zh = lignes.iter().find(|l| l.modele.reference == "ZH");
        let ecart = |zh: Option<Montant>, controle: Option<Montant>| match (zh, controle) {
            (Some(zh), Some(c)) => Ok::<_, ErreurEtat>(zh.moins(c).ok()),
            _ => Ok(None),
        };
        let controle_precedent = n1.as_ref().and_then(|c| c.controle);
        let ecart_n = ecart(zh.and_then(|l| l.montant), n.controle)?;
        let ecart_precedent = ecart(zh.and_then(|l| l.precedent), controle_precedent)?;
        Ok(Flux {
            lignes,
            anomalies: n.anomalies,
            anomalies_precedent: anomalies_precedent.unwrap_or_default(),
            controle: n.controle,
            ecart: ecart_n,
            controle_precedent,
            ecart_precedent,
        })
    }
}
