"""Campagne B. Une paire comparable ne suffit pas à couvrir les quatre variantes."""
from campaign import LIVE, plain
from capture import compare, digest, natural, pair, read, require
from scenarios import HITS, MARIO, actor, mario, move, package, phases

ZELDA = (17, 44385752901)  # attack_hi4
HOLD = 65996548956        # attack_hi4_hold
FIRE = 84803683138        # collision_attr_fire
GUARD_DAMAGE = 53304163220


def frame(row):
    return int(row["data"]["frame"] + .0001) + 1


def shield(window, new):
    fighters = [r for r in window if r["event"] == "fighter"]
    player = [r for r in fighters if r["data"]["costume"] == 0]
    cpu = [r for r in fighters if r["data"]["costume"] != 0]
    require(len({actor(r) for r in player}) == 1 and len({r["data"]["damage"] for r in player}) == 1
            and all(r["data"]["kind"] == 0 for r in fighters)
            and len({r["data"]["object"] for r in cpu}) == 1
            and all(move(r["data"]) == MARIO and not r["data"]["hit"] for r in cpu),
            "Mario ou son bouclier absent")
    contacts = {r["tick"]:frame(r) for r in cpu if r["data"]["shield"] and r["data"]["stopped"]}
    reactions = []
    for i, row in enumerate(player):
        if row["data"]["stopped"] and (not i or not player[i-1]["data"]["stopped"]):
            tick = row["tick"]
            hit = contacts.get(tick,contacts.get(tick+1))
            require(row["data"]["motion"] == GUARD_DAMAGE and hit and 15 <= hit <= 30,
                    "Réaction sans contact du bouclier")
            reactions.append(1 if hit < 22 else 2)
    require(reactions == ([1,2] if new else [1]), "Réactions du bouclier différentes")


def charge_before(events, start):
    first = events[start-1]
    tick = first["tick"]
    poses = []
    for i in range(start-2,-1,-1):
        row = events[i]
        data = row["data"]
        if pair(row) != pair(first):
            break
        if row["event"] != "fighter" or data["object"] != first["data"]["object"]:
            continue
        require(actor(row) == actor(first) and row["tick"] == tick-1 and not data["attacks"]
                and not data["air"] and not data["stopped"] and data["rate"] == 1
                and data["motion"] in (ZELDA[1],HOLD), "Début du smash discontinu")
        tick -= 1
        poses.append((data["motion"],data["frame"]))
        if poses[-1] == (ZELDA[1],0):
            n = sum(motion == HOLD for motion,_ in poses)
            normal = [(ZELDA[1],f) for f in range(7)]
            charged = normal[:4] + [(HOLD,f) for f in range(n)] + normal[3:]
            require(n <= 12 and poses[::-1] in (normal,charged), "Charge de Zelda indéterminée")
            return max(0,n-1)
    raise ValueError("Début du smash absent")


def zelda_rules(rules, step):
    changes = [r["overrides"] for r in rules if r.get("overrides")]
    require(len(changes) == 16 and sum(c.get("ground_or_air") == 8 for c in changes) == (12 if step == 8 else 0)
            and sum(c.get("sound_attr") == 8 and c.get("collision_attr") == FIRE for c in changes) == 4,
            "Rehit, effet ou son absent des règles de Zelda")


def zelda(window, step, charge):
    source, target, deltas = [], [], []
    for row in window:
        if row["event"] != "fighter":
            continue
        data = row["data"]
        if move(data) == ZELDA:
            f = frame(row)
            mask = 63 if 9 <= f <= 23 or 25 <= f <= 32 else 15 if f == 34 else 0
            require(data["attacks"] == mask and not data["air"] and not data["shield"]
                    and data["costume"] == 0, "Zones de Zelda différentes")
            source.append(row)
        else:
            require(data["kind"] == 15 and data["costume"] == 0 and source and not data["attacks"]
                    and row["tick"]-source[-1]["tick"] in (0,1), "Cible de Zelda différente")
            if target:
                delta = data["damage"] - target[-1]["data"]["damage"]
                if delta:
                    deltas.append((frame(source[-1]),delta))
            target.append(row)
    require(len({actor(r) for r in source}) == len({actor(r) for r in target}) == 1
            and target[0]["data"]["damage"] == 0 and any(r["data"]["hit"] for r in source)
            and all(b["tick"] == a["tick"]+1 and frame(b) >= frame(a) for a,b in zip(source,source[1:]))
            and {frame(r) for r in source} == set(range(8,36)),
            "Geste de Zelda ou suivi de Bowser incomplet")
    dates = [*range(9,24,step),*range(25,33,step),34]
    require(len(deltas) == len(dates), "Nombre de hausses de dégâts différent")
    factor = 1 + .4*charge/60
    require(all(abs(f-t) <= 1 and abs(delta - (2.4 if t<25 else .96 if t<34 else 6)
                * factor) <= .0001 for (f,delta),t in zip(deltas,dates))
            and all(abs((b[0]-a[0])-(y-x)) <= 1 for a,b,x,y in
                    zip(deltas,deltas[1:],dates,dates[1:])), "Dégâts ou cadence de Zelda différents")


