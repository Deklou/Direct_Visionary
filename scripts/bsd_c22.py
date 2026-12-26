"""C22 sur BSD. Deux démarrages de la copie avec priorité A et les paquets BA d’A6."""
from contextlib import redirect_stdout
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import io
import json
import os
import re
import shutil
import sys
import types


EXPORTS = '453aa9a93051f364af3e51d4ca0aff27e415f6b4'
EXPORT_SHA = 'e035978a6da2dabbe83886a19784f24b7364014671c9c63cef010d4c22a7a146'
BUILD = '1be485b00715c32311f30b1e097ef46f2245eb1d'
WITNESS_SHA = 'c383d5f549ad8d4c6e67574417db2e57b73cce85e66c714a90f4fd12a98a45a1'
EXPECTED = {'jump_f_mini': 3.06, 'jump_f': 3.60}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def module(revision, name, digest):
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{revision}/{name}'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    check(sha256(raw).hexdigest() == digest, 'Lecteur différent • '+name)
    mod = types.ModuleType(Path(name).stem)
    exec(compile(raw, name, 'exec'), vars(mod))
    return mod


def review(e, m, b, h, d, c, seal):
    # La chaîne commence au bilan privé des exports. Les séances conservent leur révision.
    a = d.a
    file = b.sealed(c, a.STORE, 'A75_Exports_*/bilan.json', seal)
    report = c.read(file)
    perimeter = c.plain(file.parent/'perimetre.json')
    check(report['scope'] == c.digest(perimeter) and not report['rebuilt_nro']
          and report['new_sessions'] == [] and report['editor_restart'] is False,
          'Périmètre du bilan différent')
    record = c.read(perimeter)
    tests = e.rust_tests(d.b,h.d2.d1)
    tests['nro3.rs'] += e.SAVE_B
    check((record['original'],record['candidate']) == (e.BEFORE,BUILD)
          and report['tests'] == {k:sha256(v.encode()).hexdigest() for k,v in tests.items()}
          and len(report['logs']) == 7 and report['logs'] ==
          {x.name:c.digest(c.plain(x)) for x in file.parent.glob('*.log')},
          'Versions, tests ou journaux des exports différents')
    store, proof, established = m.compare(record['comparison'])
    check(store == a.STORE and established is True and record['live'] ==
          {k:proof[k]['sha256'] for k in ('archive','temoin','candidat')},
          'Comparaison des Live différente')
    comparison = b.sealed(c,store,'A75_Comparaison_*/bilan.json',record['comparison'])
    live = c.plain(comparison.parent/'candidat.nro')
    check(c.digest(live) == record['live']['candidat'] and
          live.read_bytes().count(('nro3-'+BUILD).encode()) == 1, 'Live du candidat absent')
    ledger = m.review(b,h,d,store,proof,True)
    prior = e.scope(m,ledger,record['inventory'])
    linked = report['sessions']
    check(prior == record['retained'] and set(linked) == {
          k for k,row in ledger.items() if row[0] in ('B Live','B autonome','D2 hybrides')},
          'Séances hors du périmètre retenu')
    for run,(name,label,finish) in linked.items():
        row = ledger[run]
        package = report['exports'][name]
        check((row[0], row[2], row[5]) == (label,package['project'],finish),
              'Rattachement du projet différent')
        if label != 'B Live':
            check(row[4] == [package['identity']] and package['archived_nro'] in row[3].values()
                  and package['files'][e.MANIFEST] in row[3].values(), 'Paquet témoin différent')
    selected = set(prior) | set(linked)
    check(len(selected) == 40 and [v[0] for k,v in ledger.items() if k not in selected] == ['Éditeur réel'],
          'Composition de la revue différente')
    history = dict(original=e.BEFORE, candidate=BUILD, exports=seal, inventory=record['inventory'],
                   retained={k:[ledger[k][0],ledger[k][5]] for k in sorted(selected)},
                   charge_exits=record['charge_exits'], replayed=[], automatic_closure=False)
    info, _ = e.archives(b,h,c,store,proof)
    snapshots = [c.read(c.plain(x)) for x in store.glob('A75_A6_*/reprise.json')]
    group = b.unique((x for x in snapshots if x['info']['build'] == e.BEFORE and
                      x['info']['candidate'] == info['candidate'] and
                      x['info']['checker'] == d.b.A_CHECKER), 'Référence A6')
    stock = b.unique((x for x in store.glob('A75_A6_*/paquets.json')
                      if c.read(c.plain(x))['info'] == group['info']), 'Paquets A6')
    bundles = c.plain(stock.parent/'paquets')
    check(a.contents(c,bundles) == c.read(stock)['files'], 'Archive A6 changée')
    # Reprendre uniquement les deux paquets effectivement installés en E3.
    ref = c.load_plan(c.plain(Path(group['a6'][0])/'pilot'))
    check(ref['config']['run'] in prior and ref['registered'] == [a.A6_IDS[x] for x in 'BA']
          and c.PRIORITIES.as_posix() in ref['before'], 'Priorité historique A6 absente')
    wanted = dict(ref['before'])
    wanted[c.LIVE.as_posix()] = c.digest(live)
    return info, live, bundles, wanted, history


