//! Clôture d'exercice, à-nouveaux et contre-passation.

use compta_domaine::rapprochement::{IdElement, LigneReleve, Releve};

use super::*;

fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

/// Date du jour injectée : après la fin de tous les exercices d'essai.
fn aujourd_hui() -> NaiveDate {
    le(2031, 1, 15)
}

fn code(a: i32) -> CodeExercice {
    CodeExercice::nouveau(&a.to_string()).unwrap()
}

fn avec_exercices(jusqu_a: i32) -> Essai {
    let mut e = Essai::neuf();
    for a in 2028..=jusqu_a {
        e.dossier
            .creer_exercice(&e.admin, &code(a), le(a, 1, 1), le(a, 12, 31))
            .unwrap();
    }
    e
}

fn compte_de(e: &Essai, prefixe: &str) -> NumeroCompte {
    detail(&e.dossier, &e.admin, prefixe)
}

fn passer(
    e: &mut Essai,
    date: NaiveDate,
    debit: &NumeroCompte,
    credit: &NumeroCompte,
    montant: i64,
) -> EcritureValidee {
    let mut s = e.saisie("Pièce n° 1 « été »", montant);
    s.date_valeur = Some(date);
    s.lignes = vec![
        Ligne::new(debit.clone(), Sens::Debit, Montant::new(montant)),
        Ligne::new(credit.clone(), Sens::Credit, Montant::new(montant)),
    ];
    e.dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .unwrap()
        .remove(0)
}

fn clore_les_mois(e: &mut Essai) {
    for _ in 0..11 {
        e.dossier.clore_periode(&e.admin, aujourd_hui()).unwrap();
    }
}

fn cloturer(e: &mut Essai, a: i32) -> Result<crate::Cloture, Erreur> {
    e.dossier
        .cloturer_exercice(&e.admin, &code(a), aujourd_hui(), &Suivi::default())
}

