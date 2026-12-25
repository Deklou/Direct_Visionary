"""C5. Deux Mario en entraînement, avec des règles de récupération par costume."""
from copy import deepcopy
import hashlib
import importlib.util
import os
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c4.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='d4835a1237041dc8f5fed2a469f93b052bb9bbf09b001239be35921daca597f2':
        raise ValueError('Lanceur C4 différent')
    spec=importlib.util.spec_from_file_location('bsd_c4',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c4=launcher()
c1,a,b,check=c4.c1,c4.a,c4.b,c4.check
C4_ENGINE='8ccf7b113a231d0536402fdee3b376c71ac9ce3426de618a2b1fad95fe878d3a'
C4_READER='9ca566ccdc27cdb5181ed92b20d352a033eb5697547c3db97fb04bb7fa5925eb'
JUMP=b.hash40('jump_f')
SQUAT=b.hash40('jump_squat')
JUMPS=(JUMP,)+tuple(b.hash40(name) for name in ('jump_b','jump_f_mini','jump_b_mini'))
SPECIAL=b.hash40('fall_special')
FALL=b.hash40('fall')
DURATION=(10,8)
BOTH=25
FAMILY='recovery_rules_scoped'
SETUP='Dans le menu entraînement, règle le CPU sur Saut (Jump). Reviens au jeu et laisse ton Mario immobile.'
ACTION='Maintiens le bouton de saut pour un grand saut sur place. Relâche en montant. Aucune direction ni attaque.'
WAIT='Relâche tout. Laisse Mario retomber et attends le prochain signal.'


def settings():
    # Deux durées différentes rendent visible une éventuelle inversion des costumes.
    edits=[]
    rules=[]
    for slot,duration in enumerate(DURATION):
        binding=dict(scope=dict(key='mario',fighter='mario',slots=[slot]),authored_name_id=None)
        for move in (JUMPS if slot else (JUMP,)):
            source=dict(fighter_kind=0,motion=move)
            for lock in (True,False):
                trigger='reuse_on_air' if lock else dict(manual_frame=7)
                fall='native' if lock else dict(add_limited=duration)
                edit=dict(reuse=dict(source,target='up')) if lock else dict(manual=source)
                edits.append(dict(binding=binding,source=edit,trigger=trigger,freefall=fall,lock_reuse=lock))
                rules.append(dict(fighter_kind=0,status=-2 if lock else -1,motions=[move],costume_slots=[slot],
                                  expected='normal',trigger=trigger,freefall=fall,reuse='up' if lock else None))
    rules.sort(key=lambda r:(r['status'],r['costume_slots']))
    project=dict(name='Visionary75_C5',version=25,fighters=dict(mario=dict(recovery_rules=edits)))
    return project,rules


def scenario(empty):
    check(not empty[FAMILY],'La base contient déjà une règle de récupération')
    project,rules=settings()
    def step(slots,previous=None):
        selected=[r for r in rules if r['costume_slots'][0] in slots]
        # Le pilote réseau observe J1. Les deux costumes restent dans la capture locale.
        watch=dict(kind=0,motion=SPECIAL,bones=[])
        if previous is not None:
            watch['after']=dict(generation=previous,frame=5)
        msg=dict(rules=dict(empty,recovery_rules_scoped=selected),measure_v1=watch,partial_attacks_v1=True)
        return dict(message=msg,expect='installed',hold=30)
    steps=[step(())]
    # Pendant les sauts automatiques, seule la portée de J1 alterne.
    steps.extend(step((1,) if n%2==0 else (0,1)) for n in range(2,BOTH+1))
    steps.extend([step((0,),BOTH),step((0,1),BOTH+1)])
    # La mesure précède l'armement du verrou sur le premier passage aérien.
    checks=[dict(install=n,costume=0,commands=[],control=[1],
                 frames={str(f):dict(air=True,locked=f>1) for f in range(1,5)})
            for n in (BOTH,BOTH+1,BOTH+2)]
    return dict(filter=dict(kind=0,motion=JUMP,bones=[],ticks=5400,stride=1),registered=[],checks=checks,
                script=dict(repeat=1,sessions=[steps,[step(())]])),project


def look(client,n,deadline):
    while time.monotonic()<deadline:
        head,d=client.status(deadline)
        if head=='Nro2Live':
            check(d['state']['active']==n,'Autre projet pendant la mesure')
        elif head=='TrainingFrame' and d['generation']==n:
            check((d['kind'],d['costume'])==(0,0),'J1 doit être Mario, premier costume')
            return d
    raise TimeoutError('Signal de Mario absent')


def wait_cpu(trace,client,n):
    # Le CPU est observé dans le journal du jeu, jamais déduit du flux de J1.
    end=time.monotonic()+(65 if n==1 else 12)
    start=None
    seen=set()
    timers=set()
    while time.monotonic()<end:
        batch=trace.poll()
        for row in batch:
            check(row['event'] not in ('end','restored'),'Fin inattendue pendant la préparation')
            if row['event']!='fighter' or (row['client'],row['generation'])!=(client.client,n):
                continue
            d=row['data']
            if d['costume']==1 and d['kind']==0:
                if d['air'] and d['motion'] in JUMPS and (n!=BOTH+1 or d['frame']>=7):
                    seen.add(row['tick'])
                if d['timer'] is not None and d['locked'] and d['motion']==SPECIAL:
                    timers.add(d['timer'])
            if start is None:
                start=row['tick']
        if (n==1 and len(seen)>=4) or (n==2 and len(timers)>=3) or (n==BOTH+1 and seen):
            actors={(r['data']['object'],r['data']['kind'],r['data']['costume']) for r in trace.recent
                    if r['event']=='fighter'}
            check(len(actors)==2 and {i[1:] for i in actors}=={(0,0),(0,1)},
                  'Il faut un Mario J1 premier costume et un Mario CPU deuxième costume')
            if n==2:
                a.record(f'CPU • verrou et compteur observés • {sorted(timers,reverse=True)}')
            return
        if n==2 and start is not None and trace.recent[-1]['tick']-start>280:
            break
        until=time.monotonic()+.12
        while time.monotonic()<until:
            try:
                look(client,n,until)
            except TimeoutError:
                break
    if n==BOTH+1:
        raise ValueError('Saut du CPU sans règle non observé avant le deuxième signal')
    raise ValueError('Saut du CPU non reconnu' if n==1 else 'Compteur et verrou du CPU non observés ensemble')


def grounded(client,n):
    count=0
    end=time.monotonic()+12
    while time.monotonic()<end:
        d=look(client,n,end)
        count=count+1 if d['status']==0 and not d['air'] and not d['locked'] and d['timer'] is None else 0
        if count>=5:
            return
    raise TimeoutError('Retour au repos non confirmé')


def wait_jump(client,n,cut):
    end=time.monotonic()+30
    while time.monotonic()<end:
        d=look(client,n,end)
        if not d['air']:
            continue
        if cut and d['motion']==SPECIAL and d['locked'] and d['timer'] is not None:
            return {k:d[k] for k in ('client','generation','object','seq','motion','frame','timer','locked')}
        if not cut and d['motion']==JUMP and d['frame']>=5:
            return
    raise TimeoutError('Grand saut non confirmé')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    first,second=p.steps(trace.plan)
    start=time.monotonic()
    def send(client,n,step,prompt=None):
        msg=step['message']
        now=time.monotonic()
        entry=dict(client=client.client,generation=n,message=p.fingerprint(msg),sent_ms=round((now-start)*1000,3))
        log['sent'].append(entry)
        client.send(generation=n,**msg)
        if prompt:
            a.show(f'{prompt}/4 • À toi',ACTION,c1.GREEN)
        active=client.confirm(n,'installed',n-1)
        entry.update(active=active,result='installed',ms=round(1000*(time.monotonic()-now),3))
    def connect():
        return socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5)
    try:
        a.show('C5 • Réglage du CPU',SETUP)
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            send(client,1,first[0])
            wait_cpu(trace,client,1)
            trace.first_control(client,1)
            a.show('C5 • Sauts automatiques','Laisse le CPU sauter tout seul. Reste immobile et attends le vert.')
            send(client,2,first[1])
            wait_cpu(trace,client,2)
            for n in range(3,BOTH+1):
                # Attendre plusieurs passages réels entre deux changements, même sur un jeu ralenti.
                deadline=time.monotonic()+6
                seq=look(client,n-1,deadline)['seq']
                while look(client,n-1,deadline)['seq']<seq+4:
                    pass
                send(client,n,first[n-1])
            grounded(client,BOTH)
            for i in (1,2):
                n=BOTH+i
                send(client,n,first[n-1],i)
                a.show(f'{i}/4 • Saut détecté',WAIT)
                grounded(client,n)
                if i==1:
                    wait_cpu(trace,client,n)
            a.show('3/4 • À toi',ACTION,c1.GREEN)
            log['cut']=wait_jump(client,BOTH+2,True)
        a.show('3/4 • Reconnexion automatique',WAIT)
        trace.restored()
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            check(client.client!=log['sent'][0]['client'],'Même client après coupure')
            send(client,1,second[0])
            grounded(client,1)
            a.show('4/4 • À toi',ACTION,c1.GREEN)
            wait_jump(client,1,False)
            a.show('4/4 • Saut détecté','Relâche tout. Ne touche plus aux commandes.')
            grounded(client,1)
        log['complete']=True
        a.show('Quatre sauts détectés','Reste en entraînement sans pause. Laisse le CPU continuer à sauter.')
    finally:
        c.write_new(out/'client.json',log)


