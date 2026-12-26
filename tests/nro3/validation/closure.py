"""A successful tool run and closure of the original investigation are separate decisions."""
import argparse
from functools import lru_cache
import json
from pathlib import Path
import re
import sys

from campaign import ROOT, git, plain, verify, write_new
from capture import digest, pair, read, require
from endurance import compare_load
from groups import rejection_preserves_active, verify_group
from parity import verify_pairs
from restoration import check_restoration

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_matrix
from witnesses import specific

GUARANTEES = [
    "Première cible et effet attendu", "Conflit local et groupe cohérent",
    "Permutations indépendantes", "Suppression et retour natif", "Entrée invalide",
    "Capacité et reprise", "Coupure franche et silencieuse",
    "Interruption de publication et de fichiers", "Changement de projet et ancien accusé",
    "Fonction native indisponible signalée", "Versions et migrations V24/V25",
]
CONFIGURATIONS = [
    "Sans Visionary", "Live seul", "Autonome seul", "A+B, B+A, puis trois mods",
    "Conflit de champ, priorité, retrait", "Live et un mod", "Live et plusieurs mods",
    "Même identité, superposition et remplacement", "Autre coup, vitesse héritée",
    "Même coup, ID et Part", "Même propriété et retour natif", "Propriétés différentes",
    "Témoin valide avec conflit", "Versions V24/V25 et mod inactif",
    "Remplacement temporaire et hybride", "Suppression", "Champ natif et voisin",
    "Déconnexion", "Reconnexion", "Changement de projet et refus", "Relance éditeur",
    "Redémarrage du jeu", "Ordre réel des inscriptions", "Tiers et conflit connu sur copie",
]
GROUPS = {
    "BSD-A": "Témoin natif, Plante F4–11, XLU F6–9, cape ID 0, vitesse, priorité et ordre inverse",
    "BSD-B": "Même projet, continuation, nouvelle frappe, Rehit, bouclier, deux cibles, son, effet, dégâts",
    "BSD-C": "Changement, coupure, reprise, pause, hitlag, stall, miroir, réapparition et verrous",
    "BSD-D": "Ressources, hybride, costume, article ou transformation, retour menu et redémarrage",
    "LOAD": "Trois paires OFF/ON puis une heure active",
    "RESTORE": "Retour des fichiers autorisés aux empreintes d’origine, sauvegardes conservées",
}
MATRIX = Path(__file__).resolve().parents[1]/"coverage.md"
CONTRACT = {f"G{i:02}": name for i,name in enumerate(GUARANTEES,1)}
CONTRACT.update({f"C{i:02}": name for i,name in enumerate(CONFIGURATIONS,1)})
CONTRACT.update(GROUPS)
CONTRACT.update(dict(re.findall(r"^\| (A\d\d) \| ([^|]+) \|", MATRIX.read_text(encoding="utf-8"), re.M)))
require({k for k in CONTRACT if k.startswith("A")} == {f"A{i:02}" for i in range(1,24)},
        "Périmètre des constats incomplet")
BLOCKERS = {"CI","RESTORE"}

# Tests du contrat et observations complémentaires, sans recopier une capture
# dans chaque garantie. Le dépassement de capacité (G06) se teste sur hôte.
GUARANTEE_TESTS = {
    "G01": ("T10", "D01"),
    "G02": ("T01", "T03", "T04"),
    "G03": ("T02", "T04", "T08", "A12"),
    "G04": ("T05", "T10", "A15"),
    "G05": ("T07", "T09", "A11"),
    "G06": ("T09", "A13"),
    "G09": ("T02", "T06"),
}
LATE_ACK = "game_link::shared_live::tests::nro3_t06_late_installation_never_confirms_the_new_project"
OBSERVATIONS = {
    "A01": ("C13","C20"), "A02": ("C09","C11"), "A03": ("C10","BSD-C"),
    "A04": ("BSD-C",), "A05": ("C13","BSD-C"), "A06": ("C20",),
    "A09": ("BSD-C",), "A10": ("BSD-C",), "A14": ("C19","C21"),
    "A15": ("C17",), "A18": ("C07","C08"), "A20": ("BSD-D",),
    "G01": ("C10", "C13"), "G02": ("C13",), "G03": ("C23",),
    "G04": ("C16", "C17"), "G05": ("C20",), "G09": ("C20", "C21"),
}


