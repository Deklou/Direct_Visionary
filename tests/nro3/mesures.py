"""Mesures Live #70 en entraînement. Usage : python mesures.py 6 chemin_du_depot."""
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

SHA = "905a9523f4ba692c4fec545cb1a5ee050f48022d"
RULE_HASH = "cdfd8d18b8a70002a7af9c0fd1a9de9cab211f1ca5650b142a0a1443dc8733fc"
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
    rules = dict(RULES)
    for project in ("10", "11"):
        witness = json.loads(json.dumps(RULES[project]))
        changes = 0
        for rule in witness["hitbox_rules_scoped"]:
            if (rule["fighter_kind"] == 17 and rule["motion"] == 44385752901
                    and rule.get("overrides", {}).get("hitlag") == 0):
                rule["overrides"]["hitlag"] = 1.0
                changes += 1
        check(changes == 12, "Temoin Zelda incomplet.")
        rules["temoin" + project] = witness
    return rules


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
        self.seq = None
        self.connection = {"publications": [], "confirmations": []}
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
                trace_native(self, b.get("MovementNative",{}))
                continue
            if h == "GiveClientId":
                caps = b["GiveClientId"]
                check(not self.client and caps["client_id"] > 0, "Session invalide.")
                check(all(caps.get(k) is True for k in ("training_frames_v1", "nro2_live_v1", "nro3_status_v1", "nro3_partial_attacks_v1")), "Plugin sans mesure compatible.")
                self.client = self.connection["client"] = caps["client_id"]
                self.send(status_v1=True)
                continue
            if not self.client or b["client"] != self.client:
                continue
            if h == "TrainingFrame":
                self.seq = b["seq"]
                return b
            s = b["state"]
            if s["revision"] < self.revision:
                continue
            if s["revision"] != self.revision:
                self.connection["confirmations"].append({k:b[k] for k in ("state", "generation", "installed", "error", "attack_conflicts", "base_installed")})
            self.revision = s["revision"]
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
        raise TimeoutError("Delai depasse. Le jeu doit rester actif en entrainement.")

    def handshake(self):
        deadline = now() + 12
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
        self.connection["publications"].append(dict(generation=self.sent, projet=case, apres=trigger))
        self.send(**msg)
        if trigger is None:
            self.confirm()
        return self.sent

    def confirm(self):
        deadline = now() + 8
        while self.active != self.sent:
            self.read(deadline)


FALL = 51563581894
SPECIAL = {43636585621, 63764110849}
SESSIONS = {
    6: (0, FALL, "Mario - Saute et tapote Haut + B en continu, meme apres avoir atterri. Reste loin du CPU."),
    7: (0, 49267883474, "Mario - Colle-toi au CPU immobile et fais des smashs lateraux vers lui."),
    8: (62, 56908587346, "Cloud - Saute au-dessus du CPU immobile et repete le Down Air."),
    9: (17, 44385752901, "Zelda - Repete le smash haut sans charge a cote du CPU immobile."),
}


def trace_native(live, trace):
    if not live.client or trace.get("client") != live.client:
        return
    report = live.report
    if len(report["traces"]) >= 500:
        report["traces_tronquees"] = True
        return
    # Une trace se termine au changement de mouvement. Sa réception ne date pas un impact.
    info = {key: trace.get(key) for key in ("sequence", "kind", "costume", "motion", "status",
                                           "complete", "truncated", "rules_active")}
    info["recu_apres"] = live.seq
    samples = trace.get("samples", [])
    info["n"] = len(samples)
    if samples:
        info["trajet"] = [[s.get(k) for k in ("frame", "pos_x", "pos_y", "situation")]
                          for s in (samples[0], samples[-1])]
    report["traces"].append(info)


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


