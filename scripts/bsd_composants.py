"""Inventaire hors jeu des dépendances des séances. Aucun changement de révision des preuves."""
from collections import Counter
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


BEFORE = '1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89'
AFTER = '1be485b00715c32311f30b1e097ef46f2245eb1d'
TOOLS = 'a0c970a80b1003c9470c6b5b96c9543a9c5df96b'
READERS = {
    'bsd_ecarts.py': 'c510b58476ec1cc6be82cb40bdddf9ee0d9d6802b10bafd090035a16a66bba48',
    'bsd_bilan.py': '1be34dab695f1a1832c4a3308c9a3393cc037dcd919c30efd4288a169754a897',
}
# Mêmes sources de mesure aux deux révisions. Le lecteur de clôture est distinct.
MODULES = {
    'campaign': '71b1eb1b1e76fd1ad9bbac38fac744086ead505e6575d2243025834c69a7b15f',
    'playback': '71bec211eb9f94c7d346a0026718272b61d52c8e03c0e00e6a5ac5dc7d109d47',
    'pilot': 'e7b04572d84dfe8b373973264b2f4c13b611ec813e4a44e016375fb38150c902',
    'capture': '290994a13c77db8260bb8498938d8f0260652ef31317f6133db8fe3e9022ef65',
    'endurance': '3b729765b07ee9ef1a6af81e8f2e182d36fbb86be51a56e2ce00a99c2df38fa0',
}
THIRD_PARTY = {'libarcropolis.nro', 'libsmashline_plugin.nro', 'libnro_hook.nro'}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def reader(name):
    with urlopen(f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{TOOLS}/scripts/{name}',
                 timeout=30) as reply:
        data = reply.read(1024 * 1024)
    check(sha256(data).hexdigest() == READERS[name], 'Lecteur différent • '+name)
    mod = types.ModuleType(name[:-3])
    exec(compile(data, name, 'exec'), vars(mod))
    return mod


def stamp(value):
    return sha256(json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False).encode()).hexdigest()


def compare(seal):
    r = reader('bsd_ecarts.py')
    local = r.tool('bsd_impact_local.py')
    check((local['BEFORE'], local['AFTER']) == (BEFORE, AFTER), 'Couple de révisions différent')
    root = local['plain'](Path.home() / 'Desktop/Visionary_Test/validation')
    path = local['locate'](root, 'A75_Comparaison_*/bilan.json', seal)
    proof = local['json_file'](path)
    check(local['digest'](path.read_bytes()) == seal, 'Comparaison modifiée')
    # Le lecteur recalcule les deux comparaisons et contrôle les trois NRO originaux.
    result = r.main(seal)
    check(local['digest'](path.read_bytes()) == seal, 'Comparaison modifiée pendant la lecture')
    print('Live • archive', proof['archive']['sha256'][:16], '• témoin', proof['temoin']['sha256'][:16],
          '• candidat', proof['candidat']['sha256'][:16])
    return root, proof, result


def modules(a):
    base = a.REPO / 'tests/nro3/validation'
    for name, expected in MODULES.items():
        path = base / (name+'.py')
        check(not path.is_symlink() and path.resolve() == path
              and sha256(path.read_bytes().replace(b'\r\n', b'\n')).hexdigest() == expected,
              'Source de mesure différente • '+name)
    c, _, p = a.load_code()
    return c, p


def check_bundle(a, c, work, source, slot, before):
    folder = c.plain(work / source)
    prefix = (c.MODS / slot).as_posix()+'/'
    files = {k:v for k,v in a.contents(c,folder).items() if v is not None}
    check({k[len(prefix):]:v for k,v in before.items() if k.startswith(prefix)} == files,
          'Paquet différent du relevé initial')
    manifest = c.plain(folder / 'runtime_rules.json')
    image = c.plain(folder / 'plugin.nro').read_bytes()
    a.verify_package(image, manifest.read_bytes())
    doc = c.read(manifest)
    check(re.fullmatch('[a-f0-9]{32}',doc['id']) and doc['abi'] == 1, 'Identité ou format de paquet différent')
    return doc['id'], stamp(files)


