"""C7. Changer les règles à l’impact puis reconnecter pendant le menu d’entraînement."""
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
    path=Path(__file__).with_name('bsd_c6.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='2e4115112a1c9f05cf01937630614de29ca7851216c4c4e5278e1489f968b55a':
        raise ValueError('Lecteur C6 différent')
    spec=importlib.util.spec_from_file_location('bsd_c6',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c6=launcher()
c3=c6.c5.c4.c3
c1,c2,a,b,check=c6.c1,c6.c2,c6.a,c6.b,c6.check
PLANT,MOVE=c2.PLANT,c2.MOVE
CLOCK=19_200_000
ACTION='Grand saut sur place, puis un aérien haut en montant. Relâche tout.'


def scenario(plan,empty):
    base=c2.scenario(plan,empty)
    watch={k:base['filter'][k] for k in ('kind','motion','bones')}
    bones=watch['bones']
    pair=base['script']['sessions'][0][0]['message']['rules'][b.H]
    # Conserver la vraie attaque et son retrait natif. Aucun ATTACK injecté.
    source=c3.scenario(plan,empty)['script']['sessions'][0][0]['message']['rules'][b.H]
    attack,=[deepcopy(r) for r in source if r.get('func')=='ATTACK' and r['suppress']]
    check(attack['frame_start']==5.5 and 6<=attack['frame_end']<6.5,'Site de frappe inattendu')
    attack['suppress']=False
    attack['overrides'].update(size=35.,hitlag=2.5)
    edits=deepcopy(pair)
    for r in edits:
        # Deux os normaux au lieu de XLU pendant F7–F9. Les trois autres témoignent.
        inj=r['inject']
        inj['frame']=inj['args'][3]['v']=6
        inj['args'][1]['v']=0

    def step(hits):
        rules=dict(empty,hitbox_rules_scoped=hits)
        return dict(message=dict(rules=rules,measure_v1=watch,partial_attacks_v1=True),
                    expect='installed',hold=30)
    # La nouvelle connexion avance seulement l’intangibilité du deuxième os.
    sessions=[[step([attack]+edits),step([attack,edits[1]])],[step(edits)],[step([pair[1]])]]
    first={str(f):dict(air=True,shield=False,attacks=int(f==7),
                       **{'bone:'+str(k):2 if f==7 and i>=2 else 0 for i,k in enumerate(bones)})
           for f in range(2,8)}
    last={str(f):c2.expected(bones,3,f) for f in range(2,13)}
    for f in range(3,7):
        last[str(f)]['bone:'+str(bones[1])]=2
    checks=[dict(install=i,costume=0,commands=[],frames=frames,control=[2])
            for i,frames in [(1,first),(4,last)]]
    return dict(filter=dict(watch,ticks=5400,stride=1),registered=[],checks=checks,
                script=dict(repeat=1,sessions=sessions))


def impact(client):
    deadline=time.monotonic()+40
    a.show('1/2 • Près de Mario',ACTION,c1.GREEN)
    while time.monotonic()<deadline:
        d=c6.look(client,1,deadline)
        if d['motion']==MOVE and d['contact']:
            return {k:d[k] for k in ('client','generation','object','motion','frame','seq','contact')}
        if d['motion']==MOVE and d['frame']>=11:
            break
    raise ValueError('Impact absent. Garde le bilan sans refaire le coup.')


def base_idle(trace):
    # Le retour à la base peut précéder de plusieurs dizaines de passages
    # l'atterrissage. Ne réarmer qu'une fois le geste terminé.
    trace.restored()
    limit=time.monotonic()+15
    while time.monotonic()<limit:
        for r in trace.poll():
            check(r['event'] not in ('end','installed','restored'),'Autre événement avant le repos')
            if r['event']=='fighter' and r['data']['kind']==PLANT and key(r)==(0,0):
                d=r['data']
                if not d['air'] and d['status']==0 and not d['attacks']:
                    return
        time.sleep(.08)
    raise TimeoutError('Retour au sol après la coupure non confirmé')


def pause(client,stamp):
    c6.rest(client,1)
    a.show('Ouvre le menu d’entraînement','Appuie une fois sur + dans Smash. Garde ce menu ouvert. Ne change aucun réglage.')
    start=last=time.monotonic()
    note=dict(prompt=stamp(),last_frame=None,reply=None)
    while time.monotonic()-start<25:
        try:
            head,d=client.status(time.monotonic()+.4)
        except TimeoutError:
            continue
        if head=='TrainingFrame':
            check(d['generation']==1 and d['kind']==PLANT and d['costume']==0,'Autre projet avant la pause')
            last=time.monotonic()
            note.update(last_frame=stamp(),reply=None)
        else:
            check(d['state']['active']==1 and d['state']['requested']==1 and not d['error'],
                  'État Live inattendu avant la coupure')
            if d['generation']==0 and time.monotonic()-last>=1.5:
                note['reply']=stamp()
                break
    if note['reply'] is None:
        a.record('Pause non détectée dans le délai. Conservation des autres mesures.')
    note['cut']=stamp()
    return note


def resume(client,entry,stamp,note,instructions=None):
    # Une confirmation spontanée ne sert pas au verdict. Après reprise, demander
    # l’état de la même génération sans retransmettre les règles.
    until=time.monotonic()+6
    note.update(early=False,ack=None,query=None)
    while time.monotonic()<until:
        try:
            head,body=client.status(until)
        except TimeoutError:
            break
        if head=='TrainingFrame' or body['state']['active']:
            note['early']=True
            break
    if instructions is None:
        a.show('Ferme le menu d’entraînement','Appuie sur + pour reprendre le jeu. Reste immobile et attends le panneau.')
    else:
        a.show(*instructions)
    note['resume']=stamp()
    limit=time.monotonic()+22
    while time.monotonic()<limit:
        head,d=client.status(limit)
        if head!='Nro2Live':
            continue
        state=d['state']
        check(state['requested'] in (0,1) and not state['rejection'] and not d['error']
              and not d['attack_conflicts'],'Projet de reprise refusé ou en conflit')
        if state['active']==0:
            continue
        check(state['requested']==state['active']==1,'Génération obsolète à la reprise')
        if d['generation']==1:
            note['ack']=stamp()
        if note['query'] is None:
            client.send(status_v1=True)
            note['query']=stamp()
        elif d['generation']==0:
            at=stamp()
            note.update(status=at,client=client.client,generation=state['active'])
            entry.update(active=1,result='installed',ms=round(at-entry['sent_ms'],3))
            return
    raise TimeoutError('Statut de reprise non reçu')


def identify(client,log):
    # Pendant la pause, le serveur peut déjà identifier le nouveau client,
    # mais la restauration attend le prochain passage du combattant.
    limit=time.monotonic()+4
    while not client.client and time.monotonic()<limit:
        try:
            client.status(time.monotonic()+.4)
        except TimeoutError:
            pass
    check(client.client and client.client not in {e['client'] for e in log['sent']},
          'Nouvelle connexion absente pendant la pause')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    first,second,third=p.steps(trace.plan)
    start=time.monotonic()
    def stamp():
        return round((time.monotonic()-start)*1000,3)
    def connect():
        return socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5)
    def send(client,steps,n,confirm=True):
        msg=steps[n-1]['message']
        entry=dict(client=client.client,generation=n,message=p.fingerprint(msg),sent_ms=stamp())
        log['sent'].append(entry)
        client.send(generation=n,**msg)
        if confirm:
            active=client.confirm(n,'installed',n-1)
            entry.update(active=active,result='installed',ms=round(stamp()-entry['sent_ms'],3))
        return entry
    try:
        a.show('C7 • Préparation','Reste loin de Mario et attends le panneau.')
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            send(client,first,1)
            trace.first_control(client,1)
            c3.wait_ready(trace,client,1)
            log['contact']=impact(client)
            send(client,first,2)
            log['cut']=stamp()
        a.show('Impact détecté','Relâche tout. Laisse la Plante retomber. Attends avant de faire pause.')
        base_idle(trace)
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            send(client,second,1)
            note=log['pause']=pause(client,stamp)
        a.show('Garde le menu ouvert','Reconnexion automatique. Attends le signal pour reprendre.')
        time.sleep(.65)
        with connect() as sock:
            client=p.Client(sock,[],False)
            identify(client,log)
            entry=send(client,third,1,False)
            resume(client,entry,stamp,note)
            a.show('Reprise • Placement','Attends le panneau avant le dernier coup.')
            trace.restored()
            c3.wait_ready(trace,client,2)
            a.show('2/2 • Loin de Mario',ACTION,c1.GREEN)
            deadline=time.monotonic()+40
            while time.monotonic()<deadline:
                d=c6.look(client,1,deadline)
                if d['motion']==MOVE:
                    break
            else:
                raise TimeoutError('Aérien haut témoin absent')
            a.show('2/2 • Coup détecté','Relâche tout. Laisse la Plante retomber.')
            c6.rest(client,1)
        log['complete']=True
        a.show('Deux coups détectés','Reste en entraînement, sans frapper ni faire pause.')
    finally:
        c.write_new(out/'client.json',log)


def key(r):
    return r['client'],r['generation']


def action(player,lo,hi):
    jump=player[lo-1]
    d=jump['data']
    expected=c3.JUMPS.get(d['motion'])
    span=player[lo:hi]
    check(lo>0 and hi<len(player) and expected and d['air'] and d['status']==11
          and jump['tick']+1==span[0]['tick'] and b.actor(d)==b.actor(span[0]['data']),
          'Départ du saut non reconnu')
    frames=[r['data']['frame'] for r in span]
    check(frames[0] in (0,1) and frames[-1]>=13 and
          all(y>=x and y-x<=1.001 for x,y in zip(frames,frames[1:])) and
          all(r['data']['status']==c6.AIR and r['data']['air'] and
              abs(r['data']['rate']-1)<.001 for r in span if r['data']['frame']<13),
          'Aérien incomplet, ralenti ou interrompu')
    return [r for r in span if r['data']['frame']<13],expected


def target(rows,player,lo,span,near,expected):
    from capture import target_changes
    following={}
    for i,src in enumerate(span,lo):
        dst=player[i+1]
        following[src['seq']]=[r for r in rows[src['seq']:dst['seq']-1] if r['event']=='fighter']
    changes=target_changes(span,following,dict(kind=0,costume=0,deltas=[expected] if near else []))
    cpu=[r for group in following.values() for r in group]
    gap=abs(cpu[0]['data']['x']-span[0]['data']['x'])
    check((gap<=22 and cpu[0]['data']['damage']==0) if near else gap>=48,
          f'Distance ou dégâts initiaux inattendus • écart {gap:.1f}')
    stopped=[r for r in cpu if r['data']['stopped']]
    contacts=[r for r in span if r['data']['hit']]
    if not near:
        check(not stopped and not contacts and all(not r['data']['stopped'] for r in span),
              'Contact ou arrêt du témoin à distance')
        return
    start=next(i for i,r in enumerate(cpu) if r['data']['damage']>0)
    check(contacts and len(stopped)>=3 and stopped==cpu[start:start+len(stopped)] and
          abs(stopped[0]['tick']-contacts[0]['tick'])<=1 and not cpu[-1]['data']['stopped'],
          'Impact et arrêt de Mario non concordants')
    a.record(f"Impact • distance {gap:.1f} • hausses {changes} • {len(stopped)} relevés de Mario à l’arrêt.")
    return stopped


def check_bones(span,bones,indices,client,near):
    for r in span:
        d=r['data']
        frame=int(d['frame'])
        native=6<=frame<9
        parts=d['parts'] or []
        here={k:i for k,i,v in parts}
        check(len(parts)==len(set(here.values()))==5 and set(here)==set(bones)
              and all(type(i) is int and 0<=i<128 for i in here.values()),'Os incomplets ou ambigus')
        if not indices:
            indices.update(here)
        states={k:v for k,i,v in parts}
        expected=[2 if native else 0]*5
        if near and native:
            if key(r)==(client,1):
                expected[:2]=[0,0]
            elif key(r)==(client,2):
                expected[1]=0
        if not near and 2<=frame<6:
            expected[1]=2
        check(indices==here and d['whole']==0 and d['attacks']==int(native)
              and all(type(states[k]) is int and states[k]==v for k,v in zip(bones,expected)),
              f"Zone ou os inattendus au passage {r['tick']} • {[states[k] for k in bones]} • attendu {expected}")


def check_pause(player,rows,log,updates):
    return pause_evidence(player,rows,log['pause'],log['sent'][2],log['sent'][3],updates[3:6])


def pause_evidence(player,rows,note,opening,entry,updates):
    before,restore,after=updates
    t=entry['sent_ms']
    check(note['reply'] is not None and note['last_frame'] is not None and
          opening['sent_ms']<=note['prompt']<=note['last_frame']<=note['reply']<=note['cut']<t
          and note['reply']-note['last_frame']>=1499 and note['early'] is False
          and note['resume']-t>=5999 and note['resume']<=note['query']<=note['status']
          and abs(note['status']-t-entry['ms'])<.01 and note['client']==entry['client']
          and note['generation']==1,'Pause, reconnexion ou relecture du statut non démontrée')
    # Une latence réseau seule ne prouve pas une pause. Il faut une seule
    # interruption de l’horloge des callbacks pendant laquelle le réseau a travaillé.
    section=[r for r in player if before['seq']<r['seq']<after['seq']]
    gaps=[(x,y) for x,y in zip(section,section[1:]) if y['time']-x['time']>=5*CLOCK]
    check(len(gaps)==1,'Pause du pilote non isolée')
    x,y=gaps[0]
    worker=[r for r in rows if r['event'] in ('received','prepared') and key(r['data'])==key(after)]
    check([r['event'] for r in worker]==['received','prepared'] and
          x['time']<worker[0]['data']['worker_time']<=worker[1]['data']['worker_time']<y['time']
          and y['time']-worker[1]['data']['worker_time']>=5*CLOCK
          and key(x)==key(y)==key(before) and y['seq']<restore['seq']<after['seq']
          and restore['tick']==y['tick']==after['tick'] and all(r['data']['status']==0 and
          not r['data']['air'] and not r['data']['attacks'] for r in (x,y)),
          'État préparé pendant la pause ou retour à la base avant reprise non établi')
    seconds=round((y['time']-x['time'])/CLOCK,3)
    a.record(f"Pause • {seconds} s entre deux relevés au repos. Projet préparé en attente, base rétablie avant installation.")
    a.record(f"Statut relu sur la nouvelle connexion • génération {note['generation']} • {entry['ms']} ms, pause comprise.")
    return seconds


def verify_actions(rows,raw,log,spec):
    sent=log['sent']
    one,two,three=[sent[i]['client'] for i in (0,2,3)]
    updates=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    sequence=[(one,1),(one,2),(0,0),(two,1),(0,0),(three,1),(0,0)]
    check(len({one,two,three})==3 and [key(r) for r in updates]==sequence and
          all(r['event']==('installed' if r['client'] else 'restored') for r in updates)
          and raw.count('NRO2 Live restored base')==3 and not any(s in raw for s in
          ('HURT_RANGE failed','HURT_RANGE restore failed','NRO3 ignored frame','NRO2 Live timeout')),
          'Publications, refus ou retours à la base inattendus')
    visits=[r for r in rows[updates[0]['seq']:updates[-1]['seq']-1] if r['event']=='fighter']
    player=[r for r in visits if r['data']['kind']==PLANT]
    cpu=[r for r in visits if r['data']['kind']==0]
    check(len(player)+len(cpu)==len(visits) and len({b.actor(r['data']) for r in player})==1
          and len({r['data']['object'] for r in cpu})==1 and player[0]['data']['object']!=cpu[0]['data']['object']
          and all(y['tick']==x['tick']+1 for x,y in zip(player,player[1:]))
          and all(not r['data']['costume'] and not r['data']['shield'] and not c6.c5.active(r)
                  and r['data']['status'] not in (c6.DEAD,c6.STANDBY,c6.REBIRTH) for r in visits)
          and all(not r['data']['damage'] and (r['data']['motion']==MOVE or not r['data']['attacks'])
                  for r in player) and all(not r['data']['attacks'] for r in cpu)
          and not any(r['event']=='dispatch' for r in rows),'Combattant, commande ou continuité hors scénario')
    moves=c6.ranges(player,lambda d:d['motion']==MOVE)
    check(len(moves)==2,f'{len(moves)} aérien(s) observé(s) au lieu de deux')
    (lo,hi),(lo2,hi2)=moves
    first,expected=action(player,lo,hi)
    last,_=action(player,lo2,hi2)
    check(any(r['data']['status']==0 and not r['data']['air'] and key(r)==(0,0)
              for r in player[hi:lo2]) and first[-1]['seq']<updates[3]['seq'] and updates[5]['seq']<last[0]['seq']
          and all(key(r)==(three,1) for r in last)
          and any(r['data']['status']==0 and not r['data']['air'] for r in player[hi2:]),
          'Retour au repos ou génération du coup témoin non confirmé')
    stops=target(rows,player,lo,first,True,expected)
    target(rows,player,lo2,last,False,expected)
    changes=[round(y['data']['damage']-x['data']['damage'],3) for x,y in zip(cpu,cpu[1:])
             if x['data']['damage']!=y['data']['damage']]
    check(changes==[expected] and cpu[0]['data']['damage']==0,'Autre variation des dégâts de Mario')
    swap,reset=updates[1:3]
    check(stops[0]['seq']<swap['seq']<reset['seq']<stops[-1]['seq'],
          'Changement ou coupure en dehors de l’arrêt de Mario')
    # Le gel de la cible et la progression fractionnaire de la Plante sont distincts.
    contact=log['contact']
    frozen=[r for r in first if r['data']['hit'] and 6<=r['data']['frame']<9]
    check(key(contact)==(one,1) and contact['motion']==MOVE and contact['contact'] is True
          and contact['object']==first[0]['data']['object'] and
          sent[1]['sent_ms']<=log['cut']<=sent[2]['sent_ms'] and
          any(key(r)==(one,1) and abs(r['data']['frame']-contact['frame'])<.0001 for r in frozen),
          'Déclencheur de la coupure non rapproché du contact')
    held=[r for r in frozen if stops[0]['seq']<r['seq']<stops[-1]['seq']]
    check({key(r) for r in held}=={(one,1),(one,2),(0,0)}
          and len({int(r['data']['frame']) for r in held})==1,
          'Trois états non observés sur la même frame à l’impact')
    indices={}
    bones=spec['filter']['bones']
    check_bones(first,bones,indices,one,True)
    check_bones(last,bones,indices,three,False)
    a.record(f"Impact • changement au passage {swap['tick']}, retour à la base à {reset['tick']}. Deux os rétablis pendant l’arrêt.")
    a.record('Après reconnexion • deuxième os seul avancé, zone F7–F9. Aucun dégât supplémentaire.')
    actions=dict(first=first[0]['seq'],last=last[0]['seq'],stops=len(stops),damage=expected,
                 change=swap['tick'],restored=reset['tick'])
    return actions,player,updates


def verify(rows,raw,log,spec):
    actions,player,updates=verify_actions(rows,raw,log,spec)
    return dict(actions,pause=check_pause(player,rows,log,updates))


def diagnose(c,work):
    # Afficher les seuls changements utiles. Le journal complet reste sur le PC.
    folder=work/'pilot'
    log=folder/'client.json'
    if log.is_file():
        data=json.loads(log.read_bytes())
        a.record('Contact et pause • '+str([data.get(k) for k in ('contact','cut','pause')]))
    path=folder/'diag.txt'
    if not path.is_file():
        path=work/'diag-interrompu.txt'
    if not path.is_file():
        return
    last={}
    details=[]
    with path.open(encoding='utf-8-sig',errors='replace') as stream:
        for line in stream:
            if not line.startswith('V75 '):
                continue
            try:
                r=json.loads(line[4:])
            except ValueError:
                continue
            d=r['data']
            if r['event'] in ('installed','restored','received','prepared','refused'):
                details.append((r['event'],r['seq'],r['tick'],key(d),r['time'],d.get('worker_time')))
            if r['event']!='fighter':
                continue
            k=d['kind']
            state=(key(r),d['serial'],d['motion']==MOVE,d['attacks'],d['hit'],d['stopped'],
                   round(d['damage'],3),[v for _,_,v in d['parts'] or []])
            previous=last.get(k)
            gap=round((r['time']-previous[1])/CLOCK,3) if previous else 0
            if not previous or previous[0]!=state or gap>1:
                details.append((r['seq'],r['tick'],k,round(d['frame'],5),gap,*state))
            last[k]=state,r['time']
    a.record('Relevé, passage, type, frame, intervalle, projet, segment, aérien, zone, contact, arrêt, dégâts, os')
    for item in details if len(details)<=54 else details[:32]+details[-22:]:
        a.record(str(item))


class Impact:
    stage='C7'
    title='C7 • La Plante'
    instructions=('Plante J1, Mario CPU immobile à 0 %, premiers costumes. Terrain d’entraînement, '
                  'usure désactivée. Reste loin de Mario et attends le panneau.')
    result='C7 • Impact, pause et reprise vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)
    diagnose=staticmethod(diagnose)
    interrupted=staticmethod(lambda work: diagnose(None,work))

    def __init__(self,prev,finish):
        check(all(re.fullmatch(r'[0-9a-f]{64}',s) for s in (prev,finish)),'Empreinte de C5 ou C6 manquante')
        self.prev=prev
        self.finish=finish

    def reference(self,c,info,remaining):
        def find(stage,digest):
            refs=[f for f in a.STORE.glob(f'A75_{stage}_*/{stage}/pilot/finish.json')
                  if c.digest(c.plain(f))==digest]
            check(len(refs)==1,'Archive absente ou ambiguë • '+stage)
            out=refs[0].parent
            return out.parent.parent.name,c.load_plan(out)['config']['run']
        name,run=find('C6',self.finish)
        c6.review_saved(c,name,run,self.prev,info)
        stamps=[c.read(c.plain(f)) for f in a.STORE.glob('A75_C4_*/C4/conforme.json')]
        check(len(stamps)==1,'Séance C4 ambiguë')
        info['runs']=stamps[0]['info']['runs']+[stamps[0]['run'],find('C5',self.prev)[1],run]
        check(len(info['runs'])==len(set(info['runs'])),'Identifiants de séances réutilisés')
        info['previous']=dict(run=run,finish=self.finish)
        info['launcher']=c.digest(Path(__file__))
        _,project=c2.plant_reference(c,info)
        empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
        a.record('C1 à C6 relus • aucun rejeu.')
        return scenario(c.load_plan(project.parent),empty),project


def main(prev,finish):
    c1.main(Impact(prev,finish))


def reread(name,run,prev,finish):
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    c,_,_=a.load_code()
    return c6.review_archive(c,name,run,Impact(prev,finish))