fn bloquants(e: &Essai, a: i32) -> String {
    e.dossier
        .controles_cloture_exercice(&e.admin, &code(a), aujourd_hui())
        .unwrap()
        .into_iter()
        .filter(|c| c.bloquant)
        .map(|c| c.message)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Soldes non nuls d'un exercice, débit moins crédit.
fn soldes(e: &Essai, a: i32, journal_seul: Option<&str>) -> Vec<(String, i64)> {
    let filtre = Filtre {
        exercice: Some(code(a)),
        journal: journal_seul.map(journal),
        ..Filtre::default()
    };
    e.dossier
        .balance(&e.admin, &filtre)
        .unwrap()
        .0
        .iter()
        .map(|(n, c)| (n.as_str().to_owned(), c.solde().unwrap().unites()))
        .filter(|(_, s)| *s != 0)
        .collect()
}

/// Bilan de clôture : classes 1 à 5, et le résultat au compte 131 ou 139.
fn bilan_de_cloture(e: &Essai, a: i32) -> Vec<(String, i64)> {
    let tous = soldes(e, a, None);
    let gestion: i64 = tous
        .iter()
        .filter(|(n, _)| matches!(n.as_bytes()[0], b'6'..=b'8'))
        .map(|(_, s)| s)
        .sum();
    let mut bilan: std::collections::BTreeMap<String, i64> =
        tous.into_iter().filter(|(n, _)| n.as_str() < "6").collect();
    if gestion != 0 {
        let compte = if gestion < 0 { "131" } else { "139" };
        *bilan.entry(compte.into()).or_default() += gestion;
    }
    bilan.into_iter().filter(|(_, s)| *s != 0).collect()
}

#[test]
fn trois_exercices_enchaines() {
    let mut e = avec_exercices(2030);
    let banque = e.banque.clone();
    let (client, vente) = (e.client.clone(), e.vente.clone());
    let capital = compte_de(&e, "101");
    let achat = compte_de(&e, "601");
    let (crediteur, debiteur) = (compte_de(&e, "121"), compte_de(&e, "129"));
    let (benefice, perte) = (compte_de(&e, "131"), compte_de(&e, "139"));

    passer(&mut e, le(2027, 1, 4), &banque, &capital, 10_000);
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    passer(&mut e, le(2027, 4, 5), &achat, &banque, 100);
    for (a, resultat) in [(2027, 700), (2028, -250), (2029, 40)] {
        match a {
            // Affectations saisies par l'utilisateur.
            2028 => {
                passer(&mut e, le(a, 6, 1), &benefice, &crediteur, 700);
                passer(&mut e, le(a, 6, 2), &client, &vente, 50);
                passer(&mut e, le(a, 6, 3), &achat, &banque, 300);
            }
            2029 => {
                passer(&mut e, le(a, 6, 1), &debiteur, &perte, 250);
                passer(&mut e, le(a, 6, 2), &client, &vente, 40);
            }
            _ => {}
        }
        clore_les_mois(&mut e);
        let attendu = bilan_de_cloture(&e, a);
        let cloture = cloturer(&mut e, a).unwrap();
        assert_eq!(cloture.resultat.unites(), resultat, "{a}");
        assert_eq!(cloture.periode.unwrap().fin, le(a, 12, 31));
        let report = cloture.a_nouveaux.unwrap();
        assert_eq!(report.numero(), 1);
        assert_eq!(report.donnees().exercice, code(a + 1));
        assert_eq!(report.donnees().date_valeur, le(a + 1, 1, 1));
        assert_eq!(soldes(&e, a + 1, Some("AN")), attendu, "{a}");
        if a == 2027 {
            // En dur : le bilan attendu ne dépend d'aucune règle recalculée.
            let en_dur = [
                (&capital, -10_000),
                (&benefice, -700),
                (&client, 800),
                (&banque, 9_900),
            ]
            .map(|(n, s)| (n.as_str().to_owned(), s));
            assert_eq!(attendu, en_dur);
        }
        // L'exercice clos n'a rien reçu : son résultat se lit encore.
        assert_eq!(bilan_de_cloture(&e, a), attendu);
        e.verifier();
        let refus = cloturer(&mut e, a).unwrap_err().to_string();
        assert!(refus.contains("déjà clos"), "{refus}");
    }
    let ouverture = soldes(&e, 2030, None);
    assert!(
        ouverture.iter().all(|(n, _)| n.as_str() < "6"),
        "{ouverture:?}"
    );
    let refus = e
        .brute()
        .execute_batch("UPDATE periode SET close_le = NULL, close_par = NULL");
    assert!(refus.is_err());
    // La balance âgée n'ajoute pas les reports aux factures.
    let agee = e
        .dossier
        .balance_agee(&e.admin, "41", le(2030, 1, 31), &[30])
        .unwrap();
    assert_eq!(agee[0].total.unites(), 890);
}

#[test]
fn controles_listes_et_refus() {
    let mut e = Essai::neuf();
    let banque = e.banque.clone();
    let capital = compte_de(&e, "101");
    passer(&mut e, le(2027, 1, 4), &banque, &capital, 500);
    let mut brouillard = e.saisie("B-1", 10);
    brouillard.date_valeur = Some(le(2027, 12, 3));
    let id = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &brouillard)
        .unwrap();
    let motifs = bloquants(&e, 2027);
    for attendu in ["mois qui précèdent", "brouillards", "exercice suivant"] {
        assert!(motifs.contains(attendu), "{attendu} : {motifs}");
    }
    let refus = cloturer(&mut e, 2027).unwrap_err().to_string();
    assert!(refus.starts_with("Clôture refusée."), "{refus}");
    let natures: Vec<_> = e
        .dossier
        .controles_cloture_exercice(&e.admin, &code(2027), aujourd_hui())
        .unwrap()
        .into_iter()
        .map(|c| c.nature)
        .collect();
    for attendue in [
        crate::Nature::MoisOuverts,
        crate::Nature::Brouillards,
        crate::Nature::ExerciceSuivant,
    ] {
        assert!(natures.contains(&attendue), "{attendue:?} : {natures:?}");
    }
    let mensuels = e
        .dossier
        .controles_cloture_mensuelle(&e.admin, le(2027, 1, 20))
        .unwrap();
    assert!(mensuels[0].message.contains("pas terminée"), "{mensuels:?}");
    assert_eq!(mensuels[0].nature, crate::Nature::PeriodeNonTerminee);

    e.dossier.supprimer_brouillon(&e.admin, id).unwrap();
    e.dossier
        .creer_exercice(&e.admin, &code(2028), le(2028, 1, 1), le(2028, 12, 31))
        .unwrap();
    clore_les_mois(&mut e);
    e.dossier.fermer_compte(&e.admin, &capital, true).unwrap();
    assert!(bloquants(&e, 2027).contains("fermé"));
    assert!(cloturer(&mut e, 2027).is_err());
    assert_eq!(e.verifier(), 1);
    e.dossier.fermer_compte(&e.admin, &capital, false).unwrap();
    assert_eq!(bloquants(&e, 2027), "");
    let arret = AtomicBool::new(true);
    let suivi = Suivi {
        arret: Some(&arret),
        avancement: None,
    };
    let annule = e
        .dossier
        .cloturer_exercice(&e.admin, &code(2027), aujourd_hui(), &suivi);
    assert!(matches!(annule, Err(Erreur::Annule)));
    assert_eq!(e.verifier(), 1);
    cloturer(&mut e, 2027).unwrap();
}

#[test]
fn resultat_non_affecte_et_report_deja_saisi() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    clore_les_mois(&mut e);
    assert!(bloquants(&e, 2028).contains("affectation"));
    assert!(cloturer(&mut e, 2028).is_err());
    let (benefice, crediteur) = (compte_de(&e, "131"), compte_de(&e, "121"));
    // Saisie après la clôture des mois : elle tombe dans le dernier mois.
    passer(&mut e, le(2028, 12, 2), &benefice, &crediteur, 800);
    let mut manuel = e.saisie("AN-2029", 1);
    manuel.journal = "AN".into();
    manuel.date_valeur = Some(le(2029, 1, 1));
    e.dossier
        .valider(&e.admin, &[manuel], &Suivi::default())
        .unwrap();
    assert!(bloquants(&e, 2028).contains("doublerait"));
    assert!(cloturer(&mut e, 2028).is_err());
}

/// La clôture sans report se rattrape, et bloque l'exercice suivant d'ici là.
#[test]
fn report_rattrape() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    e.dossier.clore_exercice(&e.admin, aujourd_hui()).unwrap();
    clore_les_mois(&mut e);
    assert!(bloquants(&e, 2028).contains("article 34"));
    let rattrape = e
        .dossier
        .reporter_a_nouveaux(&e.admin, &code(2027), &Suivi::default())
        .unwrap();
    assert!(rattrape.periode.is_none() && rattrape.a_nouveaux.is_some());
    assert_eq!(soldes(&e, 2028, Some("AN")), bilan_de_cloture(&e, 2027));
    let encore = e
        .dossier
        .reporter_a_nouveaux(&e.admin, &code(2027), &Suivi::default());
    assert!(encore.is_err());
}