def recovery(live, report, watch):
    # Le témoin conserve la durée de chute et le changement de règle voisin.
    for a, b in [(7, 8), ("libre7", "libre8")]:
        first = live.publish(a, watch)
        last = live.publish(b, watch, 3)
        rows = []
        case = dict(projets=[a, b], source=first, cible=last, mesures=rows)
        report["cas"].append(case)
        deadline = now() + 75
        entered = landed = falling = False
        while len(rows) < 750:
            row = next_row(live, deadline, watch)
            if row["generation"] not in (first, last):
                continue
            motion = row["motion"]
            if not rows and motion not in SPECIAL and motion != FALL:
                continue
            add_row(rows, row)
            if motion == FALL and not entered:
                entered = True
                case["chute"] = row["seq"]
            if not entered:
                continue
            if not row["air"] and not landed:
                landed = True
                case["sol"] = row["seq"]
            if row["generation"] == last and "bascule" not in case:
                case["bascule"] = row["seq"]
            if motion not in SPECIAL and motion != FALL:
                falling = True
            if motion in SPECIAL and (falling or len(rows) > 1 and rows[-2]["motion"] == FALL):
                case["reprise"] = "apres contact sol" if landed else "avant contact sol"
                case["debut_reprise"] = row["seq"]
                break
        check("reprise" in case, "Deuxieme Up B absent de la fenetre.")
        check("bascule" in case, "Changement de projet non observe.")
        live.confirm()
        # Laisser le deuxième coup se terminer avant d'armer la mesure suivante.
        if a == 7:
            deadline = now() + 30
            for _ in range(600):
                row = next_row(live, deadline, watch)
                add_row(rows, row)
                if not row["air"] and row["motion"] not in SPECIAL and row["motion"] != FALL:
                    break
            else:
                raise ValueError("Pas de retour au sol entre les deux essais.")


def mario_smash(live, report, watch):
    # La charge peut couper l'animation et deux smashs peuvent se suivre sans repos.
    # Démarrer à l'attaque effective, puis suivre chaque coup jusqu'au retrait prévu.
    for project in (10, 11):
        generation = live.publish(project, watch)
        case = dict(projet=project, generation=generation, essais=[], contacts_precoces=0)
        report["cas"].append(case)
        deadline = now() + 90
        previous = None
        trial = None
        while case["contacts_precoces"] < 2:
            row = next_row(live, deadline, watch)
            if row["generation"] != generation:
                continue
            if previous is not None:
                check(row["seq"] == previous["seq"] + 1, "Sequence discontinue, conserver le bilan.")
            same = row["motion"] == watch["motion"] and row["status"] == 47
            if trial is not None and (not same or row["frame"] + 0.5 < previous["frame"]):
                trial["interruption"] = row
                trial = None
            if trial is None and same and previous is not None and row["frame"] < 14:
                if len(case["essais"]) >= 6:
                    break
                trial = dict(mesures=[], premier_contact=None, complete=False)
                case["essais"].append(trial)
            previous = row
            if trial is None:
                continue
            rows = trial["mesures"]
            add_row(rows, row)
            check(len(rows) < 360, "Animation trop longue.")
            if row["contact"] and trial["premier_contact"] is None:
                trial["premier_contact"] = row["frame"]
            if row["frame"] < 30:
                continue
            trial["complete"] = True
            first = trial["premier_contact"]
            # Ne jamais sélectionner les essais d'après l'effet de la seconde phase.
            if first is not None and 14 <= first < 21 and any(
                    14 <= r["frame"] < 21 and r["attacks"] & 3 for r in rows):
                case["contacts_precoces"] += 1
            else:
                print("Rapproche Mario du CPU avant le prochain smash.", flush=True)
            trial = None
            if len(case["essais"]) >= 6:
                break
        print("Projet", project, "-", case["contacts_precoces"], "contacts en premiere phase.")
        if case["contacts_precoces"] < 2:
            report["incomplet"] = "Contacts en premiere phase insuffisants."
            return


def zelda_smash(live, report, watch):
    # Les projets 10 et 11 ont un hitlag nul avant le finisher. Les témoins
    # rétablissent le même hitlag dans les deux variantes pour comparer les délais.
    for project in (10, 11, "temoin10", "temoin11"):
        generation = live.publish(project, watch)
        case = dict(projet=project, generation=generation, essais=[])
        report["cas"].append(case)
        deadline = now() + 95
        previous = None
        trial = None
        while True:
            row = next_row(live, deadline, watch)
            if row["generation"] != generation:
                continue
            if previous is not None:
                check(row["seq"] == previous["seq"] + 1, "Sequence discontinue, conserver le bilan.")
            same = row["motion"] == watch["motion"]
            if trial is not None and (not same or row["frame"] + 0.5 < previous["frame"]):
                trial["interruption"] = row
                trial = None
            if trial is None and same and previous is not None and 5 <= row["frame"] < 8:
                if len(case["essais"]) >= 4:
                    break
                trial = dict(mesures=[], premier_contact=None, complete=False)
                case["essais"].append(trial)
            previous = row
            if trial is None:
                continue
            rows = trial["mesures"]
            add_row(rows, row)
            check(len(rows) < 400, "Animation trop longue.")
            if row["contact"] and trial["premier_contact"] is None:
                trial["premier_contact"] = row["frame"]
            if row["frame"] < 35:
                continue
            trial["complete"] = True
            first = trial["premier_contact"]
            # Le nombre de ralentissements ultérieurs ne décide jamais de la sélection.
            if first is not None and 8 <= first < 12:
                case["contact_initial"] = True
                break
            print("Replace Zelda contre le CPU avant le prochain smash haut.", flush=True)
            trial = None
            if len(case["essais"]) >= 4:
                break
        if not case.get("contact_initial"):
            report["incomplet"] = "Contact initial manquant. Conserver le bilan."
            return
        print("Serie", len(report["cas"]), "/ 4", flush=True)


