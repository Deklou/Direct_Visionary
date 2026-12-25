"""C1 en entraînement sur la copie BSD. Un changement, une coupure, une reconnexion."""
from pathlib import Path
from datetime import datetime
import hashlib
import importlib.util
import math
import os
import queue
import re
import shutil
import socket
import sys
import threading
import time
import traceback


def check(ok, message):
    if not ok:
        raise ValueError(message)


def helper(name, expected):
    path = Path(__file__).with_name(name+'.py')
    check(path.is_file() and not path.is_symlink() and
          hashlib.sha256(path.read_bytes()).hexdigest()==expected, 'Lanceur différent • '+name)
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


a = helper('bsd','e214439c6018086ccb133eb96f45b55ea03ead17b84f74966c726950dd7aebe5')
b = helper('bsd_b','ff5e10690bf6c4b9a5602e8f170047d84969199f7d61ca3d2162bb968d378767')
a.REV = a.CANDIDATE
a.STAGE = 'B'  # Profil Live seul avec lecture du journal Skyline.
ACTION = 'Loin de Mario, fais un grand saut sur place puis une cape en montant (spécial côté). Relâche tout.'
WAIT = 'Relâche tout. Laisse le jeu tourner sans pause.'
GREEN = '#8bf5bb'


def scenario(rules, empty, gravity):
    # La seconde publication A2 contenait aussi des modifications du combat.
    # Garder uniquement les points de mouvement de la cape aérienne.
    hits = [r for r in rules[b.H] if r.get('category')==45 and r.get('fighter_kind')==18
            and r['motion']==a.CAPE and 0 in r['costume_slots']]
    check(hits and all(r['inject']['command'] in ('MOVEMENT_TRIAL_V3','MOVEMENT_TRIAL_V4',
           'MOVEMENT_TRIAL_V5','MOVEMENT_TRIAL_V6') for r in hits), 'Règle de cape A2 introuvable')
    timings = [[x['v'] for x in h['inject']['args'][4:7]] for h in hits]
    check([t for t in timings if t[:2]!=[0,0]]==[[5,14,50]], 'Fenêtre ou gravité A2 inattendue')
    check(gravity[1]<0 and math.isclose(gravity[1]*.5,gravity[2],rel_tol=1e-5) and gravity[2]==gravity[3], 'Référence de gravité absente')
    watch = dict(kind=18,motion=a.CAPE,bones=[])
    def step(remove=False):
        msg = dict(partial_attacks_v1=True, rules=empty if remove else dict(empty,hitbox_rules_scoped=hits),
                   measure_v1=dict(watch,after=dict(generation=1,frame=8) if remove else None))
        return dict(message=msg,expect='installed',hold=30)
    # La dernière cape sert de contrôle positif après reconnexion.
    frames = {str(f):dict(stall=gravity if 5<=f<=14 else None,air=True) for f in range(4,16)}
    return dict(filter=dict(watch,ticks=5400,stride=1), registered=[],
                checks=[dict(install=4,costume=0,control=[4,15],frames=frames)],
                script=dict(repeat=1,sessions=[[step(),step(True),step()],[step()]]))


def reference(c, info):
    for path in a.STORE.glob('A75_GroupeA_*/A2/pilot/plan.json'):
        out = c.plain(path).parent
        if c.read(path)['config']['run'] not in info['runs']:
            continue
        stamp=c.read(c.plain(out.parent/'conforme.json'))
        check(stamp['stage']=='A2' and stamp['checker']==b.A_CHECKER and stamp['build']==a.REV
              and stamp['candidate']==info['candidate'] and stamp['files']==a.proof_files(c,out.parent),
              'Référence A2 modifiée')
        plan,rows = c.verify(out,a.REV)
        check(plan['sd']==info['sd'] and plan['before'][c.LIVE.as_posix()]==info['candidate']
              and plan['config']['kind']==18 and plan['config']['motion']==a.CAPE,
              'Séance A2 étrangère')
        sample = a.verify_cape(rows,c.read(out/'client.json'))[1]
        empty = a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
        rules = plan['script']['sessions'][0][1]['message']['rules']
        return scenario(rules,empty,sample['gravity']),out/'modproject.json'
    raise ValueError('Séance A2 de référence absente')


