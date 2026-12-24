"""Séances guidées de la campagne BSD. Toutes les données d'essai restent locales."""
from pathlib import Path
import math
import json
import os
import queue
import re
import shutil
import socket
import stat
import subprocess
import sys
import threading
import time
import traceback
from datetime import datetime

STAGE = "A3"
REV = "32f67533846a8f1cece52c00fd86574163a41fe9"
REPO = Path.home() / "Desktop" / "Direct_Visionary_Test"
STORE = REPO.parent / "Visionary_Test" / "validation"
FIGHTER, MOTION = 21, 49064254701
RATE = "MotionModule::set_rate"
ACTION = "Loin du CPU, cours puis fais une attaque normale en pleine course. Relâche le stick."


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def git(*args):
    return subprocess.check_output(["git", "-C", str(REPO), *args], text=True).strip()


def load_code():
    check(git("rev-parse", "HEAD") == REV and
          git("branch", "--show-current") == "test/nro3-validation" and
          git("remote", "get-url", "origin").lower().removesuffix(".git") ==
          "https://github.com/deklou/direct_visionary", "Vérifie le dépôt et la révision de la PR 75")
    check(not git("status", "--porcelain", "--", ".", ":(exclude)dev.ps1") and
          not git("diff", "--cached", "--name-only"), "Des fichiers du dépôt ont changé")
    directory = REPO / "tests/nro3/validation"
    for name in ("campaign", "capture", "pilot", "playback"):
        path = directory / (name + ".py")
        check(not path.is_symlink() and path.resolve() == path, "Module local redirigé")
        tracked = "HEAD:" + path.relative_to(REPO).as_posix()
        data = subprocess.check_output(["git", "-C", str(REPO), "cat-file", "blob", tracked])
        check(path.read_bytes().replace(b"\r\n", b"\n") == data.replace(b"\r\n", b"\n"),
              "Fichier de validation différent de la révision testée")
    sys.path.insert(0, str(directory))
    import campaign, pilot, playback
    check(campaign.ROOT == REPO, "Dépôt de validation inattendu")
    return campaign, pilot, playback


def isolated(c, sd):
    source = c.plain(c.default_sd())
    base = source.parents[1]
    check(source.parent.name.lower() == "portable", "Configuration portable attendue")
    copy = c.plain(base.parent / "Visionary75_A")
    check(sd == copy / "portable/sdcard" and not sd.samefile(source), "Cible hors copie")
    def fail(error):
        raise error
    for folder, dirs, files in os.walk(copy, onerror=fail):
        for name in dirs + files:
            meta = (Path(folder) / name).lstat()
            check(not stat.S_ISLNK(meta.st_mode) and not getattr(meta, "st_file_attributes", 0) & 1024
                  and (stat.S_ISDIR(meta.st_mode) or stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1),
                  "Lien ou fichier non isolé dans la copie")
    return source, base, copy


def reference(c, info):
    for folder in sorted(STORE.glob("A75_Reprise_*"), reverse=True):
        trial = c.plain(folder / "pilot")
        if not (trial / "finish.json").is_file() or not (folder / "restored.json").is_file():
            continue
        if c.read(c.plain(trial / "finish.json"))["cancelled"]:
            continue
        plan, rows = c.verify(trial, REV)
        check(c.read(c.plain(folder / "backup.json")) == info and
              c.read(c.plain(folder / "restored.json"))["after"] == info["before"] and
              plan["sd"] == info["sd"] and plan["config"]["kind"] == 81 and
              len(plan["checks"]) == 3 and c.describe(rows)["paired_live_ticks"] > 0,
              "Référence de la première séance non conforme")
        return trial, plan
    raise ValueError("Aucune séance A1 restaurée et vérifiable")


def rate_schedule(c, sd, plan):
    # Déclarer les vitesses d'après le manifeste installé avant d'ouvrir l'émulateur.
    installed = []
    schedule = []
    for path in (sd / c.MODS).glob("*/runtime_rules.json"):
        mod = c.read(c.plain(path))
        if mod["id"] not in plan["registered"]:
            continue
        rules = mod["rules"]
        check(rules["game_version"] == "13.0.5", "Version de jeu inattendue")
        installed.append(mod["id"])
        for rule in rules["hitbox_rules_scoped"]:
            if (rule.get("fighter_kind"), rule.get("motion")) != (FIGHTER, MOTION):
                continue
            if 0 not in rule.get("costume_slots", range(8)) or rule.get("category") not in (9, 29):
                continue
            inj = rule.get("inject", {})
            check(rule["category"] == 29 and inj.get("command") == RATE and len(inj["args"]) == 1,
                  "Commande de vitesse concurrente ou inconnue")
            schedule.append((inj["frame"], inj["args"][0]["v"]))
    schedule.sort()
    check(len(installed) == 2 and sorted(installed) == sorted(plan["registered"]) and
          [f for f, _ in schedule] == [1, 11, 20, 31] and
          [round(v, 5) for _, v in schedule] == [1.2, 1, 1.3, 1], "Profil de vitesse inattendu")
    return schedule


