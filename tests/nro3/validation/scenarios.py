"""Independent expectations for the measured A, B and D scenarios, after campaign.verify."""
import re
from collections import defaultdict
from pathlib import PurePosixPath

from campaign import LIVE, MODS, PRIORITIES, plain
from capture import decode, digest, pair, read, require, target_changes

KIRBY = (6, 52517807511)   # attack_air_n
MARTH = (21, 49064254701)  # attack_dash
PLANT = (81, 59565922613)  # attack_air_hi
MARIO = (0, 49267883474)   # attack_s4_s
FIRE = (0, 39019994690)    # special_n
JUMPS = {26538418264, 26486891585, 48197380936, 49985153374}  # jump_f, jump_b et sauts courts
FALL, SPECIAL = 21396250380, 51563581894  # fall, fall_special
CAPE = (18, 56559821323)   # special_air_s
RATES = [(1, 1.2), (11, 1.), (20, 1.3), (31, 1.)]
HITS = "hitbox_rules_scoped"
DAMAGE = {0x62DD02058: (3.6, 12.), 0xB38C9AB48: (3.06, 10.2)}
HYBRID_TEST = "app::standalone_runtime::installation::tests::hybrid_cannot_be_removed_from_the_live_base"
A5 = {"C11", "C12", "C15", "C16", "C17"}
SCENARIOS = A5 | {"C05", "C09", "C10", "C13", "BSD-D"}


def move(d):
    return d["kind"], d["motion"]


def actor(row):
    d = row["data"]
    return d["object"], d["serial"], d["kind"], d["costume"]


def series(rows, action, costume=0):
    return [r for r in rows if r["event"] == "fighter" and move(r["data"]) == action
            and r["data"]["costume"] == costume]


def strikes(message, action):
    return [r for r in message["rules"][HITS] if (r["fighter_kind"], r["motion"]) == action
            and 0 in r.get("costume_slots", range(8))]


def marth(rows, entry):
    active = [r for r in rows if pair(r) == pair(entry) and r["seq"] <= entry["observed_seq"]]
    samples = series(active, MARTH)
    commands = [r for r in active if r["event"] == "dispatch"]
    require(samples and samples[-1]["seq"] == entry["observed_seq"] and len(commands) == 4
            and samples[0]["data"]["frame"] <= 1 and samples[-1]["data"]["frame"] >= 33
            and len({actor(r) for r in samples}) == 1, "Attaque de Marth incomplète")
    for a, b in zip(samples, samples[1:]):
        d = a["data"]
        require(b["tick"] == a["tick"] + 1 and abs(b["data"]["frame"] - d["frame"] - d["rate"]) <= .015,
                "Progression de Marth incohérente")
    index, rate = 0, 1.
    for r in samples:
        d = r["data"]
        if index < len(RATES) and d["frame"] >= RATES[index][0]:
            event = commands[index]
            cmd = event["data"]
            require(event["tick"] == r["tick"] and event["seq"] < r["seq"]
                    and cmd["category"] == 29 and cmd["command"] == "MotionModule::set_rate"
                    and all(cmd[k] == d[k] for k in ("kind","costume","object","motion","frame")),
                    "Commande de vitesse manquante ou étrangère")
            rate = RATES[index][1]
            index += 1
        require(not any(d[k] for k in ("air","hit","shield","stopped")) and abs(d["rate"] - rate) < .001,
                "Vitesse héritée non observée")
    require(index == 4, "Profil de vitesse incomplet")


def conflict(plan, log, messages, raw):
    middle = log["sent"][1]
    require(len(set(plan["registered"])) == 2 and plan["partial"] and plan["project"]
            and [s["result"] for s in log["sent"]] == ["installed","partial","installed"]
            and messages[0] == messages[2] and all(m.get("partial_attacks_v1") is True
            and not m.get("replace") for m in messages) and strikes(messages[1], CAPE),
            "Superposition témoin ou conflit manquant")
    group = log["conflict"]
    matches = re.findall(r"^NRO3 Live partial (\d+)/(\d+) · first conflict (.+)$", raw, re.M)
    require(len(matches) == 1 and tuple(map(int, matches[0][:2])) == pair(middle)
            and decode(matches[0][2]) == group and group["reason"] == "ambiguous"
            and (group["fighter_kind"], group["motion"]) == CAPE and group["ids"] == [0]
            and sorted(group["slots"]) == list(range(8)), "Conflit de cape non établi")


