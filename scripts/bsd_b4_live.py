"""Une seule prise Live. Comparaison locale aux deux témoins B4 autonomes."""
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
import traceback
import zlib

TOOLS = '6deebd9019666cb1caa1a200cce247e040882de6'
READER = '723b7ee957f22284008675f8918dd59b2d6d9317'
LIVE = 'd77bf5a82af16e277d98aabde9715260c557a504b1cd1ef2856e24cd4427676c'
BSD = Path('C:/Emulateurs/Ryujinx-1.1.1403-bsd-test-win-x64')
COPY = BSD.parent / 'Visionary75_A'
PINS = {
    'bsd.py': 'e214439c6018086ccb133eb96f45b55ea03ead17b84f74966c726950dd7aebe5',
    'bsd_b.py': 'ff5e10690bf6c4b9a5602e8f170047d84969199f7d61ca3d2162bb968d378767',
    'bsd_image.py': '8dec43fcd9d61a1ac8835caf568c085cb0b6efd306669fe77c068984b71f90a1',
    'campaign.py': '71b1eb1b1e76fd1ad9bbac38fac744086ead505e6575d2243025834c69a7b15f',
    'capture.py': '290994a13c77db8260bb8498938d8f0260652ef31317f6133db8fe3e9022ef65',
    'playback.py': '71bec211eb9f94c7d346a0026718272b61d52c8e03c0e00e6a5ac5dc7d109d47',
    'parity.py': '2caa6a28d44e56db35734113b40513686c448d8f64384de6834819ce177b00aa',
    'scenarios.py': '6cb02ebbb6e76c0154c7ea418ce05bc8eb176991ee08e2298eb153f2a5625747',
    'restoration.py': '962376d4479428cf922c33c051c52945dba5218b8e4b32a0662d6da2558552bf',
}


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def dependencies(folder):
    for name,pin in PINS.items():
        ref = TOOLS+'/scripts/' if name.startswith('bsd') else READER+'/tests/nro3/validation/'
        with urlopen('https://raw.githubusercontent.com/Deklou/Direct_Visionary/'+ref+name,timeout=30) as reply:
            raw = reply.read(300000)
        check(sha256(raw).hexdigest()==pin, 'Outil différent • '+name)
        (folder/name).write_bytes(raw)
    sys.path.insert(0,str(folder))


def unique(paths):
    found = list(paths)
    check(len(found)==1,'Archive B4 absente ou ambiguë')
    return found[0]


def verify_shot(c, b, work, mode, plan, rows):
    import parity
    record = c.read(c.plain(work/'gestes.json'))
    start,end = record['attempts'][0]
    key = tuple(record['key'])
    starts = [r['seq'] for r in rows if r['event']=='fighter' and
              (r['data']['kind'],r['data']['motion'],b.frame(r['data']))==(17,44385752901,8)]
    check(record['run']==plan['config']['run'] and len(record['attempts'])==1
          and key==((c.read(work/'pilot/client.json')['sent'][0]['client'],1)
                    if mode=='live' else (0,0))
          and starts==[start] and 0<start<end<=len(rows), 'Séance ou geste différent')
    charge = parity.charge_before(rows,start)
    parity.zelda(rows[start-1:end-1],8,charge)
    result, reason = b.observation(rows,'B4',key,[start,end],False)
    check(result is not None,reason)
    check(result['targets'][0]['charge']==charge and
          result['signature']['damage']==[[2.4,2.4,.96,6.0]], 'Charge ou dégâts différents')
    return result