#[test]
fn extourne_apres_cloture_une_seule_fois() {
    let mut e = avec_exercices(2028);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    let regularisation = passer(&mut e, le(2027, 12, 31), &client, &vente, 300);
    let cible = regularisation.reference();
    let extourner = |e: &mut Essai| {
        e.dossier.extourner(
            &e.admin,
            &cible,
            "EXT-1",
            "Contre-passation à la réouverture",
            &Suivi::default(),
        )
    };
    assert!(extourner(&mut e).is_err());
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    let inverse = extourner(&mut e).unwrap();
    assert_eq!(inverse.donnees().date_valeur, le(2028, 1, 1));
    assert_eq!(inverse.lignes()[0].sens, Sens::Credit);
    assert_eq!(inverse.lignes()[0].montant.unites(), 300);
    assert!(extourner(&mut e).unwrap_err().to_string().contains("déjà"));
    // Extourne corrigée : son écriture exacte, en attente puis validée, tient
    // sa place. Supprimée, l'extourne se refait.
    let corriger = |e: &mut Essai, c: &RefEcriture| {
        let plan = e.dossier.plan_de_correction(&e.admin, c).unwrap().unwrap();
        e.dossier.corriger_et_reprendre(&e.admin, c, &plan).unwrap()
    };
    let reprise = corriger(&mut e, &inverse.reference());
    let refus = extourner(&mut e).unwrap_err().to_string();
    assert!(refus.contains("attend au brouillard"), "{refus}");
    let (_, exacte) = e
        .dossier
        .valider_brouillons(&e.admin, &[reprise.brouillon], &Suivi::default())
        .unwrap()
        .remove(0);
    let exacte = exacte.unwrap().reference();
    assert!(extourner(&mut e).unwrap_err().to_string().contains("déjà"));
    let reprise = corriger(&mut e, &exacte);
    e.dossier
        .supprimer_brouillon(&e.admin, reprise.brouillon)
        .unwrap();
    extourner(&mut e).unwrap();
    e.verifier();
}

/// Processus enfant : clôt puis s'arrête net à l'étape demandée.
#[test]
#[ignore = "lancé par une_cloture_coupee_ne_laisse_pas_de_demi_etat"]
fn enfant_cloture() {
    let (Ok(racine), Ok(identifiant)) = (
        std::env::var("COMPTA_RACINE"),
        std::env::var("COMPTA_DOSSIER"),
    ) else {
        return;
    };
    let mut dossier = Depot::new(racine).ouvrir(&identifiant).unwrap();
    let admin = dossier.connecter("aïcha", MDP).unwrap();
    ARMEE.store(true, Ordering::Relaxed);
    dossier
        .cloturer_exercice(&admin, &code(2027), aujourd_hui(), &Suivi::default())
        .unwrap();
}

#[test]
fn une_cloture_coupee_ne_laisse_pas_de_demi_etat() {
    let mut e = avec_exercices(2028);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    let Essai {
        dossier,
        depot,
        racine,
        ..
    } = e;
    let identifiant = dossier.identifiant().to_owned();
    dossier.fermer().unwrap();
    for (etape, faite) in [
        ("apres_entete", false),
        ("apres_a_nouveaux", false),
        ("avant_commit", false),
        ("apres_commit", true),
    ] {
        let sortie = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["essais::cloture::enfant_cloture", "--exact", "--ignored"])
            .env("COMPTA_COUPURE", etape)
            .env("COMPTA_RACINE", &racine.0)
            .env("COMPTA_DOSSIER", &identifiant)
            .output()
            .unwrap();
        let erreurs = String::from_utf8_lossy(&sortie.stderr);
        assert!(!sortie.status.success(), "{etape} : pas de coupure");
        assert!(!erreurs.contains("panicked"), "{etape} : {erreurs}");
        let mut d = depot.ouvrir(&identifiant).unwrap();
        let admin = d.connecter("aïcha", MDP).unwrap();
        let tete = d.verifier(&admin, &Suivi::default()).unwrap();
        assert_eq!(tete.rang, if faite { 2 } else { 1 }, "{etape}");
        let calendrier = d.calendrier(&admin).unwrap();
        let closes = calendrier.exercices()[0].periodes_closes();
        assert_eq!(closes, if faite { 12 } else { 11 }, "{etape}");
    }
}

#[test]
fn extourne_refusee_si_l_exercice_suivant_est_clos() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    let cible = passer(&mut e, le(2027, 12, 31), &client, &vente, 300).reference();
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    clore_les_mois(&mut e);
    let (benefice, crediteur) = (compte_de(&e, "131"), compte_de(&e, "121"));
    passer(&mut e, le(2028, 12, 2), &benefice, &crediteur, 300);
    cloturer(&mut e, 2028).unwrap();
    let rang = e.verifier();
    let refus = e
        .dossier
        .extourner(&e.admin, &cible, "EXT-1", "Extourne", &Suivi::default())
        .unwrap_err()
        .to_string();
    assert!(refus.contains("plus de période ouverte"), "{refus}");
    assert_eq!(e.verifier(), rang);
}