def wait_stall(trace, client, generation, gravity):
    deadline = time.monotonic()+35
    reminder = time.monotonic()+11
    while time.monotonic()<deadline:
        check(trace.process.poll() is None and trace.logger.thread.is_alive(), 'Jeu ou Skyline interrompu')
        header,d = client.status(deadline)
        if header!='TrainingFrame' or d['generation']!=generation:
            continue
        check(d['kind']==18 and d['costume']==0,'Dr. Mario J1 premier costume requis')
        if d['motion']==a.CAPE and d['air'] and d['stall'] is not None:
            check(not d['contact'] and not d['stopped'] and d['stall']==gravity,
                  'Contact ou gravité différente de la cape témoin')
            check(generation!=3 or d['frame']<13, 'Signal de cape reçu trop tard pour la coupure')
            return {k:d[k] for k in ('client','generation','object','seq','motion','frame','stall')}
        if time.monotonic()>=reminder:
            a.show('Cape en l’air attendue',ACTION,GREEN)
            reminder = deadline
    raise TimeoutError('Cape non détectée')


def landed(trace, client, generation, restored=False):
    deadline = time.monotonic()+16
    seen = False
    while time.monotonic()<deadline:
        if client:
            try:
                head,d = client.status(min(deadline,time.monotonic()+.2))
            except TimeoutError:
                continue
            if head=='TrainingFrame' and d['generation']==generation and d['kind']==18 and not d['air']:
                if d['status']==0 and not d['stopped']:
                    return
        else:
            time.sleep(.08)
        for r in trace.poll():
            check(r['event']!='end','Capture terminée trop tôt')
            if r['event']=='restored':
                check(restored and not seen,'Coupure inattendue')
                seen=True
            if seen and r['event']=='fighter':
                d=r['data']
                if d['kind']==18 and not d['air'] and d['status']==0 and not d['stopped']:
                    return
    raise TimeoutError('Retour au repos ou restauration non observé')


def guide(c,p,out,trace,sd):
    log = dict(run=trace.config['run'],sent=[],complete=False)
    first,second = list(p.steps(trace.plan))
    gravity = trace.plan['checks'][0]['frames']['5']['stall']
    start = time.monotonic()

    def send(client,n,step):
        msg=step['message']
        now=time.monotonic()
        entry=dict(client=client.client,generation=n,message=p.fingerprint(msg),sent_ms=round((now-start)*1000,3))
        log['sent'].append(entry)
        client.send(generation=n,**msg)
        if n==2:
            a.show('1/3 • À toi', ACTION, GREEN)
        active=client.confirm(n,'installed',n-1)
        entry.update(ms=round(1000*(time.monotonic()-now),3),result='installed',active=active)

    def connect():
        return socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5)

    try:
        a.show('C1 • Préparation','Reste loin du CPU et attends le vert.')
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            send(client,1,first[0])
            trace.first_control(client,1)
            actors={(r['data']['kind'],r['data']['costume'],r['data']['object']) for r in trace.recent if r['event']=='fighter'}
            check(len(actors)==2 and {t[:2] for t in actors}=={(18,0),(0,0)}, 'Un seul CPU Mario, premiers costumes, est attendu')
            send(client,2,first[1])
            a.show('1/3 • Projet changé',WAIT)
            landed(trace,client,2)
            send(client,3,first[2])
            a.show('2/3 • À toi',ACTION,GREEN)
            log['cut']=wait_stall(trace,client,3,gravity)
        a.show('2/3 • Reconnexion automatique',WAIT)
        landed(trace,None,0,restored=True)
        with connect() as sock:
            client=p.Client(sock,[],False)
            client.confirm(0,'installed',0)
            check(client.client!=log['sent'][0]['client'],'Même identifiant après reconnexion')
            send(client,1,second[0])
            a.show('3/3 • À toi',ACTION,GREEN)
            log['control']=wait_stall(trace,client,1,gravity)
            a.show('Trois capes détectées',WAIT)
            landed(trace,client,1)
        log['complete']=True
    finally:
        c.write_new(out/'client.json',log)


class Trace(a.Trace):
    def __init__(self,*args):
        super().__init__(*args)
        self.recent=[]

    def poll(self):
        batch=super().poll()
        self.recent=(self.recent+batch)[-120:]
        return batch