def archives(a, b, c, seal):
    import parity
    def saved(name):
        work = c.plain(unique(p.parent for p in a.STORE.glob('A75_B_*/'+name+'/relecture.json')))
        return work,c.read(c.plain(work/'relecture.json'))
    fire,fa = saved('B4_standalone')
    magic,ma = saved('B4_temoin')
    live = c.plain(unique(p.parent for p in a.STORE.glob('A75_B_*/B4_live/conforme.json')
                          if c.load_plan(c.plain(p.parent/'pilot'))['config']['run']==fa['prior'][0]))
    chain = sha256()
    for path in (live/'scenario.json',live/'pilot/diag.txt',fire/'relecture.json',magic/'relecture.json'):
        check(c.plain(path).stat().st_size<=16000000,'Fichier inattendu')
        chain.update(path.read_bytes())
    check(chain.hexdigest()==seal and ma['fire_images']==fa['images'] and ma['build']==a.REV
          and ma['prior']==fa['prior']+[fa['run']] and fa['visual']==ma['visual']=='remaining',
          'Témoins, journal ou scénario B4 différents')
    script = c.read(live/'scenario.json')
    original = c.verify(live/'pilot',a.REV)
    plan = original[0]
    image = c.plain(live/'live.nro')
    project = c.plain(live/'pilot/modproject.json')
    check(plan['mode']=='live' and plan['registered']==[] and plan['config']['run']==fa['prior'][0]
          and plan['project']==ma['fire_project']==c.digest(project)
          and c.digest(image)==plan['before'][c.LIVE.as_posix()]==LIVE and
          image.read_bytes().count(('nro3-'+a.REV).encode())==1,'Projet ou Live historique différent')
    rules = script['script']['sessions'][0][0]['message']['rules']
    parity.zelda_rules(rules[b.H],8)
    check(script==b.scenario('B4','live',rules,rules[b.H],None) and script['script']==plan['script'],
          'Scénario différent du Live d’origine')
    verify_shot(c,b,live,'live',*original)
    for work,stamp,key in ((fire,fa,'fire_project'),(magic,ma,'project')):
        pair = c.verify(work/'pilot',a.REV)
        check(pair[0]['config']['run']==stamp['run'] and pair[0]['mode']=='standalone'
              and pair[0]['project']==ma[key] and c.LIVE.as_posix() not in pair[0]['before']
              and b.visual_stamp(c,work,stamp['run'],stamp['prior']).items()<=stamp.items()
              and len(b.checked_frames(c,work))==120,'Témoin visuel incomplet ou modifié')
        verify_shot(c,b,work,'standalone',*pair)
        b.check_publication(work)
    return live,fire,magic,plan,script


def isolation(a,c,live,plan):
    c.closed()
    c.ROOT = a.REPO
    sd = c.plain(COPY/'portable/sdcard')
    source,base,copy = a.isolated(c,sd)
    check((base,copy)==(BSD,COPY) and a.port_of(sd)==7878,'Cible BSD ou port différent')
    exe = c.plain(copy/'Ryujinx.exe')
    check(c.digest(exe)==c.digest(c.plain(base/'Ryujinx.exe'))==
          c.read(c.plain(a.STORE/'A75_Premier/copie.json'))['Ryujinx.exe'],'Exécutable BSD différent')
    before, initial = c.inventory(sd),c.inventory(source)
    journal = c.read(c.plain(live/'intent.json'))
    restored = c.read(c.plain(live/'restored.json'))
    check(str(sd)==journal['sd']==plan['sd'] and journal['build']==a.REV
          and before==journal['before']==restored['before']==restored['after']
          and restored['intent']==c.digest(live/'intent.json') and all(not os.path.lexists(c.plain(d/c.ARM))
          and not os.path.lexists(c.plain(d/c.PRIORITIES)) for d in (source,sd)),
          'Inventaire historique, priorité ou mesure en cours à vérifier')
    # Depuis la #76, le Live de la source diffère de celui de la copie.
    check(c.LIVE.as_posix() in initial and {**initial,c.LIVE.as_posix():before[c.LIVE.as_posix()]}==before,
          'Écart supplémentaire entre la source et la copie')
    left = {k:v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in a.targets(c))}
    check(plan['before']=={**left,c.LIVE.as_posix():LIVE}
          and {Path(k) for k in left if k.lower().endswith('.nro')}==
          {c.PLUGINS/n for n in ('libarcropolis.nro','libnro_hook.nro','libsmashline_plugin.nro')}
          and not any(Path(k).name.lower()=='runtime_rules.json' for k in left)
          and all(c.read(sd/rel/'runtime_rules.json')['rules']['game_version']=='13.0.5'
                  for rel in a.targets(c)[1:]),'Composition B4 ou version différente')
    return exe,sd,source,initial,left,dict(before=before,sd=str(sd),candidate=LIVE)