def plant(plan, messages):
    # campaign.verify has already compared each frame and its controls with the actual move.
    checks = plan["checks"]
    bones = plan["config"]["bones"]
    require(len(bones) == 5 and [c["install"] for c in checks] == [1,2,3]
            and all(c["costume"] == 0 and not c.get("restored") for c in checks)
            and not strikes(messages[0], PLANT) and strikes(messages[1], PLANT)
            and checks[0]["frames"] == checks[2]["frames"] != checks[1]["frames"],
            "Témoin de la Plante ou retour manquant")
    for f in range(3, 13):
        values = checks[1]["frames"][str(f)]
        require(values["attacks"] == int(4 <= f <= 11) and
                all(values[f"bone:{bone}"] == (2 if 6 <= f <= 9 else 0) for bone in bones),
                "Zone ou intangibilité non démontrée sous conflit")
        native = checks[0]["frames"][str(f)]
        require(native["attacks"] == int(7 <= f <= 9) and
                all(native[f"bone:{bone}"] == (2 if 7 <= f <= 9 else 0) for bone in bones),
                "Référence native de la Plante différente")


def package(path, plan, identity):
    require(re.fullmatch("[0-9a-f]{32}", identity), "Identité de paquet invalide")
    file = plain(path / (identity + ".json"))
    inventory = plan["before"]
    expected = digest(file)
    names = [name for name, sha in inventory.items() if name.startswith(MODS.as_posix() + "/")
             and name.endswith("/runtime_rules.json") and sha == expected]
    package = read(file)
    require(len(names) == 1 and package["id"] == identity and package["rules"]["game_version"] == "13.0.5",
            "Manifeste absent de cette installation")
    root = PurePosixPath(names[0]).parent
    require(root.parent.as_posix() == MODS.as_posix() and (root/"plugin.nro").as_posix() in inventory,
            "Paquet incomplet")
    return root.as_posix() + "/", package


def kirby(rows, entry, speed, late, *, removed=False, damage=None, zero_start=False):
    start, stop = entry["first"], entry["stop"]
    require(1 < start < stop <= len(rows), "Bornes de frappe invalides")
    window = rows[start-1:stop-1]
    require(all(pair(r) == pair(entry) and r["event"] != "dispatch" for r in window)
            and rows[stop-1]["event"] == "fighter" and move(rows[stop-1]["data"]) != KIRBY
            and actor(rows[stop-1]) == actor(window[0]), "Mouvement ou génération mélangés")
    sources, following = [], defaultdict(list)
    for r in window:
        if r["event"] != "fighter":
            continue
        d = r["data"]
        if move(d) == KIRBY:
            if sources and sources[-1]["data"]["frame"] >= 14.99:
                break
            sources.append(r)
        else:
            require(sources and d["kind"] == d["costume"] == 0, "Cible de Kirby inattendue")
            following[sources[-1]["seq"]].append(r)
    samples = [r["data"] for r in sources]
    require(sources and sources[0] == window[0] and abs(samples[0]["frame"]) < .01
            and abs(samples[-1]["frame"] - 15) < .01 and len({actor(r) for r in sources}) == 1
            and all(b["tick"] == a["tick"] + 1 for a,b in zip(sources,sources[1:])),
            "Aérien de Kirby incomplet")
    for d in samples:
        require(d["air"] and not d["shield"] and d["costume"] == 0
                and d["attacks"] == int(d["frame"] >= (10.99 if removed else 8.99)),
                "Suppression ou retour de la zone non observé")
    for a,b in zip(samples,samples[1:]):
        f = a["frame"]
        delta = b["frame"] - f
        if damage is not None and 8.99 <= f < 9.99:
            require(0 <= delta <= 1.01, "Progression incohérente à l’impact")
        else:
            require(abs(delta - (speed if f < 7.99 else late)) < .01,
                    "Progression de l’aérien différente du témoin")
    jump, expected = None, []
    if damage is not None:
        prev = next((r for r in reversed(rows[:start-1]) if r["event"] == "fighter"
                     and r["data"]["kind"] == KIRBY[0]), None)
        require(prev and actor(prev) == actor(sources[0]) and pair(prev) == pair(entry)
                and prev["tick"] + 1 == sources[0]["tick"] and prev["data"]["motion"] in DAMAGE,
                "Saut de référence absent")
        jump = prev["data"]["motion"]
        expected = [DAMAGE[jump][damage]]
    target_changes(sources, following, dict(kind=0, costume=0, deltas=expected))
    held = [i for i,d in enumerate(samples) if 8.99 <= d["frame"] < 9.99]
    hit = next((i for i,d in enumerate(samples) if d["hit"]), None)
    stops = [i for i,r in enumerate(sources) if any(t["data"]["stopped"] for t in following[r["seq"]])]
    if not expected:
        require(not stops and hit is None, "Contact pendant le témoin à vide")
    else:
        # Mario peut être observé avant et après le choc au même tick de Kirby.
        # target_changes a déjà établi une hausse unique sur la même cible.
        target = [t["data"] for r in sources for t in following[r["seq"]]]
        base = target[0]["damage"]
        require(base >= 0 and (not zero_start or base == 0), "Dégâts initiaux de Mario incompatibles")
        require(len(held) > 1 and hit in held and stops and abs(stops[0]-held[0]) <= 1
                and abs(stops[-1]-held[-1]) <= 1, "Contact ou arrêt hors de la fenêtre d’impact")
        change = next(i for i,d in enumerate(target) if d["damage"] != base)
        frozen = [i for i,d in enumerate(target) if d["stopped"]]
        require(frozen == list(range(change,frozen[-1]+1)),
                "La hausse de dégâts doit ouvrir un seul arrêt continu de Mario")
    return jump, len(stops), len(held)


