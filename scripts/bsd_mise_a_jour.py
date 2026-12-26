"""Mise à jour BSD après la fusion de la #76, sans lancer Visionary ni Ryujinx."""
from datetime import datetime
from hashlib import sha256
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryDirectory
import json
import os
import re
import shutil
import stat
import subprocess
import sys

MERGE = '9e1869109f7d99a5dc5c237d6d5bca6e651a9f81'
TEST = '52c9c4b6d630945d93a45329b250de90f6f02723'
TREE = '773bd0194906ac492d1f0d961fc2fb1845c2be59'
SYNC = '83ea03a4be800cd543814225a3495fb3447ab6d768f379cf86d26e838b1a5a5e'
DEV = '9daa5373e717a2dae63a207367dfbb9e5d891689c79f108d990a0a9b8f00ae3b'
DESKTOP = Path.home() / 'Desktop'
REPO = DESKTOP / 'Direct_Visionary_Test'
DATA = DESKTOP / 'Visionary_Test'
BSD = Path('C:/Emulateurs/Ryujinx-1.1.1403-bsd-test-win-x64')
SD = BSD / 'portable/sdcard'
PLUGINS = 'atmosphere/contents/01006A800016E000/romfs/skyline/plugins'
LIVE = PLUGINS + '/lib_effect_viewer.nro'
OFF = 'slight/debug/off.txt'
PRIORITY = 'slight/visionary-priorities-v1.json'
PS = ['powershell.exe', '-NoProfile', '-NonInteractive']


def check(ok, message):
    if not ok:
        raise ValueError(message)


def plain(p):
    for item in (p, *p.parents):
        if os.path.lexists(item):
            st = item.lstat()
            check(not stat.S_ISLNK(st.st_mode) and not getattr(st, 'st_file_attributes', 0) & 1024,
                  f'Lien ou jonction à vérifier • {item}')
    return p


def digest(p):
    h = sha256()
    with plain(p).open('rb') as f:
        for chunk in iter(lambda: f.read(1048576), b''):
            h.update(chunk)
    return h.hexdigest()


def read(p, expected):
    data = plain(p).read_bytes()
    check(sha256(data).hexdigest() == expected, f'Empreinte différente • {p.name}')
    return json.loads(data)


def record(p, data):
    with plain(p).open('x', encoding='utf-8') as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
        f.flush()
        os.fsync(f.fileno())


def closed():
    cmd = "if (Get-Process Ryujinx*,visionary -ErrorAction SilentlyContinue) { exit 1 }; exit 0"
    check(subprocess.run(PS + ['-Command', cmd]).returncode == 0,
          'Ferme Visionary et Ryujinx et garde-les fermés pendant toute la mise à jour.')


def inventory():
    check(plain(SD/OFF).read_text('utf-8-sig').strip().lower() == 'acmd'
          and not os.path.lexists(SD/'slight/validation-v1.json'), 'Profil différent ou mesure armée')
    files = [SD/OFF]
    if os.path.lexists(SD/PRIORITY):
        files.append(SD/PRIORITY)

    def visit(folder):
        for p in plain(folder).iterdir():
            if plain(p).is_dir():
                visit(p)
            else:
                check(p.is_file(), f'Entrée inattendue • {p.name}')
                files.append(p)
    for folder in (PLUGINS, 'ultimate/mods'):
        visit(SD/folder)
    return {f.relative_to(SD).as_posix(): digest(f) for f in files}


def reference(seal):
    store = plain(DATA/'validation')
    matches = [p for p in store.glob('A76_Edition_*/bilan.json') if digest(p) == seal]
    check(len(matches) == 1, 'Bilan de la séance #76 absent ou ambigu')
    root = matches[0].parent
    result = read(matches[0], seal)
    proof = read(root/'preparation.json', result['setup'])
    restored = read(root/'retabli.json', result['backup'])
    state = read(root/'session/restored.json', restored['restoration'])
    check(result['build'] == proof['build'] == restored['build'] == TEST
          and result['tree'] == proof['tree'] == TREE and result['exit'] == 0 and result['undo'] == 'oui'
          and [m['delta'] for m in result['report']['measured']] == [[12.], [6.], [12.]]
          and state['before'] == state['after'], 'Révision, coups ou restauration à vérifier')
    plugin = root/'live.nro'
    check(digest(plugin) == digest(root/'session/live.nro') == proof['live']
          and set(re.findall(rb'nro3-[a-f0-9]{40}', plugin.read_bytes())) == {b'nro3-'+TEST.encode()},
          'Le Live ne correspond pas à la séance')
    exe = json.loads(plain(store/'A75_Premier/copie.json').read_bytes())['Ryujinx.exe']
    check(digest(BSD/'Ryujinx.exe') == exe, 'Version de Ryujinx BSD différente')
    return plugin, proof['live'], state['before']