def ensure_setup(a, c, info, folder):
    c.closed()
    sd = info['sd']
    check(a.isolated(c,sd) == (info['source'],info['base'],info['copy'])
          and info['copy'].name == 'Visionary75_A' and folder.parent == a.STORE
          and not {info['copy'],info['base'],a.REPO}.intersection([folder,*folder.parents])
          and sd.stat().st_dev == folder.stat().st_dev and shutil.disk_usage(folder).free >= 2*2**30,
          'Copie isolée, volume ou espace libre à vérifier')
    exe,_ = a.check_pair(c,a.STORE/'A75_Premier',info['source'],info['base'],info['copy'],sd,info['before'])
    check(exe == info['copy']/'Ryujinx.exe' and a.port_of(sd) == 7878
          and not os.path.lexists(c.plain(sd/c.PRIORITIES)), 'Cible, port ou priorité inattendue')
    return exe


def forecast(a, c, stock, expected, before, wanted):
    check(expected['slots'] == 'BA' and expected['orders'] == ['BA'] and expected['priority'] == 'A'
          and expected['damage'] == EXPECTED, 'Hypothèses du contrôle différentes')
    rules, priority = a.a6_inputs()
    staged = {k:v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in a.targets(c))}
    staged[c.LIVE.as_posix()] = wanted[c.LIVE.as_posix()]
    staged[c.PRIORITIES.as_posix()] = sha256((json.dumps(priority,sort_keys=True,indent=2)+'\n').encode()).hexdigest()
    for slot, letter in zip(a.A6_BINS,'BA'):
        package = stock/letter
        manifest = c.plain(package/'runtime_rules.json')
        check(c.read(manifest) == a.a6_manifest(letter,rules[letter]), 'Autre manifeste A6')
        a.verify_package(c.plain(package/'plugin.nro').read_bytes(),manifest.read_bytes())
        staged.update({(c.MODS/slot/k).as_posix():v for k,v in expected['packages'][letter].items()
                       if v is not None})
    check(staged == wanted, 'La composition diffère du témoin A6 en dehors du Live')


def selection(a, c, plan, entry, rows):
    # La cible est identifiée au contact. Ne pas supposer que son numéro de suivi reste
    # inchangé pendant toute la minute, ni prendre les dégâts mesurés comme objectif.
    targets = {(r['data']['object'],r['data']['serial']) for r in rows if r['event']=='fighter'
               and entry['first'] <= r['seq'] < entry['stop'] and r['data']['kind']==0
               and r['data']['costume']==0 and r['data']['stopped']}
    check(len(targets) == 1 and entry['jump'] in EXPECTED, 'Cible de l’impact ou hauteur de saut ambiguë')
    (_, serial), = targets
    (key, winner), = a.a6_inputs()[1].items()
    return dict(sha=plan['before'][c.PRIORITIES.as_posix()], key=key, applied=winner,
                target=serial, expected_delta=EXPECTED[entry['jump']])


def single_hit(rows, priority):
    life = [r['data']['damage'] for r in rows if r['event']=='fighter'
            and r['data']['serial']==priority['target']]
    changes = [round(y-x,4) for x,y in zip(life,life[1:]) if y != x]
    check(changes == [priority['expected_delta']], 'Hausse unique des dégâts non confirmée')


def guide(a, c, p, out, trace, sd):
    # Ajouter le choix dans le journal initial avant son scellement par campaign.collect.
    def save(path, log):
        check(path == out/'client.json','Autre destination du journal')
        if log['complete']:
            entry, = log['sent']
            raw = c.plain(trace.path).read_text('utf-8-sig',errors='replace')
            rows = []
            for line in raw.splitlines():
                if line.startswith('V75 '):
                    row = json.loads(line[4:])
                    check(row['run'] == log['run'] and row['seq'] == len(rows)+1, 'Capture étrangère')
                    rows.append(row)
                    if row['seq'] == entry['stop']:
                        break
            check(len(rows) == entry['stop'], 'Fin de coup manquante')
            log['priority'] = selection(a,c,trace.plan,entry,rows)
        c.write_new(path,log)
    writer = types.SimpleNamespace(read=c.read,write_new=save)
    a.a6_play(writer,p,out,trace,sd)