def air_segments(samples):
    spans=[]
    start=None
    for i,r in enumerate(samples):
        if r['data']['air']:
            if start is None:
                start=i
        elif start is not None:
            spans.append((start,i))
            start=None
    return spans


def active(r):
    return r['data']['locked'] or r['data']['timer'] is not None


def takeoff(samples,start,end):
    # La situation peut déjà être aérienne sur le dernier relevé de préparation.
    # Conserver ce relevé pour la continuité, mais compter le verrou à partir du saut.
    i=start
    while i<end and samples[i]['data']['motion']==SQUAT:
        i+=1
    if i==start:
        return start
    prefix=samples[start:i]
    check(i<end and start>0 and samples[i]['data']['motion'] in JUMPS and
          samples[i]['data']['status']==11 and samples[i]['data']['frame']==0 and
          not active(samples[i]) and samples[i]['tick']-prefix[0]['tick'] in (0,1) and
          all(r['data']['status']==10 and not active(r) and
              b.actor(r['data'])==b.actor(samples[i]['data']) for r in prefix),
          f"Transition de saut ambiguë au passage {samples[start]['tick']}")
    return i


def countdown(span,slot):
    # Le CPU peut être observé deux fois sur le même passage de J1.
    timed=[i for i,r in enumerate(span) if r['data']['timer'] is not None]
    check(timed and timed==list(range(timed[0],timed[-1]+1)),f'Compteur absent ou interrompu • costume {slot}')
    times=span[timed[0]:timed[-1]+1]
    check(all(r['data']['motion']==SPECIAL and r['data']['locked'] for r in times),
          f'Compteur hors chute ou sans verrou • costume {slot}')
    readings=[]
    for r in times:
        if readings and r['tick']==readings[-1]['tick']:
            check(slot==1 and r['data']['timer']==readings[-1]['data']['timer'],'Compteur ambigu sur un même passage')
        else:
            readings.append(r)
    values=[r['data']['timer'] for r in readings]
    check(values==list(range(DURATION[slot],0,-1)) and
          readings[-1]['tick']-readings[0]['tick']==DURATION[slot]-1,
          f'Durée ou continuité du compteur • costume {slot} • {values}')
    check(any(r['data']['motion']==FALL for r in span[timed[-1]+1:]),
          f'Retour en chute normale non confirmé • costume {slot}')
    return readings