def git(*args):
    return subprocess.check_output(['git', *args], cwd=REPO, text=True, timeout=100,
                                   stdin=subprocess.DEVNULL).rstrip('\r\n')


def scripts():
    def source(name):
        return plain(REPO/name).read_text('utf-8-sig').rstrip('\n') + '\n'
    dev = source('dev.ps1')
    lines = re.findall(r"(?m)^\$portable = '([^'\n]+)'$", dev)
    check(len(lines) == 1 and Path(lines[0]) == BSD/'portable', 'Cible BSD différente dans dev.ps1')
    stock = dev.replace(lines[0], r'C:\Emulateurs\Ryujinx_Modding\portable')
    check(sha256(stock.encode()).hexdigest() == DEV and sha256(source('sync.ps1').encode()).hexdigest() == SYNC,
          'Scripts locaux différents de ceux contrôlés pour la #76')
    return dev


def repository(synced=False):
    plain(REPO/'.git')
    check(Path(git('rev-parse', '--show-toplevel')) == REPO, 'Dépôt inattendu')
    origin = git('remote', 'get-url', 'origin').lower()
    check(re.fullmatch(r'(https://github\.com/|git@github\.com:|ssh://git@github\.com/)deklou/direct_visionary(\.git)?/?',
                       origin), 'Dépôt distant à vérifier')
    changes = git('status', '--porcelain=v1', '--untracked-files=normal', '--ignore-submodules=none')
    check(changes == ' M dev.ps1', 'État Git à vérifier • ' + str(changes.splitlines()[:5]))
    if synced:
        check(git('branch', '--show-current') == 'main'
              and git('rev-parse', 'HEAD') == git('rev-parse', 'refs/remotes/origin/main') == MERGE
              and git('rev-parse', 'HEAD^2') == TEST
              and git('rev-parse', 'HEAD^{tree}') == git('rev-parse', TEST+'^{tree}') == TREE,
              'La version locale ne correspond pas à la fusion contrôlée')
        check(plain(REPO/'plugins/slight_replica/Cargo.toml').is_file(), 'Sources pour l’export manquantes')
    return scripts()


def duplicate(src, dst, expected):
    with plain(src).open('rb') as f, plain(dst).open('xb') as out:
        shutil.copyfileobj(f, out)
        out.flush()
        os.fsync(out.fileno())
    check(digest(dst) == expected == digest(src), 'Sauvegarde différente • '+src.name)


def build(dest, log):
    print('Compilation de l’éditeur depuis main • plusieurs minutes possibles. Laisse les applications fermées.', flush=True)
    env = {k:v for k,v in os.environ.items() if not k.upper().startswith('VISIONARY_')}
    cmd = ['cargo', '+stable', 'build', '--locked', '--release', '--bin', 'visionary', '--target-dir', str(dest)]
    with log.open('xb') as f:
        status = subprocess.run(cmd, cwd=REPO, env=env, stdout=f, stderr=subprocess.STDOUT)
    if status.returncode:
        print(log.read_text('utf-8', errors='replace')[-1500:])
        raise ValueError(f'Compilation en échec • {log}')
    image = plain(dest/'release/visionary.exe')
    data = image.read_bytes()
    # L’export autonome cherche plugins/slight_replica sous CARGO_MANIFEST_DIR.
    check(data[:2] == b'MZ' and REPO.as_posix().encode().lower() in data.lower().replace(b'\\', b'/')
          and b'nro3_status_v1' in data, 'Éditeur, protocole ou chemin des sources à vérifier')
    return image, sha256(data).hexdigest()


def replace(src, dst, old, new):
    # La copie de préparation et sa destination sont sur le même volume.
    t = NamedTemporaryFile(dir=plain(dst.parent), prefix='.v76_', suffix='.tmp', delete=False)
    temp = Path(t.name)
    try:
        with t:
            with plain(src).open('rb') as f:
                shutil.copyfileobj(f, t)
            t.flush()
            os.fsync(t.fileno())
        check(digest(temp) == new and digest(dst) == old, 'Fichier modifié pendant la préparation • '+dst.name)
        os.replace(temp, dst)
    finally:
        temp.unlink(missing_ok=True)


