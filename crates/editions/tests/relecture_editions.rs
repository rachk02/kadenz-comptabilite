//! Relecture contradictoire des livres (J6). Chaque essai dit ce qui est
//! attendu ; il échoue tant que le défaut est là.

mod commun;

use commun::{Jeu, compte, jour};
use compta_domaine::Sens::{Credit, Debit};
use compta_domaine::livres::{Balance, BalanceGenerale, grand_livre as calculer};
use compta_domaine::{Montant, livres};
use compta_editions::excel::xlsx;
use compta_editions::pdf::{MARGE, MiseEnPage, Trace};
use compta_editions::tableur::csv;
use compta_editions::texte::Polices;
use compta_editions::{MENTION_COMPTABLE, balance, grand_livre, livre_journal};

#[test]
fn long_intitule_le_report_du_grand_livre_reste_dans_la_page() {
    let polices = Polices::embarquees();
    let mut fautes = Vec::new();
    for repetitions in [20, 60, 150, 400] {
        let mut jeu = Jeu::nouveau();
        jeu.ventes(40);
        jeu.intitules.insert(
            compte("411100"),
            "client très détaillé ".repeat(repetitions).trim().into(),
        );
        let edition = jeu.edition();
        let comptes = calculer(&jeu.ecritures).unwrap();
        let livre = grand_livre(&edition, &Balance::default(), &comptes).unwrap();
        let mise = MiseEnPage::nouvelle(&livre, &edition, &polices);
        // Ligne de corps la plus basse, toutes pages confondues.
        let mut plus_bas = 0.0_f32;
        for k in 0..mise.nombre_de_pages() {
            for t in mise.page(k) {
                if let Trace::Texte { base, texte, .. } = t {
                    let pied = texte.starts_with(MENTION_COMPTABLE)
                        || texte.starts_with("Empreinte")
                        || texte == format!("{} / {}", k + 1, mise.nombre_de_pages());
                    if !pied {
                        plus_bas = plus_bas.max(base);
                    }
                }
            }
        }
        println!(
            "intitulé de {} caractères : {} pages, texte jusqu'à {plus_bas}, bas du corps {}, \
             feuille {}",
            repetitions * 22,
            mise.nombre_de_pages(),
            mise.bas_corps(),
            mise.hauteur,
        );
        if plus_bas > mise.bas_corps() {
            fautes.push((repetitions * 22, plus_bas));
        }
    }
    assert!(
        fautes.is_empty(),
        "hors du corps (marge {MARGE}) : {fautes:?}"
    );
}

const ENORME: i64 = 6_000_000_000_000_000_000;

/// Deux pièces énormes puis la correction en négatif de la première : le total
/// final tient, le domaine le calcule.
fn jeu_extreme() -> Jeu {
    let mut jeu = Jeu::nouveau();
    for piece in ["A", "B"] {
        jeu.ecrire(
            "OD",
            jour(2027, 1, 5),
            piece,
            "Saisie extrême",
            &[("521000", Debit, ENORME), ("701100", Credit, ENORME)],
        );
    }
    jeu.corriger(0);
    jeu
}

#[test]
fn montants_extremes_le_journal_s_edite_quand_son_total_tient() {
    let jeu = jeu_extreme();
    assert!(livres::totaux_journal(&jeu.ecritures).is_ok());
    let r = livre_journal(&jeu.edition(), "Livre-journal", &jeu.ecritures);
    assert!(r.is_ok(), "{:?}", r.err());
}

#[test]
fn montants_extremes_la_balance_s_edite_quand_ses_totaux_tiennent() {
    let jeu = Jeu::nouveau();
    // Deux comptes mouvementés, et un troisième qui ne porte que la correction.
    let mut mouvements = Balance::default();
    for (n, m) in [("101000", ENORME), ("201000", ENORME), ("301000", -ENORME)] {
        let c = mouvements.0.entry(compte(n)).or_default();
        c.debit = Montant::new(m);
        c.credit = Montant::new(m);
    }
    let generale = BalanceGenerale::nouvelle(&Balance::default(), &mouvements).unwrap();
    assert!(generale.totaux().is_ok());
    let r = balance(&jeu.edition(), "Balance générale", &generale);
    assert!(r.is_ok(), "{:?}", r.err());
}

