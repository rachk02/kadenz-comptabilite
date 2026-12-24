//! Concordance des livres, texte jamais coupé, trois formats, réimpression.

mod commun;

use std::collections::BTreeMap;
use std::io::Cursor;

use calamine::{Data, Reader, Xlsx};
use commun::{Jeu, compte, jour};
use compta_domaine::livres::{Balance, BalanceGenerale, grand_livre as calculer_grand_livre};
use compta_domaine::{Montant, Sens};
use compta_editions::excel::xlsx;
use compta_editions::pdf::{MARGE, MiseEnPage, Trace, pdf};
use compta_editions::tableur::csv;
use compta_editions::texte::Polices;
use compta_editions::{
    Corps, Edition, Erreur, Livre, MENTION_COMPTABLE, Valeur, balance, empreinte, grand_livre,
    livre_journal,
};

/// Les trois livres ; `ouverture` : écritures d'à-nouveaux, hors des mouvements.
fn livres(jeu: &Jeu, edition: &Edition, ouverture: &Balance) -> [Livre; 3] {
    let comptes = calculer_grand_livre(&jeu.ecritures).unwrap();
    let mouvements = Balance::de(&jeu.ecritures).unwrap();
    let generale = BalanceGenerale::nouvelle(ouverture, &mouvements).unwrap();
    [
        livre_journal(edition, "Livre-journal", &jeu.ecritures).unwrap(),
        grand_livre(edition, ouverture, &comptes).unwrap(),
        balance(edition, "Balance générale", &generale).unwrap(),
    ]
}

/// Montants du dernier total d'un livre.
fn dernier_total(livre: &Livre) -> Vec<i128> {
    match &livre.rangees.last().unwrap().corps {
        Corps::Total(t) => t.montants.iter().map(|(_, m)| *m).collect(),
        autre => panic!("total attendu : {autre:?}"),
    }
}

fn jeux() -> Vec<(Jeu, Balance, i64)> {
    let mut simple = Jeu::nouveau();
    simple.vente(
        jour(2027, 1, 5),
        "FA-001",
        "Vente à l'Hôtel Sîndou",
        100_000,
    );
    simple.vente(jour(2027, 3, 5), "FA-002", "Câblage, façade", 250_000);

    let mut corrige = Jeu::nouveau();
    corrige.vente(jour(2027, 1, 5), "FA-001", "Saisie erronée", 900_000);
    corrige.corriger(0);
    corrige.vente(jour(2027, 1, 6), "FA-001 bis", "Saisie exacte", 90_000);

    let mut ouvert = Jeu::nouveau();
    ouvert.ventes(120);
    let mut ouverture = Balance::default();
    for (n, debit, credit) in [("521000", 500_000, 0), ("101000", 0, 500_000)] {
        let cumuls = ouverture.0.entry(compte(n)).or_default();
        cumuls.debit = Montant::new(debit);
        cumuls.credit = Montant::new(credit);
    }
    // Total des journaux attendu, calculé à part.
    let attendu = (0..120).map(|i| (100_000 + 100 * i) / 100 * 118).sum();
    vec![
        (simple, Balance::default(), 413_000),
        (corrige, Balance::default(), 106_200),
        (ouvert, ouverture, attendu),
    ]
}

#[test]
fn les_totaux_des_trois_livres_concordent() {
    for (jeu, ouverture, attendu) in jeux() {
        let edition = jeu.edition();
        let [journal, grand, balance] = livres(&jeu, &edition, &ouverture);
        let attendu = i128::from(attendu);
        assert_eq!(dernier_total(&journal), [attendu, attendu]);
        assert_eq!(dernier_total(&grand), [attendu, attendu, 0]);
        let ouvert = i128::from(ouverture.totaux().unwrap().debit.unites());
        let soldes = dernier_total(&balance);
        assert_eq!(soldes[..4], [ouvert, ouvert, attendu, attendu]);
        assert_eq!(soldes[4], soldes[5]);
    }
}