def verify_pairs(folder, names, trials, sources):
    require(len(trials) == 8 and len({p["project"] for p,_ in trials}) == 4
            and len({p["before"].get(LIVE.as_posix()) for p,_ in trials[::2]}) == 1,
            "Quatre projets distincts, chacun en Live et en autonome, sont nécessaires")
    for path in sources:
        answer = read(path)
        if answer.get("confirmed") is not True:
            reason = "négative" if answer.get("confirmed") is False else "incertaine ou absente"
            raise ValueError(f"{answer.get('case','?')} • {answer.get('mode','?')} • observation {reason}")
    answers = {digest(p) for p in sources}
    require(len(sources) == len(answers) == 8, "Huit observations distinctes requises")
    for i in range(0,8,2):
        live, solo = trials[i:i+2]
        compare(live,solo)
        plan, rows = live
        action = MARIO if i < 4 else ZELDA
        require(move(plan["config"]) == action and not plan["registered"]
                and LIVE.as_posix() in plan["before"] and LIVE.as_posix() not in solo[0]["before"]
                and not solo[0]["script"] and plan["script"]["repeat"] == 1, "Modes ou coup différents")
        identity, = solo[0]["registered"]
        _, mod = package(folder/names[i+1],solo[0],identity)
        (step,), = plan["script"]["sessions"]
        msg = step["message"]
        rules = msg["rules"][HITS]
        require(step["expect"] == "installed" and rules == mod["rules"][HITS]
                and all((r["fighter_kind"],r["motion"]) == action for r in rules),
                "Règles des deux voies différentes")
        log = read(plain(folder/names[i]/"client.json"))
        if action == ZELDA:
            zelda_rules(rules,4 if i == 4 else 8)
        for j,(p,events) in enumerate((live,solo)):
            path = folder/names[i+j]
            key = (0,0) if j else pair(log["sent"][0])
            run = p["config"]["run"]
            file = plain(path/"observation.json")
            answer = read(file)
            witness = "shield" if action == MARIO else "fire_effect_and_sound"
            signature = digest(file)
            require(signature in answers and answer["run"] == run and answer["mode"] == p["mode"]
                    and answer["case"] == f"B{i//2+1}" and answer["witness"] == witness,
                    "Observation étrangère à la séance")
            answers.remove(signature)
            gestures = read(plain(path/"gestes.json"))
            attempts = gestures["attempts"]
            require(gestures["run"] == run and gestures["key"] == list(key)
                    and len(attempts) == (2 if action == MARIO else 1)
                    and all(natural(a) and natural(b) and 1 <= a < b <= len(events) for a,b in attempts)
                    and (len(attempts) == 1 or attempts[0][1] < attempts[1][0]), "Gestes étrangers ou incomplets")
            start, end = attempts[-1]
            window = events[start-1:end]
            require(all(pair(r) == key for r in window), "Génération différente pendant le geste")
            if action == MARIO:
                a,b = attempts[0]
                attack = events[a-1:b]
                require(all(pair(r) == key for r in attack), "Génération différente pendant le premier geste")
                if j:
                    mario(attack,key,i == 2)
                else:
                    phases(path,plan,attack,log,[msg],i == 2)
                shield(window,i == 2)
            else:
                zelda(window[:-1],4 if i == 4 else 8,charge_before(events,start))