def prepare(c, work):
    c.closed()
    first = c.plain(STORE / "A75_Premier")
    info = c.read(c.plain(first / "backup.json"))
    sd = c.plain(Path(info["sd"]))
    source, base, copy = isolated(c, sd)
    original = info["before"][c.LIVE.as_posix()]
    candidate = info["candidate"]
    check(info["build"] == REV and original != candidate and
          c.inventory(source) == c.inventory(sd) == info["before"] and
          not c.plain(sd / c.ARM).exists() and not c.plain(source / c.ARM).exists(),
          "Inventaire différent ou séance encore armée")
    exe = c.plain(copy / "Ryujinx.exe")
    built = c.plain(REPO / "plugins/slight_replica/target/aarch64-skyline-switch/release" / c.LIVE.name)
    check(c.digest(exe) == c.read(c.plain(first / "copie.json"))["Ryujinx.exe"] ==
          c.digest(c.plain(base / "Ryujinx.exe")) and c.digest(built) == candidate,
          "Exécutable BSD ou NRO compilé différent")
    trial, ref = reference(c, info)
    check(ref["before"] == {**info["before"], c.LIVE.as_posix(): candidate},
          "Inventaire du témoin différent")
    schedule = rate_schedule(c, sd, ref)
    script = ref["script"]
    check(script["repeat"] == 1 and len(script["sessions"]) == 1, "Script A1 inconnu")
    steps = script["sessions"][0]
    check([s["expect"] for s in steps] == ["installed", "partial", "installed"] and
          steps[0]["message"] == steps[2]["message"], "Ordre des projets inattendu")
    for step in steps:
        msg = step["message"]
        check(set(msg) == {"rules", "partial_attacks_v1"} and msg["partial_attacks_v1"] is True and
              not any(r.get("fighter_kind") == FIGHTER for r in msg["rules"]["hitbox_rules_scoped"]),
              "Le scénario modifie directement le témoin")
        step["hold"] = 50
        step.pop("until", None)
    check(min(shutil.disk_usage(path).free for path in (work, sd)) >= 256 * 2**20,
          "Espace libre insuffisant pour les journaux")
    spec = dict(filter=dict(kind=FIGHTER, motion=MOTION, bones=[], ticks=7200, stride=1),
                registered=ref["registered"], script=script, partial=True)
    c.write_new(work / "scenario.json", spec)
    # Une vitesse supérieure à 1 saute des frames. On contrôle les passages réels et
    # les quatre commandes, sans construire de frames intermédiaires.
    c.write_new(work / "attendu.json", dict(build=REV, schedule=schedule, end=33,
                source=ref["config"]["run"], project=ref["project"], checker=c.digest(Path(__file__))))
    for src, name in [(sd / c.DIAG, "diag-precedent.txt"), (sd / c.LIVE, "original.nro"),
                      (trial / "modproject.json", "modproject.json")]:
        with c.plain(src).open("rb") as reader, (work / name).open("xb") as writer:
            shutil.copyfileobj(reader, writer)
        check(c.digest(src) == c.digest(work / name), "Échec de la sauvegarde")
    check(c.digest(work / "original.nro") == original and c.digest(work / "modproject.json") == ref["project"],
          "Sauvegarde ou projet différent")
    c.write_new(work / "backup.json", info)
    return sd, source, exe, built, info, schedule


def port_of(sd):
    f = sd / "slight/user/gateway.txt"
    if f.is_file():
        for line in f.read_text("utf-8-sig").splitlines():
            match = re.fullmatch(r"(?:[0-9]{1,3}\.){3}[0-9]{1,3}(?::([0-9]{1,5}))?",line.strip())
            if match:
                port = int(match[1] or "7878")
                check(0 < port < 65536,"Port inattendu")
                return port
    return 7878


messages = queue.SimpleQueue()
history = []
logfile = None


def record(text):
    history.append(text)
    try:
        if logfile:
            with logfile.open("a", encoding="utf-8") as file:
                file.write(datetime.now().strftime("%H:%M:%S  ") + text + "\n")
    except OSError:
        pass
    try:
        print(text, flush=True)
    except (OSError, ValueError):
        pass


def show(title, detail, color="#a6cbff"):
    record(title + " | " + detail.replace("\n"," "))
    messages.put((title,detail,color))


class Trace:
    """Suivre le journal de cette séance, y compris si le précédent existe encore au démarrage."""
    def __init__(self,path,plan,process):
        self.path,self.plan,self.process=path,plan,process
        self.config=plan["config"]
        self.offset=self.seq=0
        self.pending=[]

    def poll(self):
        check(self.process.poll() is None,"Ryujinx fermé avant la fin de la capture")
        if self.pending:
            rows,self.pending=self.pending,[]
            return rows
        try:
            with self.path.open("rb") as src:
                if not self.seq:
                    prefix=src.read(262144)
                    if self.config["run"].encode() not in prefix:
                        return []
                    check(("build=nro3-"+REV).encode() in prefix[:256],"Version de jeu chargée inattendue")
                src.seek(self.offset)
                data=src.read()
        except (FileNotFoundError,PermissionError):
            return []
        rows=[]
        for line in data.splitlines(keepends=True):
            if not line.endswith(b"\n"):
                break
            self.offset+=len(line)
            if not line.startswith(b"V75 "):
                continue
            row=json.loads(line[4:])
            self.seq+=1
            check(row["run"]==self.config["run"] and row["seq"]==self.seq,
                  "Séance différente ou trou dans le journal")
            if self.seq==1:
                d=row["data"]
                check(row["event"]=="start" and d["game"]=="13.0.5" and d["live"]
                      and d["disabled"]=="acmd" and d["config"]==self.config,"Profil ou capture inattendus")
            rows.append(row)
        return rows

    def start(self,c,sd):
        deadline=time.monotonic()+600
        while time.monotonic()<deadline:
            batch=self.poll()
            for row in batch:
                if row["event"]=="fighter":
                    raw=self.path.read_text("utf-8-sig")
                    ids=re.findall(r"^NRO2 registered ([0-9a-f]{32})$",raw,re.M)
                    check(ids==self.plan["registered"] and "NRO2 published " in raw,"Paire de mods ou ordre différent")
                    check(row["data"]["kind"]==self.config["kind"] and row["data"]["costume"]==0,
                          "Marth en J1, premier costume requis")
                    check(c.inventory(sd)==self.plan["before"],"Les mods ont changé au démarrage")
                    return
            time.sleep(.25)
        raise TimeoutError("Entraînement non détecté")

    def move(self,client,n,step):
        deadline=time.monotonic()+step["hold"]
        reminder=False
        seen=False
        while time.monotonic()<deadline:
            batch=self.poll()
            for i,row in enumerate(batch):
                check(row["event"] not in ("restored","end"),"Séance terminée avant les trois passages")
                if (row["client"],row["generation"])!=(client.client,n) or row["event"]!="fighter":
                    continue
                d=row["data"]
                if d["kind"]==self.config["kind"] and d["motion"]==self.config["motion"]:
                    seen=True
                    if d["costume"]==0 and d["frame"]>=33:
                        self.pending=batch[i+1:]
                        return row["seq"]
            if not seen and not reminder and deadline-time.monotonic()<step["hold"]-8:
                reminder=True
                show(f"{n}/3   •   Coup non détecté",ACTION,"#8bf5bb")
            try:
                h,b=client.status(min(deadline,time.monotonic()+.28))
                if h=="Nro2Live":
                    check(b["state"]["active"]==n,"Changement de configuration inattendu")
            except TimeoutError:
                pass
        raise TimeoutError("Coup incomplet" if seen else "Coup non détecté pendant ce passage")

    def finish(self):
        deadline=time.monotonic()+600
        restored=False
        while time.monotonic()<deadline:
            for row in self.poll():
                if row["event"]=="restored":
                    restored=True
                if row["event"]=="end":
                    check(restored,"Retour à la base absent du journal")
                    return
                if row["event"]=="checkpoint":
                    percent=100*row["tick"]//self.config["ticks"]
                    show(f"Fin de capture   •   {percent} %","Ne fais plus de coups. Reste en entraînement sans pause.")
            time.sleep(.35)
        raise TimeoutError("Capture incomplète")


