//! Lecture de l'écriture des tableaux de correspondance postes et comptes :
//! `211, 2181`, `101 à 104`, `41 (sauf 419)`, `2919 p`, `71...`,
//! `Soldes débiteurs : 52, 53`, `(-) 109`, `12 (121 ou 129)` (les deux
//! comptes nommés seulement). Tout autre texte est refusé.

use compta_domaine::Sens;

/// Un compte ou une plage, avec ses exceptions.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Element {
    debut: String,
    /// Égal à `debut` hors plage.
    fin: String,
    /// Compte partagé entre plusieurs postes (`p` dans le tableau).
    partiel: bool,
    sauf: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// `Some` : seuls les comptes dont le solde est de ce sens.
    sens: Option<Sens>,
    elements: Vec<Element>,
}

/// Un compte retenu : longueur du préfixe reconnu (le plus précis l'emporte).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prise {
    pub precision: usize,
    pub partiel: bool,
}

fn numero(texte: &str) -> Option<String> {
    let t = texte.trim();
    (t.len() >= 2 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.to_string())
}

/// Découpe aux virgules hors parenthèses.
fn morceaux(texte: &str) -> Vec<&str> {
    let (mut profondeur, mut debut, mut sortie) = (0_i32, 0, Vec::new());
    for (i, c) in texte.char_indices() {
        match c {
            '(' => profondeur += 1,
            ')' => profondeur -= 1,
            ',' if profondeur == 0 => {
                sortie.push(&texte[debut..i]);
                debut = i + 1;
            }
            _ => {}
        }
    }
    sortie.push(&texte[debut..]);
    sortie
        .into_iter()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .collect()
}

/// `13 (131 ou 139)` devient `131` et `139` ; `(-)` en tête n'est qu'un signe
/// imprimé.
fn preciser(morceau: &str) -> Vec<&str> {
    let morceau = morceau.strip_prefix("(-)").unwrap_or(morceau).trim();
    let choix = morceau.split_once('(').and_then(|(tete, reste)| {
        let (a, b) = reste.strip_suffix(')')?.split_once(" ou ")?;
        let tete = tete.trim();
        (a.starts_with(tete) && b.starts_with(tete)).then(|| vec![a, b])
    });
    choix.unwrap_or_else(|| vec![morceau])
}

fn element(texte: &str) -> Option<Element> {
    let (mut corps, sauf) = match texte.split_once('(') {
        Some((avant, apres)) => {
            let liste = apres.trim().strip_suffix(')')?.strip_prefix("sauf ")?;
            let sauf = liste
                .replace(" et ", ",")
                .split(',')
                .map(numero)
                .collect::<Option<Vec<_>>>()?;
            (avant.trim(), sauf)
        }
        None => (texte.trim(), Vec::new()),
    };
    let partiel = corps.ends_with('p');
    corps = corps
        .trim_end_matches('p')
        .trim_end_matches("...")
        .trim_end();
    let (debut, fin) = match corps.split_once(" à ") {
        Some((a, b)) => (numero(a)?, numero(b)?),
        None => (numero(corps)?, numero(corps)?),
    };
    (debut.len() == fin.len() && debut <= fin).then_some(Element {
        debut,
        fin,
        partiel,
        sauf,
    })
}

impl Selection {
    /// `None` si le texte n'est pas compris en entier.
    pub fn lire(texte: &str) -> Option<Self> {
        let (sens, liste) = match texte.split_once(':') {
            Some((titre, liste)) => {
                let sens = match titre.trim().to_lowercase().as_str() {
                    "soldes débiteurs" | "soldes debiteurs" => Sens::Debit,
                    "soldes créditeurs" | "soldes crediteurs" => Sens::Credit,
                    _ => return None,
                };
                (Some(sens), liste)
            }
            None => (None, texte),
        };
        let elements = morceaux(liste)
            .into_iter()
            .flat_map(preciser)
            .map(element)
            .collect::<Option<Vec<_>>>()?;
        Some(Selection { sens, elements })
    }

    pub fn selon_le_sens(&self) -> bool {
        self.sens.is_some()
    }

    pub fn est_vide(&self) -> bool {
        self.elements.is_empty()
    }

    /// `solde` : débit moins crédit.
    pub fn prend(&self, compte: &str, solde: i64) -> Option<Prise> {
        match self.sens {
            Some(Sens::Debit) if solde < 0 => return None,
            Some(Sens::Credit) if solde > 0 => return None,
            _ => {}
        }
        self.elements
            .iter()
            .filter(|e| {
                compte
                    .get(..e.debut.len())
                    .is_some_and(|p| *p >= *e.debut && *p <= *e.fin)
                    && !e.sauf.iter().any(|s| compte.starts_with(s.as_str()))
            })
            .map(|e| Prise {
                precision: e.debut.len(),
                partiel: e.partiel,
            })
            .max_by_key(|p| p.precision)
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    fn prend(texte: &str, compte: &str, solde: i64) -> bool {
        Selection::lire(texte)
            .expect(texte)
            .prend(compte, solde)
            .is_some()
    }

    #[test]
    fn les_formes_du_tableau() {
        assert!(prend("101 à 104", "1043", -1));
        assert!(!prend("101 à 104", "109", 1));
        assert!(prend("24 (sauf 245 et 2495)", "2441", 1));
        assert!(!prend("24 (sauf 245 et 2495)", "2451", 1));
        assert!(!prend(
            "284 (sauf 2845), 294 (sauf 2945, 2949), 2949 p,",
            "2945",
            -1
        ));
        assert!(prend("71...", "718", -1));
        assert!(prend("84, 86,88", "881", -1));
        assert!(prend("Soldes débiteurs : 52, 53", "521", 5));
        assert!(!prend("Soldes débiteurs : 52, 53", "521", -5));
        assert!(!prend("soldes créditeurs : 52, 53", "521", 5));
        let p = Selection::lire("2818p").unwrap().prend("2818", -1).unwrap();
        assert!(p.partiel);
        assert!(prend("(-) 109", "109", 1));
        assert!(prend("13 (131 ou 139)", "139", 1));
        assert!(!prend("13 (131 ou 139)", "130", 1));
    }

    #[test]
    fn un_texte_inconnu_est_refuse() {
        for t in ["12 (131 ou 139)", "(+) 109", "21x", "Soldes : 41", "4"] {
            assert!(Selection::lire(t).is_none(), "{t}");
        }
    }
}
