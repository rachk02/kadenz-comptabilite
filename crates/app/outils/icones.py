"""Produit les icones de l'application (crates/app/ui/icones/{actions,menu}) depuis Hugeicons Free.

Hugeicons est dessine sur une grille de 24. Reduit a 18 px, ses traits tombent entre deux
pixels et paraissent flous. Chaque trait droit et chaque bord de courbe est donc pose sur la
grille (centre a n+0,25 ou n+0,75, pour un trait de 1,5), comme on ajuste une police ; le
reste de l'icone suit par interpolation. Une icone de menu a aussi sa version active : le
meme trace, dont les formes fermees sont legerement remplies.

Copie de scripts/icones.py de Kadenz (docs/origine-kadenz.md) : liste reduite aux icones
de cette application, et licence prise dans package/LICENSE.md.

Usage, depuis la racine du depot : python crates/app/outils/icones.py
"""
import io, os, re, tarfile, urllib.request

ARCHIVE = "https://registry.npmjs.org/@hugeicons/core-free-icons/-/core-free-icons-4.5.1.tgz"
SORTIE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "ui", "icones") + "/"
ICONES = dict(l.split("=") for l in """actions/barre=SidebarLeft actions/precedent=ArrowLeft02 actions/suivant=ArrowRight02
actions/valider=Tick02 actions/bas=ArrowDown01 actions/fermer=Cancel01 actions/actualiser=Refresh
menu/tableau-de-bord=DashboardSquare01 menu/saisir-ecriture=PencilEdit02 menu/brouillard=NoteEdit menu/modeles=Copy01
menu/journaux=Book02 menu/grand-livre=BookOpen01 menu/balance=BalanceScale menu/clients=ContactBook menu/fournisseurs=Store01
menu/lettrage=Link01 menu/rapprochement=Bank menu/periodes=CalendarLock01 menu/inventaire=ClipboardCheck menu/exercice=Calendar03
menu/bilan=LayoutTable01 menu/resultat=ChartHistogram menu/flux-tresorerie=Exchange01 menu/notes-annexes=File02 menu/tva=Percent
menu/plan-comptes=HierarchySquare01 menu/parametres=Settings01 menu/navigation=SidebarLeft menu/a-propos=InformationCircle""".split())
K = 18 / 24

def chemin(d):
    """Trace en segments absolus : M, L, C, Z."""
    t = re.findall(r"[MLHVCZ]|-?\d*\.?\d+(?:e-?\d+)?", d)
    assert not re.search(r"[mlhvcsqtazSQTA]", d), "commande non prevue : " + d
    i, p, tous, cur, c = 0, (0, 0), [], [], None
    while i < len(t):
        if t[i].isalpha():
            c = t[i]
            i += 1
        n = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "Z": 0}[c]
        v = [float(x) for x in t[i:i + n]]
        i += n
        if c == "M":
            if cur: tous.append(cur)
            p = tuple(v)
            cur, c = [("M", p)], "L"
        elif c in "LHV":
            p = tuple(v) if c == "L" else (v[0], p[1]) if c == "H" else (p[0], v[0])
            cur.append(("L", p))
        elif c == "C":
            p = (v[4], v[5])
            cur.append(("C", (v[0], v[1]), (v[2], v[3]), p))
        else:
            cur.append(("Z",))
            p = cur[0][1]
            if i < len(t) and t[i] != "M":
                tous.append(cur)
                cur = [("M", p)]
    return tous + ([cur] if cur else [])


def cercle(x, y, r):
    k = r * .5523
    return [[("M", (x - r, y)), ("C", (x - r, y - k), (x - k, y - r), (x, y - r)), ("C", (x + k, y - r), (x + r, y - k), (x + r, y)),
             ("C", (x + r, y + k), (x + k, y + r), (x, y + r)), ("C", (x - k, y + r), (x - r, y + k), (x - r, y)), ("Z",)]]


def troncons(s):
    p, v = None, []
    for e in s:
        if e[0] == "M":
            p = e[1]
        elif e[0] == "L":
            v.append((p, e[1]))
            p = e[1]
        elif e[0] == "C":
            a, b, c, d = p, *e[1:]
            q = [tuple((1 - t) ** 3 * a[k] + 3 * (1 - t) ** 2 * t * b[k] + 3 * (1 - t) * t * t * c[k] + t ** 3 * d[k] for k in (0, 1)) for t in (j / 16 for j in range(17))]
            v += zip(q, q[1:])
            p = d
        else:
            v.append((p, s[0][1]))
    return v


