"""C4. Trois publications tardives et une phase franchie en accéléré sur le smash de Mario."""
import hashlib
import importlib.util
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c3.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='ea47b996b1bf221c63961cb72d5118053380574b47f1843cf4a55f9cb306f8a8':
        raise ValueError('Lanceur C3 différent')
    spec=importlib.util.spec_from_file_location('bsd_c3',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c3=launcher()
c1,a,b,check=c3.c1,c3.a,c3.b,c3.check
MOVE=b.hash40('attack_s4_s')
CASES=(None,'B2','B1','B2')
CLEAR='ATTACK_CLEAR_ID'
ACTION='Un seul smash vers la droite, bien horizontal. Relâche aussitôt et reste immobile.'
WAIT='Relâche tout. Laisse Mario finir son mouvement.'


def scenario(empty,projects):
    check(not empty.get(b.H) and [len(projects[k]) for k in ('B1','B2')]==[8,9],
          'Règles de référence différentes')
    watch=dict(kind=0,motion=MOVE,bones=[])
    steps=[]
    checks=[]
    for n,case in enumerate(CASES,1):
        hits=list(projects[case]) if case else []
        if n==4:
            # Ces deux points sont bornés pour rester inactifs à la publication tardive.
            # Sur le coup suivant, Mario passe de 20 à 22 en franchissant le seuil 21.
            for start,end,rate in [(18,23,2.),(24,24,1.)]:
                hits.append(dict(fighter_kind=0,costume_slots=list(range(8)),motion=MOVE,
                                 category=29,frame_end=end,
                                 inject=dict(frame=start,command=a.RATE,args=[dict(t='n',v=rate)])))
        after=dict(generation=n-1,frame=34) if n>1 else None
        msg=dict(rules=dict(empty,hitbox_rules_scoped=hits) if case else empty,
                 partial_attacks_v1=True,measure_v1=dict(watch,after=after))
        steps.append(dict(message=msg,expect='installed',hold=30))
        # Le lecteur commun exige une plage continue. Le contrôle complémentaire
        # couvre aussi la transition de génération et le saut du quatrième coup.
        end={1:18,2:32,3:32,4:18}[n]
        commands=[]
        if n in (2,3):
            commands=[[37 if cmd==CLEAR else 0,cmd] for _,cmd in b.mario_commands(case)]
        checks.append(dict(install=n,costume=0,control=[14],commands=commands,
                           frames={str(f):dict(attacks=b.expected_mask(True,f) if case else (3 if 15<=f<=17 else 0))
                                   for f in range(14,end+1)}))
    return dict(filter=dict(watch,ticks=5400,stride=1),registered=[],checks=checks,
                script=dict(repeat=1,sessions=[steps]))


def position(rows,key):
    ticks=b.stable_ticks(rows,key)
    if not ticks:
        return None
    ids=sorted(ticks[max(ticks)],key=lambda x:x[2])
    check(len(ids)==2 and ids[0][2:]==(0,0) and ids[1][2]>0 and ids[1][3]==0
          and ids[0][0]!=ids[1][0],'Mario J1 et un seul CPU différent, premiers costumes')
    player,cpu=ids
    if any(abs(t[cpu]['x']-t[player]['x'])<50 for t in ticks.values()):
        return False
    if any(d['air'] or d['status']!=0 or d['attacks'] or d['stopped'] or abs(d['speed'])>.1
           for t in ticks.values() for d in t.values()):
        return None
    check(all(not d['damage'] for t in ticks.values() for d in t.values()),'Dégâts avant le smash')
    return True


def ready(trace,client,n):
    deadline=time.monotonic()+35
    shown=None
    while time.monotonic()<deadline:
        batch=trace.poll()
        check(not any(r['event'] in ('end','restored') for r in batch),'Fin prématurée de la mesure')
        state=position(trace.recent,(client.client,n))
        if state:
            return
        text=('Éloigne-toi du CPU puis arrête-toi. Attends le vert.' if state is False
              else 'Reste immobile et attends le vert.')
        if text!=shown:
            a.show(f'{n}/4 • Placement',text)
            shown=text
        until=time.monotonic()+.12
        while time.monotonic()<until:
            try:
                head,d=client.status(until)
            except TimeoutError:
                break
            if head=='Nro2Live':
                check(d['state']['active']==n,'Autre projet pendant le placement')
    raise TimeoutError('Placement non confirmé')


def rest(client,generation,last=False):
    deadline=time.monotonic()+(30 if last else 10)
    seen=not last
    while time.monotonic()<deadline:
        header,d=client.status(deadline)
        if header!='TrainingFrame' or d['generation']!=generation:
            continue
        check(d['kind']==0 and d['costume']==0,'Mario J1 premier costume requis')
        if not seen and d['motion']==MOVE and d['frame']>=30:
            seen=True
            a.show('4/4 • Coup détecté',WAIT)
        if seen and not d['air'] and not d['stopped'] and d['status']==0:
            return
    raise TimeoutError('Smash ou retour au repos non détecté')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    steps,=p.steps(trace.plan)
    start=time.monotonic()
    try:
        a.show('C4 • Préparation','Reste loin du CPU et attends le vert.')
        with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as conn:
            client=p.Client(conn,[],False)
            client.confirm(0,'installed',0)
            for n,step in enumerate(steps,1):
                if n>1:
                    ready(trace,client,n-1)
                msg=step['message']
                now=time.monotonic()
                entry=dict(client=client.client,generation=n,message=p.fingerprint(msg),sent_ms=round((now-start)*1000,3))
                log['sent'].append(entry)
                client.send(generation=n,**msg)
                if n>1:
                    a.show(f'{n-1}/4 • À toi',ACTION,c1.GREEN)
                active=client.confirm(n,'installed',n-1)
                entry.update(active=active,result='installed',ms=round(1000*(time.monotonic()-now),3))
                if n==1:
                    trace.first_control(client,1)
                else:
                    a.show(f'{n-1}/4 • Projet changé',WAIT)
                    rest(client,n)
            ready(trace,client,4)
            a.show('4/4 • À toi',ACTION,c1.GREEN)
            rest(client,4,last=True)
        log['complete']=True
        a.show('Quatre coups détectés','Reste en entraînement, sans frapper ni faire pause.')
    finally:
        c.write_new(out/'client.json',log)


def observation(rows,span,n,key,updates):
    case=CASES[n-1]
    first,last=span[0],span[-1]
    cut=updates[n]['seq']
    by_frame={}
    for i,r in enumerate(span):
        d=r['data']
        f=round(d['frame'])
        check(d['motion']==MOVE and d['status']==47 and not d['air'] and
              abs(f-d['frame'])<.001 and f not in by_frame and r['tick']==first['tick']+i,
              f'Coup {n} interrompu ou relevé ambigu vers {d["frame"]}')
        by_frame[f]=r
        expected=n+1 if n<4 and f>=34 else n
        check((r['client'],r['generation'])==(key,expected) and
              abs(d['rate']-(2 if n==4 and 18<=f<24 else 1))<.001,
              f'Coup {n} • projet ou vitesse inattendu à {f}')
        mask=b.expected_mask(True,f+1) if case else (3 if 14<=f<=16 else 0)
        check(d['attacks']==mask,f'Coup {n} • masque {d["attacks"]} à {f} au lieu de {mask}')
    expected_frames=[f for f in range(6,57) if not (n==4 and f in (19,21,23))]
    check(list(by_frame)==expected_frames,f'Coup {n} • progression effective {list(by_frame)}')
    if n<4:
        check(by_frame[33]['seq']<cut<by_frame[34]['seq'],f'Coup {n} • changement hors fenêtre')
    else:
        check(last['seq']<cut,'Déconnexion avant la fin du dernier smash')
    others=[r for r in rows[first['seq']-1:last['seq']] if r['event']=='fighter' and r['data']['kind']!=0]
    check(others and all(abs(r['data']['x']-first['data']['x'])>35 and not r['data']['attacks']
                         for r in others),f'Coup {n} • adversaire actif ou trop proche')
    # Les différences de cadence du CPU aux changements de statut de Mario
    # ne servent jamais à déduire une continuité de vie ou un contact.
    check({r['tick'] for r in others}>=set(range(first['tick']+1,last['tick'])),
          f'Coup {n} • adversaire sans relevé en pleine frappe')
    commands=[r for r in rows if r['event']=='dispatch' and first['tick']<=r['tick']<=last['tick']]
    order=[]
    for r in commands:
        d=r['data']
        f=round(d['frame'])
        sample=by_frame.get(f)
        check(sample and sample['tick']==r['tick'] and sample['seq']>r['seq'] and
              sample['data']['frame']==d['frame'] and sample['generation']==r['generation'] and
              (d['object'],d['kind'],d['costume'],d['motion'])==(first['data']['object'],0,0,MOVE),
              f'Coup {n} • commande étrangère ou décalée')
        order.append((f,d['category'],d['command']))
    if case:
        wanted=[(22 if n==4 and f==22 else f-1,37 if cmd==CLEAR else 0,cmd)
                for f,cmd in b.mario_commands(case)]
        if n==4:
            wanted.insert(0,(18,29,a.RATE))
            wanted.insert(-1,(24,29,a.RATE))
        check(order==wanted,f'Coup {n} • ordre de commandes différent {order}')
    else:
        # Au premier passage depuis le projet vide, seuls les retraits
        # autonomes sont autorisés. Le reset lié à ATTACK_NEW doit être ignoré.
        check(all(item==(34,37,CLEAR) for item in order),f'Première activation tardive • {order}')
    sites=[r['data']['site'] for r in commands if r['data']['category']!=29]
    check(len(sites)==len(set(sites)),f'Coup {n} • commande dupliquée')
    return dict(first=first['seq'],last=last['seq'],sites=sites,commands=[r['seq'] for r in commands],
                change=cut if n<4 else None,phase=22 if n==4 else 21 if case else None)


def verify(rows,raw,log,spec):
    client=log['sent'][0]['client']
    updates=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    check([(r['event'],r['client'],r['generation']) for r in updates]==
          [('installed',client,i) for i in range(1,5)]+[('restored',0,0)]
          and raw.count('NRO2 Live restored base')==1,'Quatre publications et un seul retour à la base requis')
    visits=[r for r in rows[updates[0]['seq']:updates[-1]['seq']-1] if r['event']=='fighter']
    players=[r for r in visits if r['data']['kind']==0]
    check(players and len({b.actor(r['data']) for r in players})==1 and players[0]['data']['costume']==0
          and len({r['data']['kind'] for r in visits})==2 and len({r['data']['object'] for r in visits})==2
          and all(not any(r['data'][k] for k in ('damage','shield','hit','stopped','costume')) for r in visits),
          'Contact, dégât ou identité différente')
    starts=[i for i,r in enumerate(players) if r['data']['motion']==MOVE and
            r['data']['status']==47 and abs(r['data']['frame']-6)<.001]
    check(len(starts)==4,f'{len(starts)} smashs horizontaux mesurés au lieu de quatre')
    reports=[]
    previous=0
    for n,i in enumerate(starts,1):
        gap=players[previous:i]
        check(any(r['data']['status']==0 and not r['data']['air'] for r in gap)
              and all(not r['data']['attacks'] for r in gap),f'Coup {n} • préparation ou repos inattendu')
        end=i
        while end<len(players) and players[end]['data']['status']==47 and players[end]['data']['motion']==MOVE:
            end+=1
        check(end<len(players) and players[end]['data']['status']==0 and not players[end]['data']['air'] and
              players[end]['tick']-players[end-1]['tick'] in (0,1),f'Coup {n} • retour au repos absent')
        reports.append(observation(rows,players[i:end],n,client,updates))
        previous=end
    check(all(not r['data']['attacks'] for r in players[previous:]) and
          [r['seq'] for r in rows if r['event']=='dispatch']==[s for report in reports for s in report['commands']],
          'Zone ou commande en dehors des quatre smashs')
    late,new,linked,skipped=[r['sites'] for r in reports]
    check(new==skipped and linked[1:]==[new[1],new[-1]] and linked[0] not in new
          and all(s in linked[1:] for s in late),'Réarmement, retrait indépendant ou phase incohérents')
    a.record(f'C4 • Trois changements après retrait, aucun retour de zone. Retraits indépendants au premier changement • {len(late)}.')
    a.record('C4 • Nouvelle frappe, continuation, nouvelle frappe. Passage de 20 à 22 vérifié. Vitesse normale rétablie.')
    return reports


def diagnose(c,work):
    # En cas de refus, inclure les transitions utiles dans le bilan conservé.
    import capture
    out=work/'pilot'
    try:
        raw=(out/'diag.txt').read_text('utf-8-sig')
        rows=capture.parse(raw,c.load_plan(out)['config'],True)
    except (OSError,ValueError,KeyError):
        return
    last=None
    changes=[]
    for r in rows:
        d=r['data']
        if r['event']=='dispatch':
            a.record(f"Commande • {r['tick']} • {d['command']} à {d['frame']} • {d['site']}")
        if r['event']!='fighter' or d['kind']!=0:
            continue
        state=(r['generation'],d['status'],d['attacks'],round(d['rate'],3),d['serial'])
        if last!=state and (d['motion']==MOVE or last and last[1]==47):
            changes.append((r['tick'],round(d['frame'],4),*state))
        last=state
    a.record('Tick, frame, projet, statut, zones, vitesse et identité • '+str(changes[:64]))


class Phases:
    stage='C4'
    title='C4 • Mario'
    instructions=('Mario J1 et Luigi CPU immobile, premiers costumes, à 0 %. Terrain d’entraînement. '
                  'Reste loin de Luigi et attends le vert.')
    result='C4 • Changements tardifs, réarmement et saut de frame vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)
    diagnose=staticmethod(diagnose)

    def __init__(self,finish):
        check(re.fullmatch(r'[0-9a-f]{64}',finish),'Empreinte de C3 manquante')
        self.finish=finish

    def reference(self,c,info,remaining):
        refs=[f for f in a.STORE.glob('A75_C3_*/C3/pilot/finish.json') if c.digest(c.plain(f))==self.finish]
        stamps=[c.read(c.plain(f)) for f in a.STORE.glob('A75_C2_*/C2/conforme.json')]
        check(len(refs)==len(stamps)==1,'Archive C2 ou C3 différente ou ambiguë')
        work=refs[0].parent.parent
        run=c.load_plan(work/'pilot')['config']['run']
        c3.review_saved(c,work.parent.name,run,stamps[0]['run'],info)
        info['previous']=dict(run=run,finish=self.finish)
        info['launcher']=c.digest(Path(__file__))
        info['runs']=info['runs']+[run,stamps[0]['run'],stamps[0]['info']['cape']['run']]
        repo=b.fixtures(a,c,a.STORE,cached_only=True)
        projects={case:c.read(repo/case/'live.json') for case in ('B1','B2')}
        info['projects']={case:c.digest(repo/case/'modproject.json') for case in projects}
        empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
        return scenario(empty,projects),repo/'B2'/'modproject.json'


def main(finish):
    c1.main(Phases(finish))
