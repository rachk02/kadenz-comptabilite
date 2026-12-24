use compta_domaine::Montant;
use compta_import::{ColonnesMontant, FormatReleve, lire_releve};

fn format() -> FormatReleve {
    FormatReleve {
        separateur: b';',
        format_date: "%d/%m/%Y".into(),
        date: "Date".into(),
        libelle: "Libellé".into(),
        reference: None,
        montant: ColonnesMontant::DebitCredit {
            debit: "Débit".into(),
            credit: "Crédit".into(),
        },
    }
}

fn lire(octets: &[u8], cloture: i64) -> Result<compta_domaine::rapprochement::Releve, String> {
    lire_releve(octets, &format(), Montant::new(500), Montant::new(cloture))
        .map_err(|e| e.to_string())
}

#[test]
fn releve_en_utf8_et_en_windows_1252() {
    let texte = "Date;Libellé;Débit;Crédit\r\n\
        06/03/2027;Virement « école » n°7;;1\u{a0}000,00\r\n\
        07/03/2027;Frais;200;\r\n\
        07/03/2027;Frais;200;\r\n";
    let utf8 = lire(format!("\u{feff}{texte}").as_bytes(), 1_100).unwrap();
    assert_eq!(utf8.lignes.len(), 3);
    assert_eq!(utf8.lignes[0].montant, Montant::new(1_000));
    assert_eq!(utf8.lignes[1].montant, Montant::new(-200));
    // Les mêmes caractères en Windows-1252, un octet chacun.
    let ansi: Vec<u8> = texte.chars().map(|c| u8::try_from(c).unwrap()).collect();
    assert_eq!(lire(&ansi, 1_100).unwrap(), utf8);
    assert!(lire(&ansi, 1_000).unwrap_err().contains("clôture"));
    // Octets propres à Windows-1252 : le signe euro et « oe » lié.
    let propres = b"Date;Lib\xe9ll\xe9;D\xe9bit;Cr\xe9dit\n06/03/2027;x;;1\n";
    assert!(lire(propres, 501).is_err());
    let propres = b"Date;Libell\xe9;D\xe9bit;Cr\xe9dit\n06/03/2027;\x80 \x9cuvre;;1\n";
    assert_eq!(lire(propres, 501).unwrap().lignes[0].libelle, "€ œuvre");
}

#[test]
fn releve_abime_refuse_avec_sa_ligne() {
    for (ligne, attendu) in [
        ("31/02/2027;x;;10", "Ligne 2 : Date"),
        ("06/03/2027;x;;10,50", "Ligne 2 : Montant"),
        ("06/03/2027;x;;1.000", "Ligne 2 : Montant"),
        ("06/03/2027;x;10;10", "Ligne 2 : Débit et crédit"),
    ] {
        for fin in ["\n", "\r\n"] {
            let texte = format!("Date;Libellé;Débit;Crédit{fin}{ligne}{fin}");
            let refus = lire(texte.as_bytes(), 510).unwrap_err();
            assert!(refus.starts_with(attendu), "{refus}");
        }
    }
}
