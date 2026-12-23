"""Mesures Live #70 en entraînement. Contrôle des phases et de la marche."""
from contextlib import contextmanager
import hashlib
import json
import math
from pathlib import Path
import re
import socket
import subprocess
import sys
import time
from datetime import datetime

SHA = "3224bbdd827f36764f1bf865cd7b7dce845e1d66"
RULE_HASH = "8b37d8ee4ef3504cb669720eb46a702e911937416bbd795a6436b2cd5ca1c4c0"
OPEN, CLOSE = b"<TCP_MESSAGE>", b"</TCP_MESSAGE>"
now = time.monotonic


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def load_rules():
    data = json.dumps(RULES, sort_keys=True, separators=(",", ":")).encode()
    check(hashlib.sha256(data).hexdigest() == RULE_HASH, "Scenarios modifies.")
    return RULES


def closed(name):
    listing = subprocess.check_output(["tasklist.exe", "/FI", "IMAGENAME eq " + name, "/FO", "CSV", "/NH"])
    check(name.encode().lower() not in listing.lower(), "Ferme " + name + " avant de continuer.")


def reference_mods(sd):
    # La référence regroupe les empreintes des manifestes et les préfixes des NRO.
    signatures = []
    installed = []
    for name in ("dr_mario", "marth"):
        folder = sd / "ultimate/mods" / name
        raw = (folder / "runtime_rules.json").read_bytes()
        signatures.append((hashlib.sha256(raw).hexdigest(), digest(folder / "plugin.nro")[:16]))
        installed.append(json.loads(raw)["id"])
    data = json.dumps(signatures, separators=(",", ":")).encode()
    check(hashlib.sha256(data).hexdigest() == "0884cc924f5a09515aaec1a7afc5671c0e3b50638dfac21d8f9593389228586e",
          "Les mods ne correspondent pas a la reference.")
    check(not (sd / "slight/visionary-priorities-v1.json").exists(), "Priorites differentes de la reference.")
    return sorted(installed)


def sd_path(repo):
    # Lire la cible déclarée, sans exécuter le script de déploiement.
    script = (repo / "dev.ps1").read_text("utf-8-sig")
    paths = re.findall(r"(?m)^[ \t]*\$portable[ \t]*=[ \t]*'([^'\r\n]+)'[ \t]*$", script)
    check(len(paths) == 1, "Cible portable introuvable ou ambigue dans dev.ps1.")
    root = Path(paths[0])
    check(root.is_absolute() and root.name.lower() == "portable"
          and root.parent.name.lower() == "ryujinx-1.1.1403-bsd-test-win-x64",
          "La cible de dev.ps1 ne correspond pas a Ryujinx BSD.")
    return root / "sdcard"


def log_position(sd):
    try:
        return (sd / "slight/diag.txt").stat().st_size
    except OSError:
        return None


def local_check(repo, sd):
    closed("visionary.exe")
    check((sd / "slight/debug/off.txt").read_text("utf-8-sig").strip() == "acmd", "Profil acmd non confirme.")
    installed = reference_mods(sd)
    plugin = sd / "atmosphere/contents/01006A800016E000/romfs/skyline/plugins/lib_effect_viewer.nro"
    built = repo / "plugins/slight_replica/target/aarch64-skyline-switch/release/lib_effect_viewer.nro"
    live = digest(plugin)
    check(digest(built) == live and ("nro3-" + SHA).encode() in plugin.read_bytes(),
          "Le NRO de mesure attendu est absent.")
    for path in ["slight/user/error_logs/effect_viewer_boot.txt", "slight/diag.txt"]:
        with (sd / path).open("rb") as src:
            header = src.read(1024).decode("utf-8-sig", "replace")
        check(("build=nro3-" + SHA) in header, "Demarrage du nouveau NRO non confirme dans " + path)
        if "boot" in path:
            check("disabled=acmd" in header.splitlines(), "Profil de demarrage inattendu.")
    return live, installed


def listen_port(sd):
    gateway = sd / "slight/user/gateway.txt"
    if gateway.is_file():
        for line in gateway.read_text("utf-8-sig").splitlines():
            match = re.fullmatch(r"(?:[0-9]{1,3}\.){3}[0-9]{1,3}(?::([0-9]{1,5}))?", line.strip())
            if match:
                value = int(match[1] or "7878")
                return value if 0 < value <= 65535 else 7878
    return 7878


