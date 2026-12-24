"""Short Windows BSD pilot. Explicit install, verified backup and return to the original NRO."""
import argparse
from datetime import datetime
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

from campaign import (ARM, DIAG, LIVE, ROOT, closed, collect, default_sd, git, inventory,
                      plain, prepare, verify, write_new)
from capture import decode, describe, digest, read, require


def replace_live(sd, source, expected, target):
    closed()
    dest = plain(sd/LIVE)
    require(source.is_file() and digest(plain(source)) == target and digest(dest) == expected,
            "NRO source ou destination modifié")
    with tempfile.NamedTemporaryFile(dir=dest.parent, delete=False, suffix=".tmp") as tmp:
        staged = Path(tmp.name)
        try:
            with source.open("rb") as src:
                shutil.copyfileobj(src,tmp)
            tmp.flush()
            os.fsync(tmp.fileno())
        except BaseException:
            tmp.close()
            staged.unlink()
            raise
    try:
        require(digest(staged) == target and digest(dest) == expected, "NRO temporaire ou original différent")
        closed()
        os.replace(staged,dest)
        require(digest(dest) == target, "Remplacement non vérifié")
    finally:
        staged.unlink(missing_ok=True)


def restore(sd, folder):
    closed()
    info = read(plain(folder/"backup.json"))
    require(info["sd"] == str(sd), "Sauvegarde destinée à une autre installation")
    old, new = info["before"][LIVE.as_posix()], info["candidate"]
    require(digest(plain(folder/"original.nro")) == old and digest(plain(sd/LIVE)) in (old,new),
            "Sauvegarde ou NRO modifié, restauration interrompue")
    run = folder/"pilot"
    try:
        if plain(sd/ARM).exists():
            collect(run,cancel=True)
    finally:
        if digest(sd/LIVE) != old:
            replace_live(sd,folder/"original.nro",new,old)
    after = inventory(sd)
    require(after == info["before"], "Écart d’inventaire après retour au NRO d’origine")
    if not plain(folder/"restored.json").exists():
        write_new(folder/"restored.json", dict(build=info["build"], before=info["before"],
                  after=after, backups_kept=True))
    print("NRO d’origine restauré. Empreintes vérifiées.")


def trial(sd, config):
    print("Démarre Smash et entre en entraînement avec un adversaire. Laisse Visionary fermé.")
    deadline = time.monotonic()+600
    offset = 0
    editor = None
    while time.monotonic() < deadline:
        time.sleep(1)
        path = plain(sd/DIAG)
        if not path.is_file():
            continue
        with path.open("rb") as src:
            if ("build=nro3-"+config["build"]).encode() not in src.read(256):
                continue
            src.seek(offset)
            for line in src:
                if not line.endswith(b"\n"):
                    break
                offset += len(line)
                if not line.startswith(b"V75 "):
                    continue
                row = decode(line[4:])
                if row["run"] != config["run"]:
                    continue
                if row["event"] == "fighter" and editor is None:
                    print("Entraînement détecté. Visionary démarre. Tu peux jouer normalement.")
                    editor = subprocess.Popen([str(ROOT/"target/release/visionary.exe"),"--no-auto-deploy"],
                        cwd=ROOT,env=dict(os.environ, VISIONARY_SD_DIR=str(sd)))
                if row["event"] == "end":
                    return
    raise TimeoutError("Capture non terminée en dix minutes")


def install(sd, folder, expected):
    closed()
    build = git("rev-parse","HEAD")
    require(git("branch","--show-current") == "test/nro3-validation"
            and git("rev-parse","origin/test/nro3-validation") == build
            and re.fullmatch("[0-9a-f]{64}",expected)
            and not git("status","--porcelain","--",".",":(exclude)dev.ps1"),
            "Branche, révision ou état des sources inattendus")
    script = git("show","HEAD:dev.ps1").replace("\r\n","\n")
    patched = re.sub(r"(?m)^\$portable = '[^']+'$", lambda _: f"$portable = '{sd.parent}'", script)
    require((ROOT/"dev.ps1").read_text("utf-8-sig").strip() == patched and not plain(sd/ARM).exists(),
            "dev.ps1 modifié hors cible ou demande de capture existante")
    require(not os.environ.get("VISIONARY_EDEN_MOD_DIR") and not
            (Path(os.environ["APPDATA"])/"eden/load/01006A800016E000/Arcropolis").exists(),
            "Conflit de cible Eden")
    before = inventory(sd)
    require(before[LIVE.as_posix()] == expected, "Le NRO d’origine a changé")
    subprocess.run(["powershell.exe","-NoProfile","-ExecutionPolicy","Bypass","-File",
                    str(ROOT/"dev.ps1"),"-Action","Build"],cwd=ROOT,check=True)
    built = ROOT/"plugins/slight_replica/target/aarch64-skyline-switch/release"/LIVE.name
    require(inventory(sd) == before and not plain(sd/ARM).exists() and git("rev-parse","HEAD") == build
            and (ROOT/"target/release/visionary.exe").is_file(), "Écart pendant la compilation")
    candidate = digest(plain(built))
    require(candidate != expected, "Build identique à l’original")
    folder.mkdir(parents=True)
    backup = folder/"original.nro"
    with (sd/LIVE).open("rb") as src, backup.open("xb") as dst:
        shutil.copyfileobj(src,dst)
    require(digest(backup) == expected, "Échec de la sauvegarde")
    write_new(folder/"backup.json",dict(sd=str(sd),before=before,candidate=candidate,build=build))
    print("Sauvegarde vérifiée dans", folder, flush=True)
    out = folder/"pilot"
    try:
        replace_live(sd,built,expected,candidate)
        plan = prepare(sd,out,build,"live")
        try:
            trial(sd,plan["config"])
        finally:
            input("Ferme Visionary et Ryujinx, puis appuie sur Entrée pour rétablir le NRO d’origine.")
        collect(out)
    finally:
        restore(sd,folder)
    _,rows = verify(out,build)
    report = describe(rows)
    print("Build",build,"NRO",candidate)
    print(report["events"])
    print("Identifiants de combattants", report["objects"], "| Segments de suivi", report["segments"])
    print("Passages Live avec au moins deux identifiants", report["paired_live_ticks"])
    require(report["events"].get("installed",0) and report["paired_live_ticks"] > 0,
            "Installation Live ou présence conjointe de deux combattants non observée")
    require(not any(r["event"] == "refused" or r["data"].get("partial") for r in rows),
            "Refus ou application partielle dans la capture")
    print("Capture vérifiée. Aucun coup certifié.")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    mode = cli.add_mutually_exclusive_group(required=True)
    mode.add_argument("--install", metavar="SHA256_ORIGINE")
    mode.add_argument("--restore", type=Path, metavar="DOSSIER")
    args = cli.parse_args()
    require(os.name == "nt", "Pilote Windows BSD uniquement")
    sd = plain(default_sd())
    if args.restore:
        restore(sd,plain(args.restore))
    else:
        folder = ROOT.parent/"Visionary_Test"/"validation"/datetime.now().strftime("%Y%m%d-%H%M%S-%f")
        install(sd,plain(folder),args.install.lower())
