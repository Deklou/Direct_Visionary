"""C07 et G07 sur la copie BSD après contrôle des deux lancements C22."""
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
import struct
import sys
import time
import types


BASE = '8580990c18da51e4b717b3425035cb8b1d53a46f'
DIGEST = '5a622133ff794992a2bd3ecef2de903bae1d56e270ec709940de042fd5a40b0a'
SMASH, GUARD_ON = 49267883474, 38020175097
FIELD, VALUE = 'air_speed_x_stable', 1.125
CONFLICT = dict(fighter_kind=6, ids=[0], motion=52517807511, reason='ambiguous', slots=[0])
SETUP = ('Mario J1 et Luigi CPU immobile, premiers costumes, à 0 %. Terrain d’entraînement à 1x. '
         'Reste loin de Luigi, menu fermé. Attends le vert.')
ACTION = 'Fais un smash bref à droite. Relâche le stick et maintiens aussitôt le bouclier jusqu’au signal.'


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{BASE}/scripts/bsd_c22.py'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    check(sha256(raw).hexdigest()==DIGEST, 'Lecteur C22 différent')
    mod = types.ModuleType('bsd_c22')
    exec(compile(raw,'bsd_c22.py','exec'),vars(mod))
    return mod


def reread(t, e, m, b, h, d, c, witness, seal, tmp):
    a = d.a
    c.closed()
    path = b.sealed(c,a.STORE,'A75_C22_*/bilan.json',seal)
    root, summary = path.parent, c.read(path)
    scope, item = c.plain(root/'revue.json'), c.plain(root/'C22.json')
    names = ['C22-1','C22-2']
    check(summary['build'] == t.BUILD == e.AFTER and summary['scope'] == c.digest(scope)
          and summary['entry'] == c.digest(item) and len(summary['results']) == 2,
          'Version, périmètre ou bilan C22 différent')
    history, record = c.read(scope), c.read(item)
    check(record['status'] == 'verified' and record['runs'] == names and len(record['evidence']) == 2,
          'Deux preuves C22 distinctes attendues')
    info,live,stock,wanted,reviewed = t.review(e,m,b,h,d,c,history['exports'])
    check(reviewed == history and a.REV == e.BEFORE and c.digest(live) == wanted[c.LIVE.as_posix()],
          'Historique ou Live de C22 différent')
    settings = dict(sd=str(info['sd']),before=info['before'],candidate=c.digest(live))
    sources, consoles, trials, reports, warnings = [], [], [], [], []
    seen = set(history['retained'])
    old, label = a.REV, a.a6_label
    try:
        a.REV = t.BUILD
        spec = a.a6_spec(c,a.STORE/'A75_Premier')
        for n,name in enumerate(names,1):
            ref = summary['results'][n-1]
            work = c.plain(root.with_name(root.name+'_'+str(n))/'E3')
            measures = c.plain(work/'mesures.json')
            check(ref['work'] == work.relative_to(a.STORE).as_posix()
                  and ref['sha'] == c.digest(measures) and ref['run'] not in seen,
                  'Dossier, mesures ou identifiant C22 différent')
            seen.add(ref['run'])
            b.original_files(a,c,info,work)
            expected = a.a6_expected(c,3,stock,reports)
            t.forecast(a,c,stock,expected,info['before'],wanted)
            files = {key:a.contents(c,work/key) for key,_ in a.a6_items(c,3)}
            check(c.read(c.plain(work/'intent.json'))['build'] == t.BUILD
                  and files['live.nro'] == {'.':settings['candidate']}
                  and c.read(c.plain(work/'installation.json')) ==
                  dict(index=3,files=files,live=settings['candidate'],sd=settings['sd']),
                  'Installation archivée de C22 différente')
            a.a6_label = lambda index: name
            report = a.a6_review(c,work,expected,spec,settings,reports)
            pilot, saved = c.plain(work/'pilot'), c.plain(root/name)
            check(a.contents(c,saved) == a.contents(c,pilot) | {'priorite.json':c.digest(work/'priorite.json')},
                  'Archive C22 différente du relevé initial')
            plan, rows = c.verify(saved,t.BUILD)
            source = c.plain(root/(name+'-client.json'))
            note = c.plain(root/(name+'-note.json'))
            detail = c.read(note)
            check(record['evidence'][n-1] == dict(file=note.name,sha256=c.digest(note))
                  and detail['id'] == 'C22' and detail['build'] == t.BUILD and detail['outcome'] == 'confirmed'
                  and detail['source'] == source.name and detail['source_sha256'] == c.digest(source)
                  == c.digest(saved/'client.json') and all(detail[k] == record[k] for k in ('expected','observed')),
                  'Justificatif C22 différent')
            log = c.read(source)
            entry, = log['sent']
            check(ref['run'] == report['run'] == plan['config']['run'] == log['run']
                  and plan['before'] == wanted and plan['mode'] == 'live'
                  and log['priority'] == t.selection(a,c,plan,entry,rows)
                  and report['deltas'] == [t.EXPECTED[report['jump']]] and report['order'] == 'BA'
                  and sum(r['event']=='restored' for r in rows) == 1, 'Priorité ou retour à la base C22 différent')
            t.single_hit(rows,log['priority'])
            code = c.read(c.plain(work/'sortie.json'))['exit']
            console = c.plain(work/'console-ryujinx.log')
            check(type(code) is int and code in (0,0xC0000374) and m.THIRD_PARTY <= b.plugins(c,work)
                  and c.read(measures) == dict(report=report,exit_code=code,finish=c.digest(pilot/'finish.json'),
                      restoration=c.digest(work/'restored.json'),console=c.digest(console)),
                  'Mesures, restauration ou sortie C22 différentes')
            if code:
                warnings.append(n)
            copy = c.plain(tmp/(name+'.log'))
            with console.open('rb') as src, copy.open('xb') as dst:
                shutil.copyfileobj(src,dst)
            check(c.digest(copy) == c.digest(console), 'Copie temporaire du journal C22 différente')
            reports.append(report)
            trials.append((plan,rows))
            sources.append(source)
            consoles.append(copy)
    finally:
        a.REV, a.a6_label = old, label
    witness.specific(root,'C22',sources,names,trials,t.BUILD)
    witness.specific(tmp,'C24',consoles,names,trials,t.BUILD)
    check(warnings == summary['abnormal'] and c.digest(path) == seal and
          all(reports[0][k] == reports[1][k] for k in ('jump','deltas','order','rates','masks')),
          'Résultats des deux démarrages C22 incohérents')
    c.closed()
    return info,live,stock,wanted,history


