"""D2. Comparer le paquet hybride de D1 au Live seul après un redémarrage complet."""
from datetime import datetime
import hashlib
import importlib.util
import os
from pathlib import Path
import queue
import re
import shutil
import socket
import sys
import threading
import time
import traceback


def launcher():
    src=Path(__file__).with_name('bsd_d1.py')
    if src.is_symlink() or hashlib.sha256(src.read_bytes()).hexdigest()!='da82a5ce26d01b0d421b2b225fd60fd05f57f0c15df5a29f2edcc4a7c1a7f0b1':
        raise ValueError('Lecteur D1 différent')
    spec=importlib.util.spec_from_file_location('bsd_d1',src)
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


d1=launcher()
a,check,H=d1.a,d1.check,d1.hash40
a.STAGE='B'  # Le pilote commun ouvre le lecteur Skyline dans ce profil.
JUMPS={H(n) for n in ('jump_f','jump_b','jump_f_mini','jump_b_mini')}
FIRE=H('special_n')
SPECIAL=H('fall_special')
GREEN='#8bf5bb'
LABELS=('1/2 • Avec le paquet','2/2 • Sans le paquet')
SETUP=('Mario J1 en 2e costume. Un Mario CPU en 1er costume, immobile à 0 %. '
       'Terrain d’entraînement à 1x. Ne bouge pas, garde le menu fermé et attends le vert.')
FILES={'.','info.toml','runtime_rules.json','plugin.nro','fighter','fighter/mario',
       'fighter/mario/param','fighter/mario/param/vl.prc'}


def inputs(c,digest):
    check(re.fullmatch('[a-f0-9]{64}',digest),'Empreinte de D1 invalide')
    found=[f for f in a.STORE.glob('A75_D1_*/dossier.json') if c.digest(c.plain(f))==digest]
    check(len(found)==1,'Dossier scellé D1 absent ou ambigu')
    work=found[0].parent
    stamp=c.read(found[0])
    info=d1.inputs(c,stamp['c8'])
    check(d1.seal(c,work,info)==stamp and set(stamp['files']['package'])==FILES,
          'Dossier D1, référence ou contenu du paquet différent')
    data=d1.staged(c,work,info,True)
    check(data['fighter']=='mario' and data['weapon']=='fireball' and data['before']==70
          and abs(data['speed']-1.4)<.00001 and stamp['readme'],'Référence de Mario différente')
    identity=c.read(work/'package/runtime_rules.json')['id']
    info.update(work=work,live=work/'live.nro',candidate=stamp['live'],package=stamp['files']['package'],
                identity=identity,dossier=digest)
    return info


def scenario(c,info,enabled):
    # La publication Live est vide dans les deux cas. Seul le paquet peut modifier le saut.
    step=a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]
    step['message']['measure_v1']=dict(kind=0,motion=FIRE,bones=[])
    step['hold']=75
    return dict(filter=dict(kind=0,motion=FIRE,bones=[],ticks=5400,stride=1),checks=[],
                registered=[info['identity']] if enabled else [],
                script=dict(repeat=1,replaceable=[],sessions=[[step]]))


def items(c,enabled):
    return [('live.nro',c.LIVE)]+([('package',c.MODS/d1.NAME)] if enabled else [])


def expected(c,info,enabled):
    rest={k:v for k,v in info['before'].items() if not any(Path(k).is_relative_to(rel) for rel in a.targets(c))}
    check(not any(Path(k).is_relative_to(c.MODS) and k.casefold().endswith('/fighter/mario/param/vl.prc')
                  for k in rest),'Un autre mod remplace déjà le fichier de Mario')
    rest[c.LIVE.as_posix()]=info['candidate']
    if enabled:
        rest.update({(c.MODS/d1.NAME/k).as_posix():v for k,v in info['package'].items() if v is not None})
    return rest


