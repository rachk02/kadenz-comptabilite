//! Une année 2025 fictive de Voltania Génie Électrique SARL, passée par le
//! stockage comme des saisies. Un exercice 2024 d'un mois, avec le seul apport
//! en capital, est clos et reporté : les flux de 2025 ont un exercice d'avant. Montants, noms et dates sont fixes et inventés :
//! aucun tarif, aucun taux officiel (le 7 % est le « Taux d'essai » du manuel).
//! Le choix des comptes ne dit pas comment enregistrer une opération réelle.
//! La dotation suppose les ordinateurs amortis sur 5 ans au prorata (11 mois
//! de 2025 sur 1 200 000, soit 220 000) : choix fictif lui aussi.
//! La date de clôture de 2024 est fixe ; le logiciel date lui-même, à l'heure
//! du poste, l'audit, l'import du relevé, le lettrage et le pointage.

use std::error::Error;
use std::path::{Component, Path, PathBuf, Prefix};

use chrono::{Datelike, NaiveDate};
use compta_domaine::lettrage::{IdLigne, LigneTiers};
use compta_domaine::rapprochement::{IdElement, LigneReleve, Releve};
use compta_domaine::tva::TauxTva;
use compta_domaine::{
    Brouillard, CodeExercice, CodeJournal, Ligne, Monnaie, Montant, NumeroCompte, Pays, Sens,
};
use compta_etats::A_SAISIR;
use compta_stockage::{
    Depot, Dossier, Fiche, FicheTiers, NouveauDossier, NouvelUtilisateur, Role, Suivi, Systeme,
    TypeTiers, Utilisateur,
};
use serde_json::Value;

pub const RAISON_SOCIALE: &str = "Voltania Génie Électrique SARL";
pub const IDENTIFIANT: &str = "essai";
/// Mot de passe d'essai du manuel : ce dossier ne contient rien de réel.
pub const MOT_DE_PASSE: &str = "Mot-de-passe d'essai é1";

type Fait<T> = Result<T, Box<dyn Error>>;

const CLIENTS: [(&str, &str); 3] = [
    ("41111", "Client Essai Alpha"),
    ("41112", "Client Essai Gamma"),
    ("41113", "Client Essai Delta"),
];
const FOURNISSEURS: [(&str, &str); 2] = [
    ("40111", "Fournisseur Essai Bêta"),
    ("40112", "Fournisseur Essai Epsilon"),
];
const BANQUE: &str = "5211";

/// Montants hors taxe des ventes, de janvier à décembre.
const VENTES: [i64; 12] = [
    1_800_000, 2_100_000, 2_400_000, 1_900_000, 2_600_000, 2_800_000, 2_200_000, 1_700_000,
    2_500_000, 3_000_000, 2_700_000, 3_200_000,
];
/// Achats de marchandises des mois impairs.
const ACHATS: [i64; 6] = [
    1_200_000, 1_400_000, 1_100_000, 1_500_000, 1_300_000, 1_600_000,
];
/// La facture de mars n'est jamais réglée ; celle de décembre pas encore.
const IMPAYES: [u32; 2] = [3, 12];

