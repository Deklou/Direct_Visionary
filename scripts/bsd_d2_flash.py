"""D2. Un seul tir pour vérifier le script hybride sans arrêt immédiat du flash."""
from datetime import datetime
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import queue
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import traceback
import zipfile


def checked(name,sha):
    path=Path(__file__).with_name(name)
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest()!=sha:
        raise ValueError('Module différent • '+name)
    return path


def previous():
    path=checked('bsd_d2.py','11559562c2ec9663d1f3fe1d6dae42f5863c324f8ad4af459ffc17bc43e89e6b')
    spec=importlib.util.spec_from_file_location('bsd_d2',path)
    mod=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


d2=previous()
a,d1,check=d2.a,d2.d1,d2.check
CAMERA='8dec43fcd9d61a1ac8835caf568c085cb0b6efd306669fe77c068984b71f90a1'
INSTRUCTIONS=('Mario J1, 2e costume. Mario CPU immobile, 1er costume. Terrain d’entraînement à 1x. '
              'Reste sur place. Garde le jeu en fenêtre, sans le redimensionner. Attends le vert.')


def reference(c,digest):
    check(re.fullmatch('[a-f0-9]{64}',digest),'Empreinte D2 invalide')
    found=[f for f in a.STORE.glob('A75_D2_*/comparaison.json') if c.digest(c.plain(f))==digest]
    check(len(found)==1,'Bilan D2 absent ou ambigu')
    result=c.read(found[0])
    info=d2.inputs(c,result['d1'])
    replay=d2.pair(c,found[0].parent,info)
    check(result==json.loads(json.dumps(replay)) and result['remaining']==['flash au-dessus de Mario']
          and all(r['answer']['flash'] is False for r in result['reports']),
          'Comparaison ou réponses D2 différentes')
    a.record('D2 • Deux séances relues. Les deux réponses négatives sont conservées.')
    return info,result


def flash(model,end):
    bank,=model['fighters']['mario']['scoped_acmd']
    effect,=bank['edits']['effect_calls_full']['special_n']
    check(effect['spawn_func']=='EFFECT_FOLLOW' and effect['effect_name']=='sys_smash_flash'
          and effect['follows_bone'] and not effect['disabled'] and effect['bone_name']=='top'
          and (effect['active_start'],effect['active_end'])==(8,end),
          'Type, os ou durée du repère à vérifier')
    return effect


def original(c,folder):
    model=c.read(c.plain(folder/'project/modproject.json'))
    event=flash(model,8)
    source=c.plain(folder/'effect.rs').read_text('utf-8')
    lines=source.splitlines(keepends=True)
    spawns=[i for i,l in enumerate(lines) if 'macros::EFFECT_FOLLOW(' in l]
    stops=[i for i,l in enumerate(lines) if 'macros::EFFECT_OFF_KIND(' in l]
    frames=[i for i,l in enumerate(lines) if 'frame(agent.lua_state_agent,' in l]
    check(len(spawns)==len(stops)==len(frames)==1 and frames[0]<spawns[0]<stops[0]
          and re.search(r',\s*8\.0\);',lines[frames[0]]) and
          all('sys_smash_flash' in lines[i] for i in [*spawns,*stops]),
          'Création et arrêt à F8 non retrouvés dans le script D1. Aucun lancement.')
    a.record('D1 • Script relu. Création et arrêt du flash dans le même bloc à F8.')
    # Prévision indépendante du prochain export. Ne jamais modifier les fichiers de D1.
    event['active_end']=9999
    del lines[stops[0]]
    return model,''.join(lines)


def verify_delta(c,old,new,expected):
    model,source=expected
    saved=c.read(c.plain(new/'project/modproject.json'))
    flash(saved,9999)
    check(saved==model and c.plain(new/'effect.rs').read_text('utf-8')==source
          and 'EFFECT_OFF_KIND(' not in source,'Une modification autre que l’arrêt du flash a été détectée')
    base=c.read(old/'package/runtime_rules.json')
    doc=c.read(new/'package/runtime_rules.json')
    for key in ('scripts','revision'):
        check(base.pop(key)!=doc.pop(key),'Ancien contenu encore présent • '+key)
    check(base==doc and c.read(new/'resource.json')==c.read(old/'resource.json')
          and c.digest(new/'package/info.toml')==c.digest(old/'package/info.toml'),
          'Identité, règles, ressources ou métadonnées différentes')


