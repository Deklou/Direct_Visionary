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
PREVIOUS = REV
PARENT = "d1071a23e6e946f1d8e6d3369176295ca503a302"
CANDIDATE = "1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89"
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
        self.samples = self.cost = self.last_checkpoint = 0
        self.jumps = {}
        self.previous = None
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
                check(row["event"]=="start" and d["game"]=="13.0.5" and d["live"] is (self.plan.get("mode") != "standalone")
                      and d["disabled"]=="acmd" and d["config"]==self.config,"Profil ou capture inattendus")
            if row["event"] == "fighter":
                self.samples += 1
                d = row["data"]
                if d["kind"] == KIRBY:
                    if d["motion"] == NAIR and self.previous and self.previous["data"]["motion"] != NAIR:
                        self.jumps[row["seq"]] = jump_before(self.previous, row)
                    self.previous = row
            elif row["event"] in ("checkpoint", "end"):
                counts, tick = row["data"], row["tick"]
                check(counts["lost"] == 0, f"Tick {tick}, pertes cumulées {counts['lost']}. Mesure arrêtée.")
                check(counts["samples"] == self.samples and counts["cost_ticks"] >= self.cost,
                      f"Compteurs incohérents au tick {tick}")
                self.cost, self.last_checkpoint = counts["cost_ticks"], tick
            rows.append(row)
        return rows

    def start(self,c,sd,select=None):
        deadline=time.monotonic()+600
        while time.monotonic()<deadline:
            batch=self.poll()
            for row in batch:
                if row["event"]=="fighter":
                    raw=self.path.read_text("utf-8-sig")
                    ids=re.findall(r"^NRO2 registered ([0-9a-f]{32})$",raw,re.M)
                    if select is not None:
                        self.plan = select(raw)
                        check(self.plan["config"] == self.config, "Capture étrangère à ce démarrage")
                    published = "NRO2 published " if ids else "NRO2 Live without autonomous rules"
                    check(ids==self.plan["registered"] and published in raw,"Mods ou ordre différents")
                    check(row["data"]["kind"]==self.config["kind"] and row["data"]["costume"]==0,
                          TARGETS.get(self.config["kind"], "Personnage demandé") + " en J1, premier costume requis")
                    check(c.inventory(sd)==self.plan["before"],"Les mods ont changé au démarrage")
                    return
            time.sleep(.25)
        raise TimeoutError("Entraînement non détecté")

    def move(self,client,n,step,passage=None):
        deadline=time.monotonic()+step["hold"]
        reminder=False
        seen=False
        dash = (self.config["kind"], self.config["motion"]) == (FIGHTER, MOTION)
        measured = None
        while time.monotonic()<deadline:
            batch=self.poll()
            for i,row in enumerate(batch):
                check(row["event"] not in ("restored","end"),"Séance terminée avant les trois passages")
                if (row["client"],row["generation"])!=(client.client,n) or row["event"]!="fighter":
                    continue
                d=row["data"]
                if dash and d["kind"] == FIGHTER:
                    check(d["costume"] == 0, "Premier costume de Marth requis")
                    if d["motion"] != MOTION:
                        if seen:
                            check(measured is not None, f"Attaque {n} interrompue avant la frame 33")
                            self.pending = batch[i+1:]
                            return measured
                        continue
                    if not seen:
                        check(0 <= d["frame"] <= 1, f"Début de l’attaque {n} manquant")
                        seen = True
                    # Une publication Live peut changer au milieu de l’animation.
                    # Garder le repère à 33, attendre la sortie avant l’envoi suivant.
                    if measured is None and d["frame"] >= 33:
                        measured = row["seq"]
                        show(f"{n}/3   •   Coup mesuré", "Relâche le stick et laisse Marth finir le mouvement.")
                    continue
                if d["kind"]==self.config["kind"] and d["motion"]==self.config["motion"]:
                    seen=True
                    if all(d.get(k) == v for k,v in step["until"].items()):
                        self.pending=batch[i+1:]
                        return row["seq"]
            if not seen and not reminder and deadline-time.monotonic()<step["hold"]-8:
                reminder=True
                show(f"{passage or n}/3   •   Coup non détecté",ACTIONS[self.config["kind"]],"#8bf5bb")
            try:
                h,b=client.status(min(deadline,time.monotonic()+.28))
                if h=="Nro2Live":
                    check(b["state"]["active"]==n,"Changement de configuration inattendu")
            except TimeoutError:
                pass
        raise TimeoutError("Coup incomplet" if seen else "Coup non détecté pendant ce passage")

    def restored(self):
        deadline=time.monotonic()+25
        while time.monotonic()<deadline:
            batch=self.poll()
            for i,row in enumerate(batch):
                check(row["event"]!="end","Fin de capture avant reconnexion")
                if row["event"]=="restored":
                    self.pending=batch[i+1:]
                    return
            time.sleep(.2)
        raise TimeoutError("Retour à la base non observé avant reconnexion")

    def first_control(self, client, active):
        if self.last_checkpoint >= 600:
            return
        show("Contrôle de la capture", "Reste loin du CPU et attends le vert. Le premier contrôle prend environ 10 secondes.")
        deadline = time.monotonic() + 40
        while self.last_checkpoint < 600:
            check(time.monotonic() < deadline, "Premier contrôle non reçu")
            for row in self.poll():
                check(row["event"] not in ("restored", "end"), "Live interrompu avant le premier coup")
            try:
                header, body = client.status(min(deadline,time.monotonic()+.28))
                if header == "Nro2Live":
                    check(body["state"]["active"] == active, "Changement pendant le premier contrôle")
            except TimeoutError:
                pass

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
                if n == 1 and STAGE == "GroupeA":
                    trace.first_control(client, active)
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


def logger_owner(lines, pid):
    listeners = set()
    for line in lines.splitlines():
        fields = line.split()
        if len(fields) != 5 or fields[0] != "TCP" or not fields[1].endswith(":6969"):
            continue
        if fields[1] not in ("0.0.0.0:6969", "127.0.0.1:6969"):
            continue
        if fields[2] == "0.0.0.0:0":
            listeners.add(fields[-1])
        elif fields[-1] != "0":
            raise ValueError("Port Skyline déjà utilisé. Aucun deuxième client lancé.")
    check(not listeners or listeners == {str(pid)}, "Le port Skyline ne correspond pas à la copie")
    return bool(listeners)


class SkylineLog:
    """Comme l'éditeur, lire le flux Skyline séparément du Live. Ne rien enregistrer."""
    def __init__(self):
        self.done = threading.Event()
        self.thread = None
        self.count = 0

    def start(self, process, port):
        check(port != 6969 and os.getenv("VISIONARY_SKYLINE_LOGGER","1") == "1",
              "Lecture du journal Skyline désactivée ou port Live en conflit")
        tool = Path(os.environ["SystemRoot"]) / "System32/netstat.exe"
        for attempt in range(5):
            check(process.poll() is None, "Copie fermée")
            lines = subprocess.check_output([str(tool), "-ano", "-p", "TCP"], stdin=subprocess.DEVNULL,
                                            timeout=5, creationflags=subprocess.CREATE_NO_WINDOW)
            if logger_owner(lines.decode("ascii","replace"), process.pid):
                break
            time.sleep(.5)
        else:
            raise ValueError("Aucun port Skyline local appartenant à la copie")
        connection = socket.create_connection(("127.0.0.1",6969), timeout=1)
        self.thread = threading.Thread(target=self.drain, args=(connection,), daemon=True)
        self.thread.start()
        record("Journal Skyline de la copie connecté. Lecture locale sans conservation.")

    def drain(self, connection):
        with connection:
            while not self.done.is_set():
                try:
                    block = connection.recv(65536)
                except socket.timeout:
                    continue
                except OSError:
                    break
                if not block:
                    break
                self.count += len(block)

    def close(self):
        if self.thread:
            self.done.set()
            self.thread.join(2)
            record(f"Skyline | {self.count} octets lus puis écartés.")


def capture_live(c, p, work, sd, exe, plan, guide, instructions, *, select=None, reader=Trace):
    out = work / "pilot"
    logger = SkylineLog()
    c.closed()
    with (work / "console-ryujinx.log").open("xb") as console:
        process = subprocess.Popen([str(exe), "--root-data-dir", str(sd.parent)], cwd=exe.parent,
                                   creationflags=subprocess.CREATE_NEW_CONSOLE, stdin=subprocess.DEVNULL,
                                   stdout=console, stderr=subprocess.STDOUT)
    error = None
    try:
        show("Ouvre Smash en entraînement", instructions)
        trace = reader(sd / c.DIAG, plan, process)
        trace.start(c, sd, select)
        if guide is a5_play or STAGE in ("GroupeA","A6","B"):
            show("Connexion à Skyline", "Attends le vert. Reste loin du CPU.")
            logger.start(process, port_of(sd))
            trace.logger = logger
        guide(c, p, out, trace, sd)
        trace.finish()
    except Exception as exc:
        error = exc
        record("Mesure interrompue | " + str(exc))
    finally:
        if process.poll() is None:
            reason = "Essai interrompu. " + str(error) if error else "Capture terminée. Garde le panneau ouvert."
            show("Ferme la copie de Ryujinx", reason, "#ffc891")
        status = process.wait()
        logger.close()
        record("Sortie BSD " + exit_text(status))
        show("Vérifications", "Archivage et restauration de la copie en cours.")
    if error is not None:
        if c.plain(sd / c.DIAG).is_file():
            shutil.copyfile(sd / c.DIAG, work / "diag-interrompu.txt")
        raise error
    c.collect(out)
    return status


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
        status = capture_live(c, p, work, sd, exe, plan, play,
                              "Marth en J1, premier costume. CPU immobile différent de Marth. Choisis un terrain plat et large.")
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


def save_originals(c, work, sd, before, expected):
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
                expected=expected,
                checker=c.digest(Path(__file__))))
    return manifest


def restore_originals(c, work, sd, before, problems=None):
    c.closed()
    journal = c.read(c.plain(work / "intent.json"))
    check(journal["build"] == REV and journal["sd"] == str(sd) and journal["before"] == before,
          "Journal de restauration étranger à la copie")
    issues = list(problems or [])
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


def unfinished(c, stage):
    return [folder for folder in sorted(STORE.glob(f"A75_{stage}_*"))
            if c.plain(folder / "intent.json").is_file() and not c.plain(folder / "restored.json").exists()]


def check_pair(c, first, source, base, copy, sd, before):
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
    return exe, remaining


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
            restore_originals(c, previous, sd, before)
            check(c.inventory(source) == before, "Inventaire d’origine différent")
            show("Copie rétablie", "Séance interrompue restaurée. Relance la commande pour commencer A4.")
            return
    exe, remaining = check_pair(c, first, source, base, copy, sd, before)
    items = targets(c)
    quiet = a4_quiet(c, sd)
    manifest = save_originals(c, work, sd, before,
                              expected="Marth en course touche Mario immobile à 0 % en entraînement, dégâts visibles.")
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
        restore_originals(c, work, sd, before)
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


# A5. Les valeurs sont des arguments ACMD. Le moteur avance de 1 / argument.
KIRBY, NAIR = 6, 52517807511
TEST_MOD = "Visionary75Test"
A5_RATES = ((1., 1.), (1., .5), (2., 1.), (4/3, 1.), (1., 1.), (4/3, 1.))
# Le mouvement de saut, observé avant la frappe, fixe le coefficient. Jamais les dégâts observés.
JUMPS = {0x62DD02058: "jump_f", 0xB38C9AB48: "jump_f_mini"}
DAMAGE = {"jump_f": (3.6, 12., 12.), "jump_f_mini": (3.06, 10.2, 10.2)}


def jump_before(previous, first):
    a, b = previous["data"], first["data"]
    if (previous["event"] == "fighter" and previous["tick"] + 1 == first["tick"] and
            all(previous[k] == first[k] for k in ("client","generation")) and
            all(a[k] == b[k] for k in ("kind","costume","serial","object")) and
            a["air"] and a["status"] == 11 and not a["stopped"] and a["kind"] == KIRBY):
        return JUMPS.get(a["motion"])
    return None