/// Refuse tout préfixe autre qu'une lettre de lecteur : un partage réseau ou un
/// chemin de périphérique peut désigner les données sous un autre nom.
fn lecteur_local(chemin: &Path) -> bool {
    match chemin.components().next() {
        Some(Component::Prefix(p)) => {
            matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => true,
    }
}

/// Forme comparable d'un chemin absolu, sans rien créer (principe de
/// `forme_reelle` dans l'application) : le plus long début existant est
/// canonisé (jonctions, noms courts, préfixe `\\?\`), la casse est ignorée.
/// Refusé s'il mène hors d'un lecteur local.
fn forme_reelle(chemin: &Path) -> Fait<PathBuf> {
    let reel = chemin
        .ancestors()
        .find_map(|a| Some((a, a.canonicalize().ok()?)))
        .map(|(a, c)| c.join(chemin.strip_prefix(a).unwrap_or(Path::new(""))))
        .unwrap_or_else(|| chemin.to_path_buf());
    if !lecteur_local(chemin) || !lecteur_local(&reel) {
        return Err(
            "Seul un lecteur local est accepté (ni partage réseau ni périphérique).".into(),
        );
    }
    Ok(PathBuf::from(reel.to_string_lossy().to_lowercase()))
}

/// Les données des applications de ce poste.
fn interdits_du_poste() -> Vec<PathBuf> {
    let variable = |nom| std::env::var_os(nom).map(PathBuf::from);
    [
        variable("APPDATA"),
        variable("LOCALAPPDATA").map(|p| p.join("Kadenz")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// La racine absolue où écrire : nouvelle, et hors des bases `interdits`.
fn racine_neuve(cible: &Path, interdits: &[PathBuf]) -> Fait<PathBuf> {
    let racine = std::path::absolute(cible)?;
    if racine.components().any(|c| c == Component::ParentDir) {
        return Err("Le chemin ne doit pas contenir « .. ».".into());
    }
    let reelle = forme_reelle(&racine)?;
    for base in interdits {
        if reelle.starts_with(forme_reelle(base)?) {
            return Err("Jamais dans les données des applications du poste (%APPDATA%).".into());
        }
    }
    if racine.exists() {
        return Err(format!("Le dossier existe déjà : {}", racine.display()).into());
    }
    Ok(racine)
}

/// Crée la racine des données (celle que désigne `COMPTA_DONNEES`) et le
/// dossier de démonstration ; refuse un chemin qui existe.
pub fn creer_dans(cible: &Path) -> Fait<PathBuf> {
    let racine = racine_neuve(cible, &interdits_du_poste())?;
    ecrire_dossier(&racine)?;
    Ok(racine)
}

fn jour(mois: u32, jour: u32) -> Fait<NaiveDate> {
    Ok(NaiveDate::from_ymd_opt(2025, mois, jour).ok_or("Date d'essai refusée.")?)
}

fn ligne(compte: &str, sens: Sens, montant: i64) -> Fait<Ligne> {
    Ok(Ligne::new(
        NumeroCompte::nouveau(compte)?,
        sens,
        Montant::new(montant),
    ))
}

#[derive(Default)]
struct Saisies(Vec<Brouillard>);

impl Saisies {
    fn passer(
        &mut self,
        journal: &str,
        date: NaiveDate,
        reference: String,
        libelle: String,
        debits: &[(&str, i64)],
        credits: &[(&str, i64)],
    ) -> Fait<()> {
        let mut lignes = Vec::new();
        for &(compte, montant) in debits {
            lignes.push(ligne(compte, Sens::Debit, montant)?);
        }
        for &(compte, montant) in credits {
            lignes.push(ligne(compte, Sens::Credit, montant)?);
        }
        self.0.push(Brouillard {
            journal: journal.into(),
            date_valeur: Some(date),
            reference_piece: reference,
            libelle,
            origine: "essai".into(),
            auteur: String::new(),
            lignes,
        });
        Ok(())
    }
}

/// L'exercice 2024 : l'apport en capital, rien d'autre.
fn ouverture() -> Fait<Vec<Brouillard>> {
    let mut s = Saisies::default();
    s.passer(
        "BQ",
        NaiveDate::from_ymd_opt(2024, 12, 2).ok_or("Date d'essai refusée.")?,
        "CAP-01".into(),
        "Apport en capital".into(),
        &[(BANQUE, 5_000_000)],
        &[("1013", 5_000_000)],
    )?;
    Ok(s.0)
}

fn annee() -> Fait<Vec<Brouillard>> {
    let mut s = Saisies::default();
    s.passer(
        "AC",
        jour(2, 10)?,
        "IMM-01".into(),
        "Ordinateurs du bureau d'études".into(),
        &[("2442", 1_200_000), ("4451", 84_000)],
        &[("4812", 1_284_000)],
    )?;
    s.passer(
        "BQ",
        jour(2, 20)?,
        "REG-IMM-01".into(),
        "Règlement des ordinateurs".into(),
        &[("4812", 1_284_000)],
        &[(BANQUE, 1_284_000)],
    )?;

    for (mois, ht) in (1..).zip(VENTES) {
        let taxe = ht * 7 / 100;
        let (client, nom) = CLIENTS[(mois as usize - 1) % CLIENTS.len()];
        let piece = format!("FA-{mois:02}");
        s.passer(
            "VT",
            jour(mois, 5)?,
            piece.clone(),
            format!("Installation électrique, {nom}"),
            &[(client, ht + taxe)],
            &[("7061", ht), ("4432", taxe)],
        )?;
        if !IMPAYES.contains(&mois) {
            s.passer(
                "BQ",
                jour(mois, 25)?,
                piece,
                format!("Règlement reçu, {nom}"),
                &[(BANQUE, ht + taxe)],
                &[(client, ht + taxe)],
            )?;
        }
        s.passer(
            "OD",
            jour(mois, 27)?,
            format!("PAIE-{mois:02}"),
            "Salaires du mois".into(),
            &[("6611", 600_000)],
            &[("422", 600_000)],
        )?;
        s.passer(
            "BQ",
            jour(mois, 28)?,
            format!("VIR-PAIE-{mois:02}"),
            "Virement des salaires".into(),
            &[("422", 600_000)],
            &[(BANQUE, 600_000)],
        )?;
    }

    for (rang, ht) in (0_u32..).zip(ACHATS) {
        let mois = 2 * rang + 1;
        let taxe = ht * 7 / 100;
        let (fournisseur, nom) = FOURNISSEURS[rang as usize % FOURNISSEURS.len()];
        let piece = format!("ACH-{mois:02}");
        s.passer(
            "AC",
            jour(mois, 8)?,
            piece.clone(),
            format!("Achat de marchandises, {nom}"),
            &[("6011", ht), ("4452", taxe)],
            &[(fournisseur, ht + taxe)],
        )?;
        // L'achat de novembre reste dû.
        if mois < 11 {
            s.passer(
                "BQ",
                jour(mois + 1, 12)?,
                piece,
                format!("Règlement, {nom}"),
                &[(fournisseur, ht + taxe)],
                &[(BANQUE, ht + taxe)],
            )?;
        }
    }

    // TVA : liquidation par trimestre, payée le mois suivant (choix d'essai).
    for (trimestre, fin) in (1_u32..).zip([(3, 31), (6, 30), (9, 30), (12, 31)]) {
        let dans = |b: &&Brouillard| {
            b.date_valeur
                .is_some_and(|d| d.month().div_ceil(3) == trimestre)
        };
        let somme = |compte: &str| -> i64 {
            s.0.iter()
                .filter(dans)
                .filter(|b| b.journal != "TV")
                .flat_map(|b| &b.lignes)
                .filter(|l| l.compte.as_str() == compte)
                .map(|l| l.montant.unites())
                .sum()
        };
        let (collectee, achats, immobilisations) = (somme("4432"), somme("4452"), somme("4451"));
        let due = collectee - achats - immobilisations;
        let mut credits = vec![("4452", achats), ("4441", due)];
        if immobilisations > 0 {
            credits.push(("4451", immobilisations));
        }
        s.passer(
            "TV",
            jour(fin.0, fin.1)?,
            format!("TVA-T{trimestre}"),
            format!("Liquidation de la TVA, trimestre {trimestre}"),
            &[("4432", collectee)],
            &credits,
        )?;
        // Celle du quatrième trimestre reste due à la clôture.
        if trimestre < 4 {
            s.passer(
                "BQ",
                jour(fin.0 + 1, 15)?,
                format!("REG-TVA-T{trimestre}"),
                format!("Paiement de la TVA, trimestre {trimestre}"),
                &[("4441", due)],
                &[(BANQUE, due)],
            )?;
        }
    }

    s.passer(
        "OD",
        jour(12, 31)?,
        "AMO-2025".into(),
        "Amortissement des ordinateurs".into(),
        &[("6813", 220_000)],
        &[("2844", 220_000)],
    )?;
    s.passer(
        "OD",
        jour(12, 31)?,
        "INV-2025".into(),
        "Stock de marchandises à l'inventaire".into(),
        &[("3111", 900_000)],
        &[("6031", 900_000)],
    )?;
    // Numérotation dans l'ordre des dates ; le tri garde l'ordre d'un même jour.
    s.0.sort_by_key(|b| b.date_valeur);
    Ok(s.0)
}

fn ecrire_dossier(racine: &Path) -> Fait<(Dossier, Utilisateur)> {
    let code = CodeExercice::nouveau("2024")?;
    let nouveau = NouveauDossier {
        fiche: Fiche {
            raison_sociale: RAISON_SOCIALE.into(),
            forme_juridique: "SARL".into(),
            adresse: "BP 0000, Ouagadougou (fictif)".into(),
            immatriculation: "ESSAI-RCCM-0001".into(),
            numero_fiscal: "ESSAI-IFU-0001".into(),
        },
        pays: Pays::nouveau("BF", "Burkina Faso", Monnaie::nouvelle("XOF", "FCFA")?)?,
        systeme: Systeme::Normal,
        exercice: code.clone(),
        debut: NaiveDate::from_ymd_opt(2024, 12, 1).ok_or("Date d'essai refusée.")?,
        fin: NaiveDate::from_ymd_opt(2024, 12, 31).ok_or("Date d'essai refusée.")?,
        administrateur: NouvelUtilisateur {
            nom_complet: "Administratrice d'essai".into(),
            identifiant: IDENTIFIANT.into(),
            mot_de_passe: MOT_DE_PASSE.into(),
            role: Role::Administrateur,
        },
    };
    let mut dossier = Depot::new(racine).creer(&nouveau)?;
    let u = dossier.connecter(IDENTIFIANT, MOT_DE_PASSE)?;

    let liquidation = CodeJournal::nouveau("TV")?;
    dossier.enregistrer_journal(&u, &liquidation, "Liquidation de la TVA")?;
    dossier.regler_journaux_de_liquidation_tva(&u, &[liquidation])?;
    dossier.regler_taux_tva(
        &u,
        &[TauxTva {
            libelle: "Taux d'essai".into(),
            centiemes: 700,
            comptes: ["4432", "4451", "4452"]
                .into_iter()
                .map(NumeroCompte::nouveau)
                .collect::<Result<_, _>>()?,
        }],
    )?;

    let tiers = CLIENTS
        .iter()
        .map(|c| (TypeTiers::Client, c))
        .chain(FOURNISSEURS.iter().map(|f| (TypeTiers::Fournisseur, f)));
    for (type_tiers, &(numero, nom)) in tiers {
        let compte = NumeroCompte::nouveau(numero)?;
        dossier.ajouter_compte(&u, &compte, nom)?;
        let fiche = FicheTiers {
            nom: nom.into(),
            type_tiers,
            adresse: String::new(),
            telephone: String::new(),
            localisation: String::new(),
            ifu: String::new(),
            rccm: String::new(),
            regime_imposition: String::new(),
            actif: true,
        };
        dossier.enregistrer_tiers(&u, None, &fiche, &[compte])?;
    }

    let suivi = Suivi::default();
    dossier.valider(&u, &ouverture()?, &suivi)?;
    let exercice = CodeExercice::nouveau("2025")?;
    dossier.creer_exercice(&u, &exercice, jour(1, 1)?, jour(12, 31)?)?;
    // La clôture reporte elle-même les à-nouveaux sur 2025.
    dossier.cloturer_exercice(&u, &code, jour(1, 15)?, &suivi)?;
    dossier.valider(&u, &annee()?, &suivi)?;
    // Lignes du tableau des flux que le logiciel ne calcule pas, sous la clé
    // que lit l'écran des états : seule l'acquisition des ordinateurs.
    // Saisie hors taxe : les 84 000 de TVA ont été récupérés par la
    // liquidation, aucune ligne calculée ne les reprend (TTC : écart de 84 000).
    let flux = A_SAISIR
        .iter()
        .map(|&r| {
            let montant = if r == "FG" { -1_200_000 } else { 0 };
            (r.to_string(), montant.into())
        })
        .collect();
    dossier.regler_parametre(&u, "etats.flux.2025", &Value::Object(flux))?;
    lettrer(&mut dossier, &u)?;
    pointer(&mut dossier, &u)?;
    Ok((dossier, u))
}

fn lignes_de(dossier: &Dossier, u: &Utilisateur, c: &NumeroCompte) -> Fait<Vec<LigneTiers>> {
    let lignes = dossier.lignes_a_lettrer(u, c)?;
    Ok(lignes.into_iter().map(|l| l.ligne).collect())
}

/// Lettre les règlements jusqu'en août ; la suite reste à proposer.
fn lettrer(dossier: &mut Dossier, u: &Utilisateur) -> Fait<()> {
    let limite = jour(8, 31)?;
    for (numero, _) in CLIENTS.into_iter().chain(FOURNISSEURS) {
        let compte = NumeroCompte::nouveau(numero)?;
        let lignes = lignes_de(dossier, u, &compte)?;
        let groupes: Vec<Vec<IdLigne>> = lignes
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                let b = lignes[i + 1..]
                    .iter()
                    .find(|b| b.reference == a.reference && b.date_valeur <= limite)?;
                Some(vec![a.id, b.id])
            })
            .collect();
        if !groupes.is_empty() {
            dossier.lettrer_groupes(u, &compte, &groupes)?;
        }
    }
    Ok(())
}

/// Importe un relevé arrêté au 30 novembre, avec des frais absents des livres,
/// et pointe jusqu'en septembre.
fn pointer(dossier: &mut Dossier, u: &Utilisateur) -> Fait<()> {
    let compte = NumeroCompte::nouveau(BANQUE)?;
    let (arrete, limite) = (jour(11, 30)?, jour(9, 30)?);
    let mut livres = lignes_de(dossier, u, &compte)?;
    livres.sort_by_key(|l| (l.date_valeur, l.id.rang));
    livres.retain(|l| l.date_valeur <= arrete);
    let mut lignes: Vec<LigneReleve> = livres
        .iter()
        .map(|l| LigneReleve {
            date: l.date_valeur,
            libelle: l.libelle.clone(),
            reference: l.reference.clone(),
            montant: l.solde,
        })
        .collect();
    // En fin de relevé : les rangs des lignes pointées ne bougent pas.
    lignes.push(LigneReleve {
        date: arrete,
        libelle: "Frais de tenue de compte".into(),
        reference: "FRAIS-11".into(),
        montant: Montant::new(-5_000),
    });
    let releve = Releve {
        ouverture: Montant::ZERO,
        cloture: Montant::somme(lignes.iter().map(|l| l.montant))?,
        lignes,
    };
    let mut contenu = String::from("Date;Libellé;Référence;Montant\n");
    for l in &releve.lignes {
        contenu += &format!(
            "{};{};{};{}\n",
            l.date.format("%d/%m/%Y"),
            l.libelle,
            l.reference,
            l.montant.unites()
        );
    }
    let id = dossier.importer_releve(
        u,
        &compte,
        "releve-voltania.csv",
        contenu.as_bytes(),
        &releve,
    )?;
    for (ordre, l) in (1_u32..).zip(&livres) {
        if l.date_valeur <= limite {
            dossier.pointer(
                u,
                &compte,
                &[
                    IdElement::Livres(l.id),
                    IdElement::Banque { releve: id, ordre },
                ],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod essais {
    use compta_etats::{Exercices, Tables, soldes_de};
    use compta_stockage::Filtre;

    use super::*;

    fn temporaire() -> PathBuf {
        std::env::temp_dir().join(format!("voltania essai é {}", std::process::id()))
    }

    #[test]
    fn l_annee_tombe_juste_et_un_dossier_existant_n_est_pas_ecrase() {
        let racine = temporaire();
        let _ = std::fs::remove_dir_all(&racine);
        let ecritures = annee().unwrap().len();
        assert!((55..=75).contains(&ecritures), "{ecritures}");
        assert_eq!(creer_dans(&racine).unwrap(), racine);
        assert!(creer_dans(&racine).is_err());

        let depot = Depot::new(&racine);
        let resume = depot.dossiers().unwrap();
        assert_eq!(resume.len(), 1);
        let mut dossier = depot.ouvrir(&resume[0].identifiant).unwrap();
        let u = dossier.connecter(IDENTIFIANT, MOT_DE_PASSE).unwrap();
        let filtre = Filtre {
            exercice: Some(CodeExercice::nouveau("2025").unwrap()),
            ..Filtre::default()
        };
        let soldes = soldes_de(&dossier.balance(&u, &filtre).unwrap()).unwrap();
        assert_eq!(
            Montant::somme(soldes.values().copied()).unwrap(),
            Montant::ZERO
        );

        let avant = Filtre {
            exercice: Some(CodeExercice::nouveau("2024").unwrap()),
            ..Filtre::default()
        };
        let avant = soldes_de(&dossier.balance(&u, &avant).unwrap()).unwrap();
        let tables = Tables::avec_choix().unwrap();
        let bilan = tables.bilan(&soldes, Some(&avant)).unwrap();
        assert!(bilan.anomalies.is_empty(), "{:?}", bilan.anomalies);
        let total = |p: &compta_etats::Etat, r: &str| p.poste(r).unwrap().montant;
        assert_eq!(total(&bilan.actif, "BZ"), total(&bilan.passif, "DZ"));
        let resultat = tables.compte_de_resultat(&soldes, None).unwrap();
        assert!(resultat.anomalies.is_empty(), "{:?}", resultat.anomalies);
        assert_eq!(total(&resultat, "XI"), total(&bilan.passif, "CJ"));
        let saisies = dossier
            .parametre("etats.flux.2025")
            .unwrap()
            .unwrap()
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), Montant::new(v.as_i64().unwrap())))
            .collect();
        let flux = tables
            .flux(
                Exercices {
                    soldes: &soldes,
                    precedents: Some(&avant),
                    saisies: &saisies,
                },
                None,
            )
            .unwrap();
        assert!(flux.anomalies.is_empty(), "{:?}", flux.anomalies);
        assert_eq!(flux.ecart, Some(Montant::ZERO));
        let banque = NumeroCompte::nouveau(BANQUE).unwrap();
        // Pointé jusqu'en septembre : rien en suspens à cette date.
        let septembre = jour(9, 30).unwrap();
        let etat = dossier.etat_rapprochement(&u, &banque, septembre).unwrap();
        assert!(etat.anomalie.is_none(), "{:?}", etat.anomalie);
        assert_eq!(etat.ecart, Montant::ZERO);
        assert!(etat.banque_en_suspens.is_empty());
        assert!(etat.livres_en_suspens.is_empty());
        assert_eq!(etat.solde_banque, etat.solde_livres);
        // Au 30 novembre : octobre et novembre à pointer, et les frais, seuls
        // absents des livres.
        let etat = dossier
            .etat_rapprochement(&u, &banque, jour(11, 30).unwrap())
            .unwrap();
        assert!(etat.anomalie.is_none(), "{:?}", etat.anomalie);
        assert_eq!(etat.ecart, Montant::ZERO);
        let (banque_libre, livres_libres) = (&etat.banque_en_suspens, &etat.livres_en_suspens);
        assert!(!livres_libres.is_empty());
        assert_eq!(banque_libre.len(), livres_libres.len() + 1);
        assert!(
            banque_libre
                .iter()
                .chain(livres_libres)
                .all(|e| e.date > septembre)
        );
        let frais: Vec<_> = banque_libre
            .iter()
            .filter(|e| e.reference == "FRAIS-11")
            .map(|e| e.montant)
            .collect();
        assert_eq!(frais, [Montant::new(-5_000)]);
        assert_eq!(
            etat.solde_banque.unites() - etat.solde_livres.unites(),
            -5_000
        );
        let agee = dossier
            .balance_agee(&u, "41", jour(12, 31).unwrap(), &[30, 60, 90])
            .unwrap();
        assert!(!agee.is_empty());
        let delta = NumeroCompte::nouveau("41113").unwrap();
        // La facture de mars reste sans règlement ni lettrage.
        assert!(
            dossier
                .lignes_a_lettrer(&u, &delta)
                .unwrap()
                .iter()
                .any(|l| l.ligne.reference == "FA-03" && l.lettrage.is_none())
        );
        let alpha = NumeroCompte::nouveau("41111").unwrap();
        assert!(
            !dossier
                .proposer_lettrages(&u, &alpha)
                .unwrap()
                .groupes
                .is_empty()
        );
        drop(dossier);
        std::fs::remove_dir_all(&racine).unwrap();
    }

    /// La garde seule : rien n'est écrit sous les bases interdites, qui sont
    /// ici de faux dossiers temporaires.
    #[test]
    fn les_donnees_interdites_sont_refusees_sous_tous_leurs_noms() {
        let essai = std::env::temp_dir().join(format!("voltania garde é {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&essai);
        let base = essai.join("Donnees Interdites");
        std::fs::create_dir_all(&base).unwrap();
        let interdits = [base.clone()];
        let refuse = |cible: &Path, motif: &str| match racine_neuve(cible, &interdits) {
            Ok(p) => panic!("accepté : {}", p.display()),
            Err(e) => assert!(e.to_string().contains(motif), "{e}"),
        };
        let donnees = "données des applications";

        assert!(racine_neuve(&essai.join("ailleurs"), &interdits).is_ok());
        refuse(&base, donnees);
        refuse(&base.join("demo"), donnees);
        refuse(&essai.join("ailleurs/../Donnees Interdites/demo"), donnees);
        #[cfg(windows)]
        {
            let majuscules = base.to_string_lossy().to_uppercase();
            refuse(&Path::new(&majuscules).join("demo"), donnees);
            refuse(&base.canonicalize().unwrap().join("demo"), donnees);
            let jonction = essai.join("jonction");
            let fait = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([&jonction, &base])
                .output()
                .unwrap();
            assert!(fait.status.success(), "{fait:?}");
            refuse(&jonction.join("demo"), donnees);
            // La jonction se retire avant le reste, sans toucher à sa cible.
            std::fs::remove_dir(&jonction).unwrap();
            refuse(Path::new(r"\\localhost\C$\demo"), "lecteur local");
            refuse(Path::new(r"\\?\UNC\localhost\C$\demo"), "lecteur local");
        }
        let poste = interdits_du_poste();
        if let Some(appdata) = std::env::var_os("APPDATA") {
            assert!(poste.contains(&PathBuf::from(appdata)));
        }
        std::fs::remove_dir_all(&essai).unwrap();
    }
}
