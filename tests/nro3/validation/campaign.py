"""Local-only campaigns. The only SD file this tool creates is its own capture request."""
import argparse
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import stat
import subprocess

from capture import assess, compare, describe, digest, parse, read, require, validate

ROOT = Path(__file__).resolve().parents[3]
PLUGINS = Path("atmosphere/contents/01006A800016E000/romfs/skyline/plugins")
LIVE = PLUGINS / "lib_effect_viewer.nro"
ARM = Path("slight/validation-v1.json")
DIAG = Path("slight/diag.txt")
OFF = Path("slight/debug/off.txt")
PRIORITIES = Path("slight/visionary-priorities-v1.json")
MODS = Path("ultimate/mods")


def plain(path):
    path = path.absolute()
    require(".." not in path.parts, "Chemin relatif ambigu")
    for item in (path, *path.parents):
        require(not item.is_symlink() and (not item.exists() or not
                getattr(item.lstat(), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT),
                f"Lien ou jonction refusé : {item}")
    return path


def closed():
    if os.name == "nt":
        status = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                                 "if (Get-Process Ryujinx*,visionary -ErrorAction SilentlyContinue) { exit 1 }; exit 0"])
        require(status.returncode == 0, "Fermer Ryujinx et Visionary avant cette opération")


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args], text=True).strip()


def default_sd():
    paths = re.findall(r"(?m)^\$portable = '([^'\r\n]+)'$", (ROOT/"dev.ps1").read_text("utf-8-sig"))
    require(len(paths) == 1 and Path(paths[0]).is_absolute()
            and Path(paths[0]).parent.name.lower() == "ryujinx-1.1.1403-bsd-test-win-x64",
            "Cible BSD absente ou ambiguë")
    return Path(paths[0]) / "sdcard"


def inventory(sd):
    require(sd.name.lower() == "sdcard" and sd.parent.name.lower() == "portable"
            and plain(sd / OFF).read_text("utf-8-sig").strip().lower() == "acmd",
            "Cible portable ou profil acmd incompatible")
    files = [sd / OFF]
    if plain(sd / PRIORITIES).exists():
        files.append(sd / PRIORITIES)
    for folder in (sd / PLUGINS, sd / MODS):
        require(plain(folder).is_dir(), f"Dossier absent : {folder}")
        for path in folder.rglob("*"):
            if plain(path).is_file():
                files.append(path)
    return {f.relative_to(sd).as_posix(): digest(f) for f in sorted(files)}


def write_new(path, data):
    with plain(path).open("x", encoding="utf-8", newline="\n") as f:
        json.dump(data, f, allow_nan=False, sort_keys=True, indent=2)
        f.write("\n")


def prepare(sd, out, build, mode, scenario=None, project=None):
    closed()
    sd, out = plain(sd), plain(out)
    require(sd.parent not in out.parents and ROOT not in out.parents and not out.exists(),
            "Choisir un nouveau dossier hors dépôt et hors installation")
    before = inventory(sd)
    require((LIVE.as_posix() in before) == (mode != "standalone"), "Présence du plugin Live incompatible")
    require(not plain(sd / ARM).exists(), "Une capture est déjà armée")
    diagnostic = plain(sd / DIAG)
    config = dict(kind=81, motion=59565922613, bones=[], ticks=3600, stride=1)
    spec = read(scenario) if scenario else {}
    require(set(spec) <= {"filter", "checks", "partial", "registered", "script", "limits"},
            "Clé de scénario inconnue")
    require(set(spec.get("filter", {})) <= set(config), "Filtre inconnu")
    config.update(spec.get("filter", {}), run=secrets.token_hex(16), build=build)
    validate(config)
    require(not spec.get("checks") or project, "Projet de référence manquant")
    require(not project or (plain(project).is_file() and project.name == "modproject.json"),
            "Utiliser une copie nommée modproject.json")
    out.mkdir(parents=True)
    if project:
        shutil.copyfile(project, out/"modproject.json")
        require(digest(out/"modproject.json") == digest(project), "Copie du projet différente")
    plan = dict(sd=str(sd), before=before, config=config, mode=mode,
                previous=digest(diagnostic) if diagnostic.exists() else None,
                checks=spec.get("checks", []), partial=spec.get("partial", False),
                registered=spec.get("registered"), script=spec.get("script"),
                limits=spec.get("limits"), project=digest(out/"modproject.json") if project else None)
    write_new(out/"plan.json", plan)
    write_new(out/"start.json", {"plan": digest(out/"plan.json")})
    if mode != "off":
        write_new(sd / ARM, config)
    return plan


def load_plan(out):
    require(read(plain(out/"start.json"))["plan"] == digest(plain(out/"plan.json")),
            "Plan modifié après préparation")
    plan = read(out/"plan.json")
    if plan["project"]:
        require(digest(plain(out/"modproject.json")) == plan["project"], "Projet de référence modifié")
    validate(plan["config"])
    return plan