def marth(c, home):
    root = home / 'Desktop/fighter/marth'
    motion = root / 'motion/body/c00'

    def inspect_file(path, tag):
        path = c.plain(path)
        if not path.is_file():
            return 'absent'
        size = path.stat().st_size
        if not 32 <= size <= 64 * 2**20:
            return 'taille inattendue'
        with path.open('rb') as stream:
            header = stream.read(24)
        if header[:4] != b'HBSS' or header[16:20] != tag:
            return 'en-tête à vérifier'
        return f'{size} o, en-tête reconnu, SHA-256 {c.digest(path)[:12]}…'

    try:
        folder = c.plain(motion)
        matches = [p for p in folder.iterdir() if p.suffix.lower() == '.nuanmb'
                   and 'attackdash' in re.sub('[^a-z0-9]', '', p.stem.lower())] if folder.is_dir() else []
        attack = inspect_file(matches[0], b'MINA') if len(matches)==1 else f'{len(matches)} candidat(s)'
        index = 'présent' if c.plain(motion/'motion_list.bin').is_file() else 'absent'
        print(f'C01 • Marth c00 • attack_dash {attack} • motion_list.bin {index}')
    except (OSError, ValueError):
        print('C01 • Animation de Marth non vérifiable')
    try:
        skeleton = inspect_file(root/'model/body/c00/model.nusktb', b'LEKS')
        print(f'C01 • Squelette {skeleton} • poses et version du jeu à vérifier')
    except (OSError, ValueError):
        print('C01 • Squelette de Marth non vérifiable')


