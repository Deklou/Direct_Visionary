"""Une séance Live prolongée, rattachée aux trois paires BSD déjà archivées."""
from contextlib import contextmanager, ExitStack
import ctypes
from datetime import datetime
import hashlib
import importlib.util
import math
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import sys
import threading
import time
import traceback


def previous():
    path = Path(__file__).with_name('bsd_load.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != 'd6157fd86e489334dcd2fa30478e320a3fb3718d946643bc638d194b0969c355':
        raise ValueError('Lecteur des trois paires différent')
    spec = importlib.util.spec_from_file_location('bsd_load', path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


short = previous()
a, d2, net, check = short.a, short.d2, short.c21, short.check
REPEAT = 53
CONNECTIONS = REPEAT * 2
PUBLICATIONS = CONNECTIONS * 16
WAIT = 'Laisse tourner à 1x, sans toucher aux commandes ni faire pause. Attends le signal de fermeture.'


def references(c, e, digest):
    check(re.fullmatch('[a-f0-9]{64}', digest), 'Empreinte des trois paires incorrecte')
    matches = [f for f in a.STORE.glob('A75_Charge_*/bilan.json') if c.digest(c.plain(f)) == digest]
    check(len(matches) == 1, 'Bilan de charge absent ou ambigu')
    report = c.read(matches[0])
    root = matches[0].parent
    file = c.plain(root / 'protocole.json')
    check(report['protocol'] == c.digest(file), 'Protocole des trois paires modifié')
    protocol = c.read(file)
    info = short.reference(c, protocol['c21'])
    spec = short.scenario(c, info)
    check(protocol == dict(build=a.REV, reader=c.digest(Path(short.__file__)), c21=protocol['c21'],
                           engine=c.digest(Path(e.__file__)), live=info['candidate'],
                           modes=list(short.MODES), scenario=spec), 'Changement de version, de scénario ou de seuil')
    paths, reports = [], []
    for i, mode in enumerate(short.MODES):
        work = c.plain(root / f'essai-{i+1}-{mode}')
        result = short.review(c, e, work, info, i, spec)
        check(result == c.read(work / 'mesure.json'), f'Mesure {i+1} modifiée')
        short.thresholds(result['metrics'], 'max')
        paths.append(work / 'pilot')
        reports.append(result)
    delta = short.compare(reports)
    short.thresholds(delta, 'overhead')
    check(report == dict(protocol=c.digest(file), reports=reports, delta=delta), 'Résultats de charge différents')
    a.record('Six séances et restaurations relues • 192 confirmations. Aucun rejeu.')
    a.record('Sorties anormales après mesure • ' + str([i+1 for i, r in enumerate(reports) if r['exit']]))
    return info, paths, reports


def schedule(c, p, info, paths):
    # 106 connexions de 16 publications. Au moins 1 695 attentes et 105 reconnexions
    # de deux secondes entre le premier envoi et le dernier, soit 3 600 secondes.
    spec = short.scenario(c, info)
    spec['script']['repeat'] = REPEAT
    sessions = list(p.steps(dict(spec, mode='live')))
    check(len(sessions) == CONNECTIONS and all(len(s) == 16 for s in sessions)
          and all(step['hold'] == 2 and 'until' not in step for s in sessions for step in s)
          and 3 * PUBLICATIONS + CONNECTIONS < 16384, 'Charge ou capacité de capture incompatible')
    # Prendre la paire de connexions la plus lente. Ajouter la dernière attente,
    # une lecture réseau, la reconnexion, puis trois minutes de marge globale.
    ends = [c.read(out / 'client.json')['sent'][-1] for out in paths]
    longest = max((s['sent_ms'] + s['ms']) / 1000 for s in ends)
    minutes = max(67, math.ceil((REPEAT * (longest + 4.35) + 180) / 60))
    check(minutes <= 80, 'Durée hors capacité du NRO')
    spec['filter']['ticks'] = minutes * 3600
    return spec


@contextmanager
def awake():
    # Demande de veille limitée au thread de cette séance. Aucun réglage Windows écrit.
    set_state = ctypes.windll.kernel32.SetThreadExecutionState
    set_state.argtypes, set_state.restype = (ctypes.c_uint32,), ctypes.c_uint32
    old = set_state(0x80000001)
    check(old, 'Windows n’a pas pu suspendre la mise en veille automatique')
    try:
        yield
    finally:
        if not set_state(old):
            a.record('Réactivation de la veille automatique à contrôler à la sortie du pilote.')


@contextmanager
def helper(c, out, name, argument):
    # Les deux modules vérifiés de la PR restent inchangés. Si un pilote échoue,
    # seul son compagnon est arrêté. L’utilisateur garde la main sur Ryujinx.
    module, function = {'memoire': ('endurance', 'monitor'), 'client': ('playback', 'replay')}[name]
    directory = Path(c.__file__).parent
    program = ("import sys;from pathlib import Path;sys.path.insert(0,sys.argv[1]);"
               f"from {module} import {function};{function}(Path(sys.argv[2]),int(sys.argv[3]))")
    command = [sys.executable, '-I', '-B', '-X', 'utf8', '-c', program, str(directory), str(out), str(argument)]
    log = c.plain(out.parent / (name + '.log'))
    with log.open('xb') as stream:
        process = subprocess.Popen(command, cwd=out, stdin=subprocess.DEVNULL, stdout=stream,
                                   stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            yield process
        finally:
            if process.poll() is None:
                process.terminate()
            process.wait(timeout=10)


def finished(process, work, name):
    status = process.poll()
    if status is None:
        return False
    if status != 0:
        tail = (work / (name + '.log')).read_text('utf-8', errors='replace').strip().splitlines()
        reason = tail[-1][:220] if tail else f'sortie {status}'
        raise ValueError(f'Arrêt du pilote {name} • {reason}')
    return True


def guide(c, p, out, trace, sd):
    port = a.port_of(sd)
    check(net.owners(net.sockets(), port) == {str(trace.process.pid)}, 'Serveur Live différent')
    work = out.parent
    c.write_new(work / 'processus.json', dict(pid=trace.process.pid, run=trace.config['run']))
    ticks = trace.config['ticks']
    seconds = ticks // 60
    trace.deadline = trace.begin + seconds + 300
    a.show(f'Endurance • environ {seconds//60} min', WAIT)
    with ExitStack() as tasks:
        memory = tasks.enter_context(helper(c, out, 'memoire', seconds - 30))
        time.sleep(2)
        check(not finished(memory, work, 'memoire'), 'Fin prématurée du suivi mémoire')
        check(trace.process.poll() is None and net.owners(net.sockets(), port) == {str(trace.process.pid)},
              'Copie ou écoute Live perdue')
        client = tasks.enter_context(helper(c, out, 'client', port))
        installs = returns = 0
        last_tick = trace.tick
        last_progress = time.monotonic()
        last_message = last_log = -1
        while True:
            sent = finished(client, work, 'client')
            sampled = finished(memory, work, 'memoire')
            rows = trace.read()
            for row in rows:
                if row['event'] == 'fighter':
                    d = row['data']
                    check(d['kind'] == 0 and d['costume'] in (0, 1)
                          and d['damage'] == 0 and not d['air'] and not d['attacks'],
                          'Deux Mario au repos requis')
                elif row['event'] == 'installed':
                    installs += 1
                elif row['event'] == 'restored':
                    returns += 1
            now = time.monotonic()
            if trace.tick > last_tick:
                last_tick, last_progress = trace.tick, now
            check(trace.done or now - last_progress < 45, 'Entraînement sans progression depuis 45 s')
            check(now < trace.deadline, 'Durée maximale dépassée')
            check(not trace.done or sent, 'Capture terminée avant les derniers envois')
            check(not sampled or sent, 'Suivi mémoire terminé avant les derniers envois')
            if trace.done and sent and sampled:
                break
            elapsed = int(now - trace.begin)
            if elapsed // 15 != last_message:
                last_message = elapsed // 15
                title = f'Endurance • {trace.tick*100//ticks} % • {elapsed//60} / {seconds//60} min'
                if sent:
                    title = f'Fin de capture • {trace.tick*100//ticks} % • {elapsed//60} / {seconds//60} min'
                if elapsed // 300 != last_log:
                    last_log = elapsed // 300
                    a.record(f'{title} • {installs} envois installés, {returns} retours à la base.')
                a.messages.put((title, WAIT, '#a6cbff'))
            time.sleep(.25)
    a.record(f'Capture terminée • {installs} installations et {returns} retours observés. Relecture après fermeture.')


def validate_hour(raw, rows, memory, client, process):
    points = memory['samples']
    check(process['run'] == client['run'] == memory['run'] == rows[0]['run']
          and all(point[1] == process['pid'] for point in points), 'Suivi mémoire étranger')
    sent = client['sent']
    check(len(sent) == PUBLICATIONS and sent[-1]['sent_ms'] - sent[0]['sent_ms'] >= 3599000,
          'Durée ou nombre d’envois à contrôler')
    expected = []
    for i, msg in enumerate(sent, 1):
        expected.append(f"NRO2 Live applied {msg['client']}/{msg['generation']}")
        if i % 16 == 0:
            expected.append('NRO2 Live restored base')
    text = raw.decode('utf-8-sig')
    d2.boot(text, [])
    window = raw[points[0][5]:points[-1][5]].decode('utf-8', errors='replace')
    def transitions(lines):
        return [s for s in lines.splitlines() if s.startswith(('NRO2 Live applied ', 'NRO2 Live restored base'))]
    check(text.count('NRO2 owner=') == 1 and transitions(text) == transitions(window) == expected,
          'Chronologie ou couverture mémoire des envois à contrôler')
    transitions_v75 = [r for r in rows if r['event'] in ('installed', 'restored')]
    check([r['event'] for r in transitions_v75] == (['installed'] * 16 + ['restored']) * CONNECTIONS,
          'Retour à la base absent entre deux connexions')
    players = [r['data'] for r in rows if r['event'] == 'fighter']
    check({(x['kind'], x['costume']) for x in players} == {(0, 0), (0, 1)}
          and all(not x['air'] and not x['attacks'] and x['damage'] == 0 for x in players)
          and all(sum(x['costume'] == i for x in players) >= 3600 for i in (0, 1)),
          'Deux Mario au repos pendant une heure non confirmés')
    return dict(observations=len(players), installed=len(sent), restored=CONNECTIONS,
                send_seconds=round((sent[-1]['sent_ms'] - sent[0]['sent_ms']) / 1000, 3),
                training_seconds=round((rows[-1]['time'] - rows[1]['time']) / 19_200_000, 3),
                memory_seconds=round(points[-1][0] - points[0][0], 3),
                perf_windows=window.count('PERF n=600 '), tcp_windows=window.count('TCP frame='))


def review(c, e, work, info, spec, paths, reports):
    out = work / 'pilot'
    plan, rows = c.verify(out, a.REV)
    short.validate_install(c, work, info, plan, short.MODES.index('live'), spec)
    token = plan['config']['run']
    observation = c.read(work / 'observation.json')
    check(observation['game'] == [['13.0.5', '01006A800016E000']] and observation['run'] == token
          and observation['exit'] in (0, 0xc0000374), 'Version ou fermeture à contrôler')
    client, memory = c.read(out / 'client.json'), c.read(out / 'memory.json')
    process = c.read(work / 'processus.json')
    check((process['pid'], memory['samples'][0][2]) not in {(r['pid'], r['birth']) for r in reports},
          'Processus de charge réutilisé')
    raw = (out / 'diag.txt').read_bytes()
    facts = validate_hour(raw, rows, memory, client, process)
    a.record(f"Durées • envois {facts['send_seconds']} s • jeu {facts['training_seconds']} s • "
             f"mémoire {facts['memory_seconds']} s.")
    a.record(f"Fenêtres • pilote {facts['perf_windows']} • réseau {facts['tcp_windows']}.")
    metrics = e.profile(raw, memory, client, 3600)
    a.record('Endurance • ' + short.numbers(metrics))
    # Même contrôle que pour l’engagement LOAD du bilan de clôture de la PR.
    compared = e.compare_load([*paths, out], a.REV)
    check(compared == [r['metrics'] for r in reports] + [metrics], 'Les sept mesures ont changé')
    files = d2.seal(c, work)
    files['processus.json'] = c.digest(work / 'processus.json')
    return dict(run=token, facts=facts, metrics=metrics, exit=observation['exit'], files=files)


def launch(c, p, work, info, spec):
    sd = info['sd']
    c.closed()
    check(a.isolated(c, sd) == (info['source'], info['base'], info['copy'])
          and c.digest(info['live']) == info['candidate'] and a.port_of(sd) == 7878
          and shutil.disk_usage(work.parent).free >= 2 * 2**30, 'Copie, port, NRO ou place disponible à contrôler')
    exe, _ = a.check_pair(c, a.STORE / 'A75_Premier', info['source'], info['base'], info['copy'], sd, info['before'])
    table = net.sockets()
    check(all(not net.owners(table, n) for n in (7878, 6969)), 'Port occupé avant le lancement')
    logs = a.bsd_logs(c, info['copy'])
    work.mkdir()
    (work / 'cache').mkdir()
    c.write_new(work / 'scenario.json', spec)
    diag = c.plain(sd / c.DIAG)
    shutil.copyfile(diag, work / 'diag-precedent.txt')
    check(c.digest(diag) == c.digest(work / 'diag-precedent.txt'), 'Sauvegarde du diagnostic différente')
    a.show('Endurance • Un seul lancement', 'La copie va démarrer. Laisse Visionary fermé.')
    try:
        wanted = d2.install(c, work, info, False)
        plan = c.prepare(sd, work / 'pilot', a.REV, 'live', work / 'scenario.json', info['project'])
        check(plan['before'] == wanted and plan['previous'] == c.digest(work / 'diag-precedent.txt')
              and plan['registered'] == [], 'Inventaire ou diagnostic différent')
        code = a.capture_live(c, p, work, sd, exe, plan, guide, short.SETUP, reader=short.Trace)
    finally:
        if (work / 'intent.json').exists():
            d2.restore(c, work, info, False)
        check(c.inventory(info['source']) == c.inventory(sd) == info['before'], 'Inventaire final différent')
        a.record('Inventaire de la source inchangé. Copie restaurée et vérifiée.')
    current = (a.bsd_logs(c, info['copy']) - logs) | {work / 'console-ryujinx.log'}
    game = a.identify(c, current, Path('sans-capture-ecran'))['game']
    c.write_new(work / 'observation.json', dict(run=plan['config']['run'], exit=code & 0xffffffff, game=game))


def run(c, p, e, root, digest):
    c.closed()
    check(not any(a.STORE.glob('A75_Endurance_*/session/intent.json')),
          'Une séance d’endurance est déjà engagée. Aucun rejeu automatique.')
    info, paths, reports = references(c, e, digest)
    check(root.parent == a.STORE and not {info['copy'], info['base'], a.REPO}.intersection([root, *root.parents])
          and root.stat().st_dev == info['sd'].stat().st_dev, 'Emplacement des sauvegardes incorrect')
    spec = schedule(c, p, info, paths)
    minutes = spec['filter']['ticks'] // 3600
    a.record(f'Prévision à 1x • {minutes} min dont au moins une heure avec alternance de projets.')
    protocol = root / 'protocole.json'
    c.write_new(protocol, dict(build=a.REV, reader=c.digest(Path(__file__)), short=digest,
                engine=c.digest(Path(e.__file__)), live=info['candidate'], scenario=spec))
    work = c.plain(root / 'session')
    with awake():
        launch(c, p, work, info, spec)
    a.show('Copie restaurée • Analyse', 'Je compare les sept séances. Garde les applications fermées.')
    result = review(c, e, work, info, spec, paths, reports)
    c.write_new(root / 'bilan.json', dict(protocol=c.digest(protocol), short=digest, report=result))
    facts = result['facts']
    a.record(f"Endurance • {result['run']} • {facts['observations']} relevés, zéro perte. "
             f"{facts['installed']} confirmations, {facts['restored']} retours à la base.")
    a.record('Comparaison des sept séances conforme. Empreinte du bilan • ' + c.digest(root / 'bilan.json'))
    warning = ' Sortie BSD anormale après mesure.' if result['exit'] else ''
    a.show('Endurance vérifiée', 'Copie restaurée.' + warning + ' Envoie le bilan et tes observations de fluidité.')



def worker(digest):
    try:
        import msvcrt
        c,_,p=a.load_code()
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/('A75_Endurance_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux • '+str(root))
            a.show('Endurance • Vérifications','Laisse Ryujinx et Visionary fermés pendant la relecture.')
            run(c,p,short.engine(c),root,digest)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('Endurance • À vérifier',str(exc)+' • Envoie le bilan sans relancer.','#ffb396')
    finally:
        a.messages.put(None)


def main(digest):
    stage='Endurance'
    os.environ["GIT_OPTIONAL_LOCKS"]="0"
    import tkinter as tk
    from tkinter import ttk
    check(os.name=='nt' and sys.version_info>=(3,10),'Windows et Python 3.10+ requis')
    win=tk.Tk()
    win.title('Visionary 75   •   '+stage)
    win.geometry('510x230+20+320')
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
        try:
            tool=Path(os.environ['SystemRoot'])/'System32/WindowsPowerShell/v1.0/powershell.exe'
            command=("$ErrorActionPreference='Stop'; [Console]::InputEncoding=[Text.Encoding]::UTF8; "
                     "$value=[Console]::In.ReadToEnd(); Set-Clipboard -Value $value; "
                     "if ((Get-Clipboard -Raw) -cne $value) { exit 1 }")
            text='\n'.join(a.history).replace('\r\n','\n').replace('\n','\r\n')
            subprocess.run([str(tool),'-NoProfile','-NonInteractive','-Command',command],
                           input=text.encode('utf-8'),creationflags=subprocess.CREATE_NO_WINDOW,
                           check=True,timeout=8)
            button.configure(text='Bilan copié')
        except (OSError,KeyError,subprocess.SubprocessError):
            button.configure(text='Copie à vérifier')
            render('Bilan disponible dans suivi.txt',str(a.logfile)+'\n\n'+'\n'.join(a.history),'#ffc891')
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
    render('Endurance • Une séance','Vérification des six séances et de la copie.','#a6cbff')
    threading.Thread(target=worker,args=(digest,),daemon=False).start()
    refresh()
    win.mainloop()