def verify_rates(rows, log, schedule):
    # Le callback observe le taux après les injections du passage courant.
    check(len(log["sent"]) == 3 and log["complete"], "Séance incomplète")
    reports = []
    for position, entry in enumerate(log["sent"], 1):
        key = entry["client"], entry["generation"]
        active = [r for r in rows if (r["client"], r["generation"]) == key]
        actors = [r for r in active if r["event"] == "fighter" and r["data"]["kind"] == FIGHTER]
        check(len({r["data"]["object"] for r in actors}) == 1, "Marth absent ou en miroir")
        samples = [r for r in actors if r["data"]["motion"] == MOTION and r["seq"] <= entry["observed_seq"]]
        check(samples and samples[-1]["seq"] == entry["observed_seq"] and
              samples[0]["data"]["frame"] <= 1 and samples[-1]["data"]["frame"] >= 33,
              f"Attaque {position} incomplète")
        triggers = [r for r in active if r["event"] == "dispatch" and r["seq"] <= samples[-1]["seq"]]
        check(len(triggers) == len(schedule), f"Nombre de commandes de vitesse inattendu au passage {position}")
        index, rate, previous = 0, 1., None
        measured = []
        for row in samples:
            d = row["data"]
            frame = d["frame"]
            check(d["costume"] == 0 and not any(d[k] for k in ("air", "stopped", "hit", "shield")),
                  "Contact ou interruption. Garde tes distances avec le CPU.")
            if previous:
                old = previous["data"]
                check(old["serial"] == d["serial"] and row["tick"] == previous["tick"] + 1 and
                      math.isclose(frame - old["frame"], rate, abs_tol=.015),
                      f"Avancée du mouvement incohérente au passage {position}, frame moteur {frame:.2f}")
            if index < len(schedule) and frame >= schedule[index][0]:
                event = triggers[index]
                cmd = event["data"]
                check(event["tick"] == row["tick"] and event["seq"] < row["seq"] and
                      cmd["object"] == d["object"] and cmd["category"] == 29 and cmd["command"] == RATE and
                      cmd["costume"] == 0 and cmd["frame"] == frame, "Commande absente, décalée ou étrangère")
                rate = schedule[index][1]
                measured.append([frame, d["rate"]])
                index += 1
            check(math.isclose(d["rate"], rate, abs_tol=.001),
                  f"Passage {position}, frame moteur {frame:.2f}, taux {d['rate']:.3f} au lieu de {rate:.3f}")
            previous = row
        check(index == 4, "Un changement de vitesse manque")
        reports.append(measured)
    return reports


def play(c, p, out, trace, sd):
    plan = trace.plan
    show("Entraînement détecté", "Prépare de l’espace devant toi, loin du CPU. Attends le signal vert.")
    log = dict(run=plan["config"]["run"], sent=[], complete=False)
    start = time.monotonic()
    try:
        with socket.create_connection(("127.0.0.1", port_of(sd)), timeout=5) as conn:
            client = p.Client(conn, plan["registered"])
            active = client.confirm(0, "installed", 0)
            for n, step in enumerate(next(p.steps(plan)), 1):
                show(f"Préparation du passage {n}/3", "Attends le signal vert. Garde le jeu en marche.")
                t = time.monotonic()
                entry = dict(client=client.client, generation=n, message=p.fingerprint(step["message"]),
                             sent_ms=round((t-start)*1000, 3))
                log["sent"].append(entry)
                client.send(generation=n, **step["message"])
                active = client.confirm(n, step["expect"], active)
                entry.update(active=active, result=step["expect"], ms=round((time.monotonic()-t)*1000, 3))
                if n == 2:
                    client.send(status_v1=True)
                    deadline = time.monotonic() + 15
                    while True:
                        h, b = client.status(deadline)
                        if h == "Nro2Live" and b["generation"] == 0 and b["state"]["active"] == 2:
                            break
                    groups = b["attack_conflicts"]
                    check(len(groups) == 1 and groups[0]["reason"] == "ambiguous"
                          and groups[0]["fighter_kind"] == 18 and groups[0]["motion"] == 56559821323
                          and groups[0]["ids"] == [0] and sorted(groups[0]["slots"]) == list(range(8)),
                          "Conflit de référence non retrouvé")
                    log["conflict"] = groups[0]
                show(f"{n}/3   •   À toi", ACTION, "#8bf5bb")
                entry["observed_seq"] = trace.move(client, active, step)
                record(f"Attaque {n} détectée, relevé {entry['observed_seq']}.")
        log["complete"] = True
        show("3 attaques détectées", "Ne fais plus de coups. Reste en entraînement sans pause.")
    except Exception as exc:
        log["error"] = str(exc)
        raise
    finally:
        c.write_new(out / "client.json", log)


