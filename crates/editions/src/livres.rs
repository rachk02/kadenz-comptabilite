//! Les trois livres, construits des calculs de `compta-domaine`.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use compta_domaine::livres::{self, Balance, BalanceGenerale, CompteGrandLivre};
use compta_domaine::{EcritureValidee, Montant, NumeroCompte, Sens};

use crate::{Colonne, Corps, Edition, Erreur, Genre, Livre, Rangee, Total, Valeur, date};

fn colonne(titre: &'static str, genre: Genre, pdf: bool, part: f32) -> Colonne {
    Colonne {
        titre,
        genre,
        pdf,
        part,
    }
}

fn texte(t: impl Into<String>) -> Valeur {
    Valeur::Texte(t.into())
}

/// Montant d'un côté d'une ligne : vide de l'autre.
fn cote(sens: Sens, voulu: Sens, montant: Montant) -> Valeur {
    if sens == voulu {
        Valeur::Montant(montant.unites().into())
    } else {
        Valeur::Vide
    }
}

fn total(libelle: impl Into<String>, montants: &[(usize, i128)]) -> Total {
    Total {
        libelle: libelle.into(),
        montants: montants.to_vec(),
    }
}

fn large(montant: Montant) -> i128 {
    montant.unites().into()
}

fn controler_date(e: &Edition, d: NaiveDate) -> Result<(), Erreur> {
    if d < e.debut || d > e.fin {
        return Err(Erreur::HorsPeriode(d));
    }
    Ok(())
}

fn rangee_vide(rangees: &mut Vec<Rangee>, message: &str) {
    if rangees.is_empty() {
        rangees.push(Rangee {
            corps: Corps::Titre(message.into()),
            report: None,
        });
    }
}

/// Livre-journal des écritures de la période (date d'enregistrement), ou journal
/// auxiliaire si elles sont d'un seul journal et que `titre` le dit.
pub fn livre_journal<'a>(
    edition: &Edition,
    titre: &str,
    ecritures: impl IntoIterator<Item = &'a EcritureValidee>,
) -> Result<Livre, Erreur> {
    edition.controler()?;
    let ecritures = livres::livre_journal(ecritures);
    let colonnes = vec![
        colonne("Enregistrée le", Genre::Date, false, 0.0),
        colonne("Date de valeur", Genre::Date, false, 0.0),
        colonne("Journal", Genre::Texte, false, 0.0),
        colonne("Numéro", Genre::Texte, false, 0.0),
        colonne("Pièce", Genre::Texte, false, 0.0),
        colonne("Libellé", Genre::Texte, false, 0.0),
        colonne("Origine", Genre::Texte, false, 0.0),
        colonne("Auteur", Genre::Texte, false, 0.0),
        colonne("Correction de", Genre::Texte, false, 0.0),
        colonne("Compte", Genre::Texte, true, 0.0),
        colonne("Intitulé du compte", Genre::Texte, true, 1.0),
        colonne("Débit", Genre::Montant, true, 0.0),
        colonne("Crédit", Genre::Montant, true, 0.0),
    ];
    const DEBIT: usize = 11;
    const CREDIT: usize = 12;
    let (mut debit, mut credit) = (0_i128, 0_i128);
    let mut rangees = Vec::new();
    for e in &ecritures {
        let d = e.donnees();
        if d.exercice != *edition.exercice.code() {
            return Err(Erreur::HorsPeriode(d.date_enregistrement));
        }
        controler_date(edition, d.date_enregistrement)?;
        let numero = format!("{} n° {}", d.journal, e.numero());
        let corrige = e
            .lignes()
            .iter()
            .find_map(|l| l.corrige.as_ref())
            .map(|r| format!("{} n° {}", r.journal, r.numero));
        let mut titre_ecriture = format!(
            "{numero} · enregistrée le {} · date de valeur {} · pièce {} · {} · origine\u{a0}: {} · \
             auteur\u{a0}: {}",
            date(d.date_enregistrement),
            date(d.date_valeur),
            d.reference_piece,
            d.libelle,
            d.origine,
            d.auteur,
        );
        if let Some(c) = &corrige {
            titre_ecriture.push_str(&format!(" · correction en négatif de l'écriture {c}"));
        }
        let report =
            |suite: String, debit, credit| Some(total(suite, &[(DEBIT, debit), (CREDIT, credit)]));
        rangees.push(Rangee {
            corps: Corps::Titre(titre_ecriture),
            report: report(String::new(), debit, credit),
        });
        for (i, l) in e.lignes().iter().enumerate() {
            let suite = if i == 0 {
                String::new()
            } else {
                format!("écriture {numero} (suite)")
            };
            let avant = report(suite, debit, credit);
            match l.sens {
                Sens::Debit => debit += large(l.montant),
                Sens::Credit => credit += large(l.montant),
            }
            rangees.push(Rangee {
                corps: Corps::Detail(vec![
                    Valeur::Date(d.date_enregistrement),
                    Valeur::Date(d.date_valeur),
                    texte(d.journal.as_str()),
                    texte(e.numero().to_string()),
                    texte(&d.reference_piece),
                    texte(&d.libelle),
                    texte(&d.origine),
                    texte(&d.auteur),
                    corrige.as_ref().map_or(Valeur::Vide, texte),
                    texte(l.compte.as_str()),
                    texte(edition.intitule(&l.compte)),
                    cote(l.sens, Sens::Debit, l.montant),
                    cote(l.sens, Sens::Credit, l.montant),
                ]),
                report: avant,
            });
        }
    }
    rangee_vide(&mut rangees, "Aucune écriture sur la période.");
    let totaux = livres::totaux_journal(ecritures.iter().copied())?;
    rangees.push(Rangee {
        corps: Corps::Total(total(
            "Total du journal",
            &[(DEBIT, large(totaux.debit)), (CREDIT, large(totaux.credit))],
        )),
        report: Some(total("", &[(DEBIT, debit), (CREDIT, credit)])),
    });
    Ok(Livre {
        titre: titre.into(),
        debut: edition.debut,
        paysage: false,
        colonnes,
        rangees,
    })
}

