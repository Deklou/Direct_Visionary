"""Parité sur BSD. Un projet V25, deux chemins de production, deux démarrages indépendants."""
from pathlib import Path
from queue import Queue
from collections import defaultdict
import hashlib
import json
import math
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import zipfile
import zlib

ARCHIVE = 'PR63_Session_a092b7e4'
SOURCES = (
    ('01_Continu_R4', '8cadf202b58ac8f0047ef3ba10e43040ddf40090ff058f8688406854edb20dc7'),
    ('02_Deux_frappes_R8', 'eadb98fe7b9defed4bf2145b49932ccd4801f91504a49e8542021c931c2d250a'),
)
CASES = ('B1','B2','B3','B4')
MOD = 'Visionary75Parity'
MODES = ('live','standalone')
TAGS = {'live':'Live seul','standalone':'Autonome seul'}
A_CHECKER = 'bf5316171c8d301382779f202e98fb982c97c281152c7c1c0bfae574a08976ed'
H = 'hitbox_rules_scoped'
# Le premier lanceur B produit les mêmes fichiers. Les preuves de jeu restent liées au lecteur exact.
FIRST_B = ['e214439c6018086ccb133eb96f45b55ea03ead17b84f74966c726950dd7aebe5',
           '08c62a270e1a8e1a282777ff227e975d94c77e022a7109c0d83e41ea16d5c330']
MARIO_CHECKER = [FIRST_B[0], '64104ca8caba64a909cec69ae9a09ebf534293690b26e22ef2cecc6243c432df']
PLACEMENT_CHECKER = [FIRST_B[0], '7e0142d44c04aecc97552be82d50af51b5af591b98faa928c82c0082e4e313f7']
ZELDA_CHECKER = [FIRST_B[0], '4c4054217676023187393de5943dfd456811ee702fe0b564b1f55b3fe288b03f']
PROJECT_READERS = (FIRST_B,MARIO_CHECKER,PLACEMENT_CHECKER,ZELDA_CHECKER)


def check(ok, message):
    if not ok:
        raise ValueError(message)


def hash40(name):
    return len(name) << 32 | zlib.crc32(name.encode('ascii'))


def prompt(a, function):
    result = Queue()
    def task(win):
        try:
            result.put(function(win))
        except Exception as error:
            result.put(error)
    a.messages.put(task)
    answer = result.get()
    if isinstance(answer, Exception):
        raise answer
    return answer


def read_projects(path):
    if path.is_file():
        with zipfile.ZipFile(path) as z:
            paths = [name + '/modproject.json' for name,_ in SOURCES]
            check(all(z.getinfo(k).file_size < 500000 for k in paths), 'Taille de projet inattendue')
            blobs = [z.read(k) for k in paths]
    else:
        paths = [path/name/'modproject.json' for name,_ in SOURCES]
        check(all(p.stat().st_size < 500000 for p in paths), 'Taille de projet inattendue')
        blobs = [p.read_bytes() for p in paths]
    check([hashlib.sha256(b).hexdigest() for b in blobs] == [h for _,h in SOURCES],
          'Les deux projets V25 ne sont pas ceux de la séance #63')
    return [json.loads(b) for b in blobs]


def find_projects(a):
    for root in (Path.home()/'Downloads', a.REPO.parent, a.REPO.parent/'Visionary_Validation',
                 Path('F:/Téléchargements'), a.STORE):
        for path in [root/(ARCHIVE+'.zip'),root/ARCHIVE,root]:
            try:
                return read_projects(path)
            except (OSError, KeyError, ValueError, zipfile.BadZipFile):
                pass
    from tkinter import filedialog
    a.show("Projets de la #63", "Sélectionne le ZIP de la session PR63, sans l’extraire.")
    name = prompt(a,lambda win:filedialog.askopenfilename(parent=win,title=ARCHIVE+'.zip',
                                                         filetypes=[('Session PR63','*.zip')]))
    check(name, 'Archive non sélectionnée. Aucune installation effectuée.')
    return read_projects(Path(name))


def details(case):
    return ('mario','attack_s4_s',0) if case in CASES[:2] else ('zelda','attack_hi4',17)


def project(data, case):
    who, move, _ = details(case)
    original = data[CASES.index(case)%2]['fighters'][who]['scoped_acmd'][0]
    bank = json.loads(json.dumps(original))
    edits = bank['edits']
    for family in ('acmd','move_sources'):
        edits[family] = {move:edits[family][move]}
    check(set(edits)=={'acmd','move_sources'} and bank['binding']['scope']['slots']==list(range(8)),
          'Projet à isoler manuellement')
    record = edits['acmd'][move]
    hits = record['hitboxes']
    if who == 'mario':
        check(hits[2]['transition']==('continue' if case=='B1' else 'new_hit') and
              [(h['active_start'],h['active_end'],h['damage']) for h in hits]==[(15,21,4),(15,21,4),(22,30,2)],
              'Témoin Mario différent')
    else:
        check(len(hits)==16 and {h['ground_or_air'] for h in hits[:12]}=={4 if case=='B3' else 8},
              'Témoin Zelda différent')
        # Un repère de son et de rendu distinct de la rafale magique sur les deux variantes.
        stmts = record['script']['stmts']
        check(stmts[10]=={'Frame':34.0} and len(stmts[11]['Excute'])==4 and
              all(h['active_start']==34 for h in hits[12:]), 'Dernier impact de Zelda absent')
        for h in hits[12:] + [x['Attack'] for x in stmts[11]['Excute']]:
            h.update(collision_attr='collision_attr_fire',sound_attr='COLLISION_SOUND_ATTR_FIRE')
    return dict(name='Visionary75_'+case, version=25, fighters={who:dict(scoped_acmd=[bank])})


# Ce test est ajouté exclusivement dans une archive temporaire du candidat.
# Il exécute la reconstruction Live de l’éditeur et le producteur de paquet autonome.
RUST = r"""
#[test]
fn b75_prepare_pairs() {
    use crate::data::{FighterEntry, FighterSource};
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("VISIONARY_B75_OUT").unwrap());
    for name in ["B1", "B2", "B3", "B4"] {
        let dir = root.join(name);
        let path = dir.join("modproject.json");
        let raw = fs::read(&path).unwrap();
        let decode = || {
            let mut model: ModProjectFile = serde_json::from_slice(&raw).unwrap();
            model.migrate().unwrap();
            model
        };
        let mut input = decode();
        let who = if matches!(name, "B1" | "B2") { "mario" } else { "zelda" };
        assert_eq!(input.fighters.len(), 1);
        let mut app = VisionaryApp::initial_state(
            egui::Context::default(), Default::default(), None, Vec::new(), Default::default(), false,
        );
        let slots: Vec<u8> = (0..8).collect();
        app.state.fighters.push(FighterEntry {
            name: who.into(), display_name: who.into(), param_path: PathBuf::new(),
            slots: slots.clone(), fighter_dir: PathBuf::new(), source: FighterSource::DataRoot,
        });
        app.cancel_base_slots.insert(who.into(), slots);
        app.scoped_acmd_banks.insert(who.into(), input.fighters.remove(who).unwrap().scoped_acmd);
        let report = app.rebuild_all_saved_live_rules();
        assert!(report.replayed_moves == 1 && report.inactive_acmd_banks == 0 &&
            report.missing_fighter.is_empty() && report.missing_source.is_empty() &&
            report.missing_capture_donor.is_empty() && report.missing_runtime_constant.is_empty() &&
            report.rejected_rates.is_empty(), "{} {}", name, report.status_suffix());
        let mut rows = vec![];
        app.send_scoped_acmd_union(&app.hitbox_rules_store, |bank| &bank.hitboxes, |rules| {
            for &(kind, slots, rule) in rules {
                rows.push(scoped_wire(kind, slots, rule).unwrap());
            }
        });
        assert!(!rows.is_empty());
        crate::rule_identity::order_hits(&mut rows);
        let model = decode();
        let snapshot = build_snapshot(&model, |b| app.verified_acmd_binding(b), Vec::new()).unwrap();
        assert_eq!(snapshot[H], json!(rows), "Live/export {}", name);
        let dest = dir.join("package");
        let (package, source) = shared_export::package(&path, &dest, snapshot, None, &model).unwrap();
        assert!(source.is_none());
        let bytes = serde_json::to_vec_pretty(&package).unwrap();
        let mut registry = compose::Registry::default();
        assert!(registry.insert(package, bytes.len()).unwrap().starts_with("registered "));
        let (standalone, notes) = registry.plan().unwrap();
        assert!(notes.is_empty());
        let mut live = compose::empty();
        live[H] = json!(rows);
        let defaults = json!({"global":{},"fighters":{}});
        live["wavedash_mechanics"] = defaults.clone();
        let (merged, warnings) = compose::preview_report(&compose::empty(), &live, &defaults).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(merged[H], standalone[H]);
        assert_eq!(merged[H], live[H]);
        fs::write(dest.join("runtime_rules.json"), bytes).unwrap();
        fs::write(dir.join("live.json"), serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
        println!("B75_READY {}", name);
    }
}
"""


def prepare_editor(a, c, root, data):
    for case in CASES:
        trial = root/case
        (trial/'package').mkdir(parents=True)
        c.write_new(trial/'modproject.json', project(data,case))
    log = root/'editeur.log'
    a.show('B • Préparation des quatre projets', 'Compilation des tests de l’éditeur. Garde les applications fermées. Cette étape peut prendre plusieurs minutes.')
    with tempfile.TemporaryDirectory(prefix='v75b_') as name, log.open('xb') as stream:
        temp = c.plain(Path(name))
        subprocess.run(['git','-C',str(a.REPO),'archive','--format=zip','-o',str(temp/'source.zip'),a.REV],
                       check=True, stdout=stream, stderr=subprocess.STDOUT)
        with zipfile.ZipFile(temp/'source.zip') as archive:
            archive.extractall(temp/'src')
        src = temp/'src'
        with (src/'src/app/standalone_runtime/nro3.rs').open('a', encoding='utf-8') as file:
            file.write(RUST)
        env = dict(os.environ,VISIONARY_B75_OUT=str(root),CARGO_TERM_COLOR='never')
        tested = subprocess.run(['cargo','+stable','test','--locked','--release','--bin','visionary','--target-dir',
                                str(c.plain(a.REPO/'target')),'b75_prepare_pairs','--','--nocapture'],
                                cwd=src, env=env, stdin=subprocess.DEVNULL, stdout=stream, stderr=subprocess.STDOUT)
    console = log.read_text('utf-8',errors='replace')
    if tested.returncode or re.findall(r'B75_READY (B[1-4])',console)!=list(CASES):
        errors = re.findall(r"(?m)^(?:error|thread .*panicked|.*Error\().{0,220}",console)
        raise ValueError('Préparation des projets interrompue avant installation. Voir editeur.log.\n'+
                         '\n'.join(errors[:4]+[x[:240] for x in console.splitlines()[-13:]]))


def verify_rules(case, rows, envelope):
    _, move, kind = details(case)
    rules = envelope['rules']
    check(rows and rows==rules[H] and rules['game_version']=='13.0.5' and envelope['abi']==1
          and not envelope['files'] and not envelope['scripts'] and re.fullmatch('[a-f0-9]{32}',envelope['id'])
          and all(not v for k,v in rules.items() if k not in (H,'game_version','format_version'))
          and all(r['fighter_kind']==kind and r['motion']==hash40(move)
                  and r['costume_slots']==list(range(8)) for r in rows), 'Portée, version ou parité invalide')
    if kind == 0:
        injections = [r['inject'] for r in rows if r.get('inject')]
        sequence = [(r['frame'],r['command'],r['args'][0]['v']) for r in injections]
        clear = 'ATTACK_CLEAR_ID'
        expected = ([(21,'ATTACK_PHASE',0),(21,clear,1)] if case=='B1'
                    else [(21,clear,0),(21,clear,1),(21,'ATTACK_NEW',0)])
        check(sequence==expected+[(30,clear,0)] and
              [r['args'][3]['v'] for r in injections if r['command']!=clear]==[2] and
              sorted(r.get('hitbox_id') for r in rows if r.get('overrides',{}).get('damage')==4)==[0,1],
              'Phases Mario manquantes ou différentes')
    else:
        changes = [r['overrides'] for r in rows if r.get('overrides')]
        check(len(changes)==16 and sum(r.get('sound_attr')==8 and
              r.get('collision_attr')==hash40('collision_attr_fire') for r in changes)==4 and
              sum(r.get('ground_or_air')==8 for r in changes)==(12 if case=='B4' else 0),
              'Rehit ou témoin sonore et visuel absent du paquet Zelda')


