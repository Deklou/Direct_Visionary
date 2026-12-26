"""Minimum content of the evidence. Human observations still require review."""
import math
import re
from collections import Counter

from pathlib import Path
from campaign import PLUGINS, PRIORITIES, plain
from capture import digest, natural, pair, read, require
from scenarios import SCENARIOS, verify_scenario

SHARED = "app::standalone_runtime::shared_export::"
EXPORT_TESTS = "app::standalone_runtime::tests::"
HOST = {
    "G08": (SHARED+"hors_jeu_g08_identite_et_ecriture_interrompue",
            SHARED+"hors_jeu_g08_meme_identite_et_refus_etranger",
            "mod_export::tests::hors_jeu_g08_ressource_suivante_absente",
            SHARED+"interruptions::hors_jeu_g08_reprise_entre_les_ecritures",
            SHARED+"interruptions::hors_jeu_g08_journal_ou_destination_modifiee",
            SHARED+"interruptions::hors_jeu_g08_arret_du_processus",
            "emulator::hors_jeu_g08_deploiement_avant_renommage"),
    "G10": ("nro3::session::disponibles::hors_jeu_g10_refus_sans_perdre_la_generation",),
    "G11": (EXPORT_TESTS+"hors_jeu_g11_versions_et_second_chargement",
            "mod_project::tests::hors_jeu_g11_migration_non_vide_et_idempotente",
            "hors_jeu_g11_contrats_des_paquets",
            "game_link::tests::hors_jeu_g11_changements_de_moteur",
            "app::standalone_runtime::installation::packages::hors_jeu_g11_contrats_editeur"),
    "C14": (EXPORT_TESTS+"hors_jeu_c14_historique_avec_et_sans_proprietaire",
            EXPORT_TESTS+"hors_jeu_c14_banques_et_historique_inactif"),
}
RUNTIME = {"C07", "C08", "C21", "C22", "C24", "G07"}
THIRD_PARTY = {"libarcropolis.nro", "libsmashline_plugin.nro", "libnro_hook.nro"}


def host_results(path, key, build, tree):
    lines = path.read_text("utf-8-sig").splitlines()
    headers = [x for x in lines if x.startswith("Tests sur copie temporaire ")]
    require(headers == [f"Tests sur copie temporaire {build} {tree}"]
            and lines[0] == headers[0] and not any("FAILED" in x or "variante" in x.lower() or "simulation de sauvegarde" in x.lower()
                        for x in lines), "Essai hors jeu absent, expérimental ou d’un autre arbre")
    expected = ("hors_jeu_c04_trois_contributions_exactes",) if key == "C04" else HOST[key]
    for test in expected:
        pattern = re.compile(r"test " + re.escape(test) + r" \.\.\. (.*)")
        require([m[1] for x in lines if (m := pattern.fullmatch(x))] == ["ok"],
                f"Témoin hors jeu absent, ambigu ou en échec • {test}")


def results(rows):
    return [r for r in rows if r["event"] in ("installed", "restored", "refused", "superseded")]


def silence(rows, log, raw):
    idle = log["idle"]
    start, stop = idle["installed"], idle["restored"]
    require(natural(start) and natural(stop) and 0 < start < stop < len(rows),
            "Bornes de silence invalides")
    events = results(rows[start-1:stop])
    require([e["event"] for e in events] == ["installed", "restored"]
            and [e["seq"] for e in events] == [start, stop]
            and not events[0]["data"]["partial"] and events[0]["client"] == idle["client"]
            and pair(events[1]) == (0, 0), "Cycle du client silencieux incomplet")
    begin, end = events
    received, = [r for r in rows[:start] if r["event"] == "received" and pair(r["data"]) == pair(begin)]
    delay = end["time"] - received["data"].get("worker_time",received["time"])
    require(natural(idle["bytes_sent"]) and not idle["bytes_sent"] and idle["open_until_eof"] is True
            and idle["elapsed_ms"] >= 20_000 and delay >= 19_200_000 * 20
            and not any(r["event"] in ("received","prepared") for r in rows[start:stop])
            and any(r["event"] == "fighter" and pair(r) == (0,0) for r in rows[stop:]),
            "Silence sur socket ouverte ou retour effectif à la base absent")
    marker = "NRO2 Live timeout or oversized frame"
    applied = f"NRO2 Live applied {begin['client']}/{begin['generation']}"
    require(raw.count(marker) == 1 and raw.count(applied+"\n") == 1
            and 0 <= raw.index(applied) < raw.index(marker)
            and "NRO2 Live restored base" in raw.split(marker)[1]
            and "client disconnected" not in raw.split(applied+"\n")[1].split(marker)[0],
            "Expiration absente ou déconnexion explicite")