def attack(rule):
    require(rule["func"] == "ATTACK" and rule["hitbox_id"] == 0 and rule["frame_start"] == 8.5
            and rule["overrides"]["source_attack"] == [10,46,117,0,35], "Site de frappe différent")
    return {k:v for k,v in rule["overrides"].items() if k != "source_attack"}


def composition(path, plan, rows, log, messages):
    identity, = plan["registered"]
    _, base = package(path,plan,identity)
    rate, hit = strikes(base,KIRBY)
    require(not base["scripts"] and not hit["suppress"] and attack(hit) == {"damage":3}
            and rate["category"] == 9 and rate["overrides"]["motion_rate"] == 1
            and len(messages) == 8 and messages[6:] == messages[3:5]
            and [m.get("replace") for m in messages] == [None]*5+[identity,None,None]
            and all(len(strikes(m,KIRBY)) == len(m["rules"][HITS]) for m in messages),
            "Paquet ou séquence de remplacement non conforme")
    empty, suppress, change, combined, native, replace = [strikes(m,KIRBY) for m in messages[:6]]
    require(not empty and list(map(len,(suppress,change,combined,native,replace))) == [2,1,2,1,1]
            and [(r["category"], r["frame_start"], r["overrides"]["motion_rate"])
                 for r in (suppress[0],change[0],combined[0])] == [(9,7.5,2.),(9,-.5,.5),(9,-.5,.75)]
            and suppress[1]["suppress"] and attack(suppress[1]) == {}
            and not any(r["suppress"] for r in (combined[1],native[0],replace[0]))
            and attack(combined[1]) == attack(replace[0]) == {"size":35}
            and attack(native[0]) == {"size":35, "damage":None, "hitlag":2},
            "Vitesse, suppression, retour natif ou champ voisin absent")
    sent = log["sent"]
    kirby(rows, sent[0], 1, 1)
    kirby(rows, sent[1], 1, .5, removed=True)
    kirby(rows, sent[2], 2, 1)
    kirby(rows, sent[3], 4/3, 1, damage=0)
    a, b = kirby(rows, sent[4], 1, 1, damage=1), kirby(rows, sent[5], 4/3, 1, damage=1)
    require(a[0] == b[0] and a[1] > b[1] and a[2] > b[2], "Effet voisin ou témoin non comparable")


