//! Relecture contradictoire B : la pièce probante de l'import (article 22).

use super::*;

/// P1. Le fichier gardé est remplacé par un autre outil (déclencheur retiré
/// puis remis à l'identique) : la vérification et la relecture doivent le voir.
#[test]
fn piece_probante_alteree() {
    let mut e = Essai::neuf();
    let octets = b"fichier d'origine";
    let saisie = e.saisie("F-1", 1_000);
    e.dossier
        .importer(&e.admin, "j.csv", octets, &[saisie], &Suivi::default())
        .unwrap();
    {
        let conn = e.brute();
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'import_lot_modification'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute_batch("DROP TRIGGER import_lot_modification")
            .unwrap();
        conn.execute("UPDATE import_lot SET contenu = x'00'", [])
            .unwrap();
        conn.execute_batch(&sql).unwrap();
    }
    let empreinte = crate::empreinte_fichier(octets);
    let rendu = e.dossier.fichier_importe(&e.admin, &empreinte);
    let verifie = e.dossier.verifier(&e.admin, &Suivi::default());
    assert!(
        verifie.is_err() || rendu.is_err(),
        "pièce altérée non vue : verifier = {verifie:?}, fichier rendu = {rendu:?}"
    );
}
