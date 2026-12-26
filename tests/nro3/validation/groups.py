"""Vérifier la présence des situations de combat au-delà des scénarios individuels."""
from collections import defaultdict
from itertools import groupby
from math import isclose

from campaign import LIVE, PRIORITIES
from capture import pair, require
from scenarios import CAPE, KIRBY, MARIO, MARTH, PLANT, actor, move, series

CLOCK = 19_200_000
JUMP = (0, 0x62DD02058)
DEAD, REBIRTH = 0xB5, 0xB6


def rejection_preserves_active(rows):
    for i, row in enumerate(rows):
        if row["event"] != "refused" or not row["client"]:
            continue
        client, generation = pair(row["data"])
        if client != row["client"] or generation <= row["generation"]:
            continue
        for sample in rows[i+1:]:
            if pair(sample) != pair(row):
                break
            if sample["event"] == "fighter":
                return True
    return False


def conflicts(trials):
    cases, orders, priority = set(), set(), set()
    for plan, rows in trials:
        action = move(plan["config"])
        ids = tuple(plan["registered"])
        played = [r for r in series(rows,action) if r["client"]]
        require(played, "Coup annoncé absent sous le Live")
        if action == CAPE and rejection_preserves_active(rows):
            cases.add("cape")
        if action in (PLANT,MARTH) and any(r["event"] == "installed" and r["data"]["partial"] for r in rows):
            cases.add("Plante" if action == PLANT else "Marth")
        if action == KIRBY and any(r["data"]["attacks"] for r in played):
            if len(ids) == 1:
                cases.add("composition")
            elif len(ids) >= 2 and len(set(ids)) == len(ids):
                (priority if PRIORITIES.as_posix() in plan["before"] else orders).add(ids)
    if any(len(ids) == 2 and ids[::-1] in orders for ids in orders):
        cases.add("ordre inverse")
    if priority & orders:
        cases.add("priorité et retrait")
    if any(len(ids) == 3 for ids in orders | priority):
        cases.add("trois mods")
    return {"cape","Plante","Marth","composition","ordre inverse","priorité et retrait","trois mods"} - cases


def paused(player, rows):
    # L'horloge du réseau continue pendant que les relevés des combattants s'arrêtent.
    for left,right in zip(player,player[1:]):
        if (right["time"]-left["time"] < 5*CLOCK or right["tick"] != left["tick"]+1
                or actor(left) != actor(right) or pair(left) != pair(right) or not left["client"]
                or any(r["data"]["status"] or r["data"]["air"] for r in (left,right))):
            continue
        changes = [r for r in rows[right["seq"]:] if r["tick"] == right["tick"]
                   and r["event"] in ("restored","installed")]
        if [r["event"] for r in changes] != ["restored","installed"]:
            continue
        new = pair(changes[1])
        steps = [r for r in rows if r["event"] in ("received","prepared") and pair(r["data"]) == new]
        if new[0] != left["client"] and [r["event"] for r in steps] == ["received","prepared"]:
            start,end = [r["data"].get("worker_time",0) for r in steps]
            if left["time"] < start <= end <= right["time"]-5*CLOCK:
                return True
    return False


def plant_cases(plan, rows):
    cases = set()
    player = [r for r in rows if r["event"] == "fighter" and r["data"]["kind"] == PLANT[0]
              and not r["data"]["costume"]]
    if paused(player,rows):
        cases.add("pause")
    during = series(player,PLANT)
    bones = plan["config"]["bones"]
    if len(set(bones)) == 5:
        changes = []
        for a,b in zip(during,during[1:]):
            if (a["data"]["frame"],b["data"]["frame"]) != (3,4) or pair(a) == pair(b):
                continue
            if (actor(a) == actor(b) and a["tick"]+1 == b["tick"] and a["client"] == b["client"] != 0
                    and b["generation"] == a["generation"]+1):
                parts = [dict((h,v) for h,_,v in r["data"]["parts"] or []) for r in (a,b)]
                changes.append([[d[h] for h in bones] for d in parts])
        both, one, none = [2,2,0,0,0],[0,2,0,0,0],[0]*5
        if changes == [[both,one],[one,none]] and sum(r["event"] == "installed" for r in rows) == 3:
            cases.add("retraits indépendants")
    ends = [r for r in during if 11 <= r["data"]["frame"] < 12 and not r["data"]["attacks"]]
    if (len(ends) == 2 and actor(ends[0]) == actor(ends[1]) and pair(ends[0]) == pair(ends[1])
            and ends[0]["client"] and [r["data"].get("whiff") for r in ends] ==
            [[True,True,True],[True,True,False]]):
        cases.add("contact puis coup manqué")
    for i,(before,dead) in enumerate(zip(player,player[1:])):
        if (dead["data"]["status"] != DEAD or move(before["data"]) != PLANT or
                not before["data"]["locked"] or not before["client"]):
            continue
        for r in player[i+2:]:
            d = r["data"]
            if pair(r) != pair(before) or d["locked"] or d["timer"] is not None:
                break
            if d["status"] == REBIRTH and d["serial"] != before["data"]["serial"]:
                if any(r["seq"] < before["seq"] and r["data"]["status"] == 0x18 for r in player) and any(
                        actor(s) == actor(r) and s["seq"] > r["seq"] and s["data"]["attacks"] and
                        not s["data"]["locked"] for s in during):
                    cases.add("réapparition")
                break
    cpu = [r for r in rows if r["event"] == "fighter" and r["data"]["kind"] == 0]
    for stopped,span in groupby(cpu,key=lambda r:r["data"]["stopped"]):
        if not stopped:
            continue
        hits = list(span)
        if len({r["data"]["object"] for r in hits}) != 1:
            continue
        frozen = [r for r in during if hits[0]["seq"] < r["seq"] < hits[-1]["seq"] and r["data"]["hit"]]
        keys = [k for k,_ in groupby(frozen,key=pair)]
        if (len(keys) == 3 and keys[0][0] and keys == [(keys[0][0],1),(keys[0][0],2),(0,0)]
                and len({(actor(r),int(r["data"]["frame"])) for r in frozen}) == 1):
            cases.add("changement à l’impact")
    return cases