def priority(path, plan, rows, log, messages, raw, selected):
    first, second = plan["registered"]
    require(first != second and empty_live(messages), "Deux paquets et Live neutre requis")
    for identity, value in ((first,6), (second,3)):
        _, base = package(path,plan,identity)
        rule, = [r for r in strikes(base,KIRBY) if r.get("func") == "ATTACK"]
        require(not rule["suppress"] and attack(rule)["damage"] == value, "Conflit de champ absent")
    before = plan["before"].copy()
    suffix = "None"
    if selected:
        saved = plain(path/"priorite.json")
        require(before.pop(PRIORITIES.as_posix()) == digest(saved), "Fichier de priorité différent")
        (key, winner), = read(saved).items()
        site, values = decode(key)
        require(winner == second and values == {first:6,second:3} and site == [
                f"{KIRBY[0]}:{KIRBY[1]}:attack:0",0,"ATTACK",8.5,rule["frame_end"],
                rule["overrides"]["source_attack"],"damage"], "Priorité étrangère au conflit")
        suffix = f'Some("{winner}")'
    choice, = re.findall(r"^NRO2 choice (.+)$", raw, re.M)
    require(PRIORITIES.as_posix() not in before and "Ignoring unreadable priorities" not in raw
            and all(x in choice for x in (first,second,"ID 0 · c00 · 8.5 · damage "))
            and choice.endswith(" selected=" + suffix), "Priorité non appliquée ou retrait absent")
    jump, _, _ = kirby(rows, log["sent"][0], 1, 1, damage=0 if selected else 1, zero_start=True)
    return before, plan["registered"], jump


def empty_live(messages):
    return len(messages) == 1 and not messages[0].get("replace") and all(
        not (v["fighters"] if k == "wavedash_mechanics" else v) for k,v in messages[0]["rules"].items())


def impacts(observed, targets, lo, hi, new):
    # Find the wind-up of this same swing. A charged attempt can precede the reference.
    start = lo - 1
    while start > lo - 120 and len(observed[start]) == 1 and observed[start][0]["data"]["frame"] >= 13.99:
        start -= 1
    if len(observed[start]) != 1 or abs(observed[start][0]["data"]["frame"]-13) > .01:
        return False
    ticks = range(start,hi+1)
    if any(len(targets[t]) != 2 or len(observed[t]) != 1 for t in ticks):
        return False
    src = [observed[t][0] for t in ticks]
    if len({actor(r) for r in src}) != 1 or not any(r["data"]["hit"] for r in src):
        return False
    if [r["data"]["attacks"] for r in src[:lo-start]] != [0]+[3]*(lo-start-1):
        return False
    tracks = defaultdict(list)
    offsets = defaultdict(set)
    for t in ticks:
        for r in targets[t]:
            offsets[actor(r)].add(r["tick"]-t)
            tracks[actor(r)].append((t,r["data"]["damage"]))
    if (len({k[0] for k in tracks}) != 2 or len(tracks) != 2
            or any(timing not in ({0},{1}) for timing in offsets.values())):
        return False
    deltas = []
    for track in tracks.values():
        if [t for t,_ in track] != list(ticks) or track[0][1] != 0:
            return False
        # A CPU may be sampled after the driver's callback. Match each delta to its phase.
        deltas.append([(1 if start+1 <= t <= start+3 else 2 if lo <= t <= lo+2 else 0,round(b-a,3))
                       for (_,a),(t,b) in zip(track,track[1:]) if b != a])
    return sorted(deltas) == [[(1,4),(2,2)] if new else [(1,4)], [(2,2)]]