def ajustement(traces, axe):
    """Fonction qui place les coordonnees d'un axe : les reperes sur la grille, le reste entre eux."""
    v = []
    for s in traces:
        for a, b in troncons(s):
            if abs(a[axe] - b[axe]) < .12 * abs(a[1 - axe] - b[1 - axe]) + 1e-6:
                v.append(((a[axe] + b[axe]) / 2, abs(a[1 - axe] - b[1 - axe])))
    v.sort()
    g = []
    for x, l in v:
        if g and x - g[-1][0] < .45:
            m, w = g[-1]
            g[-1] = ((m * w + x * l) / (w + l) if w + l else m, w + l)
        else:
            g.append((x, l))
    r = []
    for x, l in g:
        if l >= 1.4:
            u = round((x * K - .25) * 2) / 2 + .25
            r.append((x, max(u, r[-1][1] + .5) if r else u))
    if not r:
        return lambda x: x * K

    def f(x):
        if x <= r[0][0]: return x * K + r[0][1] - r[0][0] * K
        for (a, u), (b, w) in zip(r, r[1:]):
            if x <= b: return u + (w - u) * (x - a) / (b - a)
        return x * K + r[-1][1] - r[-1][0] * K
    return f


def caler(traces):
    """Chemins cales, avec pour chacun : ferme ou non."""
    fx, fy = ajustement(traces, 0), ajustement(traces, 1)
    n = lambda v: f"{v:.3f}".rstrip("0").rstrip(".")
    pt = lambda p: n(fx(p[0])) + " " + n(fy(p[1]))
    return [("".join(e[0] + " ".join(map(pt, e[1:])) for e in s), s[-1][0] == "Z") for s in traces]


def rectangle(a):
    x, y, l, h = (float(a.get(k, 0)) for k in ("x", "y", "width", "height"))
    r = float(a.get("rx", a.get("ry", 0)))
    k = r * .4477
    return chemin(f"M{x + r} {y}H{x + l - r}C{x + l - k} {y} {x + l} {y + k} {x + l} {y + r}V{y + h - r}C{x + l} {y + h - k} {x + l - k} {y + h} {x + l - r} {y + h}"
                  f"H{x + r}C{x + k} {y + h} {x} {y + h - k} {x} {y + h - r}V{y + r}C{x} {y + k} {x + k} {y} {x + r} {y}Z")


def ecrire(nom, source, chemins, active):
    corps = ""
    if active:
        corps = "".join(f'<path fill="#000" fill-opacity=".2" d="{d}"/>' for d, ferme in chemins[:1] if ferme)
    corps += '<path fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d="' + "".join(d for d, _ in chemins) + '"/>'
    with open(SORTIE + nom + ("-actif" if active else "") + ".svg", "w", encoding="utf-8", newline="\n") as f:
        f.write(f'<!-- Hugeicons Free "{source}" (MIT, voir LICENCE-hugeicons.txt), calee par outils/icones.py -->\n'
                f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 18 18" width="18" height="18">{corps}</svg>\n')


with tarfile.open(fileobj=io.BytesIO(urllib.request.urlopen(ARCHIVE, timeout=120).read())) as a:
    noms = a.getnames()
    with open(SORTIE + "LICENCE-hugeicons.txt", "wb") as f:
        f.write(a.extractfile("package/LICENSE.md").read().replace(b"\r\n", b"\n"))
    for nom, source in ICONES.items():
        fiche = f"package/dist/esm/{source}Icon.js"
        if fiche not in noms:
            print("absente :", nom, source)
            continue
        js = a.extractfile(fiche).read().decode()
        traces = []
        for balise, attrs in re.findall(r'\["(\w+)", \{ (.*?) \}\]', js):
            at = dict(re.findall(r'(\w+): "([^"]*)"', attrs))
            traces += (chemin(at["d"]) if balise == "path" else rectangle(at) if balise == "rect"
                       else cercle(float(at["cx"]), float(at["cy"]), float(at.get("r", at.get("rx", 0)))))
        chemins = caler(traces)
        ecrire(nom, source, chemins, False)
        if nom.startswith("menu/"):
            ecrire(nom, source, chemins, True)
print(len(ICONES), "icones")