def run(work, c, pi, p):
    sd, source, exe, built, info, schedule = prepare(c, work)
    out = work / "pilot"
    candidate = info["candidate"]
    original = info["before"][c.LIVE.as_posix()]
    record("Inventaires vérifiés. NRO de test " + candidate)
    try:
        pi.replace_live(sd, built, original, candidate)
        plan = c.prepare(sd, out, REV, "live", work / "scenario.json", work / "modproject.json")
        check(plan["before"] == {**info["before"], c.LIVE.as_posix(): candidate}, "Copie modifiée")
        c.closed()
        with (work / "console-ryujinx.log").open("xb") as console:
            process = subprocess.Popen([str(exe), "--root-data-dir", str(sd.parent)], cwd=exe.parent,
                                       creationflags=subprocess.CREATE_NEW_CONSOLE, stdin=subprocess.DEVNULL,
                                       stdout=console, stderr=subprocess.STDOUT)
        error = None
        try:
            show("Ouvre Smash en entraînement",
                 "Marth en J1, premier costume. CPU immobile différent de Marth. Choisis un terrain plat et large.")
            trace = Trace(sd / c.DIAG, plan, process)
            trace.start(c, sd)
            play(c, p, out, trace, sd)
            trace.finish()
        except Exception as exc:
            error = exc
            record("Mesure interrompue | " + str(exc))
        finally:
            if process.poll() is None:
                reason = "Essai interrompu. " + str(error) if error else "Capture terminée. Garde le panneau ouvert."
                show("Ferme la copie de Ryujinx", reason, "#ffc891")
            status = process.wait()
            record("Sortie BSD " + exit_text(status))
            show("Vérifications", "Archivage et restauration de la copie en cours.")
        if error is not None:
            if c.plain(sd / c.DIAG).is_file():
                shutil.copyfile(sd / c.DIAG, work / "diag-interrompu.txt")
            raise error
        c.collect(out)
    finally:
        pi.restore(sd, work)
        check(c.inventory(source) == info["before"], "L’inventaire d’origine a changé")
        record("Copie restaurée. Inventaire de la source inchangé.")
    plan, rows = c.verify(out, REV)
    check(c.describe(rows)["paired_live_ticks"] > 0, "CPU absent")
    measured = verify_rates(rows, c.read(out / "client.json"), schedule)
    c.write_new(work / "vitesses.json", dict(build=REV, run=plan["config"]["run"], observations=measured,
                expected=c.digest(work / "attendu.json"), diag=c.digest(out / "diag.txt"),
                client=c.digest(out / "client.json")))
    record(f"Révision {REV} | Séance {plan['config']['run']} | {len(rows)} relevés.")
    record("Taux contrôlés pour chaque attaque " + str([[round(v, 3) for _, v in m] for m in measured]))
    if status:
        show("A3   •   Sortie anormale", "Vitesses conformes et copie restaurée. Sortie BSD " + exit_text(status), "#ffb396")
    else:
        show("A3 vérifié", "Vitesses conservées sur les trois attaques. Copie restaurée.", "#8bf5bb")


def targets(c):
    return c.LIVE, c.MODS / "dr_mario", c.MODS / "marth"


def contents(c, root):
    def fail(error):
        raise error

    def inspect(path):
        st = c.plain(path).lstat()
        if stat.S_ISDIR(st.st_mode):
            return None
        check(stat.S_ISREG(st.st_mode) and st.st_nlink == 1, "Fichier non isolé")
        return c.digest(path)

    result = {".": inspect(root)}
    if root.is_dir():
        for folder, dirs, files in os.walk(root, onerror=fail):
            for name in dirs + files:
                child = Path(folder) / name
                result[child.relative_to(root).as_posix()] = inspect(child)
    return result


def a4_backup(c, work, sd, before):
    folders = targets(c)
    saved = work / "sauvegarde"
    saved.mkdir()
    (work / "ecartes").mkdir()
    check(sd.stat().st_dev == work.stat().st_dev, "La copie et la sauvegarde doivent être sur le même volume")
    required = sum((sd / key).stat().st_size for key in before if any(Path(key).is_relative_to(rel) for rel in folders))
    check(shutil.disk_usage(work).free >= required + 256 * 2**20, "Espace libre insuffisant")
    manifest = {}
    for rel in folders:
        src, dst = sd / rel, saved / rel.name
        manifest[rel.name] = contents(c, src)
        if rel == c.LIVE:
            shutil.copy2(src, dst)
        else:
            shutil.copytree(src, dst)
        check(contents(c, dst) == manifest[rel.name], "Sauvegarde différente de la copie")
    check(c.inventory(sd) == before, "La copie a changé pendant la sauvegarde")
    # Le journal précède tout déplacement. Les chemins de reprise restent fixes.
    c.write_new(work / "intent.json", dict(build=REV, sd=str(sd), before=before, files=manifest,
                expected="Marth en course touche Mario immobile à 0 % en entraînement, dégâts visibles.",
                checker=c.digest(Path(__file__))))
    return manifest