class Live:
    def __init__(self, sock, rules, report, installed):
        self.installed = installed
        self.sock, self.rules, self.report = sock, rules, report
        self.sock.settimeout(0.5)
        self.client = self.sent = self.active = self.prepared = 0
        self.revision = -1
        self.buffer = b""
        self.last = now()
        self.seq = self.phase = None
        self.started = now()
        self.stage = "identifiant de connexion"
        self.connection = {"publications": [], "confirmations": [], "trames": {}}
        report["sessions"].append(self.connection)

    def send(self, **args):
        data = json.dumps({"nro2_live": dict(client=self.client, **args)}, separators=(",", ":"), allow_nan=False)
        self.sock.sendall(OPEN + data.encode() + CLOSE)
        self.last = now()

    def read(self, deadline):
        while now() < deadline:
            if self.client and now() - self.last >= 1:
                self.send(status_v1=True)
            end = self.buffer.find(CLOSE)
            if end < 0:
                try:
                    chunk = self.sock.recv(65536)
                except socket.timeout:
                    continue
                if not chunk:
                    raise ConnectionError("Connexion fermee par le jeu.")
                self.buffer += chunk
                check(len(self.buffer) < 64 * 1024 * 1024, "Message TCP trop long.")
                continue
            data, self.buffer = self.buffer[:end], self.buffer[end + len(CLOSE):]
            pos = data.find(OPEN)
            check(pos >= 0, "Debut de message absent.")
            msg = json.loads(data[pos + len(OPEN):])
            h = msg.get("header")
            if h not in ("GiveClientId", "Nro2Live", "TrainingFrame", "MovementNative"):
                continue
            b = msg["body"]
            if isinstance(b, str):
                b = json.loads(b)
            if h == "MovementNative":
                record_trace(self, b.get("MovementNative",{}))
                continue
            if h == "GiveClientId":
                caps = b["GiveClientId"]
                check(not self.client and caps["client_id"] > 0, "Session invalide.")
                check(all(caps.get(k) is True for k in ("training_frames_v1", "nro2_live_v1", "nro3_status_v1", "nro3_partial_attacks_v1")), "Plugin sans mesure compatible.")
                self.client = self.connection["client"] = caps["client_id"]
                self.stage = "etat initial du plugin"
                self.send(status_v1=True)
                continue
            if not self.client or b["client"] != self.client:
                continue
            if h == "TrainingFrame":
                if self.report["seance"] == "marche":
                    record_walk_window(self.connection, b)
                self.seq = b["seq"]
                frames = self.connection["trames"].setdefault(str(b["generation"]), {"n": 0, "debut": self.seq})
                frames.update(n=frames["n"] + 1, fin=self.seq, statut=b.get("status"), mouvement=b["motion"])
                return b
            s = b["state"]
            if s["revision"] < self.revision:
                continue
            if s["revision"] != self.revision:
                self.connection["confirmations"].append({k:b[k] for k in ("state", "generation", "installed", "error", "attack_conflicts", "base_installed")})
            self.revision = s["revision"]
            self.connection["dernier_etat_s"] = round(now() - self.started, 2)
            check(b["base_installed"] and sorted(b["installed"]) == self.installed, "Paire de mods active differente de la reference.")
            check(s["requested"] <= self.sent and s["active"] <= s["requested"], "Generation inconnue.")
            if s["requested"] == self.sent:
                check(not s["rejection"] and not b["error"], s["rejection"] or b["error"])
            if s["restoring"]:
                continue
            self.active, self.prepared = s["active"], s["prepared"]
            if self.active == self.sent:
                check(not b["attack_conflicts"], "Conflit de frappe inattendu.")
            return None
        if not self.phase or self.phase["generation"] != 0:
            self.connection.setdefault("delais", []).append(dict(
                etape=self.stage, secondes=round(now()-self.started, 2), actif=self.active,
                prepare=self.prepared, demande=self.sent, sequence=self.seq))
        raise TimeoutError("Delai depasse - " + self.stage)

    def handshake(self):
        deadline = now() + (30 if self.report["seance"] == "marche" else 18)
        while self.read(deadline) is not None:
            pass
        check(self.active == 0 and not self.prepared, "Une autre session Live est active.")

    def publish(self, case, watch=None, trigger=None):
        self.sent += 1
        msg = dict(generation=self.sent, rules=self.rules[str(case)], partial_attacks_v1=True)
        if watch:
            msg["measure_v1"] = dict(watch)
        if trigger is not None:
            check(self.active == self.sent - 1 and self.active, "Source non confirmee.")
            msg["measure_v1"]["after"] = dict(generation=self.active, frame=trigger)
        self.stage = "confirmation du projet " + str(case)
        self.connection["publications"].append(dict(generation=self.sent, projet=case, apres=trigger,
                                                   envoi_s=round(now()-self.started, 2)))
        self.send(**msg)
        if trigger is None:
            self.confirm()
        return self.sent

    def confirm(self):
        deadline = now() + 25
        while self.active != self.sent:
            self.read(deadline)


def next_row(live, deadline, watch):
    while True:
        row = live.read(deadline)
        if row is not None:
            check(row["kind"] == watch["kind"], "Mauvais combattant en joueur 1.")
            check(math.isfinite(row["frame"]), "Frame illisible.")
            return row


def add_row(rows, row):
    if rows:
        last = rows[-1]
        check(all(last[k] == row[k] for k in ("object", "incarnation", "costume", "client")),
              "Le combattant a change pendant la mesure.")
        check(row["seq"] == last["seq"] + 1, "Sequence discontinue, conserver le bilan.")
    rows.append(row)



def finish(live):
    if live.sent:
        live.connection["fin"] = "retour 00 non confirme"
        live.publish(0)
        live.connection["fin"] = "00 confirme, mesure desactivee"