def install(c,work,info,enabled):
    sd,before=info['sd'],info['before']
    check(not os.path.lexists(c.plain(sd/c.MODS/d1.NAME)) and not c.plain(sd/c.ARM).exists()
          and not c.plain(sd/c.PRIORITIES).exists() and c.inventory(sd)==before,'Installation occupée ou modifiée')
    files={'live.nro':{'.':info['candidate']}}
    shutil.copyfile(info['live'],work/'live.nro')
    if enabled:
        shutil.copytree(info['work']/'package',work/'package')
        files['package']=info['package']
    check(all(a.contents(c,work/name)==values for name,values in files.items()),'Copie de travail différente')
    wanted=expected(c,info,enabled)
    c.write_new(work/'installation.json',dict(d1=info['dossier'],files=files,inventory=wanted,enabled=enabled,
                                              reader=c.digest(Path(__file__))))
    originals=a.save_originals(c,work,sd,before,c.digest(work/'installation.json'))
    c.closed()
    for rel in a.targets(c):
        dst=c.plain(work/'ecartes'/rel.name)
        check(not os.path.lexists(dst) and a.contents(c,sd/rel)==originals[rel.name],'Déplacement refusé')
        (sd/rel).rename(dst)
    for name,rel in items(c,enabled):
        check(not os.path.lexists(c.plain(sd/rel)),'Destination occupée')
        (work/name).rename(sd/rel)
    check(c.inventory(sd)==wanted,'Inventaire de test différent')
    a.record('Sauvegardes et installation temporaire vérifiées • '+('Live et D1' if enabled else 'Live seul'))
    return wanted


def restore(c,work,info,enabled):
    # Windows peut retenir un fichier juste après la fermeture. Chaque reprise
    # revérifie le journal et les empreintes, y compris les éléments déjà remis.
    for delay in (.4,1.2,None):
        try:
            return restore_once(c,work,info,enabled)
        except (ValueError,OSError) as exc:
            if delay is None or os.path.lexists(work/'restored.json'):
                raise
            a.record('Restauration à reprendre • '+str(exc))
            time.sleep(delay)


def restore_once(c,work,info,enabled):
    sd=info['sd']
    c.closed()
    journal=c.read(c.plain(work/'intent.json'))
    setup=c.read(c.plain(work/'installation.json'))
    check(journal['sd']==str(sd) and journal['before']==info['before'] and journal['build']==a.REV
          and journal['expected']==c.digest(work/'installation.json') and setup['enabled'] is enabled
          and setup['d1']==info['dossier'],'Journal de restauration étranger')
    issues=[]
    try:
        if c.plain(sd/c.ARM).exists():
            plan=c.load_plan(c.plain(work/'pilot'))
            check(plan['config']['build']==a.REV and plan['sd']==str(sd) and plan['mode']=='live',
                  'Armement de séance différent')
            c.cleanup(sd,plan)
    except Exception as exc:
        issues.append(str(exc))
    for name,rel in reversed(items(c,enabled)):
        try:
            dest,src=c.plain(work/name),c.plain(sd/rel)
            wanted=setup['files'][name]
            if not os.path.lexists(dest) and src.exists():
                check(a.contents(c,src)==wanted,'Contenu temporaire différent, conservé sur la copie')
                src.rename(dest)
            check(a.contents(c,dest)==wanted,'Élément du test absent ou modifié')
        except Exception as exc:
            issues.append(name+' • '+str(exc))
    a.restore_originals(c,work,sd,info['before'],issues)


def boot(raw,ids):
    observed=re.findall(r'^NRO2 registered (\w+)$',raw,re.M)
    line='NRO2 published hits/cancels/recovery/spawns=(0, 0, 8, 0)' if ids else 'NRO2 Live without autonomous rules'
    check(observed==ids and raw.splitlines().count(line)==1 and
          not any(s in raw for s in ('NRO2 refused','NRO2 late package refused','NRO2 generation refused',
                                     'NRO2 Live refused','ACMD conflict','ARCropolis conflict')),
          'Publication différente ou conflit au démarrage • '+str(observed))


class Trace(a.Trace):
    def start(self,c,sd,select=None):
        # Le pilote historique impose le premier costume à J1. D2 cible le deuxième.
        deadline=time.monotonic()+600
        while time.monotonic()<deadline:
            batch=self.poll()
            if any(r['event']=='fighter' for r in batch):
                boot(self.path.read_text('utf-8-sig'),self.plan['registered'])
                check(c.inventory(sd)==self.plan['before'],'Mods différents au démarrage')
                return
            time.sleep(.2)
        raise TimeoutError('Entraînement non détecté')


def key(row):
    return row['client'],row['generation']


