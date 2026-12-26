//! Dossier fictif Voltania à partir de 2025 : l'horloge du poste fait foi hors des
//! essais du stockage, seul un exercice passé se clôt ici.

use std::path::PathBuf;

use compta_domaine::{Brouillard, Ligne, Montant, NumeroCompte, Sens};
use compta_stockage::{Depot, Filtre, NouvelUtilisateur, Role, demonstration};

use super::*;

const MDP: &str = "Mot-de-passe d'essai é1";

pub(crate) struct Essai {
    racine: PathBuf,
    pub(crate) d: Dossier,
    pub(crate) u: Utilisateur,
}

impl Drop for Essai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.racine);
    }
}

pub(crate) fn le(a: i32, m: u32, j: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(a, m, j).unwrap()
}

impl Essai {
    pub(crate) fn neuf(racine: PathBuf) -> Self {
        let mut nouveau = demonstration::nouveau_dossier("demonstration", MDP).unwrap();
        nouveau.exercice = CodeExercice::nouveau("2025").unwrap();
        nouveau.debut = le(2025, 1, 1);
        nouveau.fin = le(2025, 12, 31);
        let mut d = Depot::new(&racine).creer(&nouveau).unwrap();
        let u = d.connecter("demonstration", MDP).unwrap();
        Essai { racine, d, u }
    }

    pub(crate) fn temporaire(nom: &str) -> Self {
        Essai::neuf(
            std::env::temp_dir().join(format!("compta essai é {nom} {}", std::process::id())),
        )
    }

    pub(crate) fn compte(&self, prefixe: &str) -> NumeroCompte {
        self.d
            .comptes(&self.u)
            .unwrap()
            .into_iter()
            .find(|c| c.detail && c.numero.as_str().starts_with(prefixe))
            .unwrap()
            .numero
    }

    pub(crate) fn piece(
        &self,
        journal: &str,
        date: NaiveDate,
        lignes: &[(&str, Sens, i64)],
    ) -> Brouillard {
        Brouillard {
            journal: journal.into(),
            date_valeur: Some(date),
            reference_piece: format!("{journal}-{}", date.format("%m%d")),
            libelle: "Câblage d'essai, pièce n° 1".into(),
            origine: "essai".into(),
            auteur: String::new(),
            lignes: lignes
                .iter()
                .map(|&(compte, sens, montant)| {
                    Ligne::new(self.compte(compte), sens, Montant::new(montant))
                })
                .collect(),
        }
    }

    pub(crate) fn passer(&mut self, journal: &str, date: NaiveDate, lignes: &[(&str, Sens, i64)]) {
        let b = self.piece(journal, date, lignes);
        self.d.valider(&self.u, &[b], &Suivi::default()).unwrap();
    }

    fn avec_role(&mut self, identifiant: &str, role: Role) -> Utilisateur {
        self.d
            .creer_utilisateur(
                &self.u,
                &NouvelUtilisateur {
                    nom_complet: format!("Essai {identifiant}"),
                    identifiant: identifiant.into(),
                    mot_de_passe: MDP.into(),
                    role,
                },
            )
            .unwrap();
        self.d.connecter(identifiant, MDP).unwrap()
    }

    fn vue(&self, avec_exercice: bool) -> Vue {
        presenter(&lire(&self.d, &self.u, aujourd_hui(), avec_exercice).unwrap())
    }

    fn closes(&self) -> usize {
        self.d.calendrier(&self.u).unwrap().exercices()[0].periodes_closes()
    }
}

fn etat(points: &[Point], nature: Nature) -> Etat {
    points.iter().find(|p| p.nature == nature).unwrap().etat
}

#[test]
fn le_meme_mois_envoye_deux_fois_ne_ferme_qu_un_mois() {
    let mut e = Essai::temporaire("mois");
    let vue = e.vue(false);
    assert_eq!(vue.a_clore, Some(le(2025, 1, 1)));
    assert_eq!(vue.raison_mois, "");
    assert!(
        vue.question_mois
            .starts_with("Clôturer le mois de janvier 2025 ?")
    );
    let (d, u) = (&mut e.d, &e.u);
    assert_eq!(
        clore_mois(d, u, le(2025, 1, 1), aujourd_hui(), None).unwrap(),
        "Mois de janvier 2025 clos."
    );
    let refus = clore_mois(d, u, le(2025, 1, 1), aujourd_hui(), None).unwrap_err();
    assert!(refus.starts_with("Rien n'a été clos"), "{refus}");
    assert_eq!(e.closes(), 1);
    assert!(e.vue(false).question_mois.contains("de février 2025"));
}