def install(folder, changes, before, dev):
    def verify():
        check(repository(True) == dev, 'Configuration BSD modifiée')
        for src, dst, old, new in changes:
            check(digest(folder/dst.name) == old and digest(src) == new, 'Sauvegarde ou candidat différent')
        closed()
    verify()
    check(inventory() == before and all(digest(dst) == old for _, dst, old, _ in changes),
          'Installation modifiée depuis la vérification')
    expected = dict(before)
    expected[LIVE] = changes[1][3]
    record(folder/'installation.json', dict(main=MERGE, tree=TREE, before=before,
           files=[dict(name=dst.name, old=old, new=new) for _, dst, old, new in changes]))
    try:
        for src, dst, old, new in changes:
            closed()
            replace(src, dst, old, new)
            check(digest(dst) == new, 'Écart après remplacement • '+dst.name)
        verify()
        check(inventory() == expected and all(digest(dst) == new for _, dst, _, new in changes),
              'Contrôle final des deux fichiers ou des mods en échec')
        record(folder/'verification.tmp', dict(main=MERGE, build=TEST, after=expected,
               editor=changes[0][3], live=changes[1][3]))
        (folder/'verification.tmp').rename(folder/'verifie.json')
    except BaseException:
        problems = []
        for _, dst, old, new in reversed(changes):
            try:
                current = digest(dst)
                if current != old:
                    check(current == new, 'Modification externe')
                    closed()
                    replace(folder/dst.name, dst, new, old)
                check(digest(dst) == old, 'Restauration à vérifier')
            except BaseException as exc:
                problems.append(dst.name+' • '+str(exc))
        check(not problems, f'Restauration manuelle à vérifier dans {folder} • {problems}')
        print('Ancien éditeur et ancien Live vérifiés après retour arrière.')
        raise


def update(seal, old_exe):
    print('Visionary #76 • Garde Visionary et Ryujinx fermés. Aucun lancement.', flush=True)
    closed()
    dev = repository()
    plugin, live, before = reference(seal)
    editor, target = REPO/'target/release/visionary.exe', SD/LIVE
    check(inventory() == before and live != before[LIVE] and digest(editor) == old_exe,
          'Installation différente du dernier inventaire. Aucun remplacement.')
    check(git('ls-remote', '--exit-code', 'origin', 'refs/heads/main').split() == [MERGE, 'refs/heads/main'],
          'main a changé depuis le contrôle de fusion')
    temp = plain(Path.home()/'AppData/Local/Temp')
    check(shutil.disk_usage(temp).free >= 8*2**30, 'Prévoir 8 Gio libres pour compiler l’éditeur')
    folder = plain(DATA/'backups'/datetime.now().strftime('NRO3_76_%Y%m%d_%H%M%S_%f'))
    folder.mkdir(parents=True)
    print('Sauvegardes locales •', folder, flush=True)
    for p, expected in ((editor, old_exe), (target, before[LIVE]), (REPO/'dev.ps1', digest(REPO/'dev.ps1'))):
        duplicate(p, folder/p.name, expected)
    record(folder/'origine.json', dict(head=git('rev-parse','HEAD'), branch=git('branch','--show-current'),
           editor=old_exe, live=before[LIVE], dev=digest(folder/'dev.ps1'), session=seal))
    print('Les trois sauvegardes sont vérifiées. Synchronisation de main avec sync.ps1.', flush=True)
    closed()
    check(repository() == dev, 'Dépôt modifié pendant la sauvegarde')
    subprocess.run(PS + ['-ExecutionPolicy','Bypass','-File',str(REPO/'sync.ps1')], cwd=REPO, check=True)
    check(repository(True) == dev, 'Configuration BSD modifiée pendant la synchronisation')
    print('main •', MERGE, '• même contenu que la séance • dev.ps1 BSD préservé.')
    with TemporaryDirectory(dir=temp, prefix='v76_', ignore_cleanup_errors=True) as out:
        image, exe = build(Path(out), folder/'compilation.log')
        print('Chemin des sources vérifié. Contrôle avant remplacement.', flush=True)
        install(folder, [(image,editor,old_exe,exe), (plugin,target,before[LIVE],live)], before, dev)
    print('Éditeur recompilé •', exe)
    print('Live de la séance •', live, '• révision', TEST[:12])
    print('Deux fichiers vérifiés. Autres plugins, mods, profil et priorités inchangés.')
    print('Mise à jour vérifiée •', folder/'verifie.json')
    print('Copie ce bilan. Aucun lancement effectué.')


def main():
    check(os.name == 'nt' and sys.version_info >= (3,10) and len(sys.argv) == 3
          and all(re.fullmatch('[a-f0-9]{64}', s) for s in sys.argv[1:]), 'Windows, Python 3.10+ et deux empreintes attendus')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY',
          'GIT_COMMON_DIR','GIT_ALTERNATE_OBJECT_DIRECTORIES','CARGO_BUILD_TARGET','CARGO_BUILD_BUILD_DIR')),
          'Contexte Git ou compilation externe à vérifier')
    os.environ.update(GIT_OPTIONAL_LOCKS='0', GIT_NO_REPLACE_OBJECTS='1', GIT_TERMINAL_PROMPT='0')
    update(*sys.argv[1:])


if __name__ == '__main__':
    try:
        main()
    except (Exception, KeyboardInterrupt) as error:
        print('Mise à jour non confirmée •', type(error).__name__, error)
        sys.exit('Garde les applications fermées et envoie le bilan sans relancer.')