def play(trace,client,log,target):
    # Le flux réseau donne l'identité de J1. Le journal inclut aussi le CPU.
    identity=None
    seen={}
    phase='start'
    next_tick=0
    stable=0
    backing=False
    prev=None
    last=None
    lower,upper=(28,56) if target is None else (max(26,target-5),min(58,target+5))
    def say(title,detail,go=False):
        nonlocal last
        if title!=last:
            a.show(title,detail,GREEN if go else '#a6cbff')
            last=title
    limit=time.monotonic()+120
    while time.monotonic()<limit:
        until=time.monotonic()+.07
        while time.monotonic()<until:
            try:
                header,d=client.status(until)
            except TimeoutError:
                break
            if header=='Nro2Live':
                check(d['state']['active']==d['state']['requested']==1 and not d['error']
                      and not d['state']['rejection'] and not d['attack_conflicts'],'Statut Live différent')
            elif d['generation']==1:
                check((d['kind'],d['costume'])==(0,1),'J1 doit être Mario en deuxième costume')
                if identity is None:
                    identity=log['player']={k:d[k] for k in ('client','generation','object','kind','costume','incarnation')}
                check(all(identity[k]==d[k] for k in identity),'Identité de J1 différente')
        for r in trace.poll():
            check(r['event'] not in ('end','restored','refused','superseded'),'Mesure terminée avant les deux gestes')
            if r['event']!='fighter' or key(r)!=(client.client,1):
                continue
            d=r['data']
            slot=d['costume']
            check(d['kind']==0 and slot in (0,1) and (slot not in seen or seen[slot]['data']['object']==d['object']),
                  'Il faut un Mario par costume et un seul CPU')
            seen[slot]=r
            if not slot or not identity or 0 not in seen:
                continue
            check(d['object']==identity['object']!=seen[0]['data']['object'],'Les deux Mario sont confondus')
            tick=r['tick']
            cpu=seen[0]['data']
            gap=cpu['x']-d['x']
            idle=(d['status']==0 and not d['air'] and not cpu['air'] and cpu['status']==0
                  and not d['damage'] and not cpu['damage'] and tick-seen[0]['tick']<=2)
            stable=stable+1 if idle and prev is not None and abs(gap-prev)<.05 else 0
            prev=gap
            if phase=='start':
                if stable<18:
                    say('Au repos','Laisse les deux Mario immobiles à 0 %. CPU sur Stop, menu fermé.')
                else:
                    say('Un grand saut','Saute sur place, sans direction. Relâche en montant. Attends avant de tirer.',True)
                    phase='jump'
            elif phase=='jump' and d['motion'] in JUMPS and d['air']:
                log['jump']=r['seq']
                say('Saut détecté','Relâche tout et laisse Mario retomber.')
                phase='landing'
            elif phase=='landing' and stable>=24:
                phase='place'
            elif phase=='place':
                # Après un recul, toujours finir en marchant vers le CPU.
                if gap<lower:
                    backing=True
                if backing and gap<upper+3:
                    say('Recule un peu','Marche doucement à gauche. Je te dirai quand repartir vers la droite.',True)
                elif gap>upper:
                    backing=False
                    say('Avance un peu','Marche doucement à droite vers le CPU. Arrête-toi au signal.',True)
                elif stable<22:
                    say('Arrête-toi ici','Relâche le stick. Attends le vert.')
                else:
                    say('Une boule de feu','Face au CPU à droite, stick relâché, appuie une fois sur B au sol. Regarde juste au-dessus de ton Mario au départ du tir.',True)
                    phase='shot'
            elif phase=='shot' and d['motion']==FIRE and not d['air']:
                log.update(shot=r['seq'],gap=gap)
                next_tick=tick+135
                say('Tir détecté','Ne touche plus à rien. Attends la fin de la capture.')
                phase='flight'
            elif phase=='flight' and tick>=next_tick:
                log['last']=r['seq']
                return
    raise TimeoutError('Étape non terminée • '+phase)


def guide(target):
    def run(c,p,out,trace,sd):
        log=dict(run=trace.config['run'],sent=[],complete=False)
        (step,),=p.steps(trace.plan)
        try:
            a.show('D2 • Préparation','Ne bouge pas. Attends le signal vert.')
            with socket.create_connection(('127.0.0.1',a.port_of(sd)),timeout=5) as sock:
                client=p.Client(sock,[],bool(trace.plan['registered']))
                client.confirm(0,'installed',0)
                msg=step['message']
                entry=dict(client=client.client,generation=1,message=p.fingerprint(msg),sent_ms=0)
                log['sent'].append(entry)
                start=time.monotonic()
                client.send(generation=1,**msg)
                client.confirm(1,'installed',0)
                entry.update(active=1,result='installed',ms=round(1000*(time.monotonic()-start),3))
                trace.first_control(client,1)
                play(trace,client,log,target)
            log['complete']=True
            a.show('Deux gestes enregistrés','Laisse tourner sans faire pause. Attends le signal avant de quitter.')
        finally:
            c.write_new(out/'client.json',log)
    return run


