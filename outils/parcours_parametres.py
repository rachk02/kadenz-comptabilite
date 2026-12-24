"""Parcours des Parametres sous le pilote, sur un dossier fictif : fiche et utilisateur
ajoutes apres une sauvegarde, restauration depuis les Parametres (mot de passe refuse,
Revenir, confirmer), verification qu'ils ont disparu, poste neuf, choix du dossier,
abandon d'un nouveau dossier, puis quelques ecrans en sombre et en petite fenetre.
Captures dans .claude/planches/parametres/ du depot principal.

L'exe vient de CARGO_TARGET_DIR : si plusieurs arbres partagent ce dossier, le copier
a part (`<dossier>/debug/compta-app.exe`) avant de lancer.

Usage : cargo build -p compta-app --config "profile.dev.package.compta-app.opt-level=3"
        py -3.13 outils/parcours_parametres.py
"""
import os, shutil, sys, tempfile
from pathlib import Path

from parcours_j4 import MDP, PARAMETRES, premier_lancement
from pilote import EXE, PRINCIPAL, lancer

SORTIE = PRINCIPAL / ".claude" / "planches" / "parametres"

# Points de la fenetre 1200 x 791 : rubriques du sommaire.
ENTREPRISE, UTILISATEURS, SAUVEGARDES = "120 61", "120 131", "120 165"
# La fenetre de confirmation donne d'abord le clavier a « Revenir ».
CONFIRMER = ["touche Tab", "touche Entree", "attendre 4000"]
SE_CONNECTER = ["texte essai", "touche Tab", f"texte {MDP}", "touche Entree", "attendre 2500",
                f"clic {PARAMETRES}", "attendre 600"]


def connexion():
    return ["taille 1200 791", "attendre 1500", *SE_CONNECTER]


def jouer(temporaire, mode, ordres, conserver=True):
    pilote = lancer(temporaire, "", mode, ordres, conserver=conserver)
    suffixe = "-sombre" if mode == 2 else ""
    for image in pilote.glob("*.png"):
        shutil.copy(image, SORTIE / f"{image.stem}{suffixe}.png")


def verifier(temporaire, mises_de_cote):
    """Un seul dossier, et le nombre attendu de bases mises de cote."""
    dossiers = list((temporaire / "donnees" / "dossiers").iterdir())
    cotes = [f for d in dossiers for f in d.glob("compta.sqlite.avant-restauration-*")
             if not f.name.endswith(("-wal", "-shm"))]
    print(f"{len(dossiers)} dossier(s), {len(cotes)} base(s) mise(s) de cote")
    if len(dossiers) != 1 or len(cotes) != mises_de_cote:
        sys.exit(f"attendu : 1 dossier, {mises_de_cote} base(s) mise(s) de cote")


def main():
    if not EXE.is_file():
        sys.exit(f"binaire absent : {EXE}")
    shutil.rmtree(SORTIE, ignore_errors=True)
    SORTIE.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="compta-parametres-") as t:
        temporaire = Path(t)
        copies = temporaire / "copies des sauvegardes de Voltania Génie Électrique"
        # Aucune boite de Windows sous le pilote : « Parcourir » rend ce chemin.
        os.environ["COMPTA_ESSAI_CHOIX"] = str(copies)
        jouer(temporaire, 1, premier_lancement(copies), conserver=False)
        faux = "mauvais mot de passe"
        jouer(temporaire, 1, connexion() + [
            f"clic {ENTREPRISE}", "attendre 600",
            "clic 890 331", "attendre 200", "texte RCCM d'essai", "touche Entree",
            "attendre 1500", "image p1-fiche-enregistree",
            f"clic {UTILISATEURS}", "attendre 600",
            "clic 980 201", "attendre 500",
            "clic 890 238", "texte Comptable d'essai", "clic 890 287", "texte compte",
            "clic 890 451", f"texte {MDP}", "clic 890 502", f"texte {MDP}", "touche Entree",
            "attendre 3000", "image p2-utilisateur-ajoute",
            "clic 1000 141", "attendre 600", "image p3-dernier-admin",
            f"clic {SAUVEGARDES}", "attendre 600", "image p4-sauvegardes",
            "clic 1000 190", "attendre 500", "survol 660 235", "attendre 700",
            "image p5-chemin-survol", "survol 700 700",
            # Quitter la rubrique referme le reglage.
            f"clic {UTILISATEURS}", "attendre 400", f"clic {SAUVEGARDES}", "attendre 600",
            "clic 700 404", "attendre 400",
            "clic 890 460", f"texte {faux}", "touche Entree", "attendre 2500",
            "image r1-mot-de-passe-refuse",
            "clic 1000 460", *["touche Effacer"] * len(faux), f"texte {MDP}", "touche Entree",
            "attendre 3000", "image r2-confirmation",
            "touche Echap", "attendre 600", "image r3-revenu",
            "clic 1013 519", "attendre 3000", *CONFIRMER, "image r4-restauree",
            *SE_CONNECTER,
            f"clic {ENTREPRISE}", "attendre 600", "image r5-fiche-revenue",
            f"clic {UTILISATEURS}", "attendre 600", "image r6-utilisateurs-revenus",
        ])
        verifier(temporaire, 1)
        # Poste neuf : l'assistant, « Restaurer », le dossier des sauvegardes.
        jouer(temporaire, 1, [
            "taille 1200 791", "attendre 1500", "image n1-assistant",
            "clic 997 464", "attendre 800", "image n2-restauration",
            "clic 807 183", "attendre 1500", "image n3-liste",
            "clic 600 233", "attendre 600",
            "clic 773 363", f"texte {MDP}", "touche Entree", "attendre 3000",
            # Rien a perdre : « Restaurer » a le clavier, sans Tab.
            "image n4-confirmation", "touche Entree", "attendre 4000", "image n5-restauree",
        ], conserver=False)
        verifier(temporaire, 0)
        # Choix du dossier, nouveau dossier, abandon avec une saisie.
        jouer(temporaire, 1, [
            "taille 1200 791", "attendre 1500", "clic 600 551", "attendre 1500", "image c1-choix",
            "clic 600 514", "attendre 1000", "texte Atelier d'essai", "attendre 300",
            "image c2-nouveau-dossier", "clic 420 751", "attendre 600", "image c3-abandon",
            *CONFIRMER, "image c4-abandonne",
            # Sans compte connecte, un dossier present et lisible ne s'ecrase pas.
            "clic 600 472", "attendre 800", "clic 807 183", "attendre 1500",
            "clic 600 233", "attendre 600", "clic 773 363", f"texte {MDP}", "touche Entree",
            "attendre 3000", "image c5-refus-sans-compte",
        ])
        verifier(temporaire, 0)
        # Sombre, et fenetre de 1000 x 680.
        petit = ["taille 1000 680", "attendre 800"]
        jouer(temporaire, 2, [
            "taille 1200 791", "attendre 1500", "clic 600 551", "attendre 1500",
            "image s1-choix", *petit, "image s2-choix-petit",
        ])
        jouer(temporaire, 2, connexion() + [
            f"clic {UTILISATEURS}", "attendre 600", "image s3-utilisateurs",
            f"clic {SAUVEGARDES}", "attendre 600", "image s4-sauvegardes",
            *petit, "image s5-sauvegardes-petit",
        ])
    print(f"sorties : {SORTIE}")


if __name__ == "__main__":
    main()