def verify(rows,raw,log,gravity):
    def key(r):
        return r['client'],r['generation']
    one,two = log['sent'][0]['client'],log['sent'][-1]['client']
    updates=[r for r in rows if r['event'] in ('installed','refused','restored','superseded')]
    check(one!=two and [key(r) for r in updates]==[(one,1),(one,2),(one,3),(0,0),(two,1),(0,0)]
          and [r['event'] for r in updates]==['installed']*3+['restored','installed','restored'],
          'Transitions Live ou identités inattendues')
    check(raw.count('NRO2 Live restored base')==2,'Deux retours à la base requis')
    stalls=[]
    seq=0
    for line in raw.splitlines():
        if line.startswith('V75 '):
            seq+=1
        if line.startswith(('MOVEMENT_STALL phase=begin ', 'MOVEMENT_STALL phase=end ')):
            stalls.append((seq,dict(re.findall(r'(\w+)=([^ ]+)',line))))
    check([x['phase'] for _,x in stalls]==['begin','end']*3,
          'Trois suspensions complètes sont requises')
    doc=[r for r in rows if r['event']=='fighter' and r['data']['kind']==18]
    starts=[i for i,r in enumerate(doc) if r['data']['motion']==a.CAPE and r['data']['frame']==3]
    check(len(starts)==3,'Il faut trois capes aériennes complètes')
    check(len({b.actor(r['data']) for r in doc[starts[0]:starts[-1]+13]})==1,'Dr. Mario a changé')
    full=[]
    for j,pos in enumerate(starts):
        window=doc[pos:pos+13]
        before,after=updates[2*j:2*j+2]
        check(len(window)==13 and before['seq']<window[0]['seq'] and
              [r['tick']-window[0]['tick'] for r in window]==list(range(13)) and
              [r['data']['frame'] for r in window]==list(range(3,16)),
              'Trou ou interruption pendant la cape '+str(j+1))
        samples=[r['data'] for r in window]
        check(len({d['status'] for d in samples})==1 and all(d['costume']==0 and d['air']
              and d['motion']==a.CAPE and not any(d[k] for k in ('hit','shield','stopped','locked','damage'))
              for d in samples),'Contact, verrou ou interruption pendant la cape')
        context=[r['data'] for r in rows[window[0]['seq']-1:window[-1]['seq']]
                 if r['event']=='fighter' and r['data']['kind']!=18]
        check(len({b.actor(d) for d in context})==1 and all(d['kind']==0 and d['costume']==0
              and not d['damage'] and not d['attacks'] and d['stall'] is None for d in context),
              'CPU absent, actif ou touché')
        last=sum(r['seq']<after['seq'] for r in window)+3
        if j==0:
            check(last==8,'Changement de projet hors F8')
        elif j==1:
            check(5<=last<14,'Coupure hors suspension • dernière frame active F'+str(last))
        else:
            check(last==16,'Le contrôle après reconnexion est incomplet')
        stop=min(last,14)
        check(all(key(r)==(key(before) if r['seq']<after['seq'] else key(after)) for r in window),
              'Mélange de clients ou générations')
        for f,d in enumerate(samples,4):
            check(d['stall']==(gravity if 5<=f<=stop else None),
                  f'Cape {j+1} • suspension inattendue ou manquante à F{f}')
        if j:
            trigger=log['cut' if j==1 else 'control']
            check(key(trigger)==key(before) and trigger['stall']==gravity and trigger['motion']==a.CAPE and
                  trigger['object']==samples[0]['object'] and 4<=trigger['frame']<stop,
                  'Déclencheur TCP étranger à la cape mesurée')
        (lo,begin),(hi,end)=stalls[2*j:2*j+2]
        for x in (begin,end):
            check(int(x['kind'])==18 and int(x['boid'])==samples[0]['object'] and int(x['costume'])==0 and
                  int(x['motion'],0)==a.CAPE,'Journal de gravité d’un autre combattant')
        check(lo==window[1]['seq']-1 and hi==window[stop-3]['seq']-1 and
              float(begin['frame'])==4 and float(end['frame'])==stop and
              int(begin['percent'])==50 and math.isclose(float(end['original']),gravity[1],rel_tol=1e-5)
              and end['reason']==('range_end' if j==2 else 'rule_changed') and end['result']=='restored',
              f"Restauration physique non confirmée pour la cape {j+1} • "+str(end))
        full.append(dict(first=window[0]['seq'],last=window[-1]['seq'],last_half=stop,
                         restored_at=stop+1,reason=end['reason'],result=end['result']))
    check(all(r['data']['stall'] is None or any(w['first']<=r['seq']<=w['last'] for w in full)
              for r in rows if r['event']=='fighter'),'Suspension hors des trois fenêtres')
    return full


