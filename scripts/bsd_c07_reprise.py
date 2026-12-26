"""C07 avec le bouton de garde indiqué sur le panneau. Relecture de G07 et des deux premiers essais."""
from contextlib import redirect_stdout
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import io
import json
import os
import re
import shutil
import socket
import sys
import time
import types


PIN = '83c5374af033c3cd25b728c78aabb6d3f5be83a6'
DIGEST = '3023648af37768c39f98559b24c2e041b1324359c7b32cdde28339adb375b3d5'
SLOW = .125
SETUP = ('Mario J1, Luigi CPU immobile, premiers costumes, à 0 %. Terrain d’entraînement à 1x. '
         'Reste loin de Luigi, menu fermé. Le panneau demandera d’abord le bouclier seul.')


def check(ok,reason):
    if not ok:
        raise ValueError(reason)


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{PIN}/scripts/bsd_c07.py'
    with urlopen(url,timeout=30) as reply:
        raw = reply.read()
    check(sha256(raw).hexdigest()==DIGEST,'Lecteur C07 différent')
    z = types.ModuleType('bsd_c07')
    exec(compile(raw,'bsd_c07.py','exec'),vars(z))
    return z


def archive(ctx,c,work,summary,result,*,slowed):
    a,t,b,z = ctx.d.a,ctx.t,ctx.b,ctx.z
    out = c.plain(work/'pilot')
    info,live,stock,wanted,history = result
    def read(name):
        return c.read(c.plain(work/name))
    def digest(name):
        return c.digest(c.plain(work/name))
    check(a.REV==ctx.e.BEFORE and summary['build']==t.BUILD and summary['run'] not in history['retained']
          and summary['finish']==digest('pilot/finish.json') and summary['console']==digest('console-ryujinx.log')
          and summary['restoration']==digest('restored.json') and summary['exit']==read('sortie.json')['exit']==0xC0000374,
          'Version, mesures, restauration ou sortie C07 différentes')
    b.original_files(a,c,info,work)
    plan,rows = c.verify(out,t.BUILD)
    raw = c.plain(out/'diag.txt').read_text('utf-8-sig')
    try:
        a.REV = t.BUILD
        spec = scenario(z,a,c) if slowed else z.scenario(a,c)
        expected = a.a6_expected(c,3,stock,[])
        t.forecast(a,c,stock,expected,info['before'],wanted)
        a.check_recording(plan,rows)
        a.check_boot(c,work)
    finally:
        a.REV = ctx.e.BEFORE
    files = {name:a.contents(c,work/name) for name,_ in a.a6_items(c,3)}
    check(read('intent.json')['build']==t.BUILD and read('attendu.json')==expected and a.a6_boot(raw,expected)=='BA'
          and read('installation.json')==dict(index=3,files=files,live=c.digest(live),sd=str(info['sd']))
          and files['live.nro']=={'.':c.digest(live)} and digest('priorite.json')==wanted[c.PRIORITIES.as_posix()]
          and all(files[slot]==expected['packages'][key] for slot,key in zip(a.A6_BINS,'BA'))
          and ctx.m.THIRD_PARTY<=b.plugins(c,work) and c.inventory(info['source'])==info['before']==c.inventory(info['sd'])
          and not c.plain(info['sd']/c.ARM).exists(), 'Installation, modules ou inventaires C07 différents')
    source = c.plain(work/'pilote.json')
    log = c.read(source)
    link = 'previous' if slowed else 'c22'
    check(plan['before']==wanted and plan['sd']==str(info['sd']) and plan['mode']=='live'
          and plan['config']==dict(spec['filter'],run=summary['run'],build=t.BUILD)
          and read('scenario.json')==spec and all(plan[k]==spec[k] for k in ('registered','script','partial'))
          and read('controle.json')==dict(expected=z.expected(),conflict=z.CONFLICT,**{link:summary[link]})
          and digest('pilote.json')==digest('pilot/client.json') and log['run']==summary['run']
          and log['expected']==z.expected() and log['conflict']==z.CONFLICT and log['sent'][0]['client']==1,
          'Scénario ou pilote C07 différent')
    return plan,rows,raw,log,source


