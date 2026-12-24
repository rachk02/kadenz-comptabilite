"""Parcours des Parametres sous le pilote : fiche, utilisateurs, sauvegarde puis
restauration (depuis les Parametres et sur un poste neuf), choix d'un dossier.
Captures dans .claude/planches/parametres/ du depot principal ; dossier fictif.

Usage : cargo build -p compta-app --config "profile.dev.package.compta-app.opt-level=3"
        py -3.13 outils/parcours_parametres.py
"""
import os, shutil, sys, tempfile
from pathlib import Path

from parcours_j4 import CONFIRMER, MDP, PARAMETRES, premier_lancement, saisir
from pilote import EXE, PRINCIPAL, lancer

SORTIE = PRINCIPAL / ".claude" / "planches" / "parametres"

# Points de la fenetre 1200 x 791 : rubriques du sommaire.
ENTREPRISE, UTILISATEURS, SAUVEGARDES = "120 61", "120 95", "120 129"


def connexion():
    return ["taille 1200 791", "attendre 1500", "texte essai", "touche Tab", f"texte {MDP}",
            "touche Entree", "attendre 2500", f"clic {PARAMETRES}", "attendre 600"]


def jouer(temporaire, mode, ordres, conserver=True, etape=""):
    pilote = lancer(temporaire, "", mode, ordres, conserver=conserver)
    suffixe = "-sombre" if mode == 2 else ""
    for image in pilote.glob("*.png"):
        shutil.copy(image, SORTIE / f"{image.stem}{suffixe}.png")


def main():
    if not EXE.is_file():
        sys.exit(f"binaire absent : {EXE}")
    SORTIE.mkdir(parents=True, exist_ok=True)
    etapes = sys.argv[1:]
    with tempfile.TemporaryDirectory(prefix="compta-parametres-") as t:
        temporaire = Path(t)
        copies = temporaire / "copies des sauvegardes de Voltania Génie Électrique"
        # Aucune boite de Windows sous le pilote : « Parcourir » rend ce chemin.
        os.environ["COMPTA_ESSAI_CHOIX"] = str(copies)
        jouer(temporaire, 1, premier_lancement(copies), conserver=False)
        bas = ["molette 700 400 -2000", "attendre 600"]
        confirmer = ["touche Tab", "touche Entree", "attendre 4000"]
        # Restauration depuis les Parametres : Revenir d'abord, puis confirmer.
        demande = ["clic 890 668", f"texte {MDP}", "touche Entree", "attendre 3000"]
        jouer(temporaire, 1, connexion() + [
            f"clic {SAUVEGARDES}", "attendre 600", *bas,
            "clic 700 661", "attendre 400", *bas, *demande, "image r1-confirmation",
            "touche Echap", "attendre 600", "image r2-revenu",
            "clic 1013 726", "attendre 3000", *confirmer, "image r3-restauree",
        ])
        # Poste neuf : l'assistant, « Restaurer », le dossier des sauvegardes.
        jouer(temporaire, 1, [
            "taille 1200 791", "attendre 1500", "image n1-assistant",
            "clic 997 464", "attendre 800", "image n2-restauration",
            "clic 807 183", "attendre 1500", "image n3-liste",
            "clic 600 233", "attendre 600", "image n4-choisie",
            "clic 773 312", f"texte {MDP}", "touche Entree", "attendre 3000",
            "image n5-confirmation", *confirmer, "image n6-restauree",
        ], conserver=False)
        # Choix du dossier, nouveau dossier, abandon avec une saisie.
        jouer(temporaire, 1, [
            "taille 1200 791", "attendre 1500", "clic 600 551", "attendre 1500", "image c1-choix",
            "clic 600 514", "attendre 1000", "texte Atelier d'essai", "attendre 300",
            "image c2-nouveau-dossier", "clic 420 751", "attendre 600", "image c3-abandon",
            "touche Tab", "touche Entree", "attendre 1000", "image c4-abandonne",
        ])


if __name__ == "__main__":
    main()
