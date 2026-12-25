//! Bilan (modèles p. 1002 et 1003).

use std::collections::BTreeMap;

use compta_domaine::Montant;

use crate::{
    Anomalie, Colonne, Contenu, ErreurEtat, Etat, Modele, Place, Raison, Soldes, Statut, Tables,
    comptes,
};

/// Totaux des modèles p. 1002 et 1003 : la colonne `formule` des tables est vide
/// pour le bilan. Chaque total vient après ceux qu'il additionne.
const TOTAUX: [(&str, &[&str]); 14] = [
    ("AD", &["AE", "AF", "AG", "AH"]),
    ("AI", &["AJ", "AK", "AL", "AM", "AN"]),
    ("AQ", &["AR", "AS"]),
    ("AZ", &["AD", "AI", "AP", "AQ"]),
    ("BG", &["BH", "BI", "BJ"]),
    ("BK", &["BA", "BB", "BG"]),
    ("BT", &["BQ", "BR", "BS"]),
    ("BZ", &["AZ", "BK", "BT", "BU"]),
    (
        "CP",
        &["CA", "CB", "CD", "CE", "CF", "CG", "CH", "CJ", "CL", "CM"],
    ),
    ("DD", &["DA", "DB", "DC"]),
    ("DF", &["CP", "DD"]),
    ("DP", &["DH", "DI", "DJ", "DK", "DM", "DN"]),
    ("DT", &["DQ", "DR"]),
    ("DZ", &["DF", "DP", "DT", "DV"]),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bilan {
    pub actif: Etat,
    pub passif: Etat,
    /// Communes aux deux côtés.
    pub anomalies: Vec<Anomalie>,
}

/// Le premier total qui couvre, directement ou non, toutes les références.
fn sous_total(references: &[&str]) -> Option<&'static str> {
    fn couvre(total: &str, reference: &str) -> bool {
        TOTAUX
            .iter()
            .find(|(t, _)| *t == total)
            .is_some_and(|(_, fils)| fils.iter().any(|f| *f == reference || couvre(f, reference)))
    }
    TOTAUX
        .iter()
        .map(|(t, _)| *t)
        .find(|t| references.iter().all(|r| couvre(t, r)))
}