def editor_updates(span, client):
    """Delivery keeps just one prepared update between publications."""
    received = pending = None
    active = (0, 0)
    latest, replaced = 0, []
    for row in span:
        event = row["event"]
        if event == "received":
            key = pair(row["data"])
            require(received is None and key[0] == client and key[1] > latest,
                    "Réception d’un autre client ou ordre des mises à jour incohérent")
            received, latest = key, key[1]
        elif event == "prepared":
            require(pair(row["data"]) == received, "Mise à jour préparée sans réception correspondante")
            if pending is not None:
                replaced.append((pending[1], received[1]))
            pending, received = received, None
        elif event == "installed":
            require(pair(row) == pending, "Installation sans préparation ou mise à jour périmée")
            active, pending = pending, None
        elif event in ("fighter", "dispatch"):
            require(pair(row) == active, "Projet observé sans installation correspondante")
    require(received is None and pending is None, "Mise à jour sans suite à la fermeture")
    return replaced


def reopen(plan, rows, log):
    ops = log["opens"]
    require(len(ops) == 2 and len({x["pid"] for x in ops}) == 2 and ops[0]["game"] == ops[1]["game"]
            and type(ops[0]["exit"]) is int and ops[0]["exit"] != 0 and ops[0]["forced"] is True
            and type(ops[1]["exit"]) is int and ops[1]["exit"] == 0 and ops[1]["forced"] is False
            and ops[0]["sha"] == ops[1]["sha"] and re.fullmatch("[0-9a-f]{64}", ops[0]["sha"])
            and plan["project"] and all(o["project"] == plan["project"] for o in ops)
            and all(re.fullmatch(r"127\.0\.0\.1:[1-9][0-9]{0,4}", o["peer"])
                    and int(o["peer"].split(":")[1]) < 65536 and o["port"] == 7878 for o in ops),
            "Relance après arrêt forcé du même éditeur et du projet non établie")
    previous, clients = 0, set()
    for entry in ops:
        start, cue, end, after = (entry[k] for k in ("start","cue","restored","after"))
        require(all(natural(n) and n > 0 for n in (start, cue, end, after, entry["pid"], entry["game"]))
                and previous <= start < cue < end < after <= len(rows) and entry["pid"] != entry["game"],
                "Chronologie de l’éditeur invalide")
        span = rows[start:end]
        events = results(span)
        require(len(events) >= 2 and events[-1]["event"] == "restored" and events[-1]["seq"] == end
                and all(r["event"] == "installed" and not r["data"]["partial"] for r in events[:-1])
                and pair(rows[start-1]) == (0,0) and pair(rows[cue-1]) == pair(events[-2]),
                "Cycle installation et restauration incomplet")
        client, first = pair(events[0])
        require(first == 1 and client > 0 and entry.get("client", client) == client,
                "Client ou première installation incohérente")
        editor_updates(span, client)
        require(pair(events[-1]) == (0,0) and any(
                r["event"] == "fighter" and pair(r) == (0,0) for r in rows[end:after]),
                "Retour au jeu de base non observé")
        clients.add(client)
        previous = after
    require(len(clients) == 2 and sum(e["event"]=="restored" for e in results(rows)) == 2
            and all(any(o["start"] < e["seq"] <= o["restored"] for o in ops)
                    for e in rows if e["event"] in ("received","prepared","installed","restored","refused","superseded")),
            "Client réutilisé ou événement hors des deux ouvertures")


def replacement(plan, rows, log):
    load = log["reopened"]
    ident = load["id"]
    require(plan["project"] and load["project"] == plan["project"] and ident in plan["registered"]
            and load["sidecar"] == ident == load["installed_id"]
            and re.fullmatch("[0-9a-f]{32}", ident), "Réouverture de la même identité absente")
    trials = log["comparison"]
    require([t["replace"] for t in trials] == [None,ident], "Superposition ou remplacement absent")
    last = 0
    for entry in trials:
        start, stop = entry["installed"], entry["end"]
        require(natural(start) and natural(stop) and last < start < stop <= len(rows),
                "Passages du projet confondus")
        installed = rows[start-1]
        span = rows[start:stop]
        require(installed["event"] == "installed" and not installed["data"]["partial"]
                and pair(installed) == pair(entry) and not results(span), "Génération ambiguë")
        actual = Counter((r["data"]["command"],r["data"]["site"]) for r in span if r["event"]=="dispatch")
        expected = Counter(tuple(x) for x in load["commands"])
        require(expected and actual == expected and any(k[0]=="ATTACK" for k in actual),
                "Événement absent ou en double")
        attackers = {r["data"]["object"] for r in span if r["event"] == "dispatch"}
        targets = {r["data"]["object"] for r in span if r["event"] == "fighter"
                   and r["data"]["serial"] == entry["target"]}
        require(len(attackers) == len(targets) == 1 and attackers.isdisjoint(targets)
                and all(pair(r) == pair(installed) for r in span if r["event"] in ("fighter", "dispatch")),
                "Attaquant, cible ou génération ambigus")
        life = [r["data"]["damage"] for r in span
                if r["event"]=="fighter" and r["data"]["serial"] == entry["target"]]
        changes = [round(y-x,4) for x,y in zip(life,life[1:]) if x != y]
        require(changes == load["deltas"] and changes and min(changes)>0, "Impacts absents ou répétés")
        last = stop


