"""Un entraînement, un projet temporaire, une édition Live et son annulation."""
from datetime import datetime
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from types import ModuleType, SimpleNamespace
from urllib.request import urlopen
import json
import os
import queue
import re
import shlex
import shutil
import subprocess
import sys
import threading
import time
import traceback

BUILD = '52c9c4b6d630945d93a45329b250de90f6f02723'
TREE = '773bd0194906ac492d1f0d961fc2fb1845c2be59'
BEFORE = '1be485b00715c32311f30b1e097ef46f2245eb1d'
REPO = 'https://github.com/Deklou/Direct_Visionary.git'
MOVE = 59565922613
PREFIX = 'A76_Edition_'
RESUME = 'project_resume_targets.json'
GREEN = '#8bf5bb'
SETUP = ('Plante Piranha J1, Mario CPU immobile, costumes 1. Terrain d’entraînement à 1x, '
         'usure désactivée, 0 %. Menu fermé. Attends que Visionary s’ouvre.')
EXPECTED = (10, 5, 10)
DELTAS = (12., 6., 12.)


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def get(commit, path, digest):
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{commit}/{path}'
    with urlopen(url, timeout=35) as res:
        data = res.read()
    check(sha256(data).hexdigest() == digest, 'Lecteur différent • '+path)
    return data


def module(commit, file, digest):
    data = get(commit, 'scripts/'+file, digest)
    m = ModuleType(file[:-3])
    exec(compile(data, file, 'exec'), vars(m))
    return m


def readers(temp):
    b = module('a0c970a80b1003c9470c6b5b96c9543a9c5df96b', 'bsd_bilan.py',
               '1be34dab695f1a1832c4a3308c9a3393cc037dcd919c30efd4288a169754a897')
    t = module('8580990c18da51e4b717b3425035cb8b1d53a46f', 'bsd_c22.py',
               '5a622133ff794992a2bd3ecef2de903bae1d56e270ec709940de042fd5a40b0a')
    u = module('69c1c40608a05a0cb5356b87c106b41e52460246', 'bsd_c21_lecture.py',
               '38911c28ee01782b0dbf948c563b82c33312293cdb7ff7a9907e5ad02a880ad5')
    j = u.reader()
    s = j.reader()
    h, d = b.readers(temp)
    for name, digest in [('capture','290994a13c77db8260bb8498938d8f0260652ef31317f6133db8fe3e9022ef65'),
                         ('campaign','71b1eb1b1e76fd1ad9bbac38fac744086ead505e6575d2243025834c69a7b15f')]:
        (temp/(name+'.py')).write_bytes(get(BUILD, 'tests/nro3/validation/'+name+'.py', digest))
    sys.path.insert(0,str(temp))
    import campaign as c, capture
    check(Path(c.__file__).parent==Path(capture.__file__).parent==temp and
          t.BUILD==BEFORE and h.net.a is h.net.d2.a and d.a.STORE==h.net.a.STORE,
          'Lecteurs incompatibles')
    c.ROOT = d.a.REPO  # Uniquement pour lire le chemin du portable dans dev.ps1.
    for a in (d.a,h.net.a):
        a.REV,a.STAGE = BUILD,'Edition'
    h.net.a.record = lambda line: d.a.record(line.replace('1/2 • ',''))
    h.net.a.show = lambda title,*args: d.a.show(title.removeprefix('1/2 • '),*args)
    return SimpleNamespace(b=b,t=t,u=u,j=j,s=s,h=h,d=d,c=c,ui=queue.SimpleQueue())


def archive(ctx,root):
    a,b,c,j = ctx.d.a,ctx.b,ctx.c,ctx.j
    info = ctx.s.location(a,c,root)
    path = b.sealed(c,a.STORE,'A75_C08C21_*/session/bilan.json',ctx.seal)
    work,old = path.parent,path.parent.parent
    doc = c.read(path)
    out = work/'pilot'
    check(doc['build']==BEFORE and doc['items']['C08']['status']=='verified'
          and c.digest(c.plain(work/'restored.json'))==doc['restoration']
          and c.digest(c.plain(old/'preparation.json'))==doc['dossier']
          and c.digest(c.plain(out/'finish.json'))==doc['finish'],'Archive de la Plante différente')
    b.original_files(a,c,info,work)
    ctx.u.check_hub(j,c,old,doc['hub'])
    plan,rows = c.verify(out,BEFORE)
    proof = c.read(old/'preparation.json')
    j.check_files(c,old,proof)
    check(doc['run']==plan['config']['run'] and plan['project']==proof['project']
          and plan['registered']==[proof['id']] and plan['sd']==str(info['sd'])
          and proof['ref']==c.digest(c.plain(old/'reference.json')),'Référence du projet différente')
    log = c.read(c.plain(out/'client.json'))
    check(len(log['opens'])==len(log['comparison'])==2, 'Deux témoins attendus')
    for op,trial in zip(log['opens'],log['comparison']):
        result = j.strike(ctx,rows,op,trial,proof)
        check(result['deltas']==[12.], 'Référence de dégâts différente')
    ref=c.read(old/'reference.json')['injections']
    proof['sites']=signatures(proof['commands'],ref)
    c.write_new(root/'injections.json',ref)
    project = j.project_at(root)
    c.plain(project.parent).mkdir()
    for src,dst in [(out/'modproject.json',project),
                    (j.project_at(old).with_suffix('.visionary-id'),project.with_suffix('.visionary-id'))]:
        shutil.copyfile(c.plain(src),c.plain(dst))
    j.check_files(c,root,proof)
    baseline = hit(c.read(project))
    check(baseline['damage']==10 and baseline['size']==35 and baseline['id']==0
          and (baseline['active_start'],baseline['active_end'])==(4,11),'Zone de référence différente')
    a.record('Projet de la Plante copié. Deux coups à 12 % relus, restaurations vérifiées.')
    return info, {k:proof[k] for k in ('commands','project','sidecar','id','sites')}


