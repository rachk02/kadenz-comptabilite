"""Parcours J6 sous le pilote : Balance, compte, ecriture, retour a la meme ligne ;
Journaux, Grand-livre, deconnexion. Dossier de demonstration fictif, garde entre les
lancements. Captures dans .claude/planches/livres/ du depot principal.

Usage : COMPTA_DEMO=<temp>/compta-parcours-livres/donnees
        cargo test -p compta-app preparer_le_dossier -- --ignored --nocapture
        cargo build -p compta-app
        py -3.13 outils/parcours_livres.py
"""
import shutil, sys, tempfile
from pathlib import Path

from pilote import EXE, PRINCIPAL, lancer

SORTIE = PRINCIPAL / ".claude" / "planches" / "livres"
TEMPORAIRE = Path(tempfile.gettempdir()) / "compta-parcours-livres"

# Dossier cree par l'essai `preparer_le_dossier_du_pilote` : donnees fictives.
CONNEXION = [
    "taille 1200 791", "attendre 1500", "texte demonstration", "touche Tab",
    "texte Mot-de-passe d'essai é1", "touche Entree", "attendre 3000",
]
# Entrees du menu lateral dans la fenetre 1200 x 791.
JOURNAUX, GRAND_LIVRE, BALANCE = "120 222", "120 256", "120 290"


def parcours(suffixe):
    return CONNEXION + [
        f"clic {BALANCE}", "attendre 1500", f"image balance-{suffixe}",
        # Menu Exporter, puis PDF : sous le pilote, le fichier va dans son dossier.
        "clic 1128 70", "attendre 500", f"image export-menu-{suffixe}",
        "clic 1070 115", "attendre 4000", f"image export-fait-{suffixe}",
        # Loin dans la balance, puis compte, ecriture, Echap deux fois.
        "molette 700 450 -120", "attendre 500", "image balance-defilee-" + suffixe,
        "clic 600 400", "attendre 1500", f"image compte-{suffixe}",
        "molette 700 450 -2000", "attendre 800", "image compte-loin-" + suffixe,
        "clic 500 400", "attendre 1200", f"image compte-fiche-{suffixe}",
        "touche Echap", "attendre 600", "touche Echap", "attendre 1200", f"image balance-retour-{suffixe}",
        f"clic {JOURNAUX}", "attendre 1500", f"image journaux-{suffixe}",
        "molette 700 450 -12000", "attendre 1000", f"image journaux-loin-{suffixe}",
        "clic 500 400", "attendre 1200", "touche Bas", "attendre 800", f"image journaux-fiche-{suffixe}",
        # Recherche par Ctrl+F, puis vidée par Échap.
        "touche Echap", "attendre 600", "ctrl f", "texte 1234 567 890", "attendre 1500",
        f"image journaux-recherche-{suffixe}", "touche Echap", "attendre 1200",
        f"clic {GRAND_LIVRE}", "attendre 1500", f"image grand-livre-{suffixe}",
        # Retour aux Journaux : meme place, meme ligne.
        f"clic {JOURNAUX}", "attendre 1500", f"image journaux-retrouve-{suffixe}",
        # Fiche fermee, centralisation mensuelle, puis comptes de tiers.
        "touche Echap", "attendre 600", "clic 397 113", "attendre 1500", f"image centralisation-{suffixe}",
        f"clic {BALANCE}", "attendre 1500", "clic 435 113", "attendre 1500", f"image balance-tiers-{suffixe}",
    ]


def main():
    if not EXE.is_file():
        sys.exit(f"binaire absent : {EXE}")
    if not (TEMPORAIRE / "donnees" / "dossiers").is_dir():
        sys.exit(f"dossier d'essai absent : {TEMPORAIRE / 'donnees'}")
    SORTIE.mkdir(parents=True, exist_ok=True)
    for mode, suffixe in ((1, "clair"), (2, "sombre")):
        pilote = lancer(TEMPORAIRE, "", mode, parcours(suffixe), conserver=True)
        for image in pilote.glob("*.png"):
            shutil.copy(image, SORTIE / image.name)
        lentes = pilote / "lentes.txt"
        if lentes.is_file():
            print(suffixe, lentes.read_text(encoding="utf-8"))
    print(SORTIE)


if __name__ == "__main__":
    main()