/// Un à-nouveau faux se corrige en négatif, puis le report se refait ; la
/// classe 9 saisie à la main ne gêne pas.
#[test]
fn a_nouveau_faux_corrige_et_classe_9_saisie() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    e.dossier.clore_exercice(&e.admin, aujourd_hui()).unwrap();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    let mut faux = e.saisie("AN-2028", 5);
    faux.journal = "AN".into();
    faux.date_valeur = Some(le(2028, 1, 1));
    let faux = e
        .dossier
        .valider(&e.admin, &[faux], &Suivi::default())
        .unwrap()
        .remove(0);
    let crediteur = compte_de(&e, "121");
    clore_les_mois(&mut e);
    assert!(bloquants(&e, 2028).contains("corrigez en négatif"));
    e.dossier
        .corriger(
            &e.admin,
            &faux.reference(),
            le(2028, 12, 1),
            "COR-1",
            "À-nouveau faux",
            "essai",
        )
        .unwrap();
    assert!(bloquants(&e, 2028).contains("reportez d'abord"));
    e.dossier
        .reporter_a_nouveaux(&e.admin, &code(2027), &Suivi::default())
        .unwrap();
    let benefice = compte_de(&e, "131");
    passer(&mut e, le(2028, 12, 2), &benefice, &crediteur, 800);
    let mut engagement = e.saisie("ENG-1", 40);
    engagement.journal = "AN".into();
    engagement.date_valeur = Some(le(2028, 12, 3));
    engagement.lignes[0].compte = compte_de(&e, "90");
    engagement.lignes[1].compte = compte_de(&e, "91");
    e.dossier
        .valider(&e.admin, &[engagement.clone()], &Suivi::default())
        .unwrap();
    engagement.date_valeur = Some(le(2029, 1, 1));
    e.dossier
        .valider(&e.admin, &[engagement], &Suivi::default())
        .unwrap();
    assert_eq!(bloquants(&e, 2028), "");
    cloturer(&mut e, 2028).unwrap();
}

#[test]
fn rapprochement_sans_les_a_nouveaux_automatiques() {
    let mut e = avec_exercices(2028);
    let (banque, client) = (e.banque.clone(), e.client.clone());
    let encaissement = passer(&mut e, le(2027, 3, 5), &banque, &client, 800);
    let releve = Releve {
        ouverture: Montant::ZERO,
        cloture: Montant::new(800),
        lignes: vec![LigneReleve {
            date: le(2027, 3, 6),
            libelle: "Virement Kaboré n°7".into(),
            reference: String::new(),
            montant: Montant::new(800),
        }],
    };
    let importe = e
        .dossier
        .importer_releve(&e.admin, &banque, "relevé.csv", b"mars", &releve)
        .unwrap();
    let ligne = e
        .dossier
        .lignes_a_lettrer(&e.admin, &banque)
        .unwrap()
        .iter()
        .find(|l| l.ligne.id.rang == encaissement.rang())
        .unwrap()
        .ligne
        .id;
    let cotes = [
        IdElement::Livres(ligne),
        IdElement::Banque {
            releve: importe,
            ordre: 1,
        },
    ];
    e.dossier.pointer(&e.admin, &banque, &cotes).unwrap();
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    let etat = e
        .dossier
        .etat_rapprochement(&e.admin, &banque, le(2028, 1, 31))
        .unwrap();
    assert_eq!(etat.solde_livres, Montant::new(800));
    assert!(etat.livres_en_suspens.is_empty());
    assert_eq!(etat.ecart, Montant::ZERO);
}

/// La chaîne est relue dans la transaction de clôture : une ligne falsifiée
/// après la dernière validation l'arrête.
#[test]
fn cloture_refusee_sur_chaine_falsifiee() {
    let mut e = avec_exercices(2028);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    e.brute()
        .execute_batch("DROP TRIGGER ligne_modification; UPDATE ligne SET montant = 900")
        .unwrap();
    assert!(matches!(cloturer(&mut e, 2027), Err(Erreur::Chaine(_))));
}

#[test]
fn brouillard_d_a_nouveau_en_attente_bloque() {
    let mut e = avec_exercices(2028);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    let mut brouillard = e.saisie("OUV-1", 800);
    brouillard.journal = "AN".into();
    brouillard.date_valeur = Some(le(2028, 1, 1));
    e.dossier
        .enregistrer_brouillon(&e.admin, None, &brouillard)
        .unwrap();
    assert!(bloquants(&e, 2027).contains("brouillards du journal AN"));
    assert!(cloturer(&mut e, 2027).is_err());
}

/// Un exercice antérieur dont le bilan diffère de l'ouverture saisie : clôture
/// refusée, puis acceptée une fois l'ouverture corrigée ; le report la remplace.
#[test]
fn ouverture_saisie_remplacee_par_le_report() {
    let mut e = Essai::neuf();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    let (client, vente) = (e.client.clone(), e.vente.clone());
    let mut saisie = e.saisie("OUV-1", 500);
    saisie.journal = "AN".into();
    saisie.date_valeur = Some(le(2027, 1, 1));
    let ouverture = e
        .dossier
        .valider(&e.admin, &[saisie], &Suivi::default())
        .unwrap()
        .remove(0);
    e.dossier
        .creer_exercice(&e.admin, &code(2026), le(2026, 1, 1), le(2026, 12, 31))
        .unwrap();
    passer(&mut e, le(2026, 3, 1), &client, &vente, 800);
    clore_les_mois(&mut e);
    let refus = cloturer(&mut e, 2026).unwrap_err().to_string();
    assert!(refus.contains("corrigez-la en négatif"), "{refus}");
    e.dossier
        .corriger(
            &e.admin,
            &ouverture.reference(),
            le(2027, 1, 2),
            "COR-1",
            "Ouverture remplacée",
            "saisie",
        )
        .unwrap();
    cloturer(&mut e, 2026).unwrap();
    let solde = |e: &Essai| {
        let b = e.dossier.balance(&e.admin, &Filtre::default()).unwrap();
        b.0[&e.client].solde().unwrap().unites()
    };
    // Ni le report ni l'ouverture annulée ne s'ajoutent à la facture.
    assert_eq!(solde(&e), 800);
    let tiers = e.dossier.lignes_a_lettrer(&e.admin, &client).unwrap();
    let total: i64 = tiers.iter().map(|l| l.ligne.solde.unites()).sum();
    assert_eq!(total, 800);
    assert_eq!(
        soldes(&e, 2027, Some("AN")),
        bilan_de_cloture(&e, 2026),
        "article 34"
    );
    e.verifier();
}