def audit_a(a, c, before, sd, built):
    digest = c.digest(built)
    check(('nro3-'+a.REV).encode() in built.read_bytes(), 'Live local différent de la #75')
    for candidate in sorted(a.STORE.glob('A75_A6_*/reprise.json'),reverse=True):
        report = c.read(c.plain(candidate))
        info = report['info']
        if info['build'] != a.REV or info['checker'] != A_CHECKER:
            continue
        check(info['candidate']==digest and info['before']==before and info['sd']==str(sd),
              'Empreinte du Live ou installation différente de la campagne A')
        runs = []
        groups = report['groupe']
        check(set(groups)=={'A1','A2','A3','A5'} and len(report['a6'])==5,'Groupe A incomplet')
        paths = list(zip(('E3','E4','E1','E2','E5'),report['a6'])) + list(groups.items())
        for label, name in paths:
            work = c.plain(Path(name))
            check(work.parent.parent==a.STORE and work.name==label,'Dossier de la campagne A étranger')
            seal = c.read(c.plain(work/'conforme.json'))
            if label.startswith('E'):
                check(seal['info']==info and seal['previous']==runs,'Ordre de reprise différent')
            else:
                check(seal['checker']==A_CHECKER and seal['candidate']==digest and
                      seal['stage']==label and seal['build']==a.REV, 'Séance sur un autre build')
            check(seal['files']==a.proof_files(c,work) and c.read(work/'restored.json')['after']==before,
                  'Fichiers A modifiés ou restauration non confirmée')
            plan, rows = c.verify(work/'pilot',a.REV)
            check(plan['before'][c.LIVE.as_posix()]==digest and rows[-1]['data']['lost']==0 and
                  plan['config']['run'] not in runs, 'Session A répétée ou incompatible')
            runs.append(plan['config']['run'])
        a.record('Neuf captures A relues, aucun rejeu. Live vérifié '+digest)
        return dict(build=a.REV, candidate=digest, before=before, sd=str(sd), runs=runs)
    raise ValueError('Bilan des neuf séances A introuvable')


def engine(a,c):
    return [c.digest(Path(a.__file__)), c.digest(Path(__file__))]


def plan_files(a,c,repo):
    return dict(checker=engine(a,c), build=a.REV,
                files={case:a.contents(c,repo/case) for case in CASES})


def check_projects(a,c,repo):
    saved = c.read(c.plain(repo.parent/'projets.json'))
    current = plan_files(a,c,repo)
    check(saved['checker'] in (current['checker'],*PROJECT_READERS) and
          saved==dict(current,checker=saved['checker']), 'Projets B modifiés sur disque')


def fixtures(a,c,folder,cached_only=False):
    for stamp in sorted(a.STORE.glob('A75_B_*/projets.json'),reverse=True):
        cached = c.read(c.plain(stamp))
        if cached['build']==a.REV and cached['checker'] in (engine(a,c),*PROJECT_READERS):
            repo = c.plain(stamp.parent/'projets')
            check_projects(a,c,repo)
            a.record('Quatre projets B vérifiés, compilation conservée.')
            break
    else:
        check(not cached_only,'Paquets B absents. Aucune compilation ni installation.')
        repo = folder/'projets'
        data = find_projects(a)
        prepare_editor(a,c,repo,data)
        for pos, case in enumerate(CASES,1):
            trial = repo/case
            package = trial/'package'
            verify_rules(case,c.read(trial/'live.json'),c.read(package/'runtime_rules.json'))
            a.show(f'B • Compilation {pos}/4', f'{case} • Laisse les applications fermées.')
            (package/'info.toml').write_text('display_name = "Visionary75Parity"\nauthors = "Visionary"\n'
                    'version = "1.0.0"\ndescription = "Validation B"\ncategory = "Misc"\n','utf-8')
            a.compile_package(c,trial,package)
            check(('nro3-'+a.REV).encode() in (package/'plugin.nro').read_bytes(),
                  'Révision incorrecte du moteur autonome')
        c.write_new(folder/'projets.json',plan_files(a,c,repo))
    ids = set()
    for case in CASES:
        trial = repo/case
        package = trial/'package'
        manifest = package/'runtime_rules.json'
        image = package/'plugin.nro'
        e = c.read(manifest)
        verify_rules(case,c.read(trial/'live.json'),e)
        a.verify_package(image.read_bytes(),manifest.read_bytes())
        check(e['id']==(trial/'modproject.visionary-id').read_text('utf-8').strip() and
              e['id'] not in ids, 'Identité étrangère ou réutilisée')
        ids.add(e['id'])
        a.record(f'{case} | {len(e["rules"][H])} règles | projet {c.digest(trial/"modproject.json")[:16]} | autonome {c.digest(image)}')
    return repo


def scenario(case, mode, empty, rows, identity):
    who,move,kind = details(case)
    mario = who=='mario'
    # Les contacts et la fin du coup sont contrôlés par observation(), y compris en miroir.
    first, mask = (15,3) if mario else (9,63)
    window = {str(f):dict(attacks=mask if f>=first else 0) for f in range(first-1,first+2)}
    spec = dict(filter=dict(kind=kind, motion=hash40(move), bones=[], ticks=10800 if mario else 5400, stride=1),
                checks=[dict(install=1,costume=0,control=[first-1],frames=window)],
                registered=[identity] if mode=='standalone' else [])
    if mode=='live':
        msg = dict(rules=dict(empty,hitbox_rules_scoped=rows),partial_attacks_v1=True)
        spec['script'] = dict(repeat=1,sessions=[[dict(message=msg,expect='installed',hold=120)]])
    return spec


def item(c, mode):
    check(mode in MODES,'Mode B inconnu')
    return ('live.nro',c.LIVE) if mode=='live' else ('package',c.MODS/MOD)


def install(a,c,work,sd,info,mode,remaining,trial,built):
    name,rel = item(c,mode)
    before = info['before']
    check(not os.path.lexists(c.plain(sd/c.ARM)) and not os.path.lexists(c.plain(sd/c.PRIORITIES))
          and not os.path.lexists(c.plain(sd/c.MODS/MOD)) and c.inventory(sd)==before,
          'Inventaire, priorité ou dossier de test inattendu')
    if mode=='live':
        shutil.copyfile(built,work/name)
        check(c.digest(work/name)==info['candidate'],'Live différent de la campagne A')
    else:
        shutil.copytree(trial/name,work/name)
        check(a.contents(c,work/name)==a.contents(c,trial/name) and
              set(a.contents(c,work/name))=={'.','plugin.nro','info.toml','runtime_rules.json'},
              'Dossier autonome différent')
    files = a.contents(c,work/name)
    after = {**remaining,**{(rel/k).as_posix():v for k,v in files.items() if v is not None}}
    c.write_new(work/'installation.json',dict(mode=mode,files=files,inventory=after))
    originals = a.save_originals(c,work,sd,before,expected=c.digest(work/'installation.json'))
    c.closed()
    for path in a.targets(c):
        parked = c.plain(work/'ecartes'/path.name)
        check(not os.path.lexists(parked) and a.contents(c,sd/path)==originals[path.name],'Déplacement refusé')
        (sd/path).rename(parked)
    check(not os.path.lexists(c.plain(sd/rel)) and c.inventory(sd)==remaining,'Destination occupée')
    (work/name).rename(sd/rel)
    check(c.inventory(sd)==after,'Installation B différente')
    a.record('Sauvegardes et installation temporaire vérifiées • '+TAGS[mode])
    return after


def restore(a,c,work,sd,before):
    c.closed()
    journal = c.read(c.plain(work/'intent.json'))
    check(journal['build']==a.REV and journal['sd']==str(sd) and journal['before']==before and
          journal['expected']==c.digest(c.plain(work/'installation.json')), 'Journal de reprise B étranger')
    setup = c.read(work/'installation.json')
    name,rel = item(c,setup['mode'])
    problems = []
    try:
        if c.plain(sd/c.ARM).exists():
            plan = c.load_plan(c.plain(work/'pilot'))
            check(plan['sd']==str(sd) and plan['config']['build']==a.REV and plan['mode']==setup['mode'],
                  'Armement de séance différent')
            c.cleanup(sd,plan)
    except Exception as exc:
        problems.append(str(exc))
    try:
        tmp, archived = c.plain(sd/rel),c.plain(work/name)
        if not os.path.lexists(archived) and tmp.exists():
            check(a.contents(c,tmp)==setup['files'],'Contenu temporaire modifié, conservé dans la copie')
            tmp.rename(archived)
        check(a.contents(c,archived)==setup['files'],'Contenu du test absent ou modifié')
    except Exception as exc:
        problems.append(str(exc))
    a.restore_originals(c,work,sd,before,problems)


def frame(d):
    return math.floor(d['frame']+.0001)+1


def expected_mask(mario,f):
    if mario:
        return 3 if 15<=f<=21 else 1 if 22<=f<=30 else 0
    return 63 if 9<=f<=23 or 25<=f<=32 else 15 if f==34 else 0


def actor(d):
    return (d['object'],d['serial'],d['kind'],d['costume'])


def mario_start(rows,start,key,src,motion):
    """Remonter le même geste jusqu'au démarrage, avant la fenêtre active."""
    hold = hash40('attack_s4_hold')
    tick = rows[start-1]['tick']
    for i in range(start-2,-1,-1):
        r = rows[i]
        if (r['client'],r['generation'])!=key:
            break
        d = r['data']
        if r['event']!='fighter' or d['object']!=src[0]:
            continue
        if actor(d)!=src or r['tick']!=tick-1:
            break
        tick = r['tick']
        if d['motion']==hold:
            return None,'Smash chargé'
        if d['motion']!=motion:
            break
        if d['frame']<=1:
            return r['seq'],None
    return None,'Début du smash manquant'


def zelda_start(rows,start,key,src,motion):
    """Mesurer la charge de Zelda avant de lire les dégâts de Bowser."""
    hold = hash40('attack_hi4_hold')
    first = rows[start-1]
    tick = first['tick']
    frames = []
    for i in range(start-2,-1,-1):
        r = rows[i]
        d = r['data']
        if (r['client'],r['generation'])!=key or r['run']!=first['run'] or r['seq']!=i+1:
            break
        if r['event']!='fighter' or d['object']!=src[0]:
            continue
        if (actor(d)!=src or r['tick']!=tick-1 or d['motion'] not in (motion,hold)
                or d['attacks'] or d['air'] or d['stopped'] or d['rate']!=1):
            break
        tick -= 1
        frames.append((d['motion'],d['frame']))
        if d['motion']==motion and d['frame']==0:
            frames.reverse()
            n = sum(m==hold for m,_ in frames)
            if n>12:
                return None,None,'Charge longue • relâche plus tôt'
            normal = [(motion,f) for f in range(7)]
            charged = normal[:4]+[(hold,f) for f in range(n)]+normal[3:]
            if frames==charged or (n==0 and frames==normal):
                # La première observation de la charge est à zéro.
                return r['seq'],max(0,n-1),None
            break
    return None,None,'Début ou charge de Zelda incomplet'


def bowser_samples(lines,source):
    # Au dernier contact, Bowser peut être rappelé avant ET après le
    # changement d'état. Conserver les deux valeurs dans leur ordre réel.
    cursor = 0
    repeated = False
    for q in source:
        if cursor>=len(lines) or lines[cursor][1] is not q:
            return False
        before = lines[cursor][0]
        cursor += 1
        if cursor<len(lines) and lines[cursor][1] is q:
            after = lines[cursor][0]
            x,y = before['data'],after['data']
            if (repeated or frame(q['data'])!=34 or before['tick']!=after['tick']
                    or x['status']==y['status'] or x['stopped'] or not y['stopped']
                    or y['damage']<=x['damage']):
                return False
            repeated = True
            cursor += 1
    return cursor==len(lines)


