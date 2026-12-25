"""C2 sur la copie BSD. Retrait successif de deux règles pendant l’aérien haut de la Plante."""
from copy import deepcopy
import hashlib
import importlib.util
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c1.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='186c1fb3e1ed60f843db545fc40ac643c62c5306c0602ca7a3ab88de791a42ab':
        raise ValueError('Lanceur C différent')
    spec=importlib.util.spec_from_file_location('bsd_c1',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c1=launcher()
a,b,check=c1.a,c1.b,c1.check
PLANT=81
MOVE=b.hash40('attack_air_hi')
ACTION='Loin de Mario, fais un grand saut sur place puis une attaque aérienne vers le haut en montant. Relâche tout.'
WAIT='Relâche tout. Laisse la Plante retomber et attends le prochain signal vert.'


def expected(bones,attempt,f):
    native=7<=f<=9
    frame=dict(air=True,stopped=False,shield=False,hit=False,whole=0,attacks=int(native))
    # Les trois autres os gardent toujours leur état natif.
    changed=()
    if attempt==1 and 3<=f<=4:
        changed=bones[:2]
    elif (attempt==1 and 5<=f<=6) or (attempt==2 and 3<=f<=4):
        changed=bones[1:2]
    for bone in bones:
        frame['bone:'+str(bone)]=2 if native or bone in changed else 0
    return frame


def scenario(plan,empty):
    cfg=plan['config']
    bones=cfg['bones']
    check(cfg['kind']==PLANT and cfg['motion']==MOVE and len(bones)==len(set(bones))==5 and
          cfg['stride']==1 and len(plan['checks'])==3,'Référence de la Plante absente')
    for index in (0,2):
        test=plan['checks'][index]
        check(test['install']==index+1 and test['costume']==0 and test['commands']==[]
              and all(test['frames'][str(f)]==expected(bones,3,f) for f in range(2,13)),
              'Témoin A1 différent de la référence native')
    steps,=plan['script']['sessions']
    check(len(steps)==3 and steps[0]['message']['rules']==steps[2]['message']['rules']==empty,
          'Projet vide A1 non reconnu')
    # Comme dans HitboxRule, une catégorie omise désigne une attaque (0).
    rules=[r for r in steps[1]['message']['rules'][b.H] if r.get('category',0)==3
           and r.get('fighter_kind')==PLANT and r['motion']==MOVE and 0 in r['costume_slots']]
    check(len(rules)==5 and {r['hitbox_id'] for r in rules}==set(bones),'Cinq règles de capsule requises')
    selected=[]
    for bone in bones[:2]:
        rule=deepcopy(next(r for r in rules if r['hitbox_id']==bone))
        inj=rule['inject']
        check(rule['func']=='HIT_NODE' and not rule['suppress'] and inj['command']=='HURT_RANGE_NATIVE'
              and inj['frame']==5 and [(x['t'],x['v']) for x in inj['args']]==
              [('h',bone),('i',2),('n',9),('n',5),('n',9)],'Plage A1 non reconnue')
        # F3–F9. Après le retrait à la fin de F4, F5 et F6 précèdent le XLU du jeu.
        inj['frame']=inj['args'][3]['v']=2
        rule['costume_slots']=[0]
        selected.append(rule)
    watch=dict(kind=PLANT,motion=MOVE,bones=bones)
    updates=[]
    for i in range(3):
        msg=dict(partial_attacks_v1=True,rules=dict(empty,hitbox_rules_scoped=selected[i:]),
                 measure_v1=dict(watch,after=dict(generation=i,frame=4) if i else None))
        updates.append(dict(message=msg,expect='installed',hold=30))
    # Une fenêtre du vérificateur de la PR ne franchit pas de changement de génération.
    # Les deux fragments d'un coup sont également contrôlés ensemble dans verify().
    def fragment(n,attempt,lo,hi):
        return dict(install=n,costume=0,control=[lo],commands=[],
                    frames={str(f):expected(bones,attempt,f) for f in range(lo,hi+1)})
    checks=[fragment(1,1,2,4),fragment(2,1,5,12),fragment(2,2,2,4),fragment(3,2,5,12)]
    return dict(filter=dict(watch,ticks=5400,stride=1),registered=[],checks=checks,
                script=dict(repeat=1,sessions=[updates]))


def plant_reference(c,info):
    for path in a.STORE.glob('A75_GroupeA_*/A1/pilot/plan.json'):
        out=c.plain(path).parent
        if c.read(path)['config']['run'] not in info['runs']:
            continue
        stamp=c.read(c.plain(out.parent/'conforme.json'))
        check(stamp['stage']=='A1' and stamp['checker']==b.A_CHECKER and stamp['build']==a.REV
              and stamp['candidate']==info['candidate'] and stamp['files']==a.proof_files(c,out.parent),
              'Référence A1 différente')
        plan,_=c.verify(out,a.REV)
        check(plan['sd']==info['sd'] and plan['before'][c.LIVE.as_posix()]==info['candidate'],
              'Autre copie ou Live différent pour A1')
        empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
        return scenario(plan,empty),out/'modproject.json'
    raise ValueError('A1 validée introuvable')


def control_move(client):
    deadline=time.monotonic()+30
    while time.monotonic()<deadline:
        header,d=client.status(deadline)
        if header=='TrainingFrame' and d['generation']==3 and d['motion']==MOVE and d['frame']>=11:
            check(d['kind']==PLANT and d['costume']==0 and not d['contact'],'Dernier coup hors témoin')
            return
    raise TimeoutError('Dernier aérien haut non détecté')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    steps,=p.steps(trace.plan)
    start=time.monotonic()
    def send(client,n):
        msg=steps[n-1]['message']
        now=time.monotonic()
        entry=dict(client=client.client,generation=n,message=p.fingerprint(msg),sent_ms=round((now-start)*1000,3))
        log['sent'].append(entry)
        client.send(generation=n,**msg)
        if n>1:
            a.show(f'{n-1}/3 • À toi',ACTION,c1.GREEN)
        active=client.confirm(n,'installed',n-1)
        entry.update(active=active,result='installed',ms=round(1000*(time.monotonic()-now),3))
    def rest(client,n):
        deadline=time.monotonic()+16
        while time.monotonic()<deadline:
            header,d=client.status(deadline)
            if header=='TrainingFrame' and d['generation']==n and d['kind']==PLANT and d['costume']==0:
                if not d['air'] and d['status']==0 and not d['stopped']:
                    return
        raise TimeoutError('Retour au sol non détecté')
    try:
        a.show('C2 • Préparation','Reste loin de Mario et attends le vert.')
        with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as conn:
            client=p.Client(conn,[],False)
            client.confirm(0,'installed',0)
            send(client,1)
            trace.first_control(client,1)
            actors={b.actor(r['data']) for r in trace.recent if r['event']=='fighter'}
            check(len(actors)==2 and {t[2:] for t in actors}=={(PLANT,0),(0,0)},
                  'Plante J1, Mario CPU, premiers costumes requis')
            for n in (2,3):
                send(client,n)
                a.show(f'{n-1}/3 • Coup détecté',WAIT)
                rest(client,n)
            a.show('3/3 • À toi',ACTION,c1.GREEN)
            control_move(client)
            a.show('3/3 • Coup détecté','Relâche tout. Laisse la Plante retomber.')
            rest(client,3)
        log['complete']=True
        a.show('Trois coups détectés','Reste en entraînement sans pause, sans frapper.')
    finally:
        c.write_new(out/'client.json',log)


def verify(rows,raw,log,spec):
    client=log['sent'][0]['client']
    updates=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    check([(r['event'],r['client'],r['generation']) for r in updates]==
          [('installed',client,i) for i in (1,2,3)]+[('restored',0,0)]
          and raw.count('NRO2 Live restored base')==1 and 'HURT_RANGE failed' not in raw
          and 'HURT_RANGE restore failed' not in raw,'Changement ou restauration inattendu')
    bones=spec['filter']['bones']
    plant=[r for r in rows if r['event']=='fighter' and r['data']['kind']==PLANT]
    starts=[i for i,r in enumerate(plant) if r['data']['motion']==MOVE and r['data']['frame']==1]
    check(len(starts)==3,'Il faut trois attaques aériennes vers le haut, suivies dès F2')
    active=plant[starts[0]:starts[-1]+11]
    check(len({b.actor(r['data']) for r in active})==1,'Changement de combattant ou de vie')
    results=[]
    mapping=None
    for attempt,start in enumerate(starts,1):
        window=plant[start:start+11]
        check([r['data']['frame'] for r in window]==list(range(1,12)) and
              [r['tick']-window[0]['tick'] for r in window]==list(range(11)) and
              len({r['data']['status'] for r in window})==1,'Trou ou interruption en plein aérien')
        lo,hi=window[0]['seq'],window[-1]['seq']
        check(updates[attempt-1]['seq']<lo and hi<updates[-1]['seq'],'Coup hors publication attendue')
        if attempt<3:
            check(window[2]['seq']<updates[attempt]['seq']<window[3]['seq'],
                  'Le retrait ne se situe pas entre F4 et F5')
        others=[r['data'] for r in rows[lo-1:hi] if r['event']=='fighter' and r['data']['kind']!=PLANT]
        check(len({b.actor(d) for d in others})==1 and all(d['kind']==d['costume']==0 and
              not d['damage'] and not d['attacks'] for d in others),'CPU absent, actif ou touché')
        for f,r in enumerate(window,2):
            d=r['data']
            generation=attempt if f<=4 else min(3,attempt+1)
            check((r['client'],r['generation'])==(client,generation) and d['costume']==0
                  and d['motion']==MOVE and not d['damage'] and not d['locked'] and d['stall'] is None,
                  f'Autre acteur, état ou publication au coup {attempt} F{f}')
            parts=d['parts'] or []
            current={bone:index for bone,index,_ in parts}
            check(len(parts)==len(set(current.values()))==5 and set(current)==set(bones)
                  and all(type(i) is int and 0<=i<128 for i in current.values()),
                  'Cinq capsules distinctes requises')
            if mapping is None:
                mapping=current
            check(mapping==current,'Changement de capsule pendant le test')
            observed={**d,**{'bone:'+str(bone):v for bone,_,v in parts}}
            for field,value in expected(bones,attempt,f).items():
                check(type(observed[field]) is type(value) and observed[field]==value,
                      f'Coup {attempt} F{f} • {field} mesuré {observed[field]}, attendu {value}')
        results.append(dict(first=lo,last=hi,indices=[mapping[k] for k in bones]))
    for left,right in zip(results,results[1:]):
        check(any(left['last']<r['seq']<right['first'] and not r['data']['air']
                  and r['data']['status']==0 for r in plant),'Pas de retour au repos entre les coups')
    a.record('C2 • Deux retraits observés entre F4 et F5. Le premier préserve le second os.')
    a.record('C2 • Trois os témoins inchangés. Intangibilité des cinq os et frappe de F7 à F9. Troisième coup conforme.')
    return results


class Plant:
    stage='C2'
    title='C2 • Plante'
    instructions=('Plante J1, Mario CPU immobile, premiers costumes, à 0 %. Terrain d’entraînement. '
                  'Reste loin de Mario et attends le vert.')
    result='C2 • Deux retraits et coup témoin vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)

    def __init__(self,finish):
        check(re.fullmatch(r'[0-9a-f]{64}',finish),'Empreinte de C1 manquante')
        self.finish=finish

    def reference(self,c,info,remaining):
        refs=[f for f in a.STORE.glob('A75_C1_*/C1/pilot/finish.json') if c.digest(c.plain(f))==self.finish]
        check(len(refs)==1,'Archive C1 différente ou ambiguë')
        work=refs[0].parent.parent
        spec,project=c1.reference(c,info)
        reports=c1.review(c,work,info,spec,project,remaining)
        info['cape']=dict(finish=self.finish,reports=reports,run=c.load_plan(work/'pilot')['config']['run'])
        info['launcher']=c.digest(Path(__file__))
        a.record('C1 • Séance relue, aucun rejeu.')
        return plant_reference(c,info)


def main(finish):
    c1.main(Plant(finish))