def hit(doc):
    who = doc['fighters']['packun']
    matches = [b['edits']['acmd']['attack_air_hi'] for b in who['scoped_acmd']
               if 'attack_air_hi' in b['edits'].get('acmd',{}) and 0 in b['binding']['scope']['slots']]
    check(len(matches)==1 and len(matches[0]['hitboxes'])==1,'Zone de la Plante absente ou ambiguë')
    return matches[0]['hitboxes'][0]


def build(ctx,root,temp,proof):
    c,a = ctx.c,ctx.d.a
    check(shutil.disk_usage(temp).free>=8*2**30 and not os.getenv('CARGO_BUILD_TARGET'),
          '8 Gio libres nécessaires, sans cible Cargo personnalisée')
    repo = c.plain(temp/'s')
    repo.mkdir()
    def git(*args):
        return subprocess.check_output(['git',*args],cwd=repo,text=True,timeout=300,
            env=dict(os.environ,GIT_TERMINAL_PROMPT='0'),stdin=subprocess.DEVNULL).strip()
    def clean():
        check(git('rev-parse','HEAD')==BUILD and git('rev-parse','HEAD^{tree}')==TREE
              and not git('diff','--name-only','HEAD'),'Sources temporaires différentes de la PR 76')
    a.show('Sources de la PR 76','Préparation dans un dossier temporaire. Garde les applications fermées.')
    git('init','--quiet')
    git('config','--local','core.longpaths','true')
    git('fetch','--quiet','--no-tags','--depth=1',REPO,'refs/pull/76/head')
    check(git('rev-parse','FETCH_HEAD')==BUILD and git('rev-parse','FETCH_HEAD^{tree}')==TREE,
          'La tête de la PR 76 a changé. Aucun lancement.')
    git('checkout','--detach','--quiet',BUILD)
    clean()
    env={k:v for k,v in os.environ.items() if not k.upper().startswith('VISIONARY_')}
    env.update(CARGO_TERM_COLOR='never',TEMP=str(temp),TMP=str(temp))
    do = ctx.h.net.d1.execute
    a.show('Éditeur • Compilation Windows','Plusieurs minutes possibles. Le lancement sera automatique.')
    do(['cargo','+stable','build','--locked','--release','--bin','visionary','--target-dir',str(temp/'win')],
       repo,root/'compilation-editeur.log',env)
    clean()
    image = c.plain(root/'editeur/visionary.exe')
    image.parent.mkdir()
    src = c.plain(temp/'win/release/visionary.exe')
    shutil.copyfile(src,image)
    proof['sha'] = c.digest(image)
    with image.open('rb') as exe:
        check(exe.read(2)==b'MZ' and proof['sha']==c.digest(src),'Éditeur compilé différent')
    a.record('Éditeur • '+proof['sha'])
    a.show('Live • Compilation WSL','Profil acmd. Aucune installation sur le portable habituel.')
    off=temp/'off.txt'
    off.write_bytes(b'acmd\n')
    def wsl(path):
        value=c.plain(path).as_posix()
        check(re.fullmatch('[A-Za-z]:/[^\r\n]+',value),'Chemin WSL à vérifier')
        return shlex.quote('/mnt/'+value[0].lower()+value[2:])
    mod=repo/'plugins/slight_replica'
    targets=[mod/'target',repo/'target']
    check(all(not os.path.lexists(t) for t in targets),'Sortie de compilation préexistante')
    cmd=(f'cd {wsl(mod)} && git rev-parse HEAD | grep -Fxq {BUILD} && '
         'unset VISIONARY_RUNTIME_RULES VISIONARY_STANDALONE_SOURCE && '
         'CARGO_TERM_COLOR=never CARGO_TARGET_DIR=target '
         f'python3 tools/build_plugin.py --debug-off {wsl(off)}')
    do(['wsl.exe','--','bash','-lc',cmd],mod,root/'compilation-live.log',env)
    clean()
    release=Path('aarch64-skyline-switch/release')/c.LIVE.name
    target=ctx.b.unique([t for t in targets if (t/release).is_file()],'Sortie de compilation du Live')
    data=c.plain(target/release).read_bytes()
    check(data==c.plain(target/'output'/c.LIVE.name).read_bytes() and
          set(re.findall(rb'nro3-[a-f0-9]{40}',data))=={('nro3-'+BUILD).encode()} and
          all(name in data for name in (b'visionary_register_v1',b'nro3_partial_attacks_v1',b'nro3_status_v1')),
          'Version, marqueurs ou sortie du Live incorrects')
    live=root/'live.nro'
    with live.open('xb') as f:
        f.write(data)
    proof.update(live=sha256(data).hexdigest(),build=BUILD,tree=TREE,source=ctx.seal)
    check(c.digest(live)==proof['live'] and c.digest(image)==proof['sha'],'Sortie de compilation modifiée')
    a.record('Live • '+proof['live']+' • révision '+BUILD[:12])
    c.write_new(root/'preparation.json',proof)
    return repo


