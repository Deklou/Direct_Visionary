"""C01 sur la copie BSD. Témoin filmé sans Visionary, analyse du mouvement à part."""
from contextlib import redirect_stdout
from hashlib import sha256
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from urllib.request import urlopen
from zipfile import ZipFile, ZIP_STORED
import io
import json
import math
import os
import re
import shutil
import subprocess
import sys
import time
import types


PIN = '6081890e1bfba0209707139b5243ccef80221989'
READER = '1c2b8abb28f230b81f34dd9d415dfbc59325de331efd37b0260f70f702fc3f71'
CAMERA = '8dec43fcd9d61a1ac8835caf568c085cb0b6efd306669fe77c068984b71f90a1'
RENDERER = '60835e56e3c7ab30b110ace8c67e804fca83958d04c7fceb87b6a73a87015571'
LOCK = '3f49f072c0021f479a059d580cf13c05ee39ffa304bc6ef890af5e6274b965c2'
GAME = ('13.0.5', '01006A800016E000')
GREEN = '#8bf5bb'


def check(ok, message):
    if not ok:
        raise ValueError(message)


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{PIN}/scripts/bsd_c07_lecture.py'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    check(sha256(raw).hexdigest() == READER, 'Lecteur C07 différent')
    x = types.ModuleType('bsd_c07_lecture')
    exec(compile(raw, 'bsd_c07_lecture.py', 'exec'), vars(x))
    return x


def history(ctx, c):
    a = ctx.d.a
    record = a.record
    try:
        a.record = lambda line: None
        with redirect_stdout(io.StringIO()):
            proof = ctx.x.review(ctx.v, ctx, c, ctx.bilan)
    finally:
        a.record = record
    path = ctx.b.sealed(c, a.STORE, 'A75_C07B_*/E3/bilan.json', ctx.bilan)
    run = c.read(path)['run']
    diag = c.digest(c.plain(path.parent/'pilot/diag.txt'))
    check(ctx.m.stamp([ctx.t.BUILD, ctx.bilan, run, diag, proof]) == ctx.relecture,
          'Relecture C07 différente')
    a.record('C07 relu • garde différée confirmée. Bilans antérieurs conservés.')


# Seuls le calcul de pose et ses dépendances locales sont nécessaires.
MANIFEST = """
[package]
name = "c01_geste"
version = "0.1.0"
edition = "2021"
[workspace]
[dependencies]
glam = "=0.28.0"
ssbh_data = { version = "=0.19.0", features = ["serde"] }
motion_lib = { package = "motion_list_rs", version = "=1.5.0" }
hash40 = "=1.3.1"
"""

RUST = r"""
fn debug_enabled() -> bool { false }

fn main() {
    use std::path::PathBuf;
    use hash40::hash40;
    let paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let anim = ssbh_data::anim_data::AnimData::from_file(&paths[0]).expect("animation illisible");
    let skel = ssbh_data::skel_data::SkelData::from_file(&paths[1]).expect("squelette illisible");
    let list = motion_lib::open(&paths[2]).expect("motion_list.bin illisible");
    let dash = list.list.get(&hash40("attack_dash")).expect("attack_dash absent");
    assert!(!dash.animations.is_empty(), "Aucune animation de course");
    let name = paths[0].file_stem().unwrap().to_str().unwrap().to_ascii_lowercase();
    let names = [name.clone(), format!("{name}.nuanmb"), format!("body/c00/{name}.nuanmb")];
    let direct = dash.animations.iter().any(|a| names.iter().any(|s| a.name == hash40(s.as_str())));
    let end = anim.final_frame_index;
    assert!(end.is_finite() && (31.0..=300.0).contains(&end), "longueur inattendue");
    println!("DASH {} {} {} {}", end, direct, dash.animations[0].name.0, hash40(name.as_str()).0);
    for f in 0..=(end.floor() as u32).min(65) {
        let map = compute_bone_world_matrices(&skel, Some(&anim), &[], f as f32);
        for key in ["hip","waist","bust","neck","head","shoulderl","shoulderr","arml","armr",
                    "handl","handr","legl","legr","kneel","kneer","footl","footr","haver","havel",
                    "sword1","sword2","sword","top"] {
            if let Some(matrix) = map.get(key) {
                let v = matrix.col(3);
                println!("{} {} {:.6} {:.6} {:.6}", f, key, v.x, v.y, v.z);
            }
        }
    }
}
"""