def a5_scenario(identity, empty):
    def point(site, value):
        # Fenêtre inclusive de VisionaryApp::rule_frame_window, borne haute f32 exclue.
        high = {1: .4999999701976776, 9: 8.499999046325684}[site]
        return dict(fighter_kind=KIRBY, motion=NAIR, costume_slots=[0], category=9, suppress=False,
                    frame_start=site-1.5, frame_end=high, overrides=dict(motion_rate=value))

    def strike(remove=False, **fields):
        return dict(fighter_kind=KIRBY, motion=NAIR, costume_slots=[0], hitbox_id=0,
                    frame_start=8.5, frame_end=9.499999046325684, func="ATTACK", suppress=remove,
                    overrides=dict(source_attack=[10, 46, 117, 0, 35], **fields))

    base = dict(format_version=1, game_version="13.0.5", hitbox_rules_scoped=[point(1, 1.), strike(damage=3.)],
                cancel_rules_scoped=[], recovery_rules_scoped=[], spawn_rules_scoped=[])
    changes = [
        [],
        [point(9, 2.), strike(remove=True)],
        [point(1, .5)],
        [point(1, .75), strike(size=35.)],
        [strike(size=35., damage=None, hitlag=2.)],
        [strike(size=35.)],
    ]
    steps = []
    for pos, hits in enumerate(changes, 1):
        message = dict(rules=dict(empty, hitbox_rules_scoped=hits), partial_attacks_v1=pos != 6)
        if pos == 6:
            message["replace"] = identity
        steps.append(dict(message=message, expect="installed", hold=60))
    spec = dict(filter=dict(kind=KIRBY, motion=NAIR, bones=[], ticks=10800, stride=1),
                registered=[identity], script=dict(repeat=1, sessions=[steps]))
    return base, spec


def verify_package(image, rules):
    # Même contrôle du point d'entrée et des références locales que shared_export.
    import struct
    def block(start, size):
        check(start + size <= len(image), "Table NRO tronquée")
        return image[start:start+size]

    def word(at):
        return int.from_bytes(block(at, 4), "little")

    check(image[16:20] == b"NRO0" and rules and rules in image, "Manifeste absent du NRO compilé")
    names = block(word(0x70), word(0x74))
    symbols = block(word(0x78), word(0x7c))
    count = 0
    for offset, kind, visible, section, _, _ in struct.iter_unpack("<IBBHQQ", symbols):
        if kind == 0x12 and visible == 0 and section and names.startswith(b"visionary_register_v1\0", offset):
            count += 1
    module = word(4)
    check(count == 1 and block(module, 4) == b"MOD0", "Interface partagée du NRO invalide")
    cursor, tags = module + word(module + 4), {}
    while word(cursor):
        tags[word(cursor)] = word(cursor + 8)
        cursor += 16
    for key, size in ((7, 8), (23, 2)):
        for _, _, index, _ in struct.iter_unpack("<QIIQ", block(tags[key], tags[size])):
            entry = symbols[index*24:index*24+24]
            check(len(entry) == 24 and not (entry[4] == 0x12 and any(entry[6:8])),
                  "Référence de fonction non isolée dans le NRO")