def contact_slowdowns(samples,field):
    # L'attaquant peut avancer de fractions de frame pendant le contact
    # alors que la cible continue son animation. Ce n'est pas un compteur de coups.
    counts = defaultdict(int)
    for prev,cur in zip(samples,samples[1:]):
        if (cur[field] and cur['attacks'] and prev['rate']==cur['rate']==1
                and frame(prev)==frame(cur) and 0<=cur['frame']-prev['frame']<.1):
            counts[frame(cur)]+=1
    return [f for f,n in counts.items() if n>=2]


def mario_commands(case):
    clear = 'ATTACK_CLEAR_ID'
    return ([(22,'ATTACK_PHASE'),(22,clear)] if case=='B1'
            else [(22,clear),(22,clear),(22,'ATTACK_NEW')]) + [(31,clear)]


def guard_context(rows,start,key):
    """Douze relevés du duel avant le smash, sans troisième combattant."""
    recent = rows[max(0,start-96):start]
    pair = guard_pair(stable_ticks(recent,key))
    if pair:
        return pair
    # Lever la garde peut donner un relevé de J1 seul. Remonter d'un tick
    # de plus et exiger la transition, avec un segment CPU de chaque côté.
    end = recent[-1]['tick']
    ticks = defaultdict(dict)
    for r in recent:
        if r['event']=='fighter' and end-13<=r['tick']<end:
            if (r['client'],r['generation'])!=key or r['run']!=recent[-1]['run']:
                return None
            ticks[r['tick']][actor(r['data'])] = r['data']
    single = [t for t,wave in ticks.items() if len(wave)==1]
    if len(ticks)!=13 or len(single)!=1 or not end-13<single[0]<end-1:
        return None
    t = single[0]
    before = guard_pair({t-1:ticks[t-1]})
    after = guard_pair({t+1:ticks[t+1]})
    if not before or not after or before[0]!=after[0] or list(ticks[t])!=[after[0]]:
        return None
    player,cpu = after
    old = before[1]
    if (old[0]!=cpu[0] or old[2:]!=cpu[2:] or old[1]+1!=cpu[1]
            or ticks[t][player]['motion']!=hash40('guard_on')
            or ticks[t][player]['status']==ticks[t-1][player]['status']):
        return None
    if all(wave.keys()==set(before if n<t else after) for n,wave in ticks.items() if n!=t):
        return after
    return None


def guard_observation(rows,case,key,trial):
    """J1 donne la cadence. Chaque réaction doit aussi être visible côté CPU."""
    start,stop = trial
    first,last = rows[start-1],rows[stop-1]
    pair = guard_context(rows,start,key)
    if not pair or first['event']!='fighter' or actor(first['data'])!=pair[1]:
        return None,'Attente d’un seul CPU Mario'
    player,cpu = pair
    motion = hash40('attack_s4_s')
    window = rows[start-1:stop]
    check(case in CASES[:2] and last['event']=='fighter' and
          all(r['seq']==start+i and r['run']==first['run'] and (r['client'],r['generation'])==key
              for i,r in enumerate(window)), 'Séance ou génération différente pendant la garde')
    defender, attack, commands = {},[],[]
    for row in window:
        d,t = row['data'],row['tick']
        if row['event']=='dispatch':
            check((d['kind'],d['costume'],d['object'],d['motion'])==(0,cpu[3],cpu[0],motion),
                  'Commande d’un autre combattant pendant le coup')
            commands.append((frame(d),d['command'],t))
        if row['event']!='fighter':
            continue
        if actor(d)==player:
            check(t not in defender,'Relevé de garde en double')
            defender[t] = d
        elif (d['object'],d['kind'],d['costume'])==(cpu[0],0,cpu[3]):
            attack.append(row)
        else:
            return None,'Adversaire ou joueur changé pendant la garde'
    if (attack[-1] is not last or list(defender)!=list(range(first['tick'],last['tick']))
            or not defender):
        return None,'Garde incomplète'
    samples = [r['data'] for r in attack]
    held = list(defender.values())
    if any(d['motion']==hash40('shield_break_fly') for d in held):
        return None,'Bouclier cassé'
    if any(d['hit'] for d in samples) or any(d['damage']!=held[0]['damage'] for d in held):
        return None,'Coup reçu ou dégâts modifiés'
    if not any(d['shield'] for d in samples):
        return None,'Pas de contact avec la bulle'
    guard_damage = hash40('guard_damage')
    guard_moves = (hash40('guard_on'),hash40('guard'),guard_damage)
    if any(d['motion'] not in guard_moves or d['attacks'] or d['air'] for d in held):
        return None,'Garde absente ou relâchée avant la fin du smash'

    # J1 peut être rappelé une seconde fois lors de son changement d’état.
    # On garde les segments CPU distincts et on ne fabrique aucun relevé.
    spans = [[first]]
    next_serial = max(r['data']['serial'] for r in rows[:start] if r['event']=='fighter')+1
    for prev,cur in zip(attack,attack[1:]):
        p,q = prev['tick'],cur['tick']
        left,right = prev['data'],cur['data']
        if q==p+1 and right['serial']==left['serial']:
            spans[-1].append(cur)
            continue
        if q!=p+2 or right['serial']!=next_serial or not first['tick']<p<last['tick']-1:
            return None,'Segment CPU discontinu sans transition de garde'
        before,extra = defender[p-1],defender[p+1]
        transition = (before['status']!=defender[p]['status'] or defender[p]['status']!=extra['status'])
        if not (transition and guard_damage in (defender[p]['motion'],extra['motion'])
                and right['shield'] and frame(right)-frame(left) in (0,1)):
            return None,'Relevé CPU absent hors réaction du bouclier'
        spans.append([cur])
        next_serial+=1
    frames = [frame(d) for d in samples]
    check(frames[0]==14 and frames[-1]==32 and set(frames)==set(range(14,33))
          and all(y['frame']>=x['frame'] for x,y in zip(samples,samples[1:]))
          and len({d['status'] for d in samples})==1
          and all(d['motion']==motion and not d['air'] and d['attacks']==expected_mask(True,frame(d))
                  for d in samples), 'Smash du CPU incomplet ou masque inattendu')
    check([(f,cmd) for f,cmd,t in commands]==mario_commands(case)
          and all(any(r['tick']==t and frame(r['data'])==f for r in attack) for f,cmd,t in commands),
          'Commandes du smash absentes, décalées ou dans le désordre')
    slow = [f for span in spans for f in contact_slowdowns([r['data'] for r in span],'shield')]
    stops = []
    for t,d in defender.items():
        if not d['stopped'] or (t-1 in defender and defender[t-1]['stopped']):
            continue
        # Le premier arrêt de J1 peut précéder d'un tick celui du CPU.
        contact = next((r['data'] for r in attack if r['tick'] in (t,t+1)
                        and r['data']['shield'] and r['data']['stopped']),None)
        if not contact or d['motion']!=guard_damage:
            return None,'Réaction non confirmée des deux côtés'
        stops.append(frame(contact))
    if not stops or not 15<=stops[0]<=17:
        return None,'Premier contact sur la bulle non confirmé'
    check(stops==slow and all(15<=f<=30 for f in stops), 'Réactions du bouclier et du CPU différentes')
    signature = dict(blocked=True, damage=[[]], target_stops=stops, attacker_slowdowns=slow,
                     reactions=[1 if f<22 else 2 for f in stops])
    anchors = [samples[frames.index(f)]['x'] for f in (14,21,30)]
    return dict(trial=trial, defender=list(player), cpu_segments=[
                    [list(actor(s[0]['data'])),s[0]['seq'],s[-1]['seq']] for s in spans],
                commands=mario_commands(case), signature=signature,
                travel=[round(abs(x-anchors[0]),3) for x in anchors]),None


def observation(rows,case,key,trial,guard):
    """Relecture des fenêtres entières, sans attribuer un impact à une simple commande."""
    _,move,kind = details(case)
    motion = hash40(move)
    mario = kind==0
    lo,hi = (14,31) if mario else (8,35)
    start,stop = trial
    check(1<=start<stop<=len(rows), 'Bornes de coup incohérentes')
    if guard:
        return guard_observation(rows,case,key,trial)
    first = rows[start-1]
    src = actor(first['data'])
    window = rows[start-1:stop-1]
    check(first['event']=='fighter' and src[2]==kind and src[3]==0 and
          rows[stop-1]['event']=='fighter' and actor(rows[stop-1]['data'])==src and
          frame(first['data'])==lo and frame(rows[stop-1]['data'])>hi and
          rows[stop-1]['data']['motion']==motion and
          all(r['seq']==i and r['run']==first['run'] and (r['client'],r['generation'])==key
              for i,r in enumerate(rows[start-1:stop],start)),'Source ou génération ambiguë')
    source, targets, commands = [],defaultdict(list),[]
    for row in window:
        d = row['data']
        if row['event']=='dispatch':
            check((d['kind'],d['costume'],d['object'],d['motion'])==(kind,src[3],src[0],motion),
                  'Commande d’un autre combattant pendant le coup')
            commands.append((frame(d),d['command']))
        if row['event']!='fighter':
            continue
        if actor(d)==src:
            source.append(row)
        else:
            targets[actor(d)].append((row,source[-1]))
    samples = [r['data'] for r in source]
    check({frame(d) for d in samples}==set(range(lo,hi+1)) and
          len({d['status'] for d in samples})==1 and
          all(d['motion']==motion and not d['air'] and d['attacks']==expected_mask(mario,frame(d))
              for d in samples) and
          all(y['tick']==x['tick']+1 and y['data']['frame']>=x['data']['frame']
              for x,y in zip(source,source[1:]+[rows[stop-1]])),
          'Coup incomplet, masque ou cadence inattendue. Garde le journal.')
    if mario:
        check(commands==mario_commands(case), 'Ordre des phases différent '+str(commands))
    else:
        check(not commands, 'Injection inattendue chez Zelda')
    if mario:
        onset,reason = mario_start(rows,start,key,src,motion)
    else:
        onset,charge,reason = zelda_start(rows,start,key,src,motion)
    if reason:
        return None,reason
    count = 2 if mario else 1
    if len(targets)!=count:
        if len(targets)<count:
            return None,'Choisis un CPU' if count==1 else 'Choisis deux CPU immobiles'
        raise ValueError('Cibles ambiguës ou remplacées pendant le coup')
    info = []
    for ident, lines in targets.items():
        check(ident[2]==(0 if mario else 15) and (ident[3]!=0)==mario,
              'Couleurs ou personnages inattendus')
        offsets = {r['tick']-q['tick'] for r,q in lines}
        complete = ([q['seq'] for r,q in lines]==[r['seq'] for r in source] if mario
                    else bowser_samples(lines,source))
        check(offsets in ({0},{1}) and complete,
              'Cible absente ou décalage instable pendant la frappe')
        ds = [r['data'] for r,q in lines]
        check(not any(d['attacks'] for d in ds),'La cible attaque pendant le test')
        changes = [(frame(q['data']),round(r['data']['damage']-old['data']['damage'],3 if mario else 6))
                   for (old,_),(r,q) in zip(lines,lines[1:]) if r['data']['damage']!=old['data']['damage']]
        if abs(ds[0]['damage'])>.0001:
            return None,'Remets les dégâts à zéro'
        stops = [frame(q['data']) for j,(r,q) in enumerate(lines) if r['data']['stopped']
                 and (not j or not ds[j-1]['stopped'])]
        info.append(dict(identity=list(ident),gap=round(abs(ds[0]['x']-samples[0]['x']),2),
                         changes=changes, stops=stops))
    info.sort(key=lambda t:t['gap'])
    damage = [[d for f,d in t['changes']] for t in info]
    ticks = [[f for f,d in t['changes']] for t in info]
    hit = any(d['hit'] for d in samples)
    shield = any(d['shield'] for d in samples)
    if mario:
        near,far = info
        # Le placement guide le joueur. Les deux historiques de dégâts établissent
        # qui a été touché et quand, y compris au bord de la capsule tardive.
        check(not shield,'Bouclier inattendu sur les cibles immobiles')
        if not any(damage):
            return None,'Cibles manquées'
        if (not damage[1] and far['gap']>48) or (not damage[0] and near['gap']>15):
            return None,'Cible hors de portée'
        if far['gap']<20 and ticks[1] and ticks[1][0]<21:
            return None,'Cibles groupées sur la première phase'
        expected = [[4],[2]] if case=='B1' else [[4,2],[2]]
        check(hit and damage==expected and 14<=ticks[0][0]<=16 and
              21<=ticks[1][0]<=23 and (case=='B1' or 21<=ticks[0][1]<=23),
              'Dégâts ou chronologie des deux cibles à vérifier '+str(info))
        slow = contact_slowdowns(samples,'hit')
        check(slow==[15,22],'Ralentissements de Mario à vérifier '+str(slow))
        signature = dict(damage=damage, attacker_slowdowns=slow, target_stops=[t['stops'] for t in info],
                         phases=[[1 if f<21 else 2 for f in fs] for fs in ticks])
    else:
        if not any(damage):
            return None,'Place Zelda contre Bowser'
        step = 4 if case=='B3' else 8
        dates = list(range(9,24,step))+list(range(25,33,step))+[34]
        base = [1.2*(2 if f<25 else .8 if f<34 else 5) for f in dates]
        factor = 1 + .4*charge/60
        check(hit and not shield and len(damage[0])==len(base)
              and all(abs(actual-want*factor)<=.0001 for actual,want in zip(damage[0],base))
              and all(abs(f-g)<=1 for f,g in zip(ticks[0],dates))
              and all(abs((b-a)-(y-x))<=1 for a,b,x,y in zip(ticks[0],ticks[0][1:],dates,dates[1:])),
              'Cadence ou dégâts de Zelda à vérifier '+str(info))
        info[0].update(charge=charge,expected=[round(x*factor,6) for x in base])
        signature = dict(damage=[[round(x/factor,3) for x in damage[0]]], rehit=step, frames=ticks[0])
    # Déplacement relatif. Le départ absolu et le côté choisi par le joueur sont libres.
    anchors = [14,21,30] if mario else [8,23,32,34]
    travel = [round(abs(next(d['x'] for d in samples if frame(d)==f)-samples[0]['x']),3) for f in anchors]
    return dict(trial=trial, onset=onset, source=list(src), commands=commands, targets=info, signature=signature, travel=travel),None