def a4_restore(c, work, sd, before):
    c.closed()
    journal = c.read(c.plain(work / "intent.json"))
    check(journal["build"] == REV and journal["sd"] == str(sd) and journal["before"] == before,
          "Journal de restauration étranger à la copie")
    issues = []
    for rel in reversed(targets(c)):
        try:
            dest = c.plain(sd / rel)
            parked = c.plain(work / "ecartes" / rel.name)
            backup = c.plain(work / "sauvegarde" / rel.name)
            expected = journal["files"][rel.name]
            files = {(rel / name).as_posix(): h for name, h in expected.items() if h is not None}
            check(files and files == {k: v for k, v in before.items() if Path(k).is_relative_to(rel)},
                  "Empreintes étrangères à la copie")
            if parked.exists():
                check(not os.path.lexists(dest), "Cible recréée, aucun écrasement")
                check(contents(c, parked) == expected, "Élément déplacé modifié")
                parked.rename(dest)
            check(contents(c, dest) == expected == contents(c, backup), "Écart après restauration")
        except Exception as exc:
            issues.append(f"{rel.name} — {exc}")
    check(not issues, "Restauration à vérifier dans " + str(work) + " | " + " | ".join(issues))
    after = c.inventory(sd)
    check(after == before and not c.plain(sd / c.ARM).exists(), "Inventaire final différent")
    c.write_new(work / "restored.json", dict(before=before, after=after, intent=c.digest(work / "intent.json")))
    record("NRO et deux dossiers remis en place. Empreintes de la copie et des sauvegardes vérifiées.")


def a4_quiet(c, sd):
    paths = (c.DIAG, Path("slight/user/error_logs/effect_viewer_boot.txt"))
    diagnostics = {}
    for rel in paths:
        path = c.plain(sd / rel)
        diagnostics[rel.name] = (path.stat().st_mtime_ns, c.digest(path)) if path.exists() else None
    return diagnostics


def screenshot_key(c, portable):
    path = c.plain(portable / "Config.json")
    if path.is_file():
        try:
            data = json.loads(path.read_text("utf-8-sig"), object_hook=lambda d: {k.lower(): v for k,v in d.items()})
            name = data.get("hotkeys", {}).get("screenshot", "F8")
            if isinstance(name, str) and re.fullmatch("[a-zA-Z0-9_]{1,30}", name) and name.lower() != "unknown":
                return name
            return "la commande de capture de Ryujinx"
        except (ValueError, AttributeError):
            pass
    return "F8 (par défaut)"


def complete_png(path):
    import zlib
    with path.open("rb") as f:
        if f.read(8) != b"\x89PNG\r\n\x1a\n":
            return False
        header = data = False
        while raw := f.read(4):
            length = int.from_bytes(raw, "big")
            if len(raw) != 4 or length > 128 * 2**20:
                return False
            block = f.read(4 + length)
            if len(block) != 4 + length or f.read(4) != zlib.crc32(block).to_bytes(4, "big"):
                return False
            if not header:
                if block[:4] != b"IHDR" or length != 13:
                    return False
                header = True
            elif block[:4] == b"IDAT" and length:
                data = True
            elif block == b"IEND":
                return data and not f.read(1)
    return False


def new_screens(c, folder, previous):
    matches = []
    for path in c.plain(folder).glob("*.png"):
        if path.name in previous or not re.fullmatch(r".*smash.*_\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d\.png", path.name, re.I):
            continue
        try:
            meta = c.plain(path).lstat()
            if not (stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1 and 60 < meta.st_size < 128 * 2**20):
                continue
            if complete_png(path):
                matches.append((meta.st_mtime_ns, path))
        except (PermissionError, FileNotFoundError):
            continue
    return [path for _, path in sorted(matches)]


def bsd_logs(c, copy):
    return {c.plain(path) for base in (copy, copy / "portable")
            for path in c.plain(base / "Logs").glob("*.log") if path.is_file()}


def identify(c, paths, screenshot):
    games, reports = set(), []
    for log in sorted(paths):
        try:
            with log.open("r", encoding="utf-8-sig", errors="replace") as stream:
                current = None
                for line in stream:
                    match = re.search(r"Application Loaded: .*? v([\w.\-]+) \[([0-9a-f]{16})\]", line, re.I)
                    if match:
                        current = (match[1], match[2].upper())
                        games.add(current)
                    if "Screenshot saved to " in line and screenshot.name.lower() in line.lower():
                        reports.append(current)
        except OSError:
            continue
    expected = ("13.0.5", "01006A800016E000")
    check(not games or games == {expected}, "Titre, version ou nombre de jeux inattendu")
    return dict(game=sorted(games), screenshot_logged=expected in reports)


def native_session(c, work, sd, exe):
    folder = c.plain(sd.parent / "screenshots")
    previous = {p.name for p in folder.glob("*.png")}
    logs = bsd_logs(c, exe.parent)
    key = screenshot_key(c, sd.parent)
    console = work / "console-ryujinx.log"
    with console.open("xb") as output:
        process = subprocess.Popen([str(exe), "--root-data-dir", str(sd.parent)], cwd=exe.parent,
                                   creationflags=subprocess.CREATE_NEW_CONSOLE, stdin=subprocess.DEVNULL,
                                   stdout=output, stderr=subprocess.STDOUT)
    try:
        show("A4   •   Entraînement sans Visionary",
             "Marth J1, premier costume. Mario CPU immobile à 0 %. Touche-le une fois avec une attaque en course. "
             f"Quand les dégâts sont visibles, appuie sur {key} dans le jeu.", "#8bf5bb")
        while process.poll() is None:
            if new_screens(c, folder, previous):
                show("Capture détectée", "Ferme la copie de Ryujinx. Garde le panneau ouvert pour la restauration.")
                break
            time.sleep(0.6)
    except Exception:
        show("Ferme la copie de Ryujinx", "Suivi interrompu. Laisse ce panneau ouvert pour la restauration.")
        raise
    finally:
        status = process.wait()
        record("Sortie BSD " + exit_text(status))
        show("Vérifications", "Archivage du témoin et restauration de la copie.")
    captures = new_screens(c, folder, previous)
    check(captures, "Aucune nouvelle capture de Smash détectée dans la copie")
    image = captures[-1]
    result = work / "A4.png"
    with image.open("rb") as src, result.open("xb") as dest:
        shutil.copyfileobj(src, dest)
    check(c.digest(result) == c.digest(image), "Capture archivée différente")
    facts = identify(c, {console} | (bsd_logs(c, exe.parent) - logs), image)
    facts.update(name=image.name, png=c.digest(result), count=len(captures), exit_code=status)
    return facts


