"""Reproduire hors jeu les sorties de l’éditeur pour les séances B et les deux hybrides D2."""
from collections import Counter
from contextlib import redirect_stdout
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory, mkdtemp
from urllib.request import urlopen
import io
import os
import re
import shutil
import sys
import types


INVENTORY = 'befc7883d086b6b66363dd6eac17ea8788c657e9'
READER = 'fd78c040c565fec02aa5550a363b7a19c050f80395958d2c345a01411f65fd8c'
BEFORE = '1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89'
AFTER = '1be485b00715c32311f30b1e097ef46f2245eb1d'
RETAINED = {'A1–A3 avec les mods habituels': 3, 'A5–A6 avec paquets de test': 6,
            'C avec pilote': 9, 'Charge': 7, 'D2 sans paquet': 1}
PENDING = {'B Live': 5, 'B autonome': 7, 'D2 hybrides': 2, 'Éditeur réel': 1}
PROJECT = 'modproject.json'
IDENTITY = 'modproject.visionary-id'
MANIFEST = 'package/runtime_rules.json'
PLUGIN = 'package/plugin.nro'
PRC = 'fighter/mario/param/vl.prc'


def check(ok, message):
    if not ok:
        raise ValueError(message)


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{INVENTORY}/scripts/bsd_composants.py'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    check(sha256(raw).hexdigest() == READER, 'Empreinte du lecteur différente')
    m = types.ModuleType('bsd_composants')
    exec(compile(raw, 'bsd_composants.py', 'exec'), vars(m))
    check((m.BEFORE, m.AFTER) == (BEFORE, AFTER), 'Couple de versions différent')
    return m


def scope(m, ledger, seal):
    check(m.stamp([BEFORE, AFTER, ledger]) == seal, 'Inventaire différent du bilan fourni')
    check(len(ledger) == 41 and Counter(x[0] for x in ledger.values()) == {**RETAINED, **PENDING},
          'Composition de l’inventaire différente')
    kept = {run: row for run, row in ledger.items() if row[0] in RETAINED}
    check(len(kept) == 26, 'Séances à conserver différentes')
    return kept


def archives(b, h, c, store, proof):
    def prior(pattern, key):
        return b.sealed(c, store, 'A75_'+pattern+'_*/bilan.json', key)
    end = prior('Endurance', proof['bilan_charge'])
    short = prior('Charge', c.read(end)['short'])
    link = c.read(c.plain(short.parent/'protocole.json'))['c21']
    flash = prior('D2F', c.read(prior('C21', link))['d2f'])
    pair = b.sealed(c, store, 'A75_D2_*/comparaison.json', c.read(flash)['d2'])
    info = h.d2.inputs(c, c.read(pair)['d1'])
    check(info['candidate'] == proof['archive']['sha256'], 'Référence D1 différente')
    return info, c.plain(flash.parent/'export')


def duplicate(c, src, dest, files):
    for name in files:
        old, new = c.plain(src/name), c.plain(dest/name)
        new.parent.mkdir(parents=True, exist_ok=True)
        with new.open('xb') as f:
            f.write(old.read_bytes())
        check(c.digest(old) == c.digest(new), 'Copie temporaire différente • '+name)


def identical(c, old, new, names):
    files = {}
    for name in names:
        original = c.plain(old/name).read_bytes()
        generated = c.plain(new/name).read_bytes()
        if generated != original:
            first = next((i for i,(a,b) in enumerate(zip(original, generated)) if a != b),
                         min(len(original), len(generated)))
            raise ValueError(f'{new.name} • {name} différent à l’octet {first} • '
                             f'{len(original)} et {len(generated)} octets')
        files[name] = sha256(generated).hexdigest()
    return files


