"""Trois paires BSD. Même Live, même scène et mêmes envois. Seule la capture V75 change."""
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
import hashlib
import importlib.util
import os
from pathlib import Path
import queue
import re
import shutil
from statistics import median
import subprocess
import sys
import threading
import time
import traceback


def previous():
    path = Path(__file__).with_name('bsd_c21.py')
    if path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != '19a8ee5918921c7f524f5a42ec927ea360e48e8d84806fd4520bf74b4937572e':
        raise ValueError('Lecteur C21 différent')
    spec = importlib.util.spec_from_file_location('bsd_c21', path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


c21 = previous()
a, d2, check = c21.a, c21.d2, c21.check
a.STAGE = 'B'  # Ouvrir une seule fois le lecteur Skyline du pilote commun par processus.
MODES = ('off', 'live') * 3
SETUP = ('Mario J1, 1er costume. Un Mario CPU immobile, 2e costume. '
         'Terrain d’entraînement à 1x, 0 %. Reste sur place, menu fermé. Aucun coup.')
LIMITS = dict(
    max=dict(ack_ms=500, driver_ms=3, gap_ms=25, rss_peak_mib=16384,
             private_peak_mib=20480, rss_growth_mib=2048, private_growth_mib=2048),
    overhead=dict(ack_ms=100, driver_ms=.5, gap_ms=2, rss_peak_mib=512,
                  private_peak_mib=512, rss_growth_mib=256, private_growth_mib=256))
WAIT = 'Laisse tourner à 1x, sans bouger ni faire pause. Attends le signal de fermeture.'


def engine(c):
    directory = Path(c.__file__).parent
    path = c.plain(directory / 'endurance.py')
    tracked = 'HEAD:' + path.relative_to(a.REPO).as_posix()
    data = subprocess.check_output(['git', '-C', str(a.REPO), 'cat-file', 'blob', tracked])
    check(path.read_bytes().replace(b'\r\n', b'\n') == data.replace(b'\r\n', b'\n'),
          'Module d’endurance différent de la révision testée')
    import endurance
    check(Path(endurance.__file__) == path, 'Module de mesure inattendu')
    return endurance


def reference(c, digest):
    check(re.fullmatch('[a-f0-9]{64}', digest), 'Empreinte C21 invalide')
    found = [f for f in a.STORE.glob('A75_C21_*/bilan.json') if c.digest(c.plain(f)) == digest]
    check(len(found) == 1, 'Bilan de relance absent ou ambigu')
    report = c.read(found[0])
    info = c21.reference(c, report['d2f'])
    work = found[0].parent / 'session'
    token, reports = c21.review(c, work, info, report['editor'])
    check(report['build'] == a.REV and report['live'] == info['candidate']
          and report['reader'] == c.digest(Path(c21.__file__))
          and report['confirmed'] is True and report['exit'] == 0
          and report['run'] == token and report['reports'] == reports
          and report['files'] == d2.seal(c, work)
          and c.read(work / 'observation.json') == dict(run=token, confirmed=True, exit=0, editor=report['editor']),
          'Confirmation, version ou restauration C21 à contrôler')
    a.record('C21 relu. Deux ouvertures confirmées, aucun rejeu.')
    return info


def scenario(c, info):
    base = c.load_plan(info['project'].parent)
    msg = base['script']['sessions'][0][0]['message']
    empty = a.a6_spec(c, a.STORE / 'A75_Premier')['script']['sessions'][0][0]['message']
    check(msg['rules']['recovery_rules_scoped'] == info['rules'] and len(info['rules']) == 8
          and base['project'] == c.digest(info['project']), 'Référence de charge C8 différente')
    # Pas de télémétrie de mouvement sur le réseau, dans les deux modes.
    active = dict(rules=msg['rules'], partial_attacks_v1=True)
    session = [dict(message=entry, expect='installed', hold=2) for entry in (empty, active) * 8]
    return dict(filter=dict(kind=0, motion=d2.FIRE, bones=[], ticks=5400, stride=60),
                registered=[], limits=LIMITS, script=dict(repeat=1, sessions=[session, session]))


def label(index):
    return f'{index+1}/6 • ' + ('sans capture' if MODES[index] == 'off' else 'avec capture')


class Trace(c21.Trace):
    def start(self, c, sd, select=None):
        self.live = self.plan['mode'] == 'live'
        self.done = False
        port = a.port_of(sd)
        deadline = time.monotonic() + 600
        stable = 0
        previous_stat = None
        while time.monotonic() < deadline:
            check(self.process.poll() is None, 'Copie fermée avant le démarrage du Live')
            try:
                state = self.path.stat()
                stamp = (state.st_size, state.st_mtime_ns)
                if stamp == previous_stat:
                    time.sleep(.25)
                    continue
                data = self.path.read_bytes()
                if hashlib.sha256(data).hexdigest() == self.plan['previous']:
                    previous_stat = stamp
                    continue
                raw = data.decode('utf-8-sig', errors='replace')
            except (FileNotFoundError, PermissionError):
                raw = ''
            # Le témoin sans capture ne produit aucun événement V75. Dans les deux
            # modes, le serveur Live attend les premiers passages du jeu.
            if f'SRV listening on :{port} ' in raw and 'NRO2 Live without autonomous rules' in raw:
                deadline = min(deadline, time.monotonic() + 20)
                check(re.findall(r'^build=(.+)$', raw, re.M) == ['nro3-' + a.REV], 'Mauvais build')
                d2.boot(raw, [])
                check(c21.startup(raw, port) is not None, 'Serveur de la copie absent')
                check('SRV accepted ' not in raw and ('V75 ' in raw) == self.live, 'Autre client ou capture inattendue')
                if self.live:
                    self.read()
                    check(not self.done, 'Fin prématurée de la mesure')
                table = c21.sockets()
                ready = True
                for endpoint in (port, 6969):
                    ids = c21.owners(table, endpoint)
                    check(not ids or ids == {str(self.process.pid)}, f'Port {endpoint} occupé hors copie')
                    ready = ready and bool(ids)
                stable = stable + 1 if ready and (not self.live or self.samples) else 0
                if stable == 2:
                    check(c.inventory(sd) == self.plan['before'], 'Inventaire modifié au démarrage')
                    self.begin = time.monotonic()
                    self.deadline = self.begin + 150
                    return
            else:
                stable = 0
            time.sleep(.25)
        raise TimeoutError('Entraînement ou écoute des deux services non détectés')

    def finish(self):
        if self.live:
            super().finish()
        else:
            while time.monotonic() - self.begin < 90:
                check(self.process.poll() is None, 'Témoin interrompu avant la fin')
                time.sleep(.25)


def guide(index, e):
    def play(c, p, out, trace, sd):
        port = a.port_of(sd)
        check(c21.owners(c21.sockets(), port) == {str(trace.process.pid)}, 'Serveur Live différent')
        c.write_new(out.parent / 'processus.json', dict(pid=trace.process.pid, run=trace.config['run']))
        a.show(label(index) + ' • Mesure automatique', WAIT)
        with ThreadPoolExecutor(max_workers=2) as pool:
            memory = pool.submit(e.monitor, out, 80)
            time.sleep(2)
            if memory.done():
                memory.result()
                raise ValueError('Fin prématurée du suivi mémoire')
            client = pool.submit(p.replay, out, port)
            last = 0
            while not (client.done() and memory.done()):
                for task in (memory, client):
                    if task.done():
                        task.result()
                check(trace.process.poll() is None and time.monotonic() < trace.deadline, 'Mesure interrompue')
                if trace.live:
                    trace.read()
                    check(not trace.done or client.done(), 'Envois non terminés à la fin de la capture')
                elapsed = int(time.monotonic() - trace.begin)
                if elapsed >= last + 15:
                    last = elapsed
                    a.show(f'{label(index)} • {elapsed} s', WAIT)
                time.sleep(.25)
            memory.result()
            client.result()
        a.show(label(index) + ' • Fin de mesure', WAIT)
    return play


def validate_install(c, work, info, plan, index, spec):
    a.check_boot(c, work)
    before = info['before']
    setup = c.read(work / 'installation.json')
    journal = c.read(work / 'intent.json')
    check(plan['before'] == setup['inventory'] == d2.expected(c, info, False)
          and setup['enabled'] is False and setup['d1'] == info['dossier']
          and setup['reader'] == c.digest(Path(d2.__file__))
          and plan['mode'] == MODES[index] and plan['sd'] == str(info['sd'])
          and plan['project'] == c.digest(info['project'])
          and c.read(work / 'scenario.json') == spec
          and all(plan[k] == spec[k] for k in ('script', 'registered', 'limits'))
          and all(plan['config'][k] == v for k, v in spec['filter'].items())
          and plan['previous'] == c.digest(work / 'diag-precedent.txt')
          and c.digest(work / 'live.nro') == info['candidate'], 'Installation ou charge différente')
    check(journal['build'] == a.REV and journal['sd'] == plan['sd'] and journal['before'] == before
          and journal['expected'] == c.digest(work / 'installation.json')
          and c.read(work / 'restored.json') == dict(before=before, after=before, intent=c.digest(work / 'intent.json'))
          and all(a.contents(c, work / 'sauvegarde' / rel.name) == journal['files'][rel.name]
                  for rel in a.targets(c)), 'Restauration à vérifier')


def measure(e, raw, plan, rows, memory, client, process):
    run = plan['config']['run']
    check(memory['run'] == process['run'] == client['run'] == run
          and all(point[1] == process['pid'] for point in memory['samples']),
          'Mesure d’un autre processus ou d’une autre séance')
    values = e.profile(raw, memory, client, 60)
    start, end = memory['samples'][0][5], memory['samples'][-1][5]
    text = raw.decode('utf-8-sig')
    d2.boot(text, [])
    # En mode off, le diagnostic commun reste disponible pour contrôler chaque envoi.
    expected = []
    previous = None
    for sent in client['sent']:
        if previous is not None and sent['client'] != previous:
            expected.append('NRO2 Live restored base')
        previous = sent['client']
        expected.append(f"NRO2 Live applied {previous}/{sent['generation']}")
    expected.append('NRO2 Live restored base')
    def events(data):
        return [s for s in data.splitlines() if s.startswith(('NRO2 Live applied ', 'NRO2 Live restored base'))]
    check(events(text) == expected and events(raw[start:end].decode('utf-8', errors='replace')) == expected
          and text.count('NRO2 owner=') == 1, 'Envois ou retours à la base hors de la période mesurée')
    if rows:
        check(rows[-1]['time'] - rows[1]['time'] >= 59 * 19_200_000
              and sum(r['event'] == 'restored' for r in rows) == 2, 'Durée ou reconnexion insuffisante')
        fighters = [r['data'] for r in rows if r['event'] == 'fighter']
        check({(x['kind'], x['costume']) for x in fighters} == {(0, 0), (0, 1)}
              and all(x['damage'] == 0 and not x['air'] and not x['attacks'] for x in fighters)
              and all(sum(x['costume'] == i for x in fighters) >= 60 for i in (0, 1)),
              'Deux Mario au repos non confirmés')
    return values


def review(c, e, work, info, index, spec):
    out = work / 'pilot'
    plan, rows = c.verify(out, a.REV)
    validate_install(c, work, info, plan, index, spec)
    process = c.read(work / 'processus.json')
    client, memory = c.read(out / 'client.json'), c.read(out / 'memory.json')
    values = measure(e, (out / 'diag.txt').read_bytes(), plan, rows, memory, client, process)
    observed = c.read(work / 'observation.json')
    check(observed['run'] == plan['config']['run'] and observed['exit'] in (0, 0xc0000374)
          and observed['game'] == [['13.0.5', '01006A800016E000']], 'Version ou fermeture à contrôler')
    files = d2.seal(c, work)
    files['processus.json'] = c.digest(work / 'processus.json')
    span = memory['samples'][-1][0] - memory['samples'][0][0]
    return dict(run=memory['run'], mode=plan['mode'], seconds=round(span, 2), metrics=values,
                pid=process['pid'], birth=memory['samples'][0][2], exit=observed['exit'],
                sent=len(client['sent']), samples=rows[-1]['data']['samples'] if rows else None, files=files)


def one(c, p, e, work, info, index, spec):
    c.closed()
    sd = info['sd']
    check(a.isolated(c, sd) == (info['source'], info['base'], info['copy'])
          and c.digest(info['live']) == info['candidate'] and a.port_of(sd) == 7878
          and shutil.disk_usage(work.parent).free >= 2 * 2**30, 'Copie, port, NRO ou espace libre à vérifier')
    exe, _ = a.check_pair(c, a.STORE / 'A75_Premier', info['source'], info['base'], info['copy'], sd, info['before'])
    table = c21.sockets()
    check(all(not c21.owners(table, n) for n in (7878, 6969)), 'Port déjà utilisé avant lancement')
    logs = a.bsd_logs(c, info['copy'])
    work.mkdir()
    (work / 'cache').mkdir()
    c.write_new(work / 'scenario.json', spec)
    diag = c.plain(sd / c.DIAG)
    shutil.copyfile(diag, work / 'diag-precedent.txt')
    check(c.digest(diag) == c.digest(work / 'diag-precedent.txt'), 'Diagnostic mal sauvegardé')
    a.show(label(index), 'Garde les applications fermées. La copie démarre automatiquement.')
    try:
        wanted = d2.install(c, work, info, False)
        plan = c.prepare(sd, work / 'pilot', a.REV, MODES[index], work / 'scenario.json', info['project'])
        check(plan['before'] == wanted and plan['previous'] == c.digest(work / 'diag-precedent.txt')
              and plan['registered'] == [], 'Inventaire ou diagnostic différent')
        list(p.steps(plan))
        code = a.capture_live(c, p, work, sd, exe, plan, guide(index, e),
                              label(index) + '. ' + SETUP, reader=Trace)
    finally:
        if (work / 'intent.json').exists():
            d2.restore(c, work, info, False)
        check(c.inventory(info['source']) == c.inventory(sd) == info['before'], 'Inventaire final différent')
        a.record('Inventaire de la source inchangé. Copie restaurée et vérifiée.')
    current = (a.bsd_logs(c, info['copy']) - logs) | {work / 'console-ryujinx.log'}
    game = a.identify(c, current, Path('sans-capture-ecran'))['game']
    c.write_new(work / 'observation.json', dict(run=plan['config']['run'], exit=code & 0xffffffff, game=game))
    return review(c, e, work, info, index, spec)


def numbers(values):
    return ' • '.join(f'{key} {value:.3f}' for key, value in values.items())


def thresholds(values, key):
    failures = [k for k, limit in LIMITS[key].items() if values[k] > limit]
    check(not failures, 'Seuil dépassé • ' + ', '.join(failures))


def compare(reports):
    check(tuple(r['mode'] for r in reports) == MODES and len({r['run'] for r in reports}) == 6
          and len({(r['pid'], r['birth']) for r in reports}) == 6, 'Paire incomplète ou séance réutilisée')
    return {k: median(y['metrics'][k] - x['metrics'][k] for x, y in zip(reports[::2], reports[1::2]))
            for k in LIMITS['max']}


def run(c, p, e, root, digest):
    c.closed()
    check(not any(a.STORE.glob('A75_Charge_*/essai-*/intent.json')),
          'Une mesure a déjà commencé. Aucun rejeu automatique.')
    info = reference(c, digest)
    check(root.parent == a.STORE and not {info['copy'], info['base'], a.REPO}.intersection([root, *root.parents])
          and root.stat().st_dev == info['sd'].stat().st_dev, 'Emplacement des sauvegardes incorrect')
    spec = scenario(c, info)
    c.write_new(root / 'protocole.json', dict(build=a.REV, reader=c.digest(Path(__file__)), c21=digest,
                engine=c.digest(Path(e.__file__)), live=info['candidate'], modes=MODES, scenario=spec))
    a.record('Plafonds • ' + numbers(LIMITS['max']))
    a.record('Écarts médians maximum • ' + numbers(LIMITS['overhead']))
    reports = []
    for index, mode in enumerate(MODES):
        work = c.plain(root / f'essai-{index+1}-{mode}')
        result = one(c, p, e, work, info, index, spec)
        c.write_new(work / 'mesure.json', result)
        reports.append(result)
        note = 'sans relevés de combat' if result['samples'] is None else f"{result['samples']} relevés, zéro perte"
        a.record(f"{label(index)} • {result['run']} • {result['seconds']} s • {note} • "
                 f"{result['sent']} envois confirmés, deux retours à la base.")
        a.record(numbers(result['metrics']))
        if result['exit']:
            a.record('Sortie BSD anormale après la capture • 0xC0000374')
        thresholds(result['metrics'], 'max')
    delta = compare(reports)
    c.write_new(root / 'bilan.json', dict(protocol=c.digest(root / 'protocole.json'), reports=reports, delta=delta))
    a.record('Écarts médians (avec capture − sans capture) • ' + numbers(delta))
    a.record('Empreinte du bilan • ' + c.digest(root / 'bilan.json'))
    thresholds(delta, 'overhead')
    warnings = [i+1 for i, r in enumerate(reports) if r['exit']]
    if warnings:
        a.record('Fermetures anormales après mesure • ' + str(warnings))
    a.show('Trois paires mesurées', 'Copie restaurée. Envoie le bilan et indique les ralentissements éventuels. Aucune autre séance lancée.')


def worker(digest):
    try:
        import msvcrt
        c,_,p=a.load_code()
        with c.plain(a.STORE/'A75_Reprise.lock').open('a+b') as lock:
            lock.seek(0)
            msvcrt.locking(lock.fileno(),msvcrt.LK_NBLCK,1)
            root=c.plain(a.STORE/('A75_Charge_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f')))
            root.mkdir()
            a.logfile=root/'suivi.txt'
            a.record('Résultats locaux • '+str(root))
            a.show('Charge • Vérifications','Laisse Ryujinx et Visionary fermés pendant la relecture.')
            run(c,p,engine(c),root,digest)
    except Exception as exc:
        a.record(traceback.format_exc())
        a.show('Charge • À vérifier',str(exc)+' • Envoie le bilan sans relancer.','#ffb396')
    finally:
        a.messages.put(None)


def main(digest):
    stage='Charge'
    os.environ["GIT_OPTIONAL_LOCKS"]="0"
    import tkinter as tk
    from tkinter import ttk
    check(os.name=='nt' and sys.version_info>=(3,10),'Windows et Python 3.10+ requis')
    win=tk.Tk()
    win.title('Visionary 75   •   '+stage)
    win.geometry('500x216+20+320')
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
    render('Charge • 3 paires','Vérification de la copie en cours.','#a6cbff')
    threading.Thread(target=worker,args=(digest,),daemon=False).start()
    refresh()
    win.mainloop()