def resume_path(ctx):
    f = ctx.c.plain(ctx.j.hub_files(ctx.c)[0].parent/RESUME)
    check(not os.path.lexists(f) or f.is_file() and f.stat().st_nlink==1 and f.stat().st_size<4*2**20,
          'Préférences de reprise non ordinaires')
    return f


def backup(ctx,root):
    j,c=ctx.j,ctx.c
    j.backup_hub(c,root)
    f=resume_path(ctx)
    dest=root/'hub'/RESUME
    prior=None
    if f.exists():
        check(isinstance(c.read(f),dict),'Format des préférences de reprise inconnu')
        shutil.copyfile(f,dest)
        prior=c.digest(f)
        check(prior==c.digest(dest),'Copie des préférences différente')
    c.write_new(root/'hub/reprise.json',dict(before=prior))


def resume_keys(ctx,root,table):
    return [k for k in table if ctx.j.is_test_path(k,root)]


def restore_navigation(ctx,root):
    c=ctx.c
    folder=c.plain(root/'hub')
    state=c.read(c.plain(folder/'reprise.json'))
    prior=state['before']
    saved=c.plain(folder/RESUME)
    f=resume_path(ctx)
    check((prior is None and not saved.exists()) or (prior and c.digest(saved)==prior),
          'Sauvegarde des préférences absente ou différente')
    now=c.digest(f) if f.exists() else None
    if now!=prior:
        old={} if prior is None else c.read(saved)
        table=c.read(f)
        check(isinstance(table,dict),'Préférences de reprise illisibles')
        keys=resume_keys(ctx,root,table)
        check(len(keys)==1 and not resume_keys(ctx,root,old)
              and {k:v for k,v in table.items() if k!=keys[0]}==old,
              'Autre changement de navigation détecté, préférences conservées')
        if prior is None:
            dest=c.plain(folder/'reprise.essai')
            check(not os.path.lexists(dest) and c.digest(f)==now,'Destination de reprise occupée')
            f.rename(dest)
        else:
            tmp=c.plain(f.parent/('.'+root.name+'-reprise'))
            with saved.open('rb') as src, tmp.open('xb') as dst:
                shutil.copyfileobj(src,dst)
            check(c.digest(tmp)==prior and c.digest(f)==now,'Préférences modifiées en parallèle')
            tmp.replace(f)
    check((not os.path.lexists(f) if prior is None else c.digest(f)==prior),'Restauration de la navigation incomplète')


def restore(ctx,root,info):
    a,c=ctx.d.a,ctx.c
    work=c.plain(root/'session')
    problems=[]
    try:
        c.closed()
        if c.plain(work/'intent.json').exists():
            if not c.plain(work/'restored.json').exists():
                ctx.h.net.d2.restore(c,work,info,False)
            ctx.b.original_files(a,c,info,work)
        check(c.inventory(info['source'])==info['before']==c.inventory(info['sd'])
              and not c.plain(info['sd']/c.ARM).exists(),'Inventaire de fin ou armement différent')
        a.record('Copie restaurée. Sauvegardes vérifiées et inventaire de la source inchangé.')
    except Exception as exc:
        problems.append(str(exc))
    if c.plain(root/'hub/reprise.json').is_file():
        for fn in (lambda:restore_navigation(ctx,root),lambda:ctx.j.restore_hub(c,root)):
            try:
                c.closed()
                fn()
            except Exception as exc:
                problems.append(str(exc))
    check(not problems,'Restauration à contrôler • '+' • '.join(problems))
    a.record('Hub • derniers projets et navigation vérifiés.')
    if not (root/'retabli.json').exists():
        c.write_new(root/'retabli.json',dict(build=BUILD,hub=c.digest(root/'hub/retabli.json'),
                    restoration=c.digest(work/'restored.json') if (work/'intent.json').exists() else None))


def recover(ctx,root):
    a,c=ctx.d.a,ctx.c
    prior=[c.plain(x.parent.parent) for x in a.STORE.glob(PREFIX+'*/hub/reprise.json')]
    pending=[v for v in prior if not c.plain(v/'retabli.json').is_file()]
    if pending:
        old=ctx.b.unique(pending,'Restauration de la copie en attente')
        info=ctx.s.location(a,c,root)
        info['dossier']=c.digest(c.plain(old/'preparation.json'))
        restore(ctx,old,info)
        a.show('Restauration vérifiée','Aucun nouveau lancement. Envoie ce bilan.')
        return True
    check(not any((v/'session/intent.json').exists() for v in prior),
          'Une installation d’essai a déjà été effectuée. Aucun autre lancement.')
    return False


def pair(row):
    return row['client'],row['generation']


