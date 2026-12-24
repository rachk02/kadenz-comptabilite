"""Planche de captures du design et mesure de la partie fixe.

Lance l'application (build debug) avec le pilote d'essai sans fenetre, sur des dossiers
d'essai neufs, prend chaque ecran et colle a cote la capture de Kadenz qui sert de modele.
Sortie dans .claude/planches/ du depot principal : ni les planches ni les captures de
reference ne sont commitees. Code de sortie 1 si la partie fixe s'ecarte de plus de 2 px.

Usage, depuis la racine du depot, apres `cargo build -p compta-app` :
    py -3.13 outils/planche.py
"""
import statistics, sys, tempfile
from pathlib import Path

from PIL import Image, ImageDraw

from pilote import EXE, PRINCIPAL, lancer

REFERENCES = PRINCIPAL / ".claude" / "direction" / "reference-kadenz"
SORTIE = PRINCIPAL / ".claude" / "planches"
# Page de l'application, et capture de Kadenz qui sert de modele.
ECRANS = [
    ("tableau-de-bord", "tableau-de-bord"),
    ("saisir-ecriture", "saisie-devis"),
    ("brouillard", "registre-factures"),
    ("journaux", "registre-factures"),
    ("grand-livre", "comptabilite-journal"),
    ("balance", "comptabilite-journal"),
    ("plan-comptes", "tiers"),
    ("tiers", "tiers"),
    ("lettrage", "relances"),
    ("banque", "suivi-fournisseurs"),
    ("cloture", "stock-etat"),
    ("etats-financiers", "comptabilite-journal"),
    ("tva", "comptabilite-tva"),
    ("parametres", "parametres-affichage"),
]


def reference(nom):
    """Capture de Kadenz sans son cadre noir de 8 px a gauche, a droite et en bas."""
    image = Image.open(REFERENCES / f"{nom}.png").convert("RGB")
    return image.crop((8, 0, image.width - 8, image.height - 8))


def capture(taille, nom, *avant):
    return [f"taille {taille[0]} {taille[1]}", "attendre 700", *avant, f"image {nom}"]


def cote_a_cote(gauche, droite, titre, chemin):
    largeur = gauche.width + droite.width + 16
    planche = Image.new("RGB", (largeur, max(gauche.height, droite.height) + 24), (255, 0, 255))
    dessin = ImageDraw.Draw(planche)
    dessin.rectangle((0, 0, largeur, 23), fill=(0, 0, 0))
    dessin.text((8, 6), titre, fill=(255, 255, 255))
    planche.paste(gauche, (0, 24))
    planche.paste(droite, (gauche.width + 16, 24))
    planche.save(chemin)
    return planche


def boite(image, zone, test):
    """Boite des pixels de la zone qui passent le test."""
    x0, y0, x1, y1 = zone
    points = [(x, y) for y in range(y0, y1) for x in range(x0, x1) if test(image.getpixel((x, y)))]
    if not points:
        return None
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    return (min(xs), min(ys), max(xs), max(ys))


def encre(p):
    return sum(p) / 3 < 150


def blanc(p):
    return min(p) >= 253


def bord(image, ligne, depart, horizontal):
    """Premier point d'une suite de 6 pixels blancs, en partant de `depart`."""
    for i in range(depart, (image.width if horizontal else image.height) - 6):
        if all(blanc(image.getpixel((i + k, ligne) if horizontal else (ligne, i + k))) for k in range(6)):
            return i
    return -1


def pastille(image):
    """Pastille blanche de la premiere entree : lignes et colonnes en majorite blanches."""
    colonnes = [x for x in range(0, 236) if sum(blanc(image.getpixel((x, y))) for y in range(40, 80)) > 20]
    lignes = [y for y in range(40, 90) if sum(blanc(image.getpixel((x, y))) for x in range(12, 228)) > 108]
    return (colonnes[0], lignes[0], colonnes[-1], lignes[-1]) if colonnes and lignes else None


def reperes(image):
    mediane = lambda v: int(statistics.median(v))
    return {
        "bouton du menu (bandeau du haut)": boite(image, (10, 5, 46, 40), encre),
        "boutons de la fenetre": boite(image, (1070, 5, 1200, 38), encre),
        "bord du panneau (gauche, haut)": (mediane([bord(image, y, 240, True) for y in range(100, 700, 7)]),
                                           mediane([bord(image, x, 20, False) for x in range(600, 700, 3)])),
        "titre de page (encre)": boite(image, (262, 48, 560, 100), encre),
        "premiere entree du menu (pastille)": pastille(image),
        "Parametres au pied (icone)": boite(image, (16, 680, 40, 720), encre),
    }


