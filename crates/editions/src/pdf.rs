//! PDF d'un livre, sur le modèle des listes imprimées de Kadenz
//! (`crates/pdf/src/courrier.rs` et `rendu.rs`) : mêmes encres, filets, fond
//! clair de l'en-tête du tableau, « Report » et « À reporter ».
//!
//! Le livre est d'abord mis en page ([`MiseEnPage`]), puis chaque page est
//! composée en tracés simples et dessinée aussitôt.

use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{PathBuilder, Point, Rect};
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::surface::Surface;

use crate::pagination::{Gabarit, PageTableau, paginer};
use crate::texte::{Police, Polices};
use crate::{
    Corps, Edition, Erreur, Genre, Livre, MENTION_COMPTABLE, Total, Valeur, date, empreinte,
};

// Format A4 en points (1/72 de pouce), marges de 12 mm.
const A4: (f32, f32) = (595.28, 841.89);
pub const MARGE: f32 = 34.0;

const ENCRE: [u8; 3] = [0x1f, 0x29, 0x33];
const SECONDAIRE: [u8; 3] = [0x52, 0x60, 0x6d];
const BORDURE: [u8; 3] = [0xd9, 0xdc, 0xe3];
const FOND: [u8; 3] = [0xf2, 0xf3, 0xf6];

const CELLULE: f32 = 4.0;
const TAILLES: [f32; 6] = [8.0, 7.5, 7.0, 6.5, 6.0, 5.0];
/// Place gardée à une colonne élastique.
const MIN_ELASTIQUE: f32 = 110.0;
/// Au-delà, une colonne de texte (pièce, journal) passe à la ligne.
const MAX_TEXTE: f32 = 90.0;
const H_PIED: f32 = 30.0;
/// Caractères du rappel de compte dans un report.
const MAX_REPORT: usize = 100;

/// Un tracé d'une page.
#[derive(Debug, Clone, PartialEq)]
pub enum Trace {
    Texte {
        gras: bool,
        taille: f32,
        gris: bool,
        x: f32,
        base: f32,
        texte: String,
    },
    Aplat {
        x: f32,
        y: f32,
        l: f32,
        h: f32,
    },
    Filet {
        x1: f32,
        x2: f32,
        y: f32,
        encre: bool,
    },
}

/// Montant sans symbole : l'unité est dite en tête de page.
fn montant(m: i128, genre: Genre) -> String {
    let signe = match genre {
        Genre::Solde => "",
        _ if m < 0 => "-",
        _ => "",
    };
    // Comme `Monnaie::ecrire` : milliers séparés par une espace insécable.
    let brut = m.unsigned_abs().to_string();
    let mut chiffres = String::new();
    for (i, c) in brut.chars().enumerate() {
        if i > 0 && (brut.len() - i).is_multiple_of(3) {
            chiffres.push('\u{a0}');
        }
        chiffres.push(c);
    }
    let suffixe = match genre {
        Genre::Solde if m > 0 => "\u{a0}D",
        Genre::Solde if m < 0 => "\u{a0}C",
        _ => "",
    };
    format!("{signe}{chiffres}{suffixe}")
}

fn cellule(v: &Valeur, genre: Genre) -> String {
    match v {
        Valeur::Vide => String::new(),
        Valeur::Texte(t) => t.clone(),
        Valeur::Date(d) => date(*d),
        Valeur::Montant(m) => montant(*m, genre),
    }
}

/// Une cellule placée : son abscisse, sa largeur et ses lignes.
struct Bloc {
    x: f32,
    largeur: f32,
    a_droite: bool,
    gras: bool,
    lignes: Vec<String>,
}

/// Une tranche d'une rangée : une rangée plus haute qu'une demi-page est
/// découpée entre ses lignes de texte.
struct Tranche {
    rangee: usize,
    debut: usize,
    lignes: usize,
}