def ready_file(ctx,root,proof,expected):
    j,c=ctx.j,ctx.c
    file=c.plain(j.project_at(root))
    try:
        if os.path.lexists(file.with_suffix('.visionary-pending')):
            return None
        raw=file.read_bytes()
        doc=json.loads(raw)
        box=hit(doc)
        if box['damage']!=expected:
            return None
        check(c.digest(c.plain(file.with_suffix('.visionary-id')))==proof['sidecar'],
              'L’identité du projet a changé')
        return raw
    except (OSError,UnicodeError,json.JSONDecodeError):
        return None


def live(ctx,trace,proc,first):
    row=ctx.j.guard(trace,first,proc,trace.process)
    check(not any(x['event'] in ('restored','refused','superseded')
                  for x in trace.rows[max(first,len(trace.rows)-128):]),'Connexion ou demande Live interrompue')
    return row


def opening(ctx,root,trace,proc,start,before,proof):
    j,a,c,net=ctx.j,ctx.d.a,ctx.c,ctx.h.net
    deadline=time.monotonic()+35
    while True:
        trace.step()
        event=live(ctx,trace,proc,start)
        check(time.monotonic()<deadline,'Pas de confirmation du Live au démarrage')
        if event and trace.tick>=event['tick']+25:
            peers=net.paired(net.sockets(),7878,trace.process.pid,proc.pid)
            if len(peers)==1:
                break
    check(not j.opened(c,root,before),'Projet ouvert avant le signal')
    ctx.ui.put(('copy',str(j.project_at(root))))
    a.show('Dans Visionary • Open project…',
           'Clique sur « Copier le chemin » ici. Dans Open project…, colle avec Ctrl+V dans le nom du fichier et valide. Attends sans modifier.')
    try:
        while True:
            trace.step()
            update=live(ctx,trace,proc,start)
            if update and update['seq']>event['seq'] and trace.tick>=update['tick']+45 and j.opened(c,root,before):
                break
    finally:
        ctx.ui.put(('clear',None))
    j.check_files(c,root,proof)
    return dict(start=start, blank=event['seq'], client=event['client'], peer=peers[0])


def version(ctx,root,trace,proc,proof,opened,index,previous):
    a,c=ctx.d.a,ctx.c
    amount=EXPECTED[index]
    if index==1:
        a.show('2/3 • Dans Visionary, passe Damage de 10 à 5',
               'Aérien haut de la Plante → Collisions. Si Damage est masqué, clique sur la ligne #0 [4-11]. Clique sur le nombre 10 de Damage. Ctrl+A, tape 5, puis Entrée. Attends le signal.')
    elif index==2:
        a.show('3/3 • Dans Visionary, Undo une fois',
               'Clique une seule fois sur Undo en haut de Collisions. Attends. Ne retape pas 10 toi-même.')
    first=opened['blank'] if previous is None else previous['cue']
    started=time.monotonic()
    hint=False
    while True:
        trace.step()
        row=live(ctx,trace,proc,opened['start'])
        if row and row['seq']>first and trace.tick>=row['tick']+35:
            data=ready_file(ctx,root,proof,amount)
            if data is not None:
                break
        if not hint and time.monotonic()-started>25:
            hint=True
            a.show('Attente de la sauvegarde et du Live',
                   'Vérifie la ligne #0 de l’aérien haut de la Plante, Damage à '+str(amount)+
                   '. Ne relance rien et ne change pas de projet. Si la valeur est bonne, clique hors du champ.')
    net=ctx.h.net
    check(row['client']==opened['client'] and net.paired(net.sockets(),7878,trace.process.pid,proc.pid)==[opened['peer']],
          'Connexion différente depuis l’ouverture')
    snap=c.plain(root/f'projet-{index+1}.json')
    with snap.open('xb') as file:
        file.write(data)
    a.record(f'{index+1}/3 • Damage {amount} enregistré • client {row["client"]}, génération {row["generation"]}.')
    return dict(installed=row['seq'],client=row['client'],generation=row['generation'],snapshot=c.digest(snap))


def move(ctx,trace,proc,op,index):
    a,b=ctx.d.a,ctx.d.b
    tag=f'{index+1}/3 • '
    previous=cue=onset=None
    while True:
        start=len(trace.rows)
        trace.step()
        event=live(ctx,trace,proc,op['installed']-1)
        check(event and event['seq']==op['installed'],'Le Live a changé pendant le placement ou le coup')
        for r in trace.rows[start:]:
            if r['event']!='fighter' or r['data']['kind']!=81:
                continue
            d=r['data']
            if d['motion']==MOVE:
                check(cue is not None,'Coup lancé avant le signal vert')
                if onset is None:
                    onset=r['seq']
                    a.show(tag+'Coup détecté','Relâche tout. Ne recommence pas. Laisse la Plante retomber.')
            elif onset and not d['air'] and not d['attacks'] and d['status']==0:
                return dict(go=cue,onset=onset,end=r['seq'],cue=trace.seq)
        if onset or cue:
            continue
        ticks=b.stable_ticks(trace.rows,pair(op))
        if not ticks:
            continue
        end=ticks[max(ticks)]
        actors=sorted(end,key=lambda actor:actor[2])
        check([x[2:] for x in actors]==[(0,0),(81,0)],'Plante J1, un seul Mario CPU et premiers costumes requis')
        cpu,player=actors
        gap=abs(end[cpu]['x']-end[player]['x'])
        if end[cpu]['damage'] or end[player]['damage']:
            key,title,msg='reset','Retour à 0 %','Dans Smash, réinitialise les dégâts à 0 %. Referme le menu. Attends le placement.'
        elif gap>13:
            key,title,msg='walk','Va contre Mario','Dans Smash, marche jusqu’à toucher Mario. Lâche le stick et attends le vert.'
        elif all(not d['air'] and not d['stopped'] and not d['damage'] and not d['attacks'] and d['status']==0
                 for values in ticks.values() for d in values.values()):
            cue=trace.seq
            a.show(tag+'À toi • Un aérien haut',
                   'Dans Smash, fais un grand saut sur place. En montant, fais haut + A une seule fois. Relâche tout.',GREEN)
            continue
        else:
            key,title,msg='idle','Arrête-toi ici','Lâche le stick et attends le vert.'
        if key!=previous:
            previous=key
            a.show(tag+title,msg)


