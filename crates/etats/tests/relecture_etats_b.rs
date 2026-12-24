//! Relecture contradictoire des états (angle B : contenu des postes). Les deux
//! premiers essais, ajustés, exigent l'anomalie au lieu d'un rattachement que
//! la source ne donne pas. Pages : numéros imprimés du texte intégral.
//! Données fictives : Voltania Génie Électrique SARL.

use compta_domaine::{Montant, NumeroCompte};
use compta_etats::{Raison, Soldes, Tables};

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

/// La source ne rattache pas le compte : il n'est rangé nulle part, et signalé.
fn signale_sans_poste(s: &Soldes, compte: &str) {
    let b = tables().bilan(s, None).unwrap();
    assert!(
        b.anomalies
            .iter()
            .any(|a| a.compte.as_str() == compte && a.raison == Raison::SansPoste),
        "{compte} : {:?}",
        b.anomalies
    );
}

/// Plan p. 229 : 239 « Bâtiments, aménagements, agencements et installations en
/// cours ». P. 1048 : AL cite 2392 et 2393 seulement, et la dépréciation 2939 p.
/// 2394, 2395 et 2398 n'ont aucun poste : omission de la source, à trancher.
#[test]
fn amenagements_en_cours_absents_du_bilan() {
    for compte in ["2394", "2395", "2398"] {
        signale_sans_poste(&soldes(&[("1013", -500), (compte, 500)]), compte);
    }
}

/// Plan p. 221 : 1301 « Résultat en instance d'affectation : bénéfice ».
/// P. 1048 : CJ ne cite que 131 ou 139, CH que 121 ou 129. Le bénéfice de N-1
/// mis en instance disparaît du passif.
#[test]
fn resultat_en_instance_d_affectation_absent_du_passif() {
    for (compte, montant) in [("1301", -200), ("1309", 200)] {
        let s = soldes(&[("1013", -500), (compte, montant), ("5211", 500 - montant)]);
        signale_sans_poste(&s, compte);
    }
}

/// Une ligne de correspondance vers une référence absente du modèle est refusée
/// par le bilan, mais le compte de résultat perd le compte sans rien signaler.
#[test]
fn compte_de_resultat_perd_un_compte_sans_anomalie() {
    let mut t = tables();
    let ajout = t.ajouter_correspondance(
        "etat;ref;comptes;amort_depreciations;statut\nresultat;ZZ;7011;;lu\n",
    );
    if ajout.is_err() {
        return;
    }
    let s = soldes(&[("5211", 300), ("7011", -300)]);
    let Ok(cr) = t.compte_de_resultat(&s, None) else {
        return;
    };
    let xi = cr.poste("XI").unwrap().montant.unites();
    assert!(
        xi == 300 || !cr.anomalies.is_empty(),
        "XI {xi} au lieu de 300, aucune anomalie"
    );
}
