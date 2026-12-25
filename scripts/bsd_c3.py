"""C3. Deux aériennes avec la même publication Live, d'abord au contact puis hors de portée."""
from copy import deepcopy
import hashlib
import importlib.util
import os
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c2.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='7dbc8e3de8fdcdeee55d6d4282d928a1f8d541a80d0526a0eab9cd0eeb725e82':
        raise ValueError('Lanceur C2 différent')
    spec=importlib.util.spec_from_file_location('bsd_c2',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c2=launcher()
c1,a,b,check=c2.c1,c2.a,c2.b,c2.check
PLANT,MOVE=c2.PLANT,c2.MOVE
C2_ENGINE='ae11808356dd7ad59724f76ff7d5cb662390589c565b6dff6f82c840d2e8917f'
C2_READER='f8086406ab2b588603775c637c4b1e77979de5c00c8fe02f246c7f177b8df4ca'
ACTION='Grand saut sur place, puis une attaque aérienne vers le haut en montant. Relâche tout.'
JUMPS={b.hash40(name):value for name,value in [('jump_f',12.),('jump_b',12.),
                                                ('jump_f_mini',10.2),('jump_b_mini',10.2)]}


def scenario(plan,empty):
    # Repartir du scénario mixte complet. Aucun changement de capsule ni de cape.
    c2.scenario(plan,empty)
    mixed=plan['script']['sessions'][0][1]['message']['rules']
    rules=deepcopy([r for r in mixed[b.H] if r.get('fighter_kind')==PLANT and r.get('motion')==MOVE
                    and r.get('category',0) in (0,37) and 0 in r['costume_slots']])
    check(len(rules)==4,'Les quatre règles de frappe A1 sont requises')
    for rule in rules:
        rule['costume_slots']=[0]
    def by(cat,inj):
        found=[r for r in rules if r.get('category',0)==cat and bool(r.get('inject'))==inj]
        check(len(found)==1,'Création ou suppression de zone ambiguë')
        return found[0]
    original=by(0,False)
    keep=by(37,False)
    check(original['suppress'] and original['func']=='ATTACK' and original['hitbox_id']==0
          and original['overrides']['source_attack']==[10,85,104,0,40] and not keep['suppress']
          and keep['hitbox_id']==0 and keep['frame_start']==8.5 and keep['frame_end']==10.5,
          'Référence de frappe A1 différente')
    launch,clear=by(0,True)['inject'],by(37,True)['inject']
    args=launch['args']
    check(launch['command']=='ATTACK' and launch['frame']==3 and [x['v'] for x in args[:2]]==[0,0]
          and args[3]==dict(t='n',v=10) and args[8]==dict(t='n',v=6)
          and clear['command']=='ATTACK_CLEAR_ID' and clear['frame']==11
          and clear['args']==[dict(t='i',v=0)],'Fenêtre ou puissance de la zone A1 différente')
    # Agrandir la portée dans les deux passages. Aucun input de cancel demandé.
    args[8]['v']=35
    cancel=dict(fighter='packun',motion=MOVE,costume_slots=[0],enabled=True,target='air_n',
                condition='on_whiff',sync_combo=False,start_frame=12,end_frame=16)
    watch=dict(kind=PLANT,motion=MOVE,bones=[])
    msg=dict(partial_attacks_v1=True,measure_v1=watch,
             rules=dict(empty,hitbox_rules_scoped=rules,cancel_rules_scoped=[cancel]))
    frames={str(f):dict(air=True,shield=False,attacks=int(4<=f<=11)) for f in range(2,14)}
    control=dict(install=1,costume=0,frames=frames,control=[2,13],
                 commands=[[0,'ATTACK'],[37,'ATTACK_CLEAR_ID']])
    return dict(filter=dict(watch,ticks=5400,stride=1),registered=[],checks=[control],
                script=dict(repeat=1,sessions=[[dict(message=msg,expect='installed',hold=90)]]))


def position(rows,key,n):
    ticks=b.stable_ticks(rows,key)
    if not ticks:
        return None
    ids=sorted(ticks[max(ticks)],key=lambda actor:actor[2])
    check([i[2:] for i in ids]==[(0,0),(PLANT,0)],'Un Mario CPU et la Plante en J1, premiers costumes')
    cpu,player=ids
    final=ticks[max(ticks)]
    gap=abs(final[cpu]['x']-final[player]['x'])
    check(not final[player]['damage'] and (n==2 or not final[cpu]['damage']),
          'Dégâts avant le premier coup. Ne relance pas.')
    if (gap>16 if n==1 else gap<60):
        return False
    if any(d['air'] or d['attacks'] or d['stopped'] or abs(d['speed'])>.1
           for t in ticks.values() for d in t.values()):
        return None
    return True


def wait_ready(trace,client,n):
    deadline=time.monotonic()+70
    key=client.client,1
    shown=None
    while time.monotonic()<deadline:
        batch=trace.poll()
        check(not any(r['event'] in ('end','restored') for r in batch),'Fin prématurée de la mesure')
        ready=position(trace.recent,key,n)
        if ready:
            return
        if ready is False and shown!='move':
            title,detail=(('Va contre Mario','Marche jusqu’à toucher Mario, puis relâche le stick. Attends le vert.')
                          if n==1 else ('Éloigne-toi de Mario','Pars loin de Mario puis arrête-toi. Attends le vert.'))
            a.show(f'{n}/2 • '+title,detail)
            shown='move'
        if ready is None and shown!='wait':
            a.show(f'{n}/2 • Placement','Relâche le stick et attends le vert.')
            shown='wait'
        # Vider le flux sans piloter le jeu. Les positions proviennent du journal.
        until=time.monotonic()+.1
        while time.monotonic()<until:
            try:
                head,d=client.status(until)
            except TimeoutError:
                break
            if head=='Nro2Live':
                check(d['state']['active']==1,'Projet différent pendant le placement')
    raise TimeoutError('Placement non observé à temps')


def wait_move(client,n):
    deadline=time.monotonic()+40
    seen=False
    a.show(f'{n}/2 • À toi',ACTION,c1.GREEN)
    while time.monotonic()<deadline:
        header,d=client.status(deadline)
        if header!='TrainingFrame' or d['generation']!=1:
            continue
        check(d['kind']==PLANT and d['costume']==0,'Autre combattant au pilotage')
        if d['motion']==MOVE and not seen:
            seen=True
            a.show(f'{n}/2 • Coup détecté','Relâche tout. Laisse la Plante retomber.')
        if seen and not d['air'] and d['status']==0 and not d['stopped']:
            return
    raise TimeoutError('Aérien haut ou retour au sol non détecté')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    try:
        a.show('C3 • Préparation','Ne frappe pas. Le panneau va contrôler la distance.')
        with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as conn:
            client=p.Client(conn,[],False)
            client.confirm(0,'installed',0)
            (step,),=p.steps(trace.plan)
            msg=step['message']
            entry=dict(client=client.client,generation=1,message=p.fingerprint(msg),sent_ms=0)
            log['sent'].append(entry)
            now=time.monotonic()
            client.send(generation=1,**msg)
            active=client.confirm(1,'installed',0)
            entry.update(active=active,result='installed',ms=round(1000*(time.monotonic()-now),3))
            trace.first_control(client,1)
            for n in (1,2):
                wait_ready(trace,client,n)
                wait_move(client,n)
        log['complete']=True
        a.show('Deux coups détectés','Reste en entraînement, sans frapper ni faire pause.')
    finally:
        c.write_new(out/'client.json',log)


def cancel_windows(raw):
    # Le callback observe le combattant avant de calculer les annulations du même passage.
    seq=0
    events=[]
    for line in raw.splitlines():
        if line.startswith('V75 '):
            seq+=1
        elif line.startswith('CANCEL aerial_window '):
            d=dict(re.findall(r'(\w+)=([^ ]+)',line))
            check(int(d['kind'])==PLANT and int(d['motion'],0)==MOVE,
                  'Fenêtre d’annulation étrangère à la Plante')
            events.append((seq,float(d['frame']),int(d['allowed'],0)))
    return events


def check_contact(span,following,hit,expected):
    from capture import target_changes
    # Conserver les deux lectures de Mario si le passage de 0 aux dégâts
    # et son entrée en arrêt se produisent entre deux lectures de la Plante.
    rises=target_changes(span,following,dict(kind=0,costume=0,deltas=[expected] if hit else []))
    ds=[r['data'] for r in span]
    stopped=[]
    damaged=[]
    for i,src in enumerate(span):
        batch=[r['data'] for r in following[src['seq']]]
        if len(batch)!=1:
            check(hit and len(batch)==2 and batch[0]['damage']==0<batch[1]['damage']
                  and not batch[0]['stopped'] and batch[1]['stopped'],
                  'Relevés de Mario ambigus pendant le coup')
        if batch[-1]['stopped']:
            stopped.append(i)
        if batch[-1]['damage']>0:
            damaged.append(i)

    # Le ralentissement peut survenir sur toute la plage active. Le repérer
    # indépendamment des dégâts et du drapeau de contact.
    frames=[int(d['frame']) for d in ds]
    holds={f for prev,f in zip(frames,frames[1:]) if prev==f and 3<=f<11}
    contact=[i for i,d in enumerate(ds) if d['hit']]
    if hit:
        check(len(holds)==1,'Ralentissement absent ou multiple pendant la frappe')
        held=[i for i,f in enumerate(frames) if f in holds]
        check(contact and stopped and damaged and
              stopped==list(range(stopped[0],stopped[-1]+1)) and damaged[0]==stopped[0] and
              stopped[0] in held and contact[0] in held and
              stopped[0]-held[0]<=1 and abs(stopped[-1]-held[-1])<=1 and
              abs(contact[0]-stopped[0])<=1,
              'Dégâts, contact et arrêt de Mario non concordants')
        a.record(f"Impact • frame moteur {frames[held[0]]} • premier signal à {ds[contact[0]]['frame']:.6f}")
    else:
        check(not contact and not stopped and not holds,'Contact ou arrêt pendant le coup à vide')

    # La mesure précède la mise à jour de la mémoire dans le même callback.
    # Chaque relevé doit donc refléter le cumul des seuls relevés précédents.
    active=touched=False
    for i,d in enumerate(ds):
        state=d['whiff']
        if i or state is not None:
            check(state==[True,active,touched] and all(type(x) is bool for x in state),
                  f"Mémoire de contact inattendue à {d['frame']:.6f}")
        active |= bool(d['attacks'])
        touched |= d['hit']
    return rises,len(stopped)


def measure(rows,plant,start,n,key):
    hit=n==1
    onset=plant[start]
    src=b.actor(onset['data'])
    end=next((i for i in range(start,len(plant)) if plant[i]['data']['motion']!=MOVE),None)
    check(start>0 and end is not None,'Début ou fin de l’aérien absent')
    jump=plant[start-1]
    expected=JUMPS.get(jump['data']['motion'])
    check(expected and jump['data']['air'] and jump['data']['status']==11 and jump['tick']+1==onset['tick']
          and b.actor(jump['data'])==src,'Saut sur place non identifié avant le coup '+str(n))
    action=plant[start:end]
    span=[r for r in action if r['data']['frame']<13]
    ds=[r['data'] for r in span]
    check(span and len(span)<len(action) and span==action[:len(span)]
          and ds[0]['frame'] in (0,1) and {int(d['frame']) for d in ds}>=set(range(1,13))
          and all(y['tick']==x['tick']+1 and y['data']['frame']>=x['data']['frame']
                  for x,y in zip(span,span[1:]))
          and len({d['status'] for d in ds})==1 and all(b.actor(d)==src and d['air'] and
              not d['shield'] and not d['damage'] and d['attacks']==int(3<=d['frame']<11) for d in ds),
          f'Coup {n} incomplet, masque ou combattant différent')
    window=rows[onset['seq']-1:plant[end]['seq']-1]
    check(all((r['client'],r['generation'])==key for r in window),'Changement de projet pendant le coup')
    commands=[r for r in window if r['event']=='dispatch']
    order=[(r['data']['category'],r['data']['command'],r['data']['frame']) for r in commands]
    # Après le contact, MotionModule::frame peut conserver une fraction de frame.
    # Seul le retrait du premier coup peut porter ce résidu. Aucun arrondi des mesures.
    check(len(order)==2 and order[0]==(0,'ATTACK',3) and order[1][:2]==(37,'ATTACK_CLEAR_ID')
          and 11<=order[1][2]<=(11.001 if hit else 11),f'Coup {n} • commandes reçues {order}')
    for r,at in zip(commands,(3,11)):
        cmd=r['data']
        first=next(v for v in span if v['data']['frame']>=at)
        check((cmd['object'],cmd['kind'],cmd['costume'],cmd['motion'])==(src[0],PLANT,0,MOVE)
              and first['seq']>r['seq'] and first['tick']==r['tick']
              and first['data']['frame']==cmd['frame'],'Commande décalée ou étrangère')
    following={r['seq']:[] for r in span}
    for lo,hi in zip(span,action[1:]):
        following[lo['seq']]=[r for r in rows[lo['seq']:hi['seq']-1] if r['event']=='fighter']
    targets=[r['data'] for batch in following.values() for r in batch]
    check(len({b.actor(d) for d in targets})==1 and all(d['kind']==d['costume']==0 and not d['attacks']
          for d in targets),'Cible absente, active ou ambiguë')
    gap=abs(targets[0]['x']-ds[0]['x'])
    check((gap<=22 and targets[0]['damage']==0) if hit else gap>=48,
          f'Coup {n} • distance de départ {gap:.2f} ou dégâts initiaux inattendus')
    rises,stopped=check_contact(span,following,hit,expected)
    history=ds[-1]['whiff']
    a.record(f'Coup {n} • écart {gap:.1f} • hausses {rises} • arrêts cible {stopped} • '
             f'création à {order[0][2]}, retrait à {order[1][2]} • mémoire en fin de frappe {history}')
    return dict(first=onset['seq'],stop=plant[end]['seq'],sites=[r['data']['site'] for r in commands],
                target_span=[following[span[0]['seq']][0]['seq'],following[span[-1]['seq']][-1]['seq']],
                target=list(b.actor(targets[0])),distance=gap,damage=rises,stopped=stopped,history=history)


def between(rows,one,two,key):
    # La mémoire du contact appartient à la Plante. Son suivi doit être continu.
    interval=rows[one['first']-1:two['stop']]
    player=[r for r in interval if r['event']=='fighter' and r['data']['kind']==PLANT]
    ids={b.actor(r['data']) for r in player}
    rest=sum(one['stop']<=r['seq']<two['first'] and not r['data']['air']
             and r['data']['status']==0 for r in player)
    a.record(f"Entre les coups • commandes identiques {one['sites']==two['sites']} • "
             f"Plante {sorted(ids)} • repos au sol {rest} relevés • Mario {one['target']} → {two['target']}")
    check(one['sites']==two['sites'],f"Empreintes des commandes différentes • {one['sites']} → {two['sites']}")
    check(len(ids)==1,'Objet, segment ou costume de la Plante différent')
    check(rest>0,'Aucun retour au repos au sol entre les deux coups')
    check(all((r['client'],r['generation'])==key for r in interval),'Publication différente entre les coups')
    check(all(y['tick']==x['tick']+1 for x,y in zip(player,player[1:])),
          'Suivi discontinu de la Plante entre les coups')
    driver={r['tick']:r['data'] for r in player}

    # Chaque frappe a déjà sa propre cible continue (target_changes).
    # Examiner uniquement l'intervalle entre les deux fenêtres, bornes incluses.
    lo,hi=one['target_span'][1],two['target_span'][0]
    cpu=[r for r in rows[lo-1:hi] if r['event']=='fighter' and r['data']['kind']!=PLANT]
    identity={(r['data']['object'],r['data']['kind'],r['data']['costume']) for r in cpu}
    check(len(identity)==1 and cpu[0]['seq']==lo and cpu[-1]['seq']==hi,
          f'Autre cible ou costume entre les frappes • {sorted(identity)}')
    damage=cpu[0]['data']['damage']
    check(all(r['data']['damage']==damage and not r['data']['attacks'] for r in cpu),
          'Dégâts modifiés ou CPU actif entre les fenêtres')
    check(all(not d['attacks'] and not d['damage'] for t,d in driver.items()
              if cpu[0]['tick']<=t<=cpu[-1]['tick']),'Autre attaque ou dégâts de J1 entre les fenêtres')

    # Ledger::observe attribue un nouveau numéro après un passage sans CPU.
    # Conserver les segments distincts, sans déduire d'impact entre eux.
    next_serial=max(r['data']['serial'] for r in rows[:lo] if r['event']=='fighter')+1
    breaks=[]
    problems=[]
    for left,right in zip(cpu,cpu[1:]):
        p,q=left['tick'],right['tick']
        x,y=left['data'],right['data']
        if q-p in (0,1) and x['serial']==y['serial']:
            continue
        states=[driver[t]['status'] for t in range(p,q) if t in driver]
        if not (q-p in (2,3) and y['serial']==next_serial and len(states)==q-p
                and all(i!=j for i,j in zip(states,states[1:]))
                and x['status']==y['status'] and not x['stopped'] and not y['stopped']):
            problems.append(f"{p} → {q}, segments {x['serial']} → {y['serial']}, "
                            f"états J1 {states[:5]}, Mario {x['status']} → {y['status']}, "
                            f"arrêts {x['stopped']} → {y['stopped']}")
        breaks.append((p,q))
        next_serial+=1
    check(not problems,f"{len(problems)} rupture(s) CPU inexpliquée(s) • "+' | '.join(problems[:8]))
    a.record(f"Plante suivie sans interruption • Mario {damage:.3f} % • "
             f"{len(breaks)+1} segment(s) CPU • transitions de J1 hors des frappes {breaks}")
    if breaks:
        a.record('Mario est suivi séparément sur chaque coup. Continuité de sa vie entre segments non certifiée.')


def verify(rows,raw,log,spec):
    key=log['sent'][0]['client'],1
    updates=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    check([(r['event'],r['client'],r['generation']) for r in updates]==
          [('installed',*key),('restored',0,0)] and raw.count('NRO2 Live restored base')==1,
          'Une seule publication pour les deux coups et un retour à la base requis')
    plant=[r for r in rows if r['event']=='fighter' and r['data']['kind']==PLANT]
    starts=[i for i,r in enumerate(plant) if r['data']['motion']==MOVE and
            (i==0 or plant[i-1]['data']['motion']!=MOVE)]
    check(len(starts)==2 and sum(r['event']=='dispatch' for r in rows)==4,
          'Deux mouvements distincts et quatre commandes attendus')
    reports=[measure(rows,plant,i,n,key) for n,i in enumerate(starts,1)]
    one,two=reports
    windows=cancel_windows(raw)
    a.record(f'Fenêtres d’annulation observées • {windows}')
    between(rows,one,two,key)
    check(len(windows)==2 and one['first']<=windows[0][0]<one['stop'] and windows[0][2]==0
          and two['first']<=windows[1][0]<two['stop'] and 12<=windows[1][1]<=16
          and windows[1][2]==1<<8,'Ouverture après le seul coup manqué non confirmée')
    return reports


def reference(c,info,remaining,run):
    matches=[]
    for f in a.STORE.glob('A75_C2_*/C2/conforme.json'):
        stamp=c.read(c.plain(f))
        if stamp['run']==run:
            matches.append((f.parent,stamp))
    check(len(matches)==1,'Une seule séance C2 validée attendue')
    work,stamp=matches[0]
    saved=stamp['info']
    check(stamp['checker']==C2_ENGINE and saved['launcher']==C2_READER and
          all(saved[k]==v for k,v in info.items()) and stamp['finish']==c.digest(c.plain(work/'pilot/finish.json'))
          and c.load_plan(work/'pilot')['config']['run']==run and run not in info['runs'],
          'Lecteur, build ou archive C2 différents')
    parent=c2.Plant(saved['cape']['finish'])
    local=deepcopy(info)
    previous,project=parent.reference(c,local,remaining)
    check(local['cape']==saved['cape'] and local['cape']['run']!=run
          and c1.review(c,work,info,previous,project,remaining,parent)==stamp['reports'],
          'Les preuves C1 ou C2 ont changé')
    a.record('C1 et C2 relus • aucun rejeu.')
    plan=c.load_plan(project.parent)
    empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
    info['previous']=dict(run=run,finish=stamp['finish'],stamp=c.digest(work/'conforme.json'))
    info['launcher']=c.digest(Path(__file__))
    return scenario(plan,empty),project


class Contact:
    stage='C3'
    title='C3 • Plante'
    instructions=('Plante J1, Mario CPU immobile à 0 %, premiers costumes. Terrain d’entraînement, usure désactivée. '
                  'Attends le panneau avant de bouger.')
    result='C3 • Contact, coup manqué et réarmement vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)

    def __init__(self,run):
        check(re.fullmatch(r'[a-f0-9]{32}',run),'Identifiant C2 manquant')
        self.run=run

    def reference(self,c,info,remaining):
        return reference(c,info,remaining,self.run)


def main(run):
    c1.main(Contact(run))


def details(rows,raw):
    """Limiter le diagnostic aux changements observés pendant les deux coups."""
    for r in rows:
        d=r['data']
        if r['event']=='dispatch':
            a.record(f"Commande • {r['tick']} {d['command']} à {d['frame']}")
    a.record(f"Fenêtres d’annulation • {cancel_windows(raw)}")
    plant=[r for r in rows if r['event']=='fighter' and r['data']['kind']==PLANT]
    for i,r in enumerate(plant):
        if r['data']['motion']!=MOVE or (i and plant[i-1]['data']['motion']==MOVE):
            continue
        if i:
            prev=plant[i-1]
            d=prev['data']
            a.record(f"Avant le coup • mouvement {d['motion']:#x}, statut {d['status']}, "
                     f"en l’air {d['air']}, intervalle {r['tick']-prev['tick']}")
        last=None
        for src,nxt in zip(plant[i:i+80],plant[i+1:i+81]):
            d=src['data']
            if d['motion']!=MOVE or d['frame']>=17:
                break
            batch=rows[src['seq']:nxt['seq']-1]
            cpu=[(round(t['data']['damage'],5),int(t['data']['stopped'])) for t in batch
                 if t['event']=='fighter' and t['data']['kind']==0]
            state=(d['attacks'],int(d['hit']),d['whiff'],cpu)
            if state!=last:
                a.record(f"Relevé {src['seq']} à {d['frame']:.6f} • zone, contact, mémoire, Mario (%, arrêt) {state}")
                last=state


def reread(name,run,previous):
    """Relire les seules archives, sans ouvrir l’émulateur ni écrire de verdict."""
    check(re.fullmatch(r'A75_C3_[0-9]{8}_[0-9]{6}_[0-9]{6}',name)
          and re.fullmatch(r'[0-9a-f]{32}',run),'Séance C3 invalide')
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    c,_,_=a.load_code()
    return review_saved(c,name,run,previous)


def review_saved(c,name,run,previous,current=None):
    case=Contact(previous)
    work=c.plain(a.STORE/name/'C3')
    out=c.plain(work/'pilot')
    plan=c.load_plan(out)
    check(plan['config']['run']==run and run!=previous and plan['config']['build']==a.REV,
          'Autre capture ou révision')
    a.record('C3 • Archives en lecture seule • '+name)
    intent=c.read(c.plain(work/'intent.json'))
    install=c.plain(work/'installation.json')
    before=intent['before']
    sd=Path(intent['sd'])
    built=c.plain(work/'live.nro')
    check(intent['build']==a.REV and intent['checker']==c.digest(Path(a.__file__))
          and intent['expected']==c.digest(install) and c.PRIORITIES.as_posix() not in before
          and c.read(install)==dict(mode='live',files=a.contents(c,built),inventory=plan['before']),
          'Journal de préparation ou installation différente')
    remaining={k:v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in a.targets(c))}
    if current is None:
        info=b.audit_a(a,c,before,sd,built)
    else:
        check(current['before']==before and current['sd']==str(sd) and current['candidate']==c.digest(built)
              and current['build']==a.REV,'Copie ou Live différents de C3')
        info=deepcopy(current)
    spec,project=case.reference(c,info,remaining)
    check(run!=info['previous']['run'] and run not in info['runs'],'Capture réutilisée')
    history=c.plain(work.parent/'suivi.txt').read_text('utf-8-sig')
    exits=re.findall(r'Sortie BSD (0x[0-9A-F]{8})',history)
    check(exits in (['0x00000000'],['0xC0000374']) and
          0<=history.find('Capture terminée.')<history.find('Sortie BSD '),'Fin de capture à vérifier')
    try:
        reports=c1.review(c,work,info,spec,project,remaining,case)
    except ValueError as exc:
        a.record('C3 • Non validé • '+str(exc))
        _,rows=c.verify(out,a.REV)
        details(rows,(out/'diag.txt').read_text('utf-8-sig'))
        raise
    a.record('C3 • Une hausse de dégâts sur Mario, puis un coup manqué. Mémoire du contact et restauration vérifiées.')
    a.record('Sortie BSD après capture '+exits[0]+(' • anormale' if exits[0]!='0x00000000' else ''))
    a.record('Empreinte de fin '+c.digest(out/'finish.json')+' • aucun fichier de séance modifié.')
    return reports