def cpu_review(cpu,events):
    # Les changements 3 à BOTH ne concernent que J1. Le CPU doit conserver
    # sa chute chronométrée et son verrou pendant ces changements.
    lo,hi=events[1]['seq'],events[BOTH]['seq']
    switches=[r['seq'] for r in events[2:BOTH]]
    proofs=[]
    transitions=0
    for start,end in air_segments(cpu):
        if not (lo<cpu[start]['seq'] and cpu[end]['seq']<hi):
            continue
        begin=takeoff(cpu,start,end)
        transitions+=int(begin!=start)
        span=cpu[begin:end]
        check(start>0 and span[0]['data']['motion'] in JUMPS and
              span[0]['data']['status']==11 and span[0]['data']['frame']==0 and not active(span[0]),
              f"Départ du CPU non identifié au passage {span[0]['tick']}")
        check(len({b.actor(r['data']) for r in span})==1 and
              all(y['tick']-x['tick'] in (0,1) for x,y in zip(span,span[1:])),
              'Suivi du CPU interrompu pendant le saut témoin')
        check(all(r['data']['locked'] for r in span[1:]),'Le CPU perd son verrou avant le sol')
        readings=countdown(span,1)
        cuts=[seq for seq in switches if readings[0]['seq']<seq<readings[-1]['seq']]
        check(end+1<len(cpu) and not active(cpu[end+1]),'Verrou du CPU après atterrissage')
        if cuts:
            proofs.append(dict(first=span[0]['seq'],last=span[-1]['seq'],changes=cuts))
            for left,right in zip(readings,readings[1:]):
                if any(left['seq']<s<right['seq'] for s in cuts):
                    a.record(f"CPU • projets {left['generation']} → {right['generation']} • "
                             f"compteur {left['data']['timer']} → {right['data']['timer']}")
    a.record(f"CPU • {transitions} départ(s) avec préparation déjà en l’air.")
    check(proofs,'Aucun changement de J1 encadré par le compteur actif du CPU')
    disabled=[r for r in cpu if events[BOTH]['seq']<r['seq']<events[BOTH+1]['seq']]
    check(any(r['data']['motion'] in JUMPS and r['data']['frame']>=7 for r in disabled)
          and not any(active(r) for r in disabled),'Retrait des règles du CPU non observé')
    return proofs