def wait_shot(a,b,trace,client,key,folder,camera):
    ready = False
    last = first = None
    deadline = time.monotonic()+80
    while time.monotonic()<deadline and trace.last_checkpoint<trace.config['ticks']-300:
        check(camera.poll() is None,'Fenêtre du jeu non capturée')
        for row in b.poll_game(trace,client):
            d = row['data']
            if row['event']!='fighter' or (d['kind'],d['costume'],d['motion'])!=(17,0,44385752901):
                continue
            if b.frame(d)==8 and first is None:
                check(ready and (row['client'],row['generation'])==key,'Smash avant le signal du Live')
                first = row['seq']
                a.show('Coup détecté','Relâche tout. Ne recommence pas.')
            if first and b.frame(d)>35:
                return [first,row['seq']]
        if first or ready or not (folder/'pret').is_file():
            continue
        ticks = b.stable_ticks(trace.rows,key)
        if not ticks:
            continue
        players = sorted(ticks[max(ticks)].values(),key=lambda d:d['kind'])
        if [(d['kind'],d['costume']) for d in players]!=[(15,0),(17,0)]:
            hint = ('Configuration','Zelda J1 et un seul Bowser CPU au repos, premiers costumes.')
        elif any(d['damage'] for d in players):
            hint = ('Retour à 0 %','Remets les dégâts à zéro. CPU sur Stop.')
        elif abs(players[0]['x']-players[1]['x'])>12.5:
            direction = 'droite' if players[0]['x']>players[1]['x'] else 'gauche'
            hint = ('Va contre Bowser','Marche à '+direction+' jusqu’à le toucher, puis relâche le stick.')
        elif any(d['air'] or d['attacks'] or d['stopped'] or abs(d['speed'])>.01
                 for t in ticks.values() for d in t.values()):
            hint = ('Arrête-toi ici','Lâche le stick et attends le vert.')
        else:
            ready = True
            hint = ('Un seul smash haut','Fais un smash haut bref. Relâche tout. Écoute le dernier impact.')
        if hint!=last:
            a.show(*hint,'#8bf5bb' if ready else '#a6cbff')
            last = hint
    raise TimeoutError('Geste incomplet. Ne relance rien.')


def live_port(process,port):
    check(port==7878,'Port Live différent du contrôle initial')
    tool = Path(os.environ['SystemRoot'])/'System32/netstat.exe'
    for _ in range(12):
        check(process.poll() is None,'La copie est déjà fermée')
        lines = subprocess.check_output([str(tool),'-ano','-p','TCP'],stdin=subprocess.DEVNULL,
                                       timeout=5,creationflags=subprocess.CREATE_NO_WINDOW)
        owners = {r[-1] for line in lines.decode('ascii','replace').splitlines() if
                  len(r:=line.split())==5 and r[0]=='TCP' and r[1] in ('0.0.0.0:7878','127.0.0.1:7878')
                  and r[2]=='0.0.0.0:0'}
        if owners:
            check(owners=={str(process.pid)},'Le Live ne correspond pas à la copie')
            return port
        time.sleep(.25)
    raise TimeoutError('Live absent sur la copie')