#[test]
fn un_compte_ouvert_sans_mouvement_parait_au_grand_livre() {
    let (jeu, ouverture, _) = jeux().pop().unwrap();
    let edition = jeu.edition();
    let grand = &livres(&jeu, &edition, &ouverture)[1];
    assert!(
        grand
            .rangees
            .iter()
            .any(|r| matches!(&r.corps, Corps::Titre(t) if t == "Compte 101000"))
    );
}

#[test]
fn provisoire_tant_qu_un_mois_est_ouvert_et_hors_periode_refuse() {
    let (jeu, ..) = jeux().remove(0);
    let mut edition = jeu.edition();
    assert!(edition.provisoire());
    let clos = compta_domaine::Exercice::reprendre(
        jeu.exercice.code().clone(),
        jeu.exercice.debut(),
        jeu.exercice.fin(),
        3,
    )
    .unwrap();
    edition.exercice = &clos;
    edition.fin = jour(2027, 3, 31);
    assert!(!edition.provisoire());
    edition.fin = jour(2027, 4, 1);
    assert!(edition.provisoire());
    edition.fin = jour(2027, 2, 28);
    assert_eq!(
        livre_journal(&edition, "Livre-journal", &jeu.ecritures).unwrap_err(),
        Erreur::HorsPeriode(jour(2027, 3, 5))
    );
    edition.fin = jour(2028, 1, 1);
    assert_eq!(
        livre_journal(&edition, "Livre-journal", &jeu.ecritures).unwrap_err(),
        Erreur::Periode
    );
}

/// Textes qui mettent la mise en page à l'épreuve.
fn jeu_difficile() -> (Jeu, Balance) {
    let mut jeu = Jeu::nouveau();
    let long = "Fourniture et pose d'un câble armé, œuvre achevée à Bobo-Dioulasso « zone Ouest » \
                (coût en € non repris), réception n° 12 "
        .repeat(4);
    let reference = "BC/2027/OUAGADOUGOU-SECTEUR-15/LOT-ELECTRICITE/TRANCHE-02/000000000123456789";
    jeu.ecrire(
        "OD",
        jour(2027, 2, 1),
        reference,
        long.trim(),
        &[
            ("521000", Sens::Debit, 999_999_999_999_999_999),
            ("701100", Sens::Credit, 999_999_999_999_999_999),
        ],
    );
    // Une pièce plus haute qu'une page.
    let enorme = "libellé très détaillé ".repeat(700);
    jeu.ecrire(
        "OD",
        jour(2027, 2, 2),
        "P-2",
        enorme.trim(),
        &[("521000", Sens::Debit, 1), ("701100", Sens::Credit, 1)],
    );
    jeu.ventes(150);
    // Assez de comptes pour que la balance prenne plusieurs pages.
    let mut ouverture = Balance::default();
    for i in 0..100 {
        let cumuls = ouverture
            .0
            .entry(compte(&format!("4111{i:03}")))
            .or_default();
        cumuls.debit = Montant::new(1_000);
    }
    ouverture.0.entry(compte("101000")).or_default().credit = Montant::new(100_000);
    (jeu, ouverture)
}

fn compacter(t: &str) -> String {
    t.chars().filter(|c| !matches!(c, ' ' | '\n')).collect()
}

/// Chiffres d'un montant tels qu'imprimés, sans signe ni unité.
fn chiffres(edition: &Edition, m: i128) -> String {
    let ecrit = edition
        .monnaie
        .ecrire(Montant::new(i64::try_from(m.abs()).unwrap()));
    ecrit
        .trim_end_matches("F CFA")
        .trim_end_matches('\u{a0}')
        .to_owned()
}

