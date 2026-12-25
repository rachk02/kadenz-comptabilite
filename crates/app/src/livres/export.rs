//! Export des livres en PDF, Excel et CSV (compta-editions) : lecture sur le fil de
//! travail, rendu et écriture du fichier sur un fil à part.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::channel;

use chrono::{Datelike, Local, NaiveDate};
use compta_domaine::livres::{Balance, grand_livre};
use compta_domaine::{CodeJournal, EcritureValidee, Exercice, Monnaie, NumeroCompte};
use compta_editions::texte::Polices;
use compta_editions::{Edition, Erreur, Livre, excel, pdf, tableur};
use compta_stockage::{Dossier, JOURNAL_A_NOUVEAUX, Resultat, Utilisateur};

use super::{Choix, Vue};
use crate::session::{Lecteur, Origine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Pdf,
    Excel,
    Csv,
}

impl Format {
    pub(super) fn depuis(rang: i32) -> Format {
        match rang {
            0 => Format::Pdf,
            1 => Format::Excel,
            _ => Format::Csv,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Excel => "xlsx",
            Format::Csv => "csv",
        }
    }

    fn nom(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Excel => "Excel",
            Format::Csv => "CSV",
        }
    }
}

/// Un livre lu, prêt à être rendu loin de la base.
struct Prepare {
    livre: Livre,
    numero: u64,
    date: NaiveDate,
    dossier: compta_editions::Dossier,
    exercice: Exercice,
    debut: NaiveDate,
    fin: NaiveDate,
    monnaie: Monnaie,
    intitules: BTreeMap<NumeroCompte, String>,
}

impl Prepare {
    fn edition(&self) -> Edition<'_> {
        Edition {
            numero: self.numero,
            date: self.date,
            dossier: self.dossier.clone(),
            exercice: &self.exercice,
            debut: self.debut,
            fin: self.fin,
            monnaie: &self.monnaie,
            intitules: &self.intitules,
        }
    }

    fn rendre(&self, format: Format) -> Result<Vec<u8>, Erreur> {
        let edition = self.edition();
        match format {
            Format::Pdf => pdf::pdf(&self.livre, &edition, &Polices::embarquees()),
            Format::Excel => excel::xlsx(&self.livre, &edition),
            Format::Csv => tableur::csv(&self.livre, &edition),
        }
    }
}

/// Nom proposé : le livre, l'exercice et ce qui le restreint.
pub(super) fn nom_propose(choix: &Choix, exercice: &str, format: Format) -> String {
    let mut nom = match choix.vue {
        Vue::Journal => "livre-journal",
        Vue::GrandLivre | Vue::Compte => "grand-livre",
        _ => "balance",
    }
    .to_string();
    if choix.tiers {
        nom.push_str("-tiers");
    }
    let mut ajouter = |suite: &str| {
        let propre: String = suite.chars().filter(char::is_ascii_alphanumeric).collect();
        if !propre.is_empty() {
            nom.push('-');
            nom.push_str(&propre);
        }
    };
    ajouter(exercice);
    if choix.periode > 0 {
        ajouter(&format!("p{}", choix.periode));
    }
    ajouter(&choix.compte);
    format!("{nom}.{}", format.extension())
}

