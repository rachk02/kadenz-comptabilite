//! Relecture contradictoire des états (angle A). Chaque essai échoue sur le code
//! actuel. Pages : numéros imprimés du texte intégral. Données fictives :
//! Voltania Génie Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{A_SAISIR, Exercices, Flux, Saisies, Soldes, Tables};

fn tables() -> Tables {
    Tables::officielles().unwrap()
}

fn soldes(lignes: &[(&str, i64)]) -> Soldes {
    assert_eq!(
        lignes.iter().map(|l| l.1).sum::<i64>(),
        0,
        "balance d'essai déséquilibrée"
    );
    lignes
        .iter()
        .map(|(n, m)| (NumeroCompte::nouveau(n).unwrap(), Montant::new(*m)))
        .collect()
}

fn saisies(lignes: &[(&str, i64)]) -> Saisies {
    let mut s: Saisies = A_SAISIR
        .iter()
        .map(|r| (r.to_string(), Montant::ZERO))
        .collect();
    for (r, m) in lignes {
        s.insert(r.to_string(), Montant::new(*m));
    }
    s
}

fn flux(n: &[(&str, i64)], n1: &[(&str, i64)], saisi: &[(&str, i64)]) -> Flux {
    let (n, n1, s) = (soldes(n), soldes(n1), saisies(saisi));
    tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: Some(&n1),
                saisies: &s,
            },
            None,
        )
        .unwrap()
}

fn montant(f: &Flux, r: &str) -> i64 {
    f.ligne(r).unwrap().montant.unwrap().unites()
}

/// `ecart` nul attendu : aucun mouvement non expliqué par la trésorerie.
fn juste(f: &Flux, lignes: &[&str]) {
    let detail: Vec<_> = lignes.iter().map(|r| (*r, montant(f, r))).collect();
    let anomalies: Vec<_> = f
        .anomalies
        .iter()
        .map(|a| (a.compte.as_str(), a.raison))
        .collect();
    assert_eq!(
        f.ecart,
        Some(Montant::ZERO),
        "lignes {detail:?}, anomalies {anomalies:?}"
    );
}

const OUVERTURE: [(&str, i64); 3] = [("1013", -2_000), ("4111", 1_000), ("5211", 1_000)];

/// P. 991, note (1) : la variation des écarts de conversion d'exploitation est
/// exclue. Créance réévaluée à la baisse, aucun encaissement.
#[test]
fn ecart_de_conversion_actif_sur_creance() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("4111", 900),
            ("4781", 100),
            ("5211", 1_000),
        ],
        &OUVERTURE,
        &[],
    );
    juste(&f, &["FA", "FD", "FE", "ZH"]);
}

/// Même règle, à la hausse : gain latent, aucun encaissement.
#[test]
fn ecart_de_conversion_passif_sur_creance() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("4111", 1_100),
            ("4791", -100),
            ("5211", 1_000),
        ],
        &OUVERTURE,
        &[],
    );
    juste(&f, &["FA", "FD", "FE", "ZH"]);
}

/// Même règle, côté dettes fournisseurs.
#[test]
fn ecart_de_conversion_sur_dette() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("4011", -1_100),
            ("4111", 1_000),
            ("4783", 100),
            ("5211", 2_000),
        ],
        &[
            ("1013", -2_000),
            ("4011", -1_000),
            ("4111", 1_000),
            ("5211", 2_000),
        ],
        &[],
    );
    juste(&f, &["FA", "FD", "FE", "ZH"]);
}

/// P. 991 : la variation des apporteurs et des créances de financement est
/// exclue. 461, 467 et 4494 le sont, pas 4493 (État, fonds de dotation à
/// recevoir).
#[test]
fn fonds_de_dotation_a_recevoir_de_l_etat() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("102", -500),
            ("4111", 1_000),
            ("4493", 500),
            ("5211", 1_000),
        ],
        &OUVERTURE,
        &[],
    );
    juste(&f, &["FD", "ZH"]);
}

/// Même règle pour les organismes internationaux (4581).
#[test]
fn fonds_de_dotation_a_recevoir_d_un_organisme() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("102", -500),
            ("4111", 1_000),
            ("4581", 500),
            ("5211", 1_000),
        ],
        &OUVERTURE,
        &[],
    );
    juste(&f, &["FD", "ZH"]);
}

/// P. 991 : « variation de créances liée aux subventions d'investissement ».
/// 4494 est exclu, pas 4582 quand il porte une subvention d'investissement.
#[test]
fn subvention_d_investissement_a_recevoir_d_un_organisme() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("141", -500),
            ("4111", 1_000),
            ("4582", 500),
            ("5211", 1_000),
        ],
        &OUVERTURE,
        &[],
    );
    juste(&f, &["FD", "ZH"]);
}

/// Dotation HAO à court terme (839, provision 4998) : ni charge décaissable ni
/// mouvement. La CAFG l'ignore, FE compte la provision comme une ressource.
#[test]
fn dotation_839_sans_mouvement_de_tresorerie() {
    let f = flux(
        &[
            ("1013", -2_000),
            ("4111", 1_000),
            ("4998", -100),
            ("5211", 1_000),
            ("839", 100),
        ],
        &OUVERTURE,
        &[],
    );
    juste(&f, &["FA", "FE", "ZH"]);
}

/// La colonne N-1 n'a aucun contrôle : ZH de N-1 peut contredire ZA de N sans
/// écart ni anomalie.
#[test]
fn colonne_precedente_fausse_non_signalee() {
    let (n, n1) = (soldes(&OUVERTURE), soldes(&OUVERTURE));
    let n2 = soldes(&OUVERTURE);
    let (s, faux) = (saisies(&[]), saisies(&[("FK", 700)]));
    let f = tables()
        .flux(
            Exercices {
                soldes: &n,
                precedents: Some(&n1),
                saisies: &s,
            },
            Some((Some(&n2), &faux)),
        )
        .unwrap();
    let zh_avant = f.ligne("ZH").unwrap().precedent;
    let za = f.ligne("ZA").unwrap().montant;
    assert!(
        // Ajusté : l'écart N-1 est rendu par `ecart_precedent`, comme celui
        // de N par `ecart` ; une anomalie désigne toujours un compte.
        zh_avant == za || f.ecart_precedent.is_some_and(|e| e != Montant::ZERO),
        "ZH N-1 {zh_avant:?}, ZA N {za:?}, écart N {:?}, rien sur N-1",
        f.ecart
    );
}

/// Modèle p. 1003 : CJ est le résultat de l'exercice. Un 131 antérieur non
/// encore affecté, présent à côté des classes 6 et 7, s'y ajoute sans anomalie.
#[test]
fn resultat_anterieur_en_131_melange_a_l_exercice() {
    let s = soldes(&[
        ("1013", -1_000),
        ("131", -200),
        ("5211", 1_500),
        ("7011", -300),
    ]);
    let t = tables();
    let b = t.bilan(&s, None).unwrap();
    let xi = t
        .compte_de_resultat(&s, None)
        .unwrap()
        .poste("XI")
        .unwrap()
        .montant;
    let cj = b.passif.poste("CJ").unwrap().montant;
    assert!(
        cj == xi || !b.anomalies.is_empty(),
        "CJ {} et XI {}, aucune anomalie",
        cj.unites(),
        xi.unites()
    );
}