def impacts(live, report, watch):
    for project in (10, 11):
        generation = live.publish(project, watch)
        case = dict(projet=project, generation=generation, essais=[])
        report["cas"].append(case)
        deadline = now() + 90
        ready = False
        contacts = 0
        while len(case["essais"]) < 6 and contacts < 2:
            row = next_row(live, deadline, watch)
            if row["generation"] != generation:
                continue
            if row["motion"] != watch["motion"]:
                ready = True
                continue
            if not ready:
                continue
            trial = dict(mesures=[])
            case["essais"].append(trial)
            rows = trial["mesures"]
            while row["motion"] == watch["motion"]:
                check(row["generation"] == generation and len(rows) < 420, "Coup incomplet.")
                add_row(rows, row)
                row = next_row(live, deadline, watch)
            add_row(rows, row)
            trial["contact"] = any(r["contact"] for r in rows[:-1])
            trial["arrets"] = sum(r["stopped"] for r in rows[:-1])
            if trial["contact"] and rows[0]["frame"] <= 3:
                contacts += 1
        case["coups_avec_contact"] = contacts
        print("Projet", project, "-", contacts, "coups avec contact.")


def measure(live, report):
    number = report["seance"]
    kind, motion, action = SESSIONS[number]
    watch = report["cible"] = dict(kind=kind, motion=motion)
    live.publish(0, watch)
    deadline = now() + 30
    while True:
        row = next_row(live, deadline, watch)
        if not row["air"] and row["motion"] not in SPECIAL and row["motion"] != motion:
            break
    print(action, "Continue jusqu'au message FIN.", flush=True)
    if number == 6:
        recovery(live, report, watch)
    elif number == 7:
        mario_smash(live, report, watch)
    elif number == 9:
        zelda_smash(live, report, watch)
    else:
        impacts(live, report, watch)
    report["conclusion"] = report.get("incomplet", "Mesures terminees, bilan a analyser.")


