//! Un PDF de 500 pages ne dépasse pas 500 Mo de mémoire (J6). Processus propre ;
//! à lancer en version publiée : `cargo test -p compta-editions --release`.

mod commun;

use compta_editions::livre_journal;
use compta_editions::pdf::{MiseEnPage, pdf};
use compta_editions::texte::Polices;

/// Pic de mémoire physique du processus, en octets.
fn pic_memoire() -> u64 {
    let commande = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    let sortie = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &commande])
        .output()
        .expect("powershell");
    String::from_utf8_lossy(&sortie.stdout)
        .trim()
        .parse()
        .expect("pic de mémoire lu")
}

#[test]
#[cfg_attr(
    any(debug_assertions, not(windows)),
    ignore = "version publiée, Windows"
)]
fn cinq_cents_pages_sous_500_mo() {
    let mut jeu = commun::Jeu::nouveau();
    jeu.ventes(5_000);
    let edition = jeu.edition();
    let polices = Polices::embarquees();
    let livre = livre_journal(&edition, "Livre-journal", &jeu.ecritures).unwrap();
    let pages = MiseEnPage::nouvelle(&livre, &edition, &polices).nombre_de_pages();
    assert!(pages >= 500, "{pages} pages");
    let debut = std::time::Instant::now();
    let octets = pdf(&livre, &edition, &polices).unwrap();
    println!("pages : PDF produit en {:?}", debut.elapsed());
    let pic = pic_memoire();
    println!(
        "{pages} pages, PDF de {} Ko, pic de {} Mo",
        octets.len() / 1024,
        pic / 1_048_576
    );
    assert!(pic < 500 * 1_048_576, "{pic} octets");
}