def run_a4(work, c):
    c.closed()
    first = c.plain(STORE / "A75_Premier")
    info = c.read(c.plain(first / "backup.json"))
    sd, before = c.plain(Path(info["sd"])), info["before"]
    source, base, copy = isolated(c, sd)
    check(info["build"] == REV and work.parent == STORE and copy not in work.parents and base not in work.parents,
          "Révision ou emplacement de travail inattendu")
    for previous in sorted(STORE.glob("A75_A4_*")):
        if c.plain(previous / "intent.json").is_file() and not c.plain(previous / "restored.json").exists():
            record("Reprise de la restauration de " + previous.name)
            a4_restore(c, previous, sd, before)
            check(c.inventory(source) == before, "Inventaire d’origine différent")
            show("Copie rétablie", "Séance interrompue restaurée. Relance la commande pour commencer A4.")
            return
    exe = c.plain(copy / "Ryujinx.exe")
    check(c.digest(exe) == c.read(c.plain(first / "copie.json"))["Ryujinx.exe"] ==
          c.digest(c.plain(base / "Ryujinx.exe")), "Exécutable BSD différent")
    check(c.inventory(source) == c.inventory(sd) == before and
          not any(c.plain(d / c.ARM).exists() for d in (sd, source)), "Inventaire différent ou mesure encore armée")
    items = targets(c)
    rules = [c.read(sd / rel / "runtime_rules.json") for rel in items[1:]]
    plan = c.load_plan(c.plain(first / "pilot"))
    check(sorted(mod["id"] for mod in rules) == sorted(plan["registered"]) and
          all(mod["rules"]["game_version"] == "13.0.5" for mod in rules) and
          all((sd / rel / "plugin.nro").is_file() for rel in items[1:]), "Paire de mods différente")
    remaining = {k: v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in items)}
    check({Path(k) for k in remaining if k.lower().endswith(".nro")} ==
          {c.PLUGINS / f for f in ("libarcropolis.nro", "libnro_hook.nro", "libsmashline_plugin.nro")} and
          not any(Path(k).name.lower() == "runtime_rules.json" for k in remaining),
          "Autre module ou manifeste présent")
    quiet = a4_quiet(c, sd)
    manifest = a4_backup(c, work, sd, before)
    try:
        c.closed()
        for rel in items:
            dst = c.plain(work / "ecartes" / rel.name)
            check(not os.path.lexists(dst) and contents(c, sd / rel) == manifest[rel.name], "Déplacement refusé")
            (sd / rel).rename(dst)
        check(c.inventory(sd) == remaining and all(not (sd / rel).exists() for rel in items),
              "Un élément Visionary reste présent")
        check(all(contents(c, work / "ecartes" / rel.name) == manifest[rel.name] for rel in items),
              "Un élément déplacé a changé")
        c.write_new(work / "temoin.json", dict(before=remaining, quiet=quiet, exe=c.digest(exe)))
        record("Sauvegardes vérifiées. Live, Dr. Mario et Marth écartés sur la copie uniquement.")
        facts = native_session(c, work, sd, exe)
        check(c.inventory(sd) == remaining and a4_quiet(c, sd) == quiet and
              all(not (sd / rel).exists() for rel in items), "Activité Visionary ou inventaire modifié")
    finally:
        a4_restore(c, work, sd, before)
        check(c.inventory(source) == before, "L’inventaire d’origine a changé")
        record("Inventaire de la source inchangé.")
    c.write_new(work / "observation.json", dict(build=REV, id="C01", session=work.name,
                review="pending", restored=c.digest(work / "restored.json"),
                context=c.digest(work / "temoin.json"), **facts))
    record("Diagnostics Visionary inchangés. " + ("Smash 13.0.5 identifié." if facts["game"] else
                                                "Version du jeu à vérifier sur la copie."))
    linked = "oui" if facts["screenshot_logged"] else "non confirmé"
    record(f"Captures Smash {facts['count']} | dernière capture liée au journal {linked} "
           f"| sortie BSD {facts['exit_code']} | SHA-256 {facts['png']}")
    if facts["exit_code"]:
        show("A4   •   Sortie anormale", "Copie restaurée. Sortie BSD " + exit_text(facts["exit_code"]) +
             ". Conserve la capture et copie le bilan.", "#ffb396")
        return
    show("A4   •   Témoin à vérifier", "Copie restaurée. Envoie le bilan et la dernière capture A4.png. "
         "Le coup et les dégâts restent à confirmer.", "#ffc891")


def exit_text(code):
    value = code & 0xffffffff
    label = " (corruption du tas)" if value == 0xc0000374 else ""
    return f"0x{value:08X}{label}"


