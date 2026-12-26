"""Comparaison hors jeu de deux compilations Skyline dans le même environnement CI."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

MODES = ("live", "autonome", "hybride")
METADATA = "nro3-"


def check(ok, why):
    if not ok:
        raise ValueError(why)


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def build(store, rev):
    check(re.fullmatch("[0-9a-f]{40}", rev) and git("rev-parse", "HEAD") == rev, "Révision inattendue")
    check(not git("status", "--porcelain"), "Répertoire modifié")
    root = Path("plugins/slight_replica").resolve()
    destination = store / rev
    destination.mkdir()
    target = root / "target"
    check(not target.exists(), "Le dossier de compilation doit être neuf")
    src = root / "src/standalone_probe.json"
    rules = dict(abi=1, id="0"*31+"1", requires=["runtime-v1"], scripts="", files={},
                 rules=json.loads(src.read_text()))
    manifest = store / "runtime_rules.json"
    manifest.write_text(json.dumps(rules, separators=(",", ":"), sort_keys=True))
    effects = store / "effects.rs"
    effects.write_text("pub fn install() {}\n")
    off = store / "off.txt"
    off.write_text("acmd\n")
    env = dict(os.environ, RUSTFLAGS="-C link-arg=-Wl,--gc-sections",
               CARGO_TARGET_DIR=str(target), CARGO_TERM_COLOR="never")
    folder = target / "aarch64-skyline-switch" / "release"
    output = folder / "lib_effect_viewer.nro"
    stamp = rev.encode()
    print("Révision", rev, "arbre", git("rev-parse", "HEAD^{tree}"), flush=True)
    for mode in MODES:
        if mode == "live":
            cmd = ["python3", "tools/build_plugin.py", "--debug-off", str(off)]
        else:
            env["VISIONARY_RUNTIME_RULES"] = str(manifest)
            flags = "shared-runtime,effect-transform-test"
            if mode == "hybride":
                flags += ",standalone-source-effects"
                env["VISIONARY_STANDALONE_SOURCE"] = str(effects)
            cmd = ["cargo", "skyline", "build", "--release", "--features", flags]
        subprocess.run(cmd, check=True, cwd=root, env=env)
        payload = output.read_bytes()
        check(stamp in payload and b"visionary_register_v1" in payload, "Marquage absent")
        check(not git("diff", "--name-only", "HEAD"), "Sources ou dépendances modifiées")
        (destination / mode).write_bytes(payload)
        print(mode, len(payload), hashlib.sha256(payload).hexdigest(),
              "révision", payload.count(stamp), "marqueurs", payload.count(METADATA.encode()+stamp), flush=True)
        deps = folder / "lib_effect_viewer.d"
        if deps.exists():
            rs = deps.read_text()
            check(not any("/"+f in rs for f in ("src/mod_project.rs", "src/mod_export.rs",
                       "src/app/standalone_runtime/shared_export.rs")), "Source éditeur utilisée")
            print("Fichier de dépendances", mode, "contrôlé", flush=True)


def positions(data, stamp):
    return [m.start() for m in re.finditer(stamp.encode(), data)]


def compare(first, second, before, after):
    """Sépare les occurrences exactes du SHA des autres différences, sans réécriture."""
    p, q = positions(first, before), positions(second, after)
    check(p and q and after.encode() not in first and before.encode() not in second,
          "Révisions absentes ou mélangées")
    skip = {i for start in set(p).intersection(q) for i in range(start, start+40)}
    total, outside = abs(len(first)-len(second)), []
    for i, (a, b) in enumerate(zip(first, second)):
        if a != b and i not in skip:
            total += 1
            if len(outside) < 48:
                outside.append(i)
    print("Tailles", len(first), len(second), "positions des SHA", p, q,
          "octets différents hors SHA aux mêmes positions", total, "premiers écarts", outside)
    return total == 0 and p == q


def describe_diff(first, second, before, after):
    """Classer les différences d’un NRO sans toucher aux fichiers produits."""
    from struct import unpack_from
    from collections import Counter
    check(len(first) == len(second) and first[16:20] == second[16:20] == b"NRO0", "Formats différents")
    header = first[16:64]
    check(second[16:64] == header and unpack_from("<I", first, 24)[0] == len(first), "Segments différents")
    text, size, const, length = unpack_from("<IIII", first, 32)
    check(text == 0 and size == const and const+length <= len(first), "Bornes inattendues")
    # Dans l’en-tête écrit par linkle, l’identifiant de compilation suit les champs BSS et réservé.
    differences = {i for i, (x, y) in enumerate(zip(first, second)) if x != y}
    build_id = differences.intersection(range(64, 96))
    print("Identifiants de compilation", first[64:96].hex(), second[64:96].hex())
    p = positions(first, before)
    check(p == positions(second, after) and len(p) == 2, "Emplacements de révision différents")
    check(all(const <= i <= const+length-40 for i in p), "Marquage en dehors des constantes")
    literals = differences.intersection(i for start in p for i in range(start, start+40))
    todo = differences - build_id - literals
    # MOVZ et MOVK contiennent chacun deux octets de données. Le registre, le décalage
    # et l’opération doivent rester strictement égaux. Retrouver les 20 paires du SHA.
    expected = Counter((before.encode()[i:i+2], after.encode()[i:i+2]) for i in range(0,40,2))
    moves, operands = [], Counter()
    for pos in sorted({i & ~3 for i in todo if 128 <= i < size}):
        a, b = [unpack_from("<I", blob, pos)[0] for blob in (first, second)]
        if (a ^ b) & ~(0xffff << 5) or (a & 0x7f800000) not in (0x52800000, 0x72800000):
            continue
        chunk = tuple(((word >> 5) & 0xffff).to_bytes(2, "little") for word in (a, b))
        if chunk not in expected:
            continue
        operands[chunk] += 1
        moves.append((pos,a & 31,16*((a>>21)&3),chunk[0].decode(),chunk[1].decode()))
    unchanged = Counter({k:v for k,v in expected.items() if k[0] == k[1]})
    exact = operands + unchanged == expected
    explained = todo.intersection(i for move in moves for i in range(move[0],move[0]+4))
    residual = sorted(todo - explained)
    print("Constantes de révision", moves, "paires complètes", exact)
    print("Écarts par catégorie", len(differences), "identifiant",len(build_id),
          "chaînes",len(literals),"instructions",len(explained),"autres",len(residual))
    if residual:
        print("Positions non classées", residual[:80])
    return exact and not residual




def main():
    store = Path(os.environ["RUNNER_TEMP"]) / "impact-visionary"
    store.mkdir(exist_ok=True)
    args = sys.argv[1:]
    if len(args) == 1:
        build(store, args[0])
        return
    before, after = args
    check(before != after and all(re.fullmatch("[0-9a-f]{40}", x) for x in args), "Couple invalide")
    for mode in MODES:
        print("Comparaison", mode)
        same = compare((store/before/mode).read_bytes(), (store/after/mode).read_bytes(), before, after)
        print("Identique hors révision littérale", mode, same)
        known = describe_diff((store/before/mode).read_bytes(), (store/after/mode).read_bytes(), before, after)
        print("Classification complète", mode, known)
    print("Comparaison CI sur entrées communes. Les binaires locaux et les séances restent distincts.")


if __name__ == "__main__":
    main()