#[test]
fn aucun_texte_coupe_ni_chevauche() {
    let polices = Polices::embarquees();
    let (jeu, ouverture) = jeu_difficile();
    let edition = jeu.edition();
    for livre in livres(&jeu, &edition, &ouverture) {
        let mise = MiseEnPage::nouvelle(&livre, &edition, &polices);
        assert!(mise.nombre_de_pages() > 1, "{}", livre.titre);
        let mut tout = String::new();
        // Texte de chaque colonne (abscisse de départ), page après page : une
        // cellule coupée en lignes s'y retrouve d'un seul tenant.
        let mut colonnes: BTreeMap<i32, String> = BTreeMap::new();
        for k in 0..mise.nombre_de_pages() {
            let mut lignes: BTreeMap<i32, Vec<(f32, f32)>> = BTreeMap::new();
            for trace in mise.page(k) {
                let Trace::Texte {
                    gras,
                    taille,
                    x,
                    base,
                    texte,
                    ..
                } = trace
                else {
                    continue;
                };
                let police = if gras { &polices.gras } else { &polices.texte };
                let fin = x + police.largeur(&texte, taille);
                assert!(
                    x >= MARGE - 0.01 && fin <= mise.largeur - MARGE + 0.01,
                    "{texte}"
                );
                assert!(base <= mise.hauteur - MARGE + 0.01, "{texte}");
                // Sous le corps, il n'y a que le pied.
                let pied = [MENTION_COMPTABLE, "Empreinte"]
                    .iter()
                    .any(|p| texte.starts_with(p))
                    || texte.ends_with(&format!("/ {}", mise.nombre_de_pages()));
                assert!(pied || base <= mise.bas_corps(), "page {k} : {texte}");
                // Les montants sont calés à droite : repérés par leur fin.
                let montant = texte
                    .trim_end_matches([' ', 'D', 'C', '\u{a0}'])
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '-' || c == '\u{a0}');
                let repere = if montant { fin } else { x };
                colonnes
                    .entry((repere * 10.0).round() as i32)
                    .or_default()
                    .push_str(&compacter(&texte));
                lignes
                    .entry((base * 10.0) as i32)
                    .or_default()
                    .push((x, fin));
                tout.push_str(&compacter(&texte));
                tout.push('|');
            }
            for mut ligne in lignes.into_values() {
                ligne.sort_by(|a, b| a.0.total_cmp(&b.0));
                for paire in ligne.windows(2) {
                    assert!(paire[0].1 <= paire[1].0 + 0.01, "page {k} : {paire:?}");
                }
            }
        }
        // Chaque titre et chaque cellule imprimée paraît entière, dans sa
        // colonne. L'en-tête et le pied, répétés, sont retirés par page dans
        // `corps` pour qu'une cellule à cheval sur deux pages reste d'un tenant.
        let corps: Vec<String> = {
            let mut par_colonne: BTreeMap<i32, String> = BTreeMap::new();
            for k in 0..mise.nombre_de_pages() {
                for trace in mise.page(k) {
                    if let Trace::Texte {
                        gras,
                        taille,
                        x,
                        base,
                        texte,
                        ..
                    } = trace
                        && base > mise.haut_corps()
                        && base <= mise.bas_corps()
                        && !texte.starts_with("Report")
                        && texte != "À reporter"
                    {
                        let police = if gras { &polices.gras } else { &polices.texte };
                        let fin = x + police.largeur(&texte, taille);
                        let colonne = par_colonne.entry((x * 10.0).round() as i32);
                        colonne.or_default().push_str(&compacter(&texte));
                        let colonne = par_colonne.entry(-((fin * 10.0).round() as i32));
                        colonne.or_default().push_str(&compacter(&texte));
                    }
                }
            }
            par_colonne.into_values().collect()
        };
        let present = |attendu: &str| corps.iter().any(|c| c.contains(&compacter(attendu)));
        for r in &livre.rangees {
            match &r.corps {
                Corps::Titre(t) => assert!(present(t), "titre perdu : {t}"),
                Corps::Detail(cellules) => {
                    for (v, c) in cellules.iter().zip(&livre.colonnes) {
                        match v {
                            Valeur::Texte(t) if c.pdf => assert!(present(t), "perdu : {t}"),
                            Valeur::Montant(m) if c.pdf => {
                                let chiffres = chiffres(&edition, *m);
                                assert!(present(&chiffres), "montant perdu : {chiffres}");
                            }
                            _ => {}
                        }
                    }
                }
                Corps::Total(_) => {}
            }
        }
        // Chaque montant de total paraît entier, d'un seul tenant.
        for r in &livre.rangees {
            if let Corps::Total(t) = &r.corps {
                for (_, m) in &t.montants {
                    let chiffres = chiffres(&edition, *m);
                    assert!(tout.contains(&compacter(&chiffres)), "{chiffres}");
                }
            }
        }
        assert!(tout.contains(&compacter(MENTION_COMPTABLE)));
        assert!(tout.contains(&empreinte(&livre, &edition).to_string()));
    }
}