def build(c,root,info):
    old=info['work']
    expected=original(c,old)
    work=c.plain(root/'export')
    work.mkdir()
    for folder in ('package','project'):
        (work/folder).mkdir()
    for name in ('base.json','live.nro','package/info.toml','project/modproject.visionary-id'):
        shutil.copyfile(old/name,work/name)
    shutil.copytree(old/'reference',work/'reference')
    # Utiliser le réglage de l'éditeur qui laisse l'effet aller à son terme.
    marker='calls[0].active_end=8;'
    check(d1.RUST.count(marker)==1,'Scénario D1 différent')
    test=d1.RUST.replace(marker,'calls[0].set_ends_early(false);')
    temp=c.plain(Path(tempfile.gettempdir()))
    check(not {info['copy'],info['base'],a.REPO}.intersection([temp,*temp.parents]),
          'Dossier temporaire dans une installation')
    with tempfile.TemporaryDirectory(prefix='v75flash_',dir=temp) as td:
        tmp=c.plain(Path(td))
        src=tmp/'src'
        d1.execute(['git','archive','--format=zip','-o',str(tmp/'src.zip'),a.REV],a.REPO,work/'archive.log')
        with zipfile.ZipFile(tmp/'src.zip') as archive:
            archive.extractall(src)
        with (src/'src/app/standalone_runtime/installation.rs').open('a',encoding='utf-8',newline='\n') as f:
            f.write(test)
        d1.editor(c,src,work,'prepare')
        d1.staged(c,work,info,False)
        verify_delta(c,old,work,expected)
        a.record('Export vérifié • Seul l’arrêt du flash est retiré. Même projet, même fichier PRC et mêmes règles.')
        a.show('Compilation du paquet','Laisse les applications fermées. Le Live est conservé.')
        d1.compile_hybrid(c,work)
        d1.editor(c,src,work,'compiled')
    d1.staged(c,work,info,True)
    verify_delta(c,old,work,expected)
    files=a.contents(c,work/'package')
    check(set(files)==d2.FILES and files['plugin.nro']!=info['package']['plugin.nro'],'Paquet de contrôle différent ou ancien')
    c.write_new(work/'dossier.json',d1.seal(c,work,info))
    a.record('Paquet corrigé • '+files['plugin.nro']+' • Live '+info['candidate'])
    return dict(info,work=work,package=files,dossier=c.digest(work/'dossier.json'))


def camera():
    return [sys.executable,'-I','-B','-X','utf8',str(checked('bsd_image.py',CAMERA))]


def preflight():
    proc=subprocess.run([*camera(),'check'],timeout=20,capture_output=True)
    check(proc.returncode==0,'Capture de fenêtre indisponible • '+proc.stderr.decode('utf-8','replace')[-250:])


def frames(c,folder):
    entries=c.read(c.plain(folder/'images.json'))
    check(12<=len(entries)<=120 and all(row['image']==f'{i:03}.png' and
          c.digest(c.plain(folder/row['image']))==row['sha256'] for i,row in enumerate(entries)) and
          all(left['pts']<right['pts'] for left,right in zip(entries,entries[1:])),
          'Images absentes, modifiées ou désordonnées')
    return entries


def observe(client,trace,folder,rec,log):
    ready=None
    player=None
    idle=0
    cue=shot=None
    until=time.monotonic()+65
    while time.monotonic()<until:
        deadline=time.monotonic()+.06
        while time.monotonic()<deadline:
            try:
                head,d=client.status(deadline)
            except TimeoutError:
                break
            if head=='Nro2Live':
                check(d['state']['active']==d['state']['requested']==1 and not d['error']
                      and not d['state']['rejection'] and not d['attack_conflicts'],'Statut Live différent')
            elif d['generation']==1:
                check((d['kind'],d['costume'])==(0,1),'Mario J1 en deuxième costume requis')
                if player is None:
                    player=log['player']={k:d[k] for k in ('client','generation','object','kind','costume','incarnation')}
                check(all(player[k]==d[k] for k in player),'Identité de J1 différente')
        if ready is None and (folder/'pret').is_file():
            ready=time.monotonic()
        if 'mark' not in log:
            check(rec.poll() is None,'La fenêtre du jeu n’est plus disponible')
        for r in trace.poll():
            check(r['event'] not in ('end','restored','refused','superseded'),'Arrêt du Live avant la fin du geste')
            if r['event']!='fighter' or d2.key(r)!=(client.client,1) or player is None:
                continue
            d=r['data']
            if d['object']!=player['object']:
                check((d['kind'],d['costume'])==(0,0),'Mario CPU en premier costume requis')
                log['cpu']=d['object']
                continue
            if d['motion']==d2.FIRE and not d['air']:
                check(cue is not None,'Tir avant la préparation des images. Ne recommence pas.')
                if shot is None:
                    shot=r['tick']
                    log['shot']=r['seq']
                    a.show('Tir détecté','Relâche tout. Laisse Mario finir son geste. Aucun autre tir.')
                if d['frame']>=16 and 'mark' not in log:
                    (folder/'impact').touch(exist_ok=False)
                    log['mark']=r['seq']
            if shot is not None:
                if 'mark' in log and r['tick']>=shot+95:
                    log['after']=r['seq']
                    return
            elif cue is None:
                idle=idle+1 if d['status']==0 and not d['air'] else 0
                if ready is not None and time.monotonic()-ready>.8 and idle>=15 and 'cpu' in log:
                    cue=log['cue']=r['seq']
                    a.show('À toi • B une fois','Au sol, sans direction, appuie une fois sur B. Les images sont automatiques.',d2.GREEN)
    raise TimeoutError('Le tir n’a pas pu être suivi')