def classify(a, c, family, work, plan, base, usual):
    before, ids, mode = plan['before'], plan['registered'], plan['mode']
    live = c.LIVE.as_posix()
    check(mode in ('off','live','standalone') and isinstance(ids,list) and len(ids)==len(set(ids)),
          'Mode ou inscriptions ambigus')
    check((mode=='standalone' and live not in before)
          or (mode!='standalone' and before.get(live)==base[live]), 'Live ou mode différent')
    if family=='A' and before==usual:
        check(mode=='live' and len(ids)==2, 'Deux paquets habituels attendus')
        return 'A1–A3 avec les mods habituels', []
    if not ids:
        check(before == base and (mode=='live' or family=='charge' and mode=='off'),
              'Inventaire du Live seul différent')
        labels = {'C':'C avec pilote', 'charge':'Charge', 'B':'B Live',
                  'D2 sans paquet':'D2 sans paquet', 'éditeur':'Éditeur réel'}
        check(family in labels,'Séance sans paquet inattendue')
        return labels[family], []
    if family=='A' and mode=='live':
        pairs = [('paquet',a.TEST_MOD)] if len(ids)==1 else [(n,n) for n in a.A6_BINS[:len(ids)]]
        label = 'A5–A6 avec paquets de test'
    elif family=='B' and mode=='standalone' and len(ids)==1:
        pairs = [('package', 'Visionary75Parity')]
        label = 'B autonome'
    elif family in ('D2 avec paquet','D2 flash') and mode=='live' and len(ids)==1:
        # L'inventaire de chaque hybride a été contrôlé séparément à la relecture.
        slots = [Path(k).parent for k in before if k not in base and Path(k).name=='runtime_rules.json']
        check(len(slots)==1 and slots[0].parent==c.MODS, 'Répertoire de l’hybride ambigu')
        pairs = [('package', slots[0].name)]
        label = 'D2 hybrides'
    else:
        raise ValueError('Combinaison de paquets inattendue')
    packages = [check_bundle(a,c,work,source,slot,before) for source,slot in pairs]
    check(sorted(ids)==sorted(k for k,_ in packages), 'Manifeste sans inscription correspondante')
    expected = dict(base)
    if mode=='standalone':
        del expected[live]
    if family=='A' and c.PRIORITIES.as_posix() in before:
        expected[c.PRIORITIES.as_posix()] = c.digest(c.plain(work/'priorite.json'))
    for _,slot in pairs:
        prefix = (c.MODS / slot).as_posix()+'/'
        expected.update({k:v for k,v in before.items() if k.startswith(prefix)})
    check(before==expected,'Écart hors du ou des paquets attendus')
    return label, [value for _,value in packages]


def inventory(h, c, info, groups, folders, starts):
    base = h.d2.expected(c,info,False)
    usual = dict(info['before'])
    usual[c.LIVE.as_posix()] = info['candidate']
    check(base!=usual and all(re.fullmatch('[a-f0-9]{64}', base[(c.PLUGINS/x).as_posix()])
                             for x in THIRD_PARTY), 'Inventaire de référence incomplet')
    labels, packages, ledger = Counter(), {}, {}
    sequence = [run for _,runs in groups for run in runs]
    family = {run:label for label,runs in groups for run in runs}
    check(len(sequence)==len(family)==len(folders)==41 and set(family)==set(starts),
          'Séances en double ou absentes')
    for work in sorted(folders):
        pilot = c.plain(work/'pilot')
        plan = c.load_plan(pilot)
        run = plan['config']['run']
        check(run in family and run not in ledger and plan['config']['build']==BEFORE
              and THIRD_PARTY <= starts[run], 'Archive ou démarrage des modules tiers à contrôler')
        try:
            label, fingerprints = classify(h.a,c,family[run],work,plan,base,usual)
        except (ValueError, KeyError, OSError, TypeError) as exc:
            raise ValueError(f"{family[run]} • {work.name} • {exc}") from exc
        labels[label] += 1
        if fingerprints:
            packages.setdefault(label, set()).update(fingerprints)
        ledger[run] = [label, plan['mode'], plan['project'], plan['before'], plan['registered'],
                       c.digest(c.plain(pilot/'finish.json'))]
    check(set(ledger)==set(sequence), 'Autre série de séances')
    for label, count in sorted(labels.items()):
        detail = f' • {len(packages[label])} paquet(s) distinct(s)' if label in packages else ''
        print(f'{label} • {count} séance(s)'+detail)
    print('Empreinte de l’inventaire',stamp([BEFORE,AFTER,ledger]))
    print('Projets et commandes de B à comparer avec les sorties de l’éditeur corrigé.')
    print('La relance de l’ancien éditeur ne valide pas le nouveau.')
    return ledger


