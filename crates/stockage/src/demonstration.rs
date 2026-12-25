//! Dossier d'essai fictif (Voltania Génie Électrique SARL) pour les mesures et
//! les démonstrations. Les montants sont arbitraires : aucun taux, aucun tarif.

use chrono::NaiveDate;
use compta_domaine::{
    Brouillard, CodeExercice, CodeJournal, Ligne, Monnaie, Montant, NumeroCompte, Pays, Sens,
};

use crate::comptes::{NouvelUtilisateur, Utilisateur};
use crate::dossier::{Depot, Dossier, Fiche, NouveauDossier, Systeme};
use crate::droits::Role;
use crate::erreur::{Resultat, refus};
use crate::suivi::Suivi;

pub const RAISON_SOCIALE: &str = "Voltania Génie Électrique SARL";

/// Fiche d'un dossier fictif pour l'exercice 2027 ; l'appelant choisit
/// l'administrateur et son mot de passe.
pub fn nouveau_dossier(identifiant: &str, mot_de_passe: &str) -> Resultat<NouveauDossier> {
    let jour = |m, j| {
        NaiveDate::from_ymd_opt(2027, m, j).ok_or_else(|| refus("Date d'essai refusée.", &[]))
    };
    let monnaie = Monnaie::nouvelle("XOF", "F CFA")?;
    Ok(NouveauDossier {
        fiche: Fiche {
            raison_sociale: RAISON_SOCIALE.into(),
            forme_juridique: "SARL".into(),
            ..Fiche::default()
        },
        pays: Pays::nouveau("BF", "Burkina Faso", monnaie)?,
        systeme: Systeme::Normal,
        exercice: CodeExercice::nouveau("2027")?,
        debut: jour(1, 1)?,
        fin: jour(12, 31)?,
        administrateur: NouvelUtilisateur {
            nom_complet: "Administratrice d'essai".into(),
            identifiant: identifiant.into(),
            mot_de_passe: mot_de_passe.into(),
            role: Role::Administrateur,
        },
    })
}

/// Crée le dossier fictif et le remplit ; rend aussi son administrateur.
pub fn creer(
    depot: &Depot,
    identifiant: &str,
    mot_de_passe: &str,
    lignes: usize,
    suivi: &Suivi<'_>,
) -> Resultat<(Dossier, Utilisateur)> {
    let mut dossier = depot.creer(&nouveau_dossier(identifiant, mot_de_passe)?)?;
    let admin = dossier.connecter(identifiant, mot_de_passe)?;
    remplir(&mut dossier, &admin, lignes, suivi)?;
    Ok((dossier, admin))
}

/// Ajoute au moins `lignes` lignes validées en 2027 : des ventes à trois lignes
/// et des encaissements à deux lignes, par lots de 2 000 écritures. Chaque
/// encaissement porte sur la facture qui le précède ; une sur cinq n'est payée
/// qu'à moitié : aucun client n'est créditeur.
pub fn remplir(
    dossier: &mut Dossier,
    acteur: &Utilisateur,
    lignes: usize,
    suivi: &Suivi<'_>,
) -> Resultat<()> {
    for (code, libelle) in [("VT", "Ventes"), ("EN", "Encaissements")] {
        dossier.enregistrer_journal(acteur, &CodeJournal::nouveau(code)?, libelle)?;
    }
    let plan = dossier.comptes(acteur)?;
    let detail = |prefixe: &str| -> Resultat<NumeroCompte> {
        plan.iter()
            .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
            .map(|c| c.numero.clone())
            .ok_or_else(|| refus("Compte absent du plan : {}.", &[&prefixe]))
    };
    let (client, vente, taxe, banque) = (
        detail("411")?,
        detail("701")?,
        detail("443")?,
        detail("521")?,
    );
    let mut faites = 0;
    let mut piece = 0_u32;
    while faites < lignes {
        suivi.etape(faites as u64, lignes as u64)?;
        let mut lot = Vec::with_capacity(2000);
        while lot.len() < 2000 && faites < lignes {
            piece += 1;
            let ht = i64::from(piece % 97 + 1) * 1_000;
            let tva = i64::from(piece % 13 + 1) * 100;
            let jour = NaiveDate::from_yo_opt(2027, piece % 365 + 1);
            let ligne = |c: &NumeroCompte, sens, montant| {
                Ligne::new(c.clone(), sens, Montant::new(montant))
            };
            let (journal, libelle, contenu) = if piece.is_multiple_of(2) {
                let facture = piece - 1;
                let du = i64::from(facture % 97 + 1) * 1_000 + i64::from(facture % 13 + 1) * 100;
                let paye = if facture.is_multiple_of(5) {
                    du / 2
                } else {
                    du
                };
                (
                    "EN",
                    "Règlement reçu, chèque n°",
                    vec![
                        ligne(&banque, Sens::Debit, paye),
                        ligne(&client, Sens::Credit, paye),
                    ],
                )
            } else {
                (
                    "VT",
                    "Câblage électrique, facture n°",
                    vec![
                        ligne(&client, Sens::Debit, ht + tva),
                        ligne(&vente, Sens::Credit, ht),
                        ligne(&taxe, Sens::Credit, tva),
                    ],
                )
            };
            faites += contenu.len();
            lot.push(Brouillard {
                journal: journal.into(),
                date_valeur: jour,
                reference_piece: format!("P-{piece:06}"),
                libelle: format!("{libelle} {piece}"),
                origine: "essai".into(),
                auteur: String::new(),
                lignes: contenu,
            });
        }
        let arret = Suivi {
            arret: suivi.arret,
            avancement: None,
        };
        dossier.valider(acteur, &lot, &arret)?;
    }
    Ok(())
}
