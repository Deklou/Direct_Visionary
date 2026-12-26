"""Cross-check documented coverage, reviewed requirements and actual Rust results."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent
REQUIRED = {f"{group}{i:02}" for group, n in (("D", 8), ("T", 10), ("A", 23))
            for i in range(1, n + 1)}


def check(report, matrix=None):
    if matrix is None:
        matrix = (HERE / "coverage.md").read_text(encoding="utf-8")
    pins = json.loads((HERE / "required.json").read_text(encoding="utf-8"))
    return check_recorded(report, matrix, pins)


def check_recorded(report, matrix, pins):
    rows = re.findall(r"^\| ([DTA]\d+) \| (.+)$", matrix, re.MULTILINE)
    if len(rows) != len(REQUIRED) or set(dict(rows)) != REQUIRED or set(pins) != REQUIRED:
        raise ValueError("ID absent, inattendu ou répété dans la matrice ou le contrat")
    results = {}
    for name, result in re.findall(r"^test ([\w:]+) \.\.\. (.*)$", report, re.MULTILINE):
        results.setdefault(name, []).append(result)
    if "test result: FAILED" in report or any("FAILED" in r for r in results.values()):
        raise ValueError("Échec dans la suite")
    for key, row in rows:
        names = re.findall(r"`([\w:]+)`", row)
        if not names or sorted(names) != sorted(set(pins[key])):
            raise ValueError(f"{key} : les témoins ne correspondent pas au contrat")
        for name in names:
            if results.get(name) != ["ok"]:
                raise ValueError(f"{key} : résultat absent, ambigu ou ignoré pour {name}")
    return pins


def revision(ref):
    return subprocess.check_output(["git", "rev-parse", "--verify", ref], text=True).strip()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("report", type=Path)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--build")
    args = parser.parse_args()
    pins = check(args.report.read_text(encoding="utf-8-sig"))
    if args.evidence:
        build = args.build or revision("HEAD")
        if not re.fullmatch("[a-f0-9]{40}", build):
            raise SystemExit("Révision invalide")
        tree = revision("HEAD^{tree}")
        if revision(build + "^{tree}") != tree:
            raise SystemExit("La fusion de test diffère du candidat. Actualiser la branche.")
        proof = dict(build=build, tree=tree, tested=revision("HEAD"),
                     report=hashlib.sha256(args.report.read_bytes()).hexdigest())
        args.evidence.write_text(json.dumps(proof, indent=2), encoding="utf-8")
    print(f"Coverage verified for {len(pins)} rows")
