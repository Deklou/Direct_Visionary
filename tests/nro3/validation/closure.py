"""A successful tool run and closure of the original investigation are separate decisions."""
import argparse
from functools import lru_cache
import json
from pathlib import Path
import re
import sys

from campaign import ROOT, git, plain, verify, write_new
from capture import compare, digest, read, require
from endurance import compare_load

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


def template(build):
    return dict(build=build, items={k:dict(name=name, status="remaining", expected="", observed="",
                limit="", evidence=[], runs=[]) for k,name in CONTRACT.items()})


def attachment(root, name):
    require(isinstance(name,str) and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*",name),
            "Nom de preuve invalide")
    path = plain(root/name)
    require(path.is_file() and path.stat().st_size > 0, f"Preuve absente : {name}")
    return path


def ci(root, build, tree):
    meta = read(attachment(root,"editor-build.json"))
    report = attachment(root,"editor-tests.txt")
    require(meta["build"] == build and meta["tree"] == tree and digest(report) == meta["report"],
            "Rapport Windows d’un autre arbre ou modifié")
    check_matrix.check(report.read_text(encoding="utf-8-sig"))
    jobs = read(attachment(root,"workflows.json"))
    for name in ("Editor tests","Skyline builds","Live regressions"):
        job = jobs[name]
        require(job["head_sha"] == build and job["conclusion"] == "success"
                and job["name"] == name and job["event"] == "pull_request"
                and job["html_url"] == f"https://github.com/Deklou/Direct_Visionary/actions/runs/{job['id']}",
                f"Contrôle GitHub manquant pour {name}")


def exclusion(item, key, decisions, build):
    decision = decisions[key]
    require(key not in BLOCKERS and item["status"] == "excluded"
            and decision["build"] == build and decision["id"] == key
            and decision["approved_by"] == "utilisateur" and decision["approved"] is True
            and decision["reason"].strip() and decision["reference"].strip()
            and key in decision["quote"] and item["limit"].strip(), "Accord spécifique absent")


def validate_item(folder, key, item, build, session):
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
    require(len(names) == len(set(names)) and all(re.fullmatch("[a-zA-Z0-9_-]+", n) for n in names),
            "Référence de session invalide")
    if key == "LOAD":
        compare_load([folder/n for n in names], build)
        return
    if key == "RESTORE":
        require(note["before"] and note["before"] == note["after"] and
                all(re.fullmatch("[0-9a-f]{64}", s) for s in note["before"].values())
                and note["backups_kept"] is True, "Restauration globale non prouvée")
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
                    and (key != "C20" or any(r["event"] == "refused" for r in rows))
                    for _,rows in trials), "Transition Live manquante")
    if key in {"C22","BSD-D"}:
        require(len(names) >= 2, "Redémarrage non établi")
    if key in {"BSD-A","BSD-C"}:
        require(any(p["checks"] and p["script"] for p,_ in trials), "Témoins programmés absents")
    if key == "BSD-B":
        require(len(trials) >= 2 and len(trials)%2 == 0, "Paire de captures manquante")
        for a,b in zip(trials[::2],trials[1::2]):
            require(a[0]["script"] and b[0]["registered"], "Origine Live ou autonome non établie")
            compare(a,b)


ERRORS = (ValueError, KeyError, TypeError, IndexError, AttributeError, OSError)


def audit(folder, build, tree, decisions=None):
    spec = read(folder/"closure.json")
    items = spec["items"]
    require(spec["build"] == build and set(items) == set(CONTRACT), "Révision ou périmètre différent")
    decisions = decisions or {}
    require(set(decisions) == {k for k,item in items.items() if item["status"] == "excluded"},
            "Décisions et exclusions différentes")
    remaining, excluded = {}, []

    @lru_cache(maxsize=4)
    def session(name):
        return verify(folder/name, build)

    try:
        ci(folder,build,tree)
    except ERRORS as error:
        remaining["CI"] = str(error)
    for key, name in CONTRACT.items():
        item = items[key]
        try:
            require(item["name"] == name, "Engagement modifié")
            if item["status"] == "excluded":
                exclusion(item,key,decisions,build)
                excluded.append(key)
            elif item["status"] == "remaining":
                remaining[key] = item["limit"] or "à établir"
            else:
                validate_item(folder,key,item,build,session)
        except ERRORS as error:
            remaining[key] = str(error)
    return dict(build=build, remaining=remaining, excluded=excluded, ready=not remaining)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument("--init", action="store_true")
    cli.add_argument("--decisions", type=Path)
    cli.add_argument("--merged", help="Commit de fusion vérifié sur main")
    args = cli.parse_args()
    folder = plain(args.folder)
    require(ROOT != folder and ROOT not in folder.parents, "Dossier privé hors dépôt requis")
    build = git("rev-parse","HEAD")
    if args.init:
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
        print(json.dumps(result, indent=2, ensure_ascii=False))
        sys.exit(0 if result["ready"] else 1)
