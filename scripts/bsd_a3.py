"""Mesure A3 de la campagne BSD. Toutes les données d'essai restent locales."""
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
                process.wait()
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
    show("A3 vérifié", "Vitesses conservées sur les trois attaques. Copie restaurée.", "#8bf5bb")


def worker():
    global logfile
    try:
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
            run(work, c, pi, p)
    except Exception as exc:
        record(traceback.format_exc())
        show("Essai non validé",str(exc) or type(exc).__name__,"#ffb396")
    finally:
        messages.put(None)


def main():
    check(os.name=="nt" and sys.version_info>=(3,10),"Windows et Python 3.10+ requis")
    check(not sys.argv[1:], "Option inconnue")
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
    last=("Préparation","Laisse cette fenêtre ouverte.","#a6cbff")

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
            render("Bilan "+STAGE,"\n\n".join(history),"#a6cbff")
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
