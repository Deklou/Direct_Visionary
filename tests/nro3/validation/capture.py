"""Read the opt-in training stream. Never infer a strike from a dispatch or flag."""
from collections import Counter, defaultdict
from hashlib import sha256
import json
import math
from pathlib import Path
import re


def require(ok, message):
    if not ok:
        raise ValueError(message)


def unique(items):
    result = dict(items)
    require(len(items) == len(result), "Clé JSON répétée")
    return result


def decode(raw):
    value = json.loads(raw, object_pairs_hook=unique)
    json.dumps(value, allow_nan=False)
    return value


def read(path):
    return decode(Path(path).read_bytes())


def digest(path):
    h = sha256()
    with Path(path).open("rb") as src:
        for chunk in iter(lambda: src.read(1048576), b""):
            h.update(chunk)
    return h.hexdigest()


def natural(n):
    return type(n) is int and n >= 0


def validate(config):
    require(set(config) == {"run", "build", "kind", "motion", "ticks", "stride", "bones"}
            and re.fullmatch("[0-9a-f]{32}", config["run"])
            and re.fullmatch("[0-9a-f]{40}", config["build"]), "Identité de capture invalide")
    t, s, bones = config["ticks"], config["stride"], config["bones"]
    require(natural(t) and natural(s) and 60 <= t <= 288000 and t % 60 == 0
            and s in (1, 60) and t // s <= 10800, "Durée ou cadence invalide")
    require(natural(config["kind"]) and config["kind"] < 128 and isinstance(bones, list)
            and len(bones) == len(set(bones)) <= 8
            and all(natural(v) and 0 < v < 2**40 for v in [config["motion"], *bones]),
            "Filtre de combattant invalide")


def pair(row):
    return row["client"], row["generation"]


TRANSITIONS = {"received": (None,), "prepared": ("received",),
               "superseded": ("received", "prepared"), "installed": ("prepared",),
               "refused": ("received", "prepared")}


def check_sample(d):
    require(all(natural(d[k]) for k in ("object", "serial", "motion", "kind", "costume", "attacks"))
            and d["serial"] > 0 and d["attacks"] <= 255 and type(d["status"]) is int
            and all(type(d[k]) is bool for k in ("hit", "shield", "locked", "stopped", "air"))
            and all(type(d[k]) in (int, float) and math.isfinite(d[k])
                    for k in ("frame", "damage", "x", "speed", "rate"))
            and (d["timer"] is None or natural(d["timer"])), "Données natives incomplètes")
    if d["parts"] is not None:
        for bone, index, state in d["parts"]:
            require(all(natural(v) for v in (bone, index, state)), "Os invalide")


def parse(raw, config, live):
    validate(config)
    lines = raw.splitlines()
    require([s for s in lines if s.startswith("build=")] == ["build=nro3-" + config["build"]],
            "Journal d’un autre build ou de plusieurs sessions")
    empty = lines.count("NRO2 Live without autonomous rules")
    published = sum(s.startswith("NRO2 published ") for s in lines)
    require(sum(s.startswith("NRO2 owner=") for s in lines) == 1 and published + empty == 1
            and (not empty or (live and not any(s.startswith(("NRO2 registered ", "NRO2 refused",
                                                       "Visionary mod:")) for s in lines))),
            "Propriétaire ou publication de base non confirmé")
    active = (0, 0)
    states, actors, latest = {}, {}, {}
    samples, seq, tick, clock, cost = 0, 0, 0, 0, 0
    events, checkpoints = [], []
    for line in lines:
        if not line.startswith("V75 "):
            continue
        row = decode(line[4:])
        name, d = row["event"], row["data"]
        seq += 1
        require(row["run"] == config["run"] and natural(row["seq"]) and row["seq"] == seq
                and natural(row["tick"]) and tick <= row["tick"] <= config["ticks"]
                and natural(row["time"]) and row["time"] >= clock
                and all(map(natural, pair(row))), f"Capture mélangée, désordonnée ou trouée à {seq}")
        tick, clock = row["tick"], row["time"]
        if seq == 1:
            require(name == "start" and tick == 0 and d["game"] == "13.0.5"
                    and d["disabled"] == "acmd" and d["live"] is live and d["config"] == config,
                    "Profil, jeu, mode ou session incompatible")
        elif name in TRANSITIONS or name == "restored":
            key = pair(d)
            require(live and all(map(natural, key)) and type(d["partial"]) is bool
                    and (not d["partial"] or name == "installed"), "Événement Live invalide")
            if name == "restored":
                require(key == (0, 0) and active != key, "Base non restaurée")
                active = key
            else:
                require(min(key) > 0 and states.get(key) in TRANSITIONS[name],
                        f"Transition impossible {key} {name}")
                client, generation = key
                if name == "received":
                    require(generation > latest.get(client, 0), "Ancienne génération rejouée")
                    latest[client] = generation
                if name == "installed":
                    require(active[0] in (0, client) and generation > active[1],
                            "Installation périmée ou restauration manquante")
                    active = key
                states[key] = name
        elif name == "fighter":
            check_sample(d)
            identity = (d["object"], d["kind"], d["costume"])
            require(actors.setdefault(d["serial"], identity) == identity
                    and tick % config["stride"] == 0, "Objet ambigu ou cadence incohérente")
            samples += 1
        elif name == "dispatch":
            require(d["kind"] == config["kind"] and d["motion"] == config["motion"]
                    and config["stride"] == 1 and natural(d["object"]) and natural(d["site"])
                    and natural(d["category"]) and natural(d["costume"])
                    and type(d["frame"]) in (int, float), "Commande hors filtre")
        elif name in ("checkpoint", "end"):
            require(natural(d["lost"]) and d["lost"] == 0 and natural(d["samples"])
                    and d["samples"] == samples and natural(d["cost_ticks"]) and d["cost_ticks"] >= cost,
                    "Échantillons perdus ou compteurs incohérents")
            cost = d["cost_ticks"]
            checkpoints.append((tick, name))
        else:
            raise ValueError(f"Événement inattendu {name}")
        require(pair(row) == active, "L’état actif ne correspond pas à l’installation")
        events.append(row)
    expected = [(n, "checkpoint") for n in range(600, config["ticks"], 600)]
    require(checkpoints == expected + [(config["ticks"], "end")] and events[-1]["event"] == "end"
            and samples > 0, "Capture vide, incomplète ou interrompue")
    return events


def describe(rows):
    counts = Counter(r["event"] for r in rows)
    objects, previous = {}, {}
    for row in rows:
        if row["event"] != "fighter":
            continue
        d = row["data"]
        key = d["serial"]
        entry = objects.setdefault(key, dict(serial=key, object=d["object"], kind=d["kind"],
                                             costume=d["costume"], hit=False, shield=False, rises=0))
        entry["hit"] |= d["hit"]
        entry["shield"] |= d["shield"]
        old = previous.get(key)
        if old and pair(old) == pair(row) and row["tick"] == old["tick"] + 1:
            entry["rises"] += int(d["damage"] > old["data"]["damage"])
        previous[key] = row
    return dict(events=dict(counts), actors=list(objects.values()))


FIELDS = {"attacks", "hit", "shield", "damage", "speed", "stopped", "locked", "timer", "status",
          "air", "rate", "whole", "stall", "whiff"}


def matches(d, field, wanted):
    if field.startswith("bone:"):
        parts = [state for bone, _, state in d["parts"] or [] if str(bone) == field[5:]]
        require(len(parts) == 1, "Os manquant ou ambigu")
        actual = parts[0]
    else:
        require(field in FIELDS, "Champ natif inconnu")
        actual = d[field]
    if field in {"speed", "damage", "rate"}:
        return type(wanted) in (float, int) and math.isclose(wanted, actual, abs_tol=0.001)
    return type(wanted) is type(actual) and wanted == actual


def window(rows, config, key, case):
    """Compare every complete occurrence. Never assemble frames from different moves."""
    require(config["stride"] == 1, "La mesure espacée ne valide pas un coup")
    expected = case["frames"]
    frames = sorted(int(f) for f in expected)
    require(len(frames) >= 2 and frames[0] > 0 and frames == list(range(frames[0], frames[-1]+1))
            and all(expected[str(f)] for f in frames), "Fenêtre témoin incomplète")
    controls = case["control"]
    require(controls and all(natural(f) and str(f) in expected for f in controls)
            and any(f not in controls for f in frames), "Témoin indépendant manquant")
    require(any(k in expected[str(c)] and expected[str(c)][k] != v
                for c in controls for f in frames if f not in controls
                for k,v in expected[str(f)].items()), "Témoin sans contraste")
    targets = [(t["kind"], t["costume"]) for t in case.get("targets", [])]
    require(len(targets) == len(set(targets)), "Cible répétée")
    want = (config["kind"], case["costume"], config["motion"])
    actions, current, other, commands = [], [], defaultdict(list), defaultdict(list)
    for row in rows:
        d, tick = row["data"], row["tick"]
        if row["event"] == "dispatch" and pair(row) == key:
            commands[(tick, d["object"])].append(d)
        if row["event"] != "fighter":
            continue
        if (d["kind"], d["costume"]) != want[:2]:
            if pair(row) == key:
                other[tick].append(d)
            continue
        if current:
            last = current[-1]
            if (tick != last["tick"] + 1 or d["serial"] != last["data"]["serial"]
                    or d["frame"] < last["data"]["frame"] or d["motion"] != want[2] or pair(row) != key):
                actions.append(current)
                current = []
        if d["motion"] == want[2] and pair(row) == key:
            current.append(row)
    if current:
        actions.append(current)
    results = []
    for action in actions:
        span = [r for r in action if frames[0] <= math.floor(r["data"]["frame"]) + 1 <= frames[-1]]
        if not span:
            continue
        seen = set()
        dispatches = []
        for row in span:
            d = row["data"]
            f = math.floor(d["frame"]) + 1
            seen.add(f)
            for field, value in expected[str(f)].items():
                require(matches(d, field, value), f"Résultat inattendu F{f} {field}")
            for cmd in commands[row["tick"], d["object"]]:
                require((cmd["kind"], cmd["costume"], cmd["motion"]) == want, "Commande ambiguë")
                dispatches.append([cmd["category"], cmd["command"]])
        require(seen == set(frames), "Action interrompue, cible ambiguë ou frame absente")
        if "commands" in case:
            require(dispatches == case["commands"], "Exécution absente, dupliquée ou inattendue")
        changes = []
        for target in case.get("targets", []):
            samples = []
            for row in span:
                match = [d for d in other[row["tick"]]
                         if (d["kind"], d["costume"]) == (target["kind"], target["costume"])]
                require(len(match) == 1, "Cible absente ou ambiguë")
                samples.append(match[0])
            require(len({s["serial"] for s in samples}) == 1, "Cible réapparue")
            deltas = [round(b["damage"] - a["damage"], 3) for a,b in zip(samples, samples[1:])
                      if a["damage"] != b["damage"]]
            require(deltas == target["deltas"], "Variation des dégâts différente du témoin")
            changes.append(deltas)
        results.append((dispatches, changes))
    require(results, "Aucune occurrence complète du mouvement")
    return results


def assess(rows, plan):
    config = plan["config"]
    require(plan["checks"], "Aucun résultat attendu défini avant la capture")
    installs = [r for r in rows if r["event"] == "installed"]
    require(all(not r["data"]["partial"] for r in installs) or plan.get("partial") is True,
            "Installation partielle inattendue")
    resolved = {pair(r["data"]) for r in rows if r["event"] in ("refused","installed","superseded")}
    require(all(pair(r["data"]) in resolved for r in rows if r["event"] == "received"),
            "Publication non résolue")
    result = []
    for case in plan["checks"]:
        index = case["install"] if plan["mode"] == "live" else 0
        require(natural(index) and index <= len(installs), "Installation attendue absente")
        if index:
            key = pair(installs[index-1])
            start = installs[index-1]["seq"]
        else:
            key, start = (0, 0), 0
        if case.get("restored"):
            require(index > 0, "Restauration sans installation préalable")
            restore = next((r for r in rows[start:] if r["event"] in ("restored", "installed")), None)
            require(restore and restore["event"] == "restored", "Restauration absente")
            key, start = (0, 0), restore["seq"]
        end = next((r["seq"]-1 for r in rows[start:] if r["event"] in ("installed", "restored")), len(rows))
        result.append(window(rows[start:end], config, key, case))
    return result


def compare(left, right):
    live, first = left
    solo, second = right
    require(live["mode"] == "live" and solo["mode"] == "standalone"
            and live["config"]["run"] != solo["config"]["run"]
            and all(live["config"][k] == solo["config"][k] for k in ("kind","motion","bones","build"))
            and live["checks"] == solo["checks"] and live["checks"]
            and live["project"] == solo["project"] and re.fullmatch("[a-f0-9]{64}", live["project"])
            and all(c["install"] and not c.get("restored") for c in live["checks"]),
            "Paire de projets, de scénarios ou de builds incompatible")
    for a, b in zip(assess(first, live), assess(second, solo)):
        require(all(item == a[0] for item in a + b), "Différence observable entre les deux voies")