def rust_tests(b, d1):
    marker = 'calls[0].active_end=8;'
    check(d1.RUST.count(marker) == 1, 'Réglage initial du flash différent')
    both = d1.RUST.replace(marker, '''match std::env::var("VISIONARY_D75_FLASH")?.as_str() {
            "0" => { calls[0].active_end=8; }
            "1" => { calls[0].set_ends_early(false); }
            _ => anyhow::bail!("variante D inconnue"),
        }''')
    return {'nro3.rs': b.RUST, 'installation.rs': both}


def editor(local, d1, tests, tmp, result):
    repo = tmp/'s'
    repo.mkdir()
    git = local['checkout'](repo)
    check(git('rev-parse', 'HEAD') == AFTER, 'Version de l’éditeur différente')
    folder = 'src/app/standalone_runtime/'
    for name, body in tests.items():
        path = local['plain'](repo/folder/name)
        with path.open('ab') as stream:
            stream.write(body.encode('utf-8'))
    changed = {folder+name for name in tests}
    check(set(git('diff', '--name-only').splitlines()) == changed, 'Autre changement dans la copie Git')

    def test(name, label, **settings):
        log = result/(label+'.log')
        cmd = ['cargo', '+stable', 'test', '--locked', '--release', '--bin', 'visionary',
               '--target-dir', str(tmp/'target'), name, '--', '--nocapture']
        env = dict(os.environ, CARGO_TERM_COLOR='never', TEMP=str(tmp), TMP=str(tmp), **settings)
        d1.execute(cmd, repo, log, env)
        console = log.read_text('utf-8', errors='replace')
        check('test result: ok. 1 passed; 0 failed' in console, 'Test absent ou répété • '+label)
        return console

    return test


# La première exécution conserve les fichiers d’entrée exacts. La deuxième passe par
# la sauvegarde corrigée, dans un autre dossier, avant de rejouer le même export.
SAVE_B = r'''
#[test]
fn b75_save_projects() {
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("VISIONARY_B75_OUT").unwrap());
    for name in ["B1", "B2", "B3", "B4"] {
        let path = root.join(name).join("modproject.json");
        let dest = root.join("saved").join(name).join("modproject.json");
        let load = |p: &std::path::Path| {
            let mut model: ModProjectFile = serde_json::from_slice(&fs::read(p).unwrap()).unwrap();
            model.migrate().unwrap();
            model
        };
        let model = load(&path);
        shared_export::save_copy(&model, Some(&path), &dest, "assets", false).unwrap();
        let id = crate::mod_project::read_mod_id(&path).unwrap().unwrap();
        assert_eq!(crate::mod_project::read_mod_id(&dest).unwrap(), Some(id));
        assert!(!dest.with_extension("visionary-pending").try_exists().unwrap());
        assert_eq!(serde_json::to_value(&model).unwrap(), serde_json::to_value(load(&dest)).unwrap());
        println!("B75_SAVED {}", name);
    }
}
'''


def package(a, c, origin, folder, project, names):
    files = identical(c, origin, folder, names)
    image = c.plain(origin/PLUGIN).read_bytes()
    check(('nro3-'+BEFORE).encode() in image and a.REV == BEFORE, 'Autre version du paquet archivé')
    a.verify_package(image, (folder/MANIFEST).read_bytes())
    doc = c.read(folder/MANIFEST)
    return dict(project=c.digest(c.plain(origin/project)), identity=doc['id'], revision=doc['revision'],
                archived_nro=sha256(image).hexdigest(), files=files)