def prior(ctx,c,tmp,seal):
    a,t,b,z = ctx.d.a,ctx.t,ctx.b,ctx.z
    c.closed()
    path = b.sealed(c,a.STORE,'A75_C07_*/E3/bilan.json',seal)
    work,summary = path.parent,c.read(path)
    result = z.reread(t,ctx.e,ctx.m,b,ctx.h,ctx.d,c,ctx.witness,summary['c22'],tmp)
    plan,rows,raw,log,source = archive(ctx,c,work,summary,result,slowed=False)
    prefix = 'NRO3 Live partial 1/1 · first conflict '
    markers = [s for s in raw.splitlines() if s.startswith(('cancel rules applied:', 'NRO2 published hits/',
               'NRO3 Live partial ', 'NRO2 Live applied ', 'NRO2 Live restored base', 'NRO2 restore failed'))]
    check(len(markers)==7 and markers[3].startswith(prefix) and z.json.loads(markers[3][len(prefix):])==z.CONFLICT
          and markers[:3]==['cancel rules applied: 0','NRO2 published hits/cancels/recovery/spawns=(2, 0, 0, 0)',
                            'cancel rules applied: 1'] and markers[4:]==['cancel rules applied: 0',
                            'NRO2 Live applied 1/2','NRO2 Live restored base'], 'Chronologie du premier C07 différente')
    previous,item = (summary['items'][key] for key in ('C07','G07'))
    try:
        ctx.witness.specific(work,'C07',[source],['pilot'],[(plan,rows)],t.BUILD)
        z.conflict(rows,raw,log)
    except ValueError as exc:
        check(previous['status']=='remaining' and previous['limit']==str(exc), 'Motif de réserve C07 différent')
    else:
        raise ValueError('Le premier C07 est déjà concluant')
    ctx.witness.specific(work,'G07',[source],['pilot'],[(plan,rows)],t.BUILD)
    note_file = c.plain(work/'G07-note.json')
    note = c.read(note_file)
    check(item['status']=='verified' and item['runs']==['pilot'] and item['observed']==z.silence(rows,raw,log)
          and item['evidence']==[dict(file='G07-note.json',sha256=c.digest(note_file))]
          and note['id']=='G07' and note['build']==t.BUILD and note['outcome']=='confirmed'
          and note['source']==source.name and note['source_sha256']==c.digest(source)
          and all(note[k]==item[k] for k in ('expected','observed')) and c.digest(path)==seal,
          'Expiration ou preuve G07 différente')
    c.closed()
    return result,summary['run']


def previous(ctx,c,tmp):
    a,z = ctx.d.a,ctx.z
    path = ctx.b.sealed(c,a.STORE,'A75_C07R_*/E3/bilan.json',ctx.seal)
    work,summary = path.parent,c.read(path)
    result,first = prior(ctx,c,tmp,summary['previous'])
    plan,rows,raw,log,_ = archive(ctx,c,work,summary,result,slowed=True)
    marks = log['signals']
    item = summary['items']['C07']
    check(summary['run']!=first and item['status']=='remaining' and item['limit']=='Dernier signal manquant • stop'
          and 'stop' not in marks and 'rest' not in marks, 'Autre résultat C07R')
    check(re.findall(r'^cancel rules applied: (\d+)$',raw,re.M)==['0','1','0']
          and 'NRO2 Live restored base' in raw and 'NRO2 restore failed' not in raw
          and c.digest(path)==ctx.seal,'Restauration C07R à contrôler')
    player = [r for r in rows if r['event']=='fighter' and r['data']['kind']==0
              and (r['client'],r['generation'])==(1,1)]
    states = {r['seq']:r['data']['status'] for r in player}
    check([states[marks[k]] for k in ('test','guard_on','release','smash','guard')]==[0,27,28,0,47]
          and rows[marks['guard']-1]['data']['motion']==z.SMASH, 'Garde témoin ou smash C07R différent')
    commands = [(r['tick'],r['data']['frame'],r['data']['command']) for r in rows if r['event']=='dispatch']
    check(len(commands)==2 and [(f,v) for _,f,v in commands]==[(8.,a.RATE),(33.,a.RATE)]
          and commands[1][0]-commands[0][0]==200,'Ralentissement C07R différent')
    follow = next((r for r in player if r['seq']>marks['guard'] and r['data']['motion']!=z.SMASH),None)
    check(follow and (follow['data']['status'],follow['data']['motion'])==(39,41277334910),
          'Autre mouvement après le smash C07R')
    c.closed()
    return result