def player_review(samples,events,restored,cut):
    check(len({b.actor(r['data']) for r in samples})==1,'Changement d’identité de J1')
    spans=air_segments(samples)
    check(len(spans)==4,f'{len(spans)} sauts de J1 terminés sur quatre attendus')
    reports=[]
    for n,(start,end) in enumerate(spans,1):
        begin=takeoff(samples,start,end)
        span=samples[begin:end]
        check(start and end+1<len(samples) and span[0]['data']['motion']==JUMP and
              span[0]['data']['frame']<=1 and not active(span[0]) and
              all(y['tick']==x['tick']+1 for x,y in zip(span,span[1:])),
              f'Saut {n} • départ, identité ou continuité à vérifier')
        check(not active(samples[end+1]) and not samples[end+1]['data']['air'],
              f'Saut {n} • verrou ou compteur après atterrissage')
        first=span[0]['seq']
        last=span[-1]['seq']
        report=dict(first=first,last=last)
        if n<=2:
            change=events[BOTH+n-1]['seq']
            check(events[BOTH+n-2]['seq']<first<change<last and
                  all(r['data']['locked'] for r in span[1:]),f'Saut {n} • verrou ou changement manquant')
            readings=countdown(span,0)
            before=[r for r in readings if r['seq']<change]
            after=[r for r in readings if r['seq']>change]
            check(before and after and round(before[-1]['data']['frame'])==4 and
                  after[0]['data']['timer']==before[-1]['data']['timer']-1,
                  f'Saut {n} • changement hors compteur ou reprise incorrecte')
            report.update(change=change,remaining=[before[-1]['data']['timer'],after[0]['data']['timer']])
        elif n==3:
            change=restored[0]['seq']
            before=[r for r in span if r['seq']<change]
            after=[r for r in span if r['seq']>change]
            check(events[BOTH+1]['seq']<first<change<last and len(before)>1 and
                  all(r['data']['locked'] for r in before[1:]) and before[-1]['data']['timer'] is not None and
                  not any(active(r) for r in after),'Coupure hors compteur ou état conservé')
            check(cut['client']==before[0]['client'] and cut['generation']==BOTH+2 and
                  any(all(r['data'][k]==cut[k] for k in ('object','motion','frame','locked','timer'))
                      for r in before),'Signal TCP de coupure non retrouvé')
            report.update(change=change,remaining=before[-1]['data']['timer'])
        else:
            check(events[-1]['seq']<first<last<restored[-1]['seq'] and
                  not any(active(r) or r['data']['motion']==SPECIAL for r in span)
                  and any(r['data']['motion']==JUMP and r['data']['frame']>=7 for r in span),
                  'Saut sans règle non confirmé après reconnexion')
        reports.append(report)
    return reports


