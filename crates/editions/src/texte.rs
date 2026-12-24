//! Polices, façonnage et mesure du texte, copiés de Kadenz
//! (`crates/pdf/src/texte.rs`) ; la coupure cherche ici les séparateurs d'une
//! référence avant de couper un mot.

use krilla::text::{Font, GlyphId, KrillaGlyph};

/// Une police embarquée, prête à mesurer et à tracer.
pub struct Police {
    pub(crate) font: Font,
    face: rustybuzz::Face<'static>,
    unites_par_em: f32,
    /// Inter complète (licence OFL, `polices/`) : prend la ligne entière quand
    /// la police principale n'en a pas tous les caractères (mooré, dioula...).
    secours: Option<Box<Police>>,
}

impl Police {
    fn depuis_octets(donnees: &'static [u8]) -> Police {
        let font = Font::new(donnees.into(), 0).expect("police embarquée lisible");
        let face = rustybuzz::Face::from_slice(donnees, 0).expect("police embarquée lisible");
        let unites_par_em = f32::from(face.units_per_em() as u16);
        Police {
            font,
            face,
            unites_par_em,
            secours: None,
        }
    }

    fn avec_secours(donnees: &'static [u8]) -> Police {
        let secours = Police::depuis_octets(include_bytes!("../polices/Inter-Regular.ttf"));
        Police {
            secours: Some(Box::new(secours)),
            ..Police::depuis_octets(donnees)
        }
    }

    fn a(&self, c: char) -> bool {
        self.face.glyph_index(c).is_some()
    }

    /// Police qui dessine cette ligne.
    pub(crate) fn pour(&self, texte: &str) -> &Police {
        match &self.secours {
            Some(s) if !texte.chars().all(|c| self.a(c)) && texte.chars().all(|c| s.a(c)) => s,
            _ => self,
        }
    }

    /// Caractères de la ligne qu'elle ne peut pas dessiner, sans doublon.
    pub(crate) fn sans_dessin(&self, texte: &str) -> String {
        let police = self.pour(texte);
        let mut absents: Vec<char> = texte.chars().filter(|c| !police.a(*c)).collect();
        absents.sort_unstable();
        absents.dedup();
        absents.into_iter().collect()
    }

    /// Glyphes d'une ligne (gauche à droite) et sa chasse en em.
    pub(crate) fn faconner(&self, texte: &str) -> (Vec<KrillaGlyph>, f32) {
        let mut tampon = rustybuzz::UnicodeBuffer::new();
        tampon.push_str(texte);
        tampon.set_direction(rustybuzz::Direction::LeftToRight);
        tampon.guess_segment_properties();
        let sortie = rustybuzz::shape(&self.face, &[], tampon);
        let infos = sortie.glyph_infos();
        let positions = sortie.glyph_positions();
        let upem = self.unites_par_em;
        let mut glyphes = Vec::with_capacity(infos.len());
        let mut chasse = 0.0;
        for (i, (info, pos)) in infos.iter().zip(positions).enumerate() {
            let debut = info.cluster as usize;
            let fin = infos[i + 1..]
                .iter()
                .find(|suivant| suivant.cluster != info.cluster)
                .map_or(texte.len(), |suivant| suivant.cluster as usize);
            let avance = pos.x_advance as f32 / upem;
            chasse += avance;
            glyphes.push(KrillaGlyph::new(
                GlyphId::new(info.glyph_id),
                avance,
                pos.x_offset as f32 / upem,
                pos.y_offset as f32 / upem,
                pos.y_advance as f32 / upem,
                debut..fin,
                None,
            ));
        }
        (glyphes, chasse)
    }

    /// Largeur d'un texte sur une ligne, en points.
    pub fn largeur(&self, texte: &str, taille: f32) -> f32 {
        self.pour(texte).faconner(texte).1 * taille
    }

    /// Ce caractère a-t-il un dessin, ici ou dans la police de secours ?
    pub fn couvre(&self, c: char) -> bool {
        self.a(c) || self.secours.as_ref().is_some_and(|s| s.a(c))
    }

    /// Coupe un texte en lignes d'au plus `largeur_max` points, entre deux mots ;
    /// un mot plus long que la ligne est coupé après `-`, `/`, `_` ou `.`, et
    /// au caractère seulement s'il n'en a pas. L'espace insécable ne coupe pas.
    pub fn couper(&self, texte: &str, taille: f32, largeur_max: f32) -> Vec<String> {
        let tient = |t: &str| self.largeur(t, taille) <= largeur_max;
        // Le cas courant, façonné une seule fois.
        if !texte.contains('\n') && tient(texte) {
            return vec![texte.to_owned()];
        }
        let mut lignes = Vec::new();
        let mut courante = String::new();
        for mot in texte.split([' ', '\n']).filter(|m| !m.is_empty()) {
            let essai = if courante.is_empty() {
                mot.to_string()
            } else {
                format!("{courante} {mot}")
            };
            if tient(&essai) {
                courante = essai;
                continue;
            }
            if !courante.is_empty() {
                lignes.push(std::mem::take(&mut courante));
            }
            for morceau in mot.split_inclusive(['-', '/', '_', '.']) {
                let essai = format!("{courante}{morceau}");
                if tient(&essai) {
                    courante = essai;
                    continue;
                }
                if !courante.is_empty() {
                    lignes.push(std::mem::take(&mut courante));
                }
                for c in morceau.chars() {
                    courante.push(c);
                    if courante.chars().count() > 1 && !tient(&courante) {
                        courante.pop();
                        lignes.push(std::mem::replace(&mut courante, c.to_string()));
                    }
                }
            }
        }
        if !courante.is_empty() || lignes.is_empty() {
            lignes.push(courante);
        }
        lignes
    }
}

/// ABC Diatype si le PC l'a à la compilation, sinon Inter (`build.rs`).
pub struct Polices {
    pub texte: Police,
    pub gras: Police,
}

impl Polices {
    pub fn embarquees() -> Polices {
        Polices {
            texte: Police::avec_secours(include_bytes!(concat!(env!("OUT_DIR"), "/texte.police"))),
            gras: Police::avec_secours(include_bytes!(concat!(env!("OUT_DIR"), "/gras.police"))),
        }
    }
}
