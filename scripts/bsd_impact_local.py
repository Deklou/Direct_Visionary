"""Comparer les Live hors jeu. Garder un témoin compilé au même endroit en cas d’écart."""
from ast import literal_eval
from contextlib import redirect_stdout
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import stat
from struct import unpack_from
import subprocess
import sys
import tempfile
from urllib.request import urlopen


BEFORE = '1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89'
AFTER = '1be485b00715c32311f30b1e097ef46f2245eb1d'
TREE = '73f40740384560e7add62ae0b70e5170de77c1af'
TOOLS = '05c29e82a861f34c35c77f129a37ab42e1fd74f1'
READER = '19177ce8442e17bad9f41e3d9f525ed5c324c34190d07044bf9ef67c4aa7faf7'
CHANGES = {'src/mod_export.rs', 'src/mod_project.rs', 'src/app/standalone_runtime/shared_export.rs',
           *(f'tests/nro3/validation/{name}' for name in
             ('closure.py','witnesses.py','test_witnesses.py','README.md'))}


def check(condition, message):
    if not condition:
        raise ValueError(message)


def digest(data):
    return sha256(data).hexdigest()


def plain(path):
    for p in (path, *path.parents):
        check(not p.is_symlink() and not (getattr(p.lstat(), 'st_file_attributes', 0)
              & stat.FILE_ATTRIBUTE_REPARSE_POINT), 'Chemin redirigé')
    return path


def json_file(path):
    return json.loads(plain(path).read_text('utf-8-sig'))


def locate(store, pattern, expected):
    check(re.fullmatch('[0-9a-f]{64}', expected), 'Empreinte invalide')
    found = [p for p in store.glob(pattern) if digest(plain(p).read_bytes()) == expected]
    check(found, 'Archive non retrouvée • '+pattern)
    return found[0]


def campaign(store, seal):
    end = locate(store, 'A75_Endurance_*/bilan.json', seal)
    summary = json_file(end)
    short = locate(store, 'A75_Charge_*/bilan.json', summary['short'])
    pairs = json_file(short)
    results = [*pairs['reports'], summary['report']]
    check(len(results) == 7 and len({x['run'] for x in results}) == 7, 'Sept séances distinctes requises')
    modes = ['off', 'live']*3
    paths = [short.parent/f'essai-{i}-{mode}'/'pilot' for i,mode in enumerate(modes,1)]
    paths.append(end.parent/'session'/'pilot')
    tags = set()
    for path, meta in [(end,summary),(short,pairs)]:
        protocol = path.parent/'protocole.json'
        check(digest(plain(protocol).read_bytes()) == meta['protocol'], 'Protocole modifié')
        data = json_file(protocol)
        check(data['build'] == BEFORE, 'Protocole étranger')
        tags.add(data['live'])
    check(len(tags) == 1, 'Plusieurs Live dans la charge')
    live = tags.pop()
    for path, result in zip(paths,results):
        p = json_file(path/'plan.json')
        installed = [v for k,v in p['before'].items() if k.endswith('/plugins/lib_effect_viewer.nro')]
        check(installed == [live] and p['config']['build'] == BEFORE and p['config']['run'] == result['run'],
              'Binaire ou séance de charge différent')
    ref = locate(store, 'A75_D1_*/live.nro', live).read_bytes()
    check(('nro3-'+BEFORE).encode() in ref, 'Révision du Live non confirmée')
    return ref, paths, [x['metrics'] for x in results]


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{TOOLS}/scripts/bsd_impact.py'
    with urlopen(url, timeout=30) as reply:
        data = reply.read()
    check(digest(data) == READER, 'Comparateur modifié')
    scope = {'__name__':'impact'}
    exec(compile(data,'bsd_impact.py','exec'), scope)
    return scope['describe_diff']


def checkout(repo):
    def git(*args):
        return subprocess.check_output(['git', *args], cwd=repo, text=True, timeout=240,
                                       env=dict(os.environ,GIT_TERMINAL_PROMPT='0')).strip()
    check(repo.name == 's' and not any(plain(repo).iterdir()), 'Espace temporaire non vide')
    git('init','--quiet')
    git('config','--local','core.longpaths','true')
    git('fetch','--quiet','--no-tags','--depth=2','https://github.com/Deklou/Direct_Visionary.git', AFTER)
    check(git('rev-parse',AFTER+'^{tree}') == TREE and git('rev-parse',AFTER+'^') == BEFORE,
          'Arbre ou parent inattendu')
    check(set(git('diff','--name-only',BEFORE,AFTER).splitlines()) == CHANGES, 'Autres changements détectés')
    git('checkout','--quiet','--detach',AFTER)
    check(git('rev-parse','HEAD') == AFTER and not git('status','--porcelain'), 'Copie Git inattendue')
    return git