def travel_delta(a,b):
    check(a['signature']==b['signature'] and a['commands']==b['commands'],
          'Contacts ou commandes différents en Live et en autonome.')
    check(len(a['travel'])==len(b['travel'])>0,'Repères de déplacement incomplets')
    return [abs(x-y) for x,y in zip(a['travel'],b['travel'])]


def matches(a,b):
    check(max(travel_delta(a,b))<=.5,
          f"Déplacement différent • Live {a['travel']} • autonome {b['travel']}. Conserve les deux dossiers.")


def guard_gap(rows,report):
    # F14 précède le premier contact. Le déplacement après la frappe ne sert
    # jamais à sélectionner le geste à retenir.
    start,stop = report['trial']
    first = rows[start-1]
    target, = [r['data'] for r in rows[start:stop] if r['event']=='fighter' and
               r['tick']==first['tick'] and list(actor(r['data']))==report['defender']]
    check(frame(first['data'])==14 and not first['data']['attacks'], 'Départ du smash absent')
    return abs(first['data']['x']-target['x'])


def placement_control(sessions,reports):
    matches(reports[0][0],reports[1][0])
    shields = [r[1] for r in reports]
    delta = travel_delta(*shields)
    if max(delta)<=.5:
        return None
    gaps = [guard_gap(s[1],r) for s,r in zip(sessions,shields)]
    check(abs(gaps[0]-gaps[1])>.5 and 0<gaps[1]<=10,
          f'Écart de déplacement à examiner. Distances de départ {gaps}.')
    return dict(runs=[s[0]['config']['run'] for s in sessions],distances=gaps,
                travel=[s['travel'] for s in shields],delta=delta,tolerance=.5)


def bowser_start(rows,report):
    # F8 précède les zones actives. La sélection du geste ne dépend pas du recul.
    start,stop = report['trial']
    first = rows[start-1]
    z = first['data']
    target, = report['targets']
    other = next(r for r in rows[start:stop] if r['event']=='fighter')
    cpu = other['data']
    check(frame(z)==8 and not z['attacks'] and list(actor(cpu))==target['identity']
          and other['tick']-first['tick'] in (0,1) and not cpu['damage'] and not cpu['air'],
          'Départ de Zelda ou cible à vérifier')
    return dict(gap=cpu['x']-z['x'],motion=cpu['motion'],frame=cpu['frame'],
                speed=max(abs(z['speed']),abs(cpu['speed'])))


def bowser_ready(start,reference):
    return (start['motion']==reference['motion']==hash40('wait') and 0<=start['frame']<=170
            and abs(start['gap']-reference['gap'])<=.5 and start['speed']<=.001)


def bowser_window(rows,report):
    start,stop = report['trial']
    window = [r['data'] for r in rows[start-1:stop] if r['event']=='fighter']
    # Jusqu'à F33, avant la projection de Bowser. observation() a déjà
    # vérifié la continuité et l'identité des deux combattants.
    expected = list(range(8,34))
    pairs = window[:2*len(expected)]
    zs,bs = pairs[::2],pairs[1::2]
    check(len(bs)==len(expected) and [frame(d) for d in zs]==expected and
          all(list(actor(z))==report['source'] and list(actor(cpu))==report['targets'][0]['identity']
              and cpu['motion']==bs[0]['motion'] and cpu['frame']==bs[0]['frame']+i
              for i,(z,cpu) in enumerate(zip(zs,bs))), 'Animation de Bowser discontinue')
    return max(abs((z['x']-zs[0]['x'])+(cpu['x']-bs[0]['x'])) for z,cpu in zip(zs,bs))


def bowser_control(sessions,reports):
    (live,),(solo,) = reports
    delta = travel_delta(live,solo)
    if max(delta)<=.5:
        return None
    starts = [bowser_start(p[1],r) for p,r in zip(sessions,(live,solo))]
    residuals = [bowser_window(p[1],r) for p,r in zip(sessions,(live,solo))]
    ref,other = starts
    check(bowser_ready(ref,ref) and 10<=ref['gap']<=12 and other['motion']==hash40('wait_3')
          and other['speed']<=.001 and max(residuals)<=.001 and max(live['travel'])<=.001
          and max(delta[:3])>.5, 'Écart B4 sans séparation symétrique identifiable. Conserve les captures.')
    return dict(runs=[p[0]['config']['run'] for p in sessions],starts=starts,residuals=residuals,
                travel=[live['travel'],solo['travel']],delta=delta,tolerance=.5)


def trace_type(a):
    class Session(a.Trace):
        def __init__(self,*args):
            super().__init__(*args)
            self.rows = []

        def poll(self):
            batch = super().poll()
            self.rows.extend(batch)
            return batch

        def finish(self):
            if self.plan['mode']=='live':
                return super().finish()
            deadline = time.monotonic()+400
            while time.monotonic()<deadline:
                for r in self.poll():
                    if r['event']=='end':
                        return
                    if r['event']=='checkpoint':
                        a.show(f"Fin de capture • {r['tick']*100//self.config['ticks']} %",
                               'Laisse le jeu tourner en entraînement, sans pause.')
                time.sleep(.25)
            raise TimeoutError('Mesure autonome interrompue')
    return Session


def poll_game(trace, client):
    if client:
        try:
            header,body = client.status(time.monotonic()+.16)
            if header=='Nro2Live':
                check(body['state']['active']==1,'Génération Live modifiée')
        except TimeoutError:
            pass
    else:
        time.sleep(.15)
    batch = trace.poll()
    check(not any(r['event'] in ('restored','end') for r in batch),'Fin de mesure avant la fin des gestes')
    return batch


def closest_position(x, left, right):
    # Le second coup couvre les deux côtés. Chercher le trajet le plus court
    # vers une position où une seule des deux cibles est à portée au début.
    choices = []
    for near,far in ((left,right),(right,left)):
        for start,end in ((near-19,near-11),(near+11,near+19)):
            for low,high in ((far-54,far-24),(far+24,far+54)):
                lo,hi = max(start,low),min(end,high)
                if hi-lo>=1:
                    choices.append((lo+hi)/2)
    return min(choices,key=lambda p:abs(p-x),default=None)


def stable_ticks(rows,key):
    # Le dernier tick peut être incomplet pendant la lecture du fichier.
    recent = [r for r in rows[-96:] if r['event']=='fighter']
    if not recent:
        return None
    end = recent[-1]['tick']
    ticks = defaultdict(dict)
    for r in recent:
        if end-12<=r['tick']<end:
            d = r['data']
            if (r['client'],r['generation'])!=key:
                return None
            # La fin de charge et le départ du smash peuvent se suivre au
            # même tick. Seul le placement utilise le dernier état par acteur.
            ticks[r['tick']][actor(d)] = d
    if len(ticks)!=12 or any(row.keys()!=ticks[end-1].keys() for row in ticks.values()):
        return None
    return ticks


def guard_pair(ticks):
    if not ticks:
        return None
    ids = sorted(ticks[max(ticks)],key=lambda i:i[3])
    if (len(ids)==2 and ids[0][0]!=ids[1][0] and ids[0][2:]==(0,0)
            and ids[1][2]==0 and ids[1][3]!=0):
        return tuple(ids)
    return None


ONE_CPU = ('Bouclier 1/3 • Un seul adversaire', 'Dans le menu, mets 1 CPU. Laisse-le immobile et reprends le jeu.', '#a6cbff')
CPU_ACTION = ('Bouclier 3/3 • Ouvre le menu', 'Mets le CPU sur « Smash latéral ». Reprends le jeu avec le bouclier levé. Toi, ne frappe pas.', '#8bf5bb')
HOLD_GUARD = ('Bouclier 3/3 • Garde la bulle levée', 'Garde le bouclier même après le premier contact. Relâche au signal du panneau.', '#8bf5bb')
RETRY_GUARD = ('Bouclier • Relâche', 'Reviens contre Mario. Bloque son prochain smash en gardant la bulle levée.', '#ffc891')