def template(build):
    return dict(build=build, items={k:dict(name=name, status="remaining", expected="", observed="",
                limit="", evidence=[], runs=[]) for k,name in CONTRACT.items()})


def attachment(root, name):
    require(isinstance(name,str) and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*",name),
            "Nom de preuve invalide")
    path = plain(root/name)
    require(path.is_file() and path.stat().st_size > 0, f"Preuve absente : {name}")
    return path


def ci(root, build, tree, *, historical=False):
    meta = read(attachment(root,"editor-build.json"))
    report = attachment(root,"editor-tests.txt")
    require(meta["build"] == build and meta["tree"] == tree and digest(report) == meta["report"],
            "Rapport Windows d’un autre arbre ou modifié")
    text = report.read_text(encoding="utf-8-sig")
    if historical:
        # Lire uniquement les données versionnées. Ne jamais importer l'ancien lecteur.
        ref = build + ":tests/nro3/"
        pins = check_matrix.check_recorded(text, git("show",ref+"coverage.md"),
                                           json.loads(git("show",ref+"required.json")))
    else:
        pins = check_matrix.check(text)
    jobs = read(attachment(root,"workflows.json"))
    for name in ("Editor tests","Skyline builds","Live regressions"):
        job = jobs[name]
        require(job["head_sha"] == build and job["conclusion"] == "success"
                and job["name"] == name and job["event"] == "pull_request"
                and job["html_url"] == f"https://github.com/Deklou/Direct_Visionary/actions/runs/{job['id']}",
                f"Contrôle GitHub manquant pour {name}")
    return pins


def report_tests(key, pins):
    names = [name for row in GUARANTEE_TESTS.get(key,(key,)) for name in pins[row]]
    if key == "G09":
        names.append(LATE_ACK)
    return list(dict.fromkeys(names))


def check_report(folder, key, item, note, sources, pins):
    require(pins and not item["runs"] and sources == [folder.absolute()/"editor-tests.txt"],
            "Rapport Windows vérifié et unique requis")
    meta = read(attachment(folder,"editor-build.json"))
    names = report_tests(key,pins)
    require(note["tree"] == meta["tree"] and note["source_sha256"] == meta["report"]
            and note["expected"] == CONTRACT[key] and note["limit"] == item["limit"]
            and sorted(note["witness"].split(" • ")) == sorted(names),
            "Arbre, constat ou tests différents du contrat")
    if key == "G09":
        results = [s for s in sources[0].read_text("utf-8-sig").splitlines()
                   if s.startswith("test "+LATE_ACK+" ")]
        require(results == ["test "+LATE_ACK+" ... ok"], "Accusé tardif non vérifié")


def exclusion(item, key, decisions, build):
    decision = decisions[key]
    require(key not in BLOCKERS and item["status"] == "excluded"
            and decision["build"] == build and decision["id"] == key
            and decision["approved_by"] == "utilisateur" and decision["approved"] is True
            and decision["reason"].strip() and decision["reference"].strip()
            and key in decision["quote"] and item["limit"].strip(), "Accord spécifique absent")