def priority(folder, names, trials, sources):
    require(len(trials) >= 2, "Deux lancements sont nécessaires")
    key = PRIORITIES.as_posix()
    samples = []
    for name,(plan,rows) in zip(names,trials):
        ids = plan["registered"]
        require(len(set(ids)) >= 2 and key in plan["before"] and plan["before"][key]
                and any(r["event"]=="fighter" for r in rows), "Priorité ou paquets absents")
        path = plain(folder/name/"client.json")
        require(any(digest(path)==digest(p) for p in sources), "Source de redémarrage étrangère")
        client = read(path)
        selected = client["priority"]
        require(client["run"] == plan["config"]["run"] and selected["sha"] == plan["before"][key]
                and selected["applied"] in ids and selected["key"] and selected["expected_delta"] > 0,
                "Choix de priorité non établi")
        saved = plain(folder/name/"priorite.json")
        raw = plain(folder/name/"diag.txt").read_text("utf-8-sig")
        choices = re.findall(r"^NRO2 choice (.+)$", raw, re.M)
        require(digest(saved) == selected["sha"] and read(saved) == {selected["key"]: selected["applied"]}
                and len(choices) == 1 and choices[0].endswith(f' selected=Some("{selected["applied"]}")')
                and "Ignoring unreadable priorities" not in raw,
                "Fichier de priorité ou choix effectif absent")
        life = [r["data"]["damage"] for r in rows
                if r["event"]=="fighter" and r["data"]["serial"] == selected["target"]]
        require([round(b-a,4) for a,b in zip(life,life[1:]) if b!=a] == [selected["expected_delta"]],
                "Dégâts du gagnant absents ou différents")
        samples.append((plan["mode"],ids,plan["before"],selected["key"],selected["applied"],selected["expected_delta"]))
    require(all(x == samples[0] for x in samples), "Paquets, ordre, choix ou effet différents")


def medium(path):
    with path.open("rb") as stream:
        header = stream.read(16)
    if header.startswith((b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"BM")):
        return "still"
    if header[4:8] == b"ftyp" or header.startswith(b"\x1aE\xdf\xa3") or header[8:12] == b"AVI ":
        return "video"
    raise ValueError("Format du témoin visuel non reconnu")


def native(folder, sources):
    """External footage annotated by a reviewer. An isolated still cannot establish speed."""
    require(len(sources) == 1, "Témoin sans Visionary absent ou ambigu")
    proof = read(sources[0])
    require(proof["game"] == "13.0.5" and proof["visionary"] is False
            and proof["move"].strip() and proof["reviewer"].strip(), "Contexte de référence absent")
    samples = proof["samples"]
    require(len(samples) >= 2, "Mesure du mouvement absente")
    formats = {}
    for item in samples:
        name = item["source"]
        require(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*",name)
                and digest(plain(folder/name)) == item["sha256"]
                and natural(item["index"]) and natural(item["tick"])
                and type(item["frame"]) in (int,float) and item["frame"] >= 0,
                "Image de référence ou position non justifiée")
        formats[name] = medium(folder/name)
    for left,right in zip(samples,samples[1:]):
        if left["sha256"] == right["sha256"]:
            require(left["index"] < right["index"]
                    and formats[left["source"]] == "video",
                    "Une image fixe a été utilisée deux fois")
        ticks = right["tick"]-left["tick"]
        rate = proof["expected_rate"]
        require(type(rate) in (float,int) and rate > 0 and ticks > 0
                and math.isclose((right["frame"]-left["frame"])/ticks, rate, abs_tol=0.0001),
                "Progression native non établie sur la fenêtre indiquée")