def compile_live(repo, revision):
    check(revision in (BEFORE,AFTER), 'Révision imprévue')
    off = repo.parent/'off.txt'
    if revision == AFTER:
        with off.open('x',encoding='ascii') as f:
            f.write('acmd\n')
    check(plain(off).read_text('ascii') == 'acmd\n', 'Profil de compilation modifié')
    def linux(path):
        value = plain(path).as_posix()
        check(re.fullmatch('[A-Za-z]:/[^\r\n]+',value), 'Lecteur Windows non reconnu')
        return shlex.quote('/mnt/'+value[0].lower()+value[2:])
    root = repo/'plugins/slight_replica'
    targets = (root/'target', repo/'target')
    check(not any(os.path.lexists(t) for t in targets), 'Répertoire de compilation déjà présent')
    cmd = (f'cd {linux(root)} && git rev-parse HEAD | grep -Fxq {revision} && '
           'unset VISIONARY_RUNTIME_RULES VISIONARY_STANDALONE_SOURCE && '
           'CARGO_TERM_COLOR=never CARGO_TARGET_DIR=target '
           f'python3 tools/build_plugin.py --debug-off {linux(off)}')
    subprocess.run(['wsl.exe','--','bash','-lc',cmd], cwd=root, check=True, stdin=subprocess.DEVNULL)
    subprocess.run(['git','diff','--exit-code','--quiet','HEAD','--'],cwd=repo,check=True)
    release = Path('aarch64-skyline-switch/release/lib_effect_viewer.nro')
    found = [t for t in targets if (t/release).is_file()]
    check(len(found) == 1, 'Sortie Live absente ou ambiguë dans les deux dossiers de compilation')
    target, = found
    image = plain(target/release).read_bytes()
    check(image == plain(target/'output'/release.name).read_bytes(), 'Les deux sorties du compilateur diffèrent')
    other = BEFORE if revision == AFTER else AFTER
    check(('nro3-'+revision).encode() in image and other.encode() not in image
          and b'visionary_register_v1' in image, 'Live non identifié ou révisions mélangées')
    print('Sortie vérifiée •', (target/release).relative_to(repo).as_posix(),flush=True)
    return image, target


def order(lines):
    # La seconde représentation du numéro de version doit conserver l’ordre des caractères.
    marker = 'Constantes de révision '
    match, = [line for line in lines if line.startswith(marker)]
    moves = literal_eval(match[len(marker):].split(' paires complètes ',1)[0])
    return (len(moves) == 20 and ''.join(m[3] for m in moves) == BEFORE
            and ''.join(m[4] for m in moves) == AFTER and [m[2] for m in moves] == [0,16,32,48]*5)


def info(blob, rev):
    return dict(sha256=digest(blob), taille=len(blob),
                positions=[m.start() for m in re.finditer(rev.encode(),blob)],
                marqueurs=[m.start() for m in re.finditer(('nro3-'+rev).encode(),blob)])


def layout(image):
    if len(image) < 128 or image[16:20] != b'NRO0':
        return None
    start, size, const, length = unpack_from('<IIII',image,32)
    if start == 0 and 128 <= size == const <= const+length <= len(image):
        return const, const+length


def delta(a,b):
    # Ces nombres situent les différences, sans en accepter aucune par défaut.
    bounds = layout(a)
    if not bounds or bounds != layout(b) or len(a) != len(b):
        return {'structure':'différente ou illisible'}
    cuts = [0,64,96,128,*bounds,len(a)]
    names = ('début','identifiant','en-tête','code','constantes','suite')
    return {key:sum(x != y for x,y in zip(a[i:j],b[i:j])) for key,i,j in zip(names,cuts,cuts[1:])}


def evaluate(compare, a, b):
    with redirect_stdout(io.StringIO()) as log:
        try:
            ok = compare(a,b,BEFORE,AFTER)
            ok = ok and order(log.getvalue().splitlines())
            check(a.count(('nro3-'+BEFORE).encode()) == b.count(('nro3-'+AFTER).encode()) == 1,
                  'Nombre de marqueurs inattendu')
            reason = '' if ok else 'Écarts non attribués ou révisions dans un ordre inattendu'
        except (ValueError,SyntaxError,IndexError) as err:
            ok, reason = False, str(err)
    return dict(strict=ok, raison=reason, ecarts=delta(a,b), details=log.getvalue().splitlines())


def paths_in_constants(a,b,repo):
    # Indice descriptif seulement. Le verdict strict utilise toujours les originaux.
    bounds = layout(a)
    if not bounds or bounds != layout(b) or len(a) != len(b):
        return {}
    def prefix(path):
        value = path.as_posix()
        return ('/mnt/'+value[0].lower()+value[2:]+'/').encode()
    origin = prefix(Path.home()/'Desktop/Direct_Visionary_Test')
    temp = prefix(repo)
    start, end = bounds
    def offsets(blob, pattern):
        return [start+m.start() for m in re.finditer(re.escape(pattern),blob[start:end])]
    old, new = offsets(a,origin), offsets(b,temp)
    same = set(old).intersection(new) if len(origin)==len(temp) else set()
    changed = sum(x!=y for x,y in zip(origin,temp))
    return dict(origine=len(old), temporaire=len(new), positions_communes=len(same),
                octets_chemins=len(same)*changed)


