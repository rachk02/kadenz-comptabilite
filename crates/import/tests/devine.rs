//! La devinette ne laisse passer aucune lecture douteuse.

use compta_domaine::Montant;
use compta_import::{Choix, ColonnesMontant, analyser};

fn soldes(o: i64, c: i64) -> Option<(Montant, Montant)> {
    Some((Montant::new(o), Montant::new(c)))
}

fn montants(a: &compta_import::Analyse) -> Vec<i64> {
    a.lignes.iter().map(|l| l.montant.unites()).collect()
}

#[test]
fn un_releve_clair_se_lit_sans_question() {
    let texte = "Date;Libellé;Référence;Débit;Crédit;Solde\n\
        20/03/2027;Virement « école » n°7;V1;;150\u{a0}000;150000\n\
        21/03/2027;Frais, à l'œuvre;F2;200;;149800\n";
    let a = analyser(texte.as_bytes(), &Choix::default(), soldes(0, 149_800)).unwrap();
    assert!(a.doutes.is_empty(), "{:?}", a.doutes);
    assert_eq!(a.nom_date(), "JJ/MM/AAAA");
    assert_eq!(a.format.separateur, b';');
    assert_eq!(a.format.reference.as_deref(), Some("Référence"));
    assert_eq!(montants(&a), [150_000, -200]);
    assert_eq!(a.releve().unwrap().lignes.len(), 2);
}

#[test]
fn des_dates_ambigues_ne_s_importent_pas_sans_reponse() {
    let texte = "Date,Libellé,Montant\n05/03/2027,Virement,1000\n06/04/2027,Frais,-200\n";
    let mut choix = Choix::default();
    let a = analyser(texte.as_bytes(), &choix, soldes(0, 800)).unwrap();
    assert_eq!(a.format.separateur, b',');
    assert_eq!(a.doutes.len(), 1, "{:?}", a.doutes);
    assert!(a.releve().is_err());
    choix.completer(&a.doutes[0].reponses[1].1);
    let a = analyser(texte.as_bytes(), &choix, soldes(0, 800)).unwrap();
    assert!(a.doutes.is_empty());
    assert_eq!(a.lignes[0].date.to_string(), "2027-05-03");
    assert!(a.releve().is_ok());
    // Jour et mois égaux : les deux lectures disent la même chose.
    let egales = "Date;Libellé;Montant\n03/03/2027;Virement;1000\n";
    let a = analyser(egales.as_bytes(), &Choix::default(), soldes(0, 1000)).unwrap();
    assert!(a.doutes.is_empty());
}

#[test]
fn le_sens_se_verifie_par_les_soldes_et_se_demande_sinon() {
    let texte = "Date;Libellé;Montant\n20/03/2027;Retrait;500\n21/03/2027;Dépôt;-800\n";
    // Sens déduit inversé : montré tel, mais à confirmer (soldes intervertis ?).
    let a = analyser(texte.as_bytes(), &Choix::default(), soldes(1000, 1300)).unwrap();
    assert_eq!(a.doutes.len(), 1);
    assert!(a.releve().is_err());
    let a = analyser(
        texte.as_bytes(),
        &a.doutes[0].reponses[0].1,
        soldes(1000, 1300),
    )
    .unwrap();
    assert_eq!(montants(&a), [-500, 800]);
    assert!(matches!(
        a.format.montant,
        ColonnesMontant::Signe { inverse: true, .. }
    ));
    assert!(a.releve().is_ok());
    // Somme nulle : les deux sens concordent, la question se pose.
    let nul = "Date;Libellé;Montant\n20/03/2027;Aller;500\n21/03/2027;Retour;-500\n";
    let a = analyser(nul.as_bytes(), &Choix::default(), soldes(100, 100)).unwrap();
    assert_eq!(a.doutes.len(), 1);
    assert!(a.releve().is_err());
    // Sans soldes, rien ne s'importe.
    let a = analyser(texte.as_bytes(), &Choix::default(), None).unwrap();
    assert!(a.releve().is_err());
}

#[test]
fn deux_colonnes_de_date_ou_de_montant_se_demandent() {
    let texte = "Date opération;Date de valeur;Libellé;Montant;Montant TTC\n\
        20/03/2027;21/03/2027;Virement;1000;1180\n";
    let a = analyser(texte.as_bytes(), &Choix::default(), None).unwrap();
    assert_eq!(a.doutes.len(), 2, "{:?}", a.doutes);
    assert_eq!(a.format.date, "Date opération");
}

#[test]
fn des_colonnes_debit_credit_a_l_envers_se_demandent() {
    let texte = "Date;Libellé;Débit;Crédit\n20/03/2027;Dépôt;1000;\n";
    let a = analyser(texte.as_bytes(), &Choix::default(), soldes(0, 1000)).unwrap();
    assert_eq!(a.doutes.len(), 1);
    assert!(a.releve().is_err());
    let a = analyser(
        texte.as_bytes(),
        &a.doutes[0].reponses[0].1,
        soldes(0, 1000),
    )
    .unwrap();
    assert_eq!(montants(&a), [1000]);
    assert!(a.releve().is_ok());
}