#[test]
fn un_role_sans_droit_voit_pourquoi_et_ne_clot_rien() {
    let mut e = Essai::temporaire("roles");
    for (identifiant, role) in [("saisie", Role::Saisie), ("lecture", Role::Consultation)] {
        let autre = e.avec_role(identifiant, role);
        let vue = presenter(&lire(&e.d, &autre, aujourd_hui(), true).unwrap());
        assert_eq!(vue.raison_mois, "Votre rôle ne permet pas de clôturer.");
        assert_eq!(vue.raison_exercice, "Votre rôle ne permet pas de clôturer.");
        assert!(vue.raison_creer.starts_with("Votre rôle"));
        assert!(clore_mois(&mut e.d, &autre, le(2025, 1, 1), aujourd_hui(), None).is_err());
        assert!(creer_exercice(&mut e.d, &autre, 2026).is_err());
    }
    assert_eq!(e.closes(), 0);
}

#[test]
fn des_blocages_aux_a_nouveaux() {
    let mut e = Essai::temporaire("exercice");
    e.passer(
        "OD",
        le(2025, 3, 5),
        &[("521", Sens::Debit, 500), ("701", Sens::Credit, 500)],
    );
    let attente = e.piece(
        "OD",
        le(2025, 2, 3),
        &[("521", Sens::Debit, 10), ("701", Sens::Credit, 10)],
    );
    let id = e.d.enregistrer_brouillon(&e.u, None, &attente).unwrap();

    let vue = e.vue(true);
    assert_eq!(
        etat(&vue.controles_exercice, Nature::MoisOuverts),
        Etat::Bloque
    );
    assert_eq!(
        etat(&vue.controles_exercice, Nature::Brouillards),
        Etat::Bloque
    );
    assert_eq!(
        etat(&vue.controles_exercice, Nature::ExerciceSuivant),
        Etat::Bloque
    );
    assert_eq!(
        etat(&vue.controles_exercice, Nature::SuivantClos),
        Etat::NonVerifie
    );
    assert_eq!(
        etat(&vue.controles_exercice, Nature::Chaine),
        Etat::Conforme
    );
    assert_eq!(vue.annee_a_creer, Some(2026));
    assert_eq!(vue.mois[1].brouillards, 1);
    // Le brouillard de février bloque février, pas janvier.
    assert_eq!(
        etat(&vue.controles_mois, Nature::Brouillards),
        Etat::Conforme
    );

    e.d.supprimer_brouillon(&e.u, id).unwrap();
    assert_eq!(
        creer_exercice(&mut e.d, &e.u, 2026).unwrap(),
        "Exercice 2026 créé."
    );
    assert!(creer_exercice(&mut e.d, &e.u, 2026).is_err());
    for m in 1..=11 {
        clore_mois(&mut e.d, &e.u, le(2025, m, 1), aujourd_hui(), None).unwrap();
    }
    let vue = e.vue(true);
    // Le dernier mois ne se ferme que par la clôture de l'exercice.
    assert_eq!(vue.a_clore, None);
    assert!(vue.raison_mois.contains("onglet Exercice"));
    assert_eq!(vue.raison_exercice, "");
    assert!(vue.question_exercice.contains("au 01/01/2026"));

    let code = vue.code_exercice.unwrap();
    let suivi = Suivi::default();
    assert_eq!(
        clore_exercice(&mut e.d, &e.u, &code, aujourd_hui(), None, &suivi).unwrap(),
        "Exercice 2025 clos, à-nouveaux enregistrés."
    );
    assert!(clore_exercice(&mut e.d, &e.u, &code, aujourd_hui(), None, &suivi).is_err());
    let filtre = Filtre {
        exercice: Some(CodeExercice::nouveau("2026").unwrap()),
        ..Filtre::default()
    };
    // Deux lignes : la banque et le résultat.
    assert_eq!(e.d.journal(&e.u, &filtre, 0, 10).unwrap().total, 2);
}