def expected():
    bits, = struct.unpack('<I',struct.pack('<f',VALUE))
    return dict(trait=['mario',FIELD,f'Float({bits})'],cancel=[0,SMASH,'Shield',27])


def scenario(a,c):
    empty = a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
    check(a.KIRBY==CONFLICT['fighter_kind'] and a.NAIR==CONFLICT['motion'],'Autre attaque A6')
    # Fenêtre qui recouvre celle d’A6 sans être identique. Ce groupe doit être
    # écarté par le Live, indépendamment des deux opérations concernant Mario.
    original, = a.a6_inputs()[0]['A']['hitbox_rules_scoped']
    check(original['frame_start']==8.5 and original['hitbox_id']==0, 'Autre zone de Kirby')
    hit = dict(original,frame_start=8.25,overrides=dict(original['overrides'],damage=5.0))
    cancel = dict(fighter='mario',motion=SMASH,enabled=True,target='shield',condition='anytime',
                  start_frame=15,end_frame=32,sync_combo=False,costume_slots=[0])
    trait = dict(fighter='mario',fields={FIELD:{'Float':VALUE}})
    base = dict(empty,trait_rules=[trait])
    first = dict(base,hitbox_rules_scoped=[hit],cancel_rules_scoped=[cancel])
    steps = [dict(message=dict(rules=rules,partial_attacks_v1=True),expect=result,hold=seconds)
             for rules,result,seconds in [(first,'partial',36),(base,'installed',40)]]
    return dict(filter=dict(kind=0,motion=SMASH,bones=[],ticks=5400,stride=1),
                registered=[a.A6_IDS[k] for k in 'BA'],partial=True,
                script=dict(repeat=1,sessions=[steps]))


def wait_action(a,trace,client):
    # Le panneau cesse de demander le bouclier dès que le changement est visible.
    deadline = time.monotonic()+36
    ready = moving = False
    last = {}
    seen = None
    while time.monotonic()<deadline:
        batch = trace.poll()
        for row in batch:
            check(row['event'] not in ('restored','end'), 'Mesure terminée avant la coupure')
            if row['event']!='fighter' or (row['client'],row['generation'])!=(client.client,1):
                continue
            d = row['data']
            k = d['kind']
            check(k in (0,9) and d['costume']==0 and not d['damage'], 'Mario et Luigi à 0 % requis')
            last[k] = d
            if ready and k==0:
                if d['motion']==SMASH and d['status']==47 and seen is None:
                    seen = row['tick']
                if seen is not None and (d['motion']!=SMASH or row['tick']-seen > 55):
                    return
        if not ready and len(last)==2:
            if abs(last[0]['x']-last[9]['x'])<45:
                if not moving:
                    a.show('Éloigne-toi de Luigi','Va à gauche, puis arrête-toi. Attends le vert.')
                    moving = True
            elif all(d['status']==0 and not d['air'] for d in last.values()):
                a.show('À toi • Mario',ACTION,'#8bf5bb')
                ready = True
            elif moving:
                a.show('Arrête-toi ici','Relâche le stick et attends le vert.')
                moving = False
        try:
            head,body = client.status(min(deadline,time.monotonic()+.1))
            if head=='Nro2Live':
                check(body['state']['active']==1, 'Publication différente pendant le smash')
        except TimeoutError:
            pass
    a.record('C07 • Geste incomplet. Passage au contrôle indépendant de la coupure.')


def idle(a,trace,client,sock):
    # Dernière demande de statut, puis lecture brute seulement. Client.status()
    # émettrait des requêtes de maintien pendant cette fenêtre.
    time.sleep(.35)
    client.send(status_v1=True)
    start = client.last
    received = 0
    eof = False
    while time.monotonic()-start<40:
        check(trace.process.poll() is None,'Fermeture de la copie pendant la mesure')
        try:
            data = sock.recv(65536)
        except socket.timeout:
            continue
        except ConnectionResetError:
            break
        if not data:
            eof = True
            break
        received += len(data)
    elapsed = round(1000*(time.monotonic()-start),3)
    a.record(f'Silence • {elapsed} ms • fin du flux reçue {eof} • {received} octets lus.')
    # Laisser le serveur terminer son retour au jeu avant la fermeture locale.
    result = dict(client=client.client,elapsed_ms=elapsed,open_until_eof=eof,
                  bytes_sent=0,bytes_read=received,installed=None,restored=None)
    until = time.monotonic()+6
    while time.monotonic()<until:
        batch = trace.poll()
        for i,row in enumerate(batch):
            if row['event']=='installed' and (row['client'],row['generation'])==(client.client,2):
                result['installed'] = row['seq']
            if row['event']=='restored':
                result['restored'] = row['seq']
                trace.pending = batch[i:]
                return result
            check(row['event']!='end','Capture terminée pendant la coupure')
        time.sleep(.12)
    return result


