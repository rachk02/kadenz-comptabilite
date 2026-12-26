//! Export de l'état montré en PDF et Excel : lecture sur le fil de travail, rendu
//! et écriture du fichier sur un fil à part.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;

use chrono::{Local, NaiveDate};
use compta_domaine::Monnaie;
use compta_editions::etats::{self as modeles, NoteEditee, Signalement, TableauEdite};
use compta_editions::texte::Polices;
use compta_editions::{Edition, Livre, Valeur, excel, pdf};
use compta_stockage::{Dossier, Systeme, Utilisateur};

use super::lecture::{Contenu, Lu, Note, Onglet, consulter, lire_montant, liste_des_notes};
use super::smt;
use crate::session::{Lecteur, Origine};

const FERME: &str = "Le dossier n'est plus ouvert.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Pdf,
    Excel,
}

impl Format {
    pub(super) fn depuis(rang: i32) -> Format {
        if rang == 0 {
            Format::Pdf
        } else {
            Format::Excel
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Excel => "xlsx",
        }
    }

    fn nom(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Excel => "Excel",
        }
    }
}

pub(super) fn nom_propose(onglet: Onglet, exercice: &str, format: Format) -> String {
    let nom = match onglet {
        Onglet::Bilan => "bilan",
        Onglet::Resultat => "compte-de-resultat",
        Onglet::Flux => "flux-de-tresorerie",
        Onglet::Notes => "notes-annexes",
    };
    let exercice: String = exercice
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("{nom}-{exercice}.{}", format.extension())
}

/// Nom proposé pour un état du Système minimal de trésorerie.
pub(super) fn nom_smt(onglet: Onglet, exercice: &str, format: Format) -> String {
    let nom = match onglet {
        Onglet::Bilan => "bilan-smt",
        Onglet::Resultat => "compte-de-resultat-smt",
        Onglet::Flux => "journal-de-tresorerie",
        Onglet::Notes => "notes-smt",
    };
    let exercice: String = exercice
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("{nom}-{exercice}.{}", format.extension())
}

