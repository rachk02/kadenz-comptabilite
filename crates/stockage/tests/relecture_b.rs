//! Relecture contradictoire B : chaque essai dit ce qui devrait être vrai et
//! échoue tant que le défaut existe. Données fictives.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::NaiveDate;
use compta_domaine::{Brouillard, CodeJournal, Ligne, Montant, NumeroCompte, Sens};
use compta_stockage::demonstration::nouveau_dossier;
use compta_stockage::{Depot, Dossier, Fiche, NouvelUtilisateur, Role, Suivi, Utilisateur};

const MDP: &str = "mot de passe d'essai é€";
const MDPS: &str = "sauvegarde « à l'abri » n°1";

struct Racine(PathBuf);

impl Drop for Racine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct E {
    racine: Racine,
    depot: Depot,
    d: Dossier,
    a: Utilisateur,
}

fn neuf() -> E {
    static N: AtomicU32 = AtomicU32::new(0);
    let racine = std::env::temp_dir().join(format!(
        "compta relecture é {} {}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&racine);
    fs::create_dir_all(&racine).unwrap();
    let depot = Depot::new(racine.join("données"));
    let mut d = depot
        .creer(&nouveau_dossier("aïcha", MDP).unwrap())
        .unwrap();
    let a = d.connecter("aïcha", MDP).unwrap();
    d.enregistrer_journal(&a, &CodeJournal::nouveau("VT").unwrap(), "Ventes")
        .unwrap();
    E {
        racine: Racine(racine),
        depot,
        d,
        a,
    }
}

fn jour(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

fn detail(e: &E, p: &str) -> NumeroCompte {
    e.d.comptes(&e.a)
        .unwrap()
        .into_iter()
        .find(|c| c.detail && c.numero.as_str().starts_with(p))
        .unwrap()
        .numero
}

fn saisie(e: &E, date: NaiveDate, montant: i64) -> Brouillard {
    Brouillard {
        journal: "VT".into(),
        date_valeur: Some(date),
        reference_piece: "FA-1".into(),
        libelle: "Vente fictive".into(),
        origine: "saisie".into(),
        auteur: String::new(),
        lignes: vec![
            Ligne::new(detail(e, "411"), Sens::Debit, Montant::new(montant)),
            Ligne::new(detail(e, "701"), Sens::Credit, Montant::new(montant)),
        ],
    }
}

fn regler(e: &mut E, emplacement: &Path) -> PathBuf {
    e.d.regler_sauvegarde(&e.a, emplacement, MDPS).unwrap()
}

#[test]
fn rotation_garde_la_sauvegarde_qui_vient_d_etre_faite() {
    let mut e = neuf();
    let dossier = {
        let p = e.racine.0.join("sauvegardes");
        regler(&mut e, &p)
    };
    // Dix sauvegardes datées après l'horloge actuelle (horloge du poste
    // avancée puis corrigée).
    for i in 0..10 {
        fs::write(
            dossier.join(format!(
                "compta-{}-auto-20990101-00000{i}.kcs",
                e.d.identifiant()
            )),
            b"x",
        )
        .unwrap();
    }
    let faite =
        e.d.sauvegarde_automatique(&Suivi::default())
            .unwrap()
            .unwrap();
    assert!(
        faite.is_file(),
        "annoncée faite mais aussitôt supprimée par la rotation : {}",
        faite.display()
    );
}

#[test]
fn sauvegarde_sur_partage_reseau_se_restaure() {
    let mut e = neuf();
    let local = e.racine.0.join("partage");
    fs::create_dir_all(&local).unwrap();
    // Même dossier, vu par un chemin réseau (partage administratif en boucle).
    let texte = local.to_str().unwrap();
    let unc = PathBuf::from(format!(r"\\127.0.0.1\{}${}", &texte[..1], &texte[2..]));
    assert!(unc.is_dir(), "partage de boucle inaccessible sur ce poste");
    regler(&mut e, &unc);
    let kcs = e.d.sauvegarder(&e.a, &Suivi::default()).unwrap();
    let E { depot, d, .. } = &e;
    let id = d.identifiant().to_string();
    let depot = depot.clone();
    assert!(kcs.is_file());
    let autre = Depot::new(e.racine.0.join("poste neuf"));
    let _ = depot;
    let r = autre.restaurer(&kcs, MDPS, Some(&id), &Suivi::default());
    assert!(r.is_ok(), "sauvegarde écrite mais irrécupérable : {r:?}");
}

#[test]
fn reglage_abime_ne_coupe_pas_les_sauvegardes_en_silence() {
    let mut e = neuf();
    {
        let p = e.racine.0.join("sauvegardes");
        regler(&mut e, &p)
    };
    // Fichier vide : coupure de courant après écriture sans vidage sur disque.
    fs::write(e.d.chemin().with_file_name("sauvegarde.reglage"), b"").unwrap();
    let r = e.d.sauvegarde_automatique(&Suivi::default());
    assert!(
        r.is_err(),
        "réglage illisible traité comme « jamais réglé » : {r:?}, {:?}",
        e.d.reglage_sauvegarde()
    );
}

#[test]
fn audit_de_la_fiche_garde_les_anciennes_valeurs() {
    let mut e = neuf();
    let mut f = e.d.fiche(&e.a).unwrap();
    f.numero_fiscal = "FICTIF-111".into();
    e.d.modifier_fiche(&e.a, &f).unwrap();
    let f2 = Fiche {
        numero_fiscal: "FICTIF-222".into(),
        ..f
    };
    e.d.modifier_fiche(&e.a, &f2).unwrap();
    let entree = e.d.audit(&e.a, 0, 1).unwrap().remove(0);
    let avant = entree.avant.unwrap().to_string();
    assert!(avant.contains("FICTIF-111"), "avant = {avant}");
}

#[test]
fn restauration_tracee_avec_son_auteur_et_ce_qu_elle_retire() {
    let mut e = neuf();
    {
        let p = e.racine.0.join("sauvegardes");
        regler(&mut e, &p)
    };
    let s = saisie(&e, jour(2027, 3, 5), 1000);
    e.d.valider(&e.a, std::slice::from_ref(&s), &Suivi::default())
        .unwrap();
    let kcs = e.d.sauvegarder(&e.a, &Suivi::default()).unwrap();
    e.d.valider(&e.a, &[s], &Suivi::default()).unwrap();
    let E {
        racine,
        depot,
        d,
        a,
    } = e;
    let id = d.identifiant().to_string();
    d.fermer().unwrap();
    depot
        .restaurer(&kcs, MDPS, Some(&id), &Suivi::default())
        .unwrap();
    let d = depot.ouvrir(&id).unwrap();
    let entree = d.audit(&a, 0, 1).unwrap().remove(0);
    let nb = d.ecritures_apres(&a, 0, 10).unwrap().len();
    drop(d);
    drop(racine);
    assert_eq!(nb, 1);
    assert_eq!(entree.apres.as_ref().unwrap()["ecritures_retirees"], 1);
    assert!(
        !entree.utilisateur.is_empty(),
        "restauration sans auteur dans l'audit, une écriture validée retirée sans mention : {entree:?}"
    );
}

#[test]
fn session_d_un_dossier_refusee_dans_un_autre() {
    let e = neuf();
    let mut b = e
        .depot
        .creer(&nouveau_dossier("boubacar", MDP).unwrap())
        .unwrap();
    // e.a ne s'est connecté qu'au premier dossier, et n'existe pas dans le second.
    let mut f = e.d.fiche(&e.a).unwrap();
    f.raison_sociale = "Écrit par une étrangère".into();
    let r = b.modifier_fiche(&e.a, &f);
    let admin_b = b.connecter("boubacar", MDP).unwrap();
    let audit: Vec<_> = b
        .audit(&admin_b, 0, 5)
        .unwrap()
        .into_iter()
        .filter(|x| x.action == "modification")
        .map(|x| x.utilisateur)
        .collect();
    assert!(
        r.is_err(),
        "session d'un autre dossier acceptée ; l'audit l'attribue à {audit:?}"
    );
}

#[test]
fn cloture_datee_du_futur_refusee() {
    let e = neuf();
    // Exercice de l'an prochain : sa première période n'est jamais terminée.
    let an = chrono::Datelike::year(&chrono::Local::now()) + 1;
    let mut nouveau = nouveau_dossier("chloé", MDP).unwrap();
    nouveau.exercice = compta_domaine::CodeExercice::nouveau(&an.to_string()).unwrap();
    nouveau.debut = jour(an, 1, 1);
    nouveau.fin = jour(an, 12, 31);
    let mut d = e.depot.creer(&nouveau).unwrap();
    let a = d.connecter("chloé", MDP).unwrap();
    let r = d.clore_periode(&a, jour(an + 3, 1, 1));
    assert!(
        r.is_err(),
        "période non terminée close définitivement : {r:?}"
    );
}

#[test]
fn cloture_refusee_tant_qu_un_brouillard_attend_dans_la_periode() {
    let mut e = neuf();
    e.d.creer_exercice(
        &e.a,
        &compta_domaine::CodeExercice::nouveau("2028").unwrap(),
        jour(2028, 1, 1),
        jour(2028, 12, 31),
    )
    .unwrap();
    let s = saisie(&e, jour(2027, 12, 20), 5_000_000);
    let id = e.d.enregistrer_brouillon(&e.a, None, &s).unwrap();
    let mut refus = false;
    for _ in 0..12 {
        refus |= e.d.clore_periode(&e.a, jour(2028, 1, 5)).is_err();
    }
    let sorts =
        e.d.valider_brouillons(&e.a, &[id], &Suivi::default())
            .unwrap();
    let exercice = sorts[0]
        .1
        .as_ref()
        .map(|v| v.donnees().exercice.as_str().to_string());
    assert!(
        refus,
        "douze clôtures sans un mot, puis le brouillard de 2027 part en {exercice:?}"
    );
}

#[test]
fn identifiants_distincts_sans_tenir_compte_de_la_casse_accentuee() {
    let mut e = neuf();
    let r = e.d.creer_utilisateur(
        &e.a,
        &NouvelUtilisateur {
            nom_complet: "Homonyme".into(),
            identifiant: "AÏCHA".into(),
            mot_de_passe: "autre mot de passe".into(),
            role: Role::Saisie,
        },
    );
    assert!(r.is_err(), "« AÏCHA » accepté à côté de « aïcha »");
}

#[test]
fn sauvegardes_refusees_dans_les_donnees_quelle_que_soit_la_casse() {
    let mut e = neuf();
    let donnees =
        e.d.chemin()
            .parent()
            .unwrap()
            .to_str()
            .unwrap()
            .to_uppercase();
    let r = e.d.regler_sauvegarde(&e.a, Path::new(&donnees), MDPS);
    assert!(r.is_err(), "sauvegardes rangées avec la base : {r:?}");
}

#[test]
fn base_mise_de_cote_complete_sous_son_nom() {
    let mut e = neuf();
    {
        let p = e.racine.0.join("sauvegardes");
        regler(&mut e, &p)
    };
    let kcs = e.d.sauvegarder(&e.a, &Suivi::default()).unwrap();
    let s = saisie(&e, jour(2027, 3, 5), 1000);
    e.d.valider(&e.a, &[s], &Suivi::default()).unwrap();
    // Image des fichiers telle qu'un arrêt brutal la laisse (WAL non replié).
    let base = e.d.chemin().to_path_buf();
    let wal = PathBuf::from(format!("{}-wal", base.display()));
    let (image, image_wal) = (fs::read(&base).unwrap(), fs::read(&wal).unwrap());
    let E {
        racine,
        depot,
        d,
        a,
    } = e;
    let id = d.identifiant().to_string();
    d.fermer().unwrap();
    fs::write(&base, image).unwrap();
    fs::write(&wal, image_wal).unwrap();
    depot
        .restaurer(&kcs, MDPS, Some(&id), &Suivi::default())
        .unwrap();
    let cote = fs::read_dir(base.parent().unwrap())
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("compta.sqlite.avant-restauration")
        })
        .unwrap();
    // Contrôle : le WAL est lui aussi de côté, sous un nom que SQLite n'associe
    // pas à la base ; remis avec elle, l'écriture revient.
    let temoin = Depot::new(racine.0.join("témoin"));
    let rep = temoin.chemin_base(&id).unwrap();
    fs::create_dir_all(rep.parent().unwrap()).unwrap();
    let nom = cote.file_name().unwrap().to_str().unwrap();
    let suffixe = nom.strip_prefix("compta.sqlite").unwrap();
    fs::copy(&cote, &rep).unwrap();
    // Le WAL mis de côté porte le nom de la base suivi de -wal ; replié avant
    // l'échange, il n'existe plus.
    let wal_de_cote = base.with_file_name(format!("compta.sqlite{suffixe}-wal"));
    if wal_de_cote.exists() {
        fs::copy(wal_de_cote, format!("{}-wal", rep.display())).unwrap();
    }
    fs::copy(base.with_extension("cle"), rep.with_extension("cle")).unwrap();
    let complet = temoin.ouvrir(&id).unwrap().ecritures_apres(&a, 0, 10);
    assert_eq!(complet.unwrap().len(), 1, "contrôle avec le WAL");
    // Reprise à la main de « l'ancienne base » : ce seul fichier, renommé.
    fs::rename(&cote, &base).unwrap();
    let r = depot
        .ouvrir(&id)
        .and_then(|d| d.ecritures_apres(&a, 0, 10))
        .map(|v| v.len());
    drop(racine);
    assert!(
        matches!(r, Ok(1)),
        "l'écriture validée n'est pas dans la base mise de côté : {r:?}"
    );
}