def code(c, repo):
    def checked(name, seal):
        data = c.plain(repo/name).read_bytes().replace(b'\r\n', b'\n')
        check(sha256(data).hexdigest() == seal, 'Source locale différente • '+name)
        return data.decode('utf-8')
    source = checked('src/renderer.rs', RENDERER)
    functions = []
    for token in ('fn synthetic_top_matrix(', 'pub fn compute_bone_world_matrices('):
        check(source.count(token) == 1, 'Calcul de pose ambigu')
        start = source.index(token)
        functions.append(source[start:source.index('\n}', start)+2])
    return '\n'.join(functions+[RUST]), checked('Cargo.lock', LOCK)


def assets(c, home):
    base = c.plain(home/'Desktop/fighter/marth')
    body = c.plain(base/'motion/body/c00')
    moves = [c.plain(p) for p in body.glob('*') if p.suffix.lower() == '.nuanmb'
             and 'attackdash' in re.sub('[^a-z0-9]', '', p.stem.lower())]
    check(len(moves) == 1, 'Animation attack_dash absente ou ambiguë')
    paths = [moves[0], c.plain(base/'model/body/c00/model.nusktb'), c.plain(body/'motion_list.bin')]
    check(all(p.is_file() and 32 <= p.stat().st_size <= 64*2**20 for p in paths),
          'Animation, squelette ou index de Marth indisponible')
    for path, tag in zip(paths, (b'MINA', b'LEKS')):
        with path.open('rb') as stream:
            header = stream.read(20)
        check(header[:4] == b'HBSS' and header[16:] == tag, 'Format de ressource différent')
    return paths


def parse_points(text):
    lines = text.splitlines()
    tag, end, matched, stored, actual = lines[0].split()
    check(tag == 'DASH' and 31 <= float(end) <= 300 and matched in ('true', 'false'),
          'Durée ou index illisible')
    poses = []
    for line in lines[1:]:
        index, name, *coords = line.split()
        if int(index) == len(poses):
            poses.append({})
        check(int(index) == len(poses)-1 and name not in poses[-1] and len(coords) == 3,
              'Ordre ou coordonnées des repères incohérents')
        point = [float(v) for v in coords]
        check(all(math.isfinite(v) for v in point), 'Coordonnées invalides')
        poses[-1][name] = point
    check(len(poses) == min(int(float(end)), 65)+1 and
          all({'head','hip','handr','footr'} <= p.keys() for p in poses), 'Repères de Marth absents')
    def arm(p):
        return tuple(round(x-y, 2) for x,y in zip(p['handr'], p['head']))
    check(len({arm(p) for p in poses[:32]}) >= 12, 'Pose fixe ou incomplète')
    return dict(move='attack_dash', end=float(end), direct=matched=='true',
                indexed=int(stored), filename=int(actual), points=poses)