def one(a, b, c, p, m, folder, n, info, live, stock, wanted, previous):
    sd, before = info['sd'], info['before']
    exe = ensure_setup(a,c,info,folder)
    check(c.digest(live) == wanted[c.LIVE.as_posix()], 'Live du candidat modifié')
    settings = dict(sd=str(sd), before=before, candidate=c.digest(live))
    expected = a.a6_expected(c,3,stock,previous)
    forecast(a,c,stock,expected,before,wanted)
    spec = a.a6_spec(c,a.STORE/'A75_Premier')
    work = c.plain(folder/'E3')
    work.mkdir()
    original = c.plain(a.REPO/'tests/validation_projects/vanilla/modproject.json')
    check(c.read(original)['fighters'] == {}, 'Projet de référence non vide')
    shutil.copyfile(original,work/'modproject.json')
    diag = c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag) == c.digest(work/'diag-precedent.txt'), 'Sauvegarde du diagnostic différente')
    c.write_new(work/'scenario.json',spec)
    c.write_new(work/'attendu.json',expected)
    a.a6_label = lambda index: f'C22 • {n}/2'
    a.show(f'C22 • {n}/2', 'Garde les applications fermées. La copie démarre automatiquement.')
    def play(c,p,out,trace,sd):
        guide(a,c,p,out,trace,sd)
    try:
        inventory = a.a6_install(c,work,sd,settings,stock,live,expected)
        check(inventory == wanted, 'Paquets ou priorité différents avant lancement')
        plan, select = a.a6_prepare(c,work,sd,expected,inventory)
        status = a.capture_live(c,p,work,sd,exe,plan,play,
                 f'{n}/2 • Kirby J1, Mario CPU immobile à 0 %, premiers costumes. Terrain d’entraînement à 1x, '
                 'usure désactivée. Reste loin de Mario et attends le vert.', select=select)
    finally:
        if c.plain(work/'intent.json').exists():
            a.a6_restore(c,work,sd,settings)
            b.original_files(a,c,info,work)
        check(c.inventory(info['source']) == before == c.inventory(sd)
              and not c.plain(sd/c.ARM).exists(), 'Inventaire ou fin de mesure à vérifier')
        a.record('Copie restaurée et vérifiée. Inventaire de la source inchangé.')
    code = status & 0xFFFFFFFF
    c.write_new(work/'sortie.json',dict(exit=code))
    check(code in (0,0xC0000374), 'Sortie BSD différente à examiner')
    check(m.THIRD_PARTY <= b.plugins(c,work), 'Démarrage des modules tiers à contrôler')
    report = a.a6_review(c,work,expected,spec,settings,previous)
    out = work/'pilot'
    log = c.read(out/'client.json')
    data, rows = c.verify(out,BUILD)
    entry, = log['sent']
    check(data['before'] == wanted and log['priority'] == selection(a,c,data,entry,rows)
          and report['deltas'] == [EXPECTED[report['jump']]] and report['order'] == 'BA',
          'Effet de la priorité ou cible à vérifier')
    single_hit(rows,log['priority'])
    check(sum(r['event']=='restored' for r in rows) == 1, 'Retour à la base absent ou répété')
    c.write_new(work/'mesures.json',dict(report=report,exit_code=code,finish=c.digest(out/'finish.json'),
                restoration=c.digest(work/'restored.json'),console=c.digest(work/'console-ryujinx.log')))
    return work, report, code