/// Lit le livre que la vue montre, avec le même choix.
fn preparer(
    dossier: &Dossier,
    u: &Utilisateur,
    choix: &Choix,
    date: NaiveDate,
) -> Resultat<Result<Prepare, Erreur>> {
    dossier.exiger_export(u)?;
    let calendrier = dossier.calendrier(u)?;
    let exercices = calendrier.exercices();
    let Some(dernier) = exercices.len().checked_sub(1) else {
        return Ok(Err(Erreur::Periode));
    };
    let rang = usize::try_from(choix.exercice).map_or(dernier, |r| r.min(dernier));
    let exercice = exercices[rang].clone();
    let periode = choix
        .periode
        .checked_sub(1)
        .and_then(|p| exercice.periodes().get(p).cloned());
    let debut = periode.as_ref().map_or(exercice.debut(), |p| p.debut);
    let fin = periode.as_ref().map_or(exercice.fin(), |p| p.fin);
    // Le compte ouvert depuis la balance se lit depuis l'ouverture de l'exercice.
    let debut = if choix.vue == Vue::Compte {
        exercice.debut()
    } else {
        debut
    };

    let fiche = dossier.fiche(u)?;
    let intitules = super::libelles(dossier, u)?
        .into_iter()
        .map(|(numero, libelle)| Ok((NumeroCompte::nouveau(&numero)?, libelle)))
        .collect::<Resultat<BTreeMap<_, _>>>()?;
    let numero = dossier.derniere_edition()? + 1;
    let mut prepare = Prepare {
        livre: Livre {
            titre: String::new(),
            debut,
            paysage: false,
            colonnes: Vec::new(),
            rangees: Vec::new(),
        },
        numero,
        date,
        dossier: compta_editions::Dossier {
            raison_sociale: fiche.raison_sociale,
            adresse: fiche.adresse,
            immatriculation: fiche.immatriculation,
            numero_fiscal: fiche.numero_fiscal,
        },
        monnaie: dossier.pays_et_systeme()?.0.monnaie().clone(),
        exercice,
        debut,
        fin,
        intitules,
    };
    let ecritures = || -> Resultat<Vec<EcritureValidee>> {
        let mut toutes = dossier.ecritures_apres(u, 0, u32::MAX)?;
        toutes.retain(|e| e.donnees().exercice == *prepare.exercice.code());
        Ok(toutes)
    };

    let livre = match choix.vue {
        Vue::Journal => {
            let journal = choix
                .journal
                .checked_sub(1)
                .and_then(|j| dossier.journaux(u).ok()?.into_iter().nth(j));
            let mut retenues = ecritures()?;
            retenues.retain(|e| {
                let d = e.donnees();
                journal.as_ref().is_none_or(|j| j.code == d.journal)
                    && (periode.is_none() || (debut..=fin).contains(&d.date_enregistrement))
            });
            let titre = journal.map_or_else(
                || "Livre-journal".to_string(),
                |j| format!("Livre-journal, journal {} {}", j.code.as_str(), j.libelle),
            );
            compta_editions::livre_journal(&prepare.edition(), &titre, &retenues)
        }
        Vue::GrandLivre | Vue::Compte => {
            let toutes = ecritures()?;
            let a_nouveaux = CodeJournal::nouveau(JOURNAL_A_NOUVEAUX)?;
            // Comme à l'écran : les à-nouveaux font l'ouverture à leur date de valeur,
            // avec les mouvements d'avant le début montré.
            let (mut avant, mut mouvements) = (Vec::new(), Vec::new());
            for e in &toutes {
                let d = e.donnees();
                if d.journal == a_nouveaux {
                    if d.date_valeur <= fin {
                        avant.push(e);
                    }
                } else if d.date_enregistrement < debut {
                    avant.push(e);
                } else if d.date_enregistrement <= fin {
                    mouvements.push(e);
                }
            }
            let mut ouverture = Balance::de(avant)?;
            let mut comptes = grand_livre(mouvements)?;
            let cherche = choix.compte.trim();
            let retenu = |n: &NumeroCompte| match choix.vue {
                Vue::Compte => n.as_str() == cherche,
                _ => n.as_str().starts_with(cherche),
            };
            ouverture.0.retain(|n, _| retenu(n));
            comptes.retain(|n, _| retenu(n));
            compta_editions::grand_livre(&prepare.edition(), &ouverture, &comptes)
        }
        _ => {
            let au = periode.as_ref().map(|p| p.fin);
            let a_nouveaux = [CodeJournal::nouveau(JOURNAL_A_NOUVEAUX)?];
            let mut balance =
                dossier.balance_generale(u, prepare.exercice.code(), au, &a_nouveaux)?;
            let mut titre = "Balance générale";
            if choix.tiers {
                balance = balance.des_comptes_de_tiers();
                titre = "Balance des comptes de tiers";
            }
            compta_editions::balance(&prepare.edition(), titre, &balance)
        }
    };
    Ok(livre.map(|livre| {
        prepare.livre = livre;
        prepare
    }))
}