def mario(rows, key, new):
    # The wire uses zero-based engine frames. Fractional drift follows hitstop.
    clear = "ATTACK_CLEAR_ID"
    names = [clear,clear,"ATTACK_NEW"] if new else ["ATTACK_PHASE",clear]
    active = [r for r in rows if pair(r) == key and r["event"] in ("fighter","dispatch")
              and move(r["data"]) == MARIO and r["data"]["costume"] == 0]
    commands = [r for r in active if r["event"] == "dispatch"]
    observed = defaultdict(list)
    targets = defaultdict(list)
    # Un CPU peut porter le numéro du passage suivant. L'ordre des callbacks
    # l'associe au relevé de J1 qui le précède, avec un décalage fixe par cible.
    tick = None
    for r in rows:
        if pair(r) != key:
            tick = None
        elif r["event"] == "fighter" and r["data"]["kind"] == 0:
            if r["data"]["costume"] == 0:
                tick = r["tick"] if move(r["data"]) == MARIO else None
                if tick is not None:
                    observed[tick].append(r)
            elif tick is not None:
                targets[tick].append(r)
    count = len(names) + 1
    require(commands and len(commands) % count == 0, "Séquence de Mario absente ou tronquée")
    confirmed = False
    for start in range(0,len(commands),count):
        batch = commands[start:start+count]
        lo,hi = batch[0]["tick"],batch[-1]["tick"]
        require(9 <= hi-lo <= 120 and [c["data"]["command"] for c in batch] == names+[clear]
                and all(c["tick"] == lo for c in batch[:-1])
                and all(len(observed[t]) == 1 for t in range(lo-1,hi+1)),
                "Séquence de continuation ou de nouvelle frappe absente")
        span = [observed[t][0] for t in range(lo-1,hi+1)]
        require(len({actor(r) for r in span}) == 1
                and all(c["data"]["object"] == span[0]["data"]["object"]
                        and c["seq"] < observed[c["tick"]][0]["seq"]
                        and abs(c["data"]["frame"] - (30 if c["tick"] == hi else 21)) < .01
                        and c["data"]["frame"] == observed[c["tick"]][0]["data"]["frame"] for c in batch)
                and all(0 <= b["data"]["frame"] - a["data"]["frame"] < 1.01 for a,b in zip(span,span[1:]))
                and [r["data"]["attacks"] for r in span] == [3]+[1]*(hi-lo)+[0],
                "Masque, continuité ou source de la frappe de Mario incohérents")
        confirmed |= impacts(observed,targets,lo,hi,new)
    require(confirmed, "Deux cibles et dégâts par phase non démontrés")


def phases(path, plan, rows, log, messages, new):
    msg, = messages
    hits = strikes(msg,MARIO)
    commands = [h["inject"] for h in hits if h.get("inject")]
    clear = "ATTACK_CLEAR_ID"
    expected = [(21,clear,0),(21,clear,1),(21,"ATTACK_NEW",0)] if new else [(21,"ATTACK_PHASE",0),(21,clear,1)]
    project = read(plain(path/"modproject.json"))
    bank, = project["fighters"]["mario"]["scoped_acmd"]
    attack = bank["edits"]["acmd"]["attack_s4_s"]["hitboxes"]
    require(plan["project"] and not plan["registered"] and project["version"] == 25
            and [(h["active_start"],h["active_end"],h["damage"]) for h in attack]
            == [(15,21,4),(15,21,4),(22,30,2)] and sorted(h["id"] for h in attack[:2]) == [0,1]
            and attack[2]["id"] == 0 and attack[2]["transition"] == ("new_hit" if new else "continue")
            and [(c["frame"],c["command"],c["args"][0]["v"]) for c in commands] == expected+[(30,clear,0)]
            and [(c["args"][1]["v"],c["args"][3]["v"]) for c in commands if c["command"] != clear]
            == [(attack[2]["part"],2)]
            and sorted(h.get("hitbox_id") for h in hits if h.get("overrides",{}).get("damage")==4) == [0,1],
            "ID, Part ou phases du projet différents")
    mario(rows, pair(log["sent"][0]), new)


def jump_effect(j1, cpu, lo, end, enabled):
    def active(d):
        return d["locked"] or d["timer"] is not None or d["motion"] == SPECIAL

    jump = [r["data"] for r in j1[lo:end]]
    require(jump[0]["motion"] in JUMPS and not active(jump[0])
            and not any(active(r["data"]) for r in cpu+j1[:lo]),
            "Verrou ou compteur avant le saut ou sur le CPU")
    # Le premier relevé au sol peut précéder la libération du verrou.
    landing = j1[end]["data"]
    require(landing["timer"] is None and landing["motion"] != SPECIAL
            and not any(active(r["data"]) or r["data"]["air"] for r in j1[end+1:]),
            "Effet persistant ou nouveau saut après l’atterrissage")
    if not enabled:
        require(not active(landing) and not any(active(d) for d in jump)
                and any(d["motion"] in JUMPS and d["frame"] >= 7 for d in jump),
                "Saut sans paquet différent du témoin")
        return

    # Le verrou couvre le saut et la chute normale. Seul le compteur est limité à fall_special.
    require(all(d["locked"] for d in jump[1:]), "Verrou interrompu avant l’atterrissage")
    timed = [i for i,d in enumerate(jump) if d["timer"] is not None]
    require(timed and timed == list(range(timed[0], timed[-1]+1)), "Compteur absent ou interrompu")
    timer = {}
    for i in timed:
        d = jump[i]
        tick = j1[lo+i]["tick"]
        require(d["motion"] == SPECIAL and timer.setdefault(tick,d["timer"]) == d["timer"],
                "Compteur hors chute spéciale ou ambigu")
    require(list(timer.values()) == list(range(8,0,-1)) and max(timer)-min(timer) == 7
            and any(d["motion"] == FALL for d in jump[timed[-1]+1:]),
            "Huit passages et retour à la chute normale non démontrés")