def application_events(start, end):
    # N'extraire que les champs techniques des erreurs Ryujinx pendant la séance.
    script = r"""
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$filter = @{ LogName='Application'; Id=1000,1001,1026
    StartTime=[datetime]::FromFileTime(START_TICKS)
    EndTime=[datetime]::FromFileTime(END_TICKS) }
try {
    $events = Get-WinEvent -FilterHashtable $filter -ErrorAction Stop
} catch {
    if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') { exit 0 }
    exit 2
}
foreach ($e in $events) {
    $data = @{}
    $xml = [xml]($e.ToXml())
    foreach ($d in $xml.GetElementsByTagName('Data')) {
        $data[$d.GetAttribute('Name')] = $d.InnerText
    }
    $time = $e.TimeCreated.ToString('HH:mm:ss')
    if ($e.Id -eq 1000 -and $e.ProviderName -eq 'Application Error' -and !$data.AppName -and $e.Properties.Count -ge 11) {
        $fields = @($e.Properties | ForEach-Object { $_.Value })
        $data = @{ AppName=$fields[0]; ModuleName=$fields[3]; ModuleVersion=$fields[4]
                   ExceptionCode=$fields[6]; FaultingOffset=$fields[7]; AppPath=$fields[10] }
    }
    if ($e.Id -eq 1000 -and $data.AppName -eq 'Ryujinx.exe') {
        if ($data.AppPath -and $data.AppPath -notlike '*\Visionary75_A\Ryujinx.exe') { continue }
        $origin = if ($data.AppPath) { 'copie' } else { 'chemin inconnu' }
        "$time 1000 $origin | $($data.ModuleName) $($data.ModuleVersion) | $($data.ExceptionCode) +$($data.FaultingOffset)"
    } elseif ($e.Id -eq 1001 -and $data.P1 -eq 'Ryujinx.exe' -and $data.EventName -in 'APPCRASH','BEX64') {
        "$time 1001 WER $($data.EventName) | $($data.P4) | P7=$($data.P7) P8=$($data.P8)"
    } elseif ($e.Id -eq 1026 -and $e.ProviderName -eq '.NET Runtime' -and $e.Message -match '\bRyujinx\.exe\b') {
        "$time 1026 .NET Runtime | Ryujinx"
    }
}
"""
    def ticks(t):
        return str(int(t * 10000000) + 116444736000000000)
    script = script.replace("START_TICKS", ticks(start)).replace("END_TICKS", ticks(end))
    try:
        p = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
                           capture_output=True, timeout=20)
    except (OSError, subprocess.TimeoutExpired):
        return "lecture Windows indisponible"
    if p.returncode or p.stderr.strip():
        return "journal Application inaccessible"
    lines = p.stdout.decode("utf-8-sig", "replace").splitlines()
    return " / ".join(lines[:6]) or "aucun événement Ryujinx trouvé"


def log_summary(path):
    # La console et le journal fichier peuvent contenir les mêmes lignes.
    marks = {}
    last = None
    with path.open(encoding="utf-8-sig", errors="replace") as stream:
        for line in stream:
            stamp = re.search(r"\b(\d+:\d\d:\d\d\.\d+)\s+\|([A-Z])\|", line)
            if not stamp:
                continue
            elapsed, level = stamp.groups()
            label = re.match(r"\s*([\w. <>#-]{1,78}):", line[stamp.end():])
            last = elapsed + " " + (label[1].strip() if label else level)
            if "Application Loaded:" in line and "01006a800016e000" in line.lower():
                marks["Smash"] = elapsed
            if "Screenshot saved to " in line:
                marks["capture"] = elapsed
            if re.search(r"\b(?:Dispose\w*|Shutdown|Stopping|Application exit|Exiting)\b", line, re.I):
                marks["trace de fermeture"] = last
            if level in ("E", "F") or re.search(r"unhandled exception|fatal error", line, re.I):
                error = re.search(r"\b[\w.]+Exception\b|\b0x[cC]000[\da-fA-F]{4}\b", line)
                marks["dernière erreur"] = last + (" " + error[0] if error else "")
    if last:
        marks["fin du journal"] = last
    return marks


def review_exits(c):
    first = c.read(c.plain(STORE / "A75_Premier/backup.json"))
    copy = c.plain(c.default_sd().parents[2] / "Visionary75_A")
    check(first["build"] == REV and Path(first["sd"]) == copy / "portable/sdcard", "Copie inconnue")
    logs = bsd_logs(c, copy)
    record("Lecture seule | Heures Windows locales et temps écoulés dans Ryujinx.")
    for stage in ("Reprise", "A2", "A3", "A4"):
        name = "A1" if stage == "Reprise" else stage
        pattern = "A75_" + stage + "_"
        sessions = [d for d in STORE.glob(pattern + "*") if re.fullmatch(pattern + r"\d{8}_\d{6}_\d{6}", d.name)
                    and c.plain(d / "restored.json").is_file() and c.plain(d / "console-ryujinx.log").is_file()]
        if not sessions:
            record(name + " | aucune séance restaurée avec console")
            continue
        folder = max(sessions)
        start = datetime.strptime(folder.name[len(pattern):], "%Y%m%d_%H%M%S_%f").timestamp()
        end = (folder / "restored.json").stat().st_mtime
        if not start <= end <= start + 7200:
            record(name + " | horodatages incohérents")
            continue
        archive = c.read(folder / "restored.json")
        check(archive["before"] == archive["after"] == first["before"], "Écart d’inventaire " + name)
        record(name + " | " + datetime.fromtimestamp(start).strftime("%d/%m %H:%M:%S") +
               " – " + datetime.fromtimestamp(end).strftime("%H:%M:%S"))
        if stage == "A4":
            proof = c.read(c.plain(folder / "observation.json"))
            png = c.digest(c.plain(folder / "A4.png"))
            check(proof["build"] == REV and proof["session"] == folder.name and proof["id"] == "C01" and
                  proof["png"] == png and proof["restored"] == c.digest(folder / "restored.json") and
                  proof["context"] == c.digest(c.plain(folder / "temoin.json")) and
                  archive["intent"] == c.digest(c.plain(folder / "intent.json")), "Preuve A4 différente")
            record("Sortie BSD " + exit_text(proof["exit_code"]) + " | PNG vérifié " + png)
            for line in c.plain(folder / "suivi.txt").read_text("utf-8-sig").splitlines():
                if "Capture détectée |" in line or "Vérifications |" in line:
                    record(line[:8] + (" capture détectée" if "Capture détectée" in line else " processus terminé"))
        record("Windows | " + application_events(start, end + 15))
        candidates = [folder / "console-ryujinx.log"]
        candidates.extend(p for p in logs if start - 1 <= p.stat().st_mtime <= end + 1)
        summaries = [log_summary(path) for path in candidates]
        best = max(summaries, key=lambda x: ("capture" in x, "Smash" in x, len(x)))
        record("BSD | " + (" | ".join(f"{key} {value}" for key,value in best.items()) or "aucune trace lisible"))
    show("Lecture terminée", "Copie le bilan. L’absence d’événement Windows ne garantit pas une sortie normale.")


