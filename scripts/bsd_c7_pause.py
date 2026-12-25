"""C7P. Relire les deux coups de C7, puis contrôler la pause seule, au repos."""
from copy import deepcopy
import hashlib
import importlib.util
import os
from pathlib import Path
import re
import socket
import time


def launcher():
    path=Path(__file__).with_name('bsd_c7.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!='2230973e97aec8210d413f69fcce28a504683008744aca0f34ae8ccd74a2eb90':
        raise ValueError('Lecteur C7 différent')
    spec=importlib.util.spec_from_file_location('bsd_c7',path)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


c7=launcher()
c6,c1,a,b,check=c7.c6,c7.c1,c7.a,c7.b,c7.check
RESUME=('Reprends à 1x','Remets Speed sur 1x, puis referme le menu avec +. Reste immobile.',c1.GREEN)


class Combat:
    """Lecture seule. Aucun verdict de pause ni écriture de conformité dans C7."""
    stage='C7'
    result='C7 • Impact et coup témoin vérifiés, pause non démontrée dans cette séance'
    diagnose=staticmethod(c7.diagnose)

    def __init__(self,prev,finish):
        self.original=c7.Impact(prev,finish)

    def reference(self,c,info,remaining):
        self.spec,self.project=self.original.reference(c,info,remaining)
        self.runs=list(info['runs'])
        return self.spec,self.project

    @staticmethod
    def verify(rows,raw,log,spec):
        actions,_,updates=c7.verify_actions(rows,raw,log,spec)
        note=log['pause']
        opening,entry=log['sent'][2:]
        check(note['reply'] is None and note['early'] is True
              and opening['sent_ms']<=note['prompt']<=note['last_frame']<=note['cut']<entry['sent_ms']
              and note['cut']-note['prompt']>=24999
              and entry['sent_ms']<=note['resume']<=note['query']<=note['status']
              and abs(note['status']-entry['sent_ms']-entry['ms'])<.01
              and (note['client'],note['generation'])==c7.key(entry)==c7.key(updates[5]),
              'Autre motif d’interruption de C7. Ne pas lancer le complément.')
        return actions


def scenario(original):
    # Reprendre à l’identique les deux publications de C7 qui encadrent la pause.
    sessions=deepcopy(original['script']['sessions'][1:])
    check([len(x) for x in sessions]==[1,1],'Projets de pause non identifiés')
    return dict(filter=dict(original['filter'],ticks=4200),registered=[],checks=[],
                script=dict(repeat=1,sessions=sessions))


def wait_pause(client,trace,stamp,note):
    c6.rest(client,1)
    a.show('Passe à 1 Frame','Ouvre le menu avec +. Mets Speed sur 1 Frame. Garde le menu ouvert, sans toucher à ZL.',c1.GREEN)
    note.update(prompt=stamp(),last_frame=None,reply=None)
    start=last_poll=last_sample=time.monotonic()
    hint=False
    while time.monotonic()-start<45:
        now=time.monotonic()
        if now-last_poll>=.2:
            last_poll=now
            batch=trace.poll()
            check(not any(r['event'] in ('restored','end') for r in batch),'Fin de séance avant la pause')
            if any(r['event']=='fighter' for r in batch):
                last_sample=now
        if not hint and now-start>18 and now-last_sample<1:
            a.show('Vérifie la vitesse','Si Speed est bien sur 1 Frame, referme le menu avec +. Ne touche pas à ZL.')
            hint=True
        try:
            head,d=client.status(now+.4)
        except TimeoutError:
            continue
        if head=='TrainingFrame':
            check((d['kind'],d['costume'],d['generation'])==(c7.PLANT,0,1),
                  'Autre combattant ou projet avant la coupure')
            note['last_frame']=stamp()
            continue
        check(d['state']['active']==d['state']['requested']==1 and not d['error']
              and not d['state']['rejection'] and not d['attack_conflicts'],'Statut Live différent avant la pause')
        at=stamp()
        if (d['generation']==0 and note['last_frame'] is not None
                and at-note['last_frame']>=1500 and time.monotonic()-last_sample>=1):
            note.update(reply=at,cut=stamp())
            return
    raise TimeoutError('Arrêt des combattants avec réponse du Live non détecté')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False,pause={})
    first,second=p.steps(trace.plan)
    note=log['pause']
    start=time.monotonic()
    def stamp():
        return round((time.monotonic()-start)*1000,3)
    def connect():
        return socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5)
    def send(client,session):
        msg=session[0]['message']
        item=dict(client=client.client,generation=1,message=p.fingerprint(msg),sent_ms=stamp())
        log['sent'].append(item)
        client.send(generation=1,**msg)
        return item
    try:
        a.show('C7 • Pause seule','Reste immobile à vitesse normale. Attends le signal vert avant d’ouvrir le menu.')
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            entry=send(client,first)
            client.confirm(1,'installed',0)
            entry.update(active=1,result='installed',ms=round(stamp()-entry['sent_ms'],3))
            trace.first_control(client,1)
            wait_pause(client,trace,stamp,note)
        a.show('Attends la reprise','Laisse la vitesse sur 1 Frame pendant la reconnexion. Ne touche à rien.')
        time.sleep(.65)
        with connect() as sock:
            client=p.Client(sock,[],False)
            c7.identify(client,log)
            entry=send(client,second)
            c7.resume(client,entry,stamp,note,RESUME)
            trace.restored()
            c6.rest(client,1)
        log['complete']=True
        a.show('Reprise détectée','Laisse tourner à 1x, menu fermé. Aucun coup à faire.')
    except Exception as exc:
        if 'prompt' in note and 'status' not in note:
            raise ValueError('Remets Speed à 1x avant de fermer la copie. '+str(exc)) from exc
        raise
    finally:
        c.write_new(out/'client.json',log)


