"""C6. Suivre la Plante à l'atterrissage, au KO et après réapparition."""
from copy import deepcopy
import hashlib
import importlib.util
import os
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c5.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='5acefb247824db1b1d42c891d99bb1964d3bdd31c7321b666858214b3052e17f':
        raise ValueError('Lecteur C5 différent')
    spec=importlib.util.spec_from_file_location('bsd_c5',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c5=launcher()
c1,a,b,check=c5.c1,c5.a,c5.b,c5.check
c2=c5.c4.c3.c2
PLANT,MOVE=c2.PLANT,c2.MOVE
# Valeurs de lua_const.rs de skyline-smash 258a5666, dépendance du candidat.
WAIT,LAND_NORMAL,LAND,AIR,DEAD,REBIRTH,STANDBY=0,0x16,0x18,0x36,0xB5,0xB6,0x1D6
SLOW=.25
START=12
ACTION='Grand saut sur place puis aérien haut en montant. Relâche tout.'


def expected(bones,n,f):
    result=c2.expected(bones,3,f)
    if n<3:
        result['locked']=True
        if 3<=f<=4:
            result['bone:'+str(bones[0])]=2
        if f>=3:
            result['bone:'+str(bones[1])]=2
    else:
        result['locked']=False
    return result


def scenario(base,empty):
    bones=base['filter']['bones']
    pair=deepcopy(base['script']['sessions'][0][0]['message']['rules'][b.H])
    check(len(pair)==2 and not empty[c5.FAMILY],'Référence C2 ou récupération différente')
    for rule in pair:
        args=rule['inject']['args']
        # La fin à 90 ne doit pas être atteinte pendant les deux interruptions.
        args[2]['v']=args[4]['v']=90
    rate=dict(fighter_kind=PLANT,costume_slots=[0],motion=MOVE,category=29,frame_end=89,
              inject=dict(frame=START,command=a.RATE,args=[dict(t='n',v=SLOW)]))
    lock=dict(fighter_kind=PLANT,status=-2,motions=[MOVE],costume_slots=[0],
              expected='normal',trigger='reuse_on_air',freefall='native',reuse='up')
    watch=dict(kind=PLANT,motion=MOVE,bones=bones)
    steps=[]
    checks=[]
    for n in range(1,6):
        cut=n in (2,4)
        after=dict(generation=n-1,frame=4) if cut else None
        rules=empty if n==5 else dict(empty,hitbox_rules_scoped=pair[int(cut):]+[rate],
                                      recovery_rules_scoped=[lock])
        msg=dict(rules=rules,measure_v1=dict(watch,after=after),partial_attacks_v1=True)
        steps.append(dict(message=msg,expect='installed',hold=30))
        lo=5 if cut else 2
        hi=4 if n in (1,3) else 12
        checks.append(dict(install=n,costume=0,control=[lo],commands=[],
                           frames={str(f):expected(bones,(n+1)//2,f) for f in range(lo,hi+1)}))
    return dict(filter=dict(watch,ticks=5400,stride=1),registered=[],checks=checks,
                script=dict(repeat=1,sessions=[steps]))


def look(client,n,deadline):
    while time.monotonic()<deadline:
        head,d=client.status(deadline)
        if head=='Nro2Live':
            check(d['state']['active']==n,'Autre projet pendant la mesure')
        elif head=='TrainingFrame' and d['generation']==n:
            check((d['kind'],d['costume'])==(PLANT,0),'Plante en J1, premier costume')
            return d
    raise TimeoutError('Signal de la Plante absent')


def ready(trace,client,n):
    end=time.monotonic()+35
    shown=None
    while time.monotonic()<end:
        batch=trace.poll()
        check(not any(r['event'] in ('end','restored') for r in batch),'Fin prématurée')
        ticks=b.stable_ticks(trace.recent,(client.client,n))
        if ticks:
            ids=sorted(ticks[max(ticks)],key=lambda t:t[2])
            check(len(ids)==2 and ids[0][2:]==(0,0) and ids[1][2:]==(PLANT,0)
                  and ids[0][0]!=ids[1][0],'Un seul Mario CPU et la Plante, premiers costumes')
            cpu,j1=ids
            if all(not d['air'] and d['status']==WAIT and abs(d['speed'])<.1
                   and not d['damage'] and not d['stopped'] for pair in ticks.values() for d in pair.values()):
                gap=ticks[max(ticks)][j1]['x']-ticks[max(ticks)][cpu]['x']
                if abs(gap)>=30:
                    return 'gauche' if gap<0 else 'droite'
                if shown is None:
                    a.show('C6 • Placement','Éloigne-toi un peu de Mario sans quitter le terrain. Arrête-toi et attends le vert.')
                    shown=True
        until=time.monotonic()+.12
        while time.monotonic()<until:
            try:
                look(client,n,until)
            except TimeoutError:
                break
    raise TimeoutError('Placement à distance non confirmé')


def rest(client,n):
    end=time.monotonic()+30
    start=None
    while time.monotonic()<end:
        d=look(client,n,end)
        if d['status']==WAIT and not d['air'] and not d['stopped']:
            if start is None:
                start=d['seq']
            if d['seq']-start>=(200 if n==4 else 6):
                return
        else:
            start=None
    raise TimeoutError('Retour au repos non confirmé')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    steps,=p.steps(trace.plan)
    start=time.monotonic()
    def send(client,n,title=None,text=None):
        msg=steps[n-1]['message']
        now=time.monotonic()
        entry=dict(client=client.client,generation=n,message=p.fingerprint(msg),sent_ms=round((now-start)*1000,3))
        log['sent'].append(entry)
        client.send(generation=n,**msg)
        if title:
            a.show(title,text,c1.GREEN)
        active=client.confirm(n,'installed',n-1)
        entry.update(active=active,result='installed',ms=round(1000*(time.monotonic()-now),3))
    try:
        a.show('C6 • Préparation','Reste sur le terrain, loin de Mario. Attends le vert.')
        with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as conn:
            client=p.Client(conn,[],False)
            client.confirm(0,'installed',0)
            send(client,1)
            trace.first_control(client,1)
            ready(trace,client,1)
            send(client,2,'1/3 • Sur le terrain',ACTION)
            a.show('1/3 • Coup détecté','Relâche tout. La fin du coup est ralentie. Attends le vert.')
            rest(client,2)
            send(client,3)
            side=ready(trace,client,3)
            send(client,4,'2/3 • Hors du terrain',
                 f'Cours dans le vide à {side}, sans sauter. Dès que tu quittes le bord, fais un aérien haut. Relâche tout et laisse la Plante tomber.')
            a.show('2/3 • Laisse-toi tomber','Ne remonte pas. Après le KO, descends de la plateforme si besoin puis reste immobile. Attends le vert.')
            rest(client,4)
            send(client,5)
            ready(trace,client,5)
            a.show('3/3 • Sur le terrain',ACTION,c1.GREEN)
            end=time.monotonic()+35
            while time.monotonic()<end:
                d=look(client,5,end)
                if d['motion']==MOVE:
                    break
            else:
                raise TimeoutError('Aérien haut témoin absent')
            a.show('3/3 • Coup détecté','Relâche tout. Laisse la Plante retomber.')
            rest(client,5)
        log['complete']=True
        a.show('Trois coups détectés','Reste en entraînement, sans frapper ni faire pause.')
    finally:
        c.write_new(out/'client.json',log)


def ranges(player,condition):
    spans=[]
    for i,r in enumerate(player):
        if condition(r['data']):
            if spans and spans[-1][1]==i:
                spans[-1][1]+=1
            else:
                spans.append([i,i+1])
    return spans


def observed(span,bones,n,updates,commands,ids,following):
    modified=n<3
    first=span[0]
    start=first['data']['frame']
    check(start in (0,1) and len(span)>=12 and len({b.actor(r['data']) for r in span})==1,
          f'Coup {n} incomplet ou identité différente')
    if modified:
        check(start==0 and not first['data']['locked'],f'Coup {n} • départ sans verrou non confirmé')
    trigger=None
    for i,r in enumerate(span):
        d=r['data']
        elapsed=start+i
        frame=elapsed if not modified or elapsed<START else START+(elapsed-START)*SLOW
        f=int(frame)+1
        check(r['tick']==first['tick']+i and frame<90 and abs(frame-d['frame'])<.001 and
              abs(d['rate']-(SLOW if modified and frame>=START else 1))<.001,
              f"Coup {n} • vitesse ou progression au passage {r['tick']} • {d['frame']}, {d['rate']}")
        check(r['generation']==(2*n-int(f<=4) if modified else 5) and
              not d['damage'] and d['stall'] is None and d['timer'] is None,f'Coup {n} • état inattendu à F{f}')
        parts=d['parts'] or []
        indices={bone:index for bone,index,_ in parts}
        check(len(parts)==len(set(indices.values()))==5 and set(indices)==set(bones) and
              all(type(k) is int and 0<=k<128 for k in indices.values()),'Capsules manquantes ou ambiguës')
        if not ids:
            ids.update(indices)
        check(indices==ids,'Correspondance des os modifiée pendant la vie du combattant')
        values={**d,**{'bone:'+str(bone):v for bone,_,v in parts}}
        wanted=expected(bones,n,f)
        # Le contact au sol peut précéder d'un passage le statut d'atterrissage.
        # Ce dernier relevé du coup doit encore satisfaire tous les autres contrôles.
        if not d['air']:
            nxt=following['data']
            check(i==len(span)-1 and n in (1,3) and following['tick']==r['tick']+1
                  and b.actor(d)==b.actor(nxt) and not nxt['air']
                  and nxt['status'] in (LAND,LAND_NORMAL),
                  f"Coup {n} • contact au sol hors transition au passage {r['tick']}")
            wanted['air']=False
        if f==1:
            wanted['locked']=False
        for field,v in wanted.items():
            check(type(values[field]) is type(v) and values[field]==v,
                  f'Coup {n} • {field} à F{f} • {values[field]} au lieu de {v}')
        if modified and elapsed==START:
            trigger=r
    if modified:
        check(trigger and span[-1]['data']['frame']>=START+1 and
              span[3]['seq']<updates[2*n-1]['seq']<span[4]['seq'],
              f'Coup {n} • retrait ou ralentissement non mesuré')
        cmd=commands[n-1]
        d=cmd['data']
        check((cmd['tick'],cmd['generation'])==(trigger['tick'],2*n) and cmd['seq']<trigger['seq'] and
              (d['object'],d['kind'],d['costume'],d['motion'],d['category'],d['command'],d['frame'])==
              (first['data']['object'],PLANT,0,MOVE,29,a.RATE,START),
              f'Coup {n} • commande de vitesse non concordante')
    return dict(first=first['seq'],last=span[-1]['seq'],frame=span[-1]['data']['frame'],
                serial=first['data']['serial'],indices=[ids[k] for k in bones])


def verify(rows,raw,log,spec):
    client=log['sent'][0]['client']
    updates=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    check([(r['event'],r['client'],r['generation']) for r in updates]==
          [('installed',client,i) for i in range(1,6)]+[('restored',0,0)] and
          raw.count('NRO2 Live restored base')==1 and not any(s in raw for s in
          ('HURT_RANGE failed','HURT_RANGE restore failed','RECOVERY invalid snapshot')),
          'Publications ou retour à la base non conformes')
    visits=[r for r in rows[updates[0]['seq']:updates[-1]['seq']-1] if r['event']=='fighter']
    player=[r for r in visits if r['data']['kind']==PLANT]
    cpu=[r for r in visits if r['data']['kind']==0]
    check(player and cpu and len(cpu)+len(player)==len(visits) and
          len({r['data']['object'] for r in cpu})==1 and
          not {r['data']['object'] for r in cpu}.intersection(r['data']['object'] for r in player) and
          all(not any(r['data'][k] for k in ('costume','hit','shield','damage')) for r in visits) and
          all(not c5.active(r) and not r['data']['attacks'] and r['data']['status'] not in (DEAD,REBIRTH)
              for r in cpu),'Adversaire, costume ou contact inattendu')
    moves=ranges(player,lambda d:d['motion']==MOVE and d['status']==AIR)
    deaths=ranges(player,lambda d:d['status']==DEAD)
    spawns=ranges(player,lambda d:d['status']==REBIRTH)
    check(len(moves)==3 and len(deaths)==len(spawns)==1,
          f'{len(moves)} aérien(s) haut, {len(deaths)} KO et {len(spawns)} réapparition(s)')
    (first,land),(second,ko),(third,end)=moves
    dead,after_dead=deaths[0]
    spawn,leave=spawns[0]
    check(first>0 and land+1<second and ko==dead and after_dead<=spawn and leave<third and end<len(player)
          and player[land]['data']['status']==LAND and not player[land]['data']['air'],
          'Atterrissage ou passage direct du coup au KO puis à la réapparition non établi')
    # Seul STANDBY peut séparer DEAD et REBIRTH. Ne jamais ignorer ces relevés.
    waiting=player[after_dead:spawn]
    check(all((r['data']['status']==STANDBY)==(after_dead<=i<spawn) for i,r in enumerate(player))
          and all(not r['data']['air'] and not c5.active(r) and r['data']['whole']==3
                  and not r['data']['attacks'] and r['generation']==4 for r in waiting),
          'État intermédiaire inattendu entre le KO et la réapparition')
    # Un changement de segment seul ne prouve jamais un KO.
    life=player[first:spawn]
    next_life=player[spawn:end]
    check(len({b.actor(r['data']) for r in life})==len({b.actor(r['data']) for r in next_life})==1 and
          life[-1]['data']['serial']!=next_life[0]['data']['serial'] and
          all(y['tick']==x['tick']+1 for x,y in zip(player[first:end],player[first+1:end])),
          'Trou ou identité ambiguë avant ou après le KO')
    for lo,hi,install in ((0,first,1),(land,second,3),(leave,third,5),(end,len(player),None)):
        idle=[r for r in player[lo:hi] if r['data']['status']==WAIT and not r['data']['air'] and
              abs(r['data']['rate']-1)<.001 and not c5.active(r)]
        check(idle and (install is None or idle[-1]['seq']>updates[install-1]['seq']),
              'Repos sans verrou à vitesse normale non confirmé')
    check(player[land+1]['seq']<updates[2]['seq'] and player[leave]['seq']<updates[4]['seq'] and
          any(r['data']['status']==WAIT and r['seq']<updates[4]['seq'] for r in player[leave:third]),
          'Changement trop tôt pour contrôler la restitution avant le retrait')
    # Le relevé précède la mise à jour des verrous. Le premier passage de sortie
    # peut encore lire le verrou. Le suivant doit montrer son effacement.
    for lo,hi in ((0,first),(land,second),(dead,third),(end,len(player))):
        for i in range(lo,hi):
            r=player[i]
            check(not r['data']['attacks'] and r['data']['timer'] is None and
                  (i in (land,dead) or not r['data']['locked']),f"État hérité au passage {r['tick']}")
    commands=[r for r in rows if r['event']=='dispatch']
    check(len(commands)==2,'Deux ralentissements seulement sont attendus')
    reports=[]
    ids={}
    cpu_ticks={r['tick'] for r in cpu}
    for n,(lo,hi) in enumerate(moves,1):
        segment=player[lo:hi]
        check(all(r['tick'] in cpu_ticks for r in segment[1:-1]),f'Coup {n} • témoin CPU absent')
        reports.append(observed(segment,spec['filter']['bones'],n,updates,commands,ids if n<3 else {},player[hi]))
    a.record(f"C6 • Fin des coups ralentis à {reports[0]['frame']} (atterrissage) et {reports[1]['frame']} (KO direct).")
    a.record('C6 • Retraits entre F4 et F5. Le second os et le verrou restent actifs jusqu’à chaque interruption.')
    a.record(f"C6 • KO au passage {player[dead]['tick']}, {len(waiting)} relevé(s) en attente, réapparition à {player[spawn]['tick']}. Verrou effacé sous le même projet.")
    a.record('C6 • Après réapparition, les cinq os et la zone suivent la fenêtre native F7–F9. Vitesse normale.')
    return dict(moves=reports,death=player[dead]['seq'],rebirth=player[spawn]['seq'])


def diagnose(c,work):
    path=work/'pilot/diag.txt'
    if not path.is_file():
        path=work/'diag-interrompu.txt'
    if not path.is_file():
        return
    import json
    last=None
    changes=[]
    for line in path.read_text('utf-8-sig',errors='replace').splitlines():
        if not line.startswith('V75 '):
            continue
        try:
            r=json.loads(line[4:])
        except ValueError:
            continue
        d=r['data']
        if r['event']=='dispatch':
            a.record(f"Commande • {r['tick']} • {d['command']} à {d['frame']}")
        if r['event']!='fighter' or d.get('kind')!=PLANT:
            continue
        parts=[p[2] for p in d['parts'] or []]
        state=(r['generation'],d['serial'],d['status'],hex(d['motion']),d['air'],d['locked'],
               round(d['rate'],3),d['whole'],d['attacks'],parts)
        if last!=state:
            changes.append([r['tick'],d['frame'],d['frame'],*state])
        else:
            changes[-1][2]=d['frame']
        last=state
    a.record('Plante • passage, frames début et fin, projet, segment, statut, mouvement, air, verrou, vitesse, corps, zone, os')
    # Garder aussi la fin du coup témoin si la préparation a généré beaucoup de lignes.
    for item in (changes if len(changes)<=72 else changes[:12]+changes[-60:]):
        a.record(str(item))


class Return:
    stage='C6'
    title='C6 • La Plante'
    instructions=('Destination Finale, Plante J1, Mario CPU immobile à 0 %, premiers costumes. Reste sur le terrain, loin de Mario et attends le vert.')
    result='C6 • Atterrissage, KO et témoin après réapparition vérifiés'
    guide=staticmethod(guide)
    verify=staticmethod(verify)
    diagnose=staticmethod(diagnose)
    interrupted=staticmethod(lambda work: diagnose(None,work))

    def __init__(self,finish):
        check(re.fullmatch(r'[0-9a-f]{64}',finish),'Empreinte de C5 manquante')
        self.finish=finish

    def reference(self,c,info,remaining):
        refs=[f for f in a.STORE.glob('A75_C5_*/C5/pilot/finish.json') if c.digest(c.plain(f))==self.finish]
        stamps=[c.read(c.plain(f)) for f in a.STORE.glob('A75_C4_*/C4/conforme.json')]
        check(len(refs)==len(stamps)==1,'Archive C4 ou C5 différente ou ambiguë')
        work=refs[0].parent.parent
        run=c.load_plan(work/'pilot')['config']['run']
        c5.review_saved(c,work.parent.name,run,stamps[0]['run'],info)
        info['previous']=dict(run=run,finish=self.finish)
        info['launcher']=c.digest(Path(__file__))
        info['runs']=stamps[0]['info']['runs']+[stamps[0]['run'],run]
        check(len(info['runs'])==len(set(info['runs'])),'Identifiants de séances réutilisés')
        base,project=c2.plant_reference(c,info)
        empty=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
        a.record('C1 à C5 relus • aucun rejeu.')
        return scenario(base,empty),project


def main(finish):
    c1.main(Return(finish))


def reread(name,run,finish):
    """Relire les seules archives sans relancer le jeu ni écrire de verdict."""
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    c,_,_=a.load_code()
    return review_saved(c,name,run,finish)


def review_saved(c,name,run,finish,current=None):
    return review_archive(c,name,run,Return(finish),current)


def review_archive(c,name,run,case,current=None):
    stage=case.stage
    check(stage in ('C6','C7','C7P','C8'),'Lecteur de séance inconnu')
    check(re.fullmatch('A75_'+stage+r'_[0-9]{8}_[0-9]{6}_[0-9]{6}',name)
          and re.fullmatch(r'[0-9a-f]{32}',run),f'Séance {stage} invalide')
    work=c.plain(a.STORE/name/case.stage)
    out=c.plain(work/'pilot')
    plan=c.load_plan(out)
    check(plan['config']['run']==run and plan['config']['build']==a.REV,'Autre capture ou révision')
    a.record(stage+' • Archives en lecture seule • '+name)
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
              and current['build']==a.REV,'Copie ou Live différents de '+stage)
        info=deepcopy(current)
    spec,project=case.reference(c,info,remaining)
    if isinstance(project,dict):
        expected=project
        project=c.plain(work.parent/'modproject.json')
        check(c.read(project)==expected,'Projet de référence modifié')
    check(run not in info['runs'] and c.digest(c.plain(out/'modproject.json'))==c.digest(project),
          'Capture réutilisée ou projet différent')
    history=c.plain(work.parent/'suivi.txt').read_text('utf-8-sig')
    status=c5.session_exit(history,case.stage)
    try:
        reports=c1.review(c,work,info,spec,project,remaining,case)
    except ValueError as exc:
        a.record(stage+' • Non validé • '+str(exc))
        if c.read(c.plain(out/'finish.json')).get('diag')==c.digest(c.plain(out/'diag.txt')):
            case.diagnose(c,work)
        raise
    a.record(case.result+' • Restauration vérifiée.')
    a.record('Sortie BSD après capture '+status+(' • anormale' if status!='0x00000000' else ''))
    a.record('Empreinte de fin '+c.digest(out/'finish.json')+' • aucun fichier de séance modifié.')
    return reports