/// Lit, rend et écrit le livre dans `chemin`. Bloque : jamais sur le fil de
/// l'interface. Rend la phrase à montrer.
pub(super) fn exporter(
    lecteur: &Lecteur,
    origine: &Origine,
    choix: Choix,
    format: Format,
    chemin: &std::path::Path,
) -> Result<String, String> {
    const FERME: &str = "Le dossier n'est plus ouvert.";
    let aujourdhui = Local::now().date_naive();
    let date = NaiveDate::from_ymd_opt(aujourdhui.year(), aujourdhui.month(), aujourdhui.day())
        .unwrap_or(aujourdhui);
    let (envoi, reception) = channel();
    lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.ok_or_else(|| FERME.to_string()).and_then(|(d, u)| {
            preparer(d, u, &choix, date)
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
        });
        let _ = envoi.send(lu);
    }));
    let prepare = reception.recv().map_err(|_| FERME.to_string())??;
    let octets = prepare.rendre(format).map_err(|e| e.to_string())?;
    lecteur.exiger_origine(origine)?;
    std::fs::write(chemin, octets)
        .map_err(|e| format!("Le fichier n'a pas pu être écrit : {e}."))?;
    let (numero, titre) = (prepare.numero, prepare.livre.titre.clone());
    // En lecture seule, le fichier est produit sans que le numéro soit retenu.
    lecteur.ecrire(Box::new(move |ouvert| {
        if let Some((dossier, u)) = ouvert {
            let _ = dossier.noter_edition(u, numero, &titre, format.nom());
        }
    }));
    Ok(format!(
        "Édition n° {numero} enregistrée : {}",
        chemin.display()
    ))
}

/// Demande où enregistrer ; sous le pilote d'essai, dans son dossier.
pub(super) fn choisir_fichier(nom: &str, format: Format) -> Option<PathBuf> {
    if let Some(dossier) = std::env::var_os("COMPTA_ESSAI_PILOTE") {
        return Some(PathBuf::from(dossier).join(nom));
    }
    rfd::FileDialog::new()
        .set_title("Exporter")
        .set_file_name(nom)
        .add_filter(format.nom(), &[format.extension()])
        .save_file()
}

#[cfg(test)]
mod essais {
    use super::*;
    use compta_editions::Corps;
    use compta_stockage::{Depot, Suivi, demonstration};