def fireball(rows, log, enabled):
    key = pair(log["sent"][0])
    active = [r for r in rows if pair(r) == key and r["event"] == "fighter"]
    j1 = [r for r in active if r["data"]["costume"] == 1]
    cpu = [r for r in active if r["data"]["costume"] == 0]
    require(len(j1) + len(cpu) == len(active) and all(r["data"]["kind"] == 0
            and not r["data"]["attacks"] for r in active) and len({r["data"]["object"] for r in active}) == 2
            and all(len({r["data"]["object"] for r in side}) == 1 for side in (j1,cpu)),
            "Deux Mario de costumes distincts requis")
    indices = {r["seq"]:i for i,r in enumerate(j1)}
    lo,at,end = (indices[log[k]] for k in ("jump","shot","last"))
    air_end = next((i for i in range(lo,at) if not j1[i]["data"]["air"]), lo)
    start = j1[at]["tick"]
    jump = j1[lo:air_end]
    require(air_end-lo >= 9 and at-air_end >= 10 and j1[lo]["data"]["status"] == 11
            and j1[lo]["data"]["frame"] == 0 and len({actor(r) for r in jump}) == 1
            and j1[end]["tick"] >= start+135 and all(0 <= b["tick"]-a["tick"] <= 1
            for a,b in zip(j1,j1[1:])), "Saut ou suivi de J1 incomplet")
    jump_effect(j1,cpu,lo,air_end,enabled)
    shot = series(j1, FIRE, 1)
    require(shot and shot == j1[at:at+len(shot)] and len(shot) >= 17 and shot[0]["data"]["frame"] <= 1
            and shot[-1]["data"]["frame"] >= 17 and not any(r["data"]["air"] for r in shot),
            "Tir au sol non conforme")
    window = [r for r in cpu if start-10 <= r["tick"] <= start+130]
    require(window and window[0]["tick"] <= start-8 and window[-1]["tick"] >= start+128
            and all(0 <= b["tick"]-a["tick"] <= 2 for a,b in zip(window,window[1:]))
            and not any(r["data"]["shield"] or (r["tick"] <= start and r["data"]["damage"]) for r in window),
            "Suivi de la cible insuffisant")
    changes = [(b["tick"]-start,b["data"]["damage"]-a["data"]["damage"])
               for a,b in zip(window,window[1:]) if b["data"]["damage"] != a["data"]["damage"]]
    prior = [r for r in window if r["seq"] < shot[0]["seq"]]
    require(prior and abs(start-prior[-1]["tick"]) <= 2, "Mario absent au départ du tir")
    gap = prior[-1]["data"]["x"] - shot[0]["data"]["x"]
    require(26 <= gap <= 58 and abs(gap-log["gap"]) < .01 and (not changes if enabled else
            len(changes)==1 and 12 <= changes[0][0] <= 100 and abs(changes[0][1]-6) < .001),
            "Distance ou effet du projectile non établi")
    return gap