#[test]
fn les_coupures_gardent_le_texte_entier() {
    let polices = Polices::embarquees();
    for texte in [
        "Fourniture « à façade » n° 12, coût en € : œuvre achevée",
        "BC/2027/OUAGADOUGOU-SECTEUR-15/LOT_ELECTRICITE.TRANCHE-02",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZABCDEFGHIJKLMNOPQRSTUVWXYZ",
        "1\u{a0}234\u{a0}567 francs",
    ] {
        let lignes = polices.texte.couper(texte, 8.0, 60.0);
        assert!(lignes.iter().all(|l| polices.texte.largeur(l, 8.0) <= 60.0));
        assert_eq!(compacter(&lignes.concat()), compacter(texte), "{lignes:?}");
    }
    // Une référence se coupe après ses séparateurs, pas au milieu d'un mot.
    assert_eq!(
        polices
            .texte
            .couper("LOT-ELECTRICITE-02", 8.0, 70.0)
            .concat(),
        "LOT-ELECTRICITE-02"
    );
    for c in "ÀÂÇÉÈÊËÎÏÔÖÙÛÜŸŒÆàâçéèêëîïôöùûüÿœæ°€«»’·…/_".chars()
    {
        assert!(polices.texte.couvre(c) && polices.gras.couvre(c), "{c}");
    }
}

#[test]
fn la_meme_demande_redonne_les_memes_octets() {
    let polices = Polices::embarquees();
    let (jeu, ouverture, _) = jeux().pop().unwrap();
    let edition = jeu.edition();
    let premiers: Vec<_> = livres(&jeu, &edition, &ouverture)
        .iter()
        .map(|l| {
            (
                pdf(l, &edition, &polices).unwrap(),
                xlsx(l, &edition).unwrap(),
                csv(l, &edition).unwrap(),
                empreinte(l, &edition),
            )
        })
        .collect();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    for (livre, avant) in livres(&jeu, &edition, &ouverture).iter().zip(&premiers) {
        assert!(avant.0.starts_with(b"%PDF-"));
        assert_eq!(pdf(livre, &edition, &polices).unwrap(), avant.0);
        assert_eq!(xlsx(livre, &edition).unwrap(), avant.1);
        assert_eq!(csv(livre, &edition).unwrap(), avant.2);
    }
    let mut autre = edition.clone();
    autre.numero += 1;
    let [journal, ..] = livres(&jeu, &autre, &ouverture);
    assert_ne!(empreinte(&journal, &autre), premiers[0].3);
}

#[test]
fn csv_et_excel_relus() {
    let mut jeu = Jeu::nouveau();
    jeu.vente(jour(2027, 1, 5), "=1+1", "Câble ; « œuvre » €", 100_000);
    let edition = jeu.edition();
    let [journal, ..] = livres(&jeu, &edition, &Balance::default());

    let texte = String::from_utf8(csv(&journal, &edition).unwrap()).unwrap();
    assert!(texte.starts_with("\u{feff}Livre;Livre-journal\r\n"));
    assert!(texte.contains("Dossier;Voltania Génie Électrique SARL\r\n"));
    assert!(texte.contains("Édition n°;3\r\nDate d'édition;15/01/2028\r\n"));
    assert!(texte.contains(
        "05/01/2027;05/01/2027;VE;1;'=1+1;\"Câble ; « œuvre » €\";Saisie;Awa Ouédraogo;;411100;"
    ));
    assert!(texte.contains(";118000;\r\n"));
    assert!(texte.ends_with(&format!("{MENTION_COMPTABLE}\r\n")));

    let octets = xlsx(&journal, &edition).unwrap();
    let mut x: Xlsx<_> = Xlsx::new(Cursor::new(octets)).unwrap();
    let feuille = x.worksheet_range("Livre-journal").unwrap();
    let cellules: Vec<_> = feuille.used_cells().map(|(_, _, v)| v).collect();
    let contient = |t: &str| cellules.contains(&&Data::String(t.into()));
    assert!(contient("Voltania Génie Électrique SARL"));
    assert!(contient("=1+1") && contient("Câble ; « œuvre » €"));
    assert!(contient("Provisoire") && contient(MENTION_COMPTABLE));
    assert!(contient(&empreinte(&journal, &edition).to_string()));
    let nombres = cellules
        .iter()
        .filter(|v| matches!(v, Data::Float(n) if *n as i64 == 118_000))
        .count();
    assert_eq!(nombres, 3, "ligne client et les deux totaux");
}