def pairs(b, d, c, tmp, test):
    with redirect_stdout(io.StringIO()):
        source = d.b.fixtures(d.a, c, None, cached_only=True)
    root = tmp/'B'
    for case in d.b.CASES:
        duplicate(c, source/case, root/case, [PROJECT, IDENTITY])
        (root/case/'package').mkdir()
    def run(name, label, base, signal):
        log = test(name, label, VISIONARY_B75_OUT=str(base))
        check(re.findall(signal+r' (B[1-4])', log) == list(d.b.CASES), 'Exports incomplets • '+label)

    run('b75_prepare_pairs', 'B', root, 'B75_READY')
    results = {}
    for case in d.b.CASES:
        fresh = root/case
        live = c.read(fresh/'live.json')
        doc = c.read(fresh/MANIFEST)
        d.b.verify_rules(case, live, doc)
        results[case] = package(d.a, c, source/case, fresh, PROJECT,
                                [PROJECT, IDENTITY, 'live.json', MANIFEST])
        print(case, '• commandes Live et manifeste identiques •', len(live), 'règles', flush=True)

    # Le témoin avait été créé à partir du projet et du manifeste B4, sans nouvel identifiant.
    origin = b.unique(d.a.STORE.glob('A75_B_*/temoin.json'), 'Témoin B4').parent/'sans-feu'
    base, control = root/'B4', root/'sans-feu'
    duplicate(c, source/'B4', base, ['package/info.toml'])
    d.b.check_witness(d.a, c, base, origin)
    model, doc = d.b.without_fire(c, base)
    (control/'package').mkdir(parents=True)
    c.write_new(control/PROJECT, model)
    c.write_new(control/MANIFEST, doc)
    results['B4-témoin'] = package(d.a, c, origin, control, PROJECT, [PROJECT, MANIFEST])
    check(results['B4-témoin']['identity'] == results['B4']['identity'], 'Identité du témoin différente')
    print('B4 • témoin sans feu reproduit par dérivation. Réponse négative conservée.', flush=True)

    for case in d.b.CASES:
        (root/'saved'/case/'package').mkdir(parents=True)
    run('b75_save_projects', 'B-sauvegarde', root, 'B75_SAVED')
    run('b75_prepare_pairs', 'B-reouverture', root/'saved', 'B75_READY')
    for case in d.b.CASES:
        saved = root/'saved'/case
        identical(c, root/case, saved, ['live.json', MANIFEST])
        results[case]['saved_project'] = c.digest(c.plain(saved/PROJECT))
    print('B • quatre sauvegardes rouvertes hors jeu, identités et sorties conservées.', flush=True)
    return results


def hybrids(h, c, tmp, test, info, flash):
    d1 = h.d2.d1
    inputs = ['base.json', 'live.nro', 'package/info.toml', 'project/'+IDENTITY,
              *('reference/fighter/'+name+'/param/vl.prc' for name in d1.ARTICLES)]
    results = {}
    for option, (name, origin) in enumerate([('D1', info['work']), ('D2F', flash)]):
        dest = tmp/name
        duplicate(c, origin, dest, inputs)
        def run(phase):
            log = test('d75_offline_resource', name+'-'+phase, VISIONARY_D75_OUT=str(dest),
                       VISIONARY_D75_PHASE=phase, VISIONARY_D75_FLASH=str(option))
            check(log.count('D75_READY '+phase) == 1, 'Contrôle absent • '+name+' '+phase)

        run('prepare')
        d1.staged(c, dest, info, False)
        project = 'project/'+PROJECT
        check(c.read(c.plain(origin/project)) == c.read(c.plain(dest/project)),
              name+' • projet généré différent')
        files = [*inputs, MANIFEST, 'effect.rs', 'package/'+PRC, 'project/romfs/'+PRC,
                 'resource.json', 'prepare.json']
        result = package(d1.a, c, origin, dest, project, files)
        # L’éditeur analyse l’ancien plugin comme fichier de données, sans le lancer.
        duplicate(c, origin, dest, [PLUGIN])
        run('compiled')
        d1.staged(c, dest, info, True)
        result['files'].update(identical(c, origin, dest, ['compiled.json', PLUGIN]))
        result['generated_project'] = c.digest(dest/project)
        results[name] = result
        print(name, '• projet concordant, PRC, script, manifeste et diagnostics identiques.', flush=True)

    f = h.net.flash
    f.verify_delta(c, tmp/'D1', tmp/'D2F', f.original(c, tmp/'D1'))
    print('D2F • seul l’arrêt du flash à la création a été retiré.', flush=True)
    return results