def guide(a,b,helper):
    def play(c,p,out,trace,sd):
        a.show('Contrôle du Live','Reste immobile. Garde la même taille de fenêtre.')
        log = dict(run=trace.config['run'],sent=[],complete=False)
        folder = c.plain(out.parent/'images')
        folder.mkdir()
        try:
            port = live_port(trace.process,a.port_of(sd))
            with socket.create_connection(('127.0.0.1',port),timeout=5) as sock:
                client = p.Client(sock,[],False)
                client.confirm(0,'installed',0)
                step, = next(p.steps(trace.plan))
                start = time.monotonic()
                client.send(generation=1,**step['message'])
                client.confirm(1,'installed',0)
                key = (client.client,1)
                log['sent'].append(dict(client=key[0],generation=1,active=1,message=p.fingerprint(step['message']),
                                        sent_ms=0.,result='installed',ms=round(1000*(time.monotonic()-start),3)))
                trace.first_control(client,1)
                a.show('Contrôle de la fenêtre','Ne redimensionne plus le jeu. Attends le vert.')
                with (folder/'capture.log').open('xb') as capture:
                    camera = subprocess.Popen([*helper,str(trace.process.pid),str(folder)],
                                              stdout=capture,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL)
                    try:
                        trial = wait_shot(a,b,trace,client,key,folder,camera)
                        (folder/'impact').touch(exist_ok=False)
                        a.show('Coup enregistré','Laisse tourner sans faire pause. Aucun autre coup à faire.')
                        c.write_new(out.parent/'gestes.json',dict(run=log['run'],key=key,attempts=[trial]))
                        log['complete'] = True
                    except BaseException:
                        (folder/'annuler').touch()
                        raise
                    finally:
                        # Le client ne doit pas expirer pendant l’écriture des PNG.
                        deadline = time.monotonic()+45
                        try:
                            while camera.poll() is None and time.monotonic()<deadline:
                                b.poll_game(trace,client)
                            check(camera.poll()==0,'Images indisponibles. Conserve le dossier.')
                        finally:
                            if camera.poll() is None:
                                (folder/'annuler').touch()
                                try:
                                    camera.wait(timeout=6)
                                except subprocess.TimeoutExpired:
                                    camera.terminate()
                                    camera.wait()
        finally:
            c.write_new(out/'client.json',log)
    return play