def scenario(z,a,c):
    spec = z.scenario(a,c)
    turns, = spec['script']['sessions']
    del turns[1:]
    turns[0]['hold'] = 85
    hits = turns[0]['message']['rules']['hitbox_rules_scoped']
    # Donner plus de trois secondes pour la garde. Aucun changement de la fenêtre 15–32.
    for start,end,rate in [(8,32,SLOW),(33,33,1.)]:
        hits.append(dict(fighter_kind=0,costume_slots=[0],motion=z.SMASH,category=29,frame_end=end,
                         inject=dict(frame=start,command=a.RATE,args=[dict(t='n',v=rate)])))
    return spec


def sound():
    try:
        import winsound
        winsound.MessageBeep(-1)
    except (ImportError,RuntimeError,OSError):
        pass


def actions(z,a,trace,client,log):
    last = {}
    stage = 'setup'
    signals = log['signals']
    button = log['guard_button']
    until = time.monotonic()+70
    moving = False
    start = end = None
    rest = held = 0
    green = '#8bf5bb'
    while time.monotonic()<until:
        batch = trace.poll()
        for row in batch:
            check(row['event'] not in ('end','restored'), 'Fin de séance prématurée')
            if row['event']!='fighter' or (row['client'],row['generation'])!=(client.client,1):
                continue
            d = row['data']
            k = d['kind']
            check(k in (0,9) and d['costume']==0 and d['damage']==0, 'Mario et Luigi à 0 % requis')
            last[k] = d
            tick = row['tick']
            if tick>=trace.config['ticks']-300:
                return
            if k!=0 or len(last)!=2:
                continue
            status = d['status']
            far = abs(d['x']-last[9]['x'])>=45
            neutral = all(x['status']==0 and not x['air'] and abs(x['speed'])<.1 for x in last.values())
            rest = rest+1 if neutral and far else 0
            if stage=='setup':
                if not far and not moving:
                    a.show('Éloigne-toi de Luigi','Va à gauche puis arrête-toi. Attends le vert.')
                    moving = True
                if moving and far:
                    a.show('Arrête-toi ici','Relâche le stick. Attends le vert.')
                    moving = False
                if rest>=8:
                    a.show(f'1 • Garde {button} enfoncé',f'Sur place, appuie sur {button} seul jusqu’au signal.',green)
                    signals['test'] = row['seq']
                    stage = 'button'
            elif stage=='button':
                if status==27:
                    signals.setdefault('guard_on',row['seq'])
                held = held+1 if status==28 else 0
                if held>=3 and 'guard_on' in signals:
                    a.show(f'Relâche {button}','Bouclier détecté. Attends le signal du smash.')
                    signals['release'] = row['seq']
                    stage = 'neutral'
                elif status==28 and 'guard_on' not in signals:
                    a.show('Relâche le bouclier','Début de garde manquant. Relâche tout et attends.')
                    return
                elif status not in (27,28) and 'guard_on' in signals:
                    signals.pop('guard_on')
                    a.show(f'1 • Garde {button} enfoncé','Maintiens le bouclier sur place jusqu’au signal de relâchement.',green)
            elif stage=='neutral' and rest>=25:
                a.show('2 • Smash à droite',f'Lâche aussitôt A et le stick. Dès le ralenti, appuie sur {button}.',green)
                signals['smash'] = row['seq']
                stage = 'attack'
            elif stage=='attack' and status==47 and d['motion']==z.SMASH:
                start = tick
                signals['guard'] = row['seq']
                a.show(f'3 • {button} SEUL',f'Lâche A et le stick. Garde {button} enfoncé jusqu’au signal.',green)
                sound()
                stage = 'guard'
            elif stage=='guard':
                if status in (27,28):
                    signals['stop'] = row['seq']
                    a.show(f'Relâche {button}','Bouclier détecté. Ne refais pas le coup. Laisse Mario au repos.')
                    stage = 'done'
                else:
                    if end is None and d['motion']!=z.SMASH:
                        end = tick
                    if tick-start>300 or (end is not None and tick-end>=45):
                        a.show('Relâche tout','Garde non détectée. Ne refais pas le coup. Je garde les relevés.')
                        return
            elif stage=='done' and rest>=30:
                signals['rest'] = row['seq']
                return
        try:
            head,body = client.status(min(until,time.monotonic()+.1))
            if head=='Nro2Live':
                check(body['state']['active']==1 and body['attack_conflicts']==[z.CONFLICT],
                      'Le projet actif a changé')
        except TimeoutError:
            pass