def review(c,work,info,spec,project,remaining):
    out=work/'pilot'
    plan,rows=c.verify(out,a.REV)
    a.check_recording(plan,rows)
    a.check_boot(c,work)
    raw=(out/'diag.txt').read_text('utf-8-sig')
    log=c.read(out/'client.json')
    restored=c.read(work/'restored.json')
    expected={**remaining,c.LIVE.as_posix():info['candidate']}
    check(plan['mode']=='live' and plan['sd']==info['sd'] and plan['registered']==[]
          and plan['config']['run'] not in info['runs'] and plan['before']==expected
          and plan['project']==c.digest(project) and c.digest(work/'live.nro')==info['candidate']
          and c.read(work/'scenario.json')==spec and plan['checks']==spec['checks'] and not plan['partial']
          and plan['script']==spec['script'] and all(plan['config'][k]==v for k,v in spec['filter'].items())
          and restored['before']==restored['after']==info['before']
          and restored['intent']==c.digest(work/'intent.json')
          and 'Visionary shared planner v2 + attack-phases-v1' in raw
          and raw.count('NRO2 Live without autonomous rules')==1 and 'NRO2 refused' not in raw
          and 'NRO2 restore failed' not in raw and 'NRO2 late package refused' not in raw,
          'Séance, installation ou restauration non conforme')
    return verify(rows,raw,log,spec['checks'][0]['frames']['5']['stall'])


def run(c,p,root):
    c.closed()
    first=c.plain(a.STORE/'A75_Premier')
    old=c.read(c.plain(first/'backup.json'))
    sd=c.plain(Path(old['sd']))
    before=old['before']
    source,base,copy=a.isolated(c,sd)
    check(old['build']==a.PREVIOUS and root.parent==a.STORE and not {copy,base}.intersection(root.parents)
          and c.PRIORITIES.as_posix() not in before,'Cible ou référence différente')
    previous=[c.plain(x.parent) for x in a.STORE.glob('A75_C1_*/C1/intent.json')
              if not c.plain(x.parent/'restored.json').exists()]
    if previous:
        check(len(previous)==1 and c.read(previous[0]/'installation.json')['mode']=='live',
              'Reprise C1 ambiguë')
        b.restore(a,c,previous[0],sd,before)
        check(c.inventory(source)==before,'Écart sur la source')
        a.show('Copie restaurée','Essai interrompu conservé. Envoie le bilan sans relancer.')
        return
    check(not any(not (f.parent/'restored.json').exists() for f in a.STORE.glob('A75_B_*/B*/intent.json')),
          'Une restauration B reste à vérifier')
    exe,remaining=a.check_pair(c,first,source,base,copy,sd,before)
    built=c.plain(a.REPO/'plugins/slight_replica/target/aarch64-skyline-switch/release'/c.LIVE.name)
    info=b.audit_a(a,c,before,sd,built)
    spec,project=reference(c,info)
    for f in a.STORE.glob('A75_C1_*/C1/conforme.json'):
        stamp=c.read(c.plain(f))
        if stamp['info']==info:
            reports=review(c,f.parent,info,spec,project,remaining)
            check(stamp['reports']==reports and stamp['finish']==c.digest(f.parent/'pilot/finish.json'),
                  'Ancien bilan C1 différent')
            a.show('C1 déjà vérifié','Aucun rejeu. Envoie le bilan de '+str(f.parent))
            return
    check(shutil.disk_usage(root).free>=512*2**20,'Espace libre insuffisant')
    work=c.plain(root/'C1')
    work.mkdir()
    c.write_new(work/'scenario.json',spec)
    diag=c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic mal sauvegardé')
    a.load_code()
    c.closed()
    a.show('C1 • Sauvegarde','La copie va démarrer. Laisse Visionary fermé.')
    try:
        inventory=b.install(a,c,work,sd,info,'live',remaining,None,built)
        plan=c.prepare(sd,work/'pilot',a.REV,'live',work/'scenario.json',project)
        check(plan['before']==inventory and plan['script']==spec['script'] and
              plan['project']==c.digest(project),'Projet ou installation modifiés')
        text=('Dr. Mario J1 et un seul Mario CPU immobile, premiers costumes, à 0 %. '
              'Terrain d’entraînement. Reste loin de Mario et attends le vert.')
        status=a.capture_live(c,p,work,sd,exe,plan,guide,text,reader=Trace)
    finally:
        if (work/'intent.json').exists():
            b.restore(a,c,work,sd,before)
        check(c.inventory(source)==c.inventory(sd)==before,'Inventaire final différent')
        a.record('Inventaire de la source inchangé. Copie vérifiée.')
    reports=review(c,work,info,spec,project,remaining)
    for name,r in zip(('Changement de projet','Déconnexion','Après reconnexion'),reports):
        a.record(f"{name} • gravité 50 % de F5 à F{r['last_half']} • retour vérifié à F{r['restored_at']}.")
    check(status & 0xFFFFFFFF in (0,0xC0000374),'Sortie BSD différente à examiner')
    c.write_new(work/'conforme.json',dict(info=info,run=plan['config']['run'],reports=reports,
                checker=c.digest(Path(__file__)),finish=c.digest(work/'pilot/finish.json'),exit_code=status))
    warning=' Sortie BSD anormale après capture.' if status else ''
    a.show('C1 • Trois retours vérifiés','Copie restaurée.'+warning+' Envoie le bilan.',
           '#ffc891' if status else GREEN)