def mixed(rows, raw, expected):
    """Match a trait and a native decision to the next sample of its actual fighter."""
    kind, motion, target, destination = expected["cancel"]
    seen, key, written = 0, None, False
    pending, verified = {}, []
    for line in raw.splitlines():
        if line.startswith("V75 "):
            row = rows[seen]
            seen += 1
            if row["event"] in ("restored", "installed"):
                key = pair(row) if row["event"] == "installed" and row["data"]["partial"] else None
                pending.clear()
                if not pair(row)[0]:
                    written = False
            if row["event"] == "fighter":
                d = row["data"]
                origin = pending.pop(d["object"], None)
                if origin is None or not written or not key or pair(row) != key:
                    continue
                prev = origin["data"]
                if (d["status"] == destination and row["tick"] == origin["tick"] + 1
                        and all(d[k] == prev[k] for k in ("kind", "serial", "costume"))):
                    verified.append((origin, row))
            continue
        write = re.fullmatch(r"TRAITS (\w+) (\w+) \+0x[0-9a-f]+: (.+) -> (.+)", line)
        if write and [write[1], write[2]] == expected["trait"][:2]:
            pending.clear()
            written = write[4] == expected["trait"][2] and write[3] != write[4]
        if line.startswith("TRAITS table snapshot:") and not re.search(
                r" restored=0 back_to_base=0 changed_elsewhere=0 skipped=0$", line):
            written = False
            pending.clear()
        if not (key and written and line.startswith("CANCEL target=")):
            continue
        fields = re.findall(r"(\w+)=([^ ]+)", line)
        data = dict(fields)
        if (len(data) != len(fields) or data["native"] != "true" or data["target"] != target
                or int(data["kind"]) != kind or int(data["motion"], 0) != motion):
            continue
        status, after = int(data["status"]), int(data["after"])
        if status == destination:
            continue
        recent = [r for r in rows[max(0, seen-8):seen] if r["event"] == "fighter" and pair(r) == key]
        candidates = {(d["object"], d["serial"]): r for r in recent for d in [r["data"]]
                      if (d["kind"], d["motion"], d["status"]) == (kind, motion, status)}
        if len(candidates) != 1:
            continue
        origin, = candidates.values()
        d = origin["data"]
        # The callback samples the fighter before the native helper can queue a status.
        if after != destination and not (
                after == status and int(data.get("queue", -1)) == destination
                and data.get("term") == data.get("granted") == "true" and origin is recent[-1]
                and data["air"] == str(d["air"]).lower() and abs(float(data["frame"])-d["frame"]) <= .005):
            continue
        pending[d["object"]] = origin
    require(seen == len(rows) and verified, "Trait et transition native sous conflit non démontrés")
    return verified


def specific(folder, key, sources, names, trials, build):
    if key in SCENARIOS:
        return verify_scenario(folder,key,sources,names,trials,build)
    if key == "C01":
        require(not names, "Un témoin natif ne peut pas provenir de la capture Visionary")
        return native(folder,sources)
    if key == "C04":
        tree = read(plain(folder/"editor-build.json"))["tree"]
        reports = [p for p in sources if p.suffix.lower() == ".txt"
                   and p.read_text("utf-8-sig").startswith("Tests sur copie temporaire ")]
        require(len(reports) == 1, "Preuve distincte des trois contributions indépendantes absente")
        host_results(reports[0],key,build,tree)
        return
    if key in HOST:
        tree = read(plain(folder/"editor-build.json"))["tree"]
        for path in sources:
            host_results(path,key,build,tree)
        return
    if key not in RUNTIME:
        return
    require(names and len(names) == len(trials) and all(rows for _,rows in trials)
            and all(plan["config"]["build"] == build for plan,_ in trials)
            and len({plan["config"]["run"] for plan,_ in trials}) == len(names),
            "Preuves distinctes du candidat absentes")
    require(len({digest(p) for p in sources}) == len(names) == len(sources),
            "Sources de sessions manquantes ou réutilisées")
    if key == "C22":
        priority(folder,names,trials,sources)
        return
    for name,(plan,rows) in zip(names,trials):
        if key == "C24":
            present = {Path(p).name.lower() for p in plan["before"]
                       if Path(p).parent == PLUGINS and plan["before"][p]}
            require(THIRD_PARTY <= present, "Inventaire des modules tiers incomplet")
            matches = [p for p in sources if p.name == name + ".log"]
            require(len(matches)==1, "Journal de démarrage de la séance absent")
            data = matches[0].read_text("utf-8-sig",errors="replace")
            started = {s.strip().rsplit("/",1)[-1].lower() for s in data.splitlines()
                       if "[PluginManager] Running `main` for " in s}
            require(THIRD_PARTY <= started, "Démarrage des modules tiers non confirmé")
            continue
        require(plan["mode"]=="live", "Session Live absente")
        path = plain(folder/name/"client.json")
        log = read(path)
        require(log["run"] == plan["config"]["run"] and any(digest(path)==digest(p) for p in sources),
                "Journal pilote non rattaché à la preuve")
        if key == "C07":
            require(len(set(plan["registered"])) >= 2, "Deux mods différents sont nécessaires")
            mixed(rows,plain(folder/name/"diag.txt").read_text("utf-8-sig"),log["expected"])
        elif key == "G07":
            silence(rows,log,plain(folder/name/"diag.txt").read_text("utf-8-sig"))
        elif key == "C21":
            reopen(plan,rows,log)
        else:
            replacement(plan,rows,log)