def validate_item(folder, key, item, build, session, pins=None):
    require(item["status"] == "verified" and all(item[k].strip() for k in ("expected","observed","limit"))
            and item["evidence"], "Résultat, limite ou preuve absent")
    sources = []
    for proof in item["evidence"]:
        path = attachment(folder,proof["file"])
        require(digest(path) == proof["sha256"], "Empreinte de preuve différente")
        note = read(path)
        require(note["build"] == build and note["id"] == key and note["outcome"] == "confirmed"
                and note["expected"] == item["expected"] and note["observed"] == item["observed"]
                and note["source"].strip() and note["witness"].strip(), "Témoin étranger ou non concluant")
        source = attachment(folder,note["source"])
        sources.append(source)
        require(source != path and digest(source) == note["source_sha256"], "Source brute absente ou altérée")
    names = item["runs"]
    require(isinstance(names,list) and len(names) == len(set(names))
            and all(re.fullmatch("[a-zA-Z0-9_-]+", n) for n in names),
            "Référence de session invalide")
    if key.startswith("A") or key in GUARANTEE_TESTS:
        check_report(folder,key,item,note,sources,pins)
        return
    if key == "LOAD":
        require(len(sources) == len(names) and
                {digest(s) for s in sources} == {digest(plain(folder/n/"memory.json")) for n in names},
                "Mesures mémoire des séances absentes")
        compare_load([folder/n for n in names], build)
        return
    if key == "RESTORE":
        require(names and len(sources) == 1, "Inventaire global des séances absent")
        check_restoration(folder, names, build, note, read(sources[0]))
        return
    if key in {"C02","C03","C06","C18","C19","C20","C23","BSD-A","BSD-C"}:
        require(len(sources) == len(names) and
                {digest(s) for s in sources} == {digest(plain(folder/n/"diag.txt")) for n in names},
                "Journaux des séances absents ou différents")
    trials = [session(n) for n in names]
    specific(folder,key,sources,names,trials,build)
    if (key.startswith("C") and key not in {"C01","C14","C24"}) or key.startswith("BSD-"):
        require(trials and all(rows for _,rows in trials), "Capture en jeu absente")
        require(all(p["registered"] is not None for p,_ in trials), "Inscriptions non vérifiées")
        require(len({p["config"]["run"] for p,_ in trials}) == len(names), "Capture réutilisée")
    if key in {"C02","C03","C06","C07"}:
        require(any((p["mode"] == "standalone" and len(p["registered"]) == 1) if key == "C03"
                    else (p["mode"] == "live" and min(2,len(p["registered"])) ==
                          {"C02":0,"C06":1,"C07":2}[key] and any(r["event"] == "installed" for r in rows))
                    for p,rows in trials), "Composition non démontrée")
    if key in {"C04","C23"}:
        orders = {tuple(p["registered"]) for p,_ in trials}
        require(any(len(ids) >= 2 and len(set(ids)) == len(ids) and ids[::-1] in orders for ids in orders)
                and (key != "C04" or any(len(set(ids)) >= 3 for ids in orders)),
                "Ordres inversés ou troisième mod manquants")
    if key in {"C18","C19","C20","BSD-C"}:
        require(any(any(r["event"] == "restored" for r in rows) and
                    (key not in {"C19","BSD-C"} or len({r["client"] for r in rows if r["event"]=="installed"}) >= 2)
                    and (key != "C20" or rejection_preserves_active(rows))
                    for _,rows in trials), "Transition Live manquante")
    if key in {"C22","BSD-D"}:
        require(len(names) >= 2, "Redémarrage non établi")
    if key in {"BSD-A","BSD-C"}:
        verify_group(key,trials)
    if key == "BSD-B":
        verify_pairs(folder,names,trials,sources)


ERRORS = (ValueError, KeyError, TypeError, IndexError, AttributeError, OSError, ArithmeticError)