def guide(ctx,root,repo,proof):
    def play(c,p,out,trace,sd):
        a,j,net=ctx.d.a,ctx.j,ctx.h.net
        game=trace.process
        trace.deadline=time.monotonic()+360
        image=c.plain(root/'editeur/visionary.exe')
        check(net.a.port_of(sd)==7878 and c.digest(image)==proof['sha'],'Éditeur ou port différent')
        j.check_files(c,root,proof)
        net.wait_server(trace,7878,1)
        env={k:v for k,v in os.environ.items() if not k.upper().startswith('VISIONARY_')}
        env.update(VISIONARY_SD_DIR=str(sd),VISIONARY_PLUGIN_ADDR='127.0.0.1:7878',
                   VISIONARY_SKYLINE_LOGGER='1',VISIONARY_SKIP_AUTO_DEPLOY='1',
                   VISIONARY_CACHE_DIR=str(root/'cache'))
        before=j.fingerprint(j.hub_files(c))
        a.show('Ouverture de Visionary','Garde Smash en entraînement. Attends avant de cliquer.')
        check(game.poll() is None and not trace.done and pair(trace.rows[-1])==(0,0),'Base non détectée')
        start=trace.seq
        with (root/'editeur.log').open('xb') as log:
            proc=subprocess.Popen([str(image),'--no-auto-deploy'],cwd=repo,env=env,
                                  stdin=subprocess.DEVNULL,stdout=log,stderr=subprocess.STDOUT)
            try:
                opened=opening(ctx,root,trace,proc,start,before,proof)
                ops=[]
                for i in range(3):
                    op=version(ctx,root,trace,proc,proof,opened,i,ops[-1] if ops else None)
                    op.update(move(ctx,trace,proc,op,i))
                    ops.append(op)
                    c.write_new(root/f'geste-{i+1}.json',op)
                a.show('Ferme uniquement Visionary','Clique sur la croix de Visionary. Laisse Smash tourner sans pause.',GREEN)
                restored=None
                while True:
                    begin=len(trace.rows)
                    trace.step()
                    for r in trace.rows[begin:]:
                        if r['event']=='restored':
                            check(restored is None,'Deux retours à la base')
                            restored=r
                    result=proc.poll()
                    if restored and trace.tick>=restored['tick']+30 and result is not None:
                        break
                check(result==0,'Fermeture de Visionary à vérifier')
                opened.update(editor=proc.pid,game=game.pid,restored=restored['seq'],after=trace.seq,exit=result)
                c.write_new(out/'client.json',dict(run=trace.plan['config']['run'],opening=opened,steps=ops))
            finally:
                ctx.ui.put(('clear',None))
                if proc.poll() is None:
                    a.show('Ferme uniquement Visionary','Laisse la copie de Ryujinx ouverte jusqu’à la prochaine consigne.','#ffc891')
                    proc.wait()
        a.show('Trois gestes enregistrés','Retour à la base observé. Laisse Smash tourner sans pause.')
    return play


def site(category,command,kind=81,costume=0,motion=MOVE):
    # Même signature des arguments typés que hitbox_viewer::injection_fingerprint.
    import struct
    def bits(v):
        return struct.unpack('<I',struct.pack('<f',v))[0]
    values=[kind,costume,motion,category,bits(command['frame']),*command['command'].encode()]
    mask=(1<<64)-1
    for arg in command['args']:
        t=arg['t']
        value=bits(arg['v']) if t=='n' else 0 if t=='x' else int(arg['v'])
        values.append((('hnibx'.index(t)+1)<<60) ^ (value&mask))
    result=0xcbf29ce484222325
    for word in values:
        for byte in word.to_bytes(8,'little'):
            result=((result^byte)*0x100000001b3)&mask
    return result


def signatures(commands,ref):
    from copy import deepcopy
    check(ref['ATTACK']['args'][3]==dict(t='n',v=10) and ref['ATTACK']['args'][8]==dict(t='n',v=35)
          and ref['ATTACK']['frame']==3 and ref['ATTACK_CLEAR_ID']['frame']==11,
          'Paramètres de contrôle différents')
    def at(value):
        cmd=deepcopy(ref['ATTACK'])
        cmd['args'][3]['v']=value
        return [['ATTACK',site(0,cmd)],['ATTACK_CLEAR_ID',site(37,ref['ATTACK_CLEAR_ID'])]]
    normal,edited=at(10),at(5)
    check(normal==commands and normal[0]!=edited[0] and normal[1]==edited[1],
          'Calcul des commandes différent du témoin en jeu. Aucun lancement.')
    return [normal,edited,normal]