def verify(rows,raw,log,spec):
    opening,entry=log['sent']
    updates=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    sequence=[c7.key(opening),(0,0),c7.key(entry),(0,0)]
    check(opening['client']!=entry['client'] and [c7.key(r) for r in updates]==sequence
          and all(r['event']==('installed' if r['client'] else 'restored') for r in updates)
          and raw.count('NRO2 Live restored base')==2 and not any(s in raw for s in
          ('HURT_RANGE failed','HURT_RANGE restore failed','NRO3 ignored frame','NRO2 Live timeout')),
          'Publications ou restaurations inattendues')
    visits=[r for r in rows[updates[0]['seq']:updates[-1]['seq']-1] if r['event']=='fighter']
    player=[r for r in visits if r['data']['kind']==c7.PLANT]
    cpu=[r for r in visits if r['data']['kind']==0]
    check(len(player)+len(cpu)==len(visits) and len({b.actor(r['data']) for r in player})==1
          and len({r['data']['object'] for r in cpu})==1 and player[0]['data']['object']!=cpu[0]['data']['object']
          and all(y['tick']==x['tick']+1 for x,y in zip(player,player[1:]))
          and not any(r['event']=='dispatch' for r in rows)
          and all(not any(r['data'][k] for k in ('costume','damage','attacks','hit','shield','air'))
                  and not c6.c5.active(r) for r in visits),
          'Combattants, continuité ou repos à vérifier')
    for item in (opening,entry):
        check(sum(c7.key(r)==c7.key(item) and r['data']['status']==0 for r in player)>=6
              and any(c7.key(r)==c7.key(item) for r in cpu),'Repos ou adversaire non observé sur les deux projets')
    seconds=c7.pause_evidence(player,rows,log['pause'],opening,entry,updates[:3])
    return dict(seconds=seconds,restored=updates[1]['tick'],installed=updates[2]['tick'],end=updates[3]['tick'])


class Pause:
    stage='C7P'
    title='C7 • Pause en entraînement'
    instructions=('Plante J1, Mario CPU immobile, premiers costumes, à 0 %. Terrain d’entraînement. '
                  'Commence à 1x, menu fermé. Aucun coup à faire.')
    result='C7 • Coups relus, pause et reprise vérifiées séparément'
    guide=staticmethod(guide)
    verify=staticmethod(verify)
    diagnose=staticmethod(c7.diagnose)

    @staticmethod
    def interrupted(work):
        if (work/'diag-interrompu.txt').is_file():
            c7.diagnose(None,work)

    def __init__(self,prev,finish,run):
        check(re.fullmatch(r'[0-9a-f]{32}',run),'Identifiant C7 invalide')
        self.prev,self.finish,self.run=prev,finish,run

    def reference(self,c,info,remaining):
        matches=[f.parent for f in a.STORE.glob('A75_C7_*/C7/pilot/plan.json')
                 if c.load_plan(c.plain(f.parent))['config']['run']==self.run]
        check(len(matches)==1,'Archive C7 absente ou ambiguë')
        out=matches[0]
        combat=Combat(self.prev,self.finish)
        actions=c6.review_archive(c,out.parent.parent.name,self.run,combat,info)
        info['runs']=combat.runs+[self.run]
        info['previous']=dict(run=self.run,finish=c.digest(out/'finish.json'),actions=actions)
        info['launcher']=c.digest(Path(__file__))
        return scenario(combat.spec),combat.project


def main(prev,finish,run):
    c1.main(Pause(prev,finish,run))


def reread(name,current,prev,finish,run):
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    a.logfile=None
    c,_,_=a.load_code()
    return c6.review_archive(c,name,current,Pause(prev,finish,run))