def placement(ticks,kind,guard,motion,attacking_cpu,reference=None,green=False):
    if not ticks:
        return 'Attends', 'Je vérifie le placement. Ne frappe pas.', '#a6cbff'
    end = max(ticks)+1
    actors = list(ticks[end-1].values())
    j1 = [d for d in actors if d['kind']==kind and d['costume']==0]
    if len(j1)!=1:
        return 'Vérifie les costumes','J1 en premier costume. Pour Mario, le CPU doit avoir une autre couleur.','#ffc891'
    me = j1[0]
    others = [d for d in actors if d is not me]
    if guard and len(others)!=1:
        return ONE_CPU
    if len(others)!=(1 if kind else 2) and not guard:
        return 'Menu entraînement', ('Choisis un Bowser immobile.' if kind else 'Choisis deux Mario immobiles.'),'#ffc891'
    if any(d['kind']!=(15 if kind else 0) or (d['costume']==0)!=(kind!=0) for d in others):
        return 'Vérifie le CPU', ('Bowser en premier costume.' if kind else 'Mario dans une autre couleur que J1.'),'#ffc891'
    if not guard and me['motion'] in (motion,hash40('attack_s4_hold'),hash40('attack_hi4_hold')):
        return 'Coup en cours','Relâche tout et laisse le mouvement finir.','#a6cbff'
    if not guard and any(d['damage']>.0001 for d in others):
        return 'Remise à zéro','Réinitialise les dégâts des CPU à 0 % avant le prochain coup.','#ffc891'
    x = me['x']
    near = min(others,key=lambda d:abs(d['x']-x))
    gap = abs(near['x']-x)
    target = near['x']
    if not kind and not guard:
        far = max(abs(d['x']-x) for d in others)
        if not (11<=gap<=19 and 24<=far<=54):
            target = closest_position(x,others[0]['x'],others[1]['x'])
            if target is None:
                return 'Placement des CPU','Réinitialise les positions en entraînement. Ne frappe pas encore.','#ffc891'
        else:
            target = x
    elif kind and reference is not None:
        # Laisser le temps de réagir au vert avant le prochain cycle de Bowser.
        if gap<15 and (near['motion']!=reference['motion'] or near['frame']>(135 if green else 95)):
            return 'Attends le vert', 'Relâche le stick. Je surveille l’animation de Bowser.', '#a6cbff'
        if abs(near['x']-x-reference['gap'])<=.5:
            target = x
        elif near['x']-x<reference['gap']:
            return 'Un pas à gauche','Fais un petit pas à gauche, puis relâche le stick.', '#a6cbff'
        else:
            return 'Approche-toi de Bowser','Marche à droite jusqu’à le toucher, puis relâche le stick.', '#a6cbff'
    elif kind and gap<10:
        side = 'à gauche' if target>x else 'à droite'
        return 'Un pas en arrière', 'Recule un peu '+side+', puis relâche le stick.', '#a6cbff'
    elif guard and attacking_cpu is None:
        # Aide au placement avant de régler le CPU. Seul l'écart à F14 fait foi.
        if gap <= (reference+1 if reference is not None else 10):
            target = x
    elif gap<=12:
        target = x
    if target!=x:
        side = 'à droite' if target>x else 'à gauche'
        if guard:
            if attacking_cpu==near['object']:
                return 'Bouclier 3/3 • Approche-toi', 'Avance '+side+' vers Mario. Bloque un seul smash avec ton bouclier.', '#a6cbff'
            return 'Bouclier 2/3 • Approche-toi', 'Marche '+side+' jusqu’à être contre Mario. Ne frappe pas.', '#a6cbff'
        return 'Marche '+side,'Fais quelques petits pas puis arrête-toi. Attends le vert.','#a6cbff'
    if guard:
        if attacking_cpu!=near['object']:
            if me['motion'] in (motion,hash40('attack_s4_hold')):
                return 'C’est au CPU de frapper','Arrête de frapper. Ouvre le menu pour régler le CPU.','#ffc891'
            return CPU_ACTION
        return HOLD_GUARD
    if any(d['air'] or d['attacks'] or d['stopped'] or abs(d['x']-ticks[end-1][ident]['x'])>.25
           for wave in ticks.values() for ident,d in wave.items()):
        return 'Arrête-toi ici','Relâche le stick et attends le vert.','#a6cbff'
    if kind and reference is not None and (abs(me['speed'])>.001 or abs(near['speed'])>.001):
        return 'Arrête-toi ici','Relâche le stick et attends le vert.','#a6cbff'
    if kind:
        return 'À toi • Smash haut','Fais un smash haut bref. Regarde le feu sur Bowser et écoute le dernier impact.','#8bf5bb'
    side = 'à droite' if near['x']>x else 'à gauche'
    return 'À toi • Smash '+side, 'Donne un coup sec '+side+' avec le stick et appuie sur A en même temps. Relâche aussitôt.','#8bf5bb'


def wait_move(a,trace,client,case,key,guard,reference=None):
    who,move,kind = details(case)
    mario = who=='mario'
    lo,hi = (14,31) if mario else (8,35)
    motion = hash40(move)
    side_smash = (motion,hash40('attack_s4_hold'))
    title = 'Bouclier' if guard else 'Deux cibles' if mario else 'Smash haut'
    last_hint = ONE_CPU if guard else (title,'Ne frappe pas encore. Je vérifie le placement.','#a6cbff')
    a.show(case+' • '+last_hint[0],*last_hint[1:])
    pair = None
    attacking_cpu = None
    retry = None
    missed = 0
    last_data = time.monotonic()
    active = {}
    deadline = time.monotonic()+390
    while time.monotonic()<deadline:
        batch = poll_game(trace,client)
        for row in batch:
            if row['event']!='fighter':
                continue
            d = row['data']
            if d['kind']!=kind or (d['costume']!=0)!=guard:
                continue
            ident = actor(d)
            if guard:
                # Clé de recherche uniquement. La preuve se fait sur J1 et sur
                # les segments CPU contrôlés séparément dans guard_observation.
                ident = (d['object'],d['kind'],d['costume'])
                if ident not in active and (not pair or d['object']!=pair[1][0]):
                    continue
            f = frame(d)
            if (row['client'],row['generation'])!=key or d['motion']!=motion:
                active.pop(ident,None)
            elif f==lo:
                active.setdefault(ident,row['seq'])
            elif f>hi and ident in active:
                trial = [active.pop(ident),row['seq']]
                report, reason = observation(trace.rows,case,key,trial,guard)
                if guard and report and reference is not None:
                    gap = guard_gap(trace.rows,report)
                    if abs(gap-reference)>.5:
                        reason = f'Distance de départ {gap:.2f} • témoin {reference:.2f}'
                        report = None
                if not mario and report and reference is not None:
                    initial = bowser_start(trace.rows,report)
                    a.record(f"Bowser avant contact • {initial}")
                    if not bowser_ready(initial,reference):
                        reason = 'Placement ou animation de départ différent'
                        report = None
                if report:
                    a.record(f"{title} • relevés {trial} • {report['signature']}")
                    if not mario:
                        target = report['targets'][0]
                        a.record(f"Charge {target['charge']} • variations mesurées {target['changes']}")
                    return trial
                a.record('Essai écarté • '+reason)
                if not mario:
                    missed += 1
                    check(missed<2,'Deux essais de Zelda écartés. Garde le journal. Dernier motif • '+reason)
                retry = reason
        if batch:
            last_data = time.monotonic()
            ticks = stable_ticks(trace.rows,key)
            if guard:
                # L'effectif confirmé autorise uniquement les gestes du prochain lot.
                current = guard_pair(ticks)
                if ticks:
                    pair = current
                if ticks and not pair:
                    active.clear()
                    attacking_cpu = None
                if pair and any(r['event']=='fighter' and actor(r['data'])==pair[1] and
                                (r['client'],r['generation'])==key and
                                r['data']['motion'] in side_smash for r in batch):
                    attacking_cpu = pair[1][0]
            green = last_hint is not None and last_hint[2]=='#8bf5bb'
            hint = placement(ticks,kind,guard,motion,attacking_cpu,reference,green)
            if guard and retry and pair:
                hint = RETRY_GUARD
                retry = None
            elif (guard and pair and ticks and last_hint==RETRY_GUARD and
                  ticks[max(ticks)][pair[1]]['motion']==motion and frame(ticks[max(ticks)][pair[1]])>=32):
                hint = RETRY_GUARD
            elif not ticks and last_hint and (guard or last_hint[0] in ('Coup en cours','Arrête-toi ici','Remise à zéro')):
                hint = last_hint
            elif (guard and ticks and pair and last_hint in (CPU_ACTION,HOLD_GUARD) and not retry
                  and ticks[max(ticks)][pair[1]]['motion'] in side_smash):
                # Mario se décale pendant la charge. Ne pas faire lâcher le bouclier.
                hint = HOLD_GUARD
            elif not guard and retry and hint[0]=='Remise à zéro':
                hint = (retry, 'Remets les CPU à 0 %. Au prochain vert, relâche immédiatement le smash.'
                        if mario else 'Remets Bowser à 0 %. Attends le vert pour un dernier essai.', '#ffc891')
            elif hint[2]=='#8bf5bb':
                retry = None
            if hint!=last_hint:
                a.show(case+' • '+hint[0],hint[1],hint[2])
                last_hint = hint
        elif last_hint and last_hint!=CPU_ACTION and last_hint[2]=='#8bf5bb' and time.monotonic()-last_data>2:
            a.show(case+' • En attente','Attends la reprise des relevés.')
            last_hint = None
        if trace.last_checkpoint >= trace.config['ticks']-600:
            break
    raise TimeoutError('Geste incomplet • '+title)


def guide(a,case,reference=None):
    def play(c,p,out,trace,sd):
        plan = trace.plan
        live = plan['mode']=='live'
        client = sock = None
        log = dict(run=plan['config']['run'],sent=[],complete=False)
        try:
            key = (0,0)
            if live:
                sock = socket.create_connection(('127.0.0.1',a.port_of(sd)), timeout=5)
                client = p.Client(sock,[],False)
                client.confirm(0,'installed',0)
                step, = next(p.steps(plan))
                sent = time.monotonic()
                client.send(generation=1,**step['message'])
                client.confirm(1,'installed',0)
                key = (client.client,1)
                log['sent'].append(dict(client=key[0],generation=1,active=1,message=p.fingerprint(step['message']),
                                        sent_ms=0.,result='installed',ms=round(1000*(time.monotonic()-sent),3)))
            a.show(case+' • Contrôle du démarrage','Reste en entraînement et attends le vert.')
            deadline = time.monotonic()+50
            while trace.last_checkpoint<600:
                check(time.monotonic()<deadline, 'Premier contrôle non reçu')
                poll_game(trace,client)
            attempts = [wait_move(a,trace,client,case,key,False,reference if case=='B4' else None)]
            if case in CASES[:2]:
                attempts.append(wait_move(a,trace,client,case,key,True,reference))
            c.write_new(out.parent/'gestes.json',dict(run=log['run'],key=key,attempts=attempts))
            log['complete']=True
            a.show('Mesures prises', 'Relâche tout. Remets le CPU immobile puis garde le jeu en marche.'
                   if case in CASES[:2] else 'Laisse le jeu tourner sans frapper ni faire pause.')
        finally:
            if sock is not None:
                sock.close()
            if live:
                c.write_new(out/'client.json',log)
    return play


def witness(a,case,mode):
    from tkinter import messagebox
    detail = ('As-tu vu le smash latéral du CPU toucher la bulle de ton bouclier sans que ton pourcentage augmente ?'
              if case in CASES[:2] else
              'As-tu vu le feu sur Bowser ET entendu le son de feu distinct sur le dernier impact de Zelda ?')
    a.show('Copie restaurée • '+case, 'Confirme uniquement ce que tu as pu observer.')
    return prompt(a,lambda win:messagebox.askyesno(case+' • '+TAGS[mode],
                  detail+'\n\nEn cas de doute, choisis Non. La capture restera disponible.',parent=win,default='no'))