def guide(z,a,c,p,out,trace,sd,button):
    plan = trace.plan
    log = dict(run=plan['config']['run'],sent=[],complete=False,expected=z.expected(),signals={},guard_button=button)
    class Client(p.Client):
        def status(self, deadline):
            head,body = super().status(deadline)
            if head=='Nro2Live' and body['state']['active']==1:
                check(body['attack_conflicts']==[z.CONFLICT], 'Autre conflit ou règle inattendue')
                log['conflict'] = body['attack_conflicts'][0]
            return head,body

    a.show('Préparation','Reste loin de Luigi. Ne touche à rien avant le vert.')
    start = time.monotonic()
    try:
        with socket.create_connection(('127.0.0.1',a.port_of(sd)), timeout=5) as conn:
            client = Client(conn,plan['registered'])
            client.confirm(0,'installed',0)
            step, = next(p.steps(plan))
            send = time.monotonic()
            item = dict(client=client.client,generation=1,message=p.fingerprint(step['message']),
                        sent_ms=round(1000*(send-start),3))
            log['sent'].append(item)
            client.send(generation=1,**step['message'])
            active = client.confirm(1,'partial',0)
            item.update(active=active,result='partial',ms=round(1000*(time.monotonic()-send),3))
            check(log.get('conflict')==z.CONFLICT,'Conflit de Kirby non confirmé')
            trace.first_control(client,active)
            check(trace.logger.thread.is_alive(), 'Journal Skyline déconnecté')
            actions(z,a,trace,client,log)
        log['complete'] = True
        a.show('Relâche tout','Ne refais pas le coup. Laisse tourner sans pause jusqu’au signal de fermeture.')
    finally:
        c.write_new(out/'client.json',log)



def verify(z,a,rows,raw,log):
    marks = log['signals']
    order = ['test','guard_on','release','smash','guard','stop','rest']
    for name in order:
        check(name in marks,'Dernier signal manquant • '+name)
    seq = [marks[k] for k in order]
    check(seq==sorted(set(seq)) and 0<seq[0] and seq[-1]<len(rows),'Signaux incohérents')
    actor = rows[seq[0]-1]['data']
    for n in seq:
        r = rows[n-1]
        d = r['data']
        check(r['event']=='fighter' and (r['client'],r['generation'])==(log['sent'][0]['client'],1)
              and (d['object'],d['serial'],d['kind'],d['costume'])==(actor['object'],actor['serial'],0,0),
              'Mario ou projet différent pendant la séquence')
    check([rows[n-1]['data']['status'] for n in seq]==[0,27,28,0,47,27,0],
          'Garde témoin, smash ou retour au repos à vérifier')
    check(rows[marks['guard']-1]['data']['motion']==z.SMASH and abs(rows[seq[-1]-1]['data']['rate']-1)<.001,
          'Mouvement ou vitesse au repos à vérifier')
    # Une garde au repos ou une garde après la fin naturelle du smash ne suffit jamais.
    player = [r for r in rows if r['event']=='fighter' and r['data']['kind']==0]
    before = [r['data']['status'] for r in player if marks['guard_on']<=r['seq']<=marks['release']]
    check(before[-3:]==[28,28,28] and set(before)=={27,28},'Garde témoin non maintenue')
    swings = [r for r in player if r['data']['motion']==z.SMASH and r['data']['status']==47]
    check(swings and swings[0]['seq']==marks['guard'] and swings[-1]['seq']<marks['stop']
          and all(r['data']['serial']==actor['serial'] for r in swings)
          and all(y['tick']==x['tick']+1 for x,y in zip(swings,swings[1:])),
          'Smash incomplet ou autre tentative')
    cmd, = [r for r in rows if r['event']=='dispatch']
    d = cmd['data']
    check((cmd['client'],cmd['generation'])==(log['sent'][0]['client'],1)
          and (d['object'],d['kind'],d['motion'],d['costume'])==(actor['object'],0,z.SMASH,0)
          and (d['category'],d['command'])==(29,a.RATE) and abs(d['frame']-8)<.001,
          'Ralentissement attendu à la frame 8')
    slow = [r for r in swings if r['tick']>=cmd['tick']]
    check(len(slow)>=48 and slow[0]['tick']==cmd['tick'] and slow[0]['seq']>cmd['seq']
          and all(abs(r['data']['rate']-SLOW)<.001 and abs(r['data']['frame']-8-i*SLOW)<.01
                  for i,r in enumerate(slow)), 'Progression au ralenti non établie')
    check(re.findall(r'^cancel rules applied: (\d+)$',raw,re.M)==['0','1','0']
          and 'NRO2 Live timeout or oversized frame' not in raw
          and 'NRO2 Live restored base' in raw and 'NRO2 restore failed' not in raw
          and [(r['event'],r['data']['partial']) for r in rows if r['event'] in
               ('installed','refused','restored','superseded')]==[('installed',True),('restored',False)],
          'Installation ou restauration de la règle à vérifier')
    return z.conflict(rows,raw,log)


