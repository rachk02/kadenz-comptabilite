//! Relecture contradictoire des écrans du Suivi : lectures de relevé fausses
//! et admises sans question. Chaque essai échoue tant que le défaut est là.

use compta_domaine::Montant;
use compta_import::{Analyse, Choix, analyser};

fn soldes(o: i64, c: i64) -> Option<(Montant, Montant)> {
    Some((Montant::new(o), Montant::new(c)))
}

fn lu(a: &Analyse) -> Vec<(String, i64)> {
    a.lignes
        .iter()
        .map(|l| (l.date.to_string(), l.montant.unites()))
        .collect()
}

/// Ce que fait l'écran : le format admis est retenu pour le compte, puis repris
/// sur le fichier suivant s'il n'y a pas de refus (banque.rs, parcourir).
fn retenu(premier: &str, o: i64, c: i64, second: &str) -> Choix {
    let mut a = analyser(premier.as_bytes(), &Choix::default(), soldes(o, c)).unwrap();
    // Un sens déduit inversé se confirme : la première réponse est celle des soldes.
    if let Some(d) = a.doutes.first() {
        let reponse = d.reponses[0].1.clone();
        a = analyser(premier.as_bytes(), &reponse, soldes(o, c)).unwrap();
    }
    assert!(a.releve().is_ok(), "premier relevé : {:?}", a.doutes);
    let choix = Choix::de(&a.format);
    let b = analyser(second.as_bytes(), &choix, None).unwrap();
    assert!(
        b.refus.is_none(),
        "le réglage serait écarté : {:?}",
        b.refus
    );
    choix
}

#[test]
fn reglage_retenu_d_un_autre_format_dates_fausses_sans_question() {
    let premier = "Date opération;Libellé;Montant\n20/01/2027;Virement;1000\n";
    // Autre banque, autres colonnes, dates MM/JJ : 4 mars et 6 mai.
    let second = "Date;Description;Amount\n03/04/2027;Payment;500\n05/06/2027;Fee;-100\n";
    // Sans réglage retenu, la question est bien posée.
    let t = analyser(second.as_bytes(), &Choix::default(), soldes(1000, 1400)).unwrap();
    assert_eq!(t.doutes.len(), 1);
    let choix = retenu(premier, 0, 1000, second);
    let a = analyser(second.as_bytes(), &choix, soldes(1000, 1400)).unwrap();
    assert!(
        a.releve().is_err() || !a.doutes.is_empty(),
        "importable sans question : {:?}",
        lu(&a)
    );
}

#[test]
fn reglage_retenu_inverse_d_un_autre_format_signes_faux_sans_question() {
    // La première banque note ses entrées en négatif.
    let premier = "Date;Libellé;Montant\n20/01/2027;Virement;-1000\n";
    let second = "Date;Description;Amount\n20/03/2027;Deposit;500\n21/03/2027;Withdrawal;-500\n";
    let t = analyser(second.as_bytes(), &Choix::default(), soldes(100, 100)).unwrap();
    assert_eq!(t.doutes.len(), 1);
    let choix = retenu(premier, 0, 1000, second);
    let a = analyser(second.as_bytes(), &choix, soldes(100, 100)).unwrap();
    assert!(
        a.releve().is_err() || !a.doutes.is_empty(),
        "importable sans question : {:?}",
        lu(&a)
    );
}

#[test]
fn reglage_retenu_debit_credit_colonnes_absentes_aucune_question() {
    let premier = "Date;Libellé;Débit;Crédit\n20/01/2027;Virement;;1000\n";
    // Relevé tenu du côté de la banque, autres noms : le débit est une entrée.
    let second = "Date;Libellé;Montant débit;Montant crédit\n20/03/2027;Aller;500;\n21/03/2027;Retour;;500\n";
    let t = analyser(second.as_bytes(), &Choix::default(), soldes(100, 100)).unwrap();
    assert_eq!(t.doutes.len(), 1);
    let choix = retenu(premier, 0, 1000, second);
    let a = analyser(second.as_bytes(), &choix, soldes(100, 100)).unwrap();
    assert!(
        a.releve().is_err() || !a.doutes.is_empty(),
        "importable sans question : {:?}",
        lu(&a)
    );
}

#[test]
fn soldes_intervertis_tous_les_signes_retournes_sans_question() {
    // Ouverture 1000, clôture 1300, tapées l'une à la place de l'autre.
    let texte = "Date;Libellé;Montant\n20/03/2027;Dépôt;800\n21/03/2027;Retrait;-500\n";
    let a = analyser(texte.as_bytes(), &Choix::default(), soldes(1300, 1000)).unwrap();
    assert!(
        a.releve().is_err() || !a.doutes.is_empty(),
        "importable sans question : {:?}",
        lu(&a)
    );
}

#[test]
fn debit_credit_negatifs_signes_retournes_sans_question() {
    // Contre-passation écrite en négatif : mouvements -300, +300, +1000.
    let texte = "Date;Libellé;Débit;Crédit\n20/03/2027;Annulation d'un virement;;-300\n21/03/2027;Annulation de frais;-300;\n22/03/2027;Dépôt;;1000\n";
    let a = analyser(texte.as_bytes(), &Choix::default(), soldes(0, 1000)).unwrap();
    let montants: Vec<i64> = a.lignes.iter().map(|l| l.montant.unites()).collect();
    assert!(
        a.releve().is_err() || !a.doutes.is_empty() || montants == [-300, 300, 1000],
        "importable sans question : {montants:?}"
    );
}

#[test]
fn reglage_retenu_memes_en_tetes_dates_fausses_sans_question() {
    let premier = "Date;Libellé;Montant\n20/01/2027;Virement;1000\n";
    let second = "Date;Libellé;Montant\n03/04/2027;Virement;500\n05/06/2027;Frais;-100\n";
    let choix = retenu(premier, 0, 1000, second);
    let a = analyser(second.as_bytes(), &choix, soldes(1000, 1400)).unwrap();
    assert!(
        a.releve().is_err() || !a.doutes.is_empty(),
        "importable sans question : {:?}",
        lu(&a)
    );
}