def review(a,c,work,trial,case,mode,spec,info,remaining):
    out = work/'pilot'
    plan,rows = c.verify(out,a.REV)
    a.record(f"{case} • {TAGS[mode]} • {plan['config']['run']} • {rows[-1]['data']['samples']} observations, zéro perte")
    live = mode=='live'
    check(plan['mode']==mode and plan['sd']==info['sd'] and plan['registered']==spec['registered']
          and plan['checks']==spec['checks'] and plan['script']==spec.get('script')
          and all(plan['config'][k]==v for k,v in spec['filter'].items()) and
          plan['project']==c.digest(trial/'modproject.json') and
          rows[0]['data']['worker_clock'] is live and not plan['partial'], 'Configuration B différente')
    name,rel = item(c,mode)
    assets = a.contents(c,work/name)
    check(assets==({'.':info['candidate']} if live else a.contents(c,trial/name)),
          'NRO ou paquet B différent du témoin')
    expected = {**remaining,**{(rel/k).as_posix():v for k,v in assets.items() if v is not None}}
    setup = c.read(work/'installation.json')
    restored = c.read(work/'restored.json')
    check(expected==plan['before']==setup['inventory'] and setup['mode']==mode and
          setup['files']==assets and restored['before']==restored['after']==info['before'] and
          restored['intent']==c.digest(work/'intent.json'), 'Restauration ou installation B non confirmée')
    raw = (out/'diag.txt').read_text('utf-8-sig')
    check('Visionary shared planner v2 + attack-phases-v1' in raw and not any(
          marker in raw for marker in ('NRO2 refused','NRO2 late package refused','NRO2 generation refused',
                                        'NRO2 choice ','Ignoring unreadable priorities')), 'Publication non confirmée')
    if live:
        a.check_boot(c,work)
        log = c.read(out/'client.json')
        key = (log['sent'][0]['client'],1)
        check(len(log['sent'])==1 and raw.count('NRO2 Live without autonomous rules')==1 and
              len([r for r in rows if r['event']=='restored'])==1, 'Retour à la base absent')
    else:
        key = (0,0)
        check(not (out/'client.json').exists() and raw.count('NRO2 published ')==1 and
              'NRO2 Live applied' not in raw and 'NRO2 Live without autonomous' not in raw,
              'Activité Live en mode autonome')
    data = c.read(work/'gestes.json')
    attempts = data['attempts']
    check(data['run']==plan['config']['run'] and data['key']==list(key) and
          len(attempts)==(2 if case in CASES[:2] else 1) and
          (len(attempts)==1 or attempts[0][1]<attempts[1][0]), 'Gestes ou identité de séance différents')
    results = []
    for pos,trial_bounds in enumerate(attempts):
        report,reason = observation(rows,case,key,trial_bounds,bool(pos))
        check(report is not None,reason)
        results.append(report)
    return (plan,rows), results


def seals(a,c,work):
    return {f:c.digest(c.plain(work/f)) for f in ('mesures.json','scenario.json','restored.json',
            'installation.json','gestes.json','pilot/finish.json','console-ryujinx.log','observation.json')}


def instructions(case,tag):
    if case in CASES[:2]:
        return tag+'. Mario J1 premier costume, Mario CPU deuxième costume. Terrain d’entraînement, usure désactivée. Mets 2 CPU immobiles à 0 %. Laisse-les en place, attends les consignes.'
    return tag+'. Zelda J1 et Bowser CPU immobile à 0 %, premiers costumes. Terrain d’entraînement, usure désactivée. Active le son. Attends le vert.'


def run_one(a,c,p,root,repo,info,case,mode,built,remaining,empty,previous,archive=None,reference=None,visual=None,witness_source_name=None):
    sd = Path(info['sd'])
    witness_mode = witness_source_name is not None
    check(not witness_mode or (visual and case=='B4' and mode=='standalone'),'Témoin B4 autonome requis')
    trial = root/'sans-feu' if witness_mode else repo/case
    identity = c.read(trial/'package/runtime_rules.json')['id']
    spec = scenario(case,mode,empty,[] if witness_mode else c.read(trial/'live.json'),identity)
    index = CASES.index(case)*2 + MODES.index(mode)+1
    tag = f'{index}/8 • {case} • {TAGS[mode]}'
    label = 'B4_temoin' if witness_mode else case+'_'+mode
    key = dict(version=engine(a,c),info=info,case=case,mode=mode,project=c.digest(trial/'modproject.json'),
               package=c.digest(trial/'package/plugin.nro'), previous=previous)
    if reference is not None:
        if case=='B4':
            check(mode=='standalone' and archive is None and bowser_ready(reference,reference),
                  'Contrôle B4 incompatible')
            tag = 'B4 • Reprise autonome'
        else:
            check(case=='B2' and mode=='live','Contrôle B2 incompatible')
            tag = 'B2 • Reprise Live'
        key['reference'] = reference
    if visual:
        check(case=='B4' and mode=='standalone' and archive is None and reference is None,
              'Essai visuel réservé à B4 autonome')
        tag = 'B4 • Témoin sans feu' if witness_mode else 'B4 • Contrôle visuel'
        candidates = []
    elif archive is not None:
        check(key['version'][0]==FIRST_B[0], 'Lanceur BSD différent')
        if case in CASES[:2]:
            key['version'] = MARIO_CHECKER if reference is None else PLACEMENT_CHECKER
        else:
            key['version'] = ZELDA_CHECKER
        candidates = [archive/label/'conforme.json']
    else:
        candidates = sorted(a.STORE.glob('A75_B_*/'+label+'/conforme.json'),reverse=True)
    for ok in candidates:
        stamp = c.read(c.plain(ok))
        if stamp['key']!=key:
            continue
        work = ok.parent
        check(seals(a,c,work)==stamp['files'] and c.read(work/'observation.json')['confirmed'] is True
              and c.read(work/'scenario.json')==spec, 'Dossier B modifié')
        verified, reports = review(a,c,work,trial,case,mode,spec,info,remaining)
        if case in CASES[2:]:
            check(c.read(work/'observation.json')==dict(confirmed=True,case=case,mode=mode,
                  run=verified[0]['config']['run'],witness='fire_effect_and_sound'),
                  'Confirmation sonore et visuelle étrangère à cette séance')
        check(c.read(work/'mesures.json')['reports']==json.loads(json.dumps(reports)), 'Bilan de reprise différent')
        a.record(tag+' • dossier relu, séance conservée')
        return work,verified,reports
    check(archive is None,tag+' • archive incompatible. Aucune séance relancée.')
    a.show(tag,'Laisse Visionary fermé. La copie démarre automatiquement.')
    c.closed()
    a.load_code()
    source,base,copy = a.isolated(c,sd)
    exe,current = a.check_pair(c,a.STORE/'A75_Premier',source,base,copy,sd,info['before'])
    check(remaining==current and root.parent==a.STORE and not {copy,base}.intersection(root.parents),
          'Emplacement ou inventaire différent')
    check_projects(a,c,repo)
    if witness_mode:
        check_witness(a,c,repo/case,trial)
    work = c.plain(root/label)
    work.mkdir()
    c.write_new(work/'scenario.json',spec)
    diag = c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Diagnostic mal sauvegardé')
    try:
        inventory = install(a,c,work,sd,info,mode,current,trial,built)
        plan = c.prepare(sd,work/'pilot',a.REV,mode,work/'scenario.json',trial/'modproject.json')
        check(plan['before']==inventory and plan['project']==key['project'],'Déploiement ou projet modifié')
        detail = ('Zelda J1, Bowser CPU immobile à 0 %, premiers costumes. Terrain d’entraînement, usure désactivée. '
                  'Garde le jeu en fenêtre. Attends le vert.' if visual else instructions(case,tag))
        if witness_mode:
            c.write_new(root/'temoin.json',dict(source=witness_source_name,runs=previous,checker=engine(a,c),
                        run=plan['config']['run'],project=key['project'],package=key['package']))
        status = a.capture_live(c,p,work,sd,exe,plan,visual or guide(a,case,reference),detail,reader=trace_type(a))
    finally:
        if (work/'intent.json').exists():
            restore(a,c,work,sd,info['before'])
        check(c.inventory(source)==info['before'],'Inventaire d’origine modifié')
        a.record('Inventaire de la source inchangé.')
    verified,reports = review(a,c,work,trial,case,mode,spec,info,remaining)
    c.write_new(work/'mesures.json',dict(reports=reports,exit_code=status))
    check(status & 0xFFFFFFFF in (0,0xC0000374),'Nouvelle erreur de fermeture de BSD. Envoie le bilan.')
    if visual:
        return work,verified,reports
    confirmed = witness(a,case,mode)
    c.write_new(work/'observation.json',dict(confirmed=confirmed,case=case,mode=mode,
                run=plan['config']['run'], witness='shield' if case in CASES[:2] else 'fire_effect_and_sound'))
    check(confirmed,'Observation non confirmée. Capture conservée. Envoie le bilan.')
    c.write_new(work/'conforme.json',dict(key=key,files=seals(a,c,work)))
    a.record(tag+' • mesure conforme, restauration vérifiée.')
    return work,verified,reports


def visual_guide(a,helper):
    def play(c,p,out,trace,sd):
        a.show('B4 • Préparation', 'Reste en entraînement, sans frapper. Garde la même taille de fenêtre.')
        deadline = time.monotonic()+60
        while trace.last_checkpoint<600:
            check(time.monotonic()<deadline,'Premier contrôle non reçu')
            poll_game(trace,None)
        folder = c.plain(out.parent/'images')
        folder.mkdir()
        a.show('B4 • Vérification de l’image', 'Attends le vert. Garde le jeu en fenêtre, sans le redimensionner.')
        with (folder/'capture.log').open('xb') as log:
            camera = subprocess.Popen([*helper,str(trace.process.pid),str(folder)],
                                      stdout=log,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL)
            try:
                trial = visual_move(a,trace,folder,camera)
                (folder/'impact').touch(exist_ok=False)
                a.show('Coup détecté', 'Ne frappe plus. Laisse le jeu tourner pendant la sauvegarde des images.')
                check(camera.wait(timeout=45)==0,'Capture interrompue. Conserve le fichier images/capture.log.')
                c.write_new(out.parent/'gestes.json',dict(run=trace.config['run'],key=[0,0],attempts=[trial]))
            finally:
                if camera.poll() is None:
                    (folder/'annuler').touch()
                    try:
                        camera.wait(timeout=6)
                    except subprocess.TimeoutExpired:
                        camera.terminate()
                        camera.wait()
                if camera.returncode:
                    a.record((folder/'capture.log').read_text('utf-8',errors='replace').strip()[-500:])
    return play


def visual_move(a,trace,folder,camera):
    last = start = None
    motion = hash40('attack_hi4')
    ready = False
    deadline = time.monotonic()+80
    while time.monotonic()<deadline and trace.last_checkpoint<trace.config['ticks']-300:
        check(camera.poll() is None,'Image indisponible. Garde le bilan et images/capture.log.')
        batch = poll_game(trace,None)
        for row in batch:
            d = row['data']
            if row['event']!='fighter' or d['kind']!=17 or d['costume']!=0 or d['motion']!=motion:
                continue
            if frame(d)==8 and start is None:
                check(ready,'Smash avant que la capture soit prête. Ne rejoue pas.')
                start = row['seq']
                a.show('B4 • Coup en cours', 'Relâche tout. Un seul coup suffit.')
            if start and frame(d)>35:
                return [start,row['seq']]
        if start or ready or not (folder/'pret').is_file():
            continue
        ticks = stable_ticks(trace.rows,(0,0))
        if not ticks:
            continue
        actors = list(ticks[max(ticks)].values())
        if len(actors)!=2 or sorted((d['kind'],d['costume']) for d in actors)!=[(15,0),(17,0)]:
            hint = ('Menu entraînement','Zelda J1 et un seul Bowser CPU immobile, premiers costumes.')
        else:
            cpu,me = sorted(actors,key=lambda d:d['kind'])
            gap = cpu['x']-me['x']
            if cpu['damage'] or me['damage']:
                hint = ('Remise à zéro','Remets les dégâts à 0 % avant le coup.')
            elif abs(gap)>12.5:
                side = 'à droite' if gap>0 else 'à gauche'
                hint = ('Approche-toi de Bowser','Marche '+side+' jusqu’à le toucher, puis relâche le stick.')
            elif any(d['air'] or d['attacks'] or d['stopped'] or abs(d['speed'])>.01
                     for pair in ticks.values() for d in pair.values()):
                hint = ('Arrête-toi ici','Relâche tout et attends le vert.')
            else:
                ready = True
                hint = ('À toi • Un seul smash haut','Fais un smash haut bref et relâche tout. Les images sont automatiques.')
        if hint!=last:
            a.show('B4 • '+hint[0],hint[1],'#8bf5bb' if ready else '#a6cbff')
            last = hint
    raise TimeoutError('Aucun smash haut complet détecté. Ne relance pas le test.')