def review(b, h, d, root, proof, established):
    a = h.a
    check(a.STORE==d.a.STORE==root and a.REV==d.a.REV==BEFORE, 'Dossier ou version des lecteurs différent')
    c, p = modules(a)
    c.closed()
    print('Relecture des sept mesures, des deux tirs, du flash et de la relance…',flush=True)
    with redirect_stdout(io.StringIO()):
        info, reports, link = b.load_checks(h,c,p,h.short.engine(c),proof['bilan_charge'])
    check(info['candidate']==proof['archive']['sha256'] and len(reports)==7,
          'Live différent de la comparaison ou charge incomplète')
    long = reports[-1]['facts']
    exits = [i for i,r in enumerate(reports,1) if r['exit']]
    print('Charge sur la version d’origine •',long['installed'],'installations •',long['restored'],
          'retours • sorties anormales après mesure',exits,flush=True)
    with redirect_stdout(io.StringIO()):
        last = b.transitions(h,c,info,link)
    print('Relecture des campagnes A, B et C…',flush=True)
    with redirect_stdout(io.StringIO()):
        ac, controls = b.previous_cases(d,c,info)
        b.review_a(d,c,info,ac)
    check((len(ac),len(controls),len(last))==(18,12,4), 'Composition des campagnes différente')
    groups = [('A',ac[:9]), ('C',ac[9:]), ('B',controls),
              ('D2 avec paquet',last[:1]), ('D2 sans paquet',last[1:2]), ('D2 flash',last[2:3]),
              ('éditeur',last[3:]), ('charge',[r['run'] for r in reports])]
    tokens = [run for _,runs in groups for run in runs]
    folders, _, starts = b.sessions(a,c,info,tokens)
    ledger = inventory(h,c,info,groups,folders,starts)
    print('Vérification des sauvegardes et restaurations…',flush=True)
    total, failed = b.all_restorations(a,c,info,folders)
    check(not failed, 'Restauration à contrôler')
    c.closed()
    print('Inventaires actuels et restaurations relus •',total,'dossiers.')
    if established:
        print('Live • comparaison statique aboutie. Utilisation des mesures à décider séparément.')
    else:
        print('Live • équivalence non établie. Les résultats restent attachés à la version d’origine.')
    print('Aucune séance reclassée. Aucun verdict de clôture.')
    return ledger


def main(seal):
    os.environ['GIT_OPTIONAL_LOCKS'] = '0'
    check(re.fullmatch('[0-9a-f]{64}',seal), 'Empreinte attendue')
    print('Lecture seule • garde Visionary et Ryujinx fermés. Aucun déploiement.',flush=True)
    root, proof, established = compare(seal)
    print('Contrôle des lecteurs temporaires…',flush=True)
    b = reader('bsd_bilan.py')
    with TemporaryDirectory() as folder:
        h,d = b.readers(Path(folder))
        review(b,h,d,root,proof,established)
    return established


if __name__ == '__main__':
    try:
        if not main(sys.argv[1]):
            raise SystemExit(1)
    except Exception as exc:
        import traceback
        frame = traceback.extract_tb(exc.__traceback__)[-1]
        print('Lecture incomplète •', type(exc).__name__, str(exc)[:220], '•', Path(frame.filename).name, frame.lineno)
        raise SystemExit(1) from None
