"""Chercher des témoins dans les archives existantes, en lecture seule et sans lancement."""
import hashlib
import re
import sys
import types
from collections import Counter
from pathlib import Path

BUILD = '1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89'
NRO = 'd77bf5a82af16e277d98aabde9715260c557a504b1cd1ef2856e24cd4427676c'
CHECKER = 'bf5316171c8d301382779f202e98fb982c97c281152c7c1c0bfae574a08976ed'
MODULES = {
    'capture': '290994a13c77db8260bb8498938d8f0260652ef31317f6133db8fe3e9022ef65',
    'campaign': '71b1eb1b1e76fd1ad9bbac38fac744086ead505e6575d2243025834c69a7b15f',
    'playback': '71bec211eb9f94c7d346a0026718272b61d52c8e03c0e00e6a5ac5dc7d109d47',
}


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def readers(directory):
    for name, expected in MODULES.items():
        path = directory / (name + '.py')
        data = path.read_bytes().replace(b'\r\n', b'\n')
        check(hashlib.sha256(data).hexdigest() == expected, 'Lecteur différent • ' + name)
        module = types.ModuleType(name)
        module.__file__ = str(path)
        sys.modules[name] = module
        exec(compile(data, str(path), 'exec'), module.__dict__)
    return sys.modules['campaign']


def markers(rows, raw):
    counts = Counter()
    seen = 0
    partial = None
    samples = Counter()
    for line in raw.splitlines():
        if line.startswith('V75 '):
            r = rows[seen]
            seen += 1
            if r['event'] == 'installed':
                partial = (r['client'], r['generation']) if r['data']['partial'] else None
                if partial:
                    counts['projets'] += 1
            elif r['event'] == 'restored':
                partial = None
            if partial and r['event'] == 'fighter' and (r['client'], r['generation']) == partial:
                samples[r['data']['kind']] += 1
            continue
        write = re.match(r'^TRAITS [a-z0-9_]+ [a-z0-9_]+ \+0x[0-9a-f]+: .+ -> .+',line)
        cancel = line.startswith('CANCEL ') and re.search(r'\ballowed=(0x[0-9a-fA-F]+|\d+)\b',line)
        if write:
            who, field = line.split()[1:3]
            if who in ('packun','mariod','marth','mario'):
                counts['trait '+who+' '+field] += 1
            counts['ecritures'] += 1
            counts['dans'] += int(bool(partial))
        if cancel and int(cancel[1],0) > 0:
            counts['annulations'] += 1
            counts['ouvertes'] += int(bool(partial))
        # Le moteur ne consigne que le premier succès par cible d’annulation.
        if line.startswith('CANCEL target=') and ' native=true ' in line:
            counts['accords'] += 1
            if partial:
                counts['accords_partiels'] += 1
                fields = dict(re.findall(r'(\w+)=([^ ]+)',line))
                kind = int(fields["kind"])
                previous = int(fields["status"])
                after = int(fields["after"])
                if after != previous and any(r["event"] == "fighter" and
                        (r["client"],r["generation"]) == partial and r["data"]["kind"] == kind
                        and r["data"]["status"] == after for r in rows[seen:seen+12]):
                    counts['transition'] += 1
        if partial and line.startswith('CANCEL '):
            target = re.search(r'\bkind=(\d+)\b',line)
            if target:
                counts['annulation type '+str(int(target[1]))] += 1
            counts['traces'] += 1
    check(seen == len(rows), 'Nombre de lignes différent du journal relu')
    return counts, samples


def review(c, store):
    summaries = [c.read(c.plain(f)) for f in store.glob('A75_A6_*/reprise.json')]
    found = [s for s in summaries if s['info']['build'] == BUILD and s['info']['checker'] == CHECKER
             and s['info']['candidate'] == NRO]
    check(len(found) == 1, 'Référence du groupe A absente ou ambiguë')
    group = found[0]['groupe']
    paths = {k:c.plain(Path(v)) for k,v in group.items()}
    check(set(paths) == {'A1','A2','A3','A5'} and all(p.parent.parent==store and p.name==k
          for k,p in paths.items()), 'Dossiers du groupe A inattendus')
    runs, manifests = set(), {}
    for case in ('A1','A2','A3'):
        folder = paths[case]
        out = c.plain(folder/'pilot')
        plan, rows = c.verify(out,BUILD)
        proof = c.read(c.plain(folder/'mesures.json'))
        log = c.read(c.plain(out/'client.json'))
        run = plan['config']['run']
        check(run not in runs and proof['run']==run==log['run'] and not proof['issues']
              and proof['finish']==c.digest(c.plain(out/'finish.json')) and plan['mode']=='live'
              and plan['before'][c.LIVE.as_posix()]==NRO and len(set(plan['registered']))==2,
              'Séance ou empreinte différente • '+case)
        runs.add(run)
        current = {}
        for folder_name in ['dr_mario','marth']:
            saved = c.plain(paths['A5']/'sauvegarde'/folder_name/'runtime_rules.json')
            key = (c.MODS/folder_name/'runtime_rules.json').as_posix()
            check(c.digest(saved)==plan['before'][key], 'Manifeste archivé différent')
            package = c.read(saved)
            current[package['id']] = package['rules']
        check(set(plan['registered'])==set(current) and (not manifests or manifests==current),
              'Inscriptions différentes')
        manifests=current
        m, kinds = markers(rows,c.plain(out/'diag.txt').read_text('utf-8-sig'))
        if case=='A1':
            check(log['conflict']['ids']==[0] and plan['config']['kind']==81 and m['projets'],
                  'Conflit de la cape non identifié')
        print(f"{case} • projets partiels {m['projets']} • traits écrits {m['ecritures']} dont {m['dans']} "
              f"pendant ces projets • annulations permises {m['annulations']} dont {m['ouvertes']} "
              f"pendant ces projets • traces d’annulation pendant le conflit {m['traces']} • "
              f"types observés pendant le conflit {sorted(kinds)}")
        print(f"{case} • accords natifs journalisés {m['accords']} dont {m['accords_partiels']} pendant "
              f"le conflit • statut différent retrouvé dans les relevés suivants {m['transition']}")
        for tag in sorted(m):
            if tag.startswith(('trait ', 'annulation type ')):
                print(f'{case} • {tag} • {m[tag]}')
    for field in ('trait_rules','cancel_rules_scoped'):
        base = [r for package in manifests.values() for r in package.get(field,[])]
        print(f"Base des deux paquets • {field} • {len(base)} règle(s).")
        for name in ('mario','packun','mariod','marth'):
            group = [r for r in base if r.get('fighter')==name]
            if group:
                print(name,len(group),'dont actives',sum(r.get('enabled',True) is True for r in group))
    print("C07 • les compteurs repèrent des indices. Une écriture antérieure peut rester active. "
          "Les traces de succès sont limitées. Un zéro ne suffit pas à exclure une exécution.")


def main():
    home = Path.home()/'Desktop'
    c = readers(home/'Direct_Visionary_Test/tests/nro3/validation')
    print("C07 • archives A1 à A3 et sauvegardes de A5 uniquement. Aucun lancement ni déploiement.")
    review(c,c.plain(home/'Visionary_Test/validation'))
    print("Lecture terminée. Copie ce bilan, sans relancer le jeu.")


if __name__ == '__main__':
    main()
