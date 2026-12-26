"""Relecture locale des séances historiques. Ne modifie ni les archives ni l'installation."""
from collections import Counter
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import re
import shutil
import sys


BUILD = '1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89'
READER = '52be5db8e9f5c5532a2a7864f993b5d5b06a7366'
FILES = {
    'capture.py': '290994a13c77db8260bb8498938d8f0260652ef31317f6133db8fe3e9022ef65',
    'campaign.py': '71b1eb1b1e76fd1ad9bbac38fac744086ead505e6575d2243025834c69a7b15f',
    'playback.py': '71bec211eb9f94c7d346a0026718272b61d52c8e03c0e00e6a5ac5dc7d109d47',
    'scenarios.py': '6cb02ebbb6e76c0154c7ea418ce05bc8eb176991ee08e2298eb153f2a5625747',
    'endurance.py': '3b729765b07ee9ef1a6af81e8f2e182d36fbb86be51a56e2ce00a99c2df38fa0',
    'parity.py': '2caa6a28d44e56db35734113b40513686c448d8f64384de6834819ce177b00aa',
    'groups.py': '774c8248312f540ce2563ba8006a29794ee5d03647f8dbd9ba1dfc5ef6b9b5a3',
    'restoration.py': '962376d4479428cf922c33c051c52945dba5218b8e4b32a0662d6da2558552bf',
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def readers(tmp):
    folder = tmp/'source/tests/nro3/validation'
    folder.mkdir(parents=True)
    for name,pin in FILES.items():
        url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{READER}/tests/nro3/validation/{name}'
        with urlopen(url,timeout=30) as reply:
            data = reply.read(300000)
        require(sha256(data).hexdigest() == pin, 'Lecteur différent • '+name)
        (folder/name).write_bytes(data)
    sys.path.insert(0,str(folder))


def locate(c, root, seal):
    require(re.fullmatch('[a-f0-9]{64}',seal), 'Empreinte invalide')
    found = [p for p in root.glob('A75_Exports_*/bilan.json') if c.digest(c.plain(p)) == seal]
    require(len(found)==1,'Bilan des exports absent ou dupliqué')
    report = c.read(found[0])
    path = c.plain(found[0].with_name('perimetre.json'))
    require(c.digest(path) == report['scope'], 'Inventaire historique modifié')
    scope = c.read(path)
    kept,linked = scope['retained'],report['sessions']
    require(scope['original']==BUILD and len(kept)==26 and len(linked)==14
            and not set(kept).intersection(linked), 'Périmètre différent')
    wanted = {k:v[-1] for k,v in {**kept,**linked}.items()}
    folders,labels = {},{}
    for path in sorted(root.glob('A75_*/*/pilot/plan.json')):
        token = c.read(c.plain(path))['config']['run']
        if token not in wanted:
            continue
        pilot = path.parent
        plan = c.load_plan(pilot)
        finish = c.plain(pilot/'finish.json')
        require(token not in folders and plan['config']['build']==BUILD and c.digest(finish)==wanted[token]
                and c.read(finish)['plan']==c.digest(path), 'Séance changée ou dupliquée')
        if token in kept:
            label,mode,project,before,ids,_ = kept[token]
            require((mode,project,before,ids)==tuple(plan[k] for k in ('mode','project','before','registered')),
                    'Inventaire différent')
            label = 'A' if label.startswith('A') else 'C' if label=='C avec pilote' else label
        else:
            label,kind,_ = linked[token]
            require(report['exports'][label]['project']==plan['project'],'Projet différent')
            if kind.startswith('B '):
                label = 'B'
        folders[token], labels[token] = pilot.parent,label
    require(set(folders)==set(wanted) and Counter(labels.values())==
            {'A':9,'B':12,'C':9,'Charge':7,'D1':1,'D2F':1,'D2 sans paquet':1},
            'Les 40 séances historiques ne sont pas toutes identifiées')
    return [(path,labels[k]) for k,path in folders.items()]


def backup(c, restore, work, plan):
    moved = c.plain(work/'intent.json')
    journal = moved if moved.is_file() else c.plain(work/'backup.json')
    info,ack = c.read(journal),c.read(c.plain(work/'restored.json'))
    before = info['before']
    restore.inventory(before)
    restore.inventory(plan['before'])
    require(info['build']==BUILD and info['sd']==plan['sd'] and before==ack['before']==ack['after'],
            'Destination ou restauration différente')
    if moved.is_file():
        require(ack['intent']==c.digest(moved),'Journal de restauration différent')
        restore.moved_files(work,info,plan['before'])
    else:
        require(ack['build']==BUILD and ack['backups_kept'] is True
                and c.digest(c.plain(work/'original.nro'))==before[c.LIVE.as_posix()]
                and plan['before']=={**before,c.LIVE.as_posix():info['candidate']},'Sauvegarde du Live différente')
    return before


def trial_files(c, work, path, plan):
    # Le lecteur de clôture attend les pièces du pilote et du lanceur dans un même dossier.
    path.mkdir()
    for name in ('client.json','finish.json','modproject.json'):
        file = c.plain(work/'pilot'/name)
        if file.is_file():
            shutil.copyfile(file,path/name)
    for name in ('observation.json','gestes.json','session.json','console-ryujinx.log','priorite.json'):
        file = c.plain(work/name)
        if file.is_file():
            shutil.copyfile(file,path/name)
    for sub in ('package','paquet','Visionary75Test1','Visionary75Test2','Visionary75Test3'):
        file = c.plain(work/sub/'runtime_rules.json')
        if file.is_file():
            identity = c.read(file)['id']
            require(re.fullmatch('[a-f0-9]{32}',identity) and identity in plan['registered'],
                    'Identité étrangère au plan')
            shutil.copyfile(file,path/(identity+'.json'))


def impacts(c, stage, path, rows):
    log = c.read(path/'client.json')
    for n,entry in enumerate(log['sent'],1):
        if 'first' not in entry or 'stop' not in entry or stage == 'A5' and n <= 3:
            continue
        span = rows[entry['first']-1:entry['stop']-1]
        cpu = [r for r in span if r['event']=='fighter' and r['data']['kind']==0]
        hits = [r for r in span if r['event']=='fighter' and r['data']['kind']==6 and r['data']['hit']]
        changes = [(a,b) for a,b in zip(cpu,cpu[1:]) if a['data']['damage']!=b['data']['damage']]
        pauses = [r for r in cpu if r['data']['stopped']]
        points = [(b['seq'],round(a['data']['damage'],3),round(b['data']['damage'],3),
                   'même passage' if a['tick']==b['tick'] else 'passages distincts')
                  for a,b in changes[:5]]
        print(stage,n,'• Mario (relevé, avant, après, chronologie)',points,
              '• début arrêt',pauses[0]['seq'] if pauses else None,
              '• durée',len({r['tick'] for r in pauses}),'• contact Kirby',
              round(hits[0]['data']['frame'],4) if hits else None)


def flight(c, label, path, rows):
    log = c.read(path/'client.json')
    jump = [r['data'] for r in rows[log['jump']-1:log['shot']-1]
            if r['event']=='fighter' and r['data']['costume']==1]
    land = next((i for i,d in enumerate(jump) if not d['air']),len(jump))
    print(label,'• relevés en vol',land,'• verrouillés en vol',sum(d['locked'] for d in jump[:land]),
          '• compteur',[d['timer'] for d in jump if d['timer'] is not None][:16],
          '• verrou aux trois premiers relevés au sol',[int(d['locked']) for d in jump[land:land+3]])


def run(root, tmp, seal, targeted=False):
    import campaign as c
    import endurance, groups, parity, restoration, scenarios
    root = c.plain(root)
    folders = locate(c,root,seal)
    print('Version historique',BUILD[:12],'• 40 séances localisées. Relecture sans lancement.',flush=True)
    if targeted:
        folders = [(w,g) for w,g in folders if g in ('D1','D2 sans paquet','D2F')
                   or (g=='A' and w.name in ('A5','E3','E4'))]
        require(len(folders)==6,'Sélection des archives incomplète')
        print('Relecture ciblée • A5, E3, E4, deux tirs D2 et archive du flash.',flush=True)
    failures = []
    def attempt(label, read):
        try:
            read()
            print(label,'• relecture réussie',flush=True)
        except (ValueError,TypeError,KeyError,IndexError,AttributeError,OSError,ArithmeticError) as exc:
            failures.append(label)
            detail = type(exc).__name__ if isinstance(exc,OSError) else str(exc)[:155]
            if isinstance(exc,OSError) and exc.filename:
                detail += ' • '+Path(exc.filename).name
            print(label,'• à examiner •',detail,flush=True)

    def verify_backups():
        before = None
        for work,_ in folders:
            plan = c.load_plan(work/'pilot')
            original = backup(c,restoration,work,plan)
            require(before is None or before==original,'Inventaires initiaux différents')
            before = original
    attempt(f'Sauvegardes et restaurations des {len(folders)} séances',verify_backups)
    def paths(label):
        return [work for work,group in folders if group==label]
    def trial(work):
        return c.verify(work/'pilot',BUILD)
    for group in (() if targeted else ('A','C')):
        attempt('Situations '+group,lambda:groups.verify_group('BSD-'+group,[trial(w) for w in paths(group)]))

    def cases(key, stages):
        chosen = {w.name:w for w in paths('A')}
        require(len(chosen)==(3 if targeted else 9) and all(name in chosen for name in stages),'Dossier de séance absent')
        runs = []
        for stage in stages:
            path = tmp/stage
            work = chosen[stage]
            plan,rows = trial(work)
            runs.append((plan,rows))
            trial_files(c,work,path,plan)
            shutil.copyfile(c.plain(work/'pilot'/'diag.txt'),path/'diag.txt')
            if stage in ('A5','E3','E4'):
                impacts(c,stage,path,rows)
            if stage=='A3':
                for mod in ('dr_mario','marth'):
                    file = c.plain(chosen['A5']/'sauvegarde'/mod/'runtime_rules.json')
                    identity = c.read(file)['id']
                    require(re.fullmatch('[a-f0-9]{32}',identity) and identity in plan['registered'],
                            'Manifeste archivé étranger à A3')
                    shutil.copyfile(file,path/(identity+'.json'))
        scenarios.verify_scenario(tmp,key,[tmp/n/'client.json' for n in stages],stages,runs,BUILD)
    for key,stages in [('C13',['A1']),('C09',['A3']),('C11',['A5']),('C05',['E3','E4'])]:
        if targeted and key not in ('C11','C05'):
            continue
        attempt(key+' • '+', '.join(stages),lambda:cases(key,stages))

    def load():
        sessions = [w/'pilot' for w in paths('Charge')]
        results = endurance.compare_load(sessions,BUILD)
        require(len(results)==7,'Comparaison des sept mesures incomplète')
    if not targeted:
        attempt('Six mesures courtes et endurance',load)

    def compare():
        chosen, others = {},[]
        for work in paths('B'):
            path = c.plain(work/'conforme.json')
            if not path.is_file():
                others.append(work)
                continue
            doc = c.read(path)
            if 'reference' in doc['key']:
                others.append(work)
                continue
            require(work.name not in chosen and work.name in names,'Paire principale ambiguë')
            require(all(doc['files'][n]==c.digest(c.plain(work/n))
                        for n in ('gestes.json','observation.json','pilot/finish.json')),
                    'Geste ou observation principale modifiés')
            chosen[work.name] = work
        require(set(chosen)==set(names) and len(others)==4,'Contrôles ou paire absents')
        runs = []
        for name in names:
            work = chosen[name]
            runs.append(trial(work))
            trial_files(c,work,tmp/name,runs[-1][0])
        parity.verify_pairs(tmp,names,runs,[tmp/name/'observation.json' for name in names])
        for work in others:
            plan,_ = trial(work)
            p = c.plain(work/'observation.json')
            if p.is_file():
                answer = c.read(p)
                require(answer['run']==plan['config']['run'],'Réponse de contrôle étrangère')
                if answer['confirmed'] is not True:
                    print(answer['case'],'• réponse de contrôle non confirmée conservée.')
    names = [f'B{i}_{mode}' for i in range(1,5) for mode in ('live','standalone')]
    if not targeted:
        attempt('Quatre paires B et lecture des quatre compléments',compare)
        print('B4 • feu non confirmé lors de la reprise. Aucun rendu ni son déduit des mesures.')

    def restart():
        runs = []
        labels = ['D1','D2 sans paquet']
        for name in labels:
            work, = paths(name)
            runs.append(trial(work))
            trial_files(c,work,tmp/name,runs[-1][0])
            shutil.copyfile(c.plain(work/'pilot'/'diag.txt'),tmp/name/'diag.txt')
            flight(c,name,tmp/name,runs[-1][1])
        scenarios.verify_scenario(tmp,'BSD-D',[tmp/n/'client.json' for n in labels],labels,runs,BUILD)
    attempt('D2 avec et sans paquet',restart)
    def complement():
        flash, = paths('D2F')
        trial(flash)
    attempt('Intégrité du complément flash',complement)
    print('Lecture terminée • groupes à examiner',failures,'• aucune séance reclassée. Aucun verdict de clôture.')
    return not failures


if __name__ == '__main__':
    try:
        print('Archives seules • aucun lancement, déploiement ou envoi de données de test.',flush=True)
        with TemporaryDirectory() as d:
            readers(Path(d))
            require(sys.argv[2:] in ([],['--cible']),'Option inconnue')
            if not run(Path.home()/'Desktop/Visionary_Test/validation',Path(d),sys.argv[1],bool(sys.argv[2:])):
                sys.exit(1)
    except Exception as error:
        print('Lecture interrompue •',type(error).__name__,str(error)[:155])
        sys.exit(1)