def prior_visual(a,c,repo,info,remaining,empty,control):
    saved = c.read(c.plain(control/'controle-zelda.json'))
    work = control/'B4_standalone'
    trial = repo/'B4'
    sessions,reports = [],[]
    for i,(folder,mode) in enumerate(zip([*map(Path,saved['paths']),work],('live','standalone','standalone'))):
        check(folder.parent.parent==a.STORE and folder.name=='B4_'+mode and
              re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',folder.parent.name),'Dossier B4 étranger')
        c.plain(folder)
        spec = scenario('B4',mode,empty,c.read(trial/'live.json'),c.read(trial/'package/runtime_rules.json')['id'])
        check(c.read(folder/'scenario.json')==spec,'Scénario B4 modifié')
        pair,measures = review(a,c,folder,trial,'B4',mode,spec,info,remaining)
        run_id = pair[0]['config']['run']
        check(c.read(folder/'observation.json')==dict(case='B4',mode=mode,run=run_id,
              witness='fire_effect_and_sound',confirmed=i<2) and
              c.read(folder/'mesures.json')['reports']==json.loads(json.dumps(measures)),
              'Observation ou mesures B4 différentes')
        if i<2:
            stamp = c.read(c.plain(folder/'conforme.json'))
            check(stamp['files']==seals(a,c,folder) and stamp['key']['info']==info
                  and stamp['key']['version']==ZELDA_CHECKER,'Séance initiale B4 modifiée')
        else:
            check(not (folder/'conforme.json').exists(),'La reprise ne correspond pas à un refus')
        sessions.append(pair)
        reports.append(measures)
    runs = [plan['config']['run'] for plan,rows in sessions]
    check(len(set(runs))==3 and not set(runs).intersection(info['runs']),'Séance réutilisée')
    for solo in sessions[1:]:
        c.compare(sessions[0],solo)
    initial = bowser_control(sessions[:2],reports[:2])
    check(initial and dict(initial,paths=saved['paths'])==saved,'Témoin de placement modifié')
    start = bowser_start(sessions[2][1],reports[2][0])
    check(bowser_ready(start,initial['starts'][0]),'Position de contrôle inattendue')
    bowser_window(sessions[2][1],reports[2][0])
    matches(reports[0][0],reports[2][0])
    a.record('B4 • Trois dossiers relus. Dégâts et déplacement du contrôle conformes au Live. Réponse négative conservée.')
    return runs,sessions[0],reports[0][0]


def checked_frames(c,work):
    folder = c.plain(work/'images')
    frames = c.read(c.plain(folder/'images.json'))
    check(12<=len(frames)<=120 and all(x['image']==f'{i:03}.png' and
          c.digest(c.plain(folder/x['image']))==x['sha256'] for i,x in enumerate(frames))
          and all(x['pts']<y['pts'] for x,y in zip(frames,frames[1:])), 'Séquence absente ou altérée')
    return frames


def gallery(c,work):
    frames = checked_frames(c,work)
    page = work/'images/revoir.html'
    html = """<!doctype html><html lang="fr"><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self' file:; style-src 'unsafe-inline'; script-src 'unsafe-inline'">
<title>B4 • Dernier impact</title>
<style>body{background:#171523;color:#fff;text-align:center;font:18px system-ui}
img{display:block;max-height:70vh;max-width:96vw;margin:12px auto}button{padding:9px 16px}
input{width:45vw;vertical-align:middle}p{color:#d8d1e8}</style>
<h3>B4 • Observe Bowser au dernier impact et pendant la projection</h3>
<img id="view" alt="Capture du jeu"><button id="play">Pause</button>
<input id="bar" type="range" min="0" value="0" max="COUNT"><span id="label"></span>
<p>Flèches gauche et droite pour avancer image par image. Espace pour mettre en pause.</p>
<script>
const bar=document.querySelector('#bar'), play=document.querySelector('#play');
let pos=0, running=true;
const frames=Array.from({length:Number(bar.max)+1},(_,i)=>{
 const f=new Image(); f.src=String(i).padStart(3,'0')+'.png';return f});
function draw(i,go){
 running=go;pos=(i+frames.length)%frames.length;bar.value=pos;
 document.querySelector('#view').src=frames[pos].src;
 document.querySelector('#label').textContent=(pos+1)+' / '+frames.length;
 play.textContent=go?'Pause':'Lecture';
}
play.onclick=()=>draw(pos,!running);
bar.oninput=()=>draw(Number(bar.value),false);
document.onkeydown=e=>{
 if(!['ArrowLeft','ArrowRight',' '].includes(e.key))return;
 e.preventDefault();if(e.key===' ') draw(pos,!running);
 else draw(pos+(e.key==='ArrowRight'?1:-1),false);
};
draw(0,true);setInterval(()=>{if(running)draw(pos+1,true)},100);
</script></html>"""
    with page.open('x',encoding='utf-8') as out:
        out.write(html.replace('COUNT',str(len(frames)-1)))
    return page,len(frames)


def camera_check():
    helper = [sys.executable,'-I','-B','-X','utf8',str(Path(__file__).with_name('bsd_image.py'))]
    check(Path(helper[-1]).is_file(),'Module de capture manquant')
    test = subprocess.run([*helper,'check'],timeout=20,capture_output=True)
    check(test.returncode==0,'Capture Windows indisponible avant installation. '+
          test.stderr.decode('utf-8','replace').strip()[-320:])
    return helper


def without_fire(c,base):
    """Le projet du témoin et son paquet sont dérivés des deux originaux archivés."""
    model = c.read(base/'modproject.json')
    edits = model['fighters']['zelda']['scoped_acmd'][0]['edits']['acmd']['attack_hi4']
    pristine = edits['hitboxes_pristine']
    hits = edits['hitboxes']
    stmts = edits['script']['stmts']
    check(len(pristine)==len(hits)==16 and stmts[10]=={'Frame':34.0}
          and len(stmts[11]['Excute'])==4,'Projet B4 inattendu')
    for i,stmt in enumerate(stmts[11]['Excute']):
        native,hit = pristine[12+i],hits[12+i]
        check(native['active_start']==hit['active_start']==34 and native['id']==i
              and native['collision_attr']=='collision_attr_magic','Attribut natif B4 inconnu')
        for part in (hit,stmt['Attack']):
            check(part['id']==i and part['collision_attr']=='collision_attr_fire'
                  and part['sound_attr']=='COLLISION_SOUND_ATTR_FIRE','Dernier impact B4 différent')
            part['collision_attr'] = native['collision_attr']

    envelope = c.read(base/'package/runtime_rules.json')
    rules = envelope['rules']
    verify_rules('B4',c.read(base/'live.json'),envelope)
    def revision():
        raw = json.dumps([rules,'',{}],sort_keys=True,separators=(',',':'),allow_nan=False)
        return hashlib.sha256(raw.encode()).hexdigest()
    check(envelope['revision']==revision(),'Révision de départ différente')
    rows = rules[H]
    check(len(rows)==16 and all('collision_attr' not in row['overrides'] for row in rows[:12]),
          'Autre changement d’attribut dans B4')
    for i,row in enumerate(rows[12:]):
        ov = row['overrides']
        check(row['hitbox_id']==i and row['func']=='ATTACK' and not row['suppress']
              and row['frame_start']==32.5 and 33<=row['frame_end']<33.5
              and ov['source_attack']==[5,88,222,0,24] and ov['collision_attr']==hash40('collision_attr_fire')
              and ov['sound_attr']==8,'Zone finale B4 inattendue')
        # L’absence de surcharge laisse la primitive native fournir son attribut.
        del ov['collision_attr']
    envelope['revision'] = revision()
    return model,envelope


def check_witness(a,c,base,trial):
    model,envelope = without_fire(c,base)
    dest = trial/'package'
    manifest = dest/'runtime_rules.json'
    image = (dest/'plugin.nro').read_bytes()
    check(c.read(trial/'modproject.json')==model and c.read(manifest)==envelope
          and (dest/'info.toml').read_bytes()==(base/'package/info.toml').read_bytes()
          and ('nro3-'+a.REV).encode() in image and (base/'package/runtime_rules.json').read_bytes() not in image,
          'Le témoin diffère de la seule modification prévue')
    a.verify_package(image,manifest.read_bytes())


def visual_stamp(c,work,run_id,prior):
    return dict(run=run_id,prior=prior,visual='remaining',
                images=c.digest(c.plain(work/'images/images.json')),diag=c.digest(c.plain(work/'pilot/diag.txt')),
                gestures=c.digest(c.plain(work/'gestes.json')),measures=c.digest(c.plain(work/'mesures.json')))


def check_publication(work):
    raw = (work/'pilot/diag.txt').read_text('utf-8-sig')
    check(raw.count('NRO2 published hits/cancels/recovery/spawns=(16, 0, 0, 0)')==1
          and 'hitbox_rules set: 16 rule(s) [attack=16]' in raw,'Publication des 16 règles B4 non confirmée')


def witness_source(a,c,repo,info,remaining,empty,source,helper):
    saved = c.read(c.plain(source/'visuel.json'))
    check(re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',saved['control'])
          and saved['checker']==[FIRST_B[0],'02d901eb1afccbf98ff5976eac8d2c11af22ff521e51f3e0852e8d6e720ebe53']
          and saved['capture']==c.digest(Path(helper[-1])),'Lanceur ou capture de référence inconnus')
    prior,live,reference = prior_visual(a,c,repo,info,remaining,empty,c.plain(a.STORE/saved['control']))
    work = c.plain(source/'B4_standalone')
    base = repo/'B4'
    spec = scenario('B4','standalone',empty,[],c.read(base/'package/runtime_rules.json')['id'])
    check(saved['runs']==prior and c.read(work/'scenario.json')==spec,'Scénario de référence modifié')
    pair,reports = review(a,c,work,base,'B4','standalone',spec,info,remaining)
    run_id = pair[0]['config']['run']
    check(run_id not in prior+info['runs'] and
          c.read(work/'mesures.json')['reports']==json.loads(json.dumps(reports)) and
          c.read(work/'relecture.json')==visual_stamp(c,work,run_id,prior),'Relecture B4 incohérente')
    c.compare(live,pair)
    check(reports[0]['signature']==reference['signature'],'Dégâts de référence différents')
    check_publication(work)
    frames = checked_frames(c,work)
    a.record(f'B4 • Référence feu vérifiée • {run_id} • {len(frames)} images.')
    return prior+[run_id],pair,reports[0]


def pack_witness(a,c,work,stamp):
    frames = checked_frames(c,work)
    files = [work/f for f in ('relecture.json','mesures.json','gestes.json','pilot/diag.txt',
                              'package/runtime_rules.json','images/images.json')]
    files.extend(work/'images'/f['image'] for f in frames)
    dest = c.plain(a.STORE.parent.parent/('Zelda_B4_Temoin_'+stamp['run'][:12]+'.zip'))
    with zipfile.ZipFile(dest,'x',zipfile.ZIP_DEFLATED) as z:
        for path in files:
            z.write(c.plain(path),path.name,compress_type=zipfile.ZIP_STORED if path.suffix=='.png' else zipfile.ZIP_DEFLATED)
    with zipfile.ZipFile(dest) as z:
        check(len(z.namelist())==len(files) and all(z.read(path.name)==path.read_bytes() for path in files),
              'Archive du témoin incomplète')
    return dest,len(frames)


def run_witness(a,c,p,root,info,built,remaining,name):
    check(re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',name),'Séance visuelle B4 inconnue')
    check(not any(c.read(c.plain(path))['source']==name for path in a.STORE.glob('A75_B_*/temoin.json')),
          'Ce témoin a déjà été lancé. Aucun rejeu.')
    check(shutil.disk_usage(root).free>=3*2**30,'Espace insuffisant pour le témoin')
    source = c.plain(a.STORE/name)
    repo = fixtures(a,c,root,cached_only=True)
    empty = a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
    helper = camera_check()
    runs,fire,reference = witness_source(a,c,repo,info,remaining,empty,source,helper)
    base,trial = repo/'B4',root/'sans-feu'
    model,envelope = without_fire(c,base)
    dest = trial/'package'
    dest.mkdir(parents=True)
    c.write_new(trial/'modproject.json',model)
    c.write_new(dest/'runtime_rules.json',envelope)
    shutil.copyfile(base/'package/info.toml',dest/'info.toml')
    a.show('B4 • Compilation du témoin','Laisse Visionary et Ryujinx fermés. La copie démarrera automatiquement.')
    a.compile_package(c,trial,dest)
    check_witness(a,c,base,trial)
    a.record(f"B4 • Quatre zones finales en magie native. Son de feu et 12 autres zones inchangés. Révision {envelope['revision'][:12]}.")
    work,pair,measures = run_one(a,c,p,root,repo,info,'B4','standalone',built,remaining,empty,runs,
                                 visual=visual_guide(a,helper),witness_source_name=name)
    plan,rows = pair
    run_id = plan['config']['run']
    check(run_id not in runs+info['runs'] and plan['config']==dict(fire[0]['config'],run=run_id)
          and plan['project']!=fire[0]['project'] and plan['registered']==fire[0]['registered'],
          'Séance témoin ou projet étranger')
    check_witness(a,c,base,trial)
    check_publication(work)
    report = measures[0]
    stamp = visual_stamp(c,work,run_id,runs)
    stamp.update(build=a.REV,case='B4',role='native_collision_control',revision=envelope['revision'],
                 package=c.digest(work/'package/plugin.nro'),manifest=c.digest(work/'package/runtime_rules.json'),
                 project=plan['project'],fire_project=fire[0]['project'],fire_images=c.digest(source/'B4_standalone/images/images.json'),
                 starts=[bowser_start(fire[1],reference),bowser_start(rows,report)],
                 charges=[r['targets'][0]['charge'] for r in (reference,report)],
                 same_signature=report['signature']==reference['signature'],travel=[reference['travel'],report['travel']])
    c.write_new(work/'relecture.json',stamp)
    dest,n = pack_witness(a,c,work,stamp)
    a.record(f"B4 • {run_id} • {n} images • charges {stamp['charges']} • dégâts et cadence normalisés identiques {stamp['same_signature']}")
    a.record('Témoin local vérifié • '+str(dest))
    a.show('B4 • Copie restaurée','Envoie le bilan et le ZIP '+dest.name+' créé sur le Bureau. Aucune autre manipulation en jeu.')


def run_visual(a,c,p,root,info,built,remaining,name):
    check(re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',name),'Nom du contrôle B4 invalide')
    control = c.plain(a.STORE/name)
    check(not any(c.read(c.plain(path))['control']==name for path in a.STORE.glob('A75_B_*/visuel.json')),
          'Contrôle visuel déjà lancé pour cette séance. Aucun rejeu.')
    check(shutil.disk_usage(root).free>=3*2**30,'Espace insuffisant pour les images')
    repo = fixtures(a,c,root,cached_only=True)
    empty = a.a6_spec(c,a.STORE/'A75_Premier')['script']['sessions'][0][0]['message']['rules']
    runs,live,reference = prior_visual(a,c,repo,info,remaining,empty,control)
    helper = camera_check()
    c.write_new(root/'visuel.json',dict(control=name,runs=runs,checker=engine(a,c),capture=c.digest(Path(helper[-1]))))
    work,pair,measures = run_one(a,c,p,root,repo,info,'B4','standalone',built,remaining,empty,runs,
                                 visual=visual_guide(a,helper))
    run_id = pair[0]['config']['run']
    check(run_id not in runs+info['runs'],'Séance visuelle réutilisée')
    c.compare(live,pair)
    check(measures[0]['signature']==reference['signature'],'Chronologie ou dégâts différents')
    page,n = gallery(c,work)
    c.write_new(work/'relecture.json',visual_stamp(c,work,run_id,runs))
    a.record(f'B4 • {run_id} • {n} images • {page}')
    a.show('B4 • Copie restaurée','Revois le dernier impact au ralenti. Indique si les flammes sont visibles, absentes ou indécidables.')
    os.startfile(str(page))


def run(a,folder,c,p):
    c.closed()
    first = c.plain(a.STORE/'A75_Premier')
    old = c.read(c.plain(first/'backup.json'))
    sd = c.plain(Path(old['sd']))
    source,base,copy = a.isolated(c,sd)
    before = old['before']
    check(old['build']==a.PREVIOUS and folder.parent==a.STORE and copy not in folder.parents and
          base not in folder.parents and c.PRIORITIES.as_posix() not in before,
          'Révision, priorité ou emplacement de la copie différent')
    pending = [c.plain(x.parent) for x in a.STORE.glob('A75_B_*/B[1-4]_*/intent.json')
               if not c.plain(x.parent/'restored.json').exists()]
    if pending:
        check(len(pending)==1,'Plusieurs restaurations B en attente')
        restore(a,c,pending[0],sd,before)
        check(c.inventory(source)==before,'Inventaire d’origine modifié')
        a.show('Copie rétablie','Restauration vérifiée. Relance la même commande pour reprendre.')
        return
    _,remaining = a.check_pair(c,first,source,base,copy,sd,before)
    a.show('B • Vérifications','Relecture des neuf captures et du plugin. Garde les applications fermées.')
    built = c.plain(a.REPO/'plugins/slight_replica/target/aarch64-skyline-switch/release'/c.LIVE.name)
    info = audit_a(a,c,before,sd,built)
    if 'VISIONARY_B_TEMOIN' in os.environ:
        return run_witness(a,c,p,folder,info,built,remaining,os.environ['VISIONARY_B_TEMOIN'])
    if 'VISIONARY_B_VISUEL' in os.environ:
        return run_visual(a,c,p,folder,info,built,remaining,os.environ['VISIONARY_B_VISUEL'])
    archive = None
    name = os.environ.get('VISIONARY_B_REPRISE')
    control_archive = None
    control_name = os.environ.get('VISIONARY_B_CONTROLE')
    zelda_archive = None
    zelda_name = os.environ.get('VISIONARY_B_ZELDA')
    if name:
        check(re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',name),'Nom de séance B invalide')
        archive = c.plain(a.STORE/name)
        check(all(c.plain(archive/(case+'_'+mode)/'conforme.json').is_file()
                  for case in CASES[:2] for mode in MODES),'Quatre dossiers Mario complets requis pour la reprise.')
    if control_name:
        check(archive and re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',control_name),
              'Dossier de contrôle B2 invalide')
        control_archive = c.plain(a.STORE/control_name)
        check(c.plain(control_archive/'B2_live/conforme.json').is_file(),
              'Contrôle B2 absent. Aucune séance relancée.')
    if zelda_name:
        check(control_archive and re.fullmatch(r'A75_B_\d{8}_\d{6}_\d{6}',zelda_name),
              'Reprise de Zelda sans les deux dossiers Mario')
        zelda_archive = c.plain(a.STORE/zelda_name)
        check(all(c.plain(zelda_archive/(case+'_'+mode)/'conforme.json').is_file()
                  for case in CASES[2:] for mode in MODES),'Dossier de Zelda incomplet. Aucun rejeu.')
    check(min(shutil.disk_usage(d).free for d in (folder,a.REPO,sd))>=3*2**30,
          'Espace insuffisant pour les compilations et les captures')
    empty = a.a6_spec(c,first)['script']['sessions'][0][0]['message']['rules']
    repo = fixtures(a,c,folder)
    used, paths, warnings, results = [],[],[],{}
    control = None
    zelda = None
    seen = set(info['runs'])
    for case in CASES:
        sessions, reports = [],[]
        for mode in MODES:
            work, pair, measures = run_one(a,c,p,folder,repo,info,case,mode,built,remaining,empty,
                                           used.copy(),archive if case in CASES[:2] else zelda_archive)
            run_id = pair[0]['config']['run']
            check(run_id not in seen,'Séance réutilisée')
            seen.add(run_id)
            paths.append(str(work))
            used.append(run_id)
            if c.read(work/'mesures.json')['exit_code']:
                warnings.append(case+' '+mode)
            sessions.append(pair)
            reports.append(measures)
        c.compare(*sessions)
        if case=='B2' and archive is not None:
            control = placement_control(sessions,reports)
            check(control or not control_archive,'Contrôle B2 sans écart initial')
            if control:
                # La première paire reste archivée. Un seul contrôle indépendant,
                # choisi d'après la distance avant contact, sans changer le seuil.
                control['paths'] = paths[-2:]
                ref = control['distances'][1]
                if control_archive:
                    check(c.read(c.plain(control_archive/'controle-placement.json'))==control,
                          'Le contrôle B2 concerne une autre paire')
                    a.record('B2 • Relecture du contrôle de placement, sans rejeu.')
                else:
                    a.record(f"B2 • distances initiales {control['distances'][0]:.3f} et {ref:.3f}. "
                             "Les quatre captures sont conservées. Reprise du Live seul.")
                c.write_new(folder/'controle-placement.json',control)
                work, pair, measures = run_one(a,c,p,folder,repo,info,case,'live',built,remaining,empty,
                                               used.copy(),archive=control_archive,reference=ref)
                run_id = pair[0]['config']['run']
                check(run_id not in seen,'Contrôle B2 réutilisé')
                seen.add(run_id)
                gap = guard_gap(pair[1],measures[1])
                check(abs(gap-ref)<=.5,'Distance de départ du contrôle B2 incompatible')
                if c.read(work/'mesures.json')['exit_code']:
                    warnings.append('B2 reprise Live')
                sessions[0],reports[0] = pair,measures
                used[-2],paths[-2] = run_id,str(work)
                control.update(run=run_id,distance=gap,travel_live=measures[1]['travel'])
                a.record(f"B2 • contrôle à {gap:.3f}, témoin à {ref:.3f}. "
                         f"Déplacements {measures[1]['travel']} et {reports[1][1]['travel']}.")
                c.compare(*sessions)
        if case=='B4' and zelda_archive is not None:
            zelda = bowser_control(sessions,reports)
            if zelda:
                zelda['paths'] = paths[-2:]
                ref = zelda['starts'][0]
                c.write_new(folder/'controle-zelda.json',zelda)
                a.record('B4 • Écart initial conservé. Un seul contrôle autonome avec Bowser au repos.')
                work,pair,measures = run_one(a,c,p,folder,repo,info,case,'standalone',built,remaining,
                                              empty,used.copy(),reference=ref)
                run_id = pair[0]['config']['run']
                check(run_id not in seen,'Séance B4 réutilisée')
                seen.add(run_id)
                initial = bowser_start(pair[1],measures[0])
                check(bowser_ready(initial,ref),'Placement B4 différent au départ')
                residual = bowser_window(pair[1],measures[0])
                if c.read(work/'mesures.json')['exit_code']:
                    warnings.append('B4 reprise autonome')
                sessions[1],reports[1] = pair,measures
                used[-1],paths[-1] = run_id,str(work)
                zelda.update(run=run_id,start=initial,residual=residual,travel_solo=measures[0]['travel'])
                a.record(f"B4 • distances {ref['gap']:.3f} et {initial['gap']:.3f} • "
                         f"déplacements {reports[0][0]['travel']} et {measures[0]['travel']}")
                c.compare(*sessions)
        for live,solo in zip(*reports):
            matches(live,solo)
        results[case] = [r['signature'] for r in reports[0]]
        a.record(case+' • parité contrôlée sur le projet, les commandes, les cibles et le déplacement.')
        del sessions, pair
    check(c.inventory(source)==c.inventory(sd)==before,'Écart final des fichiers')
    # Les indices côté attaquant et côté défenseur restent séparés dans les preuves.
    reactions = [results[name][1]['reactions'] for name in CASES[:2]]
    contrast = reactions==[[1],[1,2]]
    a.record(f'Bouclier • phases avec réaction mesurée en continuation et en nouvelle frappe {reactions}')
    c.write_new(folder/'bilan.json',dict(info=info,runs=used,paths=paths,results=results,control=control,
                shield_contrast=contrast,unexpected_exit=warnings,zelda=zelda))
    detail = 'Copie restaurée. Inventaire de la source inchangé. Envoie le bilan.'
    if warnings:
        detail += ' Sorties anormales après capture sur '+', '.join(warnings)+'.'
    title = '8/8 • B1 à B4 conformes' if contrast else '8/8 • Réaction du bouclier à vérifier'
    a.show(title,detail,'#ffc891' if warnings or not contrast else '#8bf5bb')
