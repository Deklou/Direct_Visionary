"""C8. Une publication Live, deux entraînements avec les costumes des Mario inversés."""
from copy import deepcopy
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c7_pause.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='e3f0c5338c3168caec98a7f6790d4ca0d4036badfe2a7c3b96814d4b629d87e4':
        raise ValueError('Lecteur C7P différent')
    spec=importlib.util.spec_from_file_location('bsd_c7_pause',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


pause=launcher()
c6,c1,a,b,check=pause.c6,pause.c1,pause.a,pause.b,pause.check
c5=c6.c5
key=pause.c7.key
C7P_ENGINE='186c1fb3e1ed60f843db545fc40ac643c62c5306c0602ca7a3ab88de791a42ab'
C7P_READER='1483c82d744475754b802c127ffa2dfa150932acd414081c528e5cf5690514f7'
CPU='Dans le menu +, règle le CPU sur Saut (Jump). Referme avec +. Laisse ton Mario immobile.'
RESTART=('Quitte l’entraînement sans fermer Smash. Même terrain. Inverse les costumes. '
         'Mario J1 en 2e, Mario CPU en 1er. Attends le panneau.')


def scenario(empty):
    # Reprendre la publication de C5 qui ne cible que le deuxième costume.
    base,project=c5.scenario(empty)
    step=deepcopy(base['script']['sessions'][0][1])
    edits=project['fighters']['mario']['recovery_rules']
    edits[:]=[e for e in edits if e['binding']['scope']['slots']==[1]]
    project['name']='Visionary75_C8'
    rules=step['message']['rules'][c5.FAMILY]
    check(len(edits)==len(rules)==8 and all(r['costume_slots']==[1] for r in rules)
          and {r['motions'][0] for r in rules}==set(c5.JUMPS)
          and not step['message']['measure_v1'].get('after'),'Règles de référence différentes')
    # Le même costume passe du CPU au joueur. Les fenêtres sont attribuées par objet.
    return dict(filter=dict(base['filter'],ticks=7200),registered=[],checks=[],
                script=dict(repeat=1,sessions=[[step]])),project


def jumps(samples):
    for lo,hi in c5.air_segments(samples):
        if not lo or hi+1>=len(samples):
            continue
        while lo<hi and samples[lo]['data']['motion']==c5.SQUAT:
            lo+=1
        if lo<hi and samples[lo]['data']['motion'] in c5.JUMPS:
            yield lo,hi


def observed_jump(samples):
    for lo,hi in jumps(samples):
        span=samples[lo:hi]
        if span[0]['data']['frame']!=0 or len(span)<9:
            continue
        return span[0]['seq']


def marker(d):
    return {k:d[k] for k in ('client','generation','object','incarnation','kind','costume','seq')}


def watch(trace,client,log):
    # Le flux Live identifie J1. Les preuves de chaque saut viennent du journal complet.
    phase=0
    start=time.monotonic()
    limit=start+70
    player=None
    samples=[]
    prompt=False
    a.show('1/2 • Laisse sauter le CPU',CPU,c1.GREEN)
    while time.monotonic()<limit:
        until=time.monotonic()+.1
        while time.monotonic()<until:
            try:
                head,d=client.status(until)
            except TimeoutError:
                break
            if head=='Nro2Live':
                check(d['state']['active']==d['state']['requested']==1 and not d['error']
                      and not d['state']['rejection'] and not d['attack_conflicts'],
                      'Le projet actif a changé entre les entraînements')
                continue
            check(d['generation']==1 and d['kind']==0 and d['costume'] in (0,1),
                  'Il faut deux Mario avec les deux premiers costumes')
            if phase==0 and player is None:
                check(d['costume']==0,'Mario J1 en premier costume pour commencer')
                player=log['first']=marker(d)
            elif phase==1 and d['costume']==1:
                check(d['incarnation']>player['incarnation'] and d['seq']>player['seq'],
                      'Nouvelle identité de J1 non détectée')
                player=log['next']=marker(d)
                phase=2
                prompt=False
                limit=time.monotonic()+65
                samples=[]
                a.show('2/2 • CPU en premier costume','Si le CPU saute déjà, attends. Sinon, '+CPU,c1.GREEN)
        if player is None:
            continue
        for row in trace.poll():
            check(row['event'] not in ('end','restored','refused','superseded'),
                  'Le Live ou la capture s’est arrêté avant le dernier saut')
            if row['event']!='fighter' or key(row)!=(client.client,1) or phase==1:
                continue
            d=row['data']
            if d['kind']!=0 or d['costume']!=(0 if phase==2 else 1):
                continue
            if (d['object']==player['object'])!=(phase==3):
                continue
            samples.append(row)
        if phase==1:
            continue
        seq=observed_jump(samples[-240:])
        if seq is None:
            if phase==3 and not prompt and any(r['data']['motion'] in c5.JUMPS for r in samples):
                a.show('Saut détecté','Relâche tout. Laisse les deux Mario retomber.')
                prompt=True
            if len(samples)>420 and phase!=3 and not prompt:
                a.show('Le CPU doit sauter',CPU,c1.GREEN)
                prompt=True
            continue
        if phase==0:
            log['before']=seq
            phase=1
            samples=[]
            limit=time.monotonic()+210
            a.show('Relance l’entraînement',RESTART,c1.GREEN)
        elif phase==2:
            log['control']=seq
            phase=3
            prompt=False
            samples=[r for r in trace.recent[-12:] if r['event']=='fighter' and
                     r['data']['object']==player['object'] and r['data']['costume']==1]
            limit=time.monotonic()+35
            a.show('2/2 • À toi','Fais un seul grand saut sur place. Relâche en montant. Aucune direction ni attaque.',c1.GREEN)
        else:
            log['after']=seq
            client.send(status_v1=True)
            deadline=time.monotonic()+6
            while time.monotonic()<deadline:
                head,d=client.status(deadline)
                if head=='Nro2Live' and d['generation']==0:
                    check(d['state']['active']==d['state']['requested']==1 and not d['error']
                          and not d['attack_conflicts'] and not d['state']['rejection'],'Dernier statut non conforme')
                    log['status']=[d['client'],d['state']['active']]
                    return
            raise TimeoutError('Statut après relance absent')
    raise TimeoutError(('Saut du CPU absent','Relance non détectée','Saut témoin du CPU absent',
                        'Saut de J1 non observé')[phase])


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    (step,),=p.steps(trace.plan)
    try:
        a.show('C8 • Préparation','Attends le vert. Reste immobile, sans attaquer.')
        with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            msg=step['message']
            entry=dict(client=client.client,generation=1,message=p.fingerprint(msg),sent_ms=0)
            log['sent'].append(entry)
            start=time.monotonic()
            client.send(generation=1,**msg)
            client.confirm(1,'installed',0)
            entry.update(active=1,result='installed',ms=round(1000*(time.monotonic()-start),3))
            trace.first_control(client,1)
            watch(trace,client,log)
        log['complete']=True
        a.show('Deux entraînements détectés','Reste en entraînement, sans pause. Laisse le CPU continuer à sauter.')
    finally:
        c.write_new(out/'client.json',log)


def prove(samples,seq,enabled,label):
    matches=[(lo,hi) for lo,hi in jumps(samples) if samples[lo]['seq']==seq]
    check(len(matches)==1,label+' • départ et atterrissage non isolés')
    lo,hi=matches[0]
    span=samples[lo:hi]
    first=span[0]['data']
    check(first['status']==11 and first['frame']==0 and not c5.active(span[0])
          and len({b.actor(r['data']) for r in span})==1
          and all(y['tick']-x['tick'] in (0,1) for x,y in zip(span,span[1:]))
          and not c5.active(samples[hi+1]) and not samples[hi+1]['data']['air'],
          label+' • départ, continuité ou remise à zéro après le saut à vérifier')
    if enabled:
        check(all(r['data']['locked'] for r in span[1:]),label+' • verrou absent pendant le saut')
        counter=[r['data']['timer'] for r in c5.countdown(span,1)]
        check(counter==list(range(8,0,-1)),label+' • compteur différent du témoin C5')
    else:
        check(any(r['data']['motion'] in c5.JUMPS and r['data']['frame']>=7 for r in span)
              and not any(c5.active(r) or r['data']['motion']==c5.SPECIAL for r in span),
              label+' • absence d’effet non démontrée')
        counter=[]
    a.record(f"{label} • costume {first['costume']+1}, objet {first['object']}, compteur {counter}.")
    return dict(first=seq,last=span[-1]['seq'],identity=list(b.actor(first)),counter=counter)


def verify(rows,raw,log,spec):
    entry,=log['sent']
    updates=[r for r in rows if r['event'] in ('installed','refused','restored','superseded')]
    check([r['event'] for r in updates]==['installed','restored'] and key(updates[0])==key(entry)
          and not updates[0]['data']['partial'] and log['status']==list(key(entry))
          and raw.count('NRO2 Live restored base')==1 and not any(s in raw for s in
          ('RECOVERY invalid snapshot','NRO3 ignored frame','NRO2 Live timeout'))
          and not any(r['event']=='dispatch' for r in rows),'Projet, connexion ou restauration différents')
    before,after=log['first'],log['next']
    check(key(before)==key(after)==key(entry) and before['kind']==after['kind']==0
          and (before['costume'],after['costume'])==(0,1)
          and 0<before['incarnation']<after['incarnation'] and before['seq']<after['seq']
          and updates[0]['seq']<log['before']<log['control']<log['after']<updates[1]['seq'],
          'Inversion des costumes ou chronologie non établie')
    actors=[r for r in rows if r['event']=='fighter']
    visits=[r for r in actors if key(r)==key(entry)]
    check(all(r['data']['kind']==0 and r['data']['costume'] in (0,1)
              and not any(r['data'][k] for k in ('attacks','damage','hit','shield')) for r in visits)
          and all(not c5.active(r) and r['data']['motion']!=c5.SPECIAL for r in actors
                  if not r['data']['costume'] or not r['client']),
          'Combattant inattendu, contact, ou verrou hors du costume ciblé')
    boundaries=[(i,r['time']-l['time']) for i,(l,r) in enumerate(zip(visits,visits[1:]),1)
                if log['before']<=l['seq']<r['seq']<=log['control']
                and r['time']-l['time']>=pause.c7.CLOCK]
    check(len(boundaries)==1,'Interruption entre les deux combats non isolée')
    boundary,gap=boundaries[0]
    groups=[]
    for part,player in [(visits[:boundary],before),(visits[boundary:],after)]:
        j1=[r for r in part if r['data']['object']==player['object']]
        cpu=[r for r in part if r['data']['object']!=player['object']]
        check(j1 and cpu and {r['data']['costume'] for r in j1}=={player['costume']}
              and {r['data']['costume'] for r in cpu}=={1-player['costume']}
              and len({r['data']['object'] for r in cpu})==1,
              'Répartition des deux costumes non démontrée')
        groups.append((j1,cpu))
    (j1,cpu),(next_j1,next_cpu)=groups
    check(not ({r['data']['serial'] for r in visits[:boundary]} &
               {r['data']['serial'] for r in visits[boundary:]}),
          'Une identité reste commune aux deux combats')
    check(not any(c5.active(r) for r in next_j1 if r['seq']<log['after'])
          and any(r['data']['status']==0 and not r['data']['air'] for r in next_j1 if r['seq']<log['control']),
          'Repos sans verrou avant le saut de J1 non établi')
    first=prove(cpu,log['before'],True,'Premier combat • CPU')
    control=prove(next_cpu,log['control'],False,'Deuxième combat • CPU')
    last=prove(next_j1,log['after'],True,'Deuxième combat • J1')
    check(control['last']<last['first'] and not any(r['data']['air'] for r in j1
          if first['first']<=r['seq']<=first['last']),'Témoins de J1 et du CPU mal séparés')
    seconds=round(gap/pause.c7.CLOCK,3)
    a.record(f'C8 • Intervalle de {seconds} s. Une seule publication. Deuxième costume suivi du CPU à J1.')
    return dict(before=first,control=control,after=last,seconds=seconds)


def diagnose(c,work):
    out=work/'pilot'
    if (out/'client.json').is_file():
        log=json.loads((out/'client.json').read_bytes())
        a.record('C8 • Étapes '+str({k:v for k,v in log.items() if k not in ('sent','run')}))
    path=out/'diag.txt'
    if not path.is_file():
        path=work/'diag-interrompu.txt'
    if not path.is_file():
        return
    last={}
    prev=None
    changes=[]
    with path.open(encoding='utf-8-sig',errors='replace') as source:
        for line in source:
            if not line.startswith('V75 '):
                continue
            try:
                r=json.loads(line[4:])
            except ValueError:
                continue
            if r['event']!='fighter':
                continue
            if prev is not None and r['time']-prev>=pause.c7.CLOCK:
                a.record(f"C8 • Intervalle avant {r['seq']} de {round((r['time']-prev)/pause.c7.CLOCK,3)} s")
            prev=r['time']
            d=r['data']
            identity=d['object'],d['serial'],d['kind'],d['costume']
            state=identity+(d['status'],d['locked'],d['timer'])
            if last.get(d['object'])!=state:
                changes.append((r['seq'],r['tick'],*state))
                last[d['object']]=state
    a.record('C8 • Relevé, passage, objet, segment, type, costume, statut, verrou, compteur')
    for item in changes if len(changes)<=44 else changes[:22]+changes[-22:]:
        a.record(str(item))


class RereadPause(pause.Pause):
    def reference(self,c,info,remaining):
        result=super().reference(c,info,remaining)
        self.verified=dict(info,launcher=C7P_READER)
        return result


class Rematch:
    stage='C8'
    title='C8 • Deux entraînements'
    instructions=('Mario J1, 1er costume. Un Mario CPU, 2e costume. Terrain d’entraînement à 1x, 0 %. '
                  'Attends le vert. Ne saute pas encore.')
    result='C8 • Relance, inversion des costumes et compteurs vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)
    diagnose=staticmethod(diagnose)
    interrupted=staticmethod(lambda work: diagnose(None,work) if (work/'diag-interrompu.txt').is_file() else None)

    def __init__(self,prev,finish,combat,run):
        check(re.fullmatch(r'[0-9a-f]{32}',run),'Identifiant de C7P invalide')
        self.args=(prev,finish,combat)
        self.run=run

    def reference(self,c,info,remaining):
        matches=[]
        for path in a.STORE.glob('A75_C7P_*/C7P/conforme.json'):
            stamp=c.read(c.plain(path))
            if stamp['run']==self.run:
                matches.append((path,stamp))
        check(len(matches)==1,'Séance de pause absente ou ambiguë')
        path,stamp=matches[0]
        case=RereadPause(*self.args)
        reports=c6.review_archive(c,path.parent.parent.name,self.run,case,info)
        check(stamp['checker']==C7P_ENGINE and case.verified==stamp['info']
              and stamp['finish']==c.digest(c.plain(path.parent/'pilot/finish.json'))
              and stamp['reports']==reports,'Bilan ou empreinte de C7P différents')
        info['runs']=case.verified['runs']+[self.run]
        info['previous']=dict(run=self.run,finish=stamp['finish'],stamp=c.digest(path))
        info['launcher']=c.digest(Path(__file__))
        empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
        a.record('C1 à C7 et pause relus • aucun rejeu.')
        return scenario(empty)


def main(prev,finish,combat,run):
    c1.main(Rematch(prev,finish,combat,run))


def reread(name,current,prev,finish,combat,run):
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    c,_,_=a.load_code()
    return c6.review_archive(c,name,current,Rematch(prev,finish,combat,run))