def guide(a,c,p,out,trace,sd):
    plan = trace.plan
    log = dict(run=plan['config']['run'],sent=[],complete=False,expected=expected())
    class Client(p.Client):
        def status(self, deadline):
            header,body = super().status(deadline)
            if header=='Nro2Live' and body['state']['active']==body['state']['requested']==1:
                check(body['attack_conflicts']==[CONFLICT],'Le conflit attendu sur Kirby est absent')
                log['conflict'] = body['attack_conflicts'][0]
            return header,body

    a.show('C07 • Préparation','Reste loin de Luigi et attends le vert.')
    start = time.monotonic()
    try:
        with socket.create_connection(('127.0.0.1',a.port_of(sd)), timeout=5) as conn:
            client = Client(conn,plan['registered'])
            active = client.confirm(0,'installed',0)
            for n,step in enumerate(next(p.steps(plan)),1):
                send = time.monotonic()
                item = dict(client=client.client,generation=n,message=p.fingerprint(step['message']),
                            sent_ms=round(1000*(send-start),3))
                log['sent'].append(item)
                client.send(generation=n,**step['message'])
                active = client.confirm(n,step['expect'],active)
                item.update(active=active,result=step['expect'],ms=round(1000*(time.monotonic()-send),3))
                if n==1:
                    check(log.get('conflict')==CONFLICT,'Conflit non confirmé')
                    trace.first_control(client,active)
                    check(trace.logger.thread.is_alive(), 'Journal Skyline déconnecté')
                    wait_action(a,trace,client)
                    a.show('Relâche tout','Ne refais pas le coup. Laisse Mario au repos, sans pause.')
                    time.sleep(1.0)
                else:
                    a.show('G07 • Silence du Live','Laisse tourner sans toucher aux commandes pendant la coupure automatique.')
                    log['idle'] = idle(a,trace,client,conn)
        log['complete'] = True
        a.show('Fin du contrôle','Reste en entraînement, sans pause. Attends la fin de la capture.')
    finally:
        c.write_new(out/'client.json',log)



def conflict(rows,raw,log):
    check(log['expected']==expected() and log['conflict']==CONFLICT, 'Attentes C07 différentes')
    ident = log['sent'][0]['client']
    prefix = f'NRO3 Live partial {ident}/1 · first conflict '
    matches = [json.loads(s[len(prefix):]) for s in raw.splitlines() if s.startswith(prefix)]
    check(matches==[CONFLICT], 'Conflit de Kirby différent du statut annoncé')
    lines = [s for s in raw.splitlines() if s.startswith('CANCEL target=Shield ') and ' native=true ' in s]
    check(len(lines)==1, 'Décision native de bouclier absente ou répétée')
    fields = dict(re.findall(r'(\w+)=([^ ]+)',lines[0]))
    check(int(fields['kind'])==0 and int(fields['motion'],0)==SMASH and int(fields['status'])==47
          and int(fields['after'])==27 and fields['air']=='false'
          and 15 <= float(fields['frame']) <= 32 and fields['granted']=='true',
          'Accord natif pendant le smash à vérifier')
    fighters = [r for r in rows if r['event']=='fighter' and (r['client'],r['generation'])==(ident,1)]
    check({(r['data']['kind'],r['data']['costume']) for r in fighters}=={(0,0),(9,0)}
          and all(r['data']['damage']==0 for r in fighters),'Combattants ou contact inattendus')
    player = [r for r in fighters if r['data']['kind']==0]
    for prev,next_row in zip(player,player[1:]):
        x,y = prev['data'],next_row['data']
        if (x['motion'],x['status'],y['motion'],y['status'])!=(SMASH,47,GUARD_ON,27):
            continue
        if (x['object'],x['serial'])!=(y['object'],y['serial']) or next_row['tick']!=prev['tick']+1:
            continue
        if abs(x['frame']-float(fields['frame'])) <= 1.01:
            return f"Mario du smash au bouclier à la frame {fields['frame']}, trait écrit et conflit isolé."
    raise ValueError('Passage du smash au bouclier non observé sur le même Mario')


