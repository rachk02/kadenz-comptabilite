"""Lancement de l'application sous son pilote d'essai (build debug), sans fenetre."""
import json, os, shutil, subprocess
from pathlib import Path

RACINE = Path(__file__).resolve().parent.parent
# Depot principal, y compris depuis un arbre de travail : ses .claude/ recoivent les sorties.
PRINCIPAL = Path(subprocess.run(
    ["git", "-C", str(RACINE), "rev-parse", "--path-format=absolute", "--git-common-dir"],
    capture_output=True, text=True, check=True).stdout.strip()).parent
EXE = Path(os.environ.get("CARGO_TARGET_DIR", RACINE / "target")) / "debug" / "compta-app.exe"


def lancer(temporaire, page, mode, ordres, animations=False, couleur=0, conserver=False, navigation=1):
    """Un lancement sur un dossier de donnees neuf, ou garde du precedent avec `conserver` ;
    rend le dossier du pilote (images). `page` vide : le vrai parcours, sans page imposee."""
    donnees, pilote = temporaire / "donnees", temporaire / "pilote"
    for d in (donnees, pilote):
        if not (conserver and d == donnees):
            shutil.rmtree(d, ignore_errors=True)
        d.mkdir(exist_ok=True)
    reglage = {"mode": mode, "animations": animations, "couleur": couleur, "navigation": navigation}
    (donnees / "affichage.json").write_text(json.dumps(reglage), encoding="utf-8")
    (pilote / "ordres.txt").write_text("\n".join(ordres + ["fin", ""]), encoding="utf-8")
    env = dict(os.environ, COMPTA_DONNEES=str(donnees), COMPTA_ESSAI_PILOTE=str(pilote), COMPTA_ESSAI_PAGE=page)
    # Au-dela du delai, run arrete le seul processus qu'il a lance.
    subprocess.run([str(EXE)], env=env, check=True, timeout=60)
    return pilote