def audit(folder, build, tree, decisions=None, *, historical=False):
    spec = read(folder/"closure.json")
    items = spec["items"]
    require(spec["build"] == build and set(items) == set(CONTRACT), "Révision ou périmètre différent")
    decisions = decisions or {}
    require(set(decisions) == {k for k,item in items.items() if item["status"] == "excluded"},
            "Décisions et exclusions différentes")
    remaining, excluded, pending = {}, [], []

    @lru_cache(maxsize=4)
    def session(name):
        return verify(folder/name, build)

    pins = None
    try:
        pins = ci(folder,build,tree,historical=historical)
    except ERRORS as error:
        remaining["CI"] = str(error)
    for key, name in CONTRACT.items():
        item = items[key]
        try:
            if not (historical and item["status"] == "remaining"):
                require(item["name"] == name, "Engagement modifié")
            if item["status"] == "excluded":
                exclusion(item,key,decisions,build)
                excluded.append(key)
            elif item["status"] == "remaining":
                remaining[key] = item["limit"] or "à établir"
                pending.append(key)
            else:
                validate_item(folder,key,item,build,session,pins)
        except ERRORS as error:
            remaining[key] = str(error)
    waiting = {}
    if "BSD-A" not in remaining and "BSD-A" not in excluded:
        # La campagne doit contenir les séances qui établissent chaque résultat.
        used = set(items["BSD-A"]["runs"])
        needed = ("C01","C04","C05","C09","C13","C15","C20","C23")
        missing = [k for k in needed if k in remaining or k in excluded or not used.issuperset(items[k]["runs"])]
        if missing:
            waiting["BSD-A"] = missing
            remaining["BSD-A"] = "Témoins de campagne absents • " + ", ".join(missing)
    for key, dependencies in OBSERVATIONS.items():
        if key in remaining or key in excluded:
            continue
        missing = [k for k in dependencies if k in remaining or k in excluded]
        if missing:
            remaining[key] = "Observation complémentaire requise • " + ", ".join(missing)
            waiting[key] = missing
    if "RESTORE" not in remaining:
        used = {n for key,item in items.items() if key != "RESTORE" and key not in remaining
                and key not in excluded for n in item["runs"]}
        if not used or set(items["RESTORE"]["runs"]) != used:
            remaining["RESTORE"] = "Restaurations différentes des séances retenues"
    verified = [k for k in CONTRACT if k not in remaining and k not in excluded]
    return dict(build=build, tree=tree, verified=verified, pending=pending, waiting=waiting,
                rejected=[k for k in remaining if k not in pending and k not in waiting],
                remaining=remaining, excluded=excluded, ready=not historical and not remaining)


def history(result, folders):
    """Les rapprochements guident la revue. Ils ne modifient jamais le verdict du candidat."""
    past = {}
    for folder in folders:
        build = read(attachment(folder,"editor-build.json"))["build"]
        require(re.fullmatch("[0-9a-f]{40}",build) and build != result["build"] and build not in past,
                "Révision historique absente, courante ou répétée")
        tree = git("rev-parse","--verify",build+"^{tree}")
        old = audit(folder,build,tree,historical=True)
        require("CI" not in old["remaining"], "CI historique non vérifiée • "+build)
        same = tree == result["tree"]
        changes = [] if same else git("diff","--name-only",tree,result["tree"],"--").splitlines()
        reader_only = bool(changes) and all(f == "tests/nro3/check_matrix.py" or
                  f.startswith("tests/nro3/validation/") for f in changes)
        past[build] = dict(tree=tree, same_tree=same, validation_only=reader_only,
                           verified=old["verified"], rejected=old["rejected"],
                           pending=old["pending"], waiting=old["waiting"], excluded=old["excluded"])
    result["history"] = past
    result["review"] = {}
    for build, entry in past.items():
        for key in entry["verified"]:
            if key in result["remaining"]:
                result["review"].setdefault(key,[]).append(build)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("--init", action="store_true")
    cli.add_argument("--decisions", type=Path)
    cli.add_argument("--history", action="append", type=Path, default=[],
                     help="Dossier antérieur à comparer sans transférer ses validations (répétable)")
    cli.add_argument("--merged", help="Commit de fusion vérifié sur main")
    args = cli.parse_args()
    folder = plain(args.folder)
    require(ROOT != folder and ROOT not in folder.parents, "Dossier privé hors dépôt requis")
    build = git("rev-parse","HEAD")
    if args.init:
        require(not args.history, "Relire les archives après initialisation")
        folder.mkdir(parents=True,exist_ok=True)
        write_new(folder/"closure.json",template(build))
    else:
        require(not git("status","--porcelain","--",".",":(exclude)dev.ps1"),"Sources modifiées")
        tree = git("rev-parse","HEAD^{tree}")
        if args.merged:
            require(re.fullmatch("[a-f0-9]{40}",args.merged)
                    and git("rev-parse",args.merged+"^{tree}") == tree
                    and git("merge-base",args.merged,"origin/main") == args.merged,
                    "Arbre de fusion différent du candidat")
        result = audit(folder,build,tree,read(args.decisions) if args.decisions else None)
        if args.history:
            archives = [plain(p) for p in args.history]
            require(all(p != ROOT and ROOT not in p.parents for p in archives), "Archives hors dépôt requises")
            history(result,archives)
        print(json.dumps(result, indent=2, ensure_ascii=False))
        sys.exit(0 if result["ready"] else 1)