#[test]
fn l_alerte_de_l_article_22_dit_une_date_en_tete_et_les_deux_au_survol() {
    let mut echeance = EcheanceCloture {
        debut_periode: le(2027, 4, 1),
        fin_periode: le(2027, 4, 30),
        limite_de_date_a_date: le(2027, 7, 31),
        limite_trimestre_civil: le(2027, 9, 30),
        etat: EtatEcheance::Lointaine,
    };
    let (texte, _, grave) = alerte(&echeance);
    assert!(texte.contains("du mois d'avril 2027") && !grave, "{texte}");
    for etat in [
        EtatEcheance::Approche,
        EtatEcheance::DepasseeSelonUneLecture,
        EtatEcheance::Depassee,
    ] {
        echeance.etat = etat;
        let (texte, detail, grave) = alerte(&echeance);
        assert!(grave);
        assert!(
            texte.contains("31/07/2027") && !texte.contains("30/09/2027"),
            "{texte}"
        );
        assert!(detail.contains("31/07/2027") && detail.contains("30/09/2027"));
    }
}

/// Dossier fictif pour le pilote d'essai : `COMPTA_DEMO` (dossier des données).
/// Avec `COMPTA_DEMO_CLOTURE`, prêt pour la clôture de 2025, à côté d'un second
/// dossier vide. Lancé à la demande seulement.
#[test]
#[ignore = "écrit le dossier d'essai du pilote"]
fn preparer_le_dossier_du_pilote() {
    let Some(racine) = std::env::var_os("COMPTA_DEMO").map(PathBuf::from) else {
        return;
    };
    let mut e = Essai::neuf(racine.clone());
    e.passer(
        "OD",
        le(2025, 1, 10),
        &[
            ("411", Sens::Debit, 1_180_000),
            ("701", Sens::Credit, 1_000_000),
            ("443", Sens::Credit, 180_000),
        ],
    );
    e.passer(
        "OD",
        le(2025, 2, 12),
        &[
            ("601", Sens::Debit, 500_000),
            ("445", Sens::Debit, 90_000),
            ("521", Sens::Credit, 590_000),
        ],
    );
    e.passer(
        "OD",
        le(2025, 3, 31),
        &[
            ("443", Sens::Debit, 180_000),
            ("445", Sens::Credit, 90_000),
            ("444", Sens::Credit, 90_000),
        ],
    );
    if std::env::var_os("COMPTA_DEMO_CLOTURE").is_some() {
        creer_exercice(&mut e.d, &e.u, 2026).unwrap();
        for m in 1..=11 {
            clore_mois(&mut e.d, &e.u, le(2025, m, 1), aujourd_hui(), None).unwrap();
        }
        let vide = demonstration::nouveau_dossier("demonstration", MDP).unwrap();
        Depot::new(&racine).creer(&vide).unwrap();
    } else {
        let attente = e.piece(
            "OD",
            le(2025, 2, 20),
            &[("521", Sens::Debit, 25_000), ("701", Sens::Credit, 25_000)],
        );
        e.d.enregistrer_brouillon(&e.u, None, &attente).unwrap();
    }
    // Le dossier reste pour le pilote.
    std::mem::forget(e);
}

#[test]
fn les_questions_de_cloture_disent_les_deux_dates_d_une_horloge_avancee() {
    let e = Essai::temporaire("cloture horloge");
    let mut lu = lire(&e.d, &e.u, aujourd_hui(), true).unwrap();
    // Dates injectées passées : rien à dire.
    assert!(presenter(&lu).encart.is_empty());
    let mut ecart = EcartHorloge {
        date_du_poste: le(2027, 3, 1),
        derniere_operation: le(2027, 1, 5),
        reprise: le(2027, 3, 1),
    };
    lu.ecart = Some(ecart);
    let vue = presenter(&lu);
    assert_eq!(vue.encart[1], "Opération avant l'écart : 05/01/2027");
    assert_eq!(vue.encart[2], "Date du poste : 01/03/2027");
    assert!(!vue.question_mois.contains("05/01/2027"));
    assert_eq!(vue.ecart, lu.ecart);
    // Des opérations saisies depuis l'écart : la date du poste reste citée.
    ecart.reprise = le(2027, 2, 20);
    lu.ecart = Some(ecart);
    let encart = presenter(&lu).encart;
    assert_eq!(encart[2], "Opération après l'écart : 20/02/2027");
    assert!(encart[3].contains("01/03/2027"), "{}", encart[3]);
}