def mario(live, report):
    watch = report["cible"] = dict(kind=0, motion=49267883474)
    base = live.publish(0, watch)
    live.stage = "premiere trame de Mario en entrainement"
    next_row(live, now() + 40, watch)
    steps = [(11, 10), (10, None)]
    if report["seance"] == "mario":
        steps.insert(0, (10, 11))
    if report["seance"] == "mario-vide":
        steps = [(0, 11), (11, None)]
        source = base
    else:
        source = live.publish(steps[0][0], watch)
    # Le joueur peut déjà être en train de frapper lors de la connexion.
    # Attendre la fin de la fenêtre de bascule avant d’armer le coup suivant.
    live.stage = "debut du projet source hors smash"
    deadline = now() + 40
    while True:
        row = next_row(live, deadline, watch)
        if row["generation"] == source and not row["air"] and (
            row["motion"] != watch["motion"] or row["status"] != 47 or row["frame"] >= 35
        ):
            break
    # F34 dans l'éditeur correspond à la mesure 33 du moteur. La nouvelle
    # génération doit être visible après le retrait, sur la même attaque.
    for a, b in steps:
        target = live.publish(b, watch, 34) if b else source
        if b:
            live.send(status_v1=True)
        rows = []
        case = dict(projets=[a, b], source=source, cible=target, mesures=rows)
        report["cas"].append(case)
        # Une sortie peut arriver avant que le jeu ait préparé le changement.
        # Lire aussi les trames en attente, sans renvoyer la règle.
        ready = not b
        live.stage = "preparation du changement" if b else "smash suivant"
        deadline = now() + (70 if ready else 30)
        while True:
            r = live.read(deadline)
            if not ready and target in (live.prepared, live.active):
                case["confirmation_apres_seq"] = live.seq
                ready = True
                deadline = now() + 70
                live.stage = "smash avec changement de projet"
            if r is None:
                continue
            check(r["kind"] == watch["kind"], "Mauvais combattant en joueur 1.")
            check(math.isfinite(r["frame"]), "Frame illisible.")
            if r["generation"] not in (source, target):
                continue
            same = r["motion"] == watch["motion"] and r["status"] == 47
            if not rows:
                check(r["generation"] == source, "Bascule trop tot pour mesurer la premiere phase.")
                if not same or not (4.5 <= r["frame"] < 14):
                    continue
            elif not same or r["frame"] + 0.5 < rows[-1]["frame"]:
                if b and all(t["generation"] == source for t in rows) and r["generation"] == source:
                    check(r["seq"] == rows[-1]["seq"] + 1, "Sortie de mouvement discontinue.")
                    prior = case.setdefault("avant_bascule", [])
                    confirmed = case.get("confirmation_apres_seq")
                    if confirmed is not None and any(t["seq"] > confirmed and round(t["frame"]) == 33
                                                     and not t["stopped"] for t in rows):
                        report["alerte"] = "Changement prepare mais absent a la frame attendue."
                    prior.append(dict(mesures=rows[:], sortie=r))
                    check(len(prior) <= 30, "Changement de projet toujours en attente.")
                    rows.clear()
                    continue
                case["sortie"] = r
                break
            add_row(rows, r)
            check(len(rows) < 480, "Animation trop longue.")
        check(rows[-1]["frame"] >= 36, "Attaque interrompue trop tot.")
        if b:
            after = next((i for i, t in enumerate(rows) if t["generation"] == target), None)
            check(after and round(rows[after-1]["frame"]) == 33 and round(rows[after]["frame"]) == 34
                  and all(t["generation"] == target for t in rows[after:]), "Bascule hors fenetre.")
            case["premiere_frame_cible"] = rows[after]["frame"]
            live.confirm()
        check(case["sortie"]["seq"] == rows[-1]["seq"] + 1, "Sortie de mouvement discontinue.")
        case["actives_apres_retrait"] = [t["seq"] for t in rows if t["frame"] >= 30 and t["attacks"]]
        case["masques_inattendus"] = [t["seq"] for t in rows if t["attacks"] !=
                                      (3 if 14 <= t["frame"] < 21 else 1 if 21 <= t["frame"] < 30 else 0)]
        if a == 0:
            # La première phase est celle du jeu. Seule la fin est commune aux deux variantes.
            case["masques_inattendus"] = case["actives_apres_retrait"]
            check(any(t["attacks"] for t in rows if t["frame"] < 30), "Smash de reference absent.")
        case["phases_observees"] = all(any(start <= t["frame"] < end for t in rows)
                                       for start, end in [(14, 21), (21, 30), (30, 34), (34, 37)])
        if not case["phases_observees"] or case["masques_inattendus"]:
            report["alerte"] = "Chronologie des hitbox a verifier."
        source = target


# 13.0.5, FIGHTER_KIND_GANON et FIGHTER_STATUS_KIND_WALK.
GANON = 0x18
WALK = 1
WATCH = dict(kind=GANON, motion=19292652517)
MIN_FRAMES, MAX_FRAMES = 255, 540
OBSERVE_SECONDS = 6.0


WALK_FIELDS = {0xee2ec2860:"walk_speed_max",0xef53a098c:"walk_accel_mul",0xea1225bca:"walk_accel_add"}


def record_walk_window(connection, frame):
    # La confirmation peut arriver plusieurs secondes après l'envoi.
    # Garder aussi la fin de la génération source pendant cette attente.
    windows = connection.setdefault("transitions", {})
    phase = windows.setdefault(str(frame["generation"]), dict(debut=[], fin=[]))
    sample = {k: frame[k] for k in ("seq", "object", "incarnation", "costume", "kind", "status",
                                    "motion", "air", "stopped", "walk")}
    if len(phase["debut"]) < 24:
        phase["debut"].append(sample)
    phase["fin"].append(sample)
    del phase["fin"][:-90]


