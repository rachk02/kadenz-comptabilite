use super::*;

#[test]
fn le_brouillard_se_cherche_par_texte_compte_date_et_montant() {
    let mut e = Essai::neuf();
    for i in 0..230 {
        let mut b = e.saisie(&format!("VT-{i:03}"), 1_000 + i);
        if i == 215 {
            b.libelle = "Dépannage à l'hôtel « Œuvre » n°9".into();
            b.lignes = e.saisie("x", 1_500_000).lignes;
        }
        e.dossier.enregistrer_brouillon(&e.admin, None, &b).unwrap();
    }
    let chercher = |texte: &str| {
        let t = e
            .dossier
            .brouillons_cherches(&e.admin, texte, 0, 500)
            .unwrap();
        assert_eq!(t.total, t.lignes.len());
        t.lignes
            .into_iter()
            .map(|(_, b)| b.reference_piece)
            .collect::<Vec<_>>()
    };
    // Au-delà de la première tranche, sans casse ni accents.
    for texte in [
        "hotel OEUVRE",
        "1 500 000",
        "1\u{a0}500\u{a0}000,00",
        "vt-215",
    ] {
        assert_eq!(chercher(texte), ["VT-215"], "{texte}");
    }
    assert_eq!(chercher("1007"), ["VT-007"]);
    assert_eq!(chercher("05/03/2027").len(), 230);
    assert_eq!(chercher(e.client.as_str()).len(), 230);
    assert_eq!(chercher("  ").len(), 230);
    assert!(chercher("introuvable").is_empty());
    let tranche = e
        .dossier
        .brouillons_cherches(&e.admin, "VT-2", 10, 5)
        .unwrap();
    assert_eq!((tranche.total, tranche.lignes.len()), (30, 5));
    assert_eq!(tranche.lignes[0].1.reference_piece, "VT-210");
}