def restart(path, plan, rows, log, messages, raw, index):
    before = plan["before"]
    require(empty_live(messages) and len(plan["registered"]) == 1-index, "Composition hybride incorrecte")
    session, answer = read(plain(path/"session.json")), read(plain(path/"observation.json"))
    console = plain(path/"console-ryujinx.log")
    require(session["index"] == index and session["run"] == log["run"] == answer["run"]
            and answer["menu"] is True and answer["toward"] is True
            and session["exit"] in (0,0xc0000374) and all(session["files"][saved] == digest(plain(path/file))
            for saved,file in (("pilot/finish.json","finish.json"), ("observation.json","observation.json"),
                               (console.name,console.name))), "Retour menu ou archive de lancement non lié")
    boot = console.read_text("utf-8-sig",errors="replace")
    require("[skyline_main] text:" in boot and sum("[PluginManager] Running `main` for " in line
            and line.strip().endswith("/lib_effect_viewer.nro") for line in boot.splitlines()) == 1,
            "Démarrage du Live absent")
    if index == 0:
        root, doc = package(path,plan,plan["registered"][0])
        resource = "fighter/mario/param/vl.prc"
        require(doc["scripts"] and doc["files"] == {resource:before[root+resource]}
                and "NRO2 published hits/cancels/recovery/spawns=(0, 0, 8, 0)" in raw,
                "Script, ressource ou récupération hybride absents")
        before = {k:v for k,v in before.items() if not k.startswith(root)}
    else:
        require("NRO2 Live without autonomous rules" in raw, "Retour sans paquet non constaté")
    return before, session["d1"], digest(console), fireball(rows,log,index==0)


def verify_scenario(folder, key, sources, names, trials, build):
    action = {"C09":MARTH, "C13":PLANT, "C10":MARIO, "BSD-D":FIRE}.get(key,KIRBY)
    count = 2 if key in {"C05","C10","BSD-D"} else 1
    require(len(trials) == len(names) == len(sources) == count
            and len({p["config"]["run"] for p,_ in trials}) == count
            and len({p["before"][LIVE.as_posix()] for p,_ in trials}) == 1,
            "Séances absentes, réutilisées ou Live différent")
    evidence = {digest(p) for p in sources}
    results = []
    for index,(name,(plan,rows)) in enumerate(zip(names,trials)):
        path = folder/name
        config,script = plan["config"],plan["script"]
        require(plan["mode"] == "live" and move(config) == action and config["stride"] == 1
                and config["build"] == build and script and script["repeat"] == 1 and len(script["sessions"]) == 1
                and any(r["event"] == "restored" for r in rows), "Scénario Live ou restauration manquants")
        file = plain(path/"client.json")
        log = read(file)
        require(digest(file) in evidence and log["run"] == config["run"], "Source hors séance")
        evidence.remove(digest(file))
        messages = [s["message"] for s in script["sessions"][0]]
        raw = plain(path/"diag.txt").read_text("utf-8-sig")
        if key in {"C09","C13"}:
            conflict(plan,log,messages,raw)
            if key == "C13":
                plant(plan,messages)
            else:
                require(not any(strikes(m,MARTH) for m in messages), "Vitesse fournie directement en Live")
                rates = []
                for identity in plan["registered"]:
                    _, base = package(path,plan,identity)
                    for rule in strikes(base,MARTH):
                        if rule.get("category") in (9,29):
                            inj = rule["inject"]
                            require(rule["category"] == 29 and inj["command"] == "MotionModule::set_rate",
                                    "Vitesse installée ambiguë")
                            rates.append((inj["frame"],round(inj["args"][0]["v"],5)))
                require(sorted(rates) == RATES, "Profil de Marth absent des paquets installés")
                for entry in log["sent"]:
                    marth(rows,entry)
            continue
        require(all(s["result"] == "installed" for s in log["sent"]), "Installation incomplète")
        if key in A5:
            composition(path,plan,rows,log,messages)
            if key == "C15":
                report = plain(folder/"editor-tests.txt").read_text("utf-8-sig").splitlines()
                require(report.count(f"test {HYBRID_TEST} ... ok") == 1, "Refus du remplacement hybride non testé")
        elif key == "C05":
            results.append(priority(path,plan,rows,log,messages,raw,index==0))
        elif key == "C10":
            phases(path,plan,rows,log,messages,index==1)
        elif key == "BSD-D":
            results.append(restart(path,plan,rows,log,messages,raw,index))
    if key == "C05":
        require(results[0] == results[1], "Ordre, paquets ou saut modifiés avec la priorité")
    if key == "C10":
        require(trials[0][0]["project"] != trials[1][0]["project"], "Même projet pour les deux phases")
    if key == "BSD-D":
        a,b = results
        require(a[:2] == b[:2] and a[2] != b[2] and abs(a[3]-b[3]) <= 4,
                "Inventaires, redémarrages ou distances non comparables")