def jump_cases(rows):
    cases = set()
    samples = [r for r in rows if r["event"] == "fighter" and r["client"] and r["data"]["kind"] == 0]
    locks = defaultdict(dict)
    for r in samples:
        d = r["data"]
        if d["locked"] and d["air"]:
            locks[r["tick"]][d["costume"]] = d["object"]
    if any(set(w) == {0,1} and w[0] != w[1] for w in locks.values()):
        cases.add("verrous simultanés")
    for i,(a,b) in enumerate(zip(samples,samples[1:]),1):
        if b["time"]-a["time"] < CLOCK or pair(a) != pair(b):
            continue
        left,right = samples[:i],samples[i:]
        # Le compteur suit le deuxième costume sur l'autre combattant.
        def timers(span):
            seq = {}
            for r in span:
                d = r["data"]
                if d["costume"] == 1 and d["timer"] is not None:
                    value = d["object"],d["timer"]
                    if not d["locked"] or seq.setdefault(r["tick"],value) != value:
                        return []
            return list(seq.values())
        previous, current = timers(left),timers(right)
        if (previous and current and previous[0][0] != current[0][0]
                and all([t for _,t in seq[:8]] == list(range(8,0,-1)) for seq in (previous,current))
                and all(not r["data"]["locked"] and r["data"]["timer"] is None
                        for r in samples if r["data"]["costume"] == 0)):
            cases.add("changement de combat")
    return cases


def interruptions(trials):
    cases = set()
    for plan,rows in trials:
        action = move(plan["config"])
        if action == PLANT:
            cases.update(plant_cases(plan,rows))
        elif action == JUMP:
            cases.update(jump_cases(rows))
        elif action == CAPE:
            stalls = [r for r in series(rows,CAPE) if r["client"] and r["data"].get("stall")]
            if len({r["client"] for r in stalls}) >= 2 and all(
                    base < 0 and isclose(base*.5,applied,rel_tol=1e-5) and applied == actual
                    for _,base,applied,actual in (r["data"]["stall"] for r in stalls)):
                cases.add("cape")
        elif action == MARIO:
            late = [r for r in rows if r["event"] == "installed" and r["generation"]>1]
            moves = series(rows,MARIO)
            cuts = [(x,y) for x,y in zip(moves,moves[1:]) if pair(x) != pair(y)]
            if (len(late) == len(cuts) == 3 and all(x["seq"] < change["seq"] < y["seq"]
                    and pair(y) == pair(change) and actor(x) == actor(y)
                    and (round(x["data"]["frame"]),round(y["data"]["frame"])) == (33,34)
                    and not x["data"]["attacks"] and not y["data"]["attacks"]
                    for (x,y),change in zip(cuts,late))):
                cases.add("changements tardifs")
    return {"cape","retraits indépendants","contact puis coup manqué","changements tardifs","verrous simultanés",
            "réapparition","changement à l’impact","pause","changement de combat"} - cases


def verify_group(key,trials):
    require(all(p["mode"] == "live" and p["script"] and p["config"]["stride"] == 1 for p,_ in trials)
            and len({p["before"][LIVE.as_posix()] for p,_ in trials}) == 1
            and any(p["checks"] for p,_ in trials), "Scénarios et Live commun requis")
    missing = conflicts(trials) if key == "BSD-A" else interruptions(trials)
    require(not missing, "Situations non démontrées • " + ", ".join(sorted(missing)))