def record_trace(live, trace):
    block = live.phase
    if block is None or trace.get("client")!=live.client or trace.get("kind")!=GANON:
        return
    # Les lectures d'entrée peuvent appartenir à la fin du mouvement précédent.
    reads = [r for r in trace.get("reads",[]) if r.get("parent") in WALK_FIELDS or r.get("child") in WALK_FIELDS]
    if reads:
        if len(block["lectures"])<160:
            block["lectures"].append(dict(sequence=trace.get("sequence"),statut=trace.get("status"),
                                          mouvement=trace.get("motion"),costume=trace.get("costume"),
                                          recu_apres=block["fin_seq"],lectures=reads[:64]))
        else:
            block["limite_lectures"]=True
    if trace.get("status")!=WALK:
        return
    if len(block["marches"])>=100:
        block["limite"] = True
        return
    event = {k:trace.get(k) for k in ("client","sequence","costume","motion","status","complete","truncated","rules_active")}
    event["recu_apres"] = block["fin_seq"]
    event["mesures"] = [[s.get(k) for k in ("frame","x","pos_x","lr","situation")] for s in trace.get("samples",[])[:96]]
    block["marches"].append(event)


def observe(live,name,generation):
    group = dict(phase=name, client=live.client, generation=generation, fin_seq=None,
                 lectures=[], marches=[], etats=[], trous=[], ticks=0, marche=0, trajectoire=[], stick_max=0)
    streak = 0
    live.report["cas"].append(group)
    live.stage = "mesure de marche " + name
    live.phase = group
    try:
        # Sans publication après reconnexion, seules les traces natives sont
        # disponibles. Ne surtout pas envoyer 00 avant cette observation.
        started = now()
        end = started + (3 * OBSERVE_SECONDS if generation == 0 else 35)
        while now() < end:
            deadline = end
            if generation == 0:
                # Le premier lot de traces peut arriver après le délai normal.
                if now() >= started + OBSERVE_SECONDS:
                    if any(len(ev["mesures"]) >= 12 for ev in group["marches"]):
                        break
                    deadline = min(end, now() + 1)
                else:
                    deadline = started + OBSERVE_SECONDS
            try:
                r = live.read(deadline)
            except TimeoutError:
                if generation != 0:
                    raise
                r = None
            if generation == 0:
                check(r is None and live.active == 0 and not live.prepared, "Couche Live inattendue apres reconnexion.")
                continue
            if r is None or r["generation"]!=generation:
                continue
            check(r["kind"]==GANON,"Choisis Ganondorf en joueur 1.")
            if group["fin_seq"] is not None and r["seq"]!=group["fin_seq"]+1:
                group["trous"].append([group["fin_seq"],r["seq"]])
                streak = 0
            group["fin_seq"] = r["seq"]
            group["ticks"] += 1
            if r["status"]==WALK and not r["air"] and not r["stopped"]:
                group["marche"] += 1
                w = r.get("walk")
                check(w and all(math.isfinite(w[k]) for k in ("stick", "speed", "pos")),
                      "Mesure de marche absente ou invalide.")
                ratios = w.get("ratios")
                check(isinstance(ratios, list) and len(ratios) == 3 and all(math.isfinite(x) for x in ratios),
                      "Rapports de marche absents ou invalides.")
                group["trajectoire"].append([r["seq"], w["stick"], w["speed"], w["pos"], *ratios])
                streak = streak + 1 if abs(w["stick"]) >= 0.9 else 0
                group["stick_max"] = max(group["stick_max"], streak)
            else:
                streak = 0
            key = [r[k] for k in ("object","incarnation","costume","status","motion","air","stopped")]
            if not group["etats"] or key!=group["etats"][-1][2:]:
                group["etats"].append([r["seq"],r["seq"]]+key)
            else:
                group["etats"][-1][1]=r["seq"]
            captured = group["stick_max"] >= 12
            if group["ticks"] >= MAX_FRAMES or (group["ticks"] >= MIN_FRAMES and captured
                                               and group["marche"] >= 90 and r["status"] != WALK):
                break
        if generation:
            check(group["ticks"]>=MIN_FRAMES,"Duree de mesure insuffisante.")
    finally:
        live.phase = None



def connect(port):
    return socket.create_connection(("127.0.0.1", port), timeout=5)


@contextmanager
def session(port, rules, report, installed):
    for attempt in range(2):
        with connect(port) as sock:
            live = Live(sock, rules, report, installed)
            try:
                live.handshake()
            except TimeoutError:
                # Ne réessayer qu'avant tout projet et sans confirmation reçue.
                if attempt or live.sent or live.connection["confirmations"]:
                    raise
                continue
            yield live
            return


def measure(report, rules, port, installed):
    if report["seance"] == "marche":
        print("Ganondorf - Marche de gauche a droite. Incline le stick progressivement jusqu'au bout.", flush=True)
        print("Continue pendant la reconnexion automatique jusqu'a FIN.", flush=True)
    else:
        print("Retourne dans Smash et repete les smashs lateraux de Mario jusqu'a la fenetre de fin.", flush=True)
    with session(port, rules, report, installed) as live:
        if report["seance"] in ("mario", "mario-retour", "mario-vide"):
            try:
                mario(live, report)
            finally:
                finish(live)
            return
        report["cible"] = WATCH
        report["colonnes_trajectoire"] = ["seq", "stick_x", "vitesse_x", "position_x", "ratio_rapide", "ratio_moyen", "ratio_lent"]
        report["colonnes"] = ["frame", "x", "pos_x", "lr", "situation"]
        try:
            for tag in (0, "lent", "rapide"):
                observe(live, str(tag), live.publish(tag, WATCH))
        except (KeyboardInterrupt, Exception):
            finish(live)
            raise
        live.connection["fin"] = "deconnexion volontaire sans envoi de 00"
    time.sleep(1.0)
    with session(port, rules, report, installed) as new:
        check(new.client != live.client, "Identifiant de connexion inchange.")
        observe(new, "apres deconnexion sans publication", 0)
        try:
            observe(new, "rapide apres reprise", new.publish("rapide", WATCH))
            observe(new, "retour 00", new.publish(0, WATCH))
        finally:
            finish(new)
    for group in report["cas"]:
        enough = group["stick_max"] >= 12 if group["generation"] else any(
            len(ev["mesures"]) >= 12 for ev in group["marches"])
        if group["trous"] or not enough:
            report["incomplet"] = "Certaines marches sont trop courtes ou discontinues."