def report(ctx,c,work,spec,wanted,code):
    z,a,t = ctx.z,ctx.d.a,ctx.t
    out = work/'pilot'
    plan,rows = c.verify(out,t.BUILD)
    a.check_recording(plan,rows)
    raw = c.plain(out/'diag.txt').read_text('utf-8-sig')
    a.check_boot(c,work)
    check(ctx.m.THIRD_PARTY<=ctx.b.plugins(c,work) and plan['before']==wanted
          and plan['mode']=='live' and plan['registered']==spec['registered']
          and plan['script']==spec['script'] and plan['partial'] is True
          and all(plan['config'][k]==v for k,v in spec['filter'].items())
          and c.read(c.plain(work/'scenario.json'))==spec
          and a.a6_boot(raw,c.read(work/'attendu.json'))=='BA'
          and c.digest(work/'priorite.json')==wanted[c.PRIORITIES.as_posix()]
          and 'NRO2 late package refused' not in raw, 'Profil, ordre ou installation à contrôler')
    source = work/'pilote.json'
    shutil.copyfile(c.plain(out/'client.json'),source)
    log = c.read(source)
    z.details(a,rows,raw)
    a.record('Signaux • '+str(log['signals']))
    a.record('Règles d’annulation • '+str(re.findall(r'^cancel rules applied: (\d+)$',raw,re.M)))
    rates = [(r['tick'],r['data']['frame'],r['data']['command']) for r in rows if r['event']=='dispatch']
    a.record('Commandes • '+str(rates[:6]))
    if 'guard' in log['signals']:
        start = log['signals']['guard']
        player = [r for r in rows if r['event']=='fighter' and r['seq']>=start and r['data']['kind']==0]
        after = next((r for r in player if r['data']['motion']!=z.SMASH),None)
        if after:
            data = after['data']
            names = {38020175097:'entrée en garde',24412033996:'garde',41277334910:'jab'}
            label = names.get(data['motion'],str(data['motion']))
            a.record(f"Après le smash • {label} • statut {data['status']} • relevé {after['seq']}")
    item = dict(name='Live et plusieurs mods',status='remaining')
    try:
        observation = verify(z,a,rows,raw,log)
        ctx.witness.specific(work,'C07',[source],['pilot'],[(plan,rows)],t.BUILD)
    except (ValueError,TypeError,KeyError,IndexError) as err:
        item['limit'] = str(err)
        a.record('C07 • À vérifier • '+str(err))
    else:
        a.record('C07 • '+observation)
        note = work/'C07-note.json'
        target = 'Trait de Mario et transition native du smash au bouclier pendant le conflit sur Kirby'
        c.write_new(note,dict(id='C07',build=t.BUILD,outcome='confirmed',expected=target,observed=observation,
                    source=source.name,source_sha256=c.digest(source),witness='Journal V75 et pilote C07'))
        item.update(status='verified',expected=target,observed=observation,runs=['pilot'],
                    evidence=[dict(file=note.name,sha256=c.digest(note))],
                    limit='Smash ralenti de Mario au sol sans contact.'+
                          (' Sortie BSD anormale après capture.' if code else ''))
    c.write_new(work/'bilan.json',dict(build=t.BUILD,previous=ctx.seal,items={'C07':item},run=plan['config']['run'],
                finish=c.digest(out/'finish.json'),restoration=c.digest(work/'restored.json'),
                console=c.digest(work/'console-ryujinx.log'),exit=code))
    a.record('Empreinte du bilan • '+c.digest(work/'bilan.json'))
    done = item['status']=='verified'
    a.show('C07 • Bouclier vérifié' if done else 'C07 • Archives conservées',
           'Copie restaurée. '+('Sortie BSD anormale après capture. ' if code else '')+
           'Envoie le bilan sans relancer.', '#8bf5bb' if done and not code else '#ffc891')