def reference(c, a, root):
    paths = assets(c, Path.home())
    seals = [c.digest(p) for p in paths]
    source, lock = code(c, a.REPO)
    with TemporaryDirectory() as tmp:
        base = c.plain(Path(tmp))
        (base/'src').mkdir()
        (base/'Cargo.toml').write_text(MANIFEST, encoding='utf-8')
        (base/'Cargo.lock').write_text(lock, encoding='utf-8')
        (base/'src/main.rs').write_text(source, encoding='utf-8')
        env = dict(os.environ, CARGO_NET_OFFLINE='true', CARGO_TERM_COLOR='never',
                   CARGO_TARGET_DIR=str(base/'target'), TEMP=str(base), TMP=str(base))
        args = ['cargo', '+stable', 'build', '--offline', '--quiet']
        proc = subprocess.run(args, cwd=base, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=600)
        (root/'calcul.log').write_bytes(proc.stdout)
        check(proc.returncode == 0, 'Calcul des poses indisponible • '+proc.stdout.decode('utf-8','replace')[-850:])
        def packages(raw):
            return set(re.findall(r'(?m)^checksum = "([a-f0-9]{64})"$', raw))
        used = packages((base/'Cargo.lock').read_text('utf-8'))
        check(used and used <= packages(lock), 'Dépendance étrangère à la version testée')
        exe = c.plain(base/'target/debug/c01_geste.exe')
        run = subprocess.run([str(exe), *map(str, paths)], cwd=base, stdin=subprocess.DEVNULL,
                             capture_output=True, timeout=35)
        check(run.returncode == 0, 'Animation non lue • '+run.stderr.decode('utf-8','replace')[-420:])
        points = parse_points(run.stdout.decode('utf-8'))
    check([c.digest(p) for p in paths] == seals, 'Ressources modifiées pendant la lecture')
    points.update(assets=seals, reader=sha256(source.encode()).hexdigest())
    c.write_new(root/'reperes.json', points)
    a.record(f"Marth • {len(points['points'])} poses calculées. Animation {seals[0][:12]}, squelette {seals[1][:12]}.")
    if not points['direct']:
        a.record('Index • attack_dash présent, lien direct au nom du fichier à vérifier • '+
                 str([points['indexed'],points['filename']]))
    return points


# Le processus de capture ne reçoit que le PID de la copie. Le module B4 ouvre
# son HWND par Windows.Graphics.Capture, sans repli sur la capture du bureau.
FILM = r"""
from concurrent.futures import ThreadPoolExecutor
from collections import deque
from contextlib import ExitStack
from hashlib import sha256
from pathlib import Path
import json
import sys
import time
import types


def store(lib, folder, w, h, index, pts, pixels):
    blob = lib.png(w, h, pixels)
    name = f'{index:04}.png'
    with (folder/name).open('xb') as f:
        f.write(blob)
    small = bytearray((w//2)*(h//2)*4)
    for y in range(h//2):
        line = pixels[8*y*w:8*y*w+(w//2)*8]
        for ch in range(4):
            small[4*y*(w//2)+ch:4*(y+1)*(w//2):4] = line[ch::8]
    preview = lib.png(w//2, h//2, small)
    with (folder/'apercu'/name).open('xb') as f:
        f.write(preview)
    return dict(image=name, pts=pts, sha256=sha256(blob).hexdigest(),
                preview=sha256(preview).hexdigest())


def collect(lib, cam, folder, clock):
    frames, pending = [], deque()
    w, h = cam.scale.w, cam.scale.h
    ready = False
    last_pts = begin = None
    opened = last = clock.monotonic()
    with ThreadPoolExecutor(max_workers=2) as pool:
        while True:
            now = clock.monotonic()
            lib.require(not (folder/'annuler').exists(), 'Capture interrompue')
            if begin is None and (folder/'depart').exists():
                begin = now
            if begin is not None and now-begin >= 14:
                break
            lib.require(now-opened < 50 and (begin is None or now-max(begin,last) < 7),
                        'Fenêtre sans nouvelle image')
            result = cam.read()
            if result is None:
                clock.sleep(.002)
                continue
            pts, pixels = result
            lib.require(last_pts is None or pts >= last_pts, 'Horloge de capture inversée')
            if last_pts is not None and pts-last_pts < 215000:
                continue
            if not ready:
                levels = pixels[1::1596]
                if not levels or max(levels)-min(levels) < 40 or max(levels) < 100:
                    continue
                (folder/'pret').touch(exist_ok=False)
                ready = True
            last, last_pts = now, pts
            if begin is None:
                continue
            while pending and (len(pending) >= 16 or pending[0].done()):
                frames.append(pending.popleft().result())
            index = len(frames)+len(pending)
            lib.require(index < 800, 'Horloge incohérente')
            pending.append(pool.submit(store, lib, folder, w, h, index, pts, pixels))
        (folder/'fin').touch(exist_ok=False)
        frames.extend(job.result() for job in pending)
    with (folder/'images.json').open('x') as out:
        json.dump(dict(width=w, height=h, frames=frames), out, separators=(',',':'))


if __name__ == '__main__':
    filename, digest, pid, path = sys.argv[1:]
    data = Path(filename).read_bytes()
    if sha256(data).hexdigest() != digest:
        raise SystemExit('Lecteur d’image différent')
    lib = types.ModuleType('bsd_image')
    exec(compile(data, filename, 'exec'), vars(lib))
    with ExitStack() as stack:
        cam = lib.Camera(stack)
        cam.start(stack, int(pid))
        collect(lib, cam, Path(path), time)
"""