def worker():
    global logfile
    try:
        if STAGE == "Bilan":
            os.environ["GIT_OPTIONAL_LOCKS"] = "0"
            c, _, _ = load_code()
            review_exits(c)
            return
        import msvcrt
        c, pi, p = load_code()
        with c.plain(STORE/"A75_Reprise.lock").open("a+b") as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            work=c.plain(STORE/("A75_"+STAGE+"_"+datetime.now().strftime("%Y%m%d_%H%M%S_%f")))
            work.mkdir()
            logfile=work/"suivi.txt"
            record("Résultats locaux "+str(work))
            show("Vérification de la copie","Laisse Visionary et Ryujinx fermés. Le test ouvre lui-même la copie.")
            if STAGE == "A4":
                run_a4(work, c)
            else:
                run(work, c, pi, p)
    except Exception as exc:
        record(traceback.format_exc())
        show("Bilan incomplet" if STAGE == "Bilan" else "Essai non validé",str(exc) or type(exc).__name__,"#ffb396")
    finally:
        messages.put(None)


def main():
    global STAGE
    check(os.name=="nt" and sys.version_info>=(3,10),"Windows et Python 3.10+ requis")
    check(sys.argv[1:] in (["A3"], ["A4"], ["Bilan"]), "Indique A3, A4 ou Bilan")
    STAGE = sys.argv[1]
    import tkinter as tk
    from tkinter import font,ttk
    win=tk.Tk()
    win.title("Visionary 75   •   " + STAGE)
    win.attributes("-topmost", True)
    win.resizable(True,True)
    bg="#211c30"
    win.configure(bg=bg)
    body=font.Font(root=win,family="Segoe UI",size=11)
    heading=font.Font(root=win,family="Segoe UI",size=15,weight="bold")
    line=body.metrics("linespace")
    width=min(max(476,body.measure("0")*54),win.winfo_screenwidth()-60)
    height=min(max(168,heading.metrics("linespace")+6*line+30),win.winfo_screenheight()-90)
    win.geometry(f"{width}x{height}+24+48")
    win.minsize(min(width,320),min(height,125))
    win.grid_columnconfigure(0,weight=1)
    win.grid_rowconfigure(0,weight=1)
    area=tk.Text(win,wrap="word",width=1,height=1,padx=15,pady=10,bd=0,highlightthickness=0,
                 bg=bg,fg="white",font=body,spacing2=2,selectbackground="#5a4282",
                 state="disabled",cursor="arrow",takefocus=True)
    scroll=ttk.Scrollbar(win,orient="vertical",command=area.yview)
    area.configure(yscrollcommand=scroll.set)
    area.grid(row=0,column=0,sticky="nsew")
    scroll.grid(row=0,column=1,sticky="ns")
    area.tag_configure("titre",font=heading,spacing3=6)
    toolbar=tk.Frame(win,bg=bg)
    last=("Lecture des journaux" if STAGE == "Bilan" else "Préparation","Laisse cette fenêtre ouverte.","#a6cbff")

    def render(title,detail,color):
        area.configure(state="normal")
        area.delete("1.0","end")
        area.tag_configure("titre",foreground=color)
        area.insert("end",title+"\n","titre")
        area.insert("end",detail)
        area.configure(state="disabled")
        area.yview_moveto(0)

    def copy_report():
        win.clipboard_clear()
        win.clipboard_append("\n".join(history))
        button.configure(text="Bilan copié")

    def toggle():
        if toggle_button.cget("text")=="Voir le bilan":
            render("Sorties de Ryujinx" if STAGE == "Bilan" else "Bilan "+STAGE,"\n\n".join(history),"#a6cbff")
            toggle_button.configure(text="Retour")
        else:
            render(*last)
            toggle_button.configure(text="Voir le bilan")

    button=ttk.Button(toolbar,text="Copier le bilan",command=copy_report)
    toggle_button=ttk.Button(toolbar,text="Voir le bilan",command=toggle)
    button.pack(side="left",padx=(14,6))
    toggle_button.pack(side="left")
    win.protocol("WM_DELETE_WINDOW",win.bell)

    def refresh():
        nonlocal last
        while True:
            try:
                line=messages.get_nowait()
            except queue.Empty:
                break
            if line is None:
                if STAGE == "A4" and logfile and (logfile.parent / "A4.png").is_file():
                    def reveal():
                        subprocess.Popen(["explorer.exe", "/select,", str(logfile.parent / "A4.png")])
                    ttk.Button(toolbar, text="Voir A4.png", command=reveal).pack(side="left", padx=6)
                toolbar.grid(row=1,column=0,columnspan=2,sticky="ew",pady=(0,10))
                win.protocol("WM_DELETE_WINDOW",win.destroy)
                return
            last=line
            render(*last)
        win.after(80,refresh)
    render(*last)
    win.after(100,lambda:threading.Thread(target=worker,daemon=False).start())
    refresh()
    win.mainloop()


if __name__=="__main__":
    main()