def mesurer(nous, eux):
    lignes, juste = ["repere : comptabilite / Kadenz / ecart maximal (px)"], True
    a, b = reperes(nous), reperes(eux)
    for nom in a:
        if a[nom] is None or b[nom] is None:
            lignes.append(f"{nom} : introuvable {a[nom]} / {b[nom]}")
            juste = False
            continue
        ecart = max(abs(x - y) for x, y in zip(a[nom], b[nom]))
        juste &= ecart <= 2
        lignes.append(f"{nom} : {a[nom]} / {b[nom]} / {ecart}{'' if ecart <= 2 else '  HORS TOLERANCE'}")
    lignes.append("bouton principal : non mesurable, aucune page n'a encore d'action")
    return lignes, juste


def main():
    if not EXE.is_file():
        sys.exit(f"binaire absent : {EXE} (cargo build -p compta-app)")
    # Les sorties de comportement.py, dans un sous-dossier, restent.
    for ancienne in SORTIE.glob("*.png"):
        ancienne.unlink()
    SORTIE.mkdir(parents=True, exist_ok=True)
    apercu = []
    with tempfile.TemporaryDirectory(prefix="compta-planche-") as t:
        temporaire = Path(t)
        for rang, (page, modele) in enumerate(ECRANS, 1):
            prefixe = f"{rang:02}-{page}"
            ordres = capture((1200, 791), "clair") + capture((1920, 1080), "large") + capture((1000, 680), "etroit")
            dossier = lancer(temporaire, page, 1, ordres)
            eux = reference(modele)
            for nom in ("clair", "large", "etroit"):
                nous = Image.open(dossier / f"{nom}.png").convert("RGB")
                planche = cote_a_cote(nous, eux, f"{page} {nom} {nous.width}x{nous.height} | Kadenz {modele}",
                                      SORTIE / f"{prefixe}-{nom}.png")
                if nom == "clair":
                    apercu.append(planche)
                    if page == "tableau-de-bord":
                        lignes, juste = mesurer(nous, eux)
            dossier = lancer(temporaire, page, 2, capture((1200, 791), "sombre"))
            sombre = "tableau-de-bord-sombre" if page == "tableau-de-bord" else modele
            cote_a_cote(Image.open(dossier / "sombre.png").convert("RGB"), reference(sombre),
                        f"{page} sombre | Kadenz {sombre}", SORTIE / f"{prefixe}-sombre.png")
        # Une couleur autre qu'Indigo (05-DESIGN.md, regle 8).
        dossier = lancer(temporaire, "tableau-de-bord", 1, capture((1200, 791), "prune"), couleur=2)
        cote_a_cote(Image.open(dossier / "prune.png").convert("RGB"), reference("tableau-de-bord"),
                    "tableau de bord, couleur Prune | Kadenz Indigo", SORTIE / "15-couleur-prune.png")
        # Fenetre basse : la barre de defilement du menu, au repos puis survolee.
        dossier = lancer(temporaire, "tableau-de-bord", 1,
                         capture((1200, 640), "repos") + ["survol 236 300", "attendre 700", "image survol"])
        cote_a_cote(Image.open(dossier / "repos.png"), Image.open(dossier / "survol.png"),
                    "fenetre basse 1200x640 : au repos | barre de defilement survolee", SORTIE / "16-menu-bas.png")
    # Vue d'ensemble : les ecrans clairs, a demi-taille, sur deux colonnes.
    l, h = apercu[0].width // 2, apercu[0].height // 2
    ensemble = Image.new("RGB", (l * 2 + 8, (h + 8) * ((len(apercu) + 1) // 2)), (255, 0, 255))
    for i, image in enumerate(apercu):
        ensemble.paste(image.resize((l, h), Image.LANCZOS), ((i % 2) * (l + 8), (i // 2) * (h + 8)))
    ensemble.save(SORTIE / "planche.png")
    (SORTIE / "mesures.txt").write_text("\n".join(lignes) + "\n", encoding="utf-8")
    print("\n".join(lignes))
    print(f"planches : {SORTIE}")
    sys.exit(0 if juste else 1)


if __name__ == "__main__":
    main()