def active(d):
    return d['locked'] or d['timer'] is not None or d['motion']==SPECIAL


def jump(rows,enabled):
    first=rows[0]['data']
    end=next((i for i,r in enumerate(rows) if not r['data']['air']),None)
    check(end and end>=9 and first['motion'] in JUMPS and first['status']==11 and first['frame']==0
          and not active(first) and len({r['data']['serial'] for r in rows[:end]})==1,
          'Départ, identité ou atterrissage du saut à vérifier')
    span=rows[:end]
    timed=[r for r in span if r['data']['timer'] is not None]
    readings={}
    for r in timed:
        d=r['data']
        check(d['motion']==SPECIAL and d['locked'] and readings.setdefault(r['tick'],d['timer'])==d['timer'],
              'Compteur de chute incohérent')
    counter=list(readings.values())
    a.record(f'Saut de J1 • compteur {counter} • {end} relevés en l’air.')
    check(not any(active(r['data']) or r['data']['air'] for r in rows[end+1:]),
          'Verrou persistant ou nouveau saut après l’atterrissage')
    if enabled:
        check(counter==list(range(8,0,-1)) and max(readings)-min(readings)==7
              and all(r['data']['locked'] for r in span[1:])
              and any(r['seq']>timed[-1]['seq'] and r['data']['motion']==H('fall') for r in span),
              'Chute ou verrou du paquet différents de C8')
    else:
        check(not any(active(r['data']) for r in span) and
              any(r['data']['motion'] in JUMPS and r['data']['frame']>=7 for r in span),
              'Saut sans règle non démontré')
    return counter


def measure(rows,raw,log,enabled):
    entry,=log['sent']
    player=log['player']
    events=[r for r in rows if r['event'] in ('installed','refused','superseded','restored')]
    check([r['event'] for r in events]==['installed','restored'] and key(events[0])==key(entry)==key(player)
          and events[0]['seq']<log['jump']<log['shot']<log['last']<events[1]['seq']
          and player['kind']==0 and player['costume']==1 and player['incarnation']>0
          and raw.count('NRO2 Live restored base')==1 and not any(s in raw for s in
          ('RECOVERY invalid snapshot','NRO3 ignored frame','NRO2 Live timeout')),'Chronologie Live différente')
    fighters=[r for r in rows if r['event']=='fighter' and key(r)==key(entry)]
    j1=[r for r in fighters if r['data']['object']==player['object']]
    cpu=[r for r in fighters if r['data']['object']!=player['object']]
    check(j1 and cpu and all(r['data']['kind']==0 and not r['data']['attacks'] for r in fighters)
          and all(r['data']['costume']==1 and not r['data']['damage'] for r in j1)
          and {r['data']['costume'] for r in cpu}=={0} and len({r['data']['object'] for r in cpu})==1
          and not any(active(r['data']) for r in cpu),'Deux Mario, costumes ou absence d’interférence à vérifier')
    check(all(0<=y['tick']-x['tick']<=1 for x,y in zip(j1,j1[1:])), 'Continuité de J1 non établie')
    by_seq={r['seq']:i for i,r in enumerate(j1)}
    lo,at,last=(by_seq[v] for v in (log['jump'],log['shot'],log['last']))
    check(lo>0 and at>lo and last>at and j1[last]['tick']>=j1[at]['tick']+135
          and not any(active(r['data']) for r in j1[:lo])
          and not any(r['data']['motion'] in JUMPS for r in j1[:lo]),'Geste supplémentaire ou suivi trop court')
    count=jump(j1[lo:at],enabled)
    flight=[i for i,r in enumerate(j1) if r['data']['motion']==FIRE]
    start=j1[at]['tick']
    check(len(flight)>=17 and flight==list(range(at,flight[-1]+1)) and flight[-1]<last
          and 0<=j1[at]['data']['frame']<=1 and j1[flight[-1]]['data']['frame']>=17
          and not any(r['data']['air'] or active(r['data']) for r in j1[at-10:]),
          'Spécial neutre au sol incomplet ou geste supplémentaire')
    prior=[r for r in cpu if r['seq']<log['shot']]
    check(prior and abs(start-prior[-1]['tick'])<=2,'CPU absent avant le tir')
    gap=prior[-1]['data']['x']-j1[at]['data']['x']
    check(len(prior)>=10 and 26<=gap<=58 and abs(gap-log['gap'])<.01 and
          all(r['data']['status']==0 and not r['data']['damage'] for r in prior[-10:])
          and all(abs(r['data']['x']-j1[at]['data']['x'])<.15 for r in j1[at-10:at]),
          'Distance ou placement au départ à vérifier')
    window=[r for r in cpu if start-10<=r['tick']<=start+130]
    check(window and window[0]['tick']<=start-8 and window[-1]['tick']>=start+128
          and all(0<=y['tick']-x['tick']<=2 for x,y in zip(window,window[1:])),
          'Suivi du CPU incomplet autour du tir')
    changes=[(r['tick']-start,round(r['data']['damage']-l['data']['damage'],5))
             for l,r in zip(cpu,cpu[1:]) if l['data']['damage']!=r['data']['damage']]
    a.record(f'Boule de feu • distance {gap:.2f} • variations CPU (délai, dégâts) {changes}.')
    check(cpu[0]['data']['damage']==0 and not any(r['data']['shield'] for r in window)
          and all(abs(r['data']['x']-prior[-1]['data']['x'])<.2 and not r['data']['air']
                  for r in window if r['tick']<start+(changes[0][0]-1 if changes else 130)),
          'CPU en mouvement avant le contact ou hors référence')
    check(not changes if enabled else len(changes)==1 and 12<=changes[0][0]<=100 and changes[0][1]>0,
          'Résultat du projectile différent de la référence attendue')
    return dict(counter=count,gap=gap,changes=changes,tick=start)