def check_action(ctx,rows,op,commands,delta):
    from capture import target_changes
    b=ctx.d.b
    at,lo,hi=op['installed'],op['go'],op['end']
    update=rows[at-1]
    check(0<at<lo<op['onset']<hi<=op['cue']<=len(rows) and update['event']=='installed'
          and pair(update)==pair(op) and all(pair(r)==pair(op) for r in rows[at:hi]),
          'Génération ou bornes du geste différentes')
    window=rows[at:hi]
    player=[r for r in window if r['event']=='fighter' and r['data']['kind']==81]
    action=[r for r in player if r['data']['motion']==MOVE]
    check(action and op['onset']==action[0]['seq'] and player.index(action[0])>0
          and player[-1]['seq']==hi and not player[-1]['data']['air'] and player[-1]['data']['status']==0,
          'Début de frappe ou atterrissage absent')
    jump=player[player.index(action[0])-1]
    src=b.actor(action[0]['data'])
    check(jump['data']['motion'] in (b.hash40('jump_f'),b.hash40('jump_b'))
          and jump['data']['air'] and jump['data']['status']==11 and jump['tick']+1==action[0]['tick']
          and b.actor(jump['data'])==src,'Grand saut ou identité de J1 à vérifier')
    span=[r for r in action if r['data']['frame']<13]
    ds=[r['data'] for r in span]
    check(ds and span==action[:len(span)] and len(span)<len(action) and
          ds[0]['frame'] in (0,1) and {int(d['frame']) for d in ds}>=set(range(1,13))
          and all(y['tick']==x['tick']+1 and y['data']['frame']>=x['data']['frame']
                  for x,y in zip(span,span[1:]))
          and all(b.actor(d)==src and d['costume']==0 and d['air'] and not d['shield'] and not d['damage']
                  and d['attacks']==int(3<=d['frame']<11) for d in ds),
          'Fenêtre de frappe ou suivi de la Plante différent')
    calls=[r for r in window if r['event']=='dispatch']
    actual=[[r['data']['command'],r['data']['site']] for r in calls]
    check(actual==commands and len(calls)==2,'Création ou retrait différent du projet • '+str(actual))
    for call,category,frame in zip(calls,(0,37),(3,11)):
        data=call['data']
        first=next(r for r in span if r['data']['frame']>=frame)
        check((data['object'],data['kind'],data['costume'],data['motion'])==(src[0],81,0,MOVE)
              and data['category']==category and frame<=data['frame']<=frame+.001
              and first['seq']>call['seq'] and first['tick']==call['tick']
              and first['data']['frame']==data['frame'],'Commande décalée ou étrangère')
    following={x['seq']:[r for r in rows[x['seq']:y['seq']-1] if r['event']=='fighter']
               for x,y in zip(span,action[1:])}
    targets=[r for batch in following.values() for r in batch]
    check(targets and targets[0]['data']['damage']==0 and
          all(r['data']['kind']==r['data']['costume']==0 and not r['data']['attacks'] for r in targets),
          'Cible ou pourcentage initial à contrôler')
    gap=abs(targets[0]['data']['x']-ds[0]['x'])
    check(gap<=14,'Position initiale différente du placement attendu')
    changes=target_changes(span,following,dict(kind=0,costume=0,deltas=[delta]))
    hits=[r for r in span if r['data']['hit']]
    frozen=[r for r in targets if r['data']['stopped']]
    rise=next(r for r in targets if r['data']['damage']>0)
    check(hits and frozen and abs(rise['tick']-frozen[0]['tick'])<=1
          and abs(rise['tick']-hits[0]['tick'])<=2 and 3<=hits[0]['data']['frame']<11,
          'Contact et arrêt de Mario à contrôler')
    return dict(delta=changes,stops=len(frozen),frame=hits[0]['data']['frame'],gap=gap,commands=actual)