def evidence(a, c, witness, root, sessions):
    names, sources, trials = [], [], []
    check(len(sessions)==2, 'Deux lancements requis')
    for index,(work,report,code) in enumerate(sessions,1):
        name = f'C22-{index}'
        path = root/name
        shutil.copytree(c.plain(work/'pilot'),path)
        check(a.contents(c,work/'pilot') == a.contents(c,path), 'Copie du relevé différente')
        shutil.copyfile(c.plain(work/'priorite.json'),path/'priorite.json')
        source = root/(name+'-client.json')
        shutil.copyfile(path/'client.json',source)
        trial = c.verify(path,BUILD)
        check(trial[0]['config']['run'] == report['run'], 'Autre séance C22')
        names.append(name)
        sources.append(source)
        trials.append(trial)
    witness.specific(root,'C22',sources,names,trials,BUILD)
    x,y = (record[1] for record in sessions)
    check(all(x[k] == y[k] for k in ('jump','deltas','order','rates','masks')),
          'Mouvement ou résultat différent au deuxième lancement')
    warnings = [i for i,(_,_,code) in enumerate(sessions,1) if code]
    item = dict(name='Redémarrage du jeu', status='verified', runs=names, evidence=[],
                expected='Deux démarrages BA de la copie, priorité de dégâts A active et même résultat.',
                observed=f"Kirby {x['jump']} sur Mario, hausse unique de {x['deltas'][0]} à chaque démarrage.",
                limit='Deux paquets A6 archivés. Sorties BSD anormales après capture '+str(warnings)+'.')
    for name,src in zip(names,sources):
        note = root/(name+'-note.json')
        c.write_new(note,dict(id='C22',build=BUILD,outcome='confirmed',expected=item['expected'],
                    observed=item['observed'],source=src.name,source_sha256=c.digest(src),
                    witness='Priorité, ordre enregistré, choix du moteur, hausse et arrêt de Mario en '+name))
        item['evidence'].append(dict(file=note.name,sha256=c.digest(note)))
    c.write_new(root/'C22.json',item)
    c.write_new(root/'bilan.json',dict(build=BUILD,scope=c.digest(root/'revue.json'),
                entry=c.digest(root/'C22.json'),abnormal=warnings,results=[
                dict(run=r['run'],work=w.relative_to(a.STORE).as_posix(),sha=c.digest(w/'mesures.json'))
                for w,r,_ in sessions]))
    a.record('C22 • '+item['observed']+' Sorties anormales après capture '+str(warnings)+'.')
    a.record('Empreinte du bilan • '+c.digest(root/'bilan.json'))
    a.show('C22 • Deux démarrages vérifiés', 'Copie restaurée. Envoie le bilan sans relancer.',
           '#ffc891' if warnings else '#8bf5bb')


def run(c, p, root, context):
    a,d = context.d.a, context.d
    check(root.parent == a.STORE and a.REV == context.e.BEFORE and d.c1.a is a,
          'Lecteur ou emplacement différent')
    c.closed()
    check(not any(a.STORE.glob('A75_C22_*/*/intent.json')), 'Un essai C22 existe déjà. Aucun rejeu automatique.')
    witness = module(BUILD,'tests/nro3/validation/witnesses.py',WITNESS_SHA)
    with redirect_stdout(io.StringIO()):
        info,live,stock,wanted,history = review(context.e,context.m,context.b,context.h,d,c,context.seal)
    c.write_new(root/'revue.json',history)
    a.record('40 séances d’origine retenues pour la revue. C21 à part. Aucun rejeu de charge.')
    a.record('Live candidat vérifié • '+c.digest(live)+' • paquets A6 archivés.')
    # Seuls les nouveaux plans portent le build du NRO de la comparaison locale.
    a.REV, a.STAGE = BUILD, 'A6'
    show = a.show
    sessions = []
    for n in (1,2):
        def display(title, detail, color='#a6cbff'):
            if title.startswith('C22') and color=='#8bf5bb' and 'Mario au sol' in detail:
                # Un second impact ou une remise à zéro invaliderait ce témoin.
                check(not detail.startswith('Remets Mario'), 'Contact hors mesure. Ne refais pas le coup.')
                gesture = ('Fais un grand saut sur place, puis A en montant.' if sessions and
                           sessions[0][1]['jump']=='jump_f' else 'Appuie une fois sur saut et A en même temps.')
                detail = 'Marche jusqu’à toucher Mario, puis relâche le stick. '+gesture+' Laisse Kirby retomber.'
            show(title,detail,color)
        a.show = display
        folder = c.plain(root.with_name(root.name+'_'+str(n)))
        folder.mkdir()
        result = one(a,context.b,c,p,context.m,folder,n,info,live,stock,wanted,[s[1] for s in sessions])
        sessions.append(result)
    evidence(a,c,witness,root,sessions)


def main(seal):
    check(os.name=='nt' and sys.version_info >= (3,10) and re.fullmatch('[a-f0-9]{64}',seal),
          'Windows, Python 3.10+ et empreinte du bilan nécessaires')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
          'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    print('C22 • garde Visionary et Ryujinx fermés. Vérification des lecteurs…',flush=True)
    e = module(EXPORTS,'scripts/bsd_exports.py',EXPORT_SHA)
    check(e.AFTER == BUILD, 'Versions différentes')
    m = e.reader()
    b = m.reader('bsd_bilan.py')
    with TemporaryDirectory() as folder:
        h,d = b.readers(Path(folder))
        ctx = types.SimpleNamespace(stage='C22', title='C22 • Deux démarrages', e=e,m=m,b=b,h=h,d=d,seal=seal)
        d.c1.run = run
        d.c1.main(ctx)


if __name__ == '__main__':
    main(*sys.argv[1:])