def connect(c, root, tmp, ledger, outputs):
    # Il faut aussi prouver que chaque sortie correspond au projet et au mode du relevé.
    expected = {key: row for key, row in ledger.items() if row[0] in ('B Live','B autonome','D2 hybrides')}
    projects = {value['project']: key for key, value in outputs.items()}
    check(len(expected) == 14 and len(projects) == len(outputs) == 7, 'Séances ou projets ambigus')
    linked = {}
    counts = Counter()
    for path in root.glob('A75_*/*/pilot/plan.json'):
        run = c.read(c.plain(path))['config']['run']
        if run not in expected:
            continue
        label, mode, project, before, registered, finish = expected[run]
        plan = c.load_plan(path.parent)
        last = c.plain(path.with_name('finish.json'))
        check(run not in linked and project in projects and c.digest(last) == finish
              and c.read(last)['plan'] == c.digest(path) and plan['config']['build'] == BEFORE
              and [mode, project, before, registered] == [plan[k] for k in ('mode','project','before','registered')],
              'Séance absente, modifiée ou répétée')
        name = projects[project]
        data = outputs[name]
        if label == 'B Live':
            check(name in ('B1','B2','B3','B4') and mode == 'live' and registered == [],
                  'Mauvais projet Live')
            (step,), = plan['script']['sessions']
            message = step['message']
            check(message['partial_attacks_v1'] is True and message['rules']['hitbox_rules_scoped'] ==
                  c.read(tmp/'B'/name/'live.json'), 'Envoi différent du projet généré • '+name)
        else:
            hybrid = label == 'D2 hybrides'
            check((name in ('D1','D2F')) == hybrid and mode == ('live' if hybrid else 'standalone')
                  and registered == [data['identity']], 'Projet, mode ou identité incompatible • '+name)
            slot = 'Visionary75D' if hybrid else 'Visionary75Parity'
            files = {'plugin.nro':data['archived_nro'], 'runtime_rules.json':data['files'][MANIFEST]}
            if hybrid:
                files[PRC] = data['files']['package/'+PRC]
            check(all(before.get((c.MODS/slot/k).as_posix()) == v for k,v in files.items()),
                  'Fichiers différents du déploiement archivé • '+name)
        linked[run] = [name, label, finish]
        counts[name, label] += 1
    wanted = {(key, 'B Live'): 2 if key == 'B2' else 1 for key in ('B1','B2','B3','B4')}
    wanted.update({(key, 'B autonome'): 3 if key == 'B4' else 1
                   for key in ('B1','B2','B3','B4','B4-témoin')})
    wanted.update({('D1','D2 hybrides'):1, ('D2F','D2 hybrides'):1})
    check(counts == wanted and set(linked) == set(expected), 'Répartition des 14 séances différente')
    return linked


