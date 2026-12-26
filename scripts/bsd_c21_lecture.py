"""Relecture locale des deux ouvertures. Aucun déploiement, aucune écriture dans les séances."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import os
import re
import sys
import types


PIN = '9e13d0f1fbcfc6d5015cbd6d336873acb058aca1'
DIGEST = '208b502df159e61b54bf3c810ad0db5866a8f9ce2d086668f133dd4bed3cec85'
LIMIT = 'Client, génération ou retour au jeu incohérent'


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{PIN}/scripts/bsd_c08_c21.py'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    require(sha256(raw).hexdigest() == DIGEST, 'Lecteur C08 et C21 différent')
    mod = types.ModuleType('bsd_c08_c21')
    exec(compile(raw, 'bsd_c08_c21.py', 'exec'), vars(mod))
    return mod


def pair(row):
    return row['client'], row['generation']


def natural(n):
    return type(n) is int and n >= 0


def results(rows):
    return [r for r in rows if r["event"] in ("installed", "restored", "refused", "superseded")]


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


def check_hub(j, c, root, seal):
    hub = root/'hub'
    saved = c.read(c.plain(hub/'avant.json'))
    require(set(saved) == set(j.HUB) and c.read(c.plain(hub/'retabli.json')) == saved
            and c.digest(hub/'retabli.json') == seal, 'Restauration du Hub différente')
    for name, digest in saved.items():
        path = c.plain(hub/name)
        require((not path.exists() if digest is None else c.digest(path) == digest),
                'Copie de sauvegarde du Hub différente')


def review(j, ctx, c, path, seal, info, live):
    a, d2, build = ctx.d.a, ctx.h.net.d2, ctx.t.BUILD
    work, root = path.parent, path.parent.parent
    out = work/'pilot'
    summary = c.read(path)
    items = summary['items']
    require(c.digest(path) == seal and summary['previous'] == ctx.c01 and summary['build'] == build
            and items['C21']['status'] == 'remaining' and items['C21']['limit'] == LIMIT
            and items['C08']['status'] == 'verified', 'Bilan initial ou motif de refus différent')
    code = summary['exit']
    proof = c.read(c.plain(root/'preparation.json'))
    j.check_files(c, root, proof)
    j.configure(ctx)
    info = dict(info, work=root, live=live, package=proof['files'], candidate=c.digest(live),
                identity=proof['id'], dossier=c.digest(root/'preparation.json'))
    plan, rows = c.verify(out, build)
    run = plan['config']['run']
    require(run == summary['run'] and c.digest(out/'finish.json') == summary['finish']
            and code in (0, 0xC0000374) and c.read(c.plain(work/'sortie.json')) == dict(exit=code, run=run)
            and c.digest(c.plain(work/'console-ryujinx.log')) == summary['console']
            and c.digest(c.plain(work/'restored.json')) == summary['restoration'],
            'Séance, journal, sortie ou restauration différente')
    require(proof['build'] == build and info['dossier'] == summary['dossier']
            and c.digest(c.plain(root/'editeur/visionary.exe')) == proof['sha']
            and proof['ref'] == c.digest(c.plain(root/'reference.json'))
            and proof['files'] == a.contents(c, work/'package') == a.contents(c, root/'package')
            and proof['manifest'] == c.digest(c.plain(work/'package/runtime_rules.json'))
            and info['candidate'] == c.digest(c.plain(work/'live.nro'))
            and plan['before'] == d2.expected(c, info, True) and plan['mode'] == 'live'
            and plan['project'] == proof['project'] and plan['registered'] == [proof['id']]
            and plan['sd'] == str(info['sd']) and plan['previous'] == c.digest(c.plain(work/'diag-precedent.txt'))
            and ctx.m.THIRD_PARTY <= ctx.b.plugins(c, work), 'Installation, modules tiers ou version différente')
    a.check_boot(c, work)
    ctx.b.original_files(a, c, info, work)
    check_hub(j, c, root, summary['hub'])
    source = c.plain(work/'pilote.json')
    note = c.plain(work/'C08-note.json')
    require(items['C08']['evidence'] == [dict(file=note.name, sha256=c.digest(note))]
            and c.read(note)['source_sha256'] == c.digest(source) == c.digest(out/'client.json'),
            'Note C08 ou journal pilote différent')
    log = c.read(source)
    args = (ctx, c, root, work, proof, plan, rows, log, source)
    print('Séance', run, '•', rows[-1]['data']['samples'], 'observations • zéro perte.')
    ctx.x.original_failure(j.verify_item, LIMIT, *args, 'C21')
    print('Refus C21 initial reproduit. Vérification des installations réellement effectuées…')
    original = ctx.witness.reopen
    try:
        ctx.witness.reopen = reopen
        obs = j.verify_item(*args, 'C21')
    finally:
        ctx.witness.reopen = original

    # Le diagnostic du Live doit confirmer les mêmes publications que les mesures V75.
    raw = c.plain(out/'diag.txt').read_text('utf-8-sig')
    actual = [line for line in raw.splitlines() if line.startswith(
        ('NRO2 Live applied ', 'NRO2 Live restored base', 'NRO3 Live partial ', 'NRO2 restore failed'))]
    expected = [f"NRO2 Live applied {r['client']}/{r['generation']}" if r['event']=='installed'
                else 'NRO2 Live restored base' for r in results(rows)]
    require(actual == expected, 'Les publications du Live et les relevés V75 diffèrent')
    print('Les installations et les deux retours concordent avec le diagnostic du Live.')
    details = []
    for op in log['opens']:
        span = rows[op['start']:op['restored']]
        installed = [r for r in span if r['event'] == 'installed']
        require(installed[0]['seq'] == op['blank'] and installed[-1]['seq'] == op['installed']
                and op['installed'] < op['go'] <= op['onset'] <= op['end'] <= op['cue'],
                'Chronologie du projet et du geste différente')
        changes = editor_updates(span, op['client'])
        active = [r['generation'] for r in installed]
        base = sum(r['event'] == 'fighter' and pair(r) == (0,0) for r in rows[op['restored']:op['after']])
        details.append((op['client'], active, changes, op['restored'], base))
        print(f"Client {op['client']} • installations {active} • préparations remplacées {changes} • base {base} relevés.")
    require(any(d[2] for d in details), 'Aucune préparation intermédiaire remplacée')
    print('C21 •', obs)
    observed = j.verify_item(*args, 'C08')
    require(observed == items['C08']['observed'] == c.read(note)['observed'], 'Observation C08 différente')
    print('C08 •', observed)
    finish = c.read(out/'finish.json')
    require(c.digest(path) == seal and c.digest(out/'finish.json') == summary['finish']
            and c.digest(out/'diag.txt') == finish['diag'] and c.digest(source) == finish['extra']['client.json']
            and c.inventory(info['sd']) == info['before'] == c.inventory(info['source'])
            and not c.plain(info['sd']/c.ARM).exists(), 'Séance ou inventaires modifiés')
    c.closed()
    print(f"Sortie BSD après mesure 0x{code:08X}" + (' • anormale' if code else ''))
    print('Sauvegardes, restauration de la copie et du Hub, inventaires vérifiés.')
    print('Empreinte de la relecture •', ctx.m.stamp([build, seal, summary['finish'], details, obs, observed]))
    print('Bilans d’origine intacts. Aucun lancement, aucun verdict de fusion.')
    return details


def reread(j, ctx, c, seal):
    c.closed()
    store = ctx.d.a.STORE
    path = ctx.b.sealed(c, store, 'A75_C08C21_*/session/bilan.json', seal)
    ctx.c01 = c.read(path)['previous']
    earlier = ctx.b.sealed(c, store, 'A75_C01_*/bilan.json', ctx.c01)
    ctx.relecture = c.read(earlier)['previous']
    prior = c.plain(ctx.b.unique(store.glob('A75_C07B_*/E3/bilan.json'), 'Bilan C07B'))
    ctx.bilan = c.digest(prior)
    info, live, history = j.previous(ctx, c)
    require(history['candidate'] == ctx.t.BUILD and c.read(path)['run'] not in history['retained'],
            'Dossier d’une autre révision')
    # Le témoin C07 existant exige le même Mario en garde au passage suivant.
    work = prior.parent
    plan, rows = c.verify(work/'pilot', ctx.t.BUILD)
    original = ctx.witness.mixed
    try:
        ctx.witness.mixed = ctx.x.mixed
        ctx.witness.specific(work, 'C07', [c.plain(work/'pilote.json')], ['pilot'], [(plan, rows)], ctx.t.BUILD)
    finally:
        ctx.witness.mixed = original
    require(c.digest(prior) == ctx.bilan and c.read(prior)['finish'] == c.digest(work/'pilot/finish.json'),
            'Séance C07B modifiée')
    print('C07 • décision différée contrôlée aussi par le lecteur proposé.')
    return review(j, ctx, c, path, seal, info, live)


def main(seal):
    require(os.name == 'nt' and sys.version_info >= (3,10) and re.fullmatch('[a-f0-9]{64}', seal),
            'Windows, Python 3.10+ et empreinte du bilan attendus')
    require(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
            'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS'] = '0'
    print('Lecture seule • garde Visionary et Ryujinx fermés. Aucun lancement ni déploiement.', flush=True)
    j = reader()
    s = j.reader()
    x = s.reader()
    v = x.reader()
    z = v.reader()
    t = z.reader()
    e = t.module(t.EXPORTS, 'scripts/bsd_exports.py', t.EXPORT_SHA)
    m = e.reader()
    b = m.reader('bsd_bilan.py')
    with TemporaryDirectory() as temp:
        h, d = b.readers(Path(temp))
        c, _ = m.modules(d.a)
        ctx = types.SimpleNamespace(stage=j.STAGE, s=s, x=x, v=v, z=z, t=t, e=e, m=m, b=b, h=h, d=d)
        reread(j, ctx, c, seal)


if __name__ == '__main__':
    main(*sys.argv[1:])