def guide(c,p,out,trace,sd):
    log=dict(run=trace.config['run'],sent=[],complete=False)
    (step,),=p.steps(trace.plan)
    folder=c.plain(out.parent/'images')
    folder.mkdir()
    rec=None
    a.show('Préparation','Reste immobile en entraînement, jeu en fenêtre. Attends le vert.')
    try:
        with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as sock:
            client=p.Client(sock,[],True)
            client.confirm(0,'installed',0)
            msg=step['message']
            entry=dict(client=client.client,generation=1,message=p.fingerprint(msg),sent_ms=0)
            log['sent'].append(entry)
            start=time.monotonic()
            client.send(generation=1,**msg)
            client.confirm(1,'installed',0)
            entry.update(active=1,result='installed',ms=round(1000*(time.monotonic()-start),3))
            trace.first_control(client,1)
            a.show('Vérification de l’image','Ne redimensionne plus le jeu. Attends le vert.')
            check(trace.process.poll() is None,'Copie déjà fermée')
            with (folder/'capture.log').open('xb') as diag:
                rec=subprocess.Popen([*camera(),str(trace.process.pid),str(folder)],
                      stdout=diag,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL)
                observe(client,trace,folder,rec,log)
        a.show('Tir enregistré','Laisse tourner sans faire pause. Attends la fin de la capture.')
        check(rec.wait(timeout=45)==0,'Lecture de la fenêtre interrompue')
        entries=frames(c,folder)
        log.update(complete=True,images=c.digest(folder/'images.json'),count=len(entries))
    finally:
        if rec is not None and rec.poll() is None:
            (folder/'annuler').touch()
            try:
                rec.wait(timeout=6)
            except subprocess.TimeoutExpired:
                rec.terminate()
                rec.wait()
        c.write_new(out/'client.json',log)


def film(c,folder,entries):
    """Le fil de l'interface montre le ralenti local après restauration."""
    reply=queue.Queue()
    def display(win):
        import tkinter as tk
        from tkinter import ttk
        box=None
        def close(value):
            if box is not None:
                box.destroy()
            reply.put(value)
        try:
            box=tk.Toplevel(win)
            box.title('D2 • Ralenti du tir de Mario')
            box.attributes('-topmost',True)
            box.protocol('WM_DELETE_WINDOW',lambda:close(None))
            ttk.Label(box,text='Vois-tu un éclat au-dessus de la tête de J1, distinct de la boule de feu ?',
                      wraplength=560,padding=10).pack()
            view=tk.Label(box,bg='#211c30')
            view.pack()
            controls=ttk.Frame(box)
            controls.pack(pady=5)
            answers=ttk.Frame(box)
            answers.pack(pady=8)
            index=0
            playing=True
            def toggle():
                nonlocal playing
                playing=not playing
                toggle_button.configure(text='Pause' if playing else 'Lecture')
            def render(i):
                nonlocal index
                index=i%len(entries)
                entry=entries[index]
                path=c.plain(folder/entry['image'])
                check(c.digest(path)==entry['sha256'],'Image modifiée')
                photo=tk.PhotoImage(master=box,file=str(path))
                if photo.width()>win.winfo_screenwidth()-60 or photo.height()>win.winfo_screenheight()-240:
                    photo=photo.subsample(2)
                view.configure(image=photo)
                view.image=photo
                counter.configure(text=f'{index+1} / {len(entries)}')
            def step(n):
                if playing:
                    toggle()
                render(index+n)
            def auto():
                if not box.winfo_exists():
                    return
                try:
                    if playing:
                        render(index+1)
                    box.after(80,auto)
                except Exception as exc:
                    close(exc)
            toggle_button=ttk.Button(controls,text='Pause',command=toggle)
            toggle_button.pack(side='left')
            for n,title in ((-1,'Précédente'),(1,'Suivante')):
                ttk.Button(controls,text=title,command=lambda dx=n:step(dx)).pack(side='left',padx=4)
            counter=ttk.Label(controls)
            counter.pack(side='left')
            for value,label in [(True,'Flash visible'),(False,'Aucun flash'),(None,'Incertain')]:
                ttk.Button(answers,text=label,command=lambda x=value:close(x)).pack(side='left',padx=6)
            render(0)
            box.after(80,auto)
            box.lift()
        except Exception as exc:
            close(exc)
    a.messages.put(display)
    result=reply.get()
    if isinstance(result,Exception):
        raise result
    return result


