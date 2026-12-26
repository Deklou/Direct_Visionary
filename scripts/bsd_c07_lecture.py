"""Relecture locale de C07B. Les trois bilans originaux restent intacts."""
from contextlib import redirect_stdout
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import io
import json
import os
import re
import sys
import types


PIN = 'db64ed99d9d59676e626f3c0854254494e376041'
DIGEST = '709675dfb9f65f2e227bd6e1416df49d2175330abb62d4f30b10224b383446b7'
LIMIT = 'Accord natif pendant le smash à vérifier'


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def pair(row):
    return row['client'], row['generation']


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{PIN}/scripts/bsd_c07_reprise.py'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    require(sha256(raw).hexdigest() == DIGEST, 'Lecteur C07B différent')
    v = types.ModuleType('bsd_c07_reprise')
    exec(compile(raw, 'bsd_c07_reprise.py', 'exec'), vars(v))
    return v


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
                after == status and int(data["queue"]) == destination
                and data["term"] == data["granted"] == "true" and origin is recent[-1]
                and data["air"] == str(d["air"]).lower() and abs(float(data["frame"])-d["frame"]) <= .005):
            continue
        pending[d["object"]] = origin
    require(seen == len(rows) and verified, "Trait et transition native sous conflit non démontrés")
    return verified


def conflict(z, rows, raw, log):
    require(log['expected'] == z.expected() and log['conflict'] == z.CONFLICT, 'Attentes C07 différentes')
    ident = log['sent'][0]['client']
    prefix = f'NRO3 Live partial {ident}/1 · first conflict '
    lines = raw.splitlines()
    require([json.loads(s[len(prefix):]) for s in lines if s.startswith(prefix)] == [z.CONFLICT],
            'Conflit de Kirby différent du statut annoncé')
    decisions = [s for s in lines if s.startswith('CANCEL target=Shield ') and ' native=true ' in s]
    require(len(decisions) == 1, 'Décision native de bouclier absente ou répétée')
    data = dict(re.findall(r'(\w+)=([^ ]+)', decisions[0]))
    require(int(data['kind']) == 0 and int(data['motion'], 0) == z.SMASH and data['status'] == '47'
            and data['after'] == '47' and data['queue'] == '27' and data['air'] == 'false'
            and 15 <= float(data['frame']) <= 32 and data['term'] == data['granted'] == 'true',
            'La demande différée ne correspond pas à la règle de Mario')
    written = 'TRAITS table snapshot: matched=1/1 written=1 restored=0 back_to_base=0 changed_elsewhere=0 skipped=0'
    restored = 'TRAITS table snapshot: matched=0/0 written=0 restored=1 back_to_base=0 changed_elsewhere=0 skipped=0'
    require([s for s in lines if s in (written, decisions[0], 'NRO2 Live restored base', restored)]
            == [written, decisions[0], 'NRO2 Live restored base', restored],
            'Écriture ou restauration du trait de Mario à contrôler')
    matches = mixed(rows, raw, log['expected'])
    require(len(matches) == 1, 'Plusieurs transitions possibles')
    start, entry = matches[0]
    marks = log['signals']
    require(marks['guard'] <= start['seq'] < entry['seq'] == marks['stop']
            and entry['data']['motion'] == z.GUARD_ON and not entry['data']['air']
            and pair(start) == pair(entry) == (ident, 1), 'Garde différente de celle observée par le pilote')
    fighters = [r for r in rows if r['event'] == 'fighter' and pair(r) == (ident, 1)]
    require({(r['data']['kind'], r['data']['costume']) for r in fighters} == {(0, 0), (9, 0)}
            and all(r['data']['damage'] == 0 for r in fighters), 'Combattants ou dégâts inattendus')
    player = [r for r in fighters if r['data']['kind'] == 0 and marks['guard'] <= r['seq'] <= marks['rest']]
    require(len({(r['data']['object'], r['data']['serial']) for r in player}) == 1
            and all(y['tick'] == x['tick']+1 for x, y in zip(player, player[1:])),
            'Identité ou suivi de Mario interrompu')
    states = []
    for r in player:
        status = r['data']['status']
        if not states or status != states[-1]:
            states.append(status)
    require(states == [47, 27, 28, 29, 0], 'Garde, maintien, relâchement ou retour au repos incomplet')
    return dict(frame=start['data']['frame'], ticks=[start['tick'], entry['tick']],
                samples=[start['seq'], entry['seq']], states=states)


def original_failure(call, reason, *args):
    try:
        call(*args)
    except ValueError as exc:
        require(str(exc) == reason, 'Autre motif de refus • '+str(exc))
    else:
        raise ValueError('Le contrôle initial ne reproduit pas le refus attendu')