/// Une ouverture saisie après un exercice mouvementé se voit dans la balance
/// âgée et l'état de rapprochement, jusqu'à sa correction.
#[test]
fn ouverture_saisie_en_double_signalee() {
    let mut e = avec_exercices(2028);
    let banque = e.banque.clone();
    let client = e.client.clone();
    let vente = e.vente.clone();
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    passer(&mut e, le(2027, 3, 6), &banque, &client, 300);
    let releve = Releve {
        ouverture: Montant::ZERO,
        cloture: Montant::new(300),
        lignes: vec![LigneReleve {
            date: le(2027, 3, 6),
            libelle: "Virement".into(),
            reference: String::new(),
            montant: Montant::new(300),
        }],
    };
    e.dossier
        .importer_releve(&e.admin, &banque, "r.csv", b"mars", &releve)
        .unwrap();
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    let signalees = |e: &Essai| {
        let au = le(2028, 1, 31);
        let agee = e.dossier.balance_agee(&e.admin, "41", au, &[30]).unwrap();
        let etat = e
            .dossier
            .etat_rapprochement(&e.admin, &e.banque, au)
            .unwrap();
        (agee[0].anomalie.is_some(), etat.anomalie.is_some())
    };
    assert_eq!(signalees(&e), (false, false));
    let mut saisie = e.saisie("OUV-1", 100);
    saisie.journal = "AN".into();
    saisie.date_valeur = Some(le(2028, 1, 1));
    saisie.lignes[0].compte = banque.clone();
    saisie.lignes[1].compte = client.clone();
    let ouverture = e
        .dossier
        .valider(&e.admin, &[saisie], &Suivi::default())
        .unwrap()
        .remove(0);
    assert_eq!(signalees(&e), (true, true));
    e.dossier
        .corriger(
            &e.admin,
            &ouverture.reference(),
            le(2028, 1, 2),
            "COR-1",
            "Ouverture en double",
            "saisie",
        )
        .unwrap();
    assert_eq!(signalees(&e), (false, false));
}

/// Relecture des écrans des livres : ce que la balance et le compte lisent quand
/// un à-nouveau est enregistré après la période montrée.
#[test]
fn relecture_un_a_nouveau_enregistre_apres_coup_reste_visible_dans_le_compte() {
    let mut e = Essai::neuf();
    e.dossier.clore_periode(&e.admin, aujourd_hui()).unwrap();
    let (banque, capital) = (compte_de(&e, "521"), compte_de(&e, "101"));
    let mut s = e.saisie("AN-2027", 50_000);
    s.journal = "AN".into();
    s.date_valeur = Some(le(2027, 1, 1));
    s.lignes = vec![
        Ligne::new(banque, Sens::Debit, Montant::new(50_000)),
        Ligne::new(capital.clone(), Sens::Credit, Montant::new(50_000)),
    ];
    let ecriture = e
        .dossier
        .valider(&e.admin, &[s], &Suivi::default())
        .unwrap()
        .remove(0);
    println!("enregistrée le {}", ecriture.donnees().date_enregistrement);

    let au = le(2027, 1, 31);
    let an = [compta_domaine::CodeJournal::nouveau("AN").unwrap()];
    let balance = e
        .dossier
        .balance_generale(&e.admin, &code(2027), Some(au), &an)
        .unwrap();
    let ouvertures = balance.des_comptes(&[capital.as_str()]).totaux().unwrap();
    println!("balance au 31/01 : {:?}", ouvertures.ouverture);
    let filtre = crate::Filtre {
        exercice: Some(code(2027)),
        compte: capital.as_str().into(),
        au: Some(au),
        ..crate::Filtre::default()
    };
    let lignes = e.dossier.grand_livre(&e.admin, &filtre, 0, 100).unwrap();
    assert_eq!(ouvertures.ouverture.credit, Montant::new(50_000));
    assert!(lignes.total > 0, "solde à la balance, compte vide");
}

#[test]
fn seconde_report_annonce_possible_mais_refuse() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    e.dossier.clore_exercice(&e.admin, aujourd_hui()).unwrap();
    e.brute()
        .execute_batch("DROP TRIGGER ligne_modification; UPDATE ligne SET montant = 900")
        .unwrap();
    let annonces = e
        .dossier
        .controles_report_a_nouveaux(&e.admin, &code(2027))
        .unwrap();
    let refus = e
        .dossier
        .reporter_a_nouveaux(&e.admin, &code(2027), &Suivi::default())
        .unwrap_err();
    assert!(
        annonces.iter().any(|c| c.bloquant),
        "aucun bloquant annoncé {annonces:?}, refus réel : {refus}"
    );
}

#[test]
fn les_comptes_a_solder_sont_signales_sans_bloquer() {
    let mut e = Essai::neuf();
    let banque = e.banque.clone();
    let virement = compte_de(&e, "585");
    passer(&mut e, le(2027, 1, 4), &virement, &banque, 500);
    let controles = e
        .dossier
        .controles_cloture_exercice(&e.admin, &code(2027), aujourd_hui())
        .unwrap();
    let a_solder = controles
        .iter()
        .find(|c| c.nature == crate::Nature::ASolder)
        .unwrap();
    assert!(!a_solder.bloquant);
    assert!(a_solder.message.contains(virement.as_str()));
}