def verify(c,work,info,spec):
    out=work/'pilot'
    plan,rows=c.verify(out,a.REV)
    raw=c.plain(out/'diag.txt').read_text('utf-8-sig')
    d2.boot(raw,[info['identity']])
    a.check_boot(c,work)
    setup=c.read(work/'installation.json')
    journal=c.read(work/'intent.json')
    before=info['before']
    check(c.read(work/'scenario.json')==spec and plan['before']==setup['inventory']==d2.expected(c,info,True)
          and plan['script']==spec['script'] and plan['registered']==spec['registered']
          and all(plan['config'][k]==v for k,v in spec['filter'].items())
          and plan['sd']==str(info['sd']) and plan['mode']=='live' and setup['d1']==info['dossier']
          and c.digest(work/'live.nro')==info['candidate'] and a.contents(c,work/'package')==info['package']
          and plan['project']==c.digest(info['work']/'project/modproject.json')
          and c.digest(work/'diag-precedent.txt')==plan['previous'],'Projet ou mesures différents')
    check(c.read(work/'restored.json')==dict(before=before,after=before,intent=c.digest(work/'intent.json'))
          and journal['expected']==c.digest(work/'installation.json') and journal['before']==before
          and all(a.contents(c,work/'sauvegarde'/rel.name)==journal['files'][rel.name] for rel in a.targets(c)),
          'Restauration à vérifier')
    log=c.read(out/'client.json')
    entries=frames(c,work/'images')
    check(log['count']==len(entries) and log['images']==c.digest(work/'images/images.json'),
          'Images d’une autre séance')
    player=log['player']
    entry,=log['sent']
    events=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    check([r['event'] for r in events]==['installed','restored'] and d2.key(events[0])==d2.key(entry)==d2.key(player)
          and events[0]['seq']<log['cue']<log['shot']<log['mark']<log['after']<events[1]['seq']
          and raw.count('NRO2 Live restored base')==1 and player['kind']==0 and player['costume']==1
          and log['cpu']!=player['object'],'Chronologie ou identité de J1 différente')
    actors=[r for r in rows if r['event']=='fighter' and d2.key(r)==d2.key(entry)]
    check({(r['data']['object'],r['data']['kind'],r['data']['costume']) for r in actors}==
          {(player['object'],0,1),(log['cpu'],0,0)},'Combattants différents')
    j1=[r for r in actors if r['data']['object']==player['object']]
    shots=[r for r in j1 if r['data']['motion']==d2.FIRE]
    check(shots and shots[0]['seq']==log['shot'] and 0<=shots[0]['data']['frame']<=1
          and len({r['data']['serial'] for r in shots})==1 and not any(r['data']['air'] for r in shots)
          and all(y['tick']-x['tick'] in (0,1) and y['data']['frame']>=x['data']['frame']
                  for x,y in zip(shots,shots[1:]))
          and any(r['seq']==log['mark'] and r['data']['frame']>=16 for r in shots)
          and any(r['seq']==log['after'] and r['tick']>=shots[0]['tick']+95 for r in j1),
          'Tir unique au sol non démontré')
    a.record(f"Flash • séance {log['run']} • {rows[-1]['data']['samples']} observations, zéro perte • {len(entries)} images.")
    return log,entries