def questions(index):
    from tkinter import messagebox
    result=queue.Queue()
    def ask(win):
        try:
            answers={}
            for name,text in (('flash','As-tu vu un grand éclat blanc ou jaune AU-DESSUS de ton Mario au départ du tir ? Ignore la boule de feu elle-même.'),
                              ('toward','Mario a-t-il lancé la boule de feu vers le CPU, même si elle a disparu aussitôt ?'),
                              ('menu','La sélection des personnages est-elle réapparue dans Smash avant de fermer Ryujinx ?')):
                answers[name]=messagebox.askyesnocancel(LABELS[index],
                    text+'\n\nOui / Non / Annuler si tu as un doute.',parent=win,default='cancel')
            result.put(answers)
        except Exception as exc:
            result.put(exc)
    a.messages.put(ask)
    value=result.get()
    if isinstance(value,Exception):
        raise value
    return value


def capture(c,p,work,sd,exe,plan,target,index):
    # Le retour au menu peut couper les relevés. L'attendre après l'événement de fin uniquement.
    original=a.show
    def notify(title,detail,color='#a6cbff'):
        if title=='Ferme la copie de Ryujinx' and detail.startswith('Capture terminée'):
            original('Retour à la sélection','Quitte l’entraînement avec +. Une fois la sélection des personnages affichée, ferme la copie de Ryujinx. Garde ce panneau ouvert.',GREEN)
        else:
            original(title,detail,color)
    try:
        a.show=notify
        return a.capture_live(c,p,work,sd,exe,plan,guide(target),LABELS[index]+'. '+SETUP,reader=Trace)
    finally:
        a.show=original


def seal(c,work):
    return {f:c.digest(c.plain(work/f)) for f in ('scenario.json','pilot/finish.json','installation.json',
             'intent.json','restored.json','console-ryujinx.log','observation.json','diag-precedent.txt')}