/// Une note à éditer : son texte, et ses tableaux si elle en a.
fn note<'a>(c: &'a Contenu, n: &Note) -> NoteEditee<'a> {
    let sans_objet = c.sans_objet.contains(n.numero);
    let valeur = |texte: &str| match lire_montant(texte) {
        Some(Some(m)) => Valeur::Montant(m.unites().into()),
        Some(None) => Valeur::Vide,
        None => Valeur::Texte(texte.into()),
    };
    NoteEditee {
        numero: n.numero,
        titre: n.titre,
        texte: c.notes.get(n.numero).map_or("", String::as_str),
        sans_objet,
        avertissements: c
            .tableaux
            .get(n.numero)
            .filter(|_| !sans_objet)
            .map(|t| t.avertissements.clone())
            .unwrap_or_default(),
        tableaux: c
            .tableaux
            .get(n.numero)
            .filter(|_| !sans_objet)
            .into_iter()
            .flat_map(|t| &t.tableaux)
            .map(|t| TableauEdite {
                colonnes: t.colonnes.clone(),
                lignes: t
                    .lignes
                    .iter()
                    .map(|l| {
                        let libelle = if l.source.is_empty() {
                            l.libelle.clone()
                        } else {
                            format!("{} (comptes {})", l.libelle, l.source)
                        };
                        // Sans libellé fixe, la première case en tient lieu.
                        let (libelle, cases) = match l.cases.split_first() {
                            Some((premiere, reste)) if libelle.is_empty() => {
                                (premiere.texte.clone(), reste)
                            }
                            _ => (libelle, &l.cases[..]),
                        };
                        (libelle, cases.iter().map(|k| valeur(&k.texte)).collect())
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// L'état montré, avec ses messages et ses comptes signalés.
fn livre(c: &Contenu, onglet: Onglet) -> Livre {
    let debut = c.exercice.debut();
    let mut signales: Vec<Signalement> = c
        .controles(onglet)
        .into_iter()
        .map(|texte| Signalement {
            texte,
            ..Signalement::default()
        })
        .collect();
    signales.extend(modeles::signalements(
        &c.anomalies(onglet),
        c.precedent.is_some(),
    ));
    match onglet {
        Onglet::Bilan => modeles::bilan(debut, &c.bilan, &signales),
        Onglet::Resultat => modeles::resultat(debut, &c.resultat, &signales),
        Onglet::Flux => modeles::flux(debut, &c.flux, &signales),
        Onglet::Notes => modeles::notes(debut, liste_des_notes().iter().map(|n| note(c, n))),
    }
}

/// Un état lu, prêt à être rendu loin de la base.
pub(super) struct Prepare {
    pub livre: Livre,
    numero: u64,
    date: NaiveDate,
    dossier: compta_editions::Dossier,
    exercice: compta_domaine::Exercice,
    monnaie: Monnaie,
    origine: Origine,
    /// Le mois d'un journal de trésorerie ; absent : tout l'exercice.
    periode: Option<(NaiveDate, NaiveDate)>,
}

impl Prepare {
    pub(super) fn rendre(&self, format: Format) -> Result<Vec<u8>, compta_editions::Erreur> {
        let intitules = BTreeMap::new();
        let edition = Edition {
            numero: self.numero,
            date: self.date,
            dossier: self.dossier.clone(),
            exercice: &self.exercice,
            debut: self.periode.map_or(self.exercice.debut(), |p| p.0),
            fin: self.periode.map_or(self.exercice.fin(), |p| p.1),
            monnaie: &self.monnaie,
            intitules: &intitules,
        };
        match format {
            Format::Pdf => pdf::pdf(&self.livre, &edition, &Polices::embarquees()),
            Format::Excel => excel::xlsx(&self.livre, &edition),
        }
    }
}

pub(super) fn preparer(
    dossier: &Dossier,
    u: &Utilisateur,
    exercice: i32,
    onglet: Onglet,
    journal: (Option<&str>, Option<usize>),
    date: NaiveDate,
) -> Lu<Prepare> {
    dossier.exiger_export(u)?;
    const SANS: &str = "Le dossier n'a pas d'exercice.";
    let (livre, choisi, periode) = if dossier.pays_et_systeme()?.1 == Systeme::MinimalTresorerie {
        let c = smt::consulter(dossier, u, exercice, journal)?.ok_or(SANS)?;
        let rang = match onglet {
            Onglet::Bilan => 0,
            Onglet::Resultat => 1,
            Onglet::Flux => 2,
            Onglet::Notes => 3,
        };
        let periode = (rang == 2).then(|| c.periode_du_journal()).flatten();
        (c.livre(rang), c.exercice, periode)
    } else {
        let c = consulter(dossier, u, exercice)?.ok_or(SANS)?;
        (livre(&c, onglet), c.exercice, None)
    };
    let fiche = dossier.fiche(u)?;
    Ok(Prepare {
        periode,
        livre,
        numero: dossier.derniere_edition()? + 1,
        date,
        dossier: compta_editions::Dossier {
            raison_sociale: fiche.raison_sociale,
            adresse: fiche.adresse,
            immatriculation: fiche.immatriculation,
            numero_fiscal: fiche.numero_fiscal,
        },
        monnaie: dossier.pays_et_systeme()?.0.monnaie().clone(),
        exercice: choisi,
        origine: Origine::de(dossier, u),
    })
}

/// Lit l'état montré. Bloque : jamais sur le fil de l'interface. La lecture
/// précède le choix du fichier, pour que le dossier ne change pas entre les deux.
pub(super) fn lire(
    lecteur: &Lecteur,
    exercice: i32,
    onglet: Onglet,
    journal: (Option<String>, Option<usize>),
) -> Result<Prepare, String> {
    let date = Local::now().date_naive();
    let (envoi, reception) = channel();
    lecteur.lire(Box::new(move |ouvert| {
        let lu = ouvert.ok_or_else(|| FERME.to_string()).and_then(|(d, u)| {
            let journal = (journal.0.as_deref(), journal.1);
            preparer(d, u, exercice, onglet, journal, date).map_err(|e| e.to_string())
        });
        let _ = envoi.send(lu);
    }));
    reception.recv().map_err(|_| FERME.to_string())?
}

/// Rend et écrit l'état lu dans `chemin`. Rend la phrase à montrer.
pub(super) fn ecrire(
    lecteur: &Lecteur,
    prepare: &Prepare,
    format: Format,
    chemin: &Path,
) -> Result<String, String> {
    let octets = prepare.rendre(format).map_err(|e| e.to_string())?;
    lecteur.exiger_origine(&prepare.origine)?;
    std::fs::write(chemin, octets).map_err(|e| {
        format!("Le fichier n'a pas pu être écrit : {e}. Fermez-le s'il est ouvert ailleurs.")
    })?;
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
    use compta_stockage::{Depot, Suivi, demonstration};

    #[test]
    fn les_etats_ne_sortent_pas_sans_le_droit_d_exporter() {
        use compta_stockage::{NouvelUtilisateur, Role};

        let racine =
            std::env::temp_dir().join(format!("compta essai é droit états {}", std::process::id()));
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
        let date = NaiveDate::from_ymd_opt(2027, 12, 31).unwrap();
        for onglet in [Onglet::Bilan, Onglet::Resultat, Onglet::Flux, Onglet::Notes] {
            let refus = preparer(&dossier, &comptes[0], -1, onglet, (None, None), date)
                .err()
                .expect("Saisie n'exporte pas")
                .to_string();
            assert!(refus.contains("exporter"), "{refus}");
            preparer(&dossier, &comptes[1], -1, onglet, (None, None), date).unwrap();
        }
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }

    #[test]
    fn un_droit_retire_pendant_la_boite_n_ecrit_rien() {
        use crate::session::{Lecteur, Ordre};
        use compta_stockage::{NouvelUtilisateur, Role};

        let racine =
            std::env::temp_dir().join(format!("compta essai é droit boîte {}", std::process::id()));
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
        let id = dossier.creer_utilisateur(&admin, &nouveau).unwrap();
        let u = dossier.connecter("lecture", mdp).unwrap();
        let (envoi, reception) = std::sync::mpsc::channel();
        let fil = std::thread::spawn(move || {
            for ordre in reception {
                if let Ordre::Travail(t) = ordre {
                    let _ = t(Some((&mut dossier, &u)));
                }
            }
        });
        let lecteur = Lecteur::new(envoi);
        let prepare = lire(&lecteur, -1, Onglet::Bilan, (None, None)).unwrap();
        // Boîte « Enregistrer sous » ouverte : le droit est retiré.
        lecteur.ecrire(Box::new(move |o| {
            let (d, _) = o.unwrap();
            d.modifier_utilisateur(&admin, id, Role::Saisie, true)
                .unwrap();
        }));
        let chemin = racine.join("bilan.pdf");
        let suite = ecrire(&lecteur, &prepare, Format::Pdf, &chemin);
        let ecrit = chemin.exists();
        drop(lecteur);
        fil.join().unwrap();
        let _ = std::fs::remove_dir_all(racine);
        assert!(!ecrit, "fichier écrit sans le droit : {suite:?}");
    }

    #[test]
    fn chaque_onglet_s_exporte_en_pdf_et_excel() {
        let racine = std::env::temp_dir().join(format!(
            "compta essai é export états {}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&racine);
        let depot = Depot::new(&racine);
        let mdp = "Mot-de-passe d'essai é1";
        let (dossier, u) =
            demonstration::creer(&depot, "demonstration", mdp, 60, &Suivi::default()).unwrap();
        let date = NaiveDate::from_ymd_opt(2027, 12, 31).unwrap();
        for onglet in [Onglet::Bilan, Onglet::Resultat, Onglet::Flux, Onglet::Notes] {
            let prepare = preparer(&dossier, &u, -1, onglet, (None, None), date).unwrap();
            for format in [Format::Pdf, Format::Excel] {
                assert!(!prepare.rendre(format).unwrap().is_empty(), "{onglet:?}");
            }
        }
        assert_eq!(
            nom_propose(Onglet::Flux, "2027", Format::Excel),
            "flux-de-tresorerie-2027.xlsx"
        );
        drop(dossier);
        let _ = std::fs::remove_dir_all(racine);
    }
}