/// Grand-livre : `ouverture` donne le solde de chaque compte à l'ouverture de la
/// période, `comptes` ses mouvements ([`livres::grand_livre`]).
pub fn grand_livre(
    edition: &Edition,
    ouverture: &Balance,
    comptes: &BTreeMap<NumeroCompte, CompteGrandLivre>,
) -> Result<Livre, Erreur> {
    edition.controler()?;
    let colonnes = vec![
        colonne("Compte", Genre::Texte, false, 0.0),
        colonne("Intitulé du compte", Genre::Texte, false, 0.0),
        colonne("Enregistrée le", Genre::Date, true, 0.0),
        colonne("Date de valeur", Genre::Date, true, 0.0),
        colonne("Journal", Genre::Texte, true, 0.0),
        colonne("Numéro", Genre::Texte, true, 0.0),
        colonne("Pièce", Genre::Texte, true, 0.0),
        colonne("Libellé", Genre::Texte, true, 1.0),
        colonne("Débit", Genre::Montant, true, 0.0),
        colonne("Crédit", Genre::Montant, true, 0.0),
        colonne("Solde", Genre::Solde, true, 0.0),
    ];
    const DEBIT: usize = 8;
    const CREDIT: usize = 9;
    const SOLDE: usize = 10;
    let numeros: BTreeSet<&NumeroCompte> = ouverture.0.keys().chain(comptes.keys()).collect();
    let vide = CompteGrandLivre::default();
    let (mut total_debit, mut total_credit, mut total_solde) = (0_i128, 0_i128, 0_i128);
    let mut rangees = Vec::new();
    for numero in numeros {
        let compte = comptes.get(numero).unwrap_or(&vide);
        let initial = ouverture.compte(numero).solde()?;
        let intitule = edition.intitule(numero);
        let nom = format!("{} {intitule}", numero.as_str());
        let nom = nom.trim_end();
        let ligne = |date_e, date_v, journal: Valeur, n, piece, libelle, d, c, solde: i128| {
            Corps::Detail(vec![
                texte(numero.as_str()),
                texte(intitule),
                date_e,
                date_v,
                journal,
                n,
                piece,
                libelle,
                d,
                c,
                Valeur::Montant(solde),
            ])
        };
        rangees.push(Rangee {
            corps: Corps::Titre(format!("Compte {nom}")),
            report: None,
        });
        rangees.push(Rangee {
            corps: ligne(
                Valeur::Vide,
                Valeur::Vide,
                Valeur::Vide,
                Valeur::Vide,
                Valeur::Vide,
                texte("Solde à l'ouverture de la période"),
                Valeur::Vide,
                Valeur::Vide,
                large(initial),
            ),
            report: None,
        });
        let (mut debit, mut credit, mut solde) = (0_i128, 0_i128, large(initial));
        let suite = format!("compte {nom} (suite)");
        let report = |debit, credit, solde| {
            Some(total(
                suite.clone(),
                &[(DEBIT, debit), (CREDIT, credit), (SOLDE, solde)],
            ))
        };
        for m in &compte.mouvements {
            if m.ecriture.exercice != *edition.exercice.code() {
                return Err(Erreur::HorsPeriode(m.date_enregistrement));
            }
            controler_date(edition, m.date_enregistrement)?;
            let avant = report(debit, credit, solde);
            match m.sens {
                Sens::Debit => {
                    debit += large(m.montant);
                    solde += large(m.montant);
                }
                Sens::Credit => {
                    credit += large(m.montant);
                    solde -= large(m.montant);
                }
            }
            rangees.push(Rangee {
                corps: ligne(
                    Valeur::Date(m.date_enregistrement),
                    Valeur::Date(m.date_valeur),
                    texte(m.ecriture.journal.as_str()),
                    texte(m.ecriture.numero.to_string()),
                    texte(&m.reference_piece),
                    texte(&m.libelle),
                    cote(m.sens, Sens::Debit, m.montant),
                    cote(m.sens, Sens::Credit, m.montant),
                    solde,
                ),
                report: avant,
            });
        }
        rangees.push(Rangee {
            corps: Corps::Total(total(
                format!("Total du compte {}", numero.as_str()),
                &[
                    (DEBIT, large(compte.cumuls.debit)),
                    (CREDIT, large(compte.cumuls.credit)),
                    (SOLDE, solde),
                ],
            )),
            report: report(debit, credit, solde),
        });
        total_debit += large(compte.cumuls.debit);
        total_credit += large(compte.cumuls.credit);
        total_solde += solde;
    }
    rangee_vide(&mut rangees, "Aucun compte sur la période.");
    rangees.push(Rangee {
        corps: Corps::Total(total(
            "Total du grand-livre",
            &[
                (DEBIT, total_debit),
                (CREDIT, total_credit),
                (SOLDE, total_solde),
            ],
        )),
        report: None,
    });
    Ok(Livre {
        titre: "Grand-livre".into(),
        debut: edition.debut,
        paysage: true,
        colonnes,
        rangees,
    })
}