def compile_package(c, work, package):
    import shlex
    def linux(path):
        check(re.fullmatch(r"[a-zA-Z]:[\\/][^\r\n]+", str(path)), "Chemin WSL attendu")
        return shlex.quote("/mnt/" + path.drive[0].lower() + path.as_posix()[2:])

    root = c.plain(REPO / "plugins/slight_replica")
    output = c.plain(root / "target-runtime-sound/aarch64-skyline-switch/release" / c.LIVE.name)
    manifest = package / "runtime_rules.json"
    cmd = (f"cd {linux(root)} && CARGO_TERM_COLOR=never VISIONARY_RUNTIME_RULES={linux(manifest)} "
           "CARGO_TARGET_DIR=target-runtime-sound RUSTFLAGS='-C link-arg=-Wl,--gc-sections' "
           "cargo skyline build --release --features shared-runtime,effect-transform-test")
    if STAGE != "B" and package.name not in A6_IDS:
        show("A5   •   Compilation", "Laisse Ryujinx et Visionary fermés. La copie démarrera automatiquement.")
    filename = f"compilation-{package.name}.log" if package.name in A6_IDS else "compilation.log"
    with (work / filename).open("xb") as log:
        proc = subprocess.run(["wsl.exe", "--", "bash", "-lc", cmd], cwd=root,
                              stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
    if proc.returncode:
        tail = (work / filename).read_text("utf-8", errors="replace").splitlines()
        raise ValueError("Échec de compilation avant déploiement. " + "\n".join(tail[-10:]))
    image = c.plain(output).read_bytes()
    verify_package(image, manifest.read_bytes())
    with (package / "plugin.nro").open("xb") as f:
        f.write(image)


def a5_files(c, work, first, built, reuse=None):
    import hashlib
    import secrets
    identity = secrets.token_hex(16)
    if reuse:
        check(re.fullmatch(r"A75_A5_[0-9]{8}_[0-9]{6}_[0-9]{6}", reuse), "Nom de séance A5 incorrect")
        previous = c.plain(STORE / reuse)
        ack = c.read(c.plain(previous / "restored.json"))
        setup = c.read(c.plain(previous / "installation.json"))
        old = c.plain(previous / "paquet")
        check(ack["before"] == ack["after"] == c.read(c.plain(first / "backup.json"))["before"] and
              ack["intent"] == c.digest(c.plain(previous / "intent.json")) and
              c.read(c.plain(previous / "intent.json"))["build"] == REV and
              setup["live"] == c.digest(built) and contents(c,old) == setup["package"],
              "Ancien paquet A5 différent ou copie non restaurée")
        identity = c.read(old / "runtime_rules.json")["id"]
        check(re.fullmatch("[0-9a-f]{32}",identity), "Identité A5 invalide")
    baseline = c.load_plan(c.plain(first / "pilot"))
    empty = baseline["script"]["sessions"][0][0]["message"]["rules"]
    check(all(not v for k,v in empty.items() if k != "wavedash_mechanics") and
          not empty["wavedash_mechanics"]["fighters"], "Référence Live non vide")
    base, spec = a5_scenario(identity, empty)
    steps = spec["script"]["sessions"][0]
    steps.extend(steps[3:5])
    revision = hashlib.sha256(json.dumps([base, "", {}], sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    package = work / "paquet"
    package.mkdir()
    c.write_new(package / "runtime_rules.json", dict(abi=1, engine="0.1.0", revision=revision, id=identity,
                name=TEST_MOD, scripts="", script_groups=[], script_fighters={}, files={}, requires=["runtime-v1"],
                targets={f"{KIRBY}:{NAIR}": "Kirby / attack_air_n"}, rules=base))
    (package / "info.toml").write_text('display_name = "Visionary75Test"\nauthors = "Visionary"\n'
                                        'version = "1.0.0"\ndescription = "Validation A5"\ncategory = "Misc"\n', "utf-8")
    # Le projet vide est le témoin. Les éditions sont publiées par le scénario, sans lancer l'éditeur.
    reference = c.plain(REPO / "tests/validation_projects/vanilla/modproject.json")
    check(c.read(reference)["fighters"] == {}, "Le projet de référence contient des éditions")
    shutil.copyfile(reference, work / "modproject.json")
    (work / "modproject.visionary-id").write_text(identity + "\n", "ascii")
    c.write_new(work / "scenario.json", spec)
    c.write_new(work / "attendu.json", dict(build=REV, rates=A5_RATES, damage_by_jump=DAMAGE, same_jump=[5,6], suppressed=2,
                longer_stop=[5,6], late=[4,5], tick=7200, span=[0,15], manifest=c.digest(package / "runtime_rules.json"),
                script=c.digest(work / "scenario.json"), project=c.digest(work / "modproject.json")))
    if reuse:
        check(c.digest(old / "runtime_rules.json") == c.digest(package / "runtime_rules.json"),
              "Ancien scénario A5 différent")
        shutil.copyfile(old / "plugin.nro", package / "plugin.nro")
        check(contents(c,package) == setup["package"], "Copie du paquet différente")
        verify_package((package / "plugin.nro").read_bytes(), (package / "runtime_rules.json").read_bytes())
    else:
        compile_package(c, work, package)
    check(c.digest(package / "runtime_rules.json") == c.read(work / "attendu.json")["manifest"],
          "Manifeste changé pendant la compilation")
    record("Mod A5 vérifié " + c.digest(package / "plugin.nro") + " | Live " + c.digest(built))
    shutil.copyfile(built, work / "live.nro")
    return spec


def a5_restore(c, work, sd, info):
    c.closed()
    journal = c.read(c.plain(work / "intent.json"))
    check(journal["sd"] == str(sd) and journal["build"] == REV and journal["before"] == info["before"],
          "Journal de restauration étranger à la copie")
    setup = c.read(c.plain(work / "installation.json"))
    check(setup["live"] == info["candidate"] and setup["sd"] == str(sd), "Cible de reprise différente")
    problems = []
    out = work / "pilot"
    if c.plain(sd / c.ARM).exists():
        try:
            plan = c.load_plan(c.plain(out))
            check(plan["config"]["build"] == REV and plan["sd"] == str(sd), "Séance étrangère")
            c.cleanup(sd, plan)
        except Exception as error:
            problems.append(str(error))
    for rel, name, wanted in ((c.MODS / TEST_MOD, "paquet", setup["package"]),
                              (c.LIVE, "live.nro", {".": info["candidate"]})):
        try:
            src, dst = c.plain(sd / rel), c.plain(work / name)
            if not os.path.lexists(dst) and src.exists():
                check(contents(c, src) == wanted, "Contenu de test modifié, conservé sur la copie")
                src.rename(dst)
            check(contents(c, dst) == wanted, "Fichier de test manquant ou différent")
        except Exception as error:
            problems.append(f"{name} — {error}")
    restore_originals(c, work, sd, info["before"], problems)


def a5_install(c, work, sd, info):
    before = info["before"]
    mod = c.MODS / TEST_MOD
    check(not os.path.lexists(c.plain(sd / mod)) and not c.plain(sd / c.ARM).exists()
          and c.inventory(sd) == before, "La copie a changé ou un test est déjà installé")
    package = contents(c, work / "paquet")
    check(c.digest(work / "live.nro") == info["candidate"], "Live du candidat différent")
    check(set(package) == {".", "runtime_rules.json", "info.toml", "plugin.nro"}, "Contenu du paquet inattendu")
    c.write_new(work / "installation.json", dict(package=package, live=info["candidate"], sd=str(sd)))
    originals = save_originals(c, work, sd, before, expected="Voir attendu.json et scenario.json")
    c.closed()
    for rel in targets(c):
        dst = c.plain(work / "ecartes" / rel.name)
        check(not os.path.lexists(dst) and contents(c, sd / rel) == originals[rel.name], "Déplacement refusé")
        (sd / rel).rename(dst)
    for name, rel in (("live.nro", c.LIVE), ("paquet", mod)):
        check(not os.path.lexists(c.plain(sd / rel)), "Nouvelle destination déjà utilisée")
        (work / name).rename(sd / rel)
    expected = {k:v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in targets(c))}
    expected[c.LIVE.as_posix()] = info["candidate"]
    expected.update({(mod / k).as_posix():v for k,v in package.items() if v is not None})
    check(c.inventory(sd) == expected, "Inventaire de test différent")
    record("Sauvegardes vérifiées. Un seul mod de test et le Live du candidat sur la copie.")
    return expected


def a5_move(trace, client, n, entry, step, *, a6=None):
    near = a6 is not None or n > 3
    label = a6_label(a6["index"]) if a6 else f"{n}/6"
    where = "Place-toi contre Mario au sol." if near else "Reste loin de Mario."
    gesture = "Fais un grand saut sur place, puis A en montant."
    if n == 6 and trace.hit_jump == "jump_f_mini":
        gesture = "Petit saut comme au passage 5. Appuie sur saut et A en même temps."
    if a6 and a6["jump"] == "jump_f_mini":
        gesture = "Petit saut comme au premier essai. Appuie sur saut et A en même temps."
    action = where + " Relâche le stick. " + gesture
    show(f"{label}   •   À toi", action, "#8bf5bb")
    deadline = time.monotonic() + step["hold"]
    reminder = time.monotonic() + 10
    current = []
    entry["retries"] = []
    while time.monotonic() < deadline:
        batch = trace.poll()
        for i, row in enumerate(batch):
            check(row["event"] not in ("restored", "end"), "Fin de séance avant le coup attendu")
            if row["event"] != "fighter" or (row["client"], row["generation"]) != (client.client, n):
                continue
            d = row["data"]
            check(d["kind"] in (0, KIRBY) and d["costume"] == 0, "Kirby J1 et Mario CPU, premiers costumes requis")
            if d["kind"] == KIRBY and d["motion"] != NAIR:
                if not current:
                    continue
                actor = [r["data"] for r in current if r["data"]["kind"] == KIRBY]
                damage = [r["data"]["damage"] for r in current if r["data"]["kind"] == 0]
                check(damage, "Mario CPU absent des relevés")
                touched = any(d["hit"] or d["shield"] for d in actor) or max(damage) > min(damage)
                reason = ""
                if actor[-1]["frame"] < 15:
                    reason = "Coup trop court"
                elif near and not touched:
                    reason = "Mario manqué"
                elif not near and touched:
                    reason = "Éloigne-toi de Mario"
                start, stop = current[0]["seq"], row["seq"]
                jump = trace.jumps.get(start)
                if not reason and near and jump is None:
                    reason = "Saut non identifié"
                if not reason and a6 and a6["jump"] and jump != a6["jump"]:
                    reason = "Reprends la hauteur du premier saut"
                if a6 and damage[0] != 0:
                    reason = "Mario doit repartir à 0 %"
                if not reason and n == 6 and jump != trace.hit_jump:
                    reason = "Même hauteur de saut qu’au passage 5 requise"
                if not reason:
                    if n == 5:
                        trace.hit_jump = jump
                    entry.update(first=start, stop=stop, jump=jump)
                    trace.pending = batch[i+1:]
                    return
                entry["retries"].append([start, stop, reason])
                current = []
                retry = "Remets Mario à 0 %. " + action if a6 and (touched or damage[0]) else action
                show(f"{label}   •   {reason}, recommence", retry, "#8bf5bb")
                reminder = time.monotonic() + 10
            elif current or d["kind"] == KIRBY:
                if not current:
                    show(f"{label}   •   Coup détecté", "Attends le prochain signal. Laisse le jeu tourner.")
                current.append(row)
        if not current and time.monotonic() > reminder:
            show(f"{label}   •   Aérien neutre attendu", action, "#8bf5bb")
            reminder = time.monotonic() + 15
        try:
            h, body = client.status(min(deadline, time.monotonic()+.28))
            if h == "Nro2Live":
                check(body["state"]["active"] == n, "Changement de configuration inattendu")
        except TimeoutError:
            pass
    raise TimeoutError(f"Passage {n} incomplet dans le délai")


def a5_wait_late(trace, client, active):
    # Refaire automatiquement la transition après deux minutes en entraînement.
    # Les relectures ne modifient pas la génération active.
    target = 7200
    deadline = time.monotonic() + 180
    show("Six coups détectés", "Reste en entraînement sans pause. Contrôle automatique des confirmations Live.")
    while time.monotonic() < deadline:
        for r in trace.poll():
            check(r["event"] not in ("restored","end"), "Fin prématurée du Live")
            if r["event"] == "checkpoint" and r["tick"] < target:
                show(f"Suivi du Live   •   {r['tick']//60} s", "Laisse le jeu tourner sans frapper ni faire pause.")
            if r["event"] == "fighter" and r["tick"] >= target:
                check((r["client"],r["generation"]) == (client.client,active), "Génération tardive inattendue")
                return
        try:
            h, body = client.status(min(deadline,time.monotonic()+.28))
            if h == "Nro2Live":
                check(body["state"]["active"] == active, "Changement inattendu pendant l’attente")
        except TimeoutError:
            pass
    raise TimeoutError("Contrôle tardif non atteint")


def a5_play(c, p, out, trace, sd):
    plan = trace.plan
    show("Entraînement détecté", "Place-toi loin de Mario. Attends le signal vert.")
    log = dict(run=plan["config"]["run"], sent=[], complete=False)
    start = time.monotonic()
    try:
        with socket.create_connection(("127.0.0.1", port_of(sd)), timeout=5) as conn:
            client = p.Client(conn, plan["registered"])
            active = client.confirm(0, "installed", 0)
            for n, step in enumerate(next(p.steps(plan)), 1):
                if n == 7:
                    a5_wait_late(trace, client, active)
                if n <= 6:
                    show(f"Préparation du passage {n}/6", "Attends le vert. Garde le jeu en marche.")
                else:
                    show(f"Contrôle automatique {n-6}/2", "Ne fais plus de coups. Garde le jeu en marche.")
                check(trace.logger.thread.is_alive(), "Journal Skyline déconnecté pendant le test")
                t = time.monotonic()
                entry = dict(client=client.client, generation=n, message=p.fingerprint(step["message"]),
                             sent_ms=round((t-start)*1000, 3))
                log["sent"].append(entry)
                client.send(generation=n, **step["message"])
                active = client.confirm(n, step["expect"], active)
                entry.update(active=active, result=step["expect"], ms=round((time.monotonic()-t)*1000, 3))
                record(f"Live {n}/8 confirmé en {entry['ms']:.1f} ms.")
                if n == 1 and STAGE == "GroupeA":
                    trace.first_control(client, active)
                if n <= 6:
                    a5_move(trace, client, n, entry, step)
                    record(f"Passage {n} détecté, relevés {entry['first']} à {entry['stop']-1}.")
            log["logger_connected"] = trace.logger.thread.is_alive()
        log["complete"] = True
        show("Six passages détectés", "Ne fais plus de coups. Reste en entraînement sans pause.")
    except Exception as exc:
        log["error"] = str(exc)
        raise
    finally:
        c.write_new(out / "client.json", log)


def a5_observe(rows, entry, n, report, *, a6=None):
    from capture import target_changes
    first, stop = entry["first"], entry["stop"]
    check(1 <= first < stop <= len(rows) and rows[stop-1]["event"] == "fighter" and
          rows[stop-1]["data"]["kind"] == KIRBY and rows[stop-1]["data"]["motion"] != NAIR,
          "Mouvement incomplet")
    window = rows[first-1:stop-1]
    check(all((r["client"], r["generation"]) == (entry["client"], n) and r["event"] != "dispatch"
              for r in window), "Générations mélangées ou commande injectée")
    span, following = [], {}
    for row in window:
        if row["event"] != "fighter":
            continue
        d = row["data"]
        check(d["costume"] == 0 and d["kind"] in (0, KIRBY), "Combattant inattendu")
        if d["kind"] == KIRBY:
            span.append(row)
            following[row["seq"]] = []
        else:
            check(span, "Première mesure décalée")
            following[span[-1]["seq"]].append(row)
    # Une dernière observation au sol peut encore porter le mouvement aérien.
    # Contrôler exactement du début à la frame moteur 15, avant l'atterrissage.
    end = next((i for i,r in enumerate(span) if r["data"]["frame"] >= 14.99), None)
    check(end is not None, "Frame moteur 15 absente")
    span = span[:end+1]
    samples = [r["data"] for r in span]
    check(abs(samples[0]["frame"]) < .01 and abs(samples[-1]["frame"]-15) < .01 and
          len({(d["object"],d["serial"],d["status"]) for d in samples}) == 1 and
          all(d["air"] and d["motion"] == NAIR and not d["shield"] for d in samples) and
          all(b["tick"] == a["tick"]+1 and b["data"]["frame"] >= a["data"]["frame"]
              for a,b in zip(span,span[1:])), "Action incomplète ou interrompue dans la fenêtre")
    early, late = a6["rate"] if a6 else A5_RATES[n-1]
    expected = 0
    if a6 or n > 3:
        previous = next((rows[i] for i in range(first-2, -1, -1)
                         if rows[i]["event"] == "fighter" and rows[i]["data"]["kind"] == KIRBY), None)
        jump = previous and jump_before(previous, span[0])
        check(jump in DAMAGE and entry.get("jump", jump) == jump, "Saut précédent absent ou incohérent")
        expected = a6["damage"][jump] if a6 else DAMAGE[jump][n-4]
        report.update(jump=jump, expected=expected)
    target = [r["data"] for src in span for r in following[src["seq"]]]
    if a6:
        check(target and target[0]["damage"] == 0, "Mario ne part pas de 0 %")
    # Plusieurs observations de Mario au même tick comptent pour un seul tick d'arrêt.
    frozen = [i for i,src in enumerate(span) if any(r["data"]["stopped"] for r in following[src["seq"]])]
    held = [i for i,d in enumerate(samples) if 8.99 <= d["frame"] < 9.99]
    deltas = [round(b["damage"]-a["damage"],3) for a,b in zip(target,target[1:]) if b["damage"] != a["damage"]]
    report.update(deltas=deltas, stopped=len(frozen), impact_ticks=len(held), rates=[], masks=[])
    for lo, hi in [(8.99,10.99), (10.99,15.01)]:
        report["masks"].append(sorted({d["attacks"] for d in samples if lo <= d["frame"] < hi}))
    # FT_MOTION_RATE agit sur la progression. Le champ MotionModule::rate reste distinct.
    for lo, hi in [(-.01,7.99),(10.99,14.99)]:
        report["rates"].append(sorted({round(b["frame"]-a["frame"],4) for a,b in zip(samples,samples[1:])
                                       if lo <= a["frame"] < hi}))
    target_changes(span, following, dict(kind=0, costume=0, deltas=[expected] if expected else []))
    check(all(d["attacks"] == int(d["frame"] >= (10.99 if n == 2 else 8.99)) for d in samples),
          "Masque de frappe ou réapparition inattendu")
    check(any(d["hit"] for d in samples) == bool(expected) and bool(frozen) == bool(expected),
          "Impact ou arrêt de Mario inattendu")
    if expected:
        first_hit = next(d["frame"] for d in samples if d["hit"])
        check(8.99 <= first_hit < 10.01 and len(held) > 1 and
              frozen == list(range(frozen[0], frozen[-1]+1)) and
              abs(frozen[0]-held[0]) <= 1 and abs(frozen[-1]-held[-1]) <= 1,
              "Impact et arrêt de la cible non concordants")
        changes = [i for i,src in enumerate(span)
                   if any(r["data"]["damage"] > target[0]["damage"] for r in following[src["seq"]])]
        check(changes and changes[0] == frozen[0] and abs(changes[0]-held[0]) <= 1, "Dégâts décalés de la première frappe")
    for a,b in zip(samples,samples[1:]):
        f = a["frame"]
        if expected and 8.99 <= f < 9.99:
            continue
        speed = early if f < 7.99 else late
        check(not a["stopped"] and math.isclose(a["rate"],1.,abs_tol=.001)
              and math.isclose(b["frame"]-f,speed,abs_tol=.01),
              f"Progression inattendue à la frame moteur {f:.3f}")


def a5_sites(raw, rows, sent):
    # La ligne du hook précède parfois la première observation de l’aérien.
    # Lier chaque appel à son mouvement, sans compter les tentatives précédentes.
    pattern = re.compile(rf"RATE hit motion={NAIR:#x} frame=([-.0-9]+) was=([-.0-9]+) suppress=false")
    calls = []
    seq = 0
    for line in raw.splitlines():
        if line.startswith("V75 "):
            seq += 1
        elif match := pattern.fullmatch(line):
            calls.append((seq, float(match[1]), float(match[2])))
    result = []
    for entry in sent:
        first, stop = entry["first"], entry["stop"]
        previous = first - 1
        while previous and rows[previous-1]["event"] == "fighter" and rows[previous-1]["data"]["kind"] != KIRBY:
            previous -= 1
        result.append([(frame, value) for anchor, frame, value in calls if previous <= anchor < stop])
    return result


def a5_check_sites(n, observed):
    sites = [(0, .75), (8, 1.)] if n == 2 else ([] if n == 6 else [(0, .75)])
    check(len(observed) == len(sites) and all(f-.5 <= where < f+.5 and math.isclose(value, native, abs_tol=.001)
          for (where, value), (f, native) in zip(observed, sites)), "Appels natifs de vitesse différents")


def a5_review(c, work, out, spec, status):
    plan, rows = c.verify(out, REV)
    if STAGE == "GroupeA":
        check_recording(plan, rows)
    log = c.read(out / "client.json")
    expected = c.read(work / "attendu.json")
    check(plan["script"] == spec["script"] and plan["registered"] == spec["registered"] and
          len(log["sent"]) == 8 and log["complete"] and
          c.digest(work / "scenario.json") == expected["script"] and plan["project"] == expected["project"]
          and c.digest(work / "paquet/runtime_rules.json") == expected["manifest"], "Scénario différent")
    raw = (out / "diag.txt").read_text("utf-8-sig")
    calls = a5_sites(raw, rows, log["sent"][:6])
    record(f"Révision {REV} | Séance {log['run']} | {len(rows)} relevés. Un mod enregistré.")
    record("Appels FT_MOTION_RATE ciblés (frame, valeur initiale) " + str(calls))
    results, issues = [], []
    late = [r["tick"] for r in rows if r["event"] == "installed" and r["generation"] in (7,8)]
    timings = [round(s["ms"],1) for s in log["sent"]]
    tcp = re.findall(r"^TCP frame=(\d+) client=(\d+) outbox=Some\((\d+)\).*?dropped=(\d+).*?send_errors=(\d+)", raw, re.M)
    record(f"Confirmations (ms) {timings} | transition automatique aux ticks {late}.")
    record("TCP (tick, file, pertes, erreurs) " + str([tuple(map(int,[a,b,d,e])) for a,client,b,d,e in tcp if client != '0']))
    if len(late) != 2 or min(late) < expected["tick"] or not log.get("logger_connected"):
        issues.append("Contrôle tardif incomplet")
    if any(int(lost) or int(errors) for _,_,_,lost,errors in tcp) or not any(client != '0' for _,client,*_ in tcp):
        issues.append("Compteurs TCP absents ou en erreur")
    if max(s["ms"] for s in log["sent"]) >= 5000:
        issues.append("Seuil de cinq secondes de l’éditeur atteint")
    for n, entry in enumerate(log["sent"][:6], 1):
        report = dict(passage=n)
        results.append(report)
        try:
            a5_observe(rows, entry, n, report)
            a5_check_sites(n, calls[n-1])
        except (ValueError, KeyError, IndexError, TypeError) as error:
            issues.append(f"{n}/6 — {error}")
        record(f"{n}/6 | progression {report.get('rates')} | masques {report.get('masks')} | "
               f"saut {report.get('jump','-')} | dégâts {report.get('deltas')} | arrêt Mario {report.get('stopped')} | zone F10 {report.get('impact_ticks')}")
    if results[4].get("jump") != results[5].get("jump"):
        issues.append("Sauts non comparables entre les passages 5 et 6")
    if any(results[4].get(k,0) <= results[5].get(k,0) for k in ("stopped","impact_ticks")):
        issues.append("Arrêt prolongé du passage 5 non confirmé")
    c.write_new(work / "mesures.json", dict(run=log["run"], observations=results, issues=issues,
                native=calls, confirmations=timings, late=late, exit_code=status, restored=c.digest(work / "restored.json"),
                expected=c.digest(work / "attendu.json"), finish=c.digest(out / "finish.json")))
    if STAGE == "GroupeA" and not issues:
        record("Kirby vérifié. Six passages et deux confirmations tardives conformes.")
    elif issues:
        show("A5   •   Mesures à vérifier", "Copie restaurée. " + " | ".join(issues), "#ffc891")
    elif status:
        show("A5   •   Sortie anormale", "Six passages conformes. Copie restaurée. Sortie BSD " +
             exit_text(status) + ". Envoie le bilan.", "#ffc891")
    else:
        show("A5 vérifié", "Six passages conformes. Copie restaurée. Envoie le bilan.", "#8bf5bb")


def run_a5(work, c, p, reuse=None, *, group=None):
    c.closed()
    first = c.plain(STORE / "A75_Premier")
    info = c.read(c.plain(first / "backup.json"))
    sd, before = c.plain(Path(info["sd"])), info["before"]
    source, base, copy = isolated(c, sd)
    if group is not None:
        check(group == dict(info, build=REV, candidate=group["candidate"]) and group["build"] == CANDIDATE and
              work.parent.parent == STORE and work.name == "A5", "Groupe A incohérent")
        info = group
    check(info["build"] == REV and (group is not None or work.parent == STORE)
          and copy not in work.parents and base not in work.parents, "Révision ou emplacement de travail inattendu")
    pending = unfinished(c, "A5")
    if pending:
        check(len(pending) == 1, "Plusieurs restaurations en attente")
        record("Reprise de la restauration de " + pending[0].name)
        a5_restore(c, pending[0], sd, info)
        check(c.inventory(source) == before, "Inventaire d’origine différent")
        show("Copie rétablie", "Séance interrompue restaurée. Relance la commande pour commencer A5.")
        return
    check(not unfinished(c, "A4"), "La copie doit d’abord être restaurée après A4")
    exe, _ = check_pair(c, first, source, base, copy, sd, before)
    built = c.plain(REPO / "plugins/slight_replica/target/aarch64-skyline-switch/release" / c.LIVE.name)
    check(info["candidate"] != before[c.LIVE.as_posix()] and c.digest(built) == info["candidate"],
          "NRO compilé différent du candidat testé")
    check(reuse or shutil.disk_usage(REPO).free >= 2 * 2**30, "Espace libre insuffisant pour la compilation")
    spec = a5_files(c, work, first, built, reuse)
    load_code()
    c.closed()
    check(isolated(c, sd) == (source, base, copy), "Cible modifiée")
    check_pair(c, first, source, base, copy, sd, before)
    diag = c.plain(sd / c.DIAG)
    shutil.copyfile(diag, work / "diag-precedent.txt")
    check(c.digest(diag) == c.digest(work / "diag-precedent.txt"), "Diagnostic mal sauvegardé")
    out = work / "pilot"
    try:
        expected = a5_install(c, work, sd, info)
        plan = c.prepare(sd, out, REV, "live", work / "scenario.json", work / "modproject.json")
        check(plan["before"] == expected and plan["registered"] == spec["registered"] and
              plan["script"] == spec["script"] and
              all(plan["config"][k] == v for k,v in spec["filter"].items()), "Scénario modifié")
        started = time.time()
        status = capture_live(c, p, work, sd, exe, plan, a5_play,
                              "Kirby J1 et Mario CPU immobile à 0 %, premiers costumes. "
                              "Terrain d’entraînement, usure désactivée. Reste loin de Mario et attends le vert.")
    finally:
        if (work / "intent.json").exists():
            a5_restore(c, work, sd, info)
        check(c.inventory(source) == before, "L’inventaire d’origine a changé")
        record("Inventaire de la source inchangé.")
    if status:
        record("Windows | " + application_events(started, time.time()))
    a5_review(c, work, out, spec, status)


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


def interrupted_a5(c, p, name):
    """Read the archived prefix only. An interrupted run has no final proof."""
    from capture import decode, pair, TRANSITIONS
    check(re.fullmatch(r"A75_A5_[0-9]{8}_[0-9]{6}_[0-9]{6}", name), "Nom de séance A5 incorrect")
    folder = c.plain(STORE / name)
    def archive(rel):
        return c.plain(folder / rel)

    plan = c.load_plan(archive("pilot"))
    cfg = plan["config"]
    log = c.read(archive("pilot/client.json"))
    ack = c.read(archive("restored.json"))
    intent = c.read(archive("intent.json"))
    expected = c.read(archive("attendu.json"))
    sent = log["sent"]
    check(ack["intent"] == c.digest(archive("intent.json")) and ack["after"] == ack["before"] == intent["before"]
          and intent["build"] == cfg["build"] == expected["build"] == REV and
          plan["mode"] == "live" and log["complete"] is False and log["run"] == cfg["run"] and
          (cfg["kind"], cfg["motion"]) == (KIRBY, NAIR) and len(plan["registered"]) == 1 and
          expected["manifest"] == c.digest(archive("paquet/runtime_rules.json")) and
          expected["script"] == c.digest(archive("scenario.json")) and expected["project"] == plan["project"]
          and c.read(archive("scenario.json"))["script"] == plan["script"], "Archives A5 incohérentes")
    steps = next(p.steps(plan))
    check(1 <= len(sent) <= len(steps) and len(steps) in (6,8) and
          all(pair(s) == (sent[0]["client"], i) and s["message"] == p.fingerprint(steps[i-1]["message"])
              for i,s in enumerate(sent,1)), "Envois différents du scénario A5")
    diag = archive("diag-interrompu.txt")
    raw = diag.read_text("utf-8-sig", errors="replace")
    check(re.findall(r"^build=(.+)$", raw, re.M) == ["nro3-" + REV] and
          re.findall(r"^NRO2 registered ([0-9a-f]{32})$", raw, re.M) == plan["registered"]
          and raw.count("NRO2 owner=") == raw.count("NRO2 published ") == 1, "Version ou mod différent")
    record(f"Lecture seule | {name} | {REV[:12]} | Live {c.digest(archive('live.nro'))[:16]} "
           f"| mod {c.digest(archive('paquet/plugin.nro'))[:16]} | journal {c.digest(diag)[:16]}")
    record("Client (temps depuis le début du pilotage et délai de confirmation) | " + " | ".join(
           f"{s['generation']} à {s['sent_ms']/1000:.2f} s, " +
           (f"{s['ms']:.1f} ms" if "ms" in s else "sans confirmation") for s in sent))
    rows, events, alerts, tcp = [], [], [], []
    gap = None
    tick = 0
    for line in raw.splitlines():
        if line.startswith("V75 "):
            try:
                r = decode(line[4:])
            except ValueError:
                gap = gap or len(rows)+1
                continue
            check(r["run"] == cfg["run"], "Séance mélangée")
            tick = r["tick"]
            if gap is None:
                if r["seq"] == len(rows)+1:
                    rows.append(r)
                else:
                    gap = len(rows)+1
            event, d = r["event"], r["data"]
            if event in TRANSITIONS or event == "restored":
                events.append(f"{d['client']}/{d['generation']} {event}@{tick}")
            if event in ("end","checkpoint") and (event == "end" or d["lost"]):
                alerts.append(f"{tick} {event} perdus={d['lost']}")
        elif line.startswith("TCP frame="):
            tcp.append((tick, line[:240]))
        elif line.startswith(("NRO2 Live ", "NRO3 ignored frame:", "NRO3 Live partial ",
                              "SRV recv ", "TCP send ", "NRO2 restore failed", "TCP mode=")):
            alerts.append(f"{tick} {line[:200]}")
    check(rows and rows[0]["event"] == "start" and {k:v for k,v in rows[0]["data"].items() if k != "worker_clock"} ==
          dict(config=cfg, game="13.0.5", disabled="acmd", live=True), "Début de capture différent")
    record("Jeu (événement@tick) | " + " | ".join(events[-22:]))
    record("Journal Live | " + " | ".join(alerts[-12:]))
    if gap:
        record(f"Rupture au relevé {gap}. Seule la partie continue est relue pour les coups.")
    actions = [s for s in sent if "first" in s and s["stop"] <= len(rows)]
    anchor = rows[actions[-1]["stop"]-1] if actions else rows[0]
    record(f"Depuis la fin du dernier coup retenu | {anchor['tick']} → {rows[-1]['tick']} "
           f"sur {cfg['ticks']} | dernière génération {pair(rows[-1])} | "
           f"temps jeu ≈ {(rows[-1]['time']-anchor['time'])/19200000:.2f} s")
    if tcp:
        i = next((i for i,(t,_) in enumerate(tcp) if t >= anchor["tick"]), len(tcp)-1)
        for k in sorted({max(0,i-1),i,(i+len(tcp)-1)//2,len(tcp)-1}):
            record(f"Vers {tcp[k][0]} | {tcp[k][1]}")
    for entry in actions:
        n = entry["generation"]
        trials = [dict(entry, first=a, stop=b) for a,b,_ in entry.get("retries",[])] + [entry]
        for trial, calls in zip(trials, a5_sites(raw, rows, trials)):
            a5_read_move(rows, trial, calls, n, trial is entry)
    show("Lecture terminée", "Séance interrompue, A5 reste ouverte. Copie le bilan.")


def a5_read_move(rows, trial, calls, n, selected):
    first, stop = trial["first"], trial["stop"]
    check(1 <= first < stop <= len(rows), "Intervalle de coup illisible")
    window = rows[first-1:stop-1]
    fighters = [r for r in window if r["event"] == "fighter"]
    actor = [r["data"] for r in fighters if r["data"]["kind"] == KIRBY]
    target = [r["data"] for r in fighters if r["data"]["kind"] == 0]
    check(actor and target, "Combattant absent")
    active = next((d for d in actor if d["attacks"]), None)
    contact = next((d for d in actor if d["hit"]), None)
    def frame(d):
        return round(d["frame"],3) if d else "-"
    dx = "-"
    if active:
        index = next(i for i,row in enumerate(fighters) if row["data"] is active)
        other = next((row["data"] for row in fighters[index+1:] if row["data"]["kind"] == 0),None)
        if other:
            dx = round(abs(active["x"] - other["x"]),2)
    ref = f"{n} {'retenu' if selected else 'réessai'} #{first}"
    record(f"{ref} | début {frame(actor[0])} | zone {frame(active)} | écart X {dx} | "
           f"impact {frame(contact)} | Mario {target[0]['damage']:.2f} → {target[-1]['damage']:.2f} | FT {calls}")
    if not selected:
        return
    report, result = {}, "mesures partielles concordantes"
    try:
        a5_observe(rows, trial, n, report)
        a5_check_sites(n, calls)
    except (ValueError, KeyError, TypeError, IndexError) as error:
        result = str(error)
    rates = [sorted({round(d["rate"],4) for d in actor if a <= d["frame"] <= b}) for a,b in [(2,7),(12,15)]]
    masks = [sorted({d["attacks"] for d in actor if a <= d["frame"] < b}) for a,b in [(9,11),(12,15)]]
    record(f"{n} | champ rate {rates} | progression {report.get('rates')} | masques {masks} | arrêt Mario {report.get('stopped')} | {result}")
    # Reconstituer les fenêtres réellement traversées, sans inventer les frames sautées.
    transitions = []
    for d in actor:
        if not 6 <= d["frame"] <= 15:
            continue
        state = (frame(d), round(d["rate"],3), d["attacks"])
        if not transitions or transitions[-1] != state:
            transitions.append(state)
    record(f"{n} (frame/vitesse/masque) | " + " ".join(f"{f}/{v}/{m}" for f,v,m in transitions[:24]))


# Reprendre les scénarios privés sur la nouvelle révision sans recopier une seule observation.
CAPE = 56559821323
TARGETS = {81: "Plante", 18: "Dr. Mario", 21: "Marth", 6: "Kirby"}
ACTIONS = {
    81: "Grand saut, puis un aérien haut dès le début du saut, loin du CPU.",
    18: "Grand saut sur place, puis une cape en l’air (spécial côté). Relâche le stick. Reste loin du CPU.",
    21: ACTION,
}
ORDER = ("A5", "A1", "A2", "A3")
# Contrôles inchangés pour A5, A1 et A2 par rapport au lanceur e8ec041.
FIRST_GROUP_CHECKER = "c7b3a013d967539d0cbc824f750ab687a9ec81d866674182d8bb41776ef40250"


def advance_repo():
    branch = "test/nro3-validation"
    check(git("branch", "--show-current") == branch and
          git("remote", "get-url", "origin").lower().removesuffix(".git") ==
          "https://github.com/deklou/direct_visionary", "Vérifie la branche de test et le dépôt")
    head = git("rev-parse", "HEAD")
    check(head in (PARENT, REV) and not git("status", "--porcelain", "--", ".", ":(exclude)dev.ps1") and
          not git("diff", "--cached", "--name-only"), "Révision ou modifications locales inattendues")
    if head == REV:
        return
    show("PR 75   •   Mise à jour", "Vérification et avance de la branche de test. Laisse les applications fermées.")
    previous = (REPO / "dev.ps1").read_bytes()
    git("fetch", "--no-tags", "origin", "refs/heads/" + branch)
    check(git("rev-parse", "FETCH_HEAD") == REV and git("rev-parse", REV+"^") == head and
          not git("diff", "--name-only", head, REV, "--", "dev.ps1"), "Branche distante différente")
    git("merge", "--ff-only", REV)
    check((REPO / "dev.ps1").read_bytes() == previous, "Configuration locale différente")


def compile_live(c, folder, sd):
    import shlex
    def linux(path):
        check(re.fullmatch(r"[a-zA-Z]:[\\/][^\r\n]+", str(path)), "Chemin WSL attendu")
        return shlex.quote("/mnt/" + path.drive[0].lower() + path.as_posix()[2:])

    root = c.plain(REPO / "plugins/slight_replica")
    built = c.plain(root / "target/aarch64-skyline-switch/release" / c.LIVE.name)
    cmd = (f"cd {linux(root)} && CARGO_TERM_COLOR=never CARGO_TARGET_DIR=target "
           f"python3 tools/build_plugin.py --debug-off {linux(c.plain(sd / c.OFF))}")
    show("PR 75   •   Compilation du Live", "Laisse les applications fermées. Le panneau lancera la copie.")
    log = folder / "compilation-live.log"
    with log.open("xb") as file:
        run = subprocess.run(["wsl.exe", "--", "bash", "-lc", cmd], cwd=root,
                             stdin=subprocess.DEVNULL, stdout=file, stderr=subprocess.STDOUT)
    text = log.read_text("utf-8", errors="replace")
    check(not run.returncode and "Building with effect-transform-test" in text,
          "Compilation Live interrompue. " + "\n".join(text.splitlines()[-12:]))
    check(("nro3-" + REV).encode() in c.plain(built).read_bytes() and
          c.digest(built) == c.digest(c.plain(root / "target/output" / c.LIVE.name)),
          "Révision absente du NRO compilé ou sortie différente")
    load_code()
    return built


def previous_trial(c, stage, info):
    name = "Reprise" if stage == "A1" else stage
    kind = {"A1":81, "A2":18, "A3":21}[stage]
    for folder in sorted(STORE.glob(f"A75_{name}_*"), reverse=True):
        trial = c.plain(folder / "pilot")
        if not (trial / "finish.json").is_file() or not (folder / "restored.json").is_file():
            continue
        if c.read(c.plain(trial / "finish.json"))["cancelled"]:
            continue
        plan, rows = c.verify(trial, PREVIOUS)
        check(c.read(c.plain(folder / "backup.json")) == info and
              c.read(c.plain(folder / "restored.json"))["after"] == info["before"] and
              plan["sd"] == info["sd"] and plan["config"]["kind"] == kind and
              plan["before"] == {**info["before"], c.LIVE.as_posix():info["candidate"]} and
              len(plan["registered"]) == 2 and c.describe(rows)["paired_live_ticks"] > 0 and
              len(plan["checks"]) == (0 if stage == "A3" else 3), "Ancien scénario incohérent " + stage)
        if stage == "A2":
            verify_cape(rows, c.read(trial / "client.json"))
        if stage == "A3":
            verify_rates(rows, c.read(trial / "client.json"), rate_schedule(c, Path(info["sd"]), plan))
        spec = {key:plan[key] for key in ("checks", "registered", "script", "partial")}
        spec["filter"] = {k:v for k,v in plan["config"].items() if k not in ("run","build")}
        return trial, spec, plan["project"]
    raise ValueError(f"Référence restaurée {stage} introuvable")


def check_recording(plan, rows):
    check(rows and rows[0]["data"].get("worker_clock") is True
          and plan["config"]["build"] == REV, "Enregistreur réseau absent du candidat")
    final = rows[-1]["data"]
    record(f"Séance {plan['config']['run']} | {final['samples']} observations | {final['lost']} perte(s).")


def replay_trial(stage, work, c, pi, p, ref, built, info):
    c.closed()
    trial, spec, project = ref
    sd = c.plain(Path(info["sd"]))
    source, base, copy = isolated(c, sd)
    exe, _ = check_pair(c, STORE / "A75_Premier", source, base, copy, sd, info["before"])
    kind = spec["filter"]["kind"]
    schedule = rate_schedule(c, sd, spec) if stage == "A3" else []
    c.write_new(work / "scenario.json", spec)
    for path, name in [(trial / "modproject.json", "modproject.json"), (sd / c.LIVE, "original.nro"),
                       (sd / c.DIAG, "diag-precedent.txt")]:
        with c.plain(path).open("rb") as src, (work / name).open("xb") as dst:
            shutil.copyfileobj(src, dst)
        check(c.digest(path) == c.digest(work / name), "Sauvegarde non conforme")
    original = info["before"][c.LIVE.as_posix()]
    check(c.digest(work / "original.nro") == original and c.digest(work / "modproject.json") == project,
          "Projet ou NRO modifié")
    c.write_new(work / "attendu.json", dict(build=REV, stage=stage, schedule=schedule, project=project,
                script=c.digest(work / "scenario.json"), checker=c.digest(Path(__file__))))
    load_code()
    out = work / "pilot"
    c.write_new(work / "backup.json", info)
    try:
        pi.replace_live(sd, built, original, info["candidate"])
        plan = c.prepare(sd, out, REV, "live", work / "scenario.json", work / "modproject.json")
        check(plan["before"] == {**info["before"], c.LIVE.as_posix(): info["candidate"]} and
              plan["project"] == project and all(plan[k] == spec[k] for k in ("checks","registered","script","partial"))
              and all(plan["config"][k] == v for k,v in spec["filter"].items()), "Préparation différente")
        status = capture_live(c, p, work, sd, exe, plan, play if stage == "A3" else play_air,
                     f"{stage} • {TARGETS[kind]} J1, premier costume. Mario CPU immobile. Terrain d’entraînement. "
                     "Garde tes distances et attends le vert.")
    finally:
        pi.restore(sd, work)
        check(c.inventory(source) == info["before"], "L’inventaire d’origine a changé")
        record("Copie restaurée. Inventaire de la source inchangé.")
    plan, rows = c.verify(out, REV)
    check_recording(plan, rows)
    check(c.describe(rows)["paired_live_ticks"] > 0, "CPU absent")
    log = c.read(out / "client.json")
    if stage == "A1":
        check(len(log["sent"]) == 3 and log["conflict"]["ids"] == [0], "Conflit de cape non confirmé")
        result = c.assess(rows, plan)
        record("Plante vérifiée. Masques, cinq os et retour à la base conformes.")
    elif stage == "A2":
        result = verify_cape(rows, log)
        record("Cape vérifiée. Masques identiques, gravité 100 %, 50 %, 100 %. Deux retours à la base.")
    else:
        result = verify_rates(rows, log, schedule)
        record("Vitesses de Marth vérifiées " + str([[round(v, 3) for _,v in m] for m in result]))
    c.write_new(work / "mesures.json", dict(run=log["run"], observations=result, exit_code=status,
                finish=c.digest(out / "finish.json"), issues=[]))


def recover_group(c, pi, info):
    sd = c.plain(Path(info["sd"]))
    source, _, _ = isolated(c, sd)
    pending = []
    for path in STORE.glob("A75_GroupeA_*/A[1235]"):
        work = c.plain(path)
        key = "intent.json" if work.name == "A5" else "backup.json"
        if c.plain(work / key).exists() and not c.plain(work / "restored.json").exists():
            pending.append(work)
    if not pending:
        return False
    check(len(pending) == 1, "Plusieurs reprises en attente")
    work = pending[0]
    saved = c.read(c.plain(work.parent / "candidat.json"))
    check(saved == dict(info, build=REV, candidate=saved["candidate"]) and
          c.inventory(source) == saved["before"], "Sauvegarde d’une autre copie")
    if work.name == "A5":
        a5_restore(c, work, sd, saved)
    else:
        check(c.read(c.plain(work / "backup.json")) == saved, "Sauvegarde différente")
        if c.plain(sd / c.ARM).exists():
            plan = c.load_plan(c.plain(work / "pilot"))
            check(plan["sd"] == str(sd) and plan["config"]["build"] == REV, "Demande étrangère")
        pi.restore(sd, work)
    check(c.inventory(source) == c.inventory(sd) == info["before"], "Inventaire final différent")
    show("Copie restaurée", "La séance interrompue est conservée. Relance la même commande pour reprendre.")
    return True


def completed(c, stage, info):
    checker = c.digest(Path(__file__))
    for ok in sorted(STORE.glob(f"A75_GroupeA_*/{stage}/conforme.json"), reverse=True):
        work = c.plain(ok).parent
        stamp = c.read(ok)
        if stamp["build"] != REV or stamp["candidate"] != info["candidate"]:
            continue
        check(c.read(c.plain(work.parent / "candidat.json")) == info and
              stamp["checker"] == checker and stamp["stage"] == stage and
              stamp["files"] == proof_files(c, work), "Dossier de reprise modifié")
        plan, rows = c.verify(work / "pilot", REV)
        check_recording(plan, rows)
        check(c.read(work / "restored.json")["after"] == info["before"] and
              not c.read(work / "mesures.json")["issues"], "Séance non conforme")
        return work
    return None


def proof_files(c, work):
    return {f:c.digest(c.plain(work / f)) for f in ("mesures.json","restored.json","pilot/finish.json",
            "attendu.json","scenario.json","modproject.json","console-ryujinx.log")}


def review_marth(c, done, info, sd):
    # L’ancien pilote pouvait confondre une fin de mouvement et un nouveau départ.
    roots = {Path(path).parent for path in done.values()}
    check(len(roots) == 1, "Les trois séances ne viennent pas du même groupe")
    work = c.plain(roots.pop() / "A3")
    out = c.plain(work / "pilot")
    plan, rows = c.verify(out, REV)
    check_recording(plan, rows)
    log = c.read(out / "client.json")
    expected = c.read(c.plain(work / "attendu.json"))
    schedule = rate_schedule(c, sd, plan)
    check(c.read(c.plain(work / "backup.json")) == info and
          c.read(c.plain(work / "restored.json"))["after"] == info["before"] and
          plan["before"] == {**info["before"], c.LIVE.as_posix():info["candidate"]} and
          plan["sd"] == str(sd) and expected["checker"] == FIRST_GROUP_CHECKER and
          expected["script"] == c.digest(c.plain(work / "scenario.json")) and
          expected["project"] == plan["project"] and expected["schedule"] == list(map(list, schedule)) and
          (plan["config"]["kind"], plan["config"]["motion"]) == (FIGHTER, MOTION),
          "Ancienne capture de Marth différente")
    try:
        verify_rates(rows, log, schedule)
    except ValueError as exc:
        if str(exc) != "Attaque 3 incomplète":
            raise
    else:
        raise ValueError("Trois attaques déjà mesurées. Conserve les résultats pour vérification.")
    entry = log["sent"][2]
    key = entry["client"], entry["generation"]
    action = [r for r in rows if r["event"] == "fighter" and (r["client"],r["generation"]) == key
              and r["data"]["kind"] == FIGHTER and r["data"]["motion"] == MOTION]
    check(action, "Aucune observation de l’attaque 3")
    starts = sum(r["data"]["frame"] <= 1 for r in action)
    record(f"Ancienne A3 | Premier relevé de l’attaque sous le projet 3 à la frame "
           f"{action[0]['data']['frame']:.2f} | relevés de début (frame 0 à 1) : {starts}.")
    check(not starts, "Début de coup retrouvé. Envoie le bilan avant de rejouer.")
    record("Aucune attaque complète sous le projet 3. Seule la séance de Marth est à refaire.")


def group_a(folder, c, pi, p, *, only_marth=False, live=None):
    c.closed()
    first = c.plain(STORE / "A75_Premier")
    old = c.read(c.plain(first / "backup.json"))
    sd = c.plain(Path(old["sd"]))
    source, base, copy = isolated(c, sd)
    check(old["build"] == PREVIOUS and not unfinished(c, "A4") and not unfinished(c, "A5")
          and folder.parent == STORE and copy not in folder.parents and base not in folder.parents,
          "Vérifie la révision, l’isolement ou la restauration précédente")
    if recover_group(c, pi, old):
        return
    check_pair(c, first, source, base, copy, sd, old["before"])
    if only_marth:
        show("Reprise de Marth", "Vérification du NRO et des trois séances. Laisse les applications fermées.")
        check(min(shutil.disk_usage(path).free for path in (folder, sd)) >= 256 * 2**20,
              "Espace libre insuffisant pour les journaux")
        refs = {"A3": previous_trial(c, "A3", old)}
        built = c.plain(REPO / "plugins/slight_replica/target/aarch64-skyline-switch/release" / c.LIVE.name)
        check(("nro3-" + REV).encode() in built.read_bytes(), "Révision du NRO de test différente")
    else:
        check(min(shutil.disk_usage(path).free for path in (REPO, folder, sd)) >= 2 * 2**30,
              "Espace libre insuffisant pour la compilation")
        refs = {s:previous_trial(c, s, old) for s in ORDER[1:]}
        record("Scénarios A1 à A3 relus. Nouvelles mesures requises sur " + REV)
        built = live if live is not None else compile_live(c, folder, sd)
    info = dict(old, build=REV, candidate=c.digest(built))
    check(info["candidate"] not in (old["candidate"], old["before"][c.LIVE.as_posix()]), "Ancien NRO")
    c.write_new(folder / "candidat.json", info)
    record("Live vérifié " + info["candidate"])
    done = {}
    warnings = []
    for index, stage in enumerate(ORDER,1):
        previous = completed(c, stage, info)
        if previous:
            if live is not None:
                check_boot(c,previous)
            record(stage + " déjà conforme, dossier relu " + str(previous))
            work = previous
        else:
            check(not only_marth or stage == "A3", stage + " non vérifiée sur ce NRO. Reprise interrompue.")
            if only_marth:
                review_marth(c, done, info, sd)
            c.closed()
            load_code()
            work = c.plain(folder / stage)
            work.mkdir()
            progress = f"{index+5}/9" if live is not None else f"{index}/4"
            show(f"{progress}   •   {stage}   •   {TARGETS[6 if stage == 'A5' else refs[stage][1]['filter']['kind']]}",
                 "Laisse Visionary fermé. La copie de Ryujinx démarre automatiquement.")
            if stage == "A5":
                run_a5(work, c, p, group=info)
            else:
                replay_trial(stage, work, c, pi, p, refs[stage], built, info)
            result = c.read(c.plain(work / "mesures.json"))
            check(not result["issues"], stage + " à vérifier. " + " | ".join(result["issues"]))
            check(result["exit_code"] & 0xFFFFFFFF in (0, 0xC0000374),
                  "Nouvelle erreur de fermeture de Ryujinx. Envoie le bilan.")
            check(c.inventory(source) == c.inventory(sd) == info["before"], "Écart après restauration")
            if live is not None:
                check_boot(c,work)
            c.write_new(work / "conforme.json", dict(stage=stage, build=REV, candidate=info["candidate"],
                        checker=c.digest(Path(__file__)), files=proof_files(c, work)))
            record(stage + " conforme. Restauration vérifiée.")
        if c.read(work / "mesures.json")["exit_code"]:
            warnings.append(stage)
        done[stage] = str(work)
    c.write_new(folder / "bilan.json", dict(build=REV, sessions=done, unexpected_exit=warnings))
    detail = "Copie restaurée. Envoie le bilan."
    if warnings:
        detail += " Sortie anormale après capture sur " + ", ".join(warnings) + "."
    if live is None:
        show("A5, A1, A2 et A3 conformes", detail, "#ffc891" if warnings else "#8bf5bb")
    return done, warnings


def verify_cape(rows,log):
    """Complément aux tests de capture, sans déduire les dégâts d’un masque d’activation."""
    sent=log["sent"]
    check(len(sent)==4 and sent[0]["client"]!=sent[3]["client"],"Reconnexion absente")
    transitions=[(x["event"],x["client"],x["generation"]) for x in rows
                 if x["event"] in ("installed","refused","restored","superseded")]
    a,b=sent[0]["client"],sent[3]["client"]
    check(transitions==[("installed",a,1),("installed",a,2),("refused",a,2),("restored",0,0),
                        ("installed",b,1),("restored",0,0)],"Transition ou restauration inattendue")
    refused=next(x["seq"] for x in rows if x["event"]=="refused")
    check(log["refusal"].startswith("ambiguous Live ATTACK 18:56559821323:attack:0 slot=")
          and log["reread"] is True,"Refus de cape non confirmé")
    masks=[]
    samples=[]
    for n,entry in enumerate((sent[0],sent[2],sent[3]),1):
        key=entry["client"],entry["active"]
        action=[x for x in rows if (x["client"],x["generation"])==key and x["event"]=="fighter"
                and x["data"]["kind"]==18 and x["data"]["costume"]==0 and x["data"]["motion"]==CAPE
                and 3<=x["data"]["frame"]<20]
        check([x["data"]["frame"] for x in action]==list(range(3,20))
              and action[-1]["seq"]==entry["observed_seq"],f"Cape {n} incomplète ou répétée")
        check(n!=2 or action[0]["seq"]>refused,"La cape a précédé le refus")
        masks.append([x["data"]["attacks"] for x in action])
        lo,hi,scale=(5,14,.5) if n==2 else (10,20,1.)
        held=[]
        for x in action:
            d=x["data"]
            f=int(d["frame"])+1
            v=d["stall"]
            if lo<=f<=hi:
                check(isinstance(v,list) and len(v)==4 and all(math.isfinite(z) for z in v)
                      and v[1]<0 and math.isclose(v[1]*scale,v[2],rel_tol=1e-5)
                      and v[2]==v[3], f"Gravité de la cape {n} différente à F{f}")
                held.append(v)
            else:
                check(v is None,f"Suspension inattendue de la cape {n} à F{f}")
        check(all(v==held[0] for v in held),f"Reprise de la suspension pendant la cape {n}")
        samples.append(dict(begin=lo,end=hi,ratio=scale,gravity=held[0],masks=masks[-1]))
    check(masks[0]==masks[1]==masks[2],"Activations de la cape différentes entre les trois passages")
    return samples


def play_air(c, p, out, trace, sd):
    plan=trace.plan
    show("Entraînement détecté","Éloigne-toi du CPU. Attends le signal vert avant de frapper.")
    log=dict(run=plan["config"]["run"],sent=[],complete=False)
    start=time.monotonic()
    passage=0

    class CheckedClient(p.Client):
        def status(self,deadline):
            h,b=super().status(deadline)
            if h=="Nro2Live" and b["state"]["active"]==2:
                groups=b["attack_conflicts"]
                check(len(groups)==1 and groups[0]["reason"]=="ambiguous"
                      and groups[0]["fighter_kind"]==18 and groups[0]["motion"]==CAPE
                      and groups[0]["ids"]==[0] and sorted(groups[0]["slots"])==list(range(8)),
                      "Conflit différent de la cape ID 0")
                log["conflict"]=groups[0]
                if b["state"]["requested"]==3 and trace.config["kind"] == 18:
                    reason=b["state"]["rejection"] or ""
                    check(reason.startswith("ambiguous Live ATTACK 18:56559821323:attack:0 slot="),
                          "Motif de refus inattendu")
                    log["refusal"]=reason
            return h,b

        def reread(self):
            self.send(status_v1=True)
            until=time.monotonic()+15
            while time.monotonic()<until:
                h,b=self.status(until)
                if h=="Nro2Live" and b["generation"]==0 and b["state"]["requested"]==3:
                    check(b["state"]["active"]==2 and b["state"]["rejection"]==log["refusal"],
                          "Le refus a modifié la génération active")
                    log["reread"]=True
                    return
            raise TimeoutError("Confirmation du refus non reçue")

    try:
        for index,session in enumerate(p.steps(plan)):
            if index:
                show("Coup 2 détecté","Retour à la base et reconnexion automatiques. Attends le vert.")
                trace.restored()
            with socket.create_connection(("127.0.0.1",port_of(sd)),timeout=5) as conn:
                client=CheckedClient(conn,plan["registered"])
                active=client.confirm(0,"installed",0)
                if index:
                    check(client.client!=log["sent"][0]["client"],"Identifiant de connexion réutilisé")
                for n,step in enumerate(session,1):
                    show(f"Préparation   •   {passage+1}/3" if not passage else f"Coup {passage} détecté",
                         "Attends le prochain signal vert. Laisse le jeu tourner.")
                    t=time.monotonic()
                    entry=dict(client=client.client,generation=n,message=p.fingerprint(step["message"]),
                               sent_ms=round((t-start)*1000,3))
                    log["sent"].append(entry)
                    client.send(generation=n,**step["message"])
                    active=client.confirm(n,step["expect"],active)
                    entry.update(active=active,result=step["expect"],ms=round((time.monotonic()-t)*1000,3))
                    if index == 0 and n == 1:
                        trace.first_control(client, active)
                    if step["expect"]=="refused":
                        client.reread()
                        record("Refus attendu confirmé par relecture. Le passage 2 reste actif.")
                    if "until" not in step:
                        continue
                    passage+=1
                    show(f"{passage}/3   •   À toi",ACTIONS[trace.config["kind"]],"#8bf5bb")
                    entry["observed_seq"]=trace.move(client,active,step,passage)
                    record(f"Passage {passage} détecté, relevé {entry['observed_seq']}.")
        check(passage==3 and "conflict" in log,"Trois passages et conflit de cape non confirmés")
        log["complete"]=True
        show("3 coups détectés","Ne fais plus de coups. Reste en entraînement sans pause.")
    except Exception as exc:
        log["error"]=str(exc)
        raise
    finally:
        c.write_new(out/"client.json",log)


# Deux dégâts incompatibles, une vitesse indépendante et un troisième apport de hitlag.
A6_IDS = {name: "75a6" + name.lower() + "0"*27 for name in "ABC"}
A6_STEPS = ("deux mods", "ordre inverse", "priorité à A", "priorité retirée", "trois mods")
# Reproduire d’abord le démarrage interrompu, puis retirer la priorité au même ordre.
A6_ORDER = (3, 4, 1, 2, 5)
A6_BINS = ("Visionary75Test1", "Visionary75Test2", "Visionary75Test3")


def a6_label(index):
    return f"{A6_ORDER.index(index)+1}/9 • A6 (E{index})"


def check_boot(c, work):
    # Le journal Skyline donne la base réelle de main et les hooks installés par chaque NRO.
    path = c.plain(work / "console-ryujinx.log")
    base, inside, flags, landing = None, False, 0, 0
    with path.open(encoding="utf-8-sig", errors="replace") as stream:
        for line in stream:
            if "[skyline_main] text:" in line:
                base = int(line.split("[skyline_main] text:",1)[1].split()[0],16)
            if "[PluginManager] Running `main` for " in line:
                inside = line.strip().endswith("/lib_effect_viewer.nro")
            if inside and base and "[And64InlineHook]" in line:
                match = re.search(r"inline hook (0x[0-9a-fA-F]+)->.*successfully!",line)
                if match:
                    offset = int(match[1],16) - base
                    flags += offset == 0x208DC90
                    landing += offset == 0x2087860
    record(f"Démarrage Visionary | on_flag {flags} | init_settings {landing}")
    check(flags == landing == 1, "Installation unique des deux hooks non confirmée. Conserve la console de la séance.")


def a6_inputs():
    base, _ = a5_scenario(A6_IDS["A"], {})
    rate, hit = base["hitbox_rules_scoped"]
    def strike(**fields):
        return dict(hit, overrides=dict(source_attack=hit["overrides"]["source_attack"], **fields))
    edits = {"A": [strike(damage=3.)], "B": [rate, strike(damage=6., size=35.)], "C": [strike(hitlag=2.)]}
    rules = {name:dict(base, hitbox_rules_scoped=rows) for name, rows in edits.items()}
    site = [f"{KIRBY}:{NAIR}:attack:0", 0, "ATTACK", hit["frame_start"], hit["frame_end"],
            hit["overrides"]["source_attack"], "damage"]
    values = {A6_IDS["A"]:3., A6_IDS["B"]:6.}
    key = json.dumps([site,values], separators=(",", ":"), sort_keys=True)
    return rules, {key:A6_IDS["A"]}


def a6_manifest(name, rules):
    import hashlib
    revision = hashlib.sha256(json.dumps([rules, "", {}], sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    return dict(abi=1, engine="0.1.0", revision=revision, id=A6_IDS[name],
                name="Visionary75" + name, scripts="", script_groups=[], script_fighters={}, files={},
                requires=["runtime-v1"], targets={f"{KIRBY}:{NAIR}":"Kirby / attack_air_n"}, rules=rules)


def a6_packages(c, folder, info):
    rules, _ = a6_inputs()
    for ok in sorted(STORE.glob("A75_A6_*/paquets.json"), reverse=True):
        saved = c.read(c.plain(ok))
        if saved["info"] != info:
            continue
        root = ok.parent / "paquets"
        check(saved["files"] == contents(c, root), "Paquets de test modifiés")
        for letter in A6_IDS:
            manifest = root / letter / "runtime_rules.json"
            check(c.read(manifest) == a6_manifest(letter, rules[letter]), "Autre scénario de test")
            verify_package((root / letter / "plugin.nro").read_bytes(), manifest.read_bytes())
        record("Trois paquets existants vérifiés.")
        return root
    root = folder / "paquets"
    root.mkdir()
    for i, letter in enumerate(A6_IDS, 1):
        show(f"A6   •   Compilation {i}/3", "Laisse les applications fermées. La copie démarrera automatiquement.")
        package = root / letter
        package.mkdir()
        c.write_new(package / "runtime_rules.json", a6_manifest(letter, rules[letter]))
        (package / "info.toml").write_text(f'display_name = "Visionary75{letter}"\nauthors = "Visionary"\n'
                'version = "1.0.0"\ndescription = "Validation A6"\ncategory = "Misc"\n', "utf-8")
        compile_package(c, folder, package)
        check(c.read(package / "runtime_rules.json") == a6_manifest(letter, rules[letter]), "Règles de test modifiées")
        check(set(contents(c, package)) == {".","info.toml","plugin.nro","runtime_rules.json"}, "Paquet incomplet")
        record(f"Mod {letter} vérifié " + c.digest(package / "plugin.nro"))
    c.write_new(folder / "paquets.json", dict(info=info,files=contents(c, root)))
    return root


def a6_items(c, index):
    items = [("live.nro", c.LIVE)]
    for slot in A6_BINS[:3 if index == 5 else 2]:
        items.append((slot, c.MODS / slot))
    if index == 3:
        items.append(("priorite.json", c.PRIORITIES))
    return items


def a6_install(c, work, sd, info, stock, built, expected):
    index = expected["index"]
    items = a6_items(c, index)
    before = info["before"]
    check(not c.plain(sd / c.ARM).exists() and c.inventory(sd) == before and
          not any(os.path.lexists(c.plain(sd / rel)) for _,rel in items[1:]) and
          not os.path.lexists(c.plain(sd / c.PRIORITIES)), "Inventaire ou priorité non conforme")
    shutil.copyfile(built, work / "live.nro")
    check(c.digest(work / "live.nro") == info["candidate"], "NRO différent")
    for slot, letter in zip(A6_BINS, expected["slots"]):
        shutil.copytree(stock / letter, work / slot)
        check(contents(c, work / slot) == expected["packages"][letter], "Copie de paquet différente")
    if index == 3:
        c.write_new(work / "priorite.json", a6_inputs()[1])
    staged = {name:contents(c, work / name) for name,_ in items}
    c.write_new(work / "installation.json", dict(index=index, files=staged, live=info["candidate"], sd=str(sd)))
    originals = save_originals(c, work, sd, before, expected="Voir attendu.json et scenario.json")
    c.closed()
    for rel in targets(c):
        dst = c.plain(work / "ecartes" / rel.name)
        check(not os.path.lexists(dst) and contents(c, sd / rel) == originals[rel.name], "Déplacement refusé")
        (sd / rel).rename(dst)
    inventory = {k:v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in targets(c))}
    for name, rel in items:
        check(not os.path.lexists(c.plain(sd / rel)), "Nouvelle destination déjà utilisée")
        (work / name).rename(sd / rel)
        inventory.update({(rel / k).as_posix():v for k,v in staged[name].items() if v is not None})
    check(c.inventory(sd) == inventory, "Inventaire A6 différent")
    record("Sauvegardes et installation temporaire vérifiées sur la copie.")
    return inventory


def a6_restore(c, work, sd, info):
    c.closed()
    journal = c.read(c.plain(work / "intent.json"))
    setup = c.read(c.plain(work / "installation.json"))
    index = setup["index"]
    check(index in range(1,6) and work.name == f"E{index}" and journal["build"] == REV and
          journal["sd"] == setup["sd"] == str(sd) and journal["before"] == info["before"] and
          setup["live"] == info["candidate"] and setup["files"]["live.nro"] == {".":info["candidate"]},
          "Journal de reprise étranger à la copie")
    problems = []
    if c.plain(sd / c.ARM).exists():
        try:
            plan = c.load_plan(c.plain(work / "arm"))
            check(plan["config"]["build"] == REV and plan["sd"] == str(sd), "Séance étrangère")
            c.cleanup(sd,plan)
        except Exception as error:
            problems.append(str(error))
    for name, rel in reversed(a6_items(c,index)):
        try:
            src, dst = c.plain(sd / rel), c.plain(work / name)
            if not os.path.lexists(dst) and src.exists():
                check(contents(c,src) == setup["files"][name], "Contenu modifié, conservé sur la copie")
                src.rename(dst)
            check(contents(c,dst) == setup["files"][name], "Fichier de test manquant ou différent")
        except Exception as error:
            problems.append(f"{name} — {error}")
    restore_originals(c, work, sd, info["before"], problems)


def a6_expected(c, index, stock, results):
    from itertools import permutations
    slots = "AB" if index == 1 else "BAC" if index == 5 else "BA"
    orders = ["".join(order) for order in permutations(slots)]
    if index != 5:
        orders = [slots]
    return dict(build=REV, index=index, slots=slots, orders=orders, priority="A" if index==3 else None,
                rate=[1.,1.], damage={jump:values[0 if index==3 else 1] for jump,values in DAMAGE.items()},
                jump=results[0]["jump"] if results else None, longer_stop=index==5,
                packages={name:contents(c,stock/name) for name in slots})


def a6_boot(raw, expected):
    registered = re.findall(r"^NRO2 registered (\w+)$", raw, re.M)
    letters = {v:k for k,v in A6_IDS.items()}
    order = "".join(letters.get(mid,"?") for mid in registered)
    check(order in expected["orders"], "Ordre réel " + order + " hors des ordres attendus " + ", ".join(expected["orders"]))
    choices = re.findall(r"^NRO2 choice (.+)$",raw,re.M)
    selected = f'Some("{A6_IDS["A"]}")' if expected["priority"] else "None"
    check(len(choices)==1 and "ID 0 · c00 · 8.5 · damage " in choices[0]
          and choices[0].endswith(" selected="+selected) and
          all(A6_IDS[k] in choices[0] for k in "AB") and A6_IDS["C"] not in choices[0],
          "Choix de dégâts inattendu " + str(choices)[:370])
    check("Ignoring unreadable priorities" not in raw and "NRO2 refused" not in raw and
          "NRO2 generation refused" not in raw and "NRO2 late package refused" not in raw and
          raw.count("NRO2 published hits/cancels/recovery/spawns=(2, 0, 0, 0)")==1 and
          "Visionary shared planner v2 + attack-phases-v1" in raw, "Publication des paquets non confirmée")
    return order


def a6_prepare(c, work, sd, expected, inventory):
    # Le filtre et toutes les variantes d’ordre admissibles sont figés avant le démarrage.
    # Seul l’ordre effectivement publié choisit l’archive, avant le premier mouvement.
    plan = c.prepare(sd,work/"arm",REV,"live",work/"scenario.json",work/"modproject.json")
    check(plan["before"]==inventory, "Inventaire de la capture différent")
    seals = {}
    for order in expected["orders"]:
        alt = work / order
        alt.mkdir()
        shutil.copyfile(work/"modproject.json",alt/"modproject.json")
        c.write_new(alt/"plan.json",dict(plan,registered=[A6_IDS[k] for k in order]))
        seals[order] = c.digest(alt/"plan.json")
        c.write_new(alt/"start.json",dict(plan=seals[order]))
    c.write_new(work/"ordres.json",seals)

    def select(raw):
        order = a6_boot(raw,expected)
        active = work / order
        check(c.digest(c.plain(active/"plan.json"))==seals[order], "Plan de séance modifié")
        active.rename(work/"pilot")
        record("Ordre inscrit " + " → ".join(order) + " | priorité " + (expected["priority"] or "absente"))
        return c.load_plan(work/"pilot")
    return plan, select


def a6_play(c, p, out, trace, sd):
    expected = c.read(out.parent/"attendu.json")
    plan = trace.plan
    log = dict(run=plan["config"]["run"], sent=[], complete=False)
    start = time.monotonic()
    try:
        step, = next(p.steps(plan))
        with socket.create_connection(("127.0.0.1",port_of(sd)), timeout=5) as conn:
            client = p.Client(conn, plan["registered"])
            client.confirm(0,"installed",0)
            sent = time.monotonic()
            entry = dict(client=client.client,generation=1,message=p.fingerprint(step["message"]),
                         sent_ms=round(1000*(sent-start),3))
            log["sent"].append(entry)
            client.send(generation=1, **step["message"])
            active = client.confirm(1,"installed",0)
            entry.update(active=active,result="installed",ms=round(1000*(time.monotonic()-sent),3))
            trace.first_control(client,active)
            check(trace.logger.thread.is_alive(), "Journal Skyline déconnecté")
            a5_move(trace, client, 1, entry, step, a6=expected)
        log["complete"] = True
        show("Attaque détectée", "Ne fais plus de coups. Reste en entraînement sans pause.")
    finally:
        c.write_new(out/"client.json",log)


def a6_spec(c, first):
    empty = c.load_plan(first/"pilot")["script"]["sessions"][0][0]["message"]["rules"]
    check(all(not v for k,v in empty.items() if k != "wavedash_mechanics") and
          not empty["wavedash_mechanics"]["fighters"], "Référence Live non vide")
    step = dict(message=dict(rules=empty,partial_attacks_v1=True),expect="installed",hold=35)
    return dict(filter=dict(kind=KIRBY,motion=NAIR,bones=[],ticks=3600,stride=1),
                script=dict(repeat=1,sessions=[[step]]))


def a6_review(c, work, expected, spec, info, results):
    out = work/"pilot"
    plan, rows = c.verify(out, REV)
    check_recording(plan, rows)
    restored = c.read(c.plain(work/"restored.json"))
    check(restored["before"] == restored["after"] == info["before"] and
          restored["intent"] == c.digest(c.plain(work/"intent.json")) and
          plan["sd"] == info["sd"] and plan["before"][c.LIVE.as_posix()] == info["candidate"] and
          c.read(c.plain(work/"attendu.json")) == expected and c.read(c.plain(work/"scenario.json")) == spec and
          plan["script"] == spec["script"] and all(plan["config"][k]==v for k,v in spec["filter"].items()),
          "Scénario ou inventaire A6 différent")
    raw = (out/"diag.txt").read_text("utf-8-sig")
    order = a6_boot(raw, expected)
    check(c.read(c.plain(work/"ordres.json"))[order] == c.digest(out/"plan.json") and
          plan["registered"] == [A6_IDS[letter] for letter in order], "Ordre de capture différent")
    for slot, letter in zip(A6_BINS,expected["slots"]):
        check(contents(c,work/slot) == expected["packages"][letter] and
              all(plan["before"][(c.MODS/slot/k).as_posix()]==v for k,v in expected["packages"][letter].items()
                  if v is not None), "Paquet A6 différent")
    priority = c.PRIORITIES.as_posix()
    if expected["priority"]:
        check(c.read(c.plain(work/"priorite.json")) == a6_inputs()[1] and
              plan["before"][priority] == c.digest(work/"priorite.json"), "Priorité non vérifiée")
    else:
        check(priority not in plan["before"], "Priorité résiduelle")
    entry, = c.read(out/"client.json")["sent"]
    report = dict(order=order,run=plan["config"]["run"],index=expected["index"])
    a5_observe(rows, entry, 1, report, a6=expected)
    a5_check_sites(1, a5_sites(raw,rows,[entry])[0])
    check(not expected["jump"] or report["jump"] == expected["jump"], "Hauteurs de saut différentes")
    check(report["rates"] == [[1.],[1.]] and report["masks"] == [[1],[1]], "Vitesse ou activation différente")
    controls = [r for r in results if r["index"] in (1,2,4)]
    if controls:
        for key in ("stopped","impact_ticks"):
            if expected["longer_stop"]:
                check(report[key] > max(r[key] for r in controls)+1, "Arrêt prolongé du troisième mod absent")
            else:
                check(all(abs(report[key]-r[key])<=1 for r in controls), "Arrêt différent à dégâts identiques")
    check_boot(c, work)
    record(f"{a6_label(expected['index'])} | ordre {order} | saut {report['jump']} | dégâts {report['deltas']} "
           f"| progression {report['rates']} | arrêt Mario {report['stopped']}.")
    return report


def a6_one(c, p, folder, info, stock, built, spec, results):
    index = A6_ORDER[len(results)]
    expected = a6_expected(c, index, stock, results)
    for ok in sorted(STORE.glob(f"A75_A6_*/E{index}/conforme.json"),reverse=True):
        work = c.plain(ok).parent
        stamp = c.read(ok)
        if stamp["info"] != info:
            continue
        check(stamp["previous"]==[x["run"] for x in results] and
              stamp["files"] == proof_files(c,work), "Dossier de reprise A6 modifié")
        report = a6_review(c,work,expected,spec,info,results)
        check(report == c.read(work/"mesures.json")["report"], "Résultat A6 modifié")
        record(a6_label(index)+" déjà vérifiée.")
        return work,report
    c.closed()
    load_code()
    sd = c.plain(Path(info["sd"]))
    source, base, copy = isolated(c,sd)
    exe,_ = check_pair(c,STORE/"A75_Premier",source,base,copy,sd,info["before"])
    work = c.plain(folder/f"E{index}")
    work.mkdir()
    show(a6_label(index)+"   •   " + A6_STEPS[index-1], "Laisse les applications fermées. La copie démarre automatiquement.")
    project = c.plain(REPO/"tests/validation_projects/vanilla/modproject.json")
    check(c.read(project)["fighters"] == {}, "Projet de référence non vide")
    shutil.copyfile(project,work/"modproject.json")
    diag = c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/"diag-precedent.txt")
    check(c.digest(diag)==c.digest(work/"diag-precedent.txt"),"Diagnostic mal sauvegardé")
    c.write_new(work/"scenario.json",spec)
    c.write_new(work/"attendu.json",expected)
    try:
        inventory = a6_install(c,work,sd,info,stock,built,expected)
        plan, select = a6_prepare(c,work,sd,expected,inventory)
        status = capture_live(c,p,work,sd,exe,plan,a6_play,
                  f"{a6_label(index)}. Kirby J1, Mario CPU immobile à 0 %, premiers costumes. "
                  "Terrain d’entraînement, usure désactivée. Attends le vert.", select=select)
    finally:
        if (work/"intent.json").exists():
            a6_restore(c,work,sd,info)
        check(c.inventory(source)==info["before"], "Inventaire d’origine modifié")
        record("Inventaire de la source inchangé.")
    report = a6_review(c,work,expected,spec,info,results)
    c.write_new(work/"mesures.json",dict(report=report,exit_code=status))
    check(status & 0xFFFFFFFF in (0,0xC0000374),"Nouvelle erreur de fermeture de Ryujinx")
    c.write_new(work/"conforme.json",dict(info=info,files=proof_files(c,work),previous=[x["run"] for x in results]))
    return work,report


def run_a6(folder, c, p, pi):
    global STAGE
    c.closed()
    first = c.plain(STORE/"A75_Premier")
    old = c.read(c.plain(first/"backup.json"))
    sd = c.plain(Path(old["sd"]))
    source, base, copy = isolated(c,sd)
    check(old["build"]==PREVIOUS and folder.parent==STORE and copy not in folder.parents and
          base not in folder.parents and c.PRIORITIES.as_posix() not in old["before"] and
          not unfinished(c,"A4") and not unfinished(c,"A5"), "Copie, priorité ou reprise précédente à vérifier")
    pending = [c.plain(x.parent) for x in STORE.glob("A75_A6_*/E[1-5]/intent.json")
               if not c.plain(x.parent/"restored.json").exists()]
    if pending:
        check(len(pending)==1,"Plusieurs restaurations en attente")
        saved = c.read(c.plain(pending[0].parent/"candidat.json"))
        check(saved == dict(old,build=REV,candidate=saved["candidate"],checker=c.digest(Path(__file__))),
              "Sauvegarde étrangère à ce lanceur")
        a6_restore(c,pending[0],sd,saved)
        check(c.inventory(source)==old["before"], "Inventaire d’origine différent")
        show("Copie rétablie", "La restauration est vérifiée. Relance la même commande pour reprendre.")
        return
    if recover_group(c, pi, old):
        return
    check_pair(c,first,source,base,copy,sd,old["before"])
    check(min(shutil.disk_usage(path).free for path in (REPO,sd,folder))>=2*2**30, "Espace libre insuffisant")
    built = c.plain(REPO/"plugins/slight_replica/target/aarch64-skyline-switch/release"/c.LIVE.name)
    checker = c.digest(Path(__file__))
    previous = [c.read(c.plain(f)) for f in STORE.glob("A75_A6_*/candidat.json")]
    verified = [x for x in previous if x.get("build") == REV and x.get("checker") == checker]
    if verified:
        known = dict(old,build=REV,candidate=c.digest(built),checker=checker)
        check(all(x == known for x in verified), "Autre version du NRO de test")
    else:
        built = compile_live(c, folder, sd)
    check(("nro3-"+REV).encode() in built.read_bytes(), "Révision du NRO différente")
    info = dict(old,build=REV,candidate=c.digest(built),checker=checker)
    check(info["candidate"] not in (old["candidate"], old["before"][c.LIVE.as_posix()]), "Ancien NRO")
    record("Live vérifié " + info["candidate"])
    c.write_new(folder/"candidat.json",info)
    spec = a6_spec(c,first)
    stock = a6_packages(c,folder,info)
    results, paths, warnings = [], [], []
    while len(results)<5:
        work, report = a6_one(c,p,folder,info,stock,built,spec,results)
        check(report["run"] not in [r["run"] for r in results], "Séance réutilisée")
        results.append(report)
        paths.append(str(work))
        if c.read(work/"mesures.json")["exit_code"]:
            warnings.append("E"+str(report["index"]))
    check(c.inventory(source)==c.inventory(sd)==info["before"], "Inventaire final différent")
    c.write_new(folder/"bilan.json",dict(info=info,sessions=paths,results=results,unexpected_exit=warnings))
    show("A6 conforme • 5/9", "Copie restaurée. Laisse les applications fermées pour les quatre séances suivantes.")
    group = c.plain(STORE/("A75_GroupeA_"+datetime.now().strftime("%Y%m%d_%H%M%S_%f")))
    group.mkdir()
    record("Résultats des quatre séances " + str(group))
    try:
        STAGE = "GroupeA"
        done, other = group_a(group, c, pi, p, live=built)
    finally:
        STAGE = "A6"
    warnings.extend(other)
    check(c.inventory(source)==c.inventory(sd)==info["before"], "Écart après le dernier contrôle")
    c.write_new(folder/"reprise.json",dict(info=info, a6=paths, groupe=done, unexpected_exit=warnings))
    detail = "Copie restaurée, inventaire de la source inchangé. Envoie le bilan."
    if warnings:
        detail += " Sortie anormale après capture sur " + ", ".join(warnings) + "."
    show("9/9 • A6, A5, A1, A2 et A3 conformes",detail,"#ffc891" if warnings else "#8bf5bb")


def worker():
    global logfile, REV
    try:
        if STAGE == "B":
            REV = CANDIDATE
        elif STAGE in ("GroupeA","A6"):
            REV = CANDIDATE
            if len(sys.argv) == 2:
                advance_repo()
        if STAGE in ("Bilan", "BilanA5"):
            os.environ["GIT_OPTIONAL_LOCKS"] = "0"
            sys.dont_write_bytecode = True
            c, _, p = load_code()
            if STAGE == "BilanA5":
                interrupted_a5(c, p, sys.argv[2])
            else:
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
            if STAGE == "B":
                import importlib.util
                path = Path(__file__).with_name("bsd_b.py")
                spec = importlib.util.spec_from_file_location("bsd_b", path)
                module = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(module)
                module.run(sys.modules[__name__], work, c, p)
                return
            if STAGE == "A6":
                run_a6(work, c, p, pi)
                return
            if STAGE == "GroupeA":
                group_a(work, c, pi, p, only_marth=sys.argv[2:] == ["A3"])
                return
            check(STAGE == "A5" or not unfinished(c, "A5"), "Restaurer la copie avec la commande A5")
            if STAGE == "A5":
                run_a5(work, c, p, sys.argv[2] if len(sys.argv) == 3 else None)
            elif STAGE == "A4":
                run_a4(work, c)
            else:
                run(work, c, pi, p)
    except Exception as exc:
        record(traceback.format_exc())
        show("Bilan incomplet" if STAGE in ("Bilan", "BilanA5") else "Essai non validé",str(exc) or type(exc).__name__,"#ffb396")
    finally:
        messages.put(None)


def main():
    global STAGE
    check(os.name=="nt" and sys.version_info>=(3,10),"Windows et Python 3.10+ requis")
    check(sys.argv[1:] in (["B"], ["A3"], ["A4"], ["A5"], ["A6"], ["GroupeA"], ["GroupeA", "A3"], ["Bilan"]) or
          (len(sys.argv) == 3 and sys.argv[1] in ("BilanA5", "A5")), "Indique B, A6, GroupeA, A3, A4, A5, Bilan ou BilanA5 et la séance")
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
    last=("Lecture des journaux" if STAGE in ("Bilan", "BilanA5") else "Préparation","Laisse cette fenêtre ouverte.","#a6cbff")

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
            render("Sorties de Ryujinx" if STAGE == "Bilan" else "Bilan "+STAGE.removeprefix("Bilan"),"\n\n".join(history),"#a6cbff")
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
            if callable(line):
                line(win)
                continue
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