pub struct MiseEnPage<'a> {
    livre: &'a Livre,
    edition: &'a Edition<'a>,
    polices: &'a Polices,
    pub largeur: f32,
    pub hauteur: f32,
    taille: f32,
    /// Abscisse et largeur de chaque colonne du livre ; nulle hors du PDF.
    colonnes: Vec<(f32, f32)>,
    entete: Vec<Trace>,
    haut_corps: f32,
    empreinte: String,
    tranches: Vec<Tranche>,
    /// Tranches de chaque groupe : un titre reste avec la ligne qui le suit.
    groupes: Vec<std::ops::Range<usize>>,
    pages: Vec<PageTableau>,
}

impl<'a> MiseEnPage<'a> {
    pub fn nouvelle(livre: &'a Livre, edition: &'a Edition<'a>, polices: &'a Polices) -> Self {
        let (largeur, hauteur) = if livre.paysage { (A4.1, A4.0) } else { A4 };
        let mut m = MiseEnPage {
            livre,
            edition,
            polices,
            largeur,
            hauteur,
            taille: TAILLES[0],
            colonnes: Vec::new(),
            entete: Vec::new(),
            haut_corps: 0.0,
            empreinte: empreinte(livre, edition).to_string(),
            tranches: Vec::new(),
            groupes: Vec::new(),
            pages: Vec::new(),
        };
        m.placer_colonnes();
        m.composer_entete();
        m.decouper();
        m
    }

    /// Ordonnée où commence le corps d'une page, sous les titres des colonnes.
    pub fn haut_corps(&self) -> f32 {
        self.haut_corps
    }

    pub fn nombre_de_pages(&self) -> usize {
        self.pages.len()
    }

    fn interligne(&self) -> f32 {
        self.taille * 1.3
    }

    fn hauteur_de(&self, lignes: usize) -> f32 {
        lignes as f32 * self.interligne() + 5.0
    }