def review(ctx,root,info,code):
    c,a,j=ctx.c,ctx.d.a,ctx.j
    work=root/'session'
    out=work/'pilot'
    proof=c.read(c.plain(root/'preparation.json'))
    plan,rows=c.verify(out,BUILD)
    log=c.read(c.plain(out/'client.json'))
    entry,ops=log['opening'],log['steps']
    raw=c.plain(out/'diag.txt').read_text('utf-8-sig')
    a.record(f'Séance {log["run"]} • {rows[-1]["data"]["samples"]} observations • zéro perte.')
    check(c.digest(root/'preparation.json')==info['dossier'] and proof['build']==BUILD and proof['tree']==TREE
          and c.digest(work/'live.nro')==proof['live']==plan['before'][c.LIVE.as_posix()]
          and c.digest(root/'editeur/visionary.exe')==proof['sha']
          and c.digest(j.project_at(root).with_suffix('.visionary-id'))==proof['sidecar']
          and c.digest(c.plain(work/'diag-precedent.txt'))==plan['previous']
          and plan['before']==ctx.h.net.d2.expected(c,info,False)
          and plan['project']==proof['project'] and plan['sd']==str(info['sd'])
          and plan['config']['run']==log['run'] and plan['registered']==[] and plan['mode']=='live'
          and entry['exit']==0 and len(ops)==3 and code in (0,0xC0000374),
          'Installation, éditeur ou séance à vérifier')
    a.check_boot(c,work)
    check({'libarcropolis.nro','libnro_hook.nro','libsmashline_plugin.nro'}<=ctx.b.plugins(c,work)
          and raw.splitlines().count('NRO2 Live without autonomous rules')==1,'Modules ou base différents')
    events=ctx.u.results(rows)
    check(events and len([r for r in events if r['event']=='restored'])==1
          and all(r['event']=='installed' and not r['data']['partial'] for r in events[:-1])
          and all(entry['start']<r['seq']<=entry['restored'] for r in events)
          and events[0]['seq']==entry['blank'] and events[-1]['seq']==entry['restored']
          and sum(r['event']=='fighter' and pair(r)==(0,0)
                  for r in rows[entry['restored']:entry['after']])>=30,
          'Interruption, refus ou retour à la base absent')
    changes=ctx.u.editor_updates(rows[entry['start']:entry['restored']],entry['client'])
    expected=[f"NRO2 Live applied {r['client']}/{r['generation']}" if r['event']=='installed'
              else 'NRO2 Live restored base' for r in events]
    actual=[l for l in raw.splitlines() if l.startswith(('NRO2 Live applied ','NRO2 Live restored base',
                                                     'NRO3 Live partial ','NRO2 restore failed'))]
    check(actual==expected,'Écart entre le diagnostic du Live et les publications')
    baseline=hit(c.read(out/'modproject.json'))
    sigs=signatures(proof['commands'],c.read(c.plain(root/'injections.json')))
    check(sigs==proof['sites'],'Références des commandes différentes')
    cursor=entry['blank']
    measured=[]
    for i,op in enumerate(ops):
        f=c.plain(root/f'projet-{i+1}.json')
        check(c.digest(f)==op['snapshot'] and hit(c.read(f))==dict(baseline,damage=EXPECTED[i]),
              f'Projet {i+1} • une autre propriété de la zone a changé')
        check(c.read(c.plain(root/f'geste-{i+1}.json'))==op and cursor<op['installed']
              and op['client']==entry['client'] and op['cue']<entry['restored'],
              'Client ou ordre des éditions différent')
        cursor=op['cue']
        result=check_action(ctx,rows,op,sigs[i],DELTAS[i])
        measured.append(result)
        a.record(f'{i+1}/3 • génération {op["generation"]} • Damage {EXPECTED[i]} • Mario +{result["delta"][0]:g} %'
                 f' • distance {result["gap"]:.2f} • impact à {result["frame"]:.3f}.')
    check(len([r for r in rows if r['event']=='dispatch'])==6 and events[-2]['seq']==ops[-1]['installed']
          and max(m['gap'] for m in measured)-min(m['gap'] for m in measured)<=2
          and hit(c.read(j.project_at(root)))==baseline,
          'Autre commande, dernière modification, écart de placement ou état final à contrôler')
    return dict(measured=measured,run=log['run'],updates=[pair(r) for r in events],replaced=changes)


def session(ctx,root,info,exe,proof,repo):
    c,a,j,d2=ctx.c,ctx.d.a,ctx.j,ctx.h.net.d2
    work=c.plain(root/'session')
    work.mkdir()
    sd=info['sd']
    diag=c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Ancien diagnostic différent')
    spec=dict(filter=dict(kind=81,motion=MOVE,bones=[],ticks=10800,stride=1),registered=[],checks=[])
    c.write_new(work/'scenario.json',spec)
    j.check_files(c,root,proof)
    c.closed()
    backup(ctx,root)
    try:
        a.show('Un seul lancement','La copie va démarrer. Ne lance aucune autre application de test.')
        wanted=d2.install(c,work,info,False)
        plan=c.prepare(sd,work/'pilot',BUILD,'live',work/'scenario.json',j.project_at(root))
        check(plan['before']==wanted and plan['registered']==[] and plan['project']==proof['project']
              and plan['previous']==c.digest(work/'diag-precedent.txt')
              and wanted[c.LIVE.as_posix()]==proof['live'],'Inventaire ou projet modifié')
        code=a.capture_live(c,None,work,sd,exe,plan,guide(ctx,root,repo,proof),SETUP,
                            reader=j.trace_type(ctx.h.net)) & 0xFFFFFFFF
        c.write_new(work/'sortie.json',dict(exit=code,run=plan['config']['run']))
    finally:
        restore(ctx,root,info)
    state=review(ctx,root,info,code)
    a.show('Copie restaurée • Dernière vérification',
           'Pour revenir à 10 dans Visionary, as-tu utilisé Undo ou Ctrl+Z, sans rouvrir le projet ni ressaisir 10 ?')
    ctx.ui.put(('history',None))
    result=ctx.answers.get()
    ctx.ui.put(('clear',None))
    c.write_new(root/'bilan.json',dict(build=BUILD,tree=TREE,exit=code,undo=result,report=state,
                backup=c.digest(root/'retabli.json'),source=ctx.seal,setup=info['dossier'],
                finish=c.digest(work/'pilot/finish.json'),console=c.digest(work/'console-ryujinx.log')))
    a.record('Commandes et dégâts 12 → 6 → 12 vérifiés. Retrait de zone identique. Retour à la base confirmé.')
    a.record('Annulation par Undo ou Ctrl+Z • '+result+' • bilan '+c.digest(root/'bilan.json'))
    a.show('Édition Live • '+('Annulation observée' if result=='oui' else 'Annulation non confirmée'),
           'Copie et Hub restaurés. '+('Sortie BSD anormale après capture. ' if code else '')+
           'Envoie le bilan sans relancer.',GREEN if not code and result=='oui' else '#ffc891')