/// Le jour de la dernière opération inscrite à l'audit (horloge réelle).
fn jour_du_dernier_audit(e: &Essai) -> NaiveDate {
    e.dossier.audit(&e.admin, 0, 1).unwrap()[0].date[..10]
        .parse()
        .unwrap()
}

#[test]
fn l_ecart_d_horloge_se_confirme_au_dela_de_31_jours() {
    let e = avec_exercices(2028);
    let derniere = jour_du_dernier_audit(&e);
    let dans = |jours| derniere + chrono::Days::new(jours);
    assert_eq!(e.dossier.ecart_horloge(&e.admin, dans(31)).unwrap(), None);
    assert_eq!(
        e.dossier.ecart_horloge(&e.admin, dans(32)).unwrap(),
        Some(crate::EcartHorloge {
            date_du_poste: dans(32),
            derniere_operation: derniere,
            reprise: dans(32),
        })
    );
}

#[test]
fn une_cloture_avec_ecart_d_horloge_est_confirmee_et_inscrite() {
    let mut e = avec_exercices(2028);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    let ecart = e.dossier.ecart_horloge(&e.admin, aujourd_hui()).unwrap();
    assert!(ecart.is_some());
    let inscrites = |e: &Essai| {
        e.dossier
            .audit(&e.admin, 0, 1000)
            .unwrap()
            .into_iter()
            .filter(|a| a.entite == "horloge" && a.action == "confirmation_cloture")
            .collect::<Vec<_>>()
    };
    // Sans confirmation, rien n'est clos ni inscrit.
    let refus = e
        .dossier
        .clore_periode_confirmee(&e.admin, aujourd_hui(), None)
        .unwrap_err();
    assert!(refus.to_string().contains("Rien n'a été clos"), "{refus}");
    assert!(inscrites(&e).is_empty());
    e.dossier
        .clore_periode_confirmee(&e.admin, aujourd_hui(), ecart)
        .unwrap();
    let entree = inscrites(&e);
    assert_eq!(entree.len(), 1);
    let apres = entree[0].apres.as_ref().unwrap();
    assert_eq!(
        apres["derniere_operation"],
        ecart.unwrap().derniere_operation.to_string()
    );
    assert_eq!(apres["date_du_poste"], aujourd_hui().to_string());
    assert_eq!(apres["mois"], "2027-01-01");
    // La date injectée reste loin de l'horloge réelle de l'audit : chaque
    // clôture suivante se confirme aussi, et celle de l'exercice de même.
    for _ in 0..10 {
        let ecart = e.dossier.ecart_horloge(&e.admin, aujourd_hui()).unwrap();
        e.dossier
            .clore_periode_confirmee(&e.admin, aujourd_hui(), ecart)
            .unwrap();
    }
    let ecart = e.dossier.ecart_horloge(&e.admin, aujourd_hui()).unwrap();
    let avant = inscrites(&e).len();
    e.dossier
        .cloturer_exercice_confirme(
            &e.admin,
            &code(2027),
            aujourd_hui(),
            ecart,
            &Suivi::default(),
        )
        .unwrap();
    assert_eq!(inscrites(&e).len(), avant + 1);
    let derniere = inscrites(&e).remove(0);
    assert_eq!(derniere.apres.unwrap()["exercice"], "2027");
}

fn individuelle(e: &mut Essai) {
    e.dossier
        .regler_parametre(
            &e.admin,
            crate::ENTREPRISE_INDIVIDUELLE,
            &serde_json::json!(true),
        )
        .unwrap();
}

fn lignes_de(b: &Brouillard) -> Vec<(String, Sens, i64)> {
    b.lignes
        .iter()
        .map(|l| (l.compte.as_str().to_owned(), l.sens, l.montant.unites()))
        .collect()
}

fn proposee(e: &Essai, a: i32) -> Option<Brouillard> {
    e.dossier.affectation_proposee(&e.admin, &code(a)).unwrap()
}

/// Décision 7 : proposée au 103, jamais écrite sans validation.
#[test]
fn affectation_proposee_au_103_puis_validee() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    // Sans le réglage, rien n'est proposé.
    assert!(proposee(&e, 2028).is_none());
    individuelle(&mut e);

    let avant = soldes(&e, 2028, None);
    let b = proposee(&e, 2028).unwrap();
    assert_eq!(b.journal, "OD");
    assert_eq!(b.date_valeur, Some(le(2028, 1, 1)));
    assert_eq!(
        lignes_de(&b),
        [
            ("131".into(), Sens::Debit, 800),
            ("103".into(), Sens::Credit, 800)
        ]
    );
    // La proposition seule n'écrit rien.
    assert_eq!(soldes(&e, 2028, None), avant);

    // Au brouillard, elle ne se propose pas une seconde fois.
    let id = e.dossier.enregistrer_brouillon(&e.admin, None, &b).unwrap();
    assert!(proposee(&e, 2028).is_none());
    e.dossier
        .valider_brouillons(&e.admin, &[id], &Suivi::default())
        .unwrap();
    assert!(proposee(&e, 2028).is_none());
    assert!(!soldes(&e, 2028, None).iter().any(|(n, _)| n == "131"));
    clore_les_mois(&mut e);
    assert!(!bloquants(&e, 2028).contains("affectation"));
    cloturer(&mut e, 2028).unwrap();
}

/// Une perte va au débit du 103 ; une affectation partielle laisse le reste.
#[test]
fn affectation_proposee_d_une_perte_et_d_un_reste() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    let charge = compte_de(&e, "601");
    passer(&mut e, le(2027, 3, 5), &charge, &client, 500);
    passer(&mut e, le(2027, 3, 6), &client, &vente, 200);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    individuelle(&mut e);
    let perte = compte_de(&e, "139");
    let report = compte_de(&e, "129");
    passer(&mut e, le(2028, 2, 1), &report, &perte, 100);
    assert_eq!(
        lignes_de(&proposee(&e, 2028).unwrap()),
        [
            ("139".into(), Sens::Credit, 200),
            ("103".into(), Sens::Debit, 200)
        ]
    );
}