def camera(ctx, c):
    args = ctx.d.b.camera_check()
    path = c.plain(Path(args[-1]))
    check(c.digest(path) == CAMERA, 'Source de capture différente')
    return [sys.executable, '-I', '-B', '-X', 'utf8', '-c', FILM, str(path), CAMERA]


def record(a, root, game, helper):
    folder = root/'images'
    folder.mkdir()
    (folder/'apercu').mkdir()
    with (folder/'camera.log').open('xb') as out:
        cam = subprocess.Popen([*helper, str(game.pid), str(folder)], stdin=subprocess.DEVNULL,
                               stdout=out, stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        until = time.monotonic()+26
        while not (folder/'pret').exists():
            check(cam.poll() is None and game.poll() is None and time.monotonic() < until,
                  'Image du jeu absente. Conserve images/camera.log.')
            time.sleep(.04)
        a.show('Ferme le menu avec +', 'Garde Marth sur place. Attends le vert avant de courir.')
        time.sleep(4)
        for seconds in (3, 2, 1):
            a.show(f'Prépare-toi • {seconds}', 'Au vert, cours à droite, puis appuie une fois sur A en pleine course.')
            time.sleep(1)
        check(game.poll() is None and cam.poll() is None, 'Fenêtre de jeu indisponible')
        (folder/'depart').touch(exist_ok=False)
        a.show('À toi • Une attaque en course',
               'Cours à droite. En pleine course, appuie une fois sur A. Relâche tout et laisse Marth finir.', GREEN)
        until = time.monotonic()+35
        while not (folder/'fin').exists():
            check(game.poll() is None and (cam.poll() is None or (folder/'fin').exists()) and time.monotonic() < until,
                  'Enregistrement interrompu. Garde le dossier images.')
            time.sleep(.1)
        a.show('Fin du geste', 'Ne recommence pas. Les images sont en cours de vérification.')
        check(cam.wait(timeout=45) == 0, 'Images incomplètes. Conserve images/camera.log.')
    finally:
        if cam.poll() is None:
            (folder/'annuler').touch(exist_ok=True)
            try:
                cam.wait(timeout=15)
            except subprocess.TimeoutExpired:
                cam.terminate()
                cam.wait(timeout=10)
        if cam.returncode:
            a.record((folder/'camera.log').read_text('utf-8', errors='replace')[-600:])


def session(a, c, root, sd, exe, helper):
    folder = c.plain(sd.parent/'screenshots')
    previous = {p.name for p in folder.glob('*.png')}
    logs = a.bsd_logs(c, exe.parent)
    key = a.screenshot_key(c, sd.parent)
    console = root/'console-ryujinx.log'
    with console.open('xb') as output:
        game = subprocess.Popen([str(exe), '--root-data-dir', str(sd.parent)], cwd=exe.parent,
                                creationflags=subprocess.CREATE_NEW_CONSOLE, stdin=subprocess.DEVNULL,
                                stdout=output, stderr=subprocess.STDOUT)
    ok = False
    try:
        a.show('C01 • Entraînement en fenêtre',
               'Marth J1, Mario CPU immobile, costumes 1. Terrain d’entraînement. Éloigne-toi à gauche. '
               f'Ouvre +, règle Speed sur 1/4. Menu ouvert, appuie sur {key} une fois. Attends.')
        until = time.monotonic()+900
        while True:
            check(game.poll() is None, 'Copie fermée avant la capture de réglage')
            check(time.monotonic() < until, 'Aucune capture du réglage en 15 minutes')
            shots = a.new_screens(c, folder, previous)
            if shots:
                break
            time.sleep(.35)
        check(len(shots) == 1, 'Plusieurs captures de réglage')
        shot = shots[0]
        with shot.open('rb') as src, (root/'reglage.png').open('xb') as dst:
            shutil.copyfileobj(src, dst)
        check(c.digest(shot) == c.digest(root/'reglage.png'), 'Image de réglage différente')
        a.show('Réglage enregistré', 'Garde le menu ouvert. Ne redimensionne plus la fenêtre.')
        record(a, root, game, helper)
        ok = True
    finally:
        if game.poll() is None:
            detail = ('Rouvre le menu avec +, remets Speed à 1x et ferme la copie. Garde ce panneau ouvert.' if ok else
                      'Essai interrompu. Si nécessaire, remets Speed à 1x. Ferme la copie et garde ce panneau ouvert.')
            a.show('Capture terminée' if ok else 'Capture à vérifier', detail)
        code = game.wait() & 0xFFFFFFFF
        a.record('Sortie BSD '+a.exit_text(code))
        c.write_new(root/'sortie.json', dict(exit=code, captured=ok))
        a.show('Restauration', 'Vérification des fichiers de la copie et de l’installation d’origine.')
    facts = a.identify(c, {console} | (a.bsd_logs(c, exe.parent)-logs), shot)
    return dict(**facts, exit=code, menu=c.digest(root/'reglage.png'), console=c.digest(console))

def film_data(a, c, root):
    folder = c.plain(root/'images')
    data = c.read(c.plain(folder/'images.json'))
    frames = data['frames']
    check(type(frames) is list and 60 <= len(frames) <= 800, 'Séquence trop courte ou incohérente')
    w, h = data['width'], data['height']
    check(type(w) is int and type(h) is int and 2 <= w <= 965 and 2 <= h <= 660,
          'Dimensions de capture incohérentes')
    times = []
    for i, frame in enumerate(frames):
        name = f'{i:04}.png'
        pts = frame['pts']
        check(frame['image'] == name and type(pts) is int and pts >= 0
              and (not times or pts > times[-1]), 'Ordre ou horloge des images incohérents')
        times.append(pts)
        for directory, key, size in ((folder,'sha256',(w,h)), (folder/'apercu','preview',(w//2,h//2))):
            path = c.plain(directory/name)
            check(c.digest(path) == frame[key] and a.complete_png(path), 'Image altérée • '+name)
            with path.open('rb') as stream:
                stream.seek(16)
                dims = tuple(int.from_bytes(stream.read(4), 'big') for _ in range(2))
            check(dims == size, 'Format de capture différent')
    gaps = [(y-x)/10000 for x,y in zip(times,times[1:])]
    seconds = (times[-1]-times[0])/10000000
    distinct = len({f['sha256'] for f in frames})
    check(distinct >= 10 and 2 <= seconds <= 16, 'Durée ou diversité des images insuffisante')
    timing = dict(clock='Windows.Graphics.Capture', unit='100 ns', count=len(times),
                  seconds=seconds, distinct=distinct, median_ms=median(gaps),
                  max_ms=max(gaps), over_100_ms=sum(g > 100 for g in gaps))
    return data, timing


def package(a, c, root, ctx, result, points):
    images, timing = film_data(a, c, root)
    check(c.read(c.plain(root/'reperes.json')) == points and
          [c.digest(p) for p in assets(c, Path.home())] == points['assets'], 'Repères ou fichiers modifiés')
    check(result['game'] == [GAME] and result['screenshot_logged'] is True
          and result['menu'] == c.digest(root/'reglage.png') and a.complete_png(root/'reglage.png')
          and result['console'] == c.digest(root/'console-ryujinx.log'), 'Réglage ou version de Smash à vérifier')
    plugins = ctx.b.plugins(c, root)
    check(plugins == ctx.m.THIRD_PARTY, 'Modules à contrôler • '+str(sorted(plugins)))
    check(c.read(root/'sortie.json') == dict(exit=result['exit'], captured=True),
          'Fin de capture à vérifier')
    # Les aperçus servent à repérer les poses. Ni les horodatages ni le numéro
    # de l’image ne valent un compteur de passages du jeu.
    folder = root/'images'
    output = root/'C01_Marth.zip'
    index = dict(game=GAME[0], title=GAME[1], visionary=False, move='attack_dash',
                 speed_requested='1/4', review='pending', timing=timing, menu=result['menu'],
                 poses=c.digest(root/'reperes.json'), **images)
    entries = {'reglage.png':result['menu'], 'reperes.json':index['poses']}
    entries.update({'apercu/'+f['image']:f['preview'] for f in images['frames']})
    data = json.dumps(index, ensure_ascii=False, allow_nan=False, sort_keys=True).encode('utf-8')
    with ZipFile(output, 'x', compression=ZIP_STORED) as target:
        target.writestr('chronologie.json', data)
        for name in entries:
            base = folder if name.startswith('apercu/') else root
            target.writestr(name, c.plain(base/name).read_bytes())
    with ZipFile(output) as archive:
        check(archive.namelist() == ['chronologie.json', *entries] and archive.read('chronologie.json') == data
              and all(sha256(archive.read(k)).hexdigest() == v for k,v in entries.items()),
              'Archive incomplète ou différente')
    c.write_new(root/'bilan.json', dict(item='C01', review='pending', controller=ctx.t.BUILD,
                previous=ctx.relecture, session=root.name, capture=result, modules=sorted(plugins),
                timing=timing, poses=index['poses'], images=c.digest(folder/'images.json'),
                archive=c.digest(output), reference=c.digest(root/'temoin.json'),
                restoration=c.digest(root/'restored.json')))
    a.record('Smash 13.0.5 • sans Visionary • capture du réglage liée au journal.')
    a.record(f"Fenêtre du jeu • {timing['count']} images sur {timing['seconds']:.3f} s • "
             f"écart médian {timing['median_ms']:.2f} ms, maximum {timing['max_ms']:.2f} ms, "
             f"intervalles > 100 ms • {timing['over_100_ms']}.")
    a.record(f"Archive locale • {output} • {output.stat().st_size/2**20:.1f} Mio")
    a.record('Empreinte du bilan • '+c.digest(root/'bilan.json'))
    alert = ' Sortie BSD anormale après capture.' if result['exit'] else ''
    a.show('C01 • Images à comparer', 'Copie restaurée.'+alert+
           ' Vitesse à vérifier. Envoie le bilan sans relancer. Les images restent locales.', '#ffc891')


def location(a, c, root):
    first = c.plain(a.STORE/'A75_Premier')
    note = c.read(c.plain(first/'backup.json'))
    sd = c.plain(Path(note['sd']))
    source, base, copy = a.isolated(c, sd)
    check(root.parent == a.STORE and not {copy, base, a.REPO}.intersection([root,*root.parents])
          and c.inventory(source) == note['before'], 'Dossier de travail ou installation d’origine différent')
    return dict(sd=sd, source=source, base=base, copy=copy, before=note['before'])


def restore(ctx, c, root, info):
    a = ctx.d.a
    a.restore_originals(c, root, info['sd'], info['before'])
    ctx.b.original_files(a, c, info, root)
    check(c.inventory(info['source']) == info['before'] == c.inventory(info['sd']),
          'Inventaire final différent')
    a.record('Copie restaurée et vérifiée. Inventaire de la source inchangé.')


def run(c, p, root, ctx):
    a, t = ctx.d.a, ctx.t
    check(ctx.stage == 'C01' and root.name.startswith('A75_C01_') and root.parent == a.STORE
          and ctx.d.c1.a is a and a.REV == ctx.e.BEFORE, 'Lecteur ou dossier inattendu')
    c.closed()
    info = location(a, c, root)
    pending = a.unfinished(c, 'C01')
    if pending:
        check(len(pending) == 1, 'Plusieurs restaurations à examiner')
        restore(ctx, c, c.plain(pending[0]), info)
        a.show('C01 • Restauration seule', 'Copie vérifiée. Aucun lancement. Envoie le bilan.')
        return
    check(not any(a.STORE.glob('A75_C01_*/intent.json')), 'C01 déjà préparé. Aucun second lancement.')
    ctx.witness = t.module(t.BUILD, 'tests/nro3/validation/witnesses.py', t.WITNESS_SHA)
    history(ctx, c)
    check(a.REV == ctx.e.BEFORE, 'Lecteur de départ différent après relecture')
    a.show('C01 • Animation de Marth', 'Lecture des poses et contrôle de la capture. Garde les applications fermées.')
    helper = camera(ctx, c)
    points = reference(c, a, root)
    sd, before = info['sd'], info['before']
    exe = t.ensure_setup(a, c, info, root)
    items = a.targets(c)
    remaining = {k:v for k,v in before.items() if not any(Path(k).is_relative_to(rel) for rel in items)}
    quiet = a.a4_quiet(c, sd)
    a.show('C01 • Sauvegarde', 'La copie démarrera seule. Laisse Visionary fermé.')
    saved = a.save_originals(c, root, sd, before, expected='Marth, attaque en course sans contact à vitesse 1/4.')
    try:
        c.closed()
        for rel in items:
            dst = c.plain(root/'ecartes'/rel.name)
            check(not os.path.lexists(dst) and a.contents(c, sd/rel) == saved[rel.name], 'Déplacement refusé')
            (sd/rel).rename(dst)
        check(c.inventory(sd) == remaining and all(not os.path.lexists(sd/rel) for rel in items)
              and all(a.contents(c,root/'ecartes'/rel.name) == saved[rel.name] for rel in items),
              'Un élément Visionary reste présent ou a changé')
        c.write_new(root/'temoin.json', dict(before=remaining, quiet=quiet, exe=c.digest(exe)))
        a.record('Sauvegardes vérifiées. Live, Dr. Mario et Marth écartés sur la copie uniquement.')
        result = session(a, c, root, sd, exe, helper)
        check(c.inventory(sd) == remaining and all(not os.path.lexists(sd/rel) for rel in items)
              and a.a4_quiet(c,sd) == quiet and c.read(root/'temoin.json')['exe'] == c.digest(exe),
              'Activité Visionary ou inventaire modifié')
    finally:
        restore(ctx, c, root, info)
    package(a, c, root, ctx, result, points)


def main(bilan, relecture):
    check(os.name == 'nt' and sys.version_info >= (3,10) and
          all(re.fullmatch('[a-f0-9]{64}', s) for s in (bilan,relecture)),
          'Windows, Python 3.10+ et deux empreintes C07B attendus')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
          'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS'] = '0'
    x = reader()
    v = x.reader()
    z = v.reader()
    t = z.reader()
    e = t.module(t.EXPORTS, 'scripts/bsd_exports.py', t.EXPORT_SHA)
    m = e.reader()
    b = m.reader('bsd_bilan.py')
    with TemporaryDirectory() as temp:
        h, d = b.readers(Path(temp))
        ctx = types.SimpleNamespace(stage='C01', title='C01 • Marth sans Visionary',
                                    x=x, v=v, z=z, t=t, e=e, m=m, b=b, h=h, d=d,
                                    bilan=bilan, relecture=relecture)
        d.c1.run = run
        d.c1.main(ctx)


if __name__ == '__main__':
    main(*sys.argv[1:])