/// Débiteur et créditeur d'un solde signé, l'autre côté laissé vide.
fn cotes(solde: Montant) -> [Valeur; 2] {
    match solde.unites() {
        0 => [Valeur::Vide, Valeur::Vide],
        s if s > 0 => [Valeur::Montant(s.into()), Valeur::Vide],
        s => [Valeur::Vide, Valeur::Montant(-i128::from(s))],
    }
}

/// Balance générale, ou balance des comptes de tiers selon `titre` et la balance
/// donnée ([`BalanceGenerale::des_comptes_de_tiers`]). Ses cumuls partent de
/// l'ouverture de l'exercice : la période imprimée aussi, jusqu'à la fin de
/// l'édition.
pub fn balance(edition: &Edition, titre: &str, balance: &BalanceGenerale) -> Result<Livre, Erreur> {
    edition.controler()?;
    let colonnes = vec![
        colonne("Compte", Genre::Texte, true, 0.0),
        colonne("Intitulé du compte", Genre::Texte, true, 1.0),
        colonne("Ouverture débit", Genre::Montant, true, 0.0),
        colonne("Ouverture crédit", Genre::Montant, true, 0.0),
        colonne("Mouvements débit", Genre::Montant, true, 0.0),
        colonne("Mouvements crédit", Genre::Montant, true, 0.0),
        colonne("Solde débiteur", Genre::Montant, true, 0.0),
        colonne("Solde créditeur", Genre::Montant, true, 0.0),
    ];
    let montants = |m: [i128; 6]| -> Vec<(usize, i128)> { (2..8).zip(m).collect() };
    let mut cumul = [0_i128; 6];
    let mut rangees = Vec::new();
    for (numero, l) in &balance.0 {
        let [od, oc] = cotes(l.ouverture);
        let [sd, sc] = cotes(l.solde);
        let valeurs = [
            od,
            oc,
            Valeur::Montant(large(l.mouvements.debit)),
            Valeur::Montant(large(l.mouvements.credit)),
            sd,
            sc,
        ];
        let report = Some(total("", &montants(cumul)));
        for (c, v) in cumul.iter_mut().zip(&valeurs) {
            if let Valeur::Montant(m) = v {
                *c += m;
            }
        }
        let mut cellules = vec![texte(numero.as_str()), texte(edition.intitule(numero))];
        cellules.extend(valeurs);
        rangees.push(Rangee {
            corps: Corps::Detail(cellules),
            report,
        });
    }
    rangee_vide(&mut rangees, "Aucun compte sur la période.");
    let t = balance.totaux()?;
    rangees.push(Rangee {
        corps: Corps::Total(total(
            "Totaux",
            &montants([
                large(t.ouverture.debit),
                large(t.ouverture.credit),
                large(t.mouvements.debit),
                large(t.mouvements.credit),
                large(t.soldes.debit),
                large(t.soldes.credit),
            ]),
        )),
        report: Some(total("", &montants(cumul))),
    });
    Ok(Livre {
        titre: titre.into(),
        debut: edition.exercice.debut(),
        paysage: true,
        colonnes,
        rangees,
    })
}