def review(c,work,info,index):
    enabled=index==0
    out=work/'pilot'
    session=c.read(c.plain(work/'session.json'))
    check(session['files']==seal(c,work) and session['index']==index and session['d1']==info['dossier']
          and session['exit'] in (0,0xc0000374),'Dossier de séance ou arrêt BSD à vérifier')
    plan,rows=c.verify(out,a.REV)
    spec=scenario(c,info,enabled)
    setup=c.read(work/'installation.json')
    journal=c.read(work/'intent.json')
    before=info['before']
    check(c.read(work/'scenario.json')==spec and plan['before']==expected(c,info,enabled)==setup['inventory']
          and setup['enabled'] is enabled and setup['d1']==info['dossier'] and plan['sd']==str(info['sd'])
          and plan['mode']=='live' and plan['registered']==spec['registered'] and plan['script']==spec['script']
          and all(plan['config'][k]==v for k,v in spec['filter'].items())
          and plan['project']==(c.digest(info['work']/'project/modproject.json') if enabled else None)
          and c.digest(work/'live.nro')==info['candidate'] and plan['previous']==c.digest(work/'diag-precedent.txt')
          and (a.contents(c,work/'package')==info['package'] if enabled else not (work/'package').exists()),
          'Projet, paquet, Live ou inventaire différent')
    check(journal['before']==before and journal['sd']==str(info['sd'])
          and journal['expected']==c.digest(work/'installation.json') and
          c.read(work/'restored.json')==dict(before=before,after=before,intent=c.digest(work/'intent.json'))
          and all(a.contents(c,work/'sauvegarde'/rel.name)==journal['files'][rel.name] for rel in a.targets(c)),
          'Sauvegardes ou restauration non confirmées')
    raw=(out/'diag.txt').read_text('utf-8-sig')
    boot(raw,plan['registered'])
    a.check_boot(c,work)
    run=plan['config']['run']
    answer=c.read(work/'observation.json')
    check(answer['run']==run and run==session['run'],'Observation étrangère')
    a.record(f"{LABELS[index]} • séance {run} • {rows[-1]['data']['samples']} observations • zéro perte.")
    result=measure(rows,raw,c.read(out/'client.json'),enabled)
    return dict(result,run=run,answer=answer,exit=session['exit'],finish=session['files']['pilot/finish.json'])


def one(c,p,root,info,index,target):
    enabled=index==0
    sd,before=info['sd'],info['before']
    a.load_code()
    c.closed()
    exe,_=a.check_pair(c,a.STORE/'A75_Premier',info['source'],info['base'],info['copy'],sd,before)
    work=c.plain(root/('hybride' if enabled else 'temoin'))
    work.mkdir()
    spec=scenario(c,info,enabled)
    c.write_new(work/'scenario.json',spec)
    diag=c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic mal sauvegardé')
    a.show(LABELS[index],'Laisse les applications fermées. La copie démarrera automatiquement.')
    try:
        wanted=install(c,work,info,enabled)
        project=info['work']/'project/modproject.json' if enabled else None
        plan=c.prepare(sd,work/'pilot',a.REV,'live',work/'scenario.json',project)
        check(plan['before']==wanted and plan['registered']==spec['registered'] and
              plan['script']==spec['script'] and plan['previous']==c.digest(work/'diag-precedent.txt'),
              'Installation ou publication différente')
        list(p.steps(plan))
        status=capture(c,p,work,sd,exe,plan,target,index)
    finally:
        if (work/'intent.json').exists():
            restore(c,work,info,enabled)
        check(c.inventory(info['source'])==c.inventory(sd)==before,'Inventaire final différent')
        a.record('Inventaire de la source inchangé. Copie vérifiée.')
    a.show('Copie restaurée','Réponds uniquement pour ce tir. Choisis Annuler en cas de doute.')
    answers=questions(index)
    run=plan['config']['run']
    c.write_new(work/'observation.json',dict(answers,run=run))
    words={True:'oui',False:'non',None:'incertain'}
    a.record(LABELS[index]+' • '+', '.join(title+' '+words[answers[k]] for k,title in
             [('flash','flash'),('toward','tir vers le CPU'),('menu','sélection')]))
    c.write_new(work/'session.json',dict(files=seal(c,work),index=index,exit=status&0xffffffff,
                                        run=run,d1=info['dossier']))
    check(status&0xffffffff in (0,0xc0000374),'Arrêt BSD inattendu, conserve la séance')
    if status:
        a.record('Sortie BSD anormale après capture • '+a.exit_text(status))
    # La seconde mesure est utile même si le résultat du premier tir est inattendu.
    checked,rows=c.verify(work/'pilot',a.REV)
    check(checked==plan and rows[-1]['data']['lost']==0,'Contrôle de la capture impossible')
    log=c.read(work/'pilot/client.json')
    check(26<=log['gap']<=58,'Placement du premier tir non comparable')
    return log['gap']