def worker():
    try:
        import msvcrt
        c,_,p=a.load_code()
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/('A75_C1_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux '+str(root))
            a.show('C1 • Vérifications','Laisse Ryujinx et Visionary fermés. Je relis la référence de la cape.')
            run(c,p,root)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('C1 • Essai non validé',str(exc)+' • Envoie le bilan, sans relancer.','#ffb396')
    finally:
        a.messages.put(None)


def main():
    os.environ["GIT_OPTIONAL_LOCKS"]="0"
    import tkinter as tk
    from tkinter import ttk
    check(os.name=='nt' and sys.version_info>=(3,10),'Windows et Python 3.10+ requis')
    win=tk.Tk()
    win.title('Visionary 75   •   C1')
    win.geometry('540x216+20+44')
    win.minsize(310,164)
    win.attributes('-topmost',True)
    win.protocol('WM_DELETE_WINDOW',win.bell)
    bar=ttk.Frame(win)
    scroll=ttk.Scrollbar(win)
    area=tk.Text(win,wrap='word',font=('Segoe UI',12),bg='#211c30',fg='white',padx=14,pady=8,
                 state='disabled',width=1,height=1,yscrollcommand=scroll.set)
    area.tag_configure('title',font=('Segoe UI',15,'bold'),spacing3=5)
    scroll.configure(command=area.yview)
    scroll.pack(side='right',fill='y')
    area.pack(fill='both',expand=True)
    def render(title,detail,color):
        area.configure(state='normal')
        area.delete('1.0','end')
        area.tag_configure('title',foreground=color)
        area.insert('end',title+'\n','title')
        area.insert('end',detail)
        area.configure(state='disabled')
        area.yview_moveto(0)
    def copy():
        win.clipboard_clear()
        win.clipboard_append('\n'.join(a.history))
        button.configure(text='Bilan copié')
    button=ttk.Button(bar,text='Copier le bilan',command=copy)
    button.pack(side='left',padx=8,pady=6)
    ttk.Button(bar,text='Voir le bilan',command=lambda:render('C1','\n'.join(a.history),'#a6cbff')).pack(side='left')
    def refresh():
        try:
            while True:
                message=a.messages.get_nowait()
                if message is None:
                    bar.pack(side='bottom',fill='x',before=area)
                    win.protocol('WM_DELETE_WINDOW',win.destroy)
                    return
                render(*message)
        except queue.Empty:
            win.after(60,refresh)
    render('C1 • Dr. Mario','Vérification de la copie en cours.','#a6cbff')
    threading.Thread(target=worker,daemon=False).start()
    refresh()
    win.mainloop()


if __name__=='__main__':
    main()