def silence(rows,raw,log):
    info = log['idle']
    changes = [r for r in rows if r['event'] in ('installed','refused','restored','superseded')]
    check([(r['event'],r['data']['partial']) for r in changes]==
          [('installed',True),('installed',False),('restored',False)]
          and changes[1]['seq']==info['installed'] and changes[2]['seq']==info['restored']
          and changes[1]['generation']==2 and info['open_until_eof'] is True,
          'Expiration de la deuxième publication non confirmée')
    after = raw.split('NRO2 Live timeout or oversized frame')[-1]
    check('TRAITS table snapshot: matched=0/0 written=0 restored=1 back_to_base=0 changed_elsewhere=0 skipped=0'
          in after,'Restauration du trait après expiration à vérifier')
    return f"Socket ouverte sans envoi pendant {info['elapsed_ms']/1000:.3f} s, base et trait rétablis."


def details(a,rows,raw):
    lines = [s for s in raw.splitlines() if s.startswith(('TRAITS mario air_speed_x_stable ',
             'TRAITS table snapshot:', 'CANCEL target=Shield ', 'CANCEL blocked=', 'NRO3 Live partial ',
             'NRO2 Live timeout', 'NRO2 Live applied ', 'NRO2 Live restored base'))]
    for line in lines[-14:]:
        a.record(line[:240])
    changes = []
    for r in rows:
        if r['event']!='fighter' or r['data']['kind']!=0 or r['generation']!=1:
            continue
        d = r['data']
        state = d['status'],d['motion'],d['serial']
        if changes and changes[-1][0]==state:
            changes[-1][3] = round(d['frame'],3)
        else:
            changes.append([state,r['seq'],round(d['frame'],3),round(d['frame'],3)])
    a.record('Mario • (statut, mouvement, suivi), relevé, début, fin • '+str(changes[-10:]))


def report(ctx,c,work,spec,wanted,code):
    a,t = ctx.d.a,ctx.t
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
          and not any(s in raw for s in ('NRO2 restore failed','NRO2 late package refused')),
          'Profil, ordre ou installation à contrôler')
    source = work/'pilote.json'
    shutil.copyfile(c.plain(out/'client.json'),source)
    log = c.read(source)
    details(a,rows,raw)
    items = {}
    for key,name,observable,verify in [
        ('C07','Live et plusieurs mods','Trait de Mario et bouclier pendant un conflit sur Kirby',conflict),
        ('G07','Coupure franche et silencieuse','Expiration après 20 secondes sans envoyer de message',silence)]:
        try:
            ctx.witness.specific(work,key,[source],['pilot'],[(plan,rows)],t.BUILD)
            result = verify(rows,raw,log)
        except (ValueError,TypeError,KeyError,IndexError) as err:
            a.record(f'{key} • À vérifier • {err}')
            items[key] = dict(name=name,status='remaining',limit=str(err))
            continue
        a.record(f'{key} • '+result)
        note = work/(key+'-note.json')
        c.write_new(note,dict(id=key,build=t.BUILD,outcome='confirmed',expected=observable,observed=result,
                    source=source.name,source_sha256=c.digest(source),witness='Journal V75 et pilote '+key))
        items[key] = dict(name=name,status='verified',expected=observable,observed=result,
                          runs=['pilot'],evidence=[dict(file=note.name,sha256=c.digest(note))],
                          limit=('Cas Mario au sol, sans contact.' if key=='C07' else
                                 'Ici, expiration silencieuse. Coupure franche documentée séparément.')
                                + (' Sortie BSD anormale après capture.' if code else ''))
    c.write_new(work/'bilan.json',dict(build=t.BUILD,c22=ctx.seal,items=items,run=plan['config']['run'],
                finish=c.digest(out/'finish.json'),restoration=c.digest(work/'restored.json'),
                console=c.digest(work/'console-ryujinx.log'),exit=code))
    a.record('Empreinte du bilan • '+c.digest(work/'bilan.json'))
    done = all(x['status']=='verified' for x in items.values())
    title = 'Conflit et expiration vérifiés' if done else 'Contrôle partiel • archives conservées'
    a.show(title,'Copie restaurée. '+('Sortie BSD anormale après capture. ' if code else '')+
           'Envoie le bilan sans relancer.', '#8bf5bb' if done and not code else '#ffc891')