impl Tables {
    /// Le résultat (CJ) reçoit les comptes 13 de la table et la somme directe
    /// des classes 6 à 8, sans passer par les postes du compte de résultat :
    /// un compte de gestion sans poste se voit à l'écart entre CJ et XI.
    pub fn bilan(&self, soldes: &Soldes, precedents: Option<&Soldes>) -> Result<Bilan, ErreurEtat> {
        let actif = |r: &str| self.actif.iter().any(|m| m.reference == r);
        let mut contenus: BTreeMap<&str, Contenu> = BTreeMap::new();
        for r in self.regles.iter().filter(|r| r.etat.starts_with("bilan-")) {
            contenus.entry(&r.reference).or_default().statut = r.statut;
        }
        let mut anomalies = Vec::new();
        let tous = comptes(soldes, precedents);
        let gestion = |exercice: usize| {
            tous.iter().any(|(c, n, p)| {
                c.as_str().starts_with(['6', '7', '8']) && [*n, *p][exercice] != Montant::ZERO
            })
        };
        for &(compte, solde, avant) in &tous {
            if compte.as_str().starts_with("13")
                && [solde, avant]
                    .iter()
                    .enumerate()
                    .any(|(e, m)| *m != Montant::ZERO && gestion(e))
            {
                signaler(
                    &mut anomalies,
                    compte,
                    solde,
                    avant,
                    Raison::ResultatNonAffecte,
                );
            }
        }
        for (compte, solde, avant) in comptes(soldes, precedents) {
            let numero = compte.as_str();
            if numero.starts_with('9') {
                continue;
            }
            if numero.starts_with(['6', '7', '8']) {
                contenus.entry("CJ").or_default().ajouter(
                    Colonne::Brut,
                    compte,
                    solde.oppose()?,
                    avant.oppose()?,
                )?;
                continue;
            }
            // Le sens de chaque exercice décide de son côté : un découvert en N
            // peut avoir été un solde débiteur en N-1.
            for (exercice, m) in [(0, solde), (1, avant)] {
                if m == Montant::ZERO {
                    continue;
                }
                let place = self.placer(&["bilan-actif", "bilan-passif"], numero, m.unites());
                let (cible, colonne, statut) = match place {
                    Place::Poste(r, colonne, statut) => (Some(r), colonne, statut),
                    Place::Partage(refs, colonne, statut) => {
                        let refs: Vec<_> = refs.into_iter().collect();
                        // Une déduction ou un passif se lit en crédit.
                        let attendu = if actif(refs[0]) && colonne == Colonne::Brut {
                            m
                        } else {
                            m.oppose()?
                        };
                        let saisie = self.repartitions[exercice].get(numero).filter(|p| {
                            p.keys().all(|r| refs.contains(&r.as_str()))
                                && crate::repartition_valide(p, attendu)
                        });
                        if let Some(parts) = saisie {
                            for (r, part) in parts {
                                let Some(cible) = refs.iter().find(|x| *x == r) else {
                                    continue;
                                };
                                let (n, p) = if exercice == 0 {
                                    (*part, Montant::ZERO)
                                } else {
                                    (Montant::ZERO, *part)
                                };
                                let contenu = contenus.entry(cible).or_default();
                                contenu.statut = contenu.statut.max(statut);
                                contenu.ajouter(colonne, compte, n, p)?;
                            }
                            continue;
                        }
                        // Sans réponse, le compte détaillé propose son poste.
                        if let Some(r) = self.designe(numero, &refs.iter().copied().collect()) {
                            let valeur = m.oppose()?;
                            let (n, p) = if exercice == 0 {
                                (valeur, Montant::ZERO)
                            } else {
                                (Montant::ZERO, valeur)
                            };
                            let contenu = contenus.entry(r).or_default();
                            contenu.statut = contenu.statut.max(statut.max(Statut::Deduit));
                            contenu.ajouter(colonne, compte, n, p)?;
                            continue;
                        }
                        // L'exercice déjà réparti ne montre plus de montant.
                        let montre = |e: usize, m: Montant| {
                            if e != exercice && self.repartitions[e].contains_key(numero) {
                                Montant::ZERO
                            } else {
                                m
                            }
                        };
                        signaler(
                            &mut anomalies,
                            compte,
                            montre(0, solde),
                            montre(1, avant),
                            Raison::NonReparti,
                        );
                        (sous_total(&refs), colonne, statut.max(Statut::Deduit))
                    }
                    Place::Aucune => {
                        signaler(&mut anomalies, compte, solde, avant, Raison::SansPoste);
                        continue;
                    }
                    Place::Plusieurs => (None, Colonne::Brut, Statut::Lu),
                };
                let Some(cible) = cible else {
                    signaler(
                        &mut anomalies,
                        compte,
                        solde,
                        avant,
                        Raison::PlusieursPostes,
                    );
                    continue;
                };
                // Débit à l'actif et déduction : en positif ; passif : crédit.
                let en_positif = actif(cible) && colonne == Colonne::Brut;
                let valeur = if en_positif { m } else { m.oppose()? };
                let (n, p) = if exercice == 0 {
                    (valeur, Montant::ZERO)
                } else {
                    (Montant::ZERO, valeur)
                };
                let contenu = contenus.entry(cible).or_default();
                contenu.statut = contenu.statut.max(statut);
                contenu.ajouter(colonne, compte, n, p)?;
            }
        }
        for (total, fils) in TOTAUX {
            let mut somme = contenus.remove(total).unwrap_or_default();
            for f in fils {
                if let Some(c) = contenus.get(f) {
                    somme.absorber(c)?;
                }
            }
            contenus.insert(total, somme);
        }
        let mut etat = |modeles: &[Modele]| -> Result<Etat, ErreurEtat> {
            let postes = modeles
                .iter()
                .map(|m| {
                    contenus
                        .remove(m.reference.as_str())
                        .unwrap_or_default()
                        .poste(m.clone(), precedents.is_some())
                })
                .collect::<Result<_, _>>()?;
            Ok(Etat {
                postes,
                anomalies: Vec::new(),
            })
        };
        let actif = etat(&self.actif)?;
        let passif = etat(&self.passif)?;
        if let Some(reference) = contenus.keys().next() {
            return Err(ErreurEtat::Table(format!(
                "{reference} n'est dans aucun modèle de bilan"
            )));
        }
        Ok(Bilan {
            actif,
            passif,
            anomalies,
        })
    }
}

/// Une anomalie par compte et par raison.
fn signaler(
    anomalies: &mut Vec<Anomalie>,
    compte: &compta_domaine::NumeroCompte,
    solde: Montant,
    solde_precedent: Montant,
    raison: Raison,
) {
    if !anomalies
        .iter()
        .any(|a| a.compte == *compte && a.raison == raison)
    {
        anomalies.push(Anomalie {
            compte: compte.clone(),
            solde,
            solde_precedent,
            raison,
        });
    }
}