def diagnostics(report, start, sd):
    if start is None or not report["sessions"]:
        return
    session = report["sessions"][-1]
    if not session.get("publications"):
        return
    prefix = "NRO2 Live applied %s/" % session["client"]
    last = prefix+str(session["publications"][-1]["generation"])
    pattern = (r"NRO2 Live (?:applied [0-9]+/[0-9]+|restored base)"
               r"|RECOVERY (?:timer|reuse) [^\r\n]{0,160}"
               r"|(?:injected|ended) collision cat [0-9]+ \(motion 0x[a-f0-9]+ frame [0-9.]+\)")
    deadline = now()+5
    while True:
        with (sd/"slight/diag.txt").open("rb") as src:
            src.seek(start)
            buf = src.read(4194304)
        lines = re.findall(pattern,buf.decode("utf-8","replace"))
        report["journal_session"] = lines[:300]
        report["journal_tronque"] = len(lines)>300 or len(buf)>=4194304
        report["journal_final_confirme"] = last in lines and "NRO2 Live restored base" in lines[lines.index(last):]
        if report["journal_final_confirme"] or now()>=deadline:
            break
        time.sleep(0.15)


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("6", "7", "8", "9"):
        raise SystemExit("Usage : python mesures.py <6-9> <dossier du depot>")
    number = sys.argv[1]
    repo = Path(sys.argv[2])
    report = dict(commit=SHA, regles=RULE_HASH, seance=int(number), lanceur=digest(Path(__file__)), sessions=[], cas=[], traces=[],
                  serie_terminee=False, conclusion="a analyser",
                  portee="Pas de lecture des touches. Contact cumule frappe ou bouclier. Un arret ne compte pas les impacts.")
    folder = Path.home() / "Desktop" / "Visionary_Bilans"
    folder.mkdir(exist_ok=True)
    path = folder / ("Bilan_Auto_"+datetime.now().strftime("%Y%m%d_%H%M%S_%f")+".json")
    with path.open("x", encoding="utf-8") as file:
        try:
            rules = load_rules()
            sd = sd_path(repo)
            if number == "9":
                report["temoins"] = "temoin10 et temoin11 reprennent 10 et 11 avec hitlag 1 sur les 12 ATTACK de F9 et F25."
            report["nro"], installed = local_check(repo, sd)
            check(report["nro"]=="fa314caf424c3d8eae2b351ff5318c08fdf1a336485c3bc07a02da9d7a5748e6","Le build differe des essais precedents.")
            pos = log_position(sd)
            try:
                with socket.create_connection(("127.0.0.1",listen_port(sd)),timeout=5) as sock:
                    live = Live(sock, rules, report, installed)
                    live.handshake()
                    try:
                        measure(live,report)
                    finally:
                        if live.sent:
                            live.connection["fin"] = "retour 00 non confirme"
                            live.publish(0)
                            live.connection["fin"] = "00 confirme, mesure desactivee"
                report["serie_terminee"] = "incomplet" not in report
            finally:
                diagnostics(report, pos, sd)
        except (KeyboardInterrupt,Exception) as exc:
            report["arret"] = type(exc).__name__+" "+str(exc)
            if report["sessions"] and report["sessions"][-1].get("fin")=="retour 00 non confirme":
                report["arret"] += " - Retour 00 non confirme, quitte le jeu avant de reprendre."
            print("Arret -", report["arret"])
        finally:
            json.dump(report,file,ensure_ascii=False,indent=1)
    print("FIN -", report["conclusion"])
    print("Envoie uniquement", path)
    if sys.platform == "win32":
        import ctypes
        message = "Tu peux arrêter les essais.\n" + report.get("arret", report["conclusion"]) + "\n\nEnvoie le fichier " + str(path)
        ctypes.windll.user32.MessageBoxW(None, message, "Visionary 70 - Fin des mesures", 0x50000)


# Instantanés Live de la campagne, plus deux témoins sans verrou.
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
  "7": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":0,"freefall":{"limit":20},"motions":[43636585621,63764110849],"reuse":"up","status":478,"trigger":"natural_end"},
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":6,"freefall":{"limit":20},"motions":[51231266852],"reuse":null,"status":509,"trigger":"forced_descent"}
    ],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "8": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":0,"freefall":{"limit":20},"motions":[43636585621,63764110849],"reuse":"up","status":478,"trigger":"natural_end"},
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":6,"freefall":{"limit":10},"motions":[51231266852],"reuse":null,"status":509,"trigger":"forced_descent"}
    ],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "libre7": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":0,"freefall":{"limit":20},"motions":[43636585621,63764110849],"reuse":null,"status":478,"trigger":"natural_end"},
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":6,"freefall":{"limit":20},"motions":[51231266852],"reuse":null,"status":509,"trigger":"forced_descent"}
    ],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  },
  "libre8": {
    "cancel_rules_scoped": [],
    "effect_control_rules_scoped": [],
    "hitbox_rules_scoped": [],
    "hurtbox_geometry_rules_scoped": [],
    "recovery_rules_scoped": [
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":0,"freefall":{"limit":20},"motions":[43636585621,63764110849],"reuse":null,"status":478,"trigger":"natural_end"},
      {"costume_slots":[0,1,2,3,4,5,6,7],"expected":"special","fighter_kind":6,"freefall":{"limit":10},"motions":[51231266852],"reuse":null,"status":509,"trigger":"forced_descent"}
    ],
    "spawn_rules_scoped": [],
    "trait_rules": [],
    "wavedash_mechanics": {"fighters":{},"global":{"allow_turn":false,"allow_walk":false,"cancel_frames":6,"early_cancel":false,"edge_cancel":false,"ignore_staling":false,"preserve_momentum":false,"traction_percent":100}}
  }
}''')


if __name__ == "__main__":
    main()