#[test]
fn csv_aucune_formule_derriere_un_saut_de_ligne() {
    // Le domaine refuse les contrôles dans une écriture, mais l'adresse de la
    // fiche est conservée telle quelle (stockage, dossier.rs).
    let jeu = Jeu::nouveau();
    let mut edition = jeu.edition();
    edition.dossier.adresse = "\n=HYPERLINK(\"x\")".into();
    let livre = livre_journal(&edition, "Livre-journal", &jeu.ecritures).unwrap();
    let texte = String::from_utf8(csv(&livre, &edition).unwrap()).unwrap();
    assert!(!texte.contains(";\"\n="), "champ commençant par LF puis =");
}

#[test]
fn excel_un_tres_long_libelle_n_empeche_pas_l_export() {
    let mut jeu = Jeu::nouveau();
    jeu.vente(jour(2027, 1, 5), "P", &"é".repeat(40_000), 100);
    let edition = jeu.edition();
    let livre = livre_journal(&edition, "Livre-journal", &jeu.ecritures).unwrap();
    let r = xlsx(&livre, &edition);
    assert!(r.is_ok(), "{:?}", r.err());
}

#[test]
fn pdf_chaque_caractere_imprime_a_un_glyphe() {
    let polices = Polices::embarquees();
    let mut jeu = Jeu::nouveau();
    // Lettres du mooré et du dioula, espace fine, franc.
    jeu.vente(
        jour(2027, 1, 5),
        "FA-001",
        "Ɛ ɛ Ɔ ɔ Ɲ ɲ Ŋ ŋ Ʋ ʋ Ɩ ɩ 1\u{202f}000 ₣",
        100,
    );
    let edition = jeu.edition();
    let livre = livre_journal(&edition, "Livre-journal", &jeu.ecritures).unwrap();
    let mise = MiseEnPage::nouvelle(&livre, &edition, &polices);
    let mut absents = Vec::new();
    for t in mise.page(0) {
        if let Trace::Texte { gras, texte, .. } = t {
            let p = if gras { &polices.gras } else { &polices.texte };
            absents.extend(texte.chars().filter(|c| !p.couvre(*c)));
        }
    }
    absents.sort_unstable();
    absents.dedup();
    assert!(absents.is_empty(), "sans glyphe : {absents:?}");
}

#[test]
fn pdf_montants_au_maximum_sans_chevauchement() {
    let polices = Polices::embarquees();
    let jeu = Jeu::nouveau();
    let mut ouverture = Balance::default();
    ouverture.0.entry(compte("101000")).or_default().credit = Montant::new(i64::MAX);
    ouverture.0.entry(compte("521000")).or_default().debit = Montant::new(i64::MAX);
    let edition = jeu.edition();
    let generale = BalanceGenerale::nouvelle(&ouverture, &Balance::default()).unwrap();
    for livre in [
        balance(&edition, "Balance générale", &generale).unwrap(),
        grand_livre(&edition, &ouverture, &Default::default()).unwrap(),
    ] {
        let mise = MiseEnPage::nouvelle(&livre, &edition, &polices);
        let mut lignes = std::collections::BTreeMap::<i32, Vec<(f32, f32)>>::new();
        for t in mise.page(0) {
            if let Trace::Texte {
                gras,
                taille,
                x,
                base,
                texte,
                ..
            } = t
            {
                let p = if gras { &polices.gras } else { &polices.texte };
                let fin = x + p.largeur(&texte, taille);
                assert!(x >= MARGE - 0.01 && fin <= mise.largeur - MARGE + 0.01);
                lignes
                    .entry((base * 10.0) as i32)
                    .or_default()
                    .push((x, fin));
            }
        }
        for mut l in lignes.into_values() {
            l.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(l.windows(2).all(|p| p[0].1 <= p[1].0 + 0.01), "{l:?}");
        }
    }
}