def indicators(path):
    # Le capteur écrit des PNG RGB sans filtre. Le repère temporel vient
    # du chiffre des unités du compteur, indépendamment de la couleur du coup.
    raw = path.read_bytes()
    check(raw[:8]==b'\x89PNG\r\n\x1a\n' and raw[12:16]==b'IHDR' and raw[24:29]==bytes((8,2,0,0,0))
          and raw[37:41]==b'IDAT','Format de capture différent')
    w,h = struct.unpack_from('>II',raw,16)
    check(150<=w<=970 and 90<=h<=660,'Dimensions à vérifier')
    line = 1+3*w
    n, = struct.unpack_from('>I',raw,33)
    dec = zlib.decompressobj()
    rgb = dec.decompress(raw[41:41+n],h*line+1)
    check(dec.eof and len(rgb)==h*line and not any(rgb[::line]),'Pixels incomplets ou filtrés')
    start = end = 0
    for y in (h//3,h//2,2*h//3):
        data = rgb[y*line+1:(y+1)*line]
        start += (len(data)-len(data.lstrip(b'\x00')))//3
        end += (len(data)-len(data.rstrip(b'\x00')))//3
    x0 = round(start/3)
    scale = (w-x0-round(end/3))/797
    cx = round(x0+scale*398)
    cy = round(h/2)
    left,right = max(0,cx-round(210*scale)),min(w,cx+round(210*scale))
    top,bottom = max(0,cy-round(94*scale)),min(h,cy+round(98*scale))
    orange = green = 0
    for y in range(top,bottom):
        values = rgb[y*line+1+3*left:y*line+1+3*right]
        for r,g,b in zip(values[::3],values[1::3],values[2::3]):
            if r>=245 and 100<=g<=190 and b<=35:
                orange += 1
            if r<=175 and g>=246 and b<190:
                green += 1
    digit = set()
    if (w,h)==(960,425):
        for y in range(102,121):
            for x in range(826,839):
                off = line*y+1+3*x
                if sum(rgb[off:off+3])<420:
                    digit.add((x,y))
    return (w,h),digit,orange,green


def scan(b,c,work):
    frames = b.checked_frames(c,work)
    details = [indicators(work/'images'/fr['image']) for fr in frames]
    check(len({d[0] for d in details})==1,'Taille de capture variable')
    return frames,details


def locate(data,templates):
    zero,six = templates
    candidates = []
    for i in range(2,len(data)-2):
        digits = [x[1] for x in data[i-2:i+3]]
        if (all(len(d^zero)<=5 and len(d^zero)<len(d^six) for d in digits[:2])
            and all(len(d^six)<=5 and len(d^six)<len(d^zero) for d in digits[2:])):
            candidates.append(i)
    return candidates[0] if len(candidates)==1 else None


def describe(frames,data,index):
    numbers = dict(size=data[0][0],count=len(frames),contact=index)
    if index is not None:
        t = frames[index]['pts']
        numbers['window'] = [[round((f['pts']-t)/10000,1),orange,green]
                             for f,(_,_,orange,green) in zip(frames,data)
                             if -550000<=f['pts']-t<=1480000]
        numbers['outside'] = max((q[2] for f,q in zip(frames,data)
                                  if not 0<=f['pts']-t<=1480000),default=0)
    return numbers


def references(b,c,fire,magic):
    first,second = scan(b,c,fire),scan(b,c,magic)
    digits = [first[1][n][1] for n in (75,76)]
    check(locate(first[1],digits)==76 and locate(second[1],digits)==72,
          'Dernier impact non retrouvé sur les deux témoins')
    views = []
    for work,(frames,data),n in ((fire,first,76),(magic,second,72)):
        rep = describe(frames,data,n)
        views.append((work,frames,rep))
    check([n[1] for n in views[0][2]['window'] if 20<n[0]<85]==[25,50]
          and not any(n[1] for n in views[1][2]['window']),'Mesures de référence différentes')
    return digits,views


def review_images(win,c,shots):
    """Laisser la personne comparer les images avant de nommer les deux témoins."""
    import secrets
    import tkinter as tk
    from tkinter import ttk
    order = [0,1,2] if secrets.randbelow(2) else [0,2,1]
    result = dict(visual=None,sound=None,order=order)
    box = tk.Toplevel(win)
    box.title('Zelda • dernier impact')
    try:
        box.attributes('-topmost',True)
        cw = min(536,(win.winfo_screenwidth()-70)//3)
        zoom = 2 if cw>=415 and win.winfo_screenheight()>=760 else 1
        ch = 198*zoom
        ref = shots[0][2]['contact']
        synced = ref is not None
        tagline = ('Compare les éclats sous la patte de Bowser. Tu peux avancer ou reculer les trois images.'
                   if synced else 'Repère automatique absent. Cherche le dernier impact avec le curseur du Live.')
        ttk.Label(box,text=tagline,wraplength=cw*3-20,padding=6).pack()
        strip = ttk.Frame(box)
        strip.pack()
        panels = []
        for i,title in enumerate(('Ton Live','A','B')):
            pane = ttk.Frame(strip)
            pane.grid(row=0,column=i,padx=3)
            lab = ttk.Label(pane,text=title)
            lab.pack()
            canvas = tk.Canvas(pane,width=cw,height=ch,bg='#111',highlightthickness=0)
            canvas.pack()
            panels.append((title,lab,canvas))
        def render(k):
            k = int(k)
            for i,(title,lab,cv) in enumerate(panels):
                work,frames,meta = shots[order[i]]
                n = meta['contact']
                if n is None:
                    pos = k
                else:
                    ms = k*1000/30 if synced else 2000/30
                    pos = min(range(len(frames)),key=lambda j:abs(frames[j]['pts']-frames[n]['pts']-ms*10000))
                shot = frames[pos]
                path = c.plain(work/'images'/shot['image'])
                check(c.digest(path)==shot['sha256'],'Image modifiée pendant la revue')
                src = tk.PhotoImage(master=box,file=str(path))
                cv.image = src.zoom(zoom,zoom) if zoom==2 else src
                cv.delete('all')
                cv.create_image(cw//2,ch//2,image=cv.image,anchor='center')
                lab.configure(text=title+'  •  '+str(pos))
        end = len(shots[0][1])-1
        level = tk.Scale(box,from_=-2 if synced else 0,to=10 if synced else end,orient='horizontal',
                         length=cw*2,showvalue=False,command=render)
        level.pack()
        start = 2 if synced else max(0,end-39)
        level.set(start)
        render(start)
        visual = tk.StringVar(box,value='incertain')
        sound = tk.StringVar(box,value='incertain')
        for prompt,var,choices in [
            ('À quels éclats ressemble le Live ?',visual,['A','B','aucun des deux','incertain']),
            ('Au dernier impact, as-tu entendu l’explosion ?',sound,['oui','non','incertain'])]:
            line = ttk.Frame(box)
            line.pack(pady=5)
            ttk.Label(line,text=prompt,wraplength=max(180,cw)).pack(side='left')
            for label in choices:
                ttk.Radiobutton(line,text=label,variable=var,value=label).pack(side='left',padx=5)
        def finish():
            name = visual.get()
            val = None if name=='incertain' else name
            if name in ('A','B'):
                val = 'feu' if order[1 if name=='A' else 2]==1 else 'magie'
            result.update(visual=val,sound=sound.get(),choice=name,position=level.get())
            box.destroy()
        ttk.Button(box,text='Enregistrer le bilan',command=finish).pack(pady=10)
        box.protocol('WM_DELETE_WINDOW',box.destroy)
        box.lift()
        win.wait_window(box)
        return result
    finally:
        if box.winfo_exists():
            box.destroy()


def run(a,b,c,p,root,seal):
    import restoration
    c.closed()
    a.show('Zelda • Relecture','Garde Visionary et Ryujinx fermés. Je contrôle les deux séries de 120 images.')
    live,fire,magic,original,spec = archives(a,b,c,seal)
    digits,views = references(b,c,fire,magic)
    a.record('B4 • Projet, Live et 16 règles d’origine vérifiés. Deux témoins autonomes relus.')
    helper = b.camera_check()
    exe,sd,source,initial,left,info = isolation(a,c,live,original)
    check(root.parent==a.STORE and not {COPY,BSD}.intersection(root.parents)
          and shutil.disk_usage(root.parent).free>2*2**30,'Emplacement ou espace disque à vérifier')
    root.mkdir()
    a.logfile = root/'suivi.txt'
    a.record('Résultats locaux • '+str(root))
    a.record('B4 Live • projet et témoins autonomes vérifiés • '+seal)
    work = c.plain(root/'session')
    work.mkdir()
    c.write_new(work/'scenario.json',spec)
    diag = c.plain(sd/c.DIAG)
    if diag.is_file():
        shutil.copyfile(diag,work/'diag-precedent.txt')
        check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic mal sauvegardé')
    a.show('Zelda • Un lancement','Laisse Visionary fermé. La copie démarre automatiquement.')
    try:
        c.closed()
        inventory = b.install(a,c,work,sd,info,'live',left,live,live/'live.nro')
        plan = c.prepare(sd,work/'pilot',a.REV,'live',work/'scenario.json',live/'pilot/modproject.json')
        check(inventory==plan['before']==original['before'] and plan['project']==original['project']
              and plan['script']==original['script'] and plan['config']==dict(original['config'],run=plan['config']['run'])
              and plan['registered']==[],'Plan Live différent de la référence')
        # La présence de ce fichier interdit un deuxième lancement.
        c.write_new(root/'lancement.json',dict(run=plan['config']['run'],reference=seal))
        instructions = ('Zelda J1, Bowser CPU immobile, costumes 1, 0 %. Terrain d’entraînement à 1x, usure désactivée. '
                        'Son actif. Garde le jeu en fenêtre sans le redimensionner. Attends le vert.')
        code = a.capture_live(c,p,work,sd,exe,plan,guide(a,b,helper),instructions,reader=b.trace_type(a))
    finally:
        if (work/'intent.json').exists():
            b.restore(a,c,work,sd,info['before'])
        check(c.inventory(source)==initial,'Inventaire de la source différent')
        a.record('Inventaire de la source inchangé.')
    a.show('Copie restaurée','Je compare les images. Garde le panneau ouvert.')
    restoration.moved_files(work,c.read(work/'intent.json'),plan['before'])
    pair,reports = b.review(a,c,work,live/'pilot','B4','live',spec,info,left)
    game = (work/'console-ryujinx.log').read_text('utf-8-sig',errors='replace')
    launches = re.findall(r'Application Loaded: .*? v([\w.\-]+) \[([0-9A-Fa-f]{16})\]',game,re.I)
    check(not launches or {(v,id.upper()) for v,id in launches}=={('13.0.5','01006A800016E000')},
          'Version du jeu différente')
    check(code&0xffffffff in (0,0xC0000374),'Sortie BSD inattendue. Garde le bilan.')
    check(verify_shot(c,b,work,'live',*pair)==reports[0],'Mesures divergentes')
    c.compare(pair,c.verify(fire/'pilot',a.REV))
    c.write_new(work/'mesures.json',dict(reports=reports,exit_code=code))
    frames,data = scan(b,c,work)
    meta = describe(frames,data,locate(data,digits))
    new = (work,frames,meta)
    a.show('Comparaison au ralenti','Regarde les trois images. En cas de doute, laisse « incertain ».')
    run_id = pair[0]['config']['run']
    report = dict(build=a.REV,reader=READER,run=run_id,reference=seal,exit=code,
                  shots=[s[2] for s in [new,*views]],live=LIVE,project=plan['project'],version=launches,
                  files={f:c.digest(c.plain(work/f)) for f in ('mesures.json','scenario.json','restored.json',
                         'intent.json','gestes.json','pilot/finish.json','images/images.json','console-ryujinx.log')})
    c.write_new(work/'comparaison.json',report)
    a.record(f"B4 Live • séance {run_id} • révision {a.REV[:12]} • {len(frames)} images.")
    for title,entry in zip(('Live','Autonome feu','Magie native'),report['shots']):
        a.record(f"{title} • repère {entry['contact']} • (ms, pixels orange, verts) {entry.get('window',[])}"
                 f" • maximum orange hors fenêtre {entry.get('outside')}")
    a.record(f"B4 • charge {reports[0]['targets'][0]['charge']} • {reports[0]['signature']} • sortie {a.exit_text(code)}")
    answer = b.prompt(a,lambda win:review_images(win,c,[new,*views]))
    c.write_new(work/'bilan.json',dict(report,answers=answer,comparison=c.digest(work/'comparaison.json')))
    a.record('Comparaison visuelle • '+str(answer['visual'] or 'incertain')+' • explosion entendue • '+str(answer['sound'] or 'incertain'))
    a.record('Observations distinctes. La réponse négative antérieure reste conservée. Empreinte • '+c.digest(work/'bilan.json'))
    a.show('B4 • Copie restaurée','Envoie le bilan sans relancer. Les images restent sur ton PC.','#a6cbff')


def session(a,b,c,p,seal):
    c.closed()
    store = c.plain(a.STORE)
    check(store.is_dir() and not {COPY,BSD}.intersection(store.parents),'Dossier de validation inconnu')
    root = c.plain(store/'A77_B4Live')
    work = c.plain(root/'session')
    if root.exists():
        a.logfile = None
        if c.plain(work/'intent.json').exists() and not c.plain(work/'restored.json').exists():
            c.ROOT = a.REPO
            sd = c.plain(COPY/'portable/sdcard')
            source,base,copy = a.isolated(c,sd)
            check((base,copy)==(BSD,COPY),'Autre destination de reprise')
            initial = c.inventory(source)
            old = c.read(c.plain(work/'intent.json'))
            setup = c.read(c.plain(work/'installation.json'))
            check(old['sd']==str(sd) and old['build']==a.REV and setup['mode']=='live'
                  and setup['files']=={'.':LIVE},'Interruption à examiner')
            b.restore(a,c,work,sd,old['before'])
            check(c.inventory(source)==initial,'Écart sur la source')
            a.show('Copie restaurée','Reprise des fichiers uniquement. Envoie ce bilan.')
            return
        if c.plain(root/'lancement.json').exists():
            a.show('Séance déjà lancée','Aucun rejeu. Le bilan reste dans '+str(root/'suivi.txt'))
            return
        raise ValueError('Préparation précédente à examiner. Aucun lancement.')
    run(a,b,c,p,root,seal)


def main(seal):
    check(os.name=='nt' and sys.version_info>=(3,10) and re.fullmatch('[a-f0-9]{64}',seal),
          'Windows et empreinte de référence requis')
    print('B4 Live • Garde Visionary et Ryujinx fermés. Vérification des outils.',flush=True)
    with TemporaryDirectory() as d:
        dependencies(Path(d))
        import bsd as a, bsd_b as b, campaign as c, playback as p
        a.REV = a.CANDIDATE
        def worker():
            try:
                session(a,b,c,p,seal)
            except Exception as error:
                a.record(traceback.format_exc())
                a.show('B4 • À vérifier',str(error)+' • Envoie le bilan sans relancer.','#ffc891')
            finally:
                a.messages.put(None)
        a.worker = worker
        sys.argv[1:] = ['B']
        a.main()


if __name__=='__main__':
    main(sys.argv[1])