/// Le résultat de 2028 viré du 138 au 131 n'est pas un résultat antérieur, et
/// une affectation saisie à la main au brouillard empêche la proposition.
#[test]
fn affectation_sans_le_resultat_de_l_exercice_ni_double_brouillard() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    individuelle(&mut e);
    let solde = compte_de(&e, "138");
    let benefice = compte_de(&e, "131");
    passer(&mut e, le(2028, 12, 31), &vente, &solde, 500);
    passer(&mut e, le(2028, 12, 31), &solde, &benefice, 500);
    let mut b = proposee(&e, 2028).unwrap();
    assert_eq!(
        lignes_de(&b),
        [
            ("131".into(), Sens::Debit, 800),
            ("103".into(), Sens::Credit, 800)
        ]
    );
    b.origine = "saisie".into();
    e.dossier.enregistrer_brouillon(&e.admin, None, &b).unwrap();
    assert!(proposee(&e, 2028).is_none());
}

/// Le résultat viré au 1301 laisse le 131 à zéro : la proposition débite le
/// 1301, affecté en partie ou non.
#[test]
fn affectation_depuis_le_compte_qui_porte_le_solde() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    individuelle(&mut e);
    let benefice = compte_de(&e, "131");
    let instance = compte_de(&e, "1301");
    passer(&mut e, le(2028, 1, 15), &benefice, &instance, 800);
    let du_1301 = |m| {
        vec![
            (instance.as_str().to_owned(), Sens::Debit, m),
            ("103".into(), Sens::Credit, m),
        ]
    };
    assert_eq!(lignes_de(&proposee(&e, 2028).unwrap()), du_1301(800));
    let report = compte_de(&e, "121");
    passer(&mut e, le(2028, 2, 1), &instance, &report, 300);
    assert_eq!(lignes_de(&proposee(&e, 2028).unwrap()), du_1301(500));
}

#[test]
fn virement_13_au_brouillard_suspend_la_proposition() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    individuelle(&mut e);
    let mut b = proposee(&e, 2028).unwrap();
    b.origine = "saisie".into();
    b.lignes[1].compte = compte_de(&e, "1301");
    e.dossier.enregistrer_brouillon(&e.admin, None, &b).unwrap();
    assert!(proposee(&e, 2028).is_none());
}

/// Relecture : l'horloge avancée doit rester signalée après la connexion, sans
/// laquelle on n'atteint pas l'écran de clôture.
#[test]
fn relecture_la_connexion_ne_masque_pas_l_ecart_d_horloge() {
    let mut e = avec_exercices(2028);
    // La dernière opération date de 60 jours avant la date du poste.
    let aujourd = chrono::Local::now().date_naive();
    let ancienne = format!("{}T10:00:00", aujourd - chrono::Days::new(60));
    e.dossier
        .conn
        .execute(
            "INSERT INTO audit (date, utilisateur, entite, entite_id, action)
             VALUES (?1, 'aïcha', 'ecriture', '1', 'validation')",
            [ancienne],
        )
        .unwrap();
    assert!(
        e.dossier
            .ecart_horloge(&e.admin, aujourd)
            .unwrap()
            .is_some()
    );
    let admin = e.dossier.connecter("aïcha", MDP).unwrap();
    assert!(
        e.dossier.ecart_horloge(&admin, aujourd).unwrap().is_some(),
        "après la seule connexion, l'écart n'est plus signalé"
    );
}

/// « Corriger » est refusé sur un exercice clos et sur les à-nouveaux reportés
/// par la clôture (article 20 : ajustement du report à nouveau).
#[test]
fn corriger_refuse_exercice_clos_et_a_nouveaux_reportes() {
    let mut e = avec_exercices(2028);
    e.dossier
        .enregistrer_journal(&e.admin, &journal("AN"), "À-nouveaux")
        .unwrap();
    let (client, vente) = (e.client.clone(), e.vente.clone());
    let vente_2027 = passer(&mut e, le(2027, 3, 1), &client, &vente, 800).reference();
    clore_les_mois(&mut e);
    let report = cloturer(&mut e, 2027)
        .unwrap()
        .a_nouveaux
        .unwrap()
        .reference();
    for (cible, attendu) in [
        (vente_2027, "exercice en cours"),
        (report, "report à nouveau"),
    ] {
        let plan = e.dossier.plan_de_correction(&e.admin, &cible).unwrap();
        let plan = plan.unwrap();
        let raison = plan.refus.clone().unwrap();
        assert!(raison.contains(attendu), "{raison}");
        let avant = e.verifier();
        assert!(
            e.dossier
                .corriger_et_reprendre(&e.admin, &cible, &plan)
                .is_err()
        );
        assert_eq!(e.verifier(), avant);
    }
    assert_eq!(e.dossier.brouillons(&e.admin, 0, 10).unwrap().total, 0);
}