def verify(rows,raw,log,spec):
    installs=[r for r in rows if r['event']=='installed']
    restored=[r for r in rows if r['event']=='restored']
    clients=log['sent'][0]['client'],log['sent'][-1]['client']
    check(clients[0]!=clients[1] and len(restored)==2 and raw.count('NRO2 Live restored base')==2
          and [(r['client'],r['generation']) for r in installs]==
          [(clients[0],n) for n in range(1,BOTH+3)]+[(clients[1],1)] and
          installs[-2]['seq']<restored[0]['seq']<installs[-1]['seq']<restored[-1]['seq']
          and not any(r['event'] in ('refused','superseded','dispatch') for r in rows)
          and 'RECOVERY invalid snapshot' not in raw,'Envois, reconnexion ou restaurations différents')
    fighters=[r for r in rows[installs[0]['seq']:] if r['event']=='fighter']
    ids={(r['data']['object'],r['data']['kind'],r['data']['costume']) for r in fighters}
    check(len(ids)==2 and {i[1:] for i in ids}=={(0,0),(0,1)} and len({i[0] for i in ids})==2
          and all(not any(r['data'][k] for k in ('attacks','hit','shield','damage')) for r in fighters),
          'Miroir ambigu ou contact détecté')
    j1=[r for r in fighters if r['data']['costume']==0]
    cpu=[r for r in fighters if r['data']['costume']==1]
    check(not any(active(r) for r in fighters if r['seq']<installs[1]['seq'] or
                  r['seq']>restored[0]['seq']),'Verrou ou compteur hors projet')
    cpu_proofs=cpu_review(cpu,installs)
    player=player_review(j1,installs,restored,log['cut'])
    concurrent={r['tick'] for r in j1 if r['data']['air'] and r['data']['locked']} & {
        r['tick'] for r in cpu if r['data']['air'] and r['data']['locked']}
    check(concurrent,'Deux verrous actifs sur un même passage non observés')
    a.record(f"CPU • {len(cpu_proofs)} saut(s) avec changement de J1 pendant le compteur de {DURATION[1]} passages.")
    a.record(f"J1 • compteurs de {DURATION[0]} passages • bascules {[r['remaining'] for r in player[:2]]}.")
    a.record(f"Deux verrous observés sur {len(concurrent)} passages communs. Coupure à {player[2]['remaining']}.")
    a.record('Retour au sol, déconnexion et saut sans règle vérifiés. Aucune commande de spécial demandée.')
    return dict(player=player,cpu=cpu_proofs,shared=len(concurrent))