def cleanup(sd, plan):
    path = plain(sd / ARM)
    if plan["mode"] == "off":
        require(not path.exists(), "Le témoin sans mesure a été armé")
    else:
        expected = json.dumps(plan["config"], sort_keys=True, indent=2) + "\n"
        require(path.read_bytes() == expected.encode(), "Capture étrangère ou modifiée, fichier conservé")
        path.unlink()


def collect(out, cancel=False):
    closed()
    plan = load_plan(out)
    sd = plain(Path(plan["sd"]))
    require(not plain(out/"finish.json").exists(), "Campagne déjà terminée")
    if not cancel:
        diag = plain(sd/DIAG)
        archive = plain(out/"diag.txt")
        if not archive.exists():
            with diag.open("rb") as src, archive.open("xb") as dst:
                shutil.copyfileobj(src, dst)
        require(digest(diag) == digest(archive) != plan["previous"], "Journal ancien ou modifié")
    cleanup(sd, plan)
    after = inventory(sd)
    extra = {name:digest(plain(out/name)) for name in ("client.json","memory.json") if (out/name).exists()}
    write_new(out/"finish.json", dict(after=after, removed=not (sd / ARM).exists(), cancelled=cancel, extra=extra,
              plan=digest(out/"plan.json"), diag=None if cancel else digest(archive)))
    require(plan["before"] == after, "Plugins, priorités, profil ou mods modifiés pendant la campagne")


def verify(out, build=None):
    plan = load_plan(out)
    end = read(plain(out/"finish.json"))
    require(end["removed"] is True and end["cancelled"] is False
            and end["plan"] == digest(out/"plan.json") and end["after"] == plan["before"]
            and end["diag"] == digest(plain(out/"diag.txt")) != plan["previous"],
            "Campagne annulée, altérée ou restauration non vérifiée")
    require(end["extra"] == {name:digest(plain(out/name)) for name in ("client.json","memory.json")
                            if (out/name).exists()}, "Mesures modifiées après la collecte")
    config = plan["config"]
    require(build is None or build == config["build"], "Campagne d’une autre révision")
    raw = (out/"diag.txt").read_text(encoding="utf-8-sig")
    ids = re.findall(r"^NRO2 registered ([0-9a-f]{32})$", raw, re.M)
    if plan["registered"] is not None:
        require(ids == plan["registered"], "Ordre ou identité des mods inattendu")
    if plan["mode"] == "off":
        if plan["script"]:
            from playback import verify_script
            verify_script(plan, [], read(out/"client.json"))
        require("V75 " not in raw and re.findall(r"^build=(.+)$", raw, re.M) == ["nro3-" + config["build"]],
                "Mesure active ou mauvais build pendant le témoin")
        return plan, []
    rows = parse(raw, config, plan["mode"] == "live")
    if plan["script"]:
        from playback import verify_script
        verify_script(plan, rows, read(out/"client.json"))
    if plan["checks"]:
        assess(rows, plan)
    return plan, rows


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    subs = cli.add_subparsers(dest="action", required=True)
    for action in ("arm", "collect", "cancel", "report", "pair"):
        cmd = subs.add_parser(action)
        cmd.add_argument("out", type=Path)
        if action == "arm":
            cmd.add_argument("--sd", type=Path)
            cmd.add_argument("--mode", choices=["live","standalone","off"], default="live")
            cmd.add_argument("--scenario", type=Path)
            cmd.add_argument("--project", type=Path)
        if action == "pair":
            cmd.add_argument("solo", type=Path)
    args = cli.parse_args()
    out = args.out
    if args.action == "arm":
        sd = args.sd or default_sd()
        require(not git("status", "--porcelain", "--", ".", ":(exclude)dev.ps1"),
                "Modifications locales hors dev.ps1")
        if args.mode != "standalone":
            built = ROOT/"plugins/slight_replica/target/aarch64-skyline-switch/release"/LIVE.name
            require(digest(plain(sd/LIVE)) == digest(built), "NRO différent du build local")
        prepare(sd, out, git("rev-parse","HEAD"), args.mode, args.scenario, args.project)
        print("Préparation terminée. Démarrer Smash et entrer en entraînement.")
        return
    if args.action in ("collect", "cancel"):
        collect(out, args.action == "cancel")
        if args.action == "cancel":
            print("Mesure annulée, empreintes vérifiées.")
            return
    plan, rows = verify(out)
    if args.action == "pair":
        compare((plan, rows), verify(args.solo))
        print("Les fenêtres prévues correspondent dans les deux modes.")
    else:
        print(json.dumps(describe(rows), ensure_ascii=False))
        print("Fenêtres contrôlées." if plan["checks"] else "Inventaire seul, aucun coup validé.")


if __name__ == "__main__":
    main()