def run(c,p,root,ctx):
    a,t = ctx.d.a,ctx.t
    check(root.parent==a.STORE and a.REV==ctx.e.BEFORE and ctx.d.c1.a is a,'Autre lecteur ou dossier')
    c.closed()
    check(ctx.stage=='C07B' and root.name.startswith('A75_C07B_') and ctx.button in ('R','L','ZR','ZL'),
          'Dossier ou bouton inattendu')
    check(not any(a.STORE.glob('A75_C07B_*/E3/intent.json')),'Un essai existe déjà. Aucun rejeu automatique.')
    ctx.witness = t.module(t.BUILD,'tests/nro3/validation/witnesses.py',t.WITNESS_SHA)
    a.show('C07 • Relecture des archives','Garde les applications fermées. Aucune reprise de G07.')
    record = a.record
    try:
        a.record = lambda line: None
        with TemporaryDirectory() as temp,redirect_stdout(io.StringIO()):
            info,live,stock,wanted,history = previous(ctx,c,Path(temp))
    finally:
        a.record = record
    a.record('C22 et G07 relus. Deux C07 non concluants conservés, sorties anormales après capture.')
    a.record('C07R • Bouclier au repos, smash ralenti puis jab. Garde pendant le smash à vérifier.')
    a.record('Sauvegardes, restaurations et inventaires vérifiés. Aucun rejeu du silence réseau.')
    z = ctx.z
    a.REV,a.STAGE = t.BUILD,'A6'
    sd,before = info['sd'],info['before']
    exe = t.ensure_setup(a,c,info,root)
    settings = dict(sd=str(sd),before=before,candidate=c.digest(live))
    check(settings['candidate']==wanted[c.LIVE.as_posix()],'Live différent de C22')
    config = a.a6_expected(c,3,stock,[])
    t.forecast(a,c,stock,config,before,wanted)
    spec = scenario(z,a,c)
    work = c.plain(root/'E3')
    work.mkdir()
    original = c.plain(a.REPO/'tests/validation_projects/vanilla/modproject.json')
    check(c.read(original)['fighters']=={},'Projet de référence non vide')
    shutil.copyfile(original,work/'modproject.json')
    diag = c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic précédent modifié')
    c.write_new(work/'attendu.json',config)
    c.write_new(work/'scenario.json',spec)
    c.write_new(work/'controle.json',dict(expected=z.expected(),conflict=z.CONFLICT,previous=ctx.seal))
    a.show('C07 • Une reprise','Laisse Visionary fermé. La copie démarre automatiquement.')
    try:
        staged = a.a6_install(c,work,sd,settings,stock,live,config)
        check(staged==wanted,'Inventaire de la copie différent de C22')
        plan,select = a.a6_prepare(c,work,sd,config,staged)
        code = a.capture_live(c,p,work,sd,exe,plan,
            lambda c,p,out,trace,sd:guide(z,a,c,p,out,trace,sd,ctx.button),SETUP,select=select) & 0xFFFFFFFF
    finally:
        if c.plain(work/'intent.json').exists():
            a.a6_restore(c,work,sd,settings)
            ctx.b.original_files(a,c,info,work)
        check(c.inventory(info['source'])==before==c.inventory(sd) and not c.plain(sd/c.ARM).exists(),
              'Restauration ou fin de mesure à vérifier')
        a.record('Copie restaurée et vérifiée. Inventaire de la source inchangé.')
    c.write_new(work/'sortie.json',dict(exit=code))
    check(code in (0,0xC0000374),'Sortie BSD à examiner')
    report(ctx,c,work,spec,wanted,code)


def main(seal,button):
    check(os.name=='nt' and sys.version_info>=(3,10) and re.fullmatch('[a-f0-9]{64}',seal)
          and button in ('R','L','ZR','ZL'),'Windows, Python 3.10+, empreinte de C07R et bouton nécessaires')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
          'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    print('C07 • laisse Visionary et Ryujinx fermés. Vérification des lecteurs…',flush=True)
    z = reader()
    t = z.reader()
    e = t.module(t.EXPORTS,'scripts/bsd_exports.py',t.EXPORT_SHA)
    m = e.reader()
    b = m.reader('bsd_bilan.py')
    with TemporaryDirectory() as temp:
        h,d = b.readers(Path(temp))
        ctx = types.SimpleNamespace(stage='C07B',title='C07 • Mario',button=button,z=z,t=t,e=e,m=m,b=b,h=h,d=d,seal=seal)
        d.c1.run = run
        d.c1.main(ctx)


if __name__=='__main__':
    main(*sys.argv[1:])