def run(c,p,root,ctx):
    a,t = ctx.d.a,ctx.t
    check(root.parent==a.STORE and a.REV==ctx.e.BEFORE and ctx.d.c1.a is a,'Autre lecteur ou dossier')
    c.closed()
    check(not any(a.STORE.glob('A75_C07_*/E3/intent.json')),'Un essai existe déjà. Aucun rejeu automatique.')
    ctx.witness = t.module(t.BUILD,'tests/nro3/validation/witnesses.py',t.WITNESS_SHA)
    a.show('C22 • Relecture des archives','Garde les applications fermées. Aucun coup de Kirby à refaire.')
    record = a.record
    try:
        a.record = lambda line: None
        with TemporaryDirectory() as temp,redirect_stdout(io.StringIO()):
            info,live,stock,wanted,history = reread(t,ctx.e,ctx.m,ctx.b,ctx.h,ctx.d,c,ctx.witness,ctx.seal,Path(temp))
    finally:
        a.record = record
    a.record('C22 • Deux priorités et restaurations relues. C24 • trois modules tiers démarrés sur les deux séances.')
    with redirect_stdout(io.StringIO()) as output:
        marth(c,Path.home())
    for line in output.getvalue().splitlines():
        a.record(line)
    a.REV,a.STAGE = t.BUILD,'A6'
    sd,before = info['sd'],info['before']
    exe = t.ensure_setup(a,c,info,root)
    settings = dict(sd=str(sd),before=before,candidate=c.digest(live))
    check(settings['candidate']==wanted[c.LIVE.as_posix()],'Live différent de C22')
    config = a.a6_expected(c,3,stock,[])
    t.forecast(a,c,stock,config,before,wanted)
    spec = scenario(a,c)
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
    c.write_new(work/'controle.json',dict(expected=expected(),conflict=CONFLICT,c22=ctx.seal))
    a.show('C07 et G07 • Un lancement','Laisse Visionary fermé. La copie démarre automatiquement.')
    try:
        staged = a.a6_install(c,work,sd,settings,stock,live,config)
        check(staged==wanted,'Inventaire de la copie différent de C22')
        plan,select = a.a6_prepare(c,work,sd,config,staged)
        code = a.capture_live(c,p,work,sd,exe,plan,
            lambda c,p,out,trace,sd:guide(a,c,p,out,trace,sd),SETUP,select=select) & 0xFFFFFFFF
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


def main(seal):
    check(os.name=='nt' and sys.version_info>=(3,10) and re.fullmatch('[a-f0-9]{64}',seal),
          'Windows, Python 3.10+ et empreinte de C22 nécessaires')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
          'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    print('C07 et G07 • laisse Visionary et Ryujinx fermés. Vérification des lecteurs…',flush=True)
    t = reader()
    e = t.module(t.EXPORTS,'scripts/bsd_exports.py',t.EXPORT_SHA)
    m = e.reader()
    b = m.reader('bsd_bilan.py')
    with TemporaryDirectory() as temp:
        h,d = b.readers(Path(temp))
        ctx = types.SimpleNamespace(stage='C07',title='C07 et G07 • Mario',t=t,e=e,m=m,b=b,h=h,d=d,seal=seal)
        d.c1.run = run
        d.c1.main(ctx)


if __name__=='__main__':
    main(*sys.argv[1:])