def main(seal, inventory):
    check(all(re.fullmatch('[a-f0-9]{64}', key) for key in (seal,inventory)), 'Deux empreintes requises')
    check(os.name == 'nt' and shutil.which('git') and shutil.which('cargo'),
          'Windows, Git et Cargo requis')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY',
                                            'GIT_COMMON_DIR','GIT_ALTERNATE_OBJECT_DIRECTORIES')),
          'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS'] = '0'
    print('Hors jeu • garde Visionary et Ryujinx fermés. Aucun déploiement.', flush=True)
    m = reader()
    local = m.reader('bsd_ecarts.py').tool('bsd_impact_local.py')
    check((local['BEFORE'],local['AFTER']) == (BEFORE,AFTER), 'Versions différentes')
    temp = local['plain'](Path.home()/'AppData/Local/Temp')
    with redirect_stdout(io.StringIO()):
        root, proof, established = m.compare(seal)
    check(established is True, 'Comparaison du Live non établie')
    b = m.reader('bsd_bilan.py')
    print('Live vérifié • relecture de l’inventaire et des restaurations…', flush=True)
    with TemporaryDirectory(dir=temp, prefix='v75_') as folder:
        tmp = Path(folder)
        tools = tmp/'tools'
        tools.mkdir()
        h,d = b.readers(tools)
        with redirect_stdout(io.StringIO()):
            ledger = m.review(b, h, d, root, proof, established)
            c = sys.modules['campaign']
            info, flash = archives(b, h, c, root, proof)
        kept = scope(m, ledger, inventory)
        check(all(not {info['copy'], info['base'], h.a.REPO}.intersection([p,*p.parents])
                  for p in (c.plain(tmp), c.plain(root))), 'Emplacement des essais à vérifier')
        check(shutil.disk_usage(tmp).free >= 6*2**30, 'Moins de 6 Gio libres pour la compilation')
        result = Path(mkdtemp(dir=root, prefix='A75_Exports_'))
        print('Résultats locaux •', result, flush=True)
        end = c.read(b.sealed(c,root,'A75_Endurance_*/bilan.json',proof['bilan_charge']))
        charge = c.read(b.sealed(c,root,'A75_Charge_*/bilan.json',end['short']))
        exits = {r['run']:r['exit'] for r in charge['reports']+[end['report']]}
        check(set(exits) == {k for k,v in kept.items() if v[0] == 'Charge'}, 'Autres séances de charge')
        record = dict(original=BEFORE, candidate=AFTER, inventory=inventory, comparison=seal,
                      live={k:proof[k]['sha256'] for k in ('archive','temoin','candidat')},
                      retained=kept, charge_exits=exits, replayed=[], pending=PENDING,
                      limits=['A avec les mods et paquets exacts des séances', 'D2 sans paquet témoin seul',
                              'Aucun rejeu ni changement de révision des séances', 'Aucune clôture automatique'])
        c.write_new(result/'perimetre.json',record)
        print('26 séances conservées sur leur version réelle. Sorties de charge anormales après mesure',
              [i for i,x in enumerate(exits.values(),1) if x], flush=True)
        c.closed()
        tests = rust_tests(d.b, h.d2.d1)
        tests['nro3.rs'] += SAVE_B
        print('Compilation des tests de l’éditeur dans un dossier temporaire. Plusieurs minutes possibles.',
              flush=True)
        test = editor(local, h.d2.d1, tests, tmp, result)
        outputs = pairs(b, d, c, tmp, test)
        outputs.update(hybrids(h, c, tmp, test, info, flash))
        linked = connect(c, root, tmp, ledger, outputs)
        c.closed()
        check(c.inventory(info['sd']) == info['before'] == c.inventory(info['source']),
              'Inventaire final différent')
        report = dict(scope=c.digest(result/'perimetre.json'), exports=outputs, sessions=linked,
                      tree=local['TREE'], tests={k:sha256(v.encode()).hexdigest() for k,v in tests.items()},
                      logs={x.name:c.digest(x) for x in result.glob('*.log')}, rebuilt_nro=False,
                      new_sessions=[], editor_restart=False)
        c.write_new(result/'bilan.json', report)
        print('Correspondances vérifiées • 5 Live B, 7 autonomes B et 2 hybrides D2.')
        print('Sept NRO de paquet archivés contrôlés, aucun NRO recompilé. C21 reste distinct.')
        print('Empreinte du bilan •', c.digest(result/'bilan.json'))
    print('Aucune nouvelle séance validée. Copie ce bilan, sans lancer le jeu.')


if __name__ == '__main__':
    try:
        main(*sys.argv[1:])
    except Exception as exc:
        import traceback
        frame = traceback.extract_tb(exc.__traceback__)[-1]
        print('Comparaison interrompue •', type(exc).__name__, str(exc)[:900],
              '•', Path(frame.filename).name, frame.lineno)
        raise SystemExit(1) from None
