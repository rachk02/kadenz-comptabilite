"""Parcours J4 sous le pilote : premier lancement, double clic, relance, connexion,
Parametres et deconnexion, sur un dossier fictif. Captures dans .claude/planches/j4/
du depot principal.

Usage : cargo build -p compta-app --config "profile.dev.package.compta-app.opt-level=3"
        py -3.13 outils/parcours_j4.py
"""
import shutil, sys, tempfile
from pathlib import Path

from pilote import EXE, PRINCIPAL, lancer

SORTIE = PRINCIPAL / ".claude" / "planches" / "j4"
MDP = "essai-voltania-2027"

# Points de la fenetre 1200 x 791.
TERMINER = "980 751"
SUIVANT = "1020 751"
PARAMETRES = "120 699"
ENTREPRISE, UTILISATEURS = "120 61", "120 95"
DECONNECTER = "120 750"
CONFIRMER = "744 420"


def saisir(*champs):
    """Champs d'une etape : du premier, deja actif, au suivant par Tab ; puis Entree."""
    ordres = []
    for i, texte in enumerate(champs):
        if i:
            ordres.append("touche Tab")
        if texte:
            ordres.append(f"texte {texte}")
    return ordres + ["touche Entree", "attendre 600"]


def premier_lancement(copies):
    return [
        "taille 1000 680", "attendre 1500", "image 00-assistant-petit",
        "taille 1200 791", "attendre 600", "image 01-entreprise",
        "touche Entree", "attendre 600", "image 02-entreprise-erreur",
        *saisir("Voltania Génie Électrique SARL", "SARL"),
        "image 03-exercice",
        *saisir(""),
        *saisir("Administratrice d'essai", "essai", MDP, MDP),
        "image 04-sauvegardes-vide",
        # Le champ vide : le Tab qui passe « Parcourir ».
        *saisir(str(copies), "", MDP, MDP)[:-2], "attendre 600",
        # Double clic sur « Suivant » : « Terminer » prend sa place et ne doit rien lancer.
        f"clic {SUIVANT}", f"clic {SUIVANT}", "attendre 2000",
        "image 05-recapitulatif",
        f"double {TERMINER}", "attendre 5000", "image 06-ouvert",
    ]


RETOUR = [
    "taille 1000 680", "attendre 1500", "image 07-connexion-petit",
    "taille 1200 791", "attendre 600", "image 07-connexion",
    "texte essai", "touche Tab", "texte mauvais mot de passe", "touche Entree",
    "attendre 2500", "image 08-connexion-refusee",
    *["touche Effacer"] * 24, f"texte {MDP}", "touche Entree",
    "attendre 2500", f"clic {PARAMETRES}", "attendre 600",
    f"clic {ENTREPRISE}", "attendre 500", "image 09-parametres-entreprise",
    f"clic {UTILISATEURS}", "attendre 500", "image 10-parametres-utilisateurs",
    "clic 120 129", "attendre 500", "image 10b-parametres-sauvegardes",
    f"clic {DECONNECTER}", "attendre 600", "image 11-deconnexion",
    f"clic {CONFIRMER}", "attendre 1000", "image 12-deconnecte",
    "clic 600 549", "attendre 1500", "image 13-choix",
]


BANDEAU = [
    "taille 1200 791", "attendre 1500", "texte essai", "touche Tab", f"texte {MDP}",
    "touche Entree", "attendre 2500", "image 14-bandeau", "taille 1920 1080", "attendre 600", "image 14-bandeau-large",
]


def main():
    if not EXE.is_file():
        sys.exit(f"binaire absent : {EXE}")
    shutil.rmtree(SORTIE, ignore_errors=True)
    SORTIE.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix="compta-j4-") as t:
        temporaire = Path(t)
        copies = temporaire / "copies"
        for mode, suffixe in ((1, ""), (2, "-sombre")):
            shutil.rmtree(temporaire / "donnees", ignore_errors=True)
            for ordres, conserver in ((premier_lancement(copies), False), (RETOUR, True)):
                pilote = lancer(temporaire, "", mode, ordres, conserver=conserver)
                for image in pilote.glob("*.png"):
                    shutil.copy(image, SORTIE / f"{image.stem}{suffixe}.png")
            pilote = lancer(temporaire, "", mode, BANDEAU, conserver=True, navigation=0)
            for nom in ("14-bandeau", "14-bandeau-large"):
                shutil.copy(pilote / f"{nom}.png", SORTIE / f"{nom}{suffixe}.png")
            dossiers = list((temporaire / "donnees" / "dossiers").iterdir())
            print(f"mode {mode} : {len(dossiers)} dossier(s)")
            if len(dossiers) != 1:
                sys.exit("un seul dossier attendu")
    print(f"sorties : {SORTIE}")


if __name__ == "__main__":
    main()