    /// Largeurs des colonnes : montants et dates entiers, textes courts
    /// plafonnés, le reste aux colonnes élastiques. La taille du texte diminue
    /// tant que les montants ne laissent pas la place.
    fn placer_colonnes(&mut self) {
        let utile = self.largeur - 2.0 * MARGE;
        let (p, livre) = (self.polices, self.livre);
        let mut largeurs = vec![0.0_f32; livre.colonnes.len()];
        for taille in TAILLES {
            self.taille = taille;
            for (i, c) in livre.colonnes.iter().enumerate() {
                largeurs[i] = if c.pdf && c.part == 0.0 {
                    c.titre
                        .split(' ')
                        .map(|mot| p.gras.largeur(mot, taille))
                        .fold(0.0, f32::max)
                } else {
                    0.0
                };
            }
            let mut mesurer = |i: usize, police: &Police, texte: &str| {
                let c = &livre.colonnes[i];
                if c.pdf && c.part == 0.0 {
                    let mut l = police.largeur(texte, taille);
                    if c.genre == Genre::Texte {
                        l = l.min(MAX_TEXTE);
                    }
                    largeurs[i] = largeurs[i].max(l);
                }
            };
            for r in &livre.rangees {
                if let Corps::Detail(cellules) = &r.corps {
                    for (i, v) in cellules.iter().enumerate() {
                        if livre.colonnes[i].pdf {
                            mesurer(i, &p.texte, &cellule(v, livre.colonnes[i].genre));
                        }
                    }
                }
                let total = match &r.corps {
                    Corps::Total(t) => Some(t),
                    _ => None,
                };
                for t in total.into_iter().chain(&r.report) {
                    for (i, v) in &t.montants {
                        mesurer(*i, &p.gras, &montant(*v, livre.colonnes[*i].genre));
                    }
                }
            }
            for (i, c) in livre.colonnes.iter().enumerate() {
                if largeurs[i] > 0.0 {
                    debug_assert!(c.pdf);
                    largeurs[i] += 2.0 * CELLULE + 0.5;
                }
            }
            let fixes: f32 = largeurs.iter().sum();
            let elastiques = livre.colonnes.iter().filter(|c| c.pdf && c.part > 0.0);
            if fixes + MIN_ELASTIQUE * elastiques.count() as f32 <= utile {
                break;
            }
        }
        let parts: f32 = livre
            .colonnes
            .iter()
            .filter(|c| c.pdf)
            .map(|c| c.part)
            .sum();
        let reste = (utile - largeurs.iter().sum::<f32>()).max(0.0);
        let mut x = MARGE;
        self.colonnes = livre
            .colonnes
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let l = if c.pdf && c.part > 0.0 {
                    reste * c.part / parts
                } else {
                    largeurs[i]
                };
                let place = (x, l);
                x += l;
                place
            })
            .collect();
    }

    /// En-tête répété sur chaque page : dossier à gauche, livre à droite,
    /// exercice et période, puis les titres des colonnes.
    fn composer_entete(&mut self) {
        let (p, e) = (self.polices, self.edition);
        let utile = self.largeur - 2.0 * MARGE;
        let droite = self.largeur - MARGE;
        let mut traces = Vec::new();
        let mut bloc = |police: &Police,
                        gras,
                        taille: f32,
                        gris,
                        x,
                        largeur,
                        a_droite,
                        y: &mut f32,
                        texte: &str| {
            if texte.trim().is_empty() {
                return;
            }
            for ligne in police.couper(texte, taille, largeur) {
                let x = if a_droite {
                    x + largeur - police.largeur(&ligne, taille)
                } else {
                    x
                };
                traces.push(Trace::Texte {
                    gras,
                    taille,
                    gris,
                    x,
                    base: *y + taille,
                    texte: ligne,
                });
                *y += taille * 1.35;
            }
        };
        let gauche = utile * 0.6;
        let mut y = MARGE;
        let d = &e.dossier;
        bloc(
            &p.gras,
            true,
            12.0,
            false,
            MARGE,
            gauche,
            false,
            &mut y,
            &d.raison_sociale,
        );
        bloc(
            &p.texte, false, 8.0, true, MARGE, gauche, false, &mut y, &d.adresse,
        );
        for (libelle, valeur) in [
            ("Immatriculation", &d.immatriculation),
            ("Numéro fiscal", &d.numero_fiscal),
        ] {
            if !valeur.trim().is_empty() {
                let texte = format!("{libelle} : {valeur}");
                bloc(
                    &p.texte, false, 8.0, true, MARGE, gauche, false, &mut y, &texte,
                );
            }
        }
        let (x, l) = (MARGE + gauche + 10.0, utile - gauche - 10.0);
        let mut yd = MARGE;
        bloc(
            &p.gras,
            true,
            14.0,
            false,
            x,
            l,
            true,
            &mut yd,
            &self.livre.titre,
        );
        let numero = format!("Édition n° {} du {}", e.numero, date(e.date));
        bloc(&p.texte, false, 8.0, true, x, l, true, &mut yd, &numero);
        bloc(
            &p.gras,
            true,
            9.0,
            false,
            x,
            l,
            true,
            &mut yd,
            e.etat(self.livre.debut),
        );
        y = y.max(yd) + 6.0;
        let periode = format!(
            "Exercice {} (du {} au {}) · période du {} au {} · montants en {}",
            e.exercice.code(),
            date(e.exercice.debut()),
            date(e.exercice.fin()),
            date(self.livre.debut),
            date(e.fin),
            e.monnaie.symbole(),
        );
        bloc(
            &p.texte, false, 8.0, false, MARGE, utile, false, &mut y, &periode,
        );
        y += 4.0;
        traces.push(Trace::Filet {
            x1: MARGE,
            x2: droite,
            y,
            encre: true,
        });
        y += 8.0;

        let titres: Vec<Bloc> = self
            .livre
            .colonnes
            .iter()
            .zip(&self.colonnes)
            .filter(|(c, _)| c.pdf)
            .map(|(c, &(x, largeur))| Bloc {
                x,
                largeur,
                a_droite: matches!(c.genre, Genre::Montant | Genre::Solde),
                gras: true,
                lignes: p.gras.couper(c.titre, self.taille, largeur - 2.0 * CELLULE),
            })
            .collect();
        let lignes = titres.iter().map(|b| b.lignes.len()).max().unwrap_or(1);
        let h = self.hauteur_de(lignes);
        traces.push(Trace::Aplat {
            x: MARGE,
            y,
            l: utile,
            h,
        });
        self.poser(&mut traces, &titres, y, 0, lignes);
        y += h;
        traces.push(Trace::Filet {
            x1: MARGE,
            x2: droite,
            y,
            encre: true,
        });
        self.entete = traces;
        self.haut_corps = y;
    }

    fn poser(&self, traces: &mut Vec<Trace>, blocs: &[Bloc], y: f32, debut: usize, nombre: usize) {
        for b in blocs {
            let police = if b.gras {
                &self.polices.gras
            } else {
                &self.polices.texte
            };
            for (k, texte) in b.lignes.iter().skip(debut).take(nombre).enumerate() {
                if texte.is_empty() {
                    continue;
                }
                let x = if b.a_droite {
                    b.x + b.largeur - CELLULE - police.largeur(texte, self.taille)
                } else {
                    b.x + CELLULE
                };
                traces.push(Trace::Texte {
                    gras: b.gras,
                    taille: self.taille,
                    gris: false,
                    x,
                    base: y + 2.0 + self.taille + k as f32 * self.interligne(),
                    texte: texte.clone(),
                });
            }
        }
    }

    fn blocs_de_total(&self, total: &Total, libelle: &str) -> Vec<Bloc> {
        let premier = total
            .montants
            .iter()
            .map(|(i, _)| self.colonnes[*i].0)
            .fold(self.largeur - MARGE, f32::min);
        let largeur = premier - MARGE;
        let mut blocs = vec![Bloc {
            x: MARGE,
            largeur,
            a_droite: false,
            gras: true,
            lignes: self
                .polices
                .gras
                .couper(libelle, self.taille, largeur - 2.0 * CELLULE),
        }];
        blocs.extend(total.montants.iter().map(|(i, v)| Bloc {
            x: self.colonnes[*i].0,
            largeur: self.colonnes[*i].1,
            a_droite: true,
            gras: true,
            lignes: vec![montant(*v, self.livre.colonnes[*i].genre)],
        }));
        blocs
    }

    fn blocs(&self, rangee: usize) -> Vec<Bloc> {
        match &self.livre.rangees[rangee].corps {
            Corps::Titre(texte) => {
                let largeur = self.largeur - 2.0 * MARGE;
                vec![Bloc {
                    x: MARGE,
                    largeur,
                    a_droite: false,
                    gras: true,
                    lignes: self
                        .polices
                        .gras
                        .couper(texte, self.taille, largeur - 2.0 * CELLULE),
                }]
            }
            Corps::Total(t) => self.blocs_de_total(t, &t.libelle),
            Corps::Detail(cellules) => cellules
                .iter()
                .zip(&self.livre.colonnes)
                .zip(&self.colonnes)
                .filter(|((_, c), _)| c.pdf)
                .map(|((v, c), &(x, largeur))| {
                    let texte = cellule(v, c.genre);
                    let a_droite = matches!(c.genre, Genre::Montant | Genre::Solde);
                    // Un montant ne se coupe jamais : sa colonne est à sa taille.
                    let lignes = if a_droite {
                        vec![texte]
                    } else {
                        self.polices
                            .texte
                            .couper(&texte, self.taille, largeur - 2.0 * CELLULE)
                    };
                    Bloc {
                        x,
                        largeur,
                        a_droite,
                        gras: false,
                        lignes,
                    }
                })
                .collect(),
        }
    }

    /// Le report rappelle le compte en abrégé : son intitulé entier est à son
    /// titre, et un report ne doit pas remplir la page.
    fn libelle_report(report: &Total) -> String {
        if report.libelle.is_empty() {
            return "Report".into();
        }
        let libelle = &report.libelle;
        if libelle.chars().count() <= MAX_REPORT {
            format!("Report, {libelle}")
        } else {
            let debut: String = libelle.chars().take(MAX_REPORT).collect();
            format!("Report, {debut}… (suite)")
        }
    }

    /// Ordonnée que le corps d'une page ne dépasse pas.
    pub fn bas_corps(&self) -> f32 {
        self.hauteur - MARGE - H_PIED
    }

    fn decouper(&mut self) {
        let dispo = self.bas_corps() - self.haut_corps;
        // Un titre et la ligne qui le suit, reports compris, tiennent sur une page.
        let demi = (dispo - 3.0 * self.hauteur_de(3)) / 2.0;
        let max_lignes = ((demi - 5.0) / self.interligne()).floor().max(1.0) as usize;
        let mut ligne_report = self.hauteur_de(1);
        let mut hauteurs = Vec::new();
        let mut debut_groupe = 0;
        let mut hauteur_groupe = 0.0;
        for (i, r) in self.livre.rangees.iter().enumerate() {
            let lignes = self
                .blocs(i)
                .iter()
                .map(|b| b.lignes.len())
                .max()
                .unwrap_or(1);
            if let Some(report) = &r.report {
                let blocs = self.blocs_de_total(report, &Self::libelle_report(report));
                ligne_report = ligne_report.max(self.hauteur_de(blocs[0].lignes.len()));
            }
            for debut in (0..lignes).step_by(max_lignes) {
                let n = max_lignes.min(lignes - debut);
                self.tranches.push(Tranche {
                    rangee: i,
                    debut,
                    lignes: n,
                });
                hauteur_groupe += self.hauteur_de(n);
                // Seule la fin d'un titre attend la première tranche de la
                // ligne suivante.
                if !matches!(r.corps, Corps::Titre(_)) || debut + n < lignes {
                    self.groupes.push(debut_groupe..self.tranches.len());
                    hauteurs.push(hauteur_groupe);
                    debut_groupe = self.tranches.len();
                    hauteur_groupe = 0.0;
                }
            }
        }
        if debut_groupe < self.tranches.len() {
            self.groupes.push(debut_groupe..self.tranches.len());
            hauteurs.push(hauteur_groupe);
        }
        self.pages = paginer(
            &hauteurs,
            &Gabarit {
                premiere: dispo,
                suivantes: dispo,
                ligne_report,
                bloc_final: 0.0,
                avec_report: true,
            },
        );
    }

    fn poser_report(&self, traces: &mut Vec<Trace>, report: &Total, libelle: &str, y: f32) -> f32 {
        let blocs = self.blocs_de_total(report, libelle);
        let lignes = blocs[0].lignes.len();
        let h = self.hauteur_de(lignes);
        self.poser(traces, &blocs, y, 0, lignes);
        traces.push(Trace::Filet {
            x1: MARGE,
            x2: self.largeur - MARGE,
            y: y + h,
            encre: false,
        });
        h
    }

    /// Tracés de la page `k`, comptée de zéro.
    pub fn page(&self, k: usize) -> Vec<Trace> {
        let mut traces = self.entete.clone();
        let mut y = self.haut_corps;
        let page = &self.pages[k];
        let report_de = |groupe: usize| {
            let tranche = &self.tranches[self.groupes.get(groupe)?.start];
            let mut rangee = tranche.rangee;
            // Les montants d'une ligne coupée sont déjà imprimés avec sa
            // première tranche : le report les compte.
            let corps = &self.livre.rangees[rangee].corps;
            if tranche.debut > 0 && matches!(corps, Corps::Detail(_)) {
                rangee += 1;
            }
            self.livre.rangees.get(rangee)?.report.as_ref()
        };
        if k > 0
            && let Some(report) = report_de(page.lignes.start)
        {
            y += self.poser_report(&mut traces, report, &Self::libelle_report(report), y);
        }
        for groupe in &self.groupes[page.lignes.clone()] {
            for t in &self.tranches[groupe.clone()] {
                let h = self.hauteur_de(t.lignes);
                let corps = &self.livre.rangees[t.rangee].corps;
                if matches!(corps, Corps::Total(_)) {
                    traces.push(Trace::Filet {
                        x1: MARGE,
                        x2: self.largeur - MARGE,
                        y,
                        encre: true,
                    });
                }
                self.poser(&mut traces, &self.blocs(t.rangee), y, t.debut, t.lignes);
                y += h;
                if !matches!(corps, Corps::Titre(_)) {
                    traces.push(Trace::Filet {
                        x1: MARGE,
                        x2: self.largeur - MARGE,
                        y,
                        encre: false,
                    });
                }
            }
        }
        if k + 1 < self.pages.len()
            && let Some(report) = report_de(page.lignes.end)
        {
            self.poser_report(&mut traces, report, "À reporter", y);
        }
        self.pied(&mut traces, k);
        traces
    }

    fn pied(&self, traces: &mut Vec<Trace>, k: usize) {
        let p = self.polices;
        let haut = self.hauteur - MARGE - H_PIED + 6.0;
        traces.push(Trace::Filet {
            x1: MARGE,
            x2: self.largeur - MARGE,
            y: haut,
            encre: false,
        });
        let mut ecrire = |x, base, taille, texte: String| {
            traces.push(Trace::Texte {
                gras: false,
                taille,
                gris: true,
                x,
                base,
                texte,
            });
        };
        ecrire(MARGE, haut + 11.0, 7.5, MENTION_COMPTABLE.into());
        ecrire(
            MARGE,
            haut + 21.0,
            7.0,
            format!("Empreinte de l'édition : {}", self.empreinte),
        );
        let numero = format!("{} / {}", k + 1, self.pages.len());
        let x = self.largeur - MARGE - p.texte.largeur(&numero, 7.5);
        ecrire(x, haut + 11.0, 7.5, numero);
    }
}