def diagnostics(report, start, sd):
    if start is None or not report["sessions"]:
        return
    session = report["sessions"][-1]
    prefix = "NRO2 Live applied %s/" % session.get("client")
    last = prefix+str(session["publications"][-1]["generation"]) if session["publications"] else None
    pattern = (r"NRO2 Live (?:applied [0-9]+/[0-9]+|restored base)"
               r"|TRAITS (?:ganon walk_speed_max |table |fighter not found in table: )[^\r\n]{1,200}"
               r"|SRV (?:accepted|handshake failed) fd=[0-9]+|NRO2 Live timeout or oversized frame"
               r"|NRO3 ignored frame[^\r\n]{0,100}|NRO2 restore failed[^\r\n]{0,150}|client disconnected"
               r"|(?:injected|ended) collision cat [0-9]+ \(motion 0x[a-f0-9]+ frame [0-9.]+\)")
    deadline = now()+5
    while True:
        with (sd/"slight/diag.txt").open("rb") as src:
            src.seek(start)
            buf = src.read(4194304)
        lines = re.findall(pattern,buf.decode("utf-8","replace"))
        report["journal_session"] = lines[:300]
        report["journal_tronque"] = len(lines)>300 or len(buf)>=4194304
        restored = "NRO2 Live restored base"
        report["journal_final_confirme"] = last in lines and restored in lines[lines.index(last):]
        previous = next((s for s in report["sessions"] if s.get("fin") == "deconnexion volontaire sans envoi de 00"), None)
        if previous is not None and previous is not session:
            before = "NRO2 Live applied %s/%s" % (previous["client"], previous["publications"][-1]["generation"])
            after = prefix + "1"
            report["restauration_intermediaire"] = before in lines and after in lines and restored in lines[lines.index(before):lines.index(after)]
        if not last or report["journal_final_confirme"] or now()>=deadline:
            break
        time.sleep(0.15)


def check_late(report):
    if report["seance"] != "mario-vide" or not report.get("serie_terminee"):
        return
    log = report.get("journal_session", [])
    session = report["sessions"][-1]
    first = "NRO2 Live applied %s/%s" % (session["client"], report["cas"][0]["cible"])
    if first not in log or report.get("journal_tronque") or not report.get("journal_final_confirme"):
        report["incomplet"] = "Journal de la bascule incomplet."
        return
    injections = []
    for line in log[log.index(first)+1:]:
        match = re.fullmatch(r"injected collision cat 0 \(motion 0xb78983dd2 frame ([0-9.]+)\)", line)
        if match:
            injections.append(float(match[1]))
    report["frames_injection"] = injections
    if not injections:
        report["incomplet"] = "Injection du coup suivant non retrouvee dans le journal."
    elif any(frame >= 30 for frame in injections):
        report["alerte"] = "Injection tardive dans le journal."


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
    check(digest(plugins / "lib_effect_viewer.nro") == "b311262578ba635829cdab3931746035251917945cf882eefb5c4a1d37f08ad8",
          "Le NRO installe ne correspond pas a la serie precedente.")
    owners = {}
    for folder in (sd / "ultimate/mods").iterdir():
        if not folder.is_dir() or folder.name.startswith("."):
            continue
        for path in folder.rglob("*"):
            if path.suffix.lower() not in (".prc", ".eff", ".prcxml", ".prcx", ".prcst") or not path.is_file():
                continue
            key = path.relative_to(folder).as_posix().lower()
            key = re.sub(r"\.prc(?:xml|x|st)$", ".prc", key)
            check(owners.setdefault(key, folder) == folder, "Plusieurs mods fournissent " + key)

    def git(*args):
        return subprocess.check_output(["git", "-C", str(repo), *args]).decode("utf-8-sig").strip()

    check(git("rev-parse", "HEAD") == "a58d4a197e7206eabef66067ee6e2631b59085ef", "Revision locale inattendue.")
    check(git("branch", "--show-current") == "test/nro3-restauration", "Branche locale inattendue.")
    check(re.fullmatch(r"https://github\.com/Deklou/Direct_Visionary(?:\.git)?/?",
                       git("remote", "get-url", "origin"), re.I), "Origine Git inattendue.")
    check(git("status", "--porcelain") == "M dev.ps1", "Modifications locales inattendues.")
    original = git("show", "HEAD:dev.ps1").replace("\r\n", "\n")
    expected = re.sub(r"(?m)^(\$portable = )'[^'\n]+'$", lambda m: m[1] + "'" + str(sd.parent) + "'", original)
    check((repo / "dev.ps1").read_text("utf-8-sig").strip() == expected, "dev.ps1 modifie hors cible BSD.")
    print("Cible BSD verifiee -", plugins / "lib_effect_viewer.nro")


