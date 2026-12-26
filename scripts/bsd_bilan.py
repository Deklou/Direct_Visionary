"""Relecture locale de la campagne BSD. Aucun lancement, déploiement ou changement des preuves."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import redirect_stdout
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import re
from tempfile import TemporaryDirectory
from urllib.request import urlopen


REVISION = '2c56614c7401ac8f3060caa4e43f7f867e0ee385'
READERS = {
    'bsd.py': 'e214439c6018086ccb133eb96f45b55ea03ead17b84f74966c726950dd7aebe5',
    'bsd_b.py': 'ff5e10690bf6c4b9a5602e8f170047d84969199f7d61ca3d2162bb968d378767',
    'bsd_c1.py': '49928e8d0cdc36461ea3b0bfdcdf5c527f2a5eb2e4e9aebf522e866182603ae1',
    'bsd_c2.py': 'edb0b53b87ca15e04a3be245199cce85003ede839414b483dceb58555608756a',
    'bsd_c21.py': '19a8ee5918921c7f524f5a42ec927ea360e48e8d84806fd4520bf74b4937572e',
    'bsd_c3.py': 'ea47b996b1bf221c63961cb72d5118053380574b47f1843cf4a55f9cb306f8a8',
    'bsd_c4.py': '60ddca0893b3f38a5ffe360468db4096b33b8d2f11249ec0d3c7a613c617b2eb',
    'bsd_c5.py': '5acefb247824db1b1d42c891d99bb1964d3bdd31c7321b666858214b3052e17f',
    'bsd_c6.py': 'd5db4027c45e40129b549afa58fafea01463b839044afb13140b9d4a4eee3116',
    'bsd_c7.py': 'b59c5244990ebf4683f345dd490b5d13f4b4c7bde307fb94ff4b578af053e6ad',
    'bsd_c7_pause.py': 'e3f0c5338c3168caec98a7f6790d4ca0d4036badfe2a7c3b96814d4b629d87e4',
    'bsd_c8.py': '185501dd79053a2b0aed11f1f2709d5ad009bc862e3da0cd7863c302b0602691',
    'bsd_d0.py': '41d67d77d80334dae2b877e301fc005a84ad255667555a0e64a7ae8fd2d79fcc',
    'bsd_d1.py': 'da82a5ce26d01b0d421b2b225fd60fd05f57f0c15df5a29f2edcc4a7c1a7f0b1',
    'bsd_d2.py': '11559562c2ec9663d1f3fe1d6dae42f5863c324f8ad4af459ffc17bc43e89e6b',
    'bsd_d2_flash.py': 'ebe9819e9b1d835da5067550d8f5b123b6662b7af1a20c7736d448fb3d4ea06e',
    'bsd_endurance.py': 'ecb7f8e008c0f72a85dcbb5a3de8a9d2c56b0cba9e8ec032ddf838ae4d910734',
    'bsd_image.py': '8dec43fcd9d61a1ac8835caf568c085cb0b6efd306669fe77c068984b71f90a1',
    'bsd_load.py': 'd6157fd86e489334dcd2fa30478e320a3fb3718d946643bc638d194b0969c355',
}


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def readers(directory):
    base = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{REVISION}/scripts/'

    def fetch(name):
        with urlopen(base + name, timeout=30) as response:
            data = response.read(1024 * 1024)
        check(hashlib.sha256(data).hexdigest() == READERS[name], 'Empreinte différente pour ' + name)
        with (directory / name).open('xb') as stream:
            stream.write(data)

    with ThreadPoolExecutor(max_workers=4) as worker:
        list(worker.map(fetch, READERS))

    def load(name):
        spec = importlib.util.spec_from_file_location(name, directory / (name + '.py'))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod

    return load('bsd_endurance'), load('bsd_d0')


def unique(paths, name):
    found = list(paths)
    check(len(found) == 1, name + ' absent ou ambigu')
    return found[0]


def sealed(c, store, pattern, digest):
    check(re.fullmatch('[a-f0-9]{64}', digest), 'Empreinte non reconnue')
    return unique((p for p in store.glob(pattern) if c.digest(c.plain(p)) == digest), pattern)


def load_checks(h, c, p, e, digest):
    # Reconstituer le protocole à partir des trois paires, avant de relire la séance longue.
    store = h.a.STORE
    path = sealed(c, store, 'A75_Endurance_*/bilan.json', digest)
    summary = c.read(path)
    root = path.parent
    protocol = c.plain(root / 'protocole.json')
    prior = summary['short']
    info, paths, reports = h.references(c, e, prior)
    spec = h.schedule(c, p, info, paths)
    expected = dict(build=h.a.REV, reader=c.digest(Path(h.__file__)), short=prior,
                    engine=c.digest(Path(e.__file__)), live=info['candidate'], scenario=spec)
    check(c.read(protocol) == expected, 'Protocole long ou lecteur modifié')
    work = c.plain(root / 'session')
    result = h.review(c, e, work, info, spec, paths, reports)
    check(summary == dict(protocol=c.digest(protocol), short=prior, report=result)
          and c.digest(path) == digest, 'Bilan de charge différent après recalcul')
    check(result['facts']['send_seconds'] >= 3600, 'Moins d’une heure entre les envois')
    short = paths[0].parent.parent
    link = c.read(c.plain(short / 'protocole.json'))['c21']
    return info, reports + [result], link


def transitions(h, c, info, link):
    store = h.a.STORE
    editor = sealed(c, store, 'A75_C21_*/bilan.json', link)
    record = c.read(editor)
    sha = record['editor']
    work = editor.parent / 'session'
    attempts = sorted(f.parent for f in store.glob('A75_C21_*/session/intent.json'))
    check(len(attempts) == 3 and attempts[-1] == work, 'Historique des deux interruptions C21 incomplet')
    first = h.net.interrupted(c, attempts[0], info, sha)
    second = h.net.first_opening(c, attempts[1], info, sha)
    check([first, second] == record['prior'] and first['diag'] == c.digest(attempts[1] / 'diag-precedent.txt')
          and len({first['run'], second['run'], record['run']}) == 3, 'Tentatives C21 mal rattachées')
    # La preuve de relance requiert deux processus et deux clients distincts.
    # Vérifier que la variante limitée à la première ouverture est rejetée.
    _, rows = c.verify(work / 'pilot', h.a.REV)
    opens = c.read(work / 'pilot/client.json')['opens']
    check(h.net.analyse(rows, opens, sha) == record['reports'] and record['confirmed'] is True,
          'Relance normale non prouvée')
    try:
        h.net.analyse(rows, opens[:1], sha)
    except ValueError:
        pass
    else:
        raise ValueError('Le contrôle C21 accepte une seule ouverture')
    flash = c.read(sealed(c, store, 'A75_D2F_*/bilan.json', record['d2f']))
    pair = c.read(sealed(c, store, 'A75_D2_*/comparaison.json', flash['d2']))
    check(pair['d1'] == info['dossier'] and len(pair['reports']) == 2, 'D1 et D2 non liés')
    return [r['run'] for r in pair['reports']] + [flash['run'], record['run']]


def previous_cases(d, c, info):
    # En fin de chaîne, l’archive C8 conserve les identifiants de C5, C6, C7 et de la pause.
    out = info['project'].parent
    stamp = c.read(c.plain(out.parent / 'conforme.json'))
    runs = stamp['info']['runs']
    check(len(runs) == 17 and stamp['run'] == info['run'], 'Historique C8 incomplet')
    def finish(stage, token):
        pattern = f'A75_{stage}_*/{stage}/pilot/finish.json'
        found = (p for p in d.a.STORE.glob(pattern) if c.load_plan(c.plain(p.parent))['config']['run'] == token)
        return c.digest(c.plain(unique(found, stage)))
    args = (finish('C5', runs[-4]), finish('C6', runs[-3]), runs[-2], runs[-1], info['run'])
    base, remaining, verified, end = d.read_c(c, *args)
    check(verified == runs + [info['run']] and len(base['runs']) == 9
          and base['candidate'] == info['candidate'] and base['before'] == info['before']
          and base['sd'] == str(info['sd']) and end == info['finish'], 'Rattachement de A et C à D différent')
    return verified, d.read_b(c, base, remaining, verified)


def check_a5(a, c, work, plan, rows, log):
    one, = plan['registered']
    identity = c.plain(work / 'modproject.visionary-id').read_text('ascii').strip()
    package = c.plain(work / 'paquet')
    manifest = c.plain(package / 'runtime_rules.json')
    base = c.load_plan(a.STORE / 'A75_Premier/pilot')['script']['sessions'][0][0]['message']['rules']
    rules, spec = a.a5_scenario(identity, base)
    steps = spec['script']['sessions'][0]
    steps.extend(steps[3:5])
    check(identity == one == c.read(manifest)['id'] and rules == c.read(manifest)['rules']
          and plan['script'] == spec['script'] and c.read(work / 'scenario.json') == spec
          and log['complete'] and len(log['sent']) == 8, 'Superposition et remplacement A5 à vérifier')
    inventory = a.contents(c, package)
    check(inventory == c.read(c.plain(work / 'installation.json'))['package']
          and all(plan['before'].get((c.MODS / a.TEST_MOD / key).as_posix()) == value
                  for key, value in inventory.items() if value is not None),
          'Paquet A5 différent de celui de la séance')
    a.verify_package((package / 'plugin.nro').read_bytes(), manifest.read_bytes())
    raw = (work / 'pilot/diag.txt').read_text('utf-8-sig')
    entries = log['sent'][:6]
    sites = a.a5_sites(raw, rows, entries)
    result = []
    for i, entry in enumerate(entries, 1):
        report = dict(passage=i)
        a.a5_observe(rows, entry, i, report)
        a.a5_check_sites(i, sites[i-1])
        result.append(report)
    check(result[4]['jump'] == result[5]['jump']
          and all(result[4][k] > result[5][k] for k in ('stopped', 'impact_ticks')),
          'Différence de durée de contact absente en A5')
    return result


def restart(runs, plans, key):
    # E4 et E2 sont deux lancements distincts sans priorité, dans le même ordre BA.
    # D2 change de paquet, il ne sert donc pas de témoin à configuration identique.
    x, y = plans[4], plans[2]
    first, second = runs[4], runs[2]
    check(x['config']['run'] != y['config']['run'] and x['registered'] == y['registered']
          and len(x['registered']) == 2 and x['before'] == y['before'] and key not in x['before']
          and first['order'] == second['order'] == 'BA'
          and all(first[k] == second[k] for k in ('jump', 'deltas', 'rates', 'masks')),
          'C22 • paquets, priorités, ordre ou résultat différents entre E4 et E2')


def review_a(d, c, info, tokens):
    a = d.a
    snapshots = [c.read(c.plain(f)) for f in a.STORE.glob('A75_A6_*/reprise.json')]
    summary = unique((r for r in snapshots if r['info']['build'] == a.REV
                      and r['info']['checker'] == d.b.A_CHECKER
                      and r['info']['candidate'] == info['candidate']), 'Groupe A')
    baseline = summary['info']
    store = a.STORE
    stock = unique((f for f in store.glob('A75_A6_*/paquets.json')
                    if c.read(c.plain(f))['info'] == baseline), 'Paquets A6')
    folder = c.plain(stock.parent / 'paquets')
    check(a.contents(c, folder) == c.read(stock)['files'], 'Fichiers des trois paquets modifiés')
    rules, _ = a.a6_inputs()
    for name in a.A6_IDS:
        manifest = c.plain(folder / name / 'runtime_rules.json')
        check(c.read(manifest) == a.a6_manifest(name, rules[name]), 'Règles A6 différentes')
        a.verify_package((folder / name / 'plugin.nro').read_bytes(), manifest.read_bytes())
    spec = a.a6_spec(c, store / 'A75_Premier')
    results, plans = [], {}
    for index, name in zip(a.A6_ORDER, summary['a6'], strict=True):
        work = c.plain(Path(name))
        check(work.parent.parent == store and work.name == f'E{index}', 'Ordre A6 différent')
        expected = a.a6_expected(c, index, folder, results)
        report = a.a6_review(c, work, expected, spec, baseline, results)
        check(report == c.read(work / 'mesures.json')['report'], 'Mesures A6 différentes')
        results.append(report)
        plans[index] = c.load_plan(work / 'pilot')
    restart({v['index']: v for v in results}, plans, c.PRIORITIES.as_posix())
    verified = [r['run'] for r in results]
    for stage, name in summary['groupe'].items():
        work = c.plain(Path(name))
        check(stage in ('A1','A2','A3','A5') and work.parent.parent == store and work.name == stage,
              'Séance A inattendue')
        a.check_boot(c, work)
        out = work / 'pilot'
        plan, rows = c.verify(out, a.REV)
        log = c.read(out / 'client.json')
        saved = c.read(work / 'mesures.json')
        check(not saved['issues'] and saved['run'] == log['run'] == plan['config']['run']
              and saved['finish'] == c.digest(out / 'finish.json'), stage + ' • mesure étrangère')
        if stage == 'A1':
            check(len(log['sent']) == len(plan['checks']) == 3 and log['conflict']['ids'] == [0]
                  and plan['config']['kind'] == 81, 'Témoin Plante absent')
            observed = c.assess(rows, plan)
        elif stage == 'A2':
            observed = a.verify_cape(rows, log)
        elif stage == 'A3':
            observed = a.verify_rates(rows, log, a.rate_schedule(c, info['sd'], plan))
        else:
            observed = check_a5(a, c, work, plan, rows, log)
        check(d.stored(observed) == saved['observations'], stage + ' • résultat différent après relecture')
        verified.append(log['run'])
    check(verified == tokens[:9], 'Correspondance des neuf séances A non établie')


def native(a, c, info, digest):
    png = sealed(c, a.STORE, 'A75_A4_*/A4.png', digest)
    work = png.parent
    proof = c.read(c.plain(work / 'observation.json'))
    context = c.read(c.plain(work / 'temoin.json'))
    remaining = {k:v for k,v in info['before'].items()
                 if not any(Path(k).is_relative_to(rel) for rel in a.targets(c))}
    check(proof['build'] == a.PREVIOUS and proof['id'] == 'C01' and proof['session'] == work.name
          and proof['png'] == digest and proof['restored'] == c.digest(c.plain(work / 'restored.json'))
          and proof['context'] == c.digest(work / 'temoin.json')
          and proof['game'] == [['13.0.5', '01006A800016E000']] and proof['screenshot_logged'] is True
          and context['before'] == remaining and context['exe'] == c.digest(info['copy'] / 'Ryujinx.exe')
          and a.complete_png(png), 'Témoin externe A4 à vérifier')
    return work


def original_files(a, c, info, work):
    before = info['before']
    journal = c.plain(work / 'intent.json')
    moved = journal.is_file()
    if not moved:
        journal = c.plain(work / 'backup.json')
    note = c.read(journal)
    restored = c.read(c.plain(work / 'restored.json'))
    check(note['sd'] == str(info['sd']) and note['before'] == before == restored['before'] == restored['after'],
          'Inventaire ou destination différent')
    if moved:
        check(restored['intent'] == c.digest(journal), 'Journal de restauration différent')
        for rel in a.targets(c):
            copied = a.contents(c, c.plain(work / 'sauvegarde' / rel.name))
            inventory = {(rel / k).as_posix():v for k,v in copied.items() if v is not None}
            check(copied == note['files'][rel.name]
                  and inventory == {k:v for k,v in before.items() if Path(k).is_relative_to(rel)},
                  'Sauvegarde différente • ' + rel.name)
    else:
        check(restored['backups_kept'] is True and restored['build'] == note['build']
              and c.digest(c.plain(work / 'original.nro')) == before[c.LIVE.as_posix()],
              'Sauvegarde du Live différente')


def all_restorations(a, c, info, expected):
    # Inclure les interruptions, y compris les anciens candidats, sans les compter comme essais conformes.
    folders = {f.parent for prefix in ('A75_*/', 'A75_*/*/')
               for target in ('intent.json', 'backup.json', 'restored.json')
               for f in a.STORE.glob(prefix + target)}
    failures = []
    for work in sorted(folders):
        try:
            original_files(a, c, info, work)
        except (ValueError, KeyError, TypeError, OSError) as exc:
            label = str(exc)[:96] if isinstance(exc, (ValueError, KeyError)) else type(exc).__name__
            if isinstance(exc, OSError) and exc.filename:
                label += ' • ' + Path(exc.filename).name
            failures.append(work.relative_to(a.STORE).as_posix() + ' • ' + label)
    check(expected.issubset(folders), 'Justificatif de restauration manquant')
    check(c.inventory(info['sd']) == info['before'] == c.inventory(info['source'])
          and not any(c.plain(path / c.ARM).exists() for path in (info['source'], info['sd'])),
          'Inventaire final différent ou mesure encore armée')
    return len(folders), failures


def sessions(a, c, info, tokens):
    check(len(tokens) == len(set(tokens)) == 41, 'Une séance retenue manque ou sert deux fois')
    wanted = set(tokens)
    archive = {}
    for path in a.STORE.glob('A75_*/*/pilot/plan.json'):
        pair = c.read(c.plain(path))['config']
        if pair['run'] not in wanted:
            continue
        check(pair['run'] not in archive and pair['build'] == a.REV, 'Séance dupliquée ou étrangère')
        archive[pair['run']] = path.parent.parent
    check(set(archive) == wanted, 'Les 41 séances ne sont pas toutes localisées')
    expired, started, pilots = [], {}, set()
    for token, work in archive.items():
        out = work / 'pilot'
        plan = c.load_plan(c.plain(out))
        end = c.read(c.plain(out / 'finish.json'))
        diag = c.plain(out / 'diag.txt')
        check(plan['sd'] == str(info['sd']) and end['diag'] == c.digest(diag)
              and end['plan'] == c.digest(out / 'plan.json') and not end['cancelled']
              and end['after'] == plan['before'] and end['removed'] is True,
              'Archive altérée ou autre copie')
        if plan['mode'] != 'standalone':
            check(plan['before'][c.LIVE.as_posix()] == info['candidate'], 'Live différent')
            if b'NRO2 Live timeout or oversized frame' in diag.read_bytes():
                expired.append(work.name)
        else:
            check(c.LIVE.as_posix() not in plan['before'], 'Live présent en autonome')
        started[token] = plugins(c, work)
        pilots.add(end['diag'])
    check(len(pilots) == 41, 'Deux dossiers contiennent le même diagnostic')
    return set(archive.values()), expired, started


def plugins(c, work):
    path = c.plain(work / 'console-ryujinx.log')
    if not path.is_file():
        return set()
    names = set()
    with path.open(encoding='utf-8-sig', errors='replace') as stream:
        for line in stream:
            if '[PluginManager] Running `main` for ' in line:
                names.add(line.strip().rsplit('/', 1)[-1].lower())
    return names


def scan(h, d, c, p, e, digest, witness):
    a = h.a
    check(a.STORE == d.a.STORE and a.REV == d.a.REV == a.CANDIDATE, 'Candidat ou dossier différent')
    with redirect_stdout(io.StringIO()):
        info, reports, link = load_checks(h, c, p, e, digest)
    facts = reports[-1]['facts']
    exits = [i for i, record in enumerate(reports, 1) if record['exit']]
    print(f"Charge • sept mesures recalculées. {facts['installed']} confirmations sur la longue, "
          f"{facts['restored']} retours. Sorties anormales après mesure {exits}.", flush=True)
    with redirect_stdout(io.StringIO()):
        last = transitions(h, c, info, link)
    print('D1, deux tirs D2 et flash relus. C21 • deux ouvertures et deux retours. '
          'Une ouverture seule est refusée.', flush=True)
    print('Relecture des combats et des témoins, sans relancer le jeu…', flush=True)
    with redirect_stdout(io.StringIO()):
        ac, b = previous_cases(d, c, info)
    print('C • huit scénarios et pause séparée. B • quatre paires et contrôles relus. '
          'Réponse négative conservée, aucun son ni effet déduit du journal.', flush=True)
    with redirect_stdout(io.StringIO()):
        review_a(d, c, info, ac)
    print('A • neuf séances recalculées. C08 • remplacement explicite, sans réouverture de projet. '
          'C22 • deux démarrages BA identiques sans priorité.', flush=True)
    control = native(a, c, info, witness)
    accepted = ac + b + last + [r['run'] for r in reports]
    dirs, alerts, starts = sessions(a, c, info, accepted)
    print('41 séances distinctes sur le candidat ' + a.REV[:12] + ' et un témoin A4 externe sans Visionary.')
    print('G07 • mentions « expiration ou trame trop grande » en Live • ' + str(alerts or 'aucune')
          + '. Expiration silencieuse non certifiée par cette lecture.')
    external = plugins(c, control)
    for name in ('libarcropolis.nro', 'libsmashline_plugin.nro', 'libnro_hook.nro'):
        print(f"C24 • {name} • démarrage journalisé en A4 {'oui' if name in external else 'non établi'}, "
              f"sur le candidat {sum(name in x for x in starts.values())}/41.")
    print('Vérification des sauvegardes et des inventaires, interruptions comprises…', flush=True)
    count, missing = all_restorations(a, c, info, dirs | {control})
    print(f'Inventaires actuels de la source et de la copie conformes. '
          f'Restaurations documentées et sauvegardes relues {count-len(missing)}/{count}.')
    if missing:
        print('À examiner • ' + ' | '.join(missing[:8]))
        raise ValueError('Restauration globale encore à documenter')
    c.closed()
    print('Relecture terminée. Aucun verdict de fusion. Envoie ce bilan, sans relancer.')


def main(digest, witness):
    os.environ['GIT_OPTIONAL_LOCKS'] = '0'
    print('Lecture seule • garde Ryujinx et Visionary fermés. Aucun envoi de données.', flush=True)
    try:
        with TemporaryDirectory() as folder:
            h, d = readers(Path(folder))
            c, _, p = h.a.load_code()
            c.closed()
            scan(h, d, c, p, h.short.engine(c), digest, witness)
    except Exception as exc:
        import traceback
        frame = traceback.extract_tb(exc.__traceback__)[-1]
        print('À vérifier •', type(exc).__name__, str(exc)[:240], '•', Path(frame.filename).name, frame.lineno)
        raise SystemExit('Relecture incomplète. Envoie ce bilan, sans relancer le jeu.') from None
