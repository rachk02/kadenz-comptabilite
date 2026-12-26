//! Journal d'audit : réservé à l'administrateur, filtres et lecture par pages.

use std::time::{Duration, Instant};

use serde_json::json;

use super::*;
use crate::{FiltreAudit, LigneAudit, PageAudit};

fn compte_de(e: &mut Essai, identifiant: &str, role: Role) -> Utilisateur {
    let nouveau = NouvelUtilisateur {
        nom_complet: "Zoé Sœur".into(),
        identifiant: identifiant.into(),
        mot_de_passe: MDP.into(),
        role,
    };
    e.dossier.creer_utilisateur(&e.admin, &nouveau).unwrap();
    e.dossier.connecter(identifiant, MDP).unwrap()
}

/// `n` lignes fictives, une date chacune, écrites sous `utilisateur`.
fn semer(e: &Essai, n: u32, date: &str, utilisateur: &str, entite: &str, action: &str) {
    e.brute()
        .execute(
            "WITH RECURSIVE s(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM s WHERE i < ?1)
             INSERT INTO audit (date, utilisateur, entite, entite_id, action)
             SELECT ?2, ?3, ?4, i, ?5 FROM s",
            rusqlite::params![n, date, utilisateur, entite, action],
        )
        .unwrap();
}

fn lire(e: &Essai, filtre: &FiltreAudit, avant: Option<i64>, limite: usize) -> PageAudit {
    e.dossier
        .journal_audit(&e.admin, filtre, avant, limite)
        .unwrap()
}

fn toutes(e: &Essai, filtre: &FiltreAudit) -> Vec<LigneAudit> {
    lire(e, filtre, None, 10_000).lignes
}

fn refuse<T: std::fmt::Debug>(r: Result<T, Erreur>) {
    assert!(
        matches!(r, Err(Erreur::Interdit(crate::Droit::ConsulterAudit))),
        "{r:?}"
    );
}

#[test]
fn journal_reserve_a_l_administrateur() {
    let mut e = Essai::neuf();
    let filtre = FiltreAudit::default();
    for (identifiant, role) in [
        ("comptable", Role::Comptable),
        ("saisie", Role::Saisie),
        ("lecture", Role::Consultation),
    ] {
        let u = compte_de(&mut e, identifiant, role);
        refuse(e.dossier.journal_audit(&u, &filtre, None, 10));
        refuse(e.dossier.auteurs_audit(&u));
        refuse(e.dossier.audit(&u, 0, 10));
    }
    // Le rôle est relu en base : retiré ou désactivé, il ne vaut plus.
    let second = compte_de(&mut e, "second", Role::Administrateur);
    e.dossier.journal_audit(&second, &filtre, None, 1).unwrap();
    e.dossier
        .modifier_utilisateur(&e.admin, second.id, Role::Comptable, true)
        .unwrap();
    refuse(e.dossier.journal_audit(&second, &filtre, None, 1));
    e.dossier
        .modifier_utilisateur(&e.admin, second.id, Role::Administrateur, false)
        .unwrap();
    refuse(e.dossier.journal_audit(&second, &filtre, None, 1));
}

#[test]
fn pages_sans_trou_ni_doublon() {
    let e = Essai::neuf();
    semer(&e, 250, "2027-01-02T08:00:00", "aïcha", "essai", "essai");
    let attendu: Vec<i64> = toutes(&e, &FiltreAudit::default())
        .iter()
        .map(|l| l.id)
        .collect();
    assert!(attendu.windows(2).all(|p| p[0] == p[1] + 1));

    let (mut lus, mut avant) = (Vec::new(), None);
    loop {
        let page = lire(&e, &FiltreAudit::default(), avant, 40);
        lus.extend(page.lignes.iter().map(|l| l.id));
        avant = lus.last().copied();
        // Ce qui s'ajoute pendant la lecture ne décale pas les pages.
        semer(&e, 3, "2027-01-03T08:00:00", "aïcha", "essai", "essai");
        if !page.suite {
            break;
        }
        assert_eq!(page.lignes.len(), 40);
    }
    assert_eq!(lus, attendu);
    // Une page exactement pleine n'annonce pas de suite.
    let n = toutes(&e, &FiltreAudit::default()).len();
    assert!(!lire(&e, &FiltreAudit::default(), None, n).suite);
}

#[test]
fn filtres_par_date_compte_et_action() {
    let e = Essai::neuf();
    for (date, qui, entite, action) in [
        ("2026-03-09T23:59:59", "aïcha", "tiers", "enregistrement"),
        ("2026-03-10T00:00:00", "aïcha", "tiers", "enregistrement"),
        (
            "2026-03-11T23:59:59",
            "Windows : Élise",
            "sauvegarde",
            "restauration",
        ),
        ("2026-03-12T00:00:00", "aïcha", "compte", "creation"),
        ("2026-03-11T12:00:00", "aïcha", "tiers", "creation"),
    ] {
        semer(&e, 1, date, qui, entite, action);
    }
    let jour = |j| NaiveDate::from_ymd_opt(2026, 3, j);
    let periode = FiltreAudit {
        du: jour(10),
        au: jour(11),
        ..Default::default()
    };
    let dates = |f: &FiltreAudit| -> Vec<String> {
        toutes(&e, f)
            .iter()
            .map(|l| l.entree.date.clone())
            .collect()
    };
    assert_eq!(
        dates(&periode),
        [
            "2026-03-11T12:00:00",
            "2026-03-11T23:59:59",
            "2026-03-10T00:00:00"
        ]
    );
    let restaurations = FiltreAudit {
        utilisateur: Some("Windows : Élise".into()),
        ..Default::default()
    };
    assert_eq!(dates(&restaurations), ["2026-03-11T23:59:59"]);
    assert!(
        e.dossier
            .auteurs_audit(&e.admin)
            .unwrap()
            .contains(&"Windows : Élise".to_string())
    );
    // Le couple compte : « creation » d'un compte n'est pas celle d'un tiers.
    let couple = |a: &str, b: &str| (a.to_string(), b.to_string());
    let choisies = FiltreAudit {
        du: jour(10),
        utilisateur: Some("aïcha".into()),
        operations: vec![
            couple("compte", "creation"),
            couple("tiers", "enregistrement"),
        ],
        ..Default::default()
    };
    assert_eq!(
        dates(&choisies),
        ["2026-03-12T00:00:00", "2026-03-10T00:00:00"]
    );
}

/// Des centaines de milliers de lignes : la borne est large, la durée mesurée
/// s'affiche avec `--nocapture`.
#[test]
fn journal_de_300_000_lignes_lu_vite() {
    let mut e = Essai::neuf();
    semer(
        &e,
        300_000,
        "2027-01-02T08:00:00",
        "aïcha",
        "essai",
        "essai",
    );
    e.dossier
        .regler_parametre(&e.admin, "essai", &json!(1))
        .unwrap();
    let inconnu = FiltreAudit {
        utilisateur: Some("personne".into()),
        ..Default::default()
    };
    for (nom, filtre, avant) in [
        ("première page", FiltreAudit::default(), None),
        ("page profonde", FiltreAudit::default(), Some(1_000)),
        ("filtre sans résultat", inconnu, None),
    ] {
        let debut = Instant::now();
        lire(&e, &filtre, avant, 100);
        let duree = debut.elapsed();
        println!("audit, {nom} : {duree:?}");
        assert!(duree < Duration::from_secs(10), "{nom} : {duree:?}");
    }
    let debut = Instant::now();
    e.dossier.auteurs_audit(&e.admin).unwrap();
    println!("audit, auteurs : {:?}", debut.elapsed());
}