def run_case(number, repo, expected):
    report = dict(seance=number, sessions=[], cas=[], serie_terminee=False)
    try:
        sd = sd_path(repo)
        nro, installed = local_check(repo, sd)
        check(nro == expected, "Le NRO differe du deploiement attendu.")
        report["nro"] = nro
        pos = log_position(sd)
        try:
            measure(report, load_rules(), listen_port(sd), installed)
            report["serie_terminee"] = "incomplet" not in report
        finally:
            diagnostics(report, pos, sd)
        check_late(report)
        if "incomplet" in report:
            report["serie_terminee"] = False
    except (KeyboardInterrupt, Exception) as exc:
        report["serie_terminee"] = False
        report["arret"] = type(exc).__name__ + " " + str(exc)
        if report["sessions"] and report["sessions"][-1].get("fin") == "retour 00 non confirme":
            report["arret"] += " - Retour 00 non confirme, quitte le jeu avant de reprendre."
    return report


def switch_fighter():
    import ctypes
    message = ("Mario terminé. Garde cette fenêtre ouverte. Dans Smash, choisis Ganondorf en J1 "
               "et retourne en entraînement.\n\nUne fois prêt, clique sur OK puis marche de gauche à droite "
               "en inclinant progressivement le stick à fond. Continue jusqu’à la fenêtre de fin. "
               "Annuler conserve le bilan de Mario.")
    return ctypes.windll.user32.MessageBoxW(None, message, "Visionary 70 - Ganondorf", 0x10001) == 1


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "controle":
        try:
            preflight(Path(sys.argv[2]))
        except Exception as exc:
            raise SystemExit("Arret avant installation - " + str(exc))
        return
    if len(sys.argv) != 4 or sys.argv[1] not in ("mario", "mario-retour", "mario-vide", "marche", "duo") or not re.fullmatch("[0-9a-fA-F]{64}", sys.argv[3]):
        raise SystemExit("Usage : python reprises.py <mario|mario-retour|mario-vide|marche|duo> <dossier du depot> <SHA256 du NRO>")
    number = sys.argv[1]
    repo = Path(sys.argv[2])
    report = dict(commit=SHA, regles=RULE_HASH, seance=number, lanceur=digest(Path(__file__)),
                  portee="Mesures en entrainement. Pas de comptage des degats.")
    folder = Path.home() / "Desktop" / "Visionary_Bilans"
    folder.mkdir(exist_ok=True)
    path = folder / ("Bilan_Auto_"+datetime.now().strftime("%Y%m%d_%H%M%S_%f")+".json")
    with path.open("x", encoding="utf-8") as file:
        expected = sys.argv[3].lower()
        if number == "duo":
            first = run_case("mario-vide", repo, expected)
            report["essais"] = [first]
            if first.get("journal_final_confirme") and not first.get("arret"):
                json.dump(report, file, ensure_ascii=False, indent=1)
                file.flush()
                if switch_fighter():
                    report["essais"].append(run_case("marche", repo, expected))
                file.seek(0)
                file.truncate()
            report["serie_terminee"] = len(report["essais"]) == 2 and all(r["serie_terminee"] for r in report["essais"])
            for r in report["essais"]:
                if "arret" in r:
                    report["arret"] = r["arret"]
        else:
            report.update(run_case(number, repo, expected))
        report["conclusion"] = ("Mesures terminees, bilan a analyser." if report["serie_terminee"]
                                else "Mesures incompletes. Envoie le bilan sans recommencer.")
        json.dump(report, file, ensure_ascii=False, indent=1)
    print("FIN -", report["conclusion"])
    print("Envoie uniquement", path)
    if sys.platform == "win32":
        import ctypes
        message = "Tu peux arrêter les essais.\n" + report.get("arret", report["conclusion"]) + "\n\nEnvoie le fichier " + str(path)
        ctypes.windll.user32.MessageBoxW(None, message, "Visionary 70 - Fin des mesures", 0x50000)