#[test]
fn un_separateur_decimal_ne_change_jamais_un_montant_en_silence() {
    for faux in ["1.500", "1,500", "1 500,50", "12.5", "1.500,00"] {
        let texte = format!("Date;Libellé;Montant\n20/03/2027;Virement;{faux}\n");
        let a = analyser(texte.as_bytes(), &Choix::default(), soldes(0, 1500)).unwrap();
        assert!(a.releve().is_err(), "{faux}");
    }
}

#[test]
fn un_classeur_excel_se_lit_comme_un_csv() {
    use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
    let mut classeur = Workbook::new();
    let feuille = classeur.add_worksheet();
    let date = Format::new().set_num_format("dd/mm/yyyy");
    for (i, titre) in ["Date", "Libellé", "Montant"].into_iter().enumerate() {
        feuille.write(0, i as u16, titre).unwrap();
    }
    let jour = ExcelDateTime::from_ymd(2027, 3, 5).unwrap();
    feuille.write_with_format(1, 0, &jour, &date).unwrap();
    feuille.write(1, 1, "Règlement à l'œuvre").unwrap();
    feuille.write(1, 2, 150_000).unwrap();
    let octets = classeur.save_to_buffer().unwrap();
    let a = analyser(&octets, &Choix::default(), soldes(0, 150_000)).unwrap();
    assert!(a.classeur && a.doutes.is_empty(), "{:?}", a.refus);
    let releve = a.releve().unwrap();
    assert_eq!(releve.lignes[0].date.to_string(), "2027-03-05");
    assert_eq!(releve.lignes[0].montant.unites(), 150_000);
    // Un montant à décimales est refusé, jamais arrondi.
    let feuille = classeur.worksheet_from_index(0).unwrap();
    feuille.write(1, 2, 150_000.5).unwrap();
    let octets = classeur.save_to_buffer().unwrap();
    let a = analyser(&octets, &Choix::default(), soldes(0, 150_000)).unwrap();
    assert!(a.releve().is_err());
}

#[test]
fn somme_nulle_en_debit_credit_et_colonnes_du_meme_nom() {
    let nul = "Date;Libellé;Montant débit;Montant crédit\n20/03/2027;Aller;500;\n21/03/2027;Retour;;500\n";
    let a = analyser(nul.as_bytes(), &Choix::default(), soldes(100, 100)).unwrap();
    assert_eq!(a.doutes.len(), 1, "{:?}", a.doutes);
    assert!(a.releve().is_err());
    let a = analyser(nul.as_bytes(), &a.doutes[0].reponses[0].1, soldes(100, 100)).unwrap();
    assert!(a.releve().is_ok());
    let double = "Date;Libellé;Montant;Montant\n20/03/2027;Virement;500;900\n";
    let a = analyser(double.as_bytes(), &Choix::default(), soldes(0, 500)).unwrap();
    assert!(a.releve().is_err());
}

#[test]
fn un_reglage_retenu_confirme_par_le_fichier_ne_redemande_rien() {
    let texte = "Date;Libellé;Montant\n20/03/2027;Retrait;500\n21/03/2027;Dépôt;-800\n";
    let a = analyser(texte.as_bytes(), &Choix::default(), soldes(1000, 1300)).unwrap();
    let a = analyser(
        texte.as_bytes(),
        &a.doutes[0].reponses[0].1,
        soldes(1000, 1300),
    )
    .unwrap();
    let mut choix = Choix::de(&a.format);
    let a = analyser(texte.as_bytes(), &choix, soldes(1000, 1300)).unwrap();
    assert!(a.retenu && a.doutes.is_empty(), "{:?}", a.doutes);
    assert!(a.releve().is_ok());
    // Somme nulle : le réglage ne confirme rien, une réponse explicite lève le doute.
    let nul = "Date;Libellé;Montant\n20/03/2027;Aller;500\n21/03/2027;Retour;-500\n";
    let a = analyser(nul.as_bytes(), &choix, soldes(100, 100)).unwrap();
    assert!(a.releve().is_err());
    choix.completer(&a.doutes[0].reponses[0].1);
    let a = analyser(nul.as_bytes(), &choix, soldes(100, 100)).unwrap();
    assert!(a.releve().is_ok(), "{:?}", a.doutes);
    // Autres colonnes : le réglage est écarté en entier, et dit.
    let autre = "Date;Description;Amount\n20/03/2027;Deposit;500\n";
    let a = analyser(autre.as_bytes(), &choix, soldes(0, 500)).unwrap();
    assert!(a.ecarte && !a.retenu);
}