/// Pour le contrôle à l'œil : `COMPTA_APERCUS=<dossier> cargo test -- --ignored`.
#[test]
#[ignore]
fn apercus() {
    let dossier = std::path::PathBuf::from(std::env::var("COMPTA_APERCUS").unwrap());
    let polices = Polices::embarquees();
    let (_, ouverture, _) = jeux().pop().unwrap();
    let mut jeu = Jeu::nouveau();
    jeu.ventes(20);
    jeu.corriger(0);
    let edition = jeu.edition();
    for (nom, livre) in ["journal", "grand-livre", "balance"]
        .iter()
        .zip(livres(&jeu, &edition, &ouverture))
    {
        let octets = pdf(&livre, &edition, &polices).unwrap();
        std::fs::write(dossier.join(format!("{nom}.pdf")), octets).unwrap();
    }
}

#[test]
fn le_report_compte_la_ligne_coupee_entre_deux_pages() {
    let polices = Polices::embarquees();
    let mut jeu = Jeu::nouveau();
    let enorme = "libellé très détaillé ".repeat(700);
    jeu.ecrire(
        "OD",
        jour(2027, 2, 2),
        "P-1",
        "Pièce courte",
        &[("521000", Sens::Debit, 5), ("701100", Sens::Credit, 5)],
    );
    jeu.intitules
        .insert(compte("521000"), enorme.trim().to_owned());
    let edition = jeu.edition();
    let [journal, ..] = livres(&jeu, &edition, &Balance::default());
    let mise = MiseEnPage::nouvelle(&journal, &edition, &polices);
    assert!(mise.nombre_de_pages() > 1);
    let textes: Vec<String> = mise
        .page(0)
        .into_iter()
        .filter_map(|t| match t {
            Trace::Texte { texte, .. } => Some(texte),
            _ => None,
        })
        .collect();
    let rang = textes.iter().position(|t| t == "À reporter").unwrap();
    assert_eq!(textes[rang + 1], "5", "le débit déjà imprimé est reporté");
}

#[test]
fn pdf_refuse_ce_qu_aucune_police_ne_dessine() {
    let mut jeu = Jeu::nouveau();
    jeu.vente(jour(2027, 1, 5), "FA-001", "Vente 漢", 100);
    let edition = jeu.edition();
    let [journal, ..] = livres(&jeu, &edition, &Balance::default());
    assert_eq!(
        pdf(&journal, &edition, &Polices::embarquees()).unwrap_err(),
        Erreur::Caracteres("漢".into())
    );
    assert!(xlsx(&journal, &edition).is_ok());
}

#[test]
fn la_balance_dit_des_cumuls_depuis_l_ouverture() {
    let (jeu, ouverture, _) = jeux().remove(0);
    let mut edition = jeu.edition();
    let clos = compta_domaine::Exercice::reprendre(
        jeu.exercice.code().clone(),
        jeu.exercice.debut(),
        jeu.exercice.fin(),
        3,
    )
    .unwrap();
    edition.exercice = &clos;
    edition.debut = jour(2027, 3, 1);
    edition.fin = jour(2027, 3, 31);
    let generale =
        BalanceGenerale::nouvelle(&ouverture, &Balance::de(&jeu.ecritures).unwrap()).unwrap();
    let livre = balance(&edition, "Balance générale", &generale).unwrap();
    assert_eq!(livre.debut, jour(2027, 1, 1));
    let texte = String::from_utf8(csv(&livre, &edition).unwrap()).unwrap();
    assert!(texte.contains("Période du;01/01/2027\r\nAu;31/03/2027\r\nÉtat;Définitive"));
}