def summary(path):
    # Limiter le bilan aux changements d’état utiles en cas de refus.
    import json
    last={}
    data={0:[],1:[]}
    details=[]
    with path.open(encoding='utf-8-sig',errors='replace') as stream:
        for line in stream:
            if line.startswith(('RECOVERY timer','RECOVERY manual','RECOVERY reuse','NRO3 ignored','NRO2 refused')):
                details.append(line.strip()[:170])
            if not line.startswith('V75 '):
                continue
            try:
                r=json.loads(line[4:])
            except ValueError:
                continue
            d=r['data']
            if r['event']!='fighter' or d.get('costume') not in data:
                continue
            k=d['costume']
            if k and r['generation']<2:
                continue
            state=(d['motion'],d['locked'],d['timer'],d['serial'])
            if last.get(k)!=state:
                data[k].append((r['tick'],r['generation'],d['status'],hex(d['motion']),round(d['frame'],3),
                                int(d['locked']),d['timer'],d['serial']))
                last[k]=state
    for k,label in enumerate(('J1','CPU')):
        a.record(label+' • tick, projet, statut, mouvement, frame, verrou, compteur, segment • '+str(data[k][:65]))
    for line in details[:10]:
        a.record(line)


def interrupted(work):
    path=work/'diag-interrompu.txt'
    if path.is_file():
        summary(path)


def reference(c,info,remaining,run):
    matches=[]
    for f in a.STORE.glob('A75_C4_*/C4/conforme.json'):
        stamp=c.read(c.plain(f))
        if stamp['run']==run:
            matches.append((f.parent,stamp))
    check(len(matches)==1,'Une seule séance C4 conforme attendue')
    work,stamp=matches[0]
    saved=stamp['info']
    check(stamp['checker']==C4_ENGINE and saved['launcher']==C4_READER and
          stamp['finish']==c.digest(c.plain(work/'pilot/finish.json')) and
          run==c.load_plan(work/'pilot')['config']['run'] and run not in saved['runs'],
          'Lecteur ou empreinte de C4 différent')
    parent=c4.Phases(saved['previous']['finish'])
    local=deepcopy(info)
    previous,project=parent.reference(c,local,remaining)
    local['launcher']=C4_READER
    check(local==saved and c1.review(c,work,local,previous,project,remaining,parent)==stamp['reports'],
          'Les preuves de C4 ont changé')
    a.record('C1 à C4 relus • aucun rejeu.')
    info['runs']=local['runs']+[run]
    info['previous']=dict(run=run,finish=stamp['finish'],stamp=c.digest(work/'conforme.json'))
    info['launcher']=c.digest(Path(__file__))
    empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
    return scenario(empty)


class Mirror:
    stage='C5'
    title='C5 • Deux Mario'
    instructions=('Mario J1 premier costume, un seul Mario CPU deuxième costume, à 0 %. Terrain d’entraînement. '+SETUP)
    result='C5 • Verrous et compteurs des deux Mario vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)
    diagnose=staticmethod(lambda c,work: summary(work/'pilot/diag.txt'))
    interrupted=staticmethod(interrupted)

    def __init__(self,run):
        check(re.fullmatch(r'[0-9a-f]{32}',run),'Identifiant de C4 manquant')
        self.run=run

    def reference(self,c,info,remaining):
        return reference(c,info,remaining,self.run)


def main(run):
    c1.main(Mirror(run))