def save(out,name,blob):
    path = out/name
    with path.open('xb') as f:
        f.write(blob)
    check(plain(path).read_bytes() == blob, 'Copie locale non confirmée')


def brief(label, result):
    print(label,'•', 'écarts attribués' if result['strict'] else result['raison'], '•',result['ecarts'])
    for line in result['details']:
        if line.startswith(('Écarts par catégorie','Positions non classées')):
            print(line[:200])


def run_pair(repo,git,out,ref,compare,seal):
    report = dict(avant=BEFORE, apres=AFTER, bilan_charge=seal, archive=info(ref,BEFORE))
    candidate, target = compile_live(repo, AFTER)
    save(out, 'candidat.nro', candidate)
    report['candidat'] = info(candidate,AFTER)
    result = report['direct'] = evaluate(compare,ref,candidate)
    if not result['strict']:
        print('Comparaison directe •',result['raison'],flush=True)
        print('Contrôle automatique • compilation de la révision précédente au même endroit.',flush=True)
        # Seule la sortie neuve de cette compilation temporaire est écartée.
        with tempfile.TemporaryDirectory(dir=repo.parent) as tmp:
            plain(target).rename(Path(tmp)/'target')
        check(not git('status','--porcelain','--ignored'), 'Résidu de la première compilation')
        git('checkout','--quiet','--detach',BEFORE)
        check(git('rev-parse','HEAD') == BEFORE and not git('status','--porcelain','--ignored'),
              'Révision témoin modifiée')
        control, location = compile_live(repo,BEFORE)
        check(location == target, 'Répertoires de compilation différents')
        save(out,'temoin.nro',control)
        report['temoin'] = info(control,BEFORE)
        report['archive_identique'] = ref == control
        report['reproduction'] = delta(ref,control)
        report['chemins'] = paths_in_constants(ref,control,repo)
        report['paire'] = evaluate(compare,control,candidate)
    return report


def summary(report):
    for name in ('archive','candidat','temoin'):
        if name in report:
            item = report[name]
            print(name,'•',item['sha256'],'•',item['taille'],'octets • révision',item['positions'],
                  '• marqueurs',item['marqueurs'])
    brief('Archive et candidat',report['direct'])
    if 'paire' in report:
        print('Archive identique au témoin •',report['archive_identique'],'•',report['reproduction'])
        print('Chemins dans les constantes •',report['chemins'])
        brief('Deux compilations au même endroit', report['paire'])
    print('Comparaison directe •', 'écarts attribués' if report['direct']['strict'] else 'non établie',
          '• Aucune séance reclassée.')



def main(seal):
    check(os.name == 'nt', 'Windows et WSL requis')
    check(shutil.which('git') and shutil.which('wsl.exe'), 'Git et WSL requis')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
          'Contexte Git externe')
    store = plain(Path.home()/'Desktop/Visionary_Test/validation')
    base = plain(Path.home()/'AppData/Local/Temp')
    check(shutil.disk_usage(base).free >= 5*2**30, 'Moins de 5 Gio de libres pour la compilation')
    print('Hors jeu • lecture des archives de charge. Aucune installation.',flush=True)
    ref, paths, metrics = campaign(store, seal)
    compare = reader()
    # Chemin court pour limiter les variations de longueur des chaînes de compilation.
    with tempfile.TemporaryDirectory(dir=base, prefix='') as tmp:
        repo = Path(tmp)/'s'
        repo.mkdir()
        print('Téléchargement de la révision vérifiée dans un dossier temporaire.',flush=True)
        git = checkout(repo)
        directory = repo/'tests/nro3/validation'
        sys.path.insert(0,str(directory))
        import endurance
        check(Path(endurance.__file__).resolve().parent == directory, 'Lecteur de charge inattendu')
        check(endurance.compare_load(paths, BEFORE) == metrics, 'Anciennes mesures différentes')
        print('Sept séances relues sur leur révision. Compilation du Live uniquement.',flush=True)
        out = Path(tempfile.mkdtemp(dir=store,prefix='A75_Comparaison_'))
        print('Dossier local •',out,flush=True)
        report = run_pair(repo,git,out,ref,compare,seal)
        check(campaign(store,seal) == (ref,paths,metrics), 'Référence modifiée')
    data = json.dumps(report,ensure_ascii=False,indent=2).encode('utf-8')
    save(out,'bilan.json',data)
    print('Bilan local •',out.name,'•',digest(data))
    summary(report)
    if not report['direct']['strict']:
        raise SystemExit(1)


if __name__ == '__main__':
    try:
        main(sys.argv[1])
    except Exception as error:
        print('Comparaison non établie •',type(error).__name__,str(error)[:250])
        raise SystemExit(1) from None
