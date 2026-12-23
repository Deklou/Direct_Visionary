"""Controle de la transition #70 vers #71. Le deploiement demande --deployer."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

BASE = "931ddb6420e789fc0960278b901562a972ebc09d"
BRANCH = "test/priorites-absentes"
HEAD = "23fb4baf3c06883115f46a339826aca54544a508"
START = {"main": BASE, BRANCH: HEAD,
         "test/nro3-restauration": "263423f3fba6cd29fab292aa41040f06100f2ecd"}


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def closed(name):
    listing = subprocess.check_output(["tasklist.exe", "/FI", "IMAGENAME eq " + name, "/FO", "CSV", "/NH"])
    check(name.encode().lower() not in listing.lower(), "Ferme " + name + " avant de continuer.")


def reference_mods(sd):
    signatures = []
    for name in ("dr_mario", "marth"):
        folder = sd / "ultimate/mods" / name
        raw = (folder / "runtime_rules.json").read_bytes()
        signatures.append((hashlib.sha256(raw).hexdigest(), digest(folder / "plugin.nro")[:16]))
    data = json.dumps(signatures, separators=(",", ":")).encode()
    check(hashlib.sha256(data).hexdigest() == "0884cc924f5a09515aaec1a7afc5671c0e3b50638dfac21d8f9593389228586e",
          "Les mods ne correspondent pas a la reference.")
    try:
        (sd / "slight/visionary-priorities-v1.json").lstat()
    except FileNotFoundError:
        return
    raise ValueError("Fichier de priorites present. Conserve-le, le test ne correspond plus.")


def sd_path(repo):
    script = (repo / "dev.ps1").read_text("utf-8-sig")
    paths = re.findall(r"(?m)^[ \t]*\$portable[ \t]*=[ \t]*'([^'\r\n]+)'[ \t]*$", script)
    check(len(paths) == 1, "Cible portable introuvable ou ambigue dans dev.ps1.")
    root = Path(paths[0])
    check(root.is_absolute() and root.name.lower() == "portable"
          and root.parent.name.lower() == "ryujinx-1.1.1403-bsd-test-win-x64",
          "La cible de dev.ps1 ne correspond pas a Ryujinx BSD.")
    return root / "sdcard"


def preflight(repo):
    closed("visionary.exe")
    closed("Ryujinx.exe")
    sd = sd_path(repo)
    check((sd / "slight/debug/off.txt").read_text("utf-8-sig").strip() == "acmd", "Profil acmd non confirme.")
    reference_mods(sd)
    plugins = sd / "atmosphere/contents/01006A800016E000/romfs/skyline/plugins"
    check({f.name.lower() for f in plugins.glob("*.nro")} == {
        "lib_effect_viewer.nro", "libarcropolis.nro", "libnro_hook.nro", "libsmashline_plugin.nro"
    }, "Liste des plugins differente de la reference.")
    check(digest(plugins / "lib_effect_viewer.nro") == "7db1b1267ce54b3d9545d7a9a2fa010681ddfd564f4a7b946248a9adff754b68",
          "Le NRO installe ne correspond pas a la serie precedente.")
    owners = {}
    for folder in (sd / "ultimate/mods").iterdir():
        if not folder.is_dir() or folder.name.startswith("."):
            continue
        for path in folder.rglob("*"):
            if path.suffix.lower() not in (".prc", ".eff", ".prcxml", ".prcx", ".prcst", ".msbt", ".xmsbt") or not path.is_file():
                continue
            key = path.relative_to(folder).as_posix().lower()
            key = re.sub(r"\.prc(?:xml|x|st)$", ".prc", key)
            if key.endswith(".xmsbt"):
                key = key[:-6] + ".msbt"
            check(owners.setdefault(key, folder) == folder, "Plusieurs mods fournissent " + key)

    def git(*args):
        return subprocess.check_output(["git", "-C", str(repo), *args]).decode("utf-8-sig").strip()

    branch = git("branch", "--show-current")
    check(branch in START and git("rev-parse", "HEAD") == START[branch], "Branche ou revision locale inattendue.")
    check(re.fullmatch(r"https://github\.com/Deklou/Direct_Visionary(?:\.git)?/?",
                       git("remote", "get-url", "origin"), re.I), "Origine Git inattendue.")
    check(git("status", "--porcelain") == "M dev.ps1", "Modifications locales inattendues.")
    original = git("show", "HEAD:dev.ps1").replace("\r\n", "\n")
    expected = re.sub(r"(?m)^(\$portable = )'[^'\n]+'$", lambda m: m[1] + "'" + str(sd.parent) + "'", original)
    check((repo / "dev.ps1").read_text("utf-8-sig").strip() == expected, "dev.ps1 modifie hors cible BSD.")
    return branch, sd


def deploy(repo):
    branch, sd = preflight(repo)
    print("Cible BSD et Live #70 verifies. Priorites absentes.", flush=True)

    def run(script, *args):
        subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                        "-File", str(repo / script), *args], cwd=repo, check=True)

    if branch != BRANCH:
        run("sync.ps1")
        check(preflight(repo) == ("main", sd), "Synchronisation ou cible BSD a verifier.")
    print("Test #71 sur", sd, flush=True)
    run("test.ps1", "-Branch", BRANCH, "-Commit", HEAD, "-Mode", "All")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("repo", type=Path)
    parser.add_argument("--deployer", action="store_true")
    args = parser.parse_args()
    try:
        repo = args.repo.resolve(strict=True)
        if args.deployer:
            deploy(repo)
        else:
            print("Controle OK", *preflight(repo))
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        raise SystemExit("Arret du test #71 - " + str(exc))