def run(c,p,root,digest):
    c.closed()
    check(not any(a.STORE.glob('A75_D2F_*/tir/intent.json')),'Un essai est déjà engagé. Aucun nouveau lancement.')
    info,previous=reference(c,digest)
    sd=info['sd']
    check(root.parent==a.STORE and not {info['copy'],info['base'],a.REPO}.intersection([root,*root.parents])
          and root.stat().st_dev==sd.stat().st_dev and shutil.disk_usage(root).free>=4*2**30,
          'Emplacement des sauvegardes ou espace libre à vérifier')
    preflight()
    a.show('Export du flash','Laisse les applications fermées. Je contrôle le script et les fichiers avant le démarrage.')
    candidate=build(c,root,info)
    a.load_code()
    c.closed()
    check(a.isolated(c,sd)==(info['source'],info['base'],info['copy'])
          and d1.seal(c,info['work'],info)==c.read(info['work']/'dossier.json')
          and c.digest(info['work']/'dossier.json')==info['dossier'],'Référence D1 ou copie modifiée')
    exe,_=a.check_pair(c,a.STORE/'A75_Premier',info['source'],info['base'],info['copy'],sd,info['before'])
    check(shutil.disk_usage(root).free>=768*2**20,'Espace insuffisant pour les images')
    work=c.plain(root/'tir')
    work.mkdir()
    spec=d2.scenario(c,candidate,True)
    spec['filter']['ticks']=3600
    spec['script']['sessions'][0][0]['hold']=45
    c.write_new(work/'scenario.json',spec)
    diag=c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic mal sauvegardé')
    a.show('D2 • Flash seul','La copie va démarrer. Laisse Visionary fermé.')
    try:
        wanted=d2.install(c,work,candidate,True)
        project=candidate['work']/'project/modproject.json'
        plan=c.prepare(sd,work/'pilot',a.REV,'live',work/'scenario.json',project)
        check(plan['before']==wanted and plan['registered']==spec['registered'] and
              plan['script']==spec['script'] and plan['previous']==c.digest(work/'diag-precedent.txt'),
              'Installation ou publication différente')
        list(p.steps(plan))
        status=a.capture_live(c,p,work,sd,exe,plan,guide,INSTRUCTIONS,reader=d2.Trace)
    finally:
        if (work/'intent.json').exists():
            d2.restore(c,work,candidate,True)
        check(c.inventory(info['source'])==c.inventory(sd)==info['before'],'Inventaire final différent')
        a.record('Inventaire de la source inchangé. Copie restaurée et vérifiée.')
    check(status&0xffffffff in (0,0xc0000374),'Arrêt BSD inattendu après capture')
    warning=' Sortie BSD anormale après capture.' if status else ''
    log,entries=verify(c,work,candidate,spec)
    check(log['run'] not in {r['run'] for r in previous['reports']}
          and d1.seal(c,candidate['work'],info)==c.read(candidate['work']/'dossier.json')
          and candidate['dossier']==c.digest(candidate['work']/'dossier.json'),'Export modifié ou ancienne capture')
    verify_delta(c,info['work'],candidate['work'],original(c,info['work']))
    a.show('Copie restaurée','Regarde le ralenti dans la fenêtre qui s’ouvre. Choisis Incertain en cas de doute.')
    observed=film(c,work/'images',entries)
    check(entries==frames(c,work/'images'),'Images différentes après lecture')
    c.write_new(work/'observation.json',dict(run=log['run'],visible=observed,images=log['images']))
    report=dict(build=a.REV,reader=c.digest(Path(__file__)),camera=CAMERA,run=log['run'],d2=digest,
                original=info['dossier'],corrected=candidate['dossier'],live=info['candidate'],
                plugin=candidate['package']['plugin.nro'],files=d2.seal(c,work),images=log['images'],
                count=len(entries),flash=observed,exit=status&0xffffffff)
    c.write_new(root/'bilan.json',report)
    label={True:'visible',False:'non observé',None:'incertain'}[observed]
    a.record('Flash au ralenti • '+label+' • bilan '+c.digest(root/'bilan.json'))
    a.show('D2 • Flash '+label,'Copie restaurée.'+warning+' Envoie le bilan sans relancer. Les images restent sur ton PC.')


def worker(digest):
    try:
        import msvcrt
        c,_,p=a.load_code()
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/('A75_D2F_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux • '+str(root))
            a.show('D2 • Relecture','Garde Visionary et Ryujinx fermés. Aucun saut à refaire.')
            run(c,p,root,digest)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('D2 • Flash à vérifier',str(exc)+' • Envoie le bilan sans relancer.','#ffb396')
    finally:
        a.messages.put(None)


def main(digest):
    # Conserver le panneau redimensionnable et le bouton de copie de D2.
    d2.worker=worker
    d2.main(digest)