def compare(first,second):
    check(first['run']!=second['run'] and first['finish']!=second['finish']
          and abs(first['gap']-second['gap'])<=5.2,'Séances non distinctes ou positions trop différentes')
    a.record('Compteur puis saut normal vérifiés. Dégâts observés uniquement au deuxième tir.')
    missing=[]
    for field,label,expected_values in [('toward','direction du tir',(True,True)),('menu','retour à la sélection',(True,True)),
                                        ('flash','flash au-dessus de Mario',(True,False))]:
        if any(rep['answer'][field] is not value for rep,value in zip((first,second),expected_values)):
            missing.append(label)
    return missing


def pair(c,root,info):
    reports=[]
    errors=[]
    for index,name in enumerate(('hybride','temoin')):
        try:
            reports.append(review(c,root/name,info,index))
        except (ValueError,KeyError,IndexError) as exc:
            a.record(LABELS[index]+' • À vérifier • '+str(exc))
            errors.append(str(exc))
    check(not errors,'Comparaison incomplète. Les deux captures sont conservées.')
    missing=compare(*reports)
    return dict(d1=info['dossier'],build=a.REV,live=info['candidate'],reports=reports,remaining=missing,
                sessions=[c.digest(root/name/'session.json') for name in ('hybride','temoin')])


def run(c,p,root,digest):
    c.closed()
    check(not any(a.STORE.glob('A75_D2_*/*/intent.json')),'Un dossier D2 existe déjà. Aucun rejeu automatique.')
    info=inputs(c,digest)
    check(root.parent==a.STORE and not {info['copy'],info['base'],a.REPO}.intersection([root,*root.parents])
          and root.stat().st_dev==info['sd'].stat().st_dev and shutil.disk_usage(root).free>=768*2**20,
          'Emplacement des sauvegardes ou place disponible à vérifier')
    a.record('D1 relu • '+digest+' • Live '+info['candidate'])
    a.record('Paquet vérifié • '+info['package']['plugin.nro'])
    gap=one(c,p,root,info,0,None)
    a.show('Redémarrage • 2/2','Garde Visionary et Ryujinx fermés. Je vérifie la première restauration.')
    check(inputs(c,digest)==info,'Référence modifiée entre les deux lancements')
    one(c,p,root,info,1,gap)
    result=pair(c,root,info)
    c.write_new(root/'comparaison.json',result)
    a.record('Empreinte du bilan • '+c.digest(root/'comparaison.json'))
    warning=' Sortie BSD anormale après capture.' if any(d['exit'] for d in result['reports']) else ''
    if result['remaining']:
        a.show('D2 • À vérifier',', '.join(result['remaining'])+'. Copie restaurée.'+warning+' Envoie le bilan sans relancer.','#ffc891')
    else:
        a.show('D2 • Comparaison vérifiée','Copie restaurée.'+warning+' Envoie le bilan.')


def worker(digest):
    try:
        import msvcrt
        c,_,p=a.load_code()
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/('A75_D2_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux • '+str(root))
            a.show('D2 • Vérifications','Laisse Ryujinx et Visionary fermés pendant la relecture.')
            run(c,p,root,digest)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('D2 • Essai non validé',str(exc)+' • Envoie le bilan sans relancer.','#ffb396')
    finally:
        a.messages.put(None)


def main(digest):
    stage='D2'
    os.environ["GIT_OPTIONAL_LOCKS"]="0"
    import tkinter as tk
    from tkinter import ttk
    check(os.name=='nt' and sys.version_info>=(3,10),'Windows et Python 3.10+ requis')
    win=tk.Tk()
    win.title('Visionary 75   •   '+stage)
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
    ttk.Button(bar,text='Voir le bilan',command=lambda:render(stage,'\n'.join(a.history),'#a6cbff')).pack(side='left')
    def refresh():
        try:
            while True:
                message=a.messages.get_nowait()
                if message is None:
                    bar.pack(side='bottom',fill='x',before=area)
                    win.protocol('WM_DELETE_WINDOW',win.destroy)
                    return
                if callable(message):
                    message(win)
                else:
                    render(*message)
        except queue.Empty:
            win.after(60,refresh)
    render('D2 • Mario','Vérification de la copie en cours.','#a6cbff')
    threading.Thread(target=worker,args=(digest,),daemon=False).start()
    refresh()
    win.mainloop()