fn couleur(c: [u8; 3]) -> rgb::Color {
    rgb::Color::new(c[0], c[1], c[2])
}

fn remplissage(c: [u8; 3]) -> Fill {
    Fill {
        paint: couleur(c).into(),
        ..Default::default()
    }
}

fn tracer(s: &mut Surface, polices: &Polices, trace: &Trace) {
    match trace {
        Trace::Texte {
            gras,
            taille,
            gris,
            x,
            base,
            texte,
        } => {
            let police = if *gras { &polices.gras } else { &polices.texte };
            s.set_stroke(None);
            s.set_fill(Some(remplissage(if *gris { SECONDAIRE } else { ENCRE })));
            let police = police.pour(texte);
            let (glyphes, _) = police.faconner(texte);
            s.draw_glyphs(
                Point::from_xy(*x, *base),
                &glyphes,
                police.font.clone(),
                texte,
                *taille,
                false,
            );
        }
        Trace::Aplat { x, y, l, h } => {
            let mut pb = PathBuilder::new();
            if let Some(rect) = Rect::from_xywh(*x, *y, *l, *h) {
                pb.push_rect(rect);
            }
            if let Some(chemin) = pb.finish() {
                s.set_stroke(None);
                s.set_fill(Some(remplissage(FOND)));
                s.draw_path(&chemin);
            }
        }
        Trace::Filet { x1, x2, y, encre } => {
            let mut pb = PathBuilder::new();
            pb.move_to(*x1, *y);
            pb.line_to(*x2, *y);
            if let Some(chemin) = pb.finish() {
                s.set_fill(None);
                s.set_stroke(Some(Stroke {
                    paint: couleur(if *encre { ENCRE } else { BORDURE }).into(),
                    width: 0.75,
                    ..Default::default()
                }));
                s.draw_path(&chemin);
                s.set_stroke(None);
            }
        }
    }
}

/// Octets du PDF. Sans date ni hasard : la même demande redonne les mêmes octets.
pub fn pdf(livre: &Livre, edition: &Edition, polices: &Polices) -> Result<Vec<u8>, Erreur> {
    let m = MiseEnPage::nouvelle(livre, edition, polices);
    let mut document = Document::new();
    document.set_metadata(
        Metadata::new()
            .title(format!("{} n° {}", livre.titre, edition.numero))
            .language("fr".into()),
    );
    for k in 0..m.nombre_de_pages() {
        let reglages = PageSettings::from_wh(m.largeur, m.hauteur)
            .ok_or_else(|| Erreur::Fichier("format de page invalide".into()))?;
        let mut page = document.start_page_with(reglages);
        let mut surface = page.surface();
        for trace in m.page(k) {
            if let Trace::Texte { gras, texte, .. } = &trace {
                let police = if *gras { &polices.gras } else { &polices.texte };
                let absents = police.sans_dessin(texte);
                if !absents.is_empty() {
                    return Err(Erreur::Caracteres(absents));
                }
            }
            tracer(&mut surface, polices, &trace);
        }
        surface.finish();
        page.finish();
    }
    document
        .finish()
        .map_err(|e| Erreur::Fichier(format!("{e:?}")))
}