def boundaries(rows):
    for k,label in enumerate(('J1','CPU')):
        samples=[r for r in rows if r['event']=='fighter' and r['data']['costume']==k]
        def describe(r):
            d=r['data']
            return (r['tick'],r['generation'],d['serial'],d['status'],hex(d['motion']),
                    round(d['frame'],2),int(d['air']),int(d['locked']),d['timer'])
        a.record(label+' • tick, projet, segment, statut, mouvement, frame, air, verrou, compteur')
        for start,end in air_segments(samples):
            if samples[start]['generation']<2 and k:
                continue
            a.record(f"{label} • {samples[start]['tick']} à {samples[end]['tick']} • "+
                     str([describe(r) for r in samples[max(0,start-1):min(end,start+3)]+samples[end-1:end+2]]))
        if k:
            for i,r in enumerate(samples[1:],1):
                prev=samples[i-1]
                if r['generation']!=prev['generation'] and (r['generation'] in (26,27,0)
                        or prev['data']['timer'] is not None and r['data']['timer'] is not None):
                    a.record(f'CPU • changement {describe(prev)} → {describe(r)}')
    a.record('C5 • Garde la capture. Aucun rejeu.')


def reread(name,run,previous):
    """Contrôler les archives sans relancer le jeu ni écrire de verdict."""
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    c,_,_=a.load_code()
    return review_saved(c,name,run,previous)


def session_exit(history,stage):
    # Les relectures précédentes écrivent aussi « Sortie BSD après capture ».
    # Seul le message direct du processus contient le code juste après « BSD ».
    lines=[re.sub(r'^\d{2}:\d{2}:\d{2}  ', '',line) for line in history.splitlines()]
    starts=[i for i,line in enumerate(lines) if line.startswith(stage+' • Sauvegarde | ')]
    ends=[i for i,line in enumerate(lines) if line=='Ferme la copie de Ryujinx | Capture terminée. Garde le panneau ouvert.']
    exits=[i for i,line in enumerate(lines) if line.startswith('Sortie BSD ')
           and not line.startswith('Sortie BSD après capture ')]
    check(len(starts)==len(ends)==len(exits)==1 and starts[0]<ends[0]<exits[0] and
          not any(line.startswith('Mesure interrompue |') for line in lines[starts[0]:exits[0]]),
          'Début, fin ou sortie de la séance à vérifier')
    for code in (0,0xC0000374):
        if lines[exits[0]]=='Sortie BSD '+a.exit_text(code):
            return f'0x{code:08X}'
    raise ValueError('Sortie BSD différente à examiner')


def review_saved(c,name,run,previous,current=None):
    check(re.fullmatch(r'A75_C5_[0-9]{8}_[0-9]{6}_[0-9]{6}',name)
          and re.fullmatch(r'[0-9a-f]{32}',run),'Séance C5 invalide')
    case=Mirror(previous)
    work=c.plain(a.STORE/name/'C5')
    out=c.plain(work/'pilot')
    plan=c.load_plan(out)
    check(plan['config']['run']==run and run!=previous and plan['config']['build']==a.REV,
          'Autre capture ou révision')
    a.record('C5 • Archives en lecture seule • '+name)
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
              and current['build']==a.REV,'Copie ou Live différents de C5')
        info=deepcopy(current)
    spec,expected=case.reference(c,info,remaining)
    project=c.plain(work.parent/'modproject.json')
    check(run not in info['runs'] and c.read(project)==expected,'Capture réutilisée ou projet différent')
    history=c.plain(work.parent/'suivi.txt').read_text('utf-8-sig')
    status=session_exit(history,case.stage)
    try:
        reports=c1.review(c,work,info,spec,project,remaining,case)
    except ValueError as exc:
        a.record('C5 • Non validé • '+str(exc))
        _,rows=c.verify(out,a.REV)
        boundaries(rows)
        raise
    a.record('C5 • Verrous et compteurs des deux Mario, reconnexion et restauration vérifiés.')
    a.record('Sortie BSD après capture '+status+(' • anormale' if status!='0x00000000' else ''))
    a.record('Empreinte de fin '+c.digest(out/'finish.json')+' • aucun fichier de séance modifié.')
    return reports