/// Relecture SMT 1 : un brouillard d'affectation daté du 31/12 de
/// l'exercice clos n'est pas vu, la proposition double l'affectation.
#[test]
fn relecture_affectation_datee_dans_l_exercice_clos_pas_doublee() {
    let mut e = avec_exercices(2029);
    let (client, vente) = (e.client.clone(), e.vente.clone());
    passer(&mut e, le(2027, 3, 5), &client, &vente, 800);
    clore_les_mois(&mut e);
    cloturer(&mut e, 2027).unwrap();
    individuelle(&mut e);
    let mut main = proposee(&e, 2028).unwrap();
    main.date_valeur = Some(le(2027, 12, 31));
    let id = e
        .dossier
        .enregistrer_brouillon(&e.admin, None, &main)
        .unwrap();
    let seconde = proposee(&e, 2028);
    if let Some(b) = &seconde {
        let autre = e.dossier.enregistrer_brouillon(&e.admin, None, b).unwrap();
        e.dossier
            .valider_brouillons(&e.admin, &[id, autre], &Suivi::default())
            .unwrap();
        println!(
            "soldes 2028 après validation : {:?}",
            soldes(&e, 2028, None)
        );
    }
    assert!(seconde.is_none(), "affectation proposée une seconde fois");
}

/// Une ligne du journal d'audit datée de `ecart` jours autour du jour réel.
fn inscrire_au_jour(e: &Essai, ecart: i64) {
    let date = chrono::Local::now().date_naive() + chrono::TimeDelta::days(ecart);
    e.dossier
        .conn
        .execute(
            "INSERT INTO audit (date, utilisateur, entite, entite_id, action)
             VALUES (?1, 'aïcha', 'ecriture', '1', 'validation')",
            [format!("{date}T10:00:00")],
        )
        .unwrap();
}

/// L'écart signalé au jour réel : (avant, après), en jours autour de ce jour.
fn saut(e: &Essai) -> Option<(i64, i64)> {
    let jour = chrono::Local::now().date_naive();
    e.dossier.ecart_horloge(&e.admin, jour).unwrap().map(|x| {
        assert_eq!(x.date_du_poste, jour);
        (
            (x.derniere_operation - jour).num_days(),
            (x.reprise - jour).num_days(),
        )
    })
}

#[test]
fn une_saisie_a_l_horloge_avancee_ne_masque_pas_l_ecart() {
    let e = avec_exercices(2028);
    // Dernière opération à la bonne date, puis horloge avancée de 60 jours et
    // saisie : la date du poste est celle de la saisie.
    inscrire_au_jour(&e, -60);
    inscrire_au_jour(&e, 0);
    inscrire_au_jour(&e, 0);
    assert_eq!(saut(&e), Some((-60, 0)));
}

#[test]
fn un_dossier_longtemps_inactif_demande_confirmation() {
    let e = avec_exercices(2028);
    inscrire_au_jour(&e, -200);
    assert_eq!(saut(&e), Some((-200, 0)));
}

#[test]
fn une_horloge_revenue_en_arriere_ne_signale_que_ce_qu_elle_enjambe() {
    let e = avec_exercices(2028);
    // Saisie avancée puis horloge corrigée : rien n'est enjambé.
    inscrire_au_jour(&e, 60);
    assert_eq!(saut(&e), None);
    // Un vrai trou derrière la date avancée reste signalé.
    inscrire_au_jour(&e, -60);
    inscrire_au_jour(&e, 60);
    assert_eq!(saut(&e), Some((-60, 0)));
}

#[test]
fn un_ecart_confirme_a_une_cloture_n_est_plus_demande() {
    let mut e = avec_exercices(2028);
    inscrire_au_jour(&e, -60);
    inscrire_au_jour(&e, 0);
    assert!(saut(&e).is_some());
    // La clôture prend une date injectée (les mois de 2027 ne sont pas finis au
    // jour réel) ; la confirmation, elle, s'inscrit au jour réel.
    let jour = chrono::Local::now().date_naive();
    let ecart = e.dossier.ecart_horloge(&e.admin, aujourd_hui()).unwrap();
    e.dossier
        .clore_periode_confirmee(&e.admin, aujourd_hui(), ecart)
        .unwrap();
    assert_eq!(saut(&e), None);
    // Un nouvel écart après la confirmation est demandé à son tour.
    let plus_tard = jour + chrono::Days::new(40);
    let suivant = e.dossier.ecart_horloge(&e.admin, plus_tard).unwrap();
    assert_eq!(suivant.map(|x| x.derniere_operation), Some(jour));
}

/// Relecture : de deux écarts, c'est le plus ancien qui se montre, et la seule
/// confirmation les inscrit tous.
#[test]
fn rc_de_deux_ecarts_le_plus_ancien_se_montre_et_tous_s_inscrivent() {
    let mut e = avec_exercices(2028);
    let dans_j = |n| chrono::Local::now().date_naive() + chrono::TimeDelta::days(n);
    // Trou 0 -> 100, puis trou 100 -> 200.
    inscrire_au_jour(&e, 100);
    let ecart = e.dossier.ecart_horloge(&e.admin, dans_j(200)).unwrap();
    let x = ecart.unwrap();
    assert_eq!((x.derniere_operation, x.reprise), (dans_j(0), dans_j(100)));
    e.dossier
        .clore_periode_confirmee(&e.admin, dans_j(200), ecart)
        .unwrap();
    let entree = e
        .dossier
        .audit(&e.admin, 0, 1000)
        .unwrap()
        .into_iter()
        .find(|a| a.entite == "horloge")
        .unwrap();
    let apres = entree.apres.unwrap();
    assert_eq!(apres["mois"], "2027-01-01");
    assert_eq!(
        apres["ecarts"],
        serde_json::json!([
            { "avant": dans_j(0).to_string(), "apres": dans_j(100).to_string() },
            { "avant": dans_j(100).to_string(), "apres": dans_j(200).to_string() },
        ])
    );
    // La confirmation, inscrite au jour réel, les couvre tous les deux.
    assert_eq!(saut(&e), None);
}