def run(ctx,root):
    a,c=ctx.d.a,ctx.c
    c.closed()
    if recover(ctx,root):
        return
    a.show('Édition Live • Relecture','Garde Visionary et Ryujinx fermés. Je vérifie la référence et la copie.')
    info,proof=archive(ctx,root)
    exe=ctx.t.ensure_setup(a,c,info,root)
    check(not os.path.lexists(c.plain(info['sd']/c.MODS/'visionary_dev')) and
          not os.environ.get('VISIONARY_EDEN_MOD_DIR'),'Déploiement ou cible personnalisée à contrôler')
    resume_path(ctx)
    base=c.plain(Path.home()/'AppData/Local/Temp')
    with TemporaryDirectory(dir=base,prefix='v76_') as temp:
        repo=build(ctx,root,Path(temp),proof)
        check(ctx.t.ensure_setup(a,c,info,root)==exe and
              c.digest(root/'live.nro')==proof['live'],'La copie ou le Live a changé pendant la compilation')
        info.update(live=root/'live.nro',candidate=proof['live'],dossier=c.digest(root/'preparation.json'))
        session(ctx,root,info,exe,proof,repo)


def worker(ctx):
    a,c=ctx.d.a,ctx.c
    try:
        import msvcrt
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/(PREFIX+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux • '+str(root))
            run(ctx,root)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('Vérification nécessaire',str(exc)+' • Envoie le bilan sans relancer.','#ffc891')
    finally:
        a.messages.put(None)


def panel(ctx):
    import tkinter as tk
    from tkinter import ttk
    import threading
    a=ctx.d.a
    win=tk.Tk()
    win.title('Visionary 76   •   La Plante   •   Édition Live')
    win.geometry(f'590x252+{max(0,win.winfo_screenwidth()-625)}+55')
    win.minsize(360,190)
    win.attributes('-topmost',True)
    win.protocol('WM_DELETE_WINDOW',win.bell)
    bar=ttk.Frame(win)
    bar.pack(side='bottom',fill='x',padx=8,pady=6)
    scroll=ttk.Scrollbar(win)
    area=tk.Text(win,wrap='word',font=('Segoe UI',12),bg='#211c30',fg='white',padx=16,pady=10,
                 state='disabled',width=1,height=1,yscrollcommand=scroll.set)
    area.tag_configure('title',font=('Segoe UI',15,'bold'),spacing3=6)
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

    def copy(value,button):
        win.clipboard_clear()
        win.clipboard_append(value)
        button.configure(text='Copié')

    def controls(kind,path):
        for widget in bar.winfo_children():
            widget.destroy()
        if kind=='copy':
            btn=ttk.Button(bar,text='Copier le chemin',command=lambda:copy(path,btn))
            btn.pack(side='left')
        elif kind=='history':
            def choose(word):
                for w in bar.winfo_children():
                    w.configure(state='disabled')
                ctx.answers.put(word)
            for label,word in [('Oui, Undo ou Ctrl+Z','oui'),('Non','non'),('Incertain','incertain')]:
                ttk.Button(bar,text=label,command=lambda w=word:choose(w)).pack(side='left',padx=4)
        elif kind=='end':
            btn=ttk.Button(bar,text='Copier le bilan',command=lambda:copy('\n'.join(a.history),btn))
            btn.pack(side='left')
            ttk.Button(bar,text='Voir le bilan',command=lambda:render('Édition Live','\n'.join(a.history),
                       '#a6cbff')).pack(side='left',padx=5)
            ttk.Button(bar,text='Fermer',command=win.destroy).pack(side='right')
            win.protocol('WM_DELETE_WINDOW',win.destroy)

    def refresh():
        try:
            while True:
                event=a.messages.get_nowait()
                if event is None:
                    controls('end',None)
                    return
                render(*event)
        except queue.Empty:
            pass
        try:
            while True:
                controls(*ctx.ui.get_nowait())
        except queue.Empty:
            pass
        win.after(90,refresh)

    render('Édition Live','Vérification de la copie en cours.','#a6cbff')
    threading.Thread(target=worker,args=(ctx,),daemon=False).start()
    refresh()
    win.mainloop()


def main(seal):
    check(os.name=='nt' and sys.version_info>=(3,10) and re.fullmatch('[a-f0-9]{64}',seal),
          'Windows, Python 3.10+ et empreinte de la référence attendus')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY',
          'GIT_COMMON_DIR','GIT_ALTERNATE_OBJECT_DIRECTORIES')),'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    print('Édition Live 76 • Garde Visionary et Ryujinx fermés. Vérification des lecteurs.',flush=True)
    with TemporaryDirectory() as temp:
        ctx=readers(Path(temp))
        ctx.seal=seal
        ctx.answers=queue.SimpleQueue()
        panel(ctx)


if __name__=='__main__':
    main(*sys.argv[1:])
