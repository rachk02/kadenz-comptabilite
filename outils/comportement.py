"""Parcours de la coque sous le pilote : rafales, gestes impatients, animations coupees.

Chaque parcours est joue avec les animations puis sans : meme image finale attendue. Quand
une page d'arrivee est donnee, l'image finale est aussi comparee a un lancement direct sur
cette page. Sorties dans .claude/planches/comportement/ du depot principal (rafales, images
finales, comportement.md). Les temps sont ceux du pilote en build debug : ils montrent les
lenteurs du code, pas la fluidite a l'ecran.

Usage (le code de l'application doit etre optimise, sinon chaque dessin prend environ
200 ms et les rafales ne tombent pas aux instants voulus) :
    cargo build -p compta-app --config "profile.dev.package.compta-app.opt-level=3"
    py -3.13 outils/comportement.py
"""
import shutil, sys, tempfile
from pathlib import Path

from PIL import Image, ImageChops

from pilote import EXE, PRINCIPAL, lancer

SORTIE = PRINCIPAL / ".claude" / "planches" / "comportement"
INSTANTS = (0, 40, 80, 120, 160, 240)

# Points de la fenetre 1200 x 791, barre laterale epinglee.
TIERS = "clic 120 400"
BALANCE = "clic 120 298"
TVA = "clic 120 604"
PARAMETRES = "clic 120 699"
ONGLET_2 = "clic 390 113"
REVENIR = "clic 27 21"
BOUTON_BARRE = "survol 27 20"
AILLEURS = "survol 700 500"

# (nom, fonction, page de depart, gestes, page d'arrivee attendue)
PARCOURS = [
    ("page", "Changer de page par le menu", "tableau-de-bord", [f"rafale page {TIERS}"], "tiers"),
    ("onglet", "Changer d'onglet", "tiers", [f"rafale onglet {ONGLET_2}"], None),
    ("parametres", "Ouvrir les Parametres", "tableau-de-bord", [f"rafale parametres {PARAMETRES}"], "parametres"),
    ("retour", "Revenir des Parametres", "parametres", [f"rafale retour {REVENIR}"], "tableau-de-bord"),
    ("repli", "Replier la barre (Ctrl+B)", "tableau-de-bord", ["rafale repli ctrl b"], None),
    ("depli", "Rouvrir la barre (Ctrl+B)", "tableau-de-bord", ["ctrl b", "attendre 600", "rafale depli ctrl b"], "tableau-de-bord"),
    ("panneau", "Panneau flottant : ouverture", "tableau-de-bord", ["ctrl b", "attendre 600", f"rafale panneau {BOUTON_BARRE}"], None),
    ("panneau-ferme", "Panneau flottant : fermeture", "tableau-de-bord",
     ["ctrl b", "attendre 600", BOUTON_BARRE, "attendre 600", AILLEURS, "attendre 290", "rafale panneau-ferme attendre 0", "attendre 600"], None),
    ("double-clic", "Double-clic sur une entree", "tableau-de-bord", ["double 120 400"], "tiers"),
    ("pendant", "Clics pendant une animation", "tableau-de-bord", [TIERS, BALANCE, TVA], "tva"),
    ("echap", "Echap repete sans fenetre ouverte", "tableau-de-bord", ["touche Echap"] * 4, "tableau-de-bord"),
    ("ctrl-b", "Ctrl+B repete (cinq fois)", "tableau-de-bord", ["ctrl b"] * 5, None),
]


def jouer(temporaire, page, gestes, animations):
    ordres = ["taille 1200 791", "attendre 700", *gestes, "attendre 500", AILLEURS, "attendre 900", "image fin"]
    return lancer(temporaire, page, 1, ordres, animations=animations)


def differents(a, b):
    """Nombre de pixels qui different entre deux images."""
    ecart = ImageChops.difference(a.convert("RGB"), b.convert("RGB")).convert("L")
    return sum(ecart.histogram()[9:])


def bande(dossier, nom):
    """Les six images d'une rafale, a demi-taille, sur trois colonnes."""
    images = [Image.open(dossier / f"{nom}-{t:03}.png").convert("RGB") for t in INSTANTS]
    l, h = images[0].width // 2, images[0].height // 2
    planche = Image.new("RGB", (3 * l + 16, 2 * h + 8), (255, 0, 255))
    for i, image in enumerate(images):
        planche.paste(image.resize((l, h)), ((i % 3) * (l + 8), (i // 3) * (h + 8)))
    planche.save(SORTIE / f"rafale-{nom}.png")


def main():
    if not EXE.is_file():
        sys.exit(f"binaire absent : {EXE} (cargo build -p compta-app)")
    shutil.rmtree(SORTIE, ignore_errors=True)
    SORTIE.mkdir(parents=True)
    lignes = ["| Fonction | Essai joué | Résultat | Mesure | Défaut |", "| --- | --- | --- | --- | --- |"]
    bon = True
    with tempfile.TemporaryDirectory(prefix="compta-parcours-") as t:
        temporaire = Path(t)
        attendues = {}
        for nom, fonction, page, gestes, arrivee in PARCOURS:
            dossier = jouer(temporaire, page, gestes, True)
            avec = Image.open(dossier / "fin.png").convert("RGB")
            avec.save(SORTIE / f"fin-{nom}.png")
            mesures = []
            if any(g.startswith("rafale ") for g in gestes):
                bande(dossier, nom)
                reels = [l.split()[1] for l in (dossier / "images.txt").read_text(encoding="utf-8").splitlines()]
                mesures.append(f"images à {', '.join(reels)} ms")
            lentes = dossier / "lentes.txt"
            # Le premier dessin apres un changement de taille n'est pas un geste.
            lentes = [l for l in (lentes.read_text(encoding="utf-8").splitlines() if lentes.is_file() else [])
                      if not l.split(" : ", 1)[1].startswith("taille")]
            pire = max((int(l.split()[0]) for l in lentes), default=0)
            mesures.append(f"{len(lentes)} dessin(s) de plus de 33 ms" + (f", pire {pire} ms" if pire else ""))
            sans = Image.open(jouer(temporaire, page, gestes, False) / "fin.png").convert("RGB")
            sans.save(SORTIE / f"fin-{nom}-sans-animation.png")
            defauts = []
            if ecart := differents(avec, sans):
                defauts.append(f"animations coupées : {ecart} pixels différents")
            if arrivee:
                if arrivee not in attendues:
                    attendues[arrivee] = Image.open(jouer(temporaire, arrivee, [], True) / "fin.png").convert("RGB")
                if ecart := differents(avec, attendues[arrivee]):
                    defauts.append(f"arrivée différente de la page {arrivee} : {ecart} pixels")
            bon &= not defauts
            resultat = "à revoir" if defauts else "état final conforme"
            lignes.append(f"| {fonction} | pilote : {nom}, avec et sans animations | {resultat} | "
                          f"{' ; '.join(mesures)} | {' ; '.join(defauts) or 'aucun relevé par le script'} |")
    (SORTIE / "comportement.md").write_text("\n".join(lignes) + "\n", encoding="utf-8")
    print("\n".join(lignes))
    print(f"sorties : {SORTIE}")
    sys.exit(0 if bon else 1)


if __name__ == "__main__":
    main()