RULES = json.loads(r'''{
  "0": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "10": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":14.499999046325684,"frame_start":13.5,"func":"ATTACK","hitbox_id":0,"motion":49267883474,"overrides":{"bkb":0,"bone":13402447818,"capsule":false,"damage":4.0,"hitlag":2.0,"kbg":0,"setoff":0,"size":8.0,"x":0.0,"y":8.0,"z":7.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":14.499999046325684,"frame_start":13.5,"func":"ATTACK","hitbox_id":1,"motion":49267883474,"overrides":{"bkb":0,"bone":13402447818,"collision_attr":92925133491,"damage":4.0,"hitlag":2.0,"kbg":0,"size":8.0,"sound_attr":1,"x":0.0,"y":8.0,"z":7.0},"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":21.5,"frame_start":13.5,"hitbox_id":0,"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":21.5,"frame_start":13.5,"hitbox_id":1,"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":29.5,"frame_start":20.5,"hitbox_id":0,"motion":49267883474,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"inject":{"args":[{"t":"i","v":0},{"t":"i","v":0},{"t":"h","v":13402447818},{"t":"n","v":2.0},{"t":"i","v":361},{"t":"i","v":0},{"t":"i","v":0},{"t":"i","v":0},{"t":"n","v":12.0},{"t":"n","v":0.0},{"t":"n","v":8.0},{"t":"n","v":-42.0},{"t":"n","v":0.0},{"t":"n","v":8.0},{"t":"n","v":42.0},{"t":"n","v":1.0},{"t":"n","v":1.0},{"t":"i","v":0},{"t":"i","v":3},{"t":"b","v":false},{"t":"i","v":0},{"t":"n","v":0.0},{"t":"i","v":0},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":true},{"t":"i","v":3},{"t":"i","v":63},{"t":"i","v":31},{"t":"b","v":false},{"t":"h","v":92925133491},{"t":"i","v":2},{"t":"i","v":1},{"t":"i","v":4}],"command":"ATTACK_PHASE","frame":21.0},"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"hitbox_id":1,"inject":{"args":[{"t":"i","v":1}],"command":"ATTACK_CLEAR_ID","frame":21.0},"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"hitbox_id":0,"inject":{"args":[{"t":"i","v":0}],"command":"ATTACK_CLEAR_ID","frame":30.0},"motion":49267883474,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":22.499998092651367,"frame_start":21.5,"hitbox_id":0,"motion":56908587346,"overrides":{"damage":10.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":0,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,90.0,100.0,40.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":1,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":2,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":3,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":4,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":5,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,367.0,100.0,20.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":0,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,90.0,100.0,40.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":1,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":2,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":3,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":4,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":5,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,367.0,100.0,20.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":0,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":1,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":2,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":3,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":10.499999046325684,"frame_start":9.5,"func":"ATTACK","hitbox_id":1,"motion":56908587346,"overrides":{"angle":90,"bkb":0,"bone":13402447818,"capsule":true,"damage":4.0,"fkb":26,"hitlag":1.0,"kbg":100,"situation_mask":1,"size":13.0,"x2":0.0,"y":-5.0,"y2":8.0,"z":3.0,"z2":3.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":13.499999046325684,"frame_start":12.5,"func":"ATTACK","hitbox_id":1,"motion":56908587346,"overrides":{"angle":90,"bkb":0,"bone":13402447818,"capsule":true,"damage":2.0,"fkb":26,"hitlag":1.0,"kbg":100,"size":13.0,"x2":0.0,"y":-5.0,"y2":8.0,"z":3.0,"z2":3.0},"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":13.5,"frame_start":9.5,"hitbox_id":1,"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":19.5,"frame_start":12.5,"hitbox_id":1,"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":42.5,"frame_start":18.5,"hitbox_id":1,"motion":56908587346,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"inject":{"args":[{"t":"i","v":1},{"t":"i","v":0},{"t":"h","v":13402447818},{"t":"n","v":1.0},{"t":"i","v":90},{"t":"i","v":0},{"t":"i","v":0},{"t":"i","v":0},{"t":"n","v":13.0},{"t":"n","v":0.0},{"t":"n","v":-5.0},{"t":"n","v":3.0},{"t":"n","v":0.0},{"t":"n","v":8.0},{"t":"n","v":3.0},{"t":"n","v":1.0},{"t":"n","v":1.0},{"t":"i","v":1},{"t":"i","v":0},{"t":"b","v":false},{"t":"i","v":0},{"t":"n","v":0.0},{"t":"i","v":0},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":true},{"t":"i","v":3},{"t":"i","v":63},{"t":"i","v":31},{"t":"b","v":false},{"t":"h","v":88148215354},{"t":"i","v":1},{"t":"i","v":65},{"t":"i","v":10}],"command":"ATTACK_PHASE","frame":19.0},"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"hitbox_id":1,"inject":{"args":[{"t":"i","v":1}],"command":"ATTACK_CLEAR_ID","frame":43.0},"motion":56908587346,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"hitbox_id":0,"motion":56908587346,"overrides":{"angle":90,"bkb":0,"bone":13402447818,"capsule":true,"damage":9.0,"fkb":26,"hitlag":1.0,"size":13.0,"x2":0.0,"y":-5.0,"y2":8.0,"z":3.0,"z2":3.0},"suppress":false}
    ],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "11": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":14.499999046325684,"frame_start":13.5,"func":"ATTACK","hitbox_id":0,"motion":49267883474,"overrides":{"bkb":0,"bone":13402447818,"capsule":false,"damage":4.0,"hitlag":2.0,"kbg":0,"setoff":0,"size":8.0,"x":0.0,"y":8.0,"z":7.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":14.499999046325684,"frame_start":13.5,"func":"ATTACK","hitbox_id":1,"motion":49267883474,"overrides":{"bkb":0,"bone":13402447818,"collision_attr":92925133491,"damage":4.0,"hitlag":2.0,"kbg":0,"size":8.0,"sound_attr":1,"x":0.0,"y":8.0,"z":7.0},"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":20.5,"frame_start":13.5,"hitbox_id":0,"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":20.5,"frame_start":13.5,"hitbox_id":1,"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":29.5,"frame_start":20.5,"hitbox_id":0,"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"hitbox_id":0,"inject":{"args":[{"t":"i","v":0}],"command":"ATTACK_CLEAR_ID","frame":21.0},"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"hitbox_id":1,"inject":{"args":[{"t":"i","v":1}],"command":"ATTACK_CLEAR_ID","frame":21.0},"motion":49267883474,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"inject":{"args":[{"t":"i","v":0},{"t":"i","v":0},{"t":"h","v":13402447818},{"t":"n","v":2.0},{"t":"i","v":361},{"t":"i","v":0},{"t":"i","v":0},{"t":"i","v":0},{"t":"n","v":12.0},{"t":"n","v":0.0},{"t":"n","v":8.0},{"t":"n","v":-42.0},{"t":"n","v":0.0},{"t":"n","v":8.0},{"t":"n","v":42.0},{"t":"n","v":1.0},{"t":"n","v":1.0},{"t":"i","v":0},{"t":"i","v":3},{"t":"b","v":false},{"t":"i","v":0},{"t":"n","v":0.0},{"t":"i","v":0},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":true},{"t":"i","v":3},{"t":"i","v":63},{"t":"i","v":31},{"t":"b","v":false},{"t":"h","v":92925133491},{"t":"i","v":2},{"t":"i","v":1},{"t":"i","v":4}],"command":"ATTACK_NEW","frame":21.0},"motion":49267883474,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"hitbox_id":0,"inject":{"args":[{"t":"i","v":0}],"command":"ATTACK_CLEAR_ID","frame":30.0},"motion":49267883474,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":0,"frame_end":22.499998092651367,"frame_start":21.5,"hitbox_id":0,"motion":56908587346,"overrides":{"damage":10.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":0,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,90.0,100.0,40.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":1,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":2,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":3,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":4,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":8.499999046325684,"frame_start":7.5,"func":"ATTACK","hitbox_id":5,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[2.0,367.0,100.0,20.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":0,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,90.0,100.0,40.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":1,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":2,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":3,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,160.0,100.0,20.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":4,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,100.0,100.0,60.0,0.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":24.499998092651367,"frame_start":23.5,"func":"ATTACK","hitbox_id":5,"motion":44385752901,"overrides":{"angle":361,"fkb":0,"ground_or_air":8,"hitlag":0.0,"kbg":0,"size":13.0,"source_attack":[0.800000011920929,367.0,100.0,20.0,0.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":0,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":1,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":2,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0,"z":0.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":17,"frame_end":33.499996185302734,"frame_start":32.5,"func":"ATTACK","hitbox_id":3,"motion":44385752901,"overrides":{"size":13.0,"source_attack":[5.0,88.0,222.0,0.0,24.0],"y":9.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":10.499999046325684,"frame_start":9.5,"func":"ATTACK","hitbox_id":1,"motion":56908587346,"overrides":{"angle":90,"bkb":0,"bone":13402447818,"capsule":true,"damage":4.0,"fkb":26,"hitlag":1.0,"kbg":100,"situation_mask":1,"size":13.0,"x2":0.0,"y":-5.0,"y2":8.0,"z":3.0,"z2":3.0},"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":13.499999046325684,"frame_start":12.5,"func":"ATTACK","hitbox_id":1,"motion":56908587346,"overrides":{"angle":90,"bkb":0,"bone":13402447818,"capsule":true,"damage":2.0,"fkb":26,"hitlag":1.0,"kbg":100,"size":13.0,"x2":0.0,"y":-5.0,"y2":8.0,"z":3.0,"z2":3.0},"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":13.5,"frame_start":9.5,"hitbox_id":1,"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":18.5,"frame_start":12.5,"hitbox_id":1,"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"frame_end":42.5,"frame_start":18.5,"hitbox_id":1,"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"hitbox_id":1,"inject":{"args":[{"t":"i","v":1}],"command":"ATTACK_CLEAR_ID","frame":19.0},"motion":56908587346,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"inject":{"args":[{"t":"i","v":1},{"t":"i","v":0},{"t":"h","v":13402447818},{"t":"n","v":1.0},{"t":"i","v":90},{"t":"i","v":0},{"t":"i","v":0},{"t":"i","v":0},{"t":"n","v":13.0},{"t":"n","v":0.0},{"t":"n","v":-5.0},{"t":"n","v":3.0},{"t":"n","v":0.0},{"t":"n","v":8.0},{"t":"n","v":3.0},{"t":"n","v":1.0},{"t":"n","v":1.0},{"t":"i","v":1},{"t":"i","v":0},{"t":"b","v":false},{"t":"i","v":0},{"t":"n","v":0.0},{"t":"i","v":0},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":false},{"t":"b","v":true},{"t":"i","v":3},{"t":"i","v":63},{"t":"i","v":31},{"t":"b","v":false},{"t":"h","v":88148215354},{"t":"i","v":1},{"t":"i","v":65},{"t":"i","v":10}],"command":"ATTACK_NEW","frame":19.0},"motion":56908587346,"suppress":false},
      {"category":37,"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"hitbox_id":1,"inject":{"args":[{"t":"i","v":1}],"command":"ATTACK_CLEAR_ID","frame":43.0},"motion":56908587346,"suppress":false},
      {"costume_slots":[0,1,2,3,4,5,6,7],"fighter_kind":62,"hitbox_id":0,"motion":56908587346,"overrides":{"angle":90,"bkb":0,"bone":13402447818,"capsule":true,"damage":9.0,"fkb":26,"hitlag":1.0,"size":13.0,"x2":0.0,"y":-5.0,"y2":8.0,"z":3.0,"z2":3.0},"suppress":false}
    ],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "lent": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [],
    "spawn_rules_scoped": [],
    "trait_rules": [
      {"fighter":"ganon","fields":{"walk_speed_max":{"Float":0.2}}}
    ],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "rapide": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [],
    "spawn_rules_scoped": [],
    "trait_rules": [
      {"fighter":"ganon","fields":{"walk_speed_max":{"Float":4.0}}}
    ],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  }
}''')


if __name__ == "__main__":
    main()