def review(v, ctx, c, seal):
    a, z, t = ctx.d.a, ctx.z, ctx.t
    c.closed()
    path = ctx.b.sealed(c, a.STORE, 'A75_C07B_*/E3/bilan.json', seal)
    work, summary = path.parent, c.read(path)
    item = summary['items']['C07']
    require(item['status'] == 'remaining' and item['limit'] == LIMIT, 'Autre bilan C07B')
    ctx.seal = summary['previous']
    with TemporaryDirectory() as temp, redirect_stdout(io.StringIO()):
        result = v.previous(ctx, c, Path(temp))
        plan, rows, raw, log, source = v.archive(ctx, c, work, summary, result, slowed=True)
    prior = c.read(ctx.b.sealed(c, a.STORE, 'A75_C07R_*/E3/bilan.json', ctx.seal))
    first = c.read(ctx.b.sealed(c, a.STORE, 'A75_C07_*/E3/bilan.json', prior['previous']))
    require(len({s['run'] for s in (first, prior, summary)}) == 3 and log['complete'] is True
            and log['guard_button'] in ('R', 'L', 'ZR', 'ZL'), 'Pilote ou identifiants des séances différents')
    print('C22 et G07 relus. Les deux premiers essais C07 restent non concluants.', flush=True)
    print('C07B •', summary['run'], '•', rows[-1]['data']['samples'], 'observations • zéro perte.')
    original_failure(v.verify, LIMIT, z, a, rows, raw, log)
    original_failure(ctx.witness.specific, 'Trait et transition native sous conflit non démontrés',
                     work, 'C07', [source], ['pilot'], [(plan, rows)], t.BUILD)
    print('Deux refus reproduits sur le journal original. Relecture de la garde différée…')
    stop = log['signals']['stop']
    around = [r for r in rows if r['event'] == 'fighter' and r['data']['kind'] == 0
              and stop-5 <= r['seq'] <= stop+3]
    print('Mario • relevé, passage, frame, statut •',
          [(r['seq'], r['tick'], r['data']['frame'], r['data']['status']) for r in around])
    # Le même contrôle des gestes et du ralenti est repris avec la décision différée.
    scenario = types.SimpleNamespace(SMASH=z.SMASH, conflict=lambda *args: conflict(z, *args))
    proof = v.verify(scenario, a, rows, raw, log)
    finish = c.read(work/'pilot/finish.json')
    require(c.digest(path) == seal and c.digest(work/'pilot/finish.json') == summary['finish']
            and c.digest(work/'pilot/diag.txt') == finish['diag'] and c.digest(source) ==
            c.digest(work/'pilot/client.json') == finish['extra']['client.json']
            and c.digest(work/'restored.json') == summary['restoration'], 'Archives modifiées pendant la lecture')
    c.closed()
    stamp = ctx.m.stamp([t.BUILD, seal, summary['run'], finish['diag'], proof])
    print(f"C07 • garde acceptée à F{proof['frame']:g} et exécutée au passage suivant • {proof['states']}.")
    print('Conflit de Kirby isolé. Trait de Mario écrit puis rétabli. Garde témoin et retour au repos vérifiés.')
    print('Sortie BSD anormale après capture 0xC0000374. Sauvegardes, restauration et inventaires vérifiés.')
    print('Empreinte de la relecture •', stamp)
    print('C07 • observation vérifiée séparément. Bilans d’origine intacts. Aucun verdict de clôture.')
    return proof


def main(seal):
    require(os.name == 'nt' and sys.version_info >= (3, 10) and re.fullmatch('[a-f0-9]{64}', seal),
            'Windows, Python 3.10+ et empreinte du bilan C07B attendus')
    require(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
            'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS'] = '0'
    print('Lecture seule • garde Visionary et Ryujinx fermés. Aucun lancement ni déploiement.', flush=True)
    v = reader()
    z = v.reader()
    t = z.reader()
    e = t.module(t.EXPORTS, 'scripts/bsd_exports.py', t.EXPORT_SHA)
    m = e.reader()
    b = m.reader('bsd_bilan.py')
    with TemporaryDirectory() as temp:
        h, d = b.readers(Path(temp))
        c, _ = m.modules(d.a)
        witness = t.module(t.BUILD, 'tests/nro3/validation/witnesses.py', t.WITNESS_SHA)
        ctx = types.SimpleNamespace(z=z, t=t, e=e, m=m, b=b, h=h, d=d, witness=witness)
        review(v, ctx, c, seal)


if __name__ == '__main__':
    main(*sys.argv[1:])