    #[test]
    fn les_livres_ne_sortent_pas_sans_le_droit_d_exporter() {
        use compta_stockage::{NouvelUtilisateur, Role};

        let racine = std::env::temp_dir().join(format!(
            "compta essai é droit livres {}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let mdp = "Mot-de-passe d'essai é1";
        let (mut dossier, admin) =
            demonstration::creer(&depot, "demonstration", mdp, 60, &Suivi::default()).unwrap();
        let mut comptes = Vec::new();
        for (identifiant, role) in [("saisie", Role::Saisie), ("lecture", Role::Consultation)] {
            let nouveau = NouvelUtilisateur {
                nom_complet: "Compte d'essai".into(),
                identifiant: identifiant.into(),
                mot_de_passe: mdp.into(),
                role,
            };
            dossier.creer_utilisateur(&admin, &nouveau).unwrap();
            comptes.push(dossier.connecter(identifiant, mdp).unwrap());
        }
        let date = NaiveDate::from_ymd_opt(2027, 3, 31).unwrap();
        // Livre-journal, grand-livre, balance, balance des tiers, compte ouvert.
        for (vue, tiers) in [
            (Vue::Journal, false),
            (Vue::GrandLivre, false),
            (Vue::Balance, false),
            (Vue::Balance, true),
            (Vue::Compte, false),
        ] {
            let choix = Choix {
                vue,
                tiers,
                exercice: -1,
                compte: "521".into(),
                ..Choix::default()
            };
            let refus = preparer(&dossier, &comptes[0], &choix, date)
                .err()
                .expect("Saisie n'exporte pas")
                .to_string();
            assert!(refus.contains("exporter"), "{refus}");
            preparer(&dossier, &comptes[1], &choix, date)
                .unwrap()
                .unwrap();
        }
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn rien_n_est_ecrit_si_l_utilisateur_a_change_pendant_la_boite() {
        use crate::session::Ordre;
        use compta_stockage::{NouvelUtilisateur, Role};

        let racine =
            std::env::temp_dir().join(format!("compta essai é origine {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let mdp = "Mot-de-passe d'essai é1";
        let (mut dossier, admin) =
            demonstration::creer(&depot, "demonstration", mdp, 60, &Suivi::default()).unwrap();
        let nouveau = NouvelUtilisateur {
            nom_complet: "Compte d'essai".into(),
            identifiant: "lecture".into(),
            mot_de_passe: mdp.into(),
            role: Role::Consultation,
        };
        dossier.creer_utilisateur(&admin, &nouveau).unwrap();
        let autre = dossier.connecter("lecture", mdp).unwrap();
        // Pris avant la boîte par l'administrateur ; un autre compte est là après.
        let avant = Origine::de(&dossier, &admin);
        let (envoi, reception) = std::sync::mpsc::channel();
        let fil = std::thread::spawn(move || {
            for ordre in reception {
                if let Ordre::Travail(t) = ordre {
                    let _ = t(Some((&mut dossier, &autre)));
                }
            }
        });
        let lecteur = Lecteur::new(envoi);
        let choix = Choix {
            vue: Vue::Balance,
            exercice: -1,
            ..Choix::default()
        };
        let chemin = racine.join("balance.csv");
        let suite = exporter(&lecteur, &avant, choix, Format::Csv, &chemin);
        let ecrit = chemin.exists();
        drop(lecteur);
        fil.join().unwrap();
        let _ = std::fs::remove_dir_all(racine);
        assert!(!ecrit, "{suite:?}");
        assert!(suite.unwrap_err().contains("a changé"));
    }

    #[test]
    fn chaque_vue_s_exporte_dans_les_trois_formats() {
        let racine =
            std::env::temp_dir().join(format!("compta essai é export {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let mdp = "Mot-de-passe d'essai é1";
        let (mut dossier, u) =
            demonstration::creer(&depot, "demonstration", mdp, 60, &Suivi::default()).unwrap();
        let date = NaiveDate::from_ymd_opt(2027, 3, 31).unwrap();
        let choix = |vue| Choix {
            vue,
            exercice: -1,
            ..Choix::default()
        };
        let mut totaux = Vec::new();
        for vue in [Vue::Journal, Vue::GrandLivre, Vue::Balance] {
            let prepare = preparer(&dossier, &u, &choix(vue), date).unwrap().unwrap();
            for format in [Format::Pdf, Format::Excel, Format::Csv] {
                assert!(!prepare.rendre(format).unwrap().is_empty());
            }
            let csv = String::from_utf8(prepare.rendre(Format::Csv).unwrap()).unwrap();
            assert!(csv.contains("Voltania"));
            totaux.extend(
                prepare
                    .livre
                    .rangees
                    .iter()
                    .rev()
                    .find_map(|r| match &r.corps {
                        Corps::Total(t) => t.montants.first().map(|(_, m)| *m),
                        _ => None,
                    }),
            );
        }
        // Livre-journal et grand-livre portent le même débit.
        assert_eq!(totaux[0], totaux[1]);

        // Le compte ouvert depuis la balance ne porte que lui.
        let compte = Choix {
            compte: "521".into(),
            periode: 3,
            ..choix(Vue::GrandLivre)
        };
        assert!(preparer(&dossier, &u, &compte, date).unwrap().is_ok());
        assert_eq!(
            nom_propose(&compte, "2027", Format::Excel),
            "grand-livre-2027-p3-521.xlsx"
        );

        // Le numéro suit les éditions notées.
        dossier
            .noter_edition(&u, 1, "Balance générale", "PDF")
            .unwrap();
        let suivant = preparer(&dossier, &u, &choix(Vue::Balance), date)
            .unwrap()
            .unwrap();
        assert_eq!(suivant.numero, 2);
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }
}
