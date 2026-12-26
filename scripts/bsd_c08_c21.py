"""C08 + C21. Un seul démarrage BSD, deux ouvertures du même projet sur la copie."""
from copy import deepcopy
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.request import urlopen
import os
import queue
import re
import shutil
import subprocess
import sys
import time
import types

PIN = '943d0ef8d7f845de0eadc3f6e85ef961b0df4ce4'
READER = 'fe970ef48d3bd40841b4cce2131bf2f7bf017943064dd3f0dc38a8e145d4d27b'
STAGE = 'C08C21'
NAME = 'Essai75'
MOVE = 59565922613
FAMILY = 'hitbox_rules_scoped'
SETUP = ('Plante Piranha J1, Mario CPU immobile, costumes 1. Terrain d’entraînement à 1x, '
         'usure désactivée, 0 %. Ne frappe pas. Le panneau ouvrira Visionary.')
GREEN = '#8bf5bb'


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def reader():
    url = f'https://raw.githubusercontent.com/Deklou/Direct_Visionary/{PIN}/scripts/bsd_c01.py'
    with urlopen(url, timeout=30) as reply:
        raw = reply.read()
    check(sha256(raw).hexdigest() == READER, 'Lecteur C01 différent')
    mod = types.ModuleType('bsd_c01')
    exec(compile(raw, 'bsd_c01.py', 'exec'), vars(mod))
    return mod


def previous(ctx, c):
    a, t = ctx.d.a, ctx.t
    ctx.witness = t.module(t.BUILD, 'tests/nro3/validation/witnesses.py', t.WITNESS_SHA)
    # Récupérer la référence déjà vérifiée pendant l’unique relecture de C07.
    verified = []
    def prior(*args):
        data = ctx.v.previous(*args)
        verified.append(data)
        return data
    v = types.SimpleNamespace(previous=prior, archive=ctx.v.archive, verify=ctx.v.verify)
    shadow = types.SimpleNamespace(**vars(ctx))
    shadow.v = v
    ctx.s.history(shadow, c)
    (info, live, _, wanted, history), = verified
    path = ctx.b.sealed(c, a.STORE, 'A75_C01_*/bilan.json', ctx.c01)
    note = c.read(path)
    check(note['controller'] == t.BUILD and note['previous'] == ctx.relecture and note['item'] == 'C01'
          and note['reference'] == c.digest(c.plain(path.parent/'temoin.json'))
          and note['restoration'] == c.digest(c.plain(path.parent/'restored.json'))
          and c.digest(live) == wanted[c.LIVE.as_posix()], 'Lien C01, restauration ou Live différent')
    ctx.b.original_files(a, c, info, path.parent)
    a.record('C01 • bilan et restauration relus. C07 et C22 conservés. Aucun rejeu.')
    return info, live, history


def reference(ctx, c, history):
    # C3 a déjà exécuté les deux commandes sur le premier costume.
    # L’éditeur rouvrira le groupe natif complet, sans la règle d’annulation.
    a = ctx.d.a
    valid = history['retained']
    def archived(step):
        paths = (c.plain(x).parent for x in a.STORE.glob(f'A75_*/{step}/pilot/plan.json')
                 if c.load_plan(c.plain(x).parent)['config']['run'] in valid)
        out = ctx.b.unique(paths, 'Référence '+step)
        plan, rows = c.verify(out, ctx.e.BEFORE)
        check(valid[plan['config']['run']][1] == c.digest(out/'finish.json')
              and plan['config']['kind'] == 81 and plan['config']['motion'] == MOVE,
              'Séance de référence différente • '+step)
        return out, plan, rows
    out, plan, rows = archived('C3')
    sites = [[r['data']['command'],r['data']['site']] for r in rows if r['event']=='dispatch']
    check(len(sites)==4 and sites[:2]==sites[2:] and [x[0] for x in sites[:2]]==['ATTACK','ATTACK_CLEAR_ID'],
          'Commandes de C3 différentes')
    rules = plan['script']['sessions'][0][0]['message']['rules'][FAMILY]
    check(len(rules)==4 and all(r['fighter_kind']==81 and r['motion']==MOVE and r['costume_slots']==[0]
                               for r in rules), 'Portée de C3 différente')
    injected = {r['inject']['command']:r['inject'] for r in rules if r.get('inject')}
    hit = injected['ATTACK']
    check(len(injected)==2 and hit['args'][3]['v']==10 and hit['args'][8]['v']==35
          and hit['frame']==3 and injected['ATTACK_CLEAR_ID']['frame']==11, 'Référence de contact différente')
    doc = c.read(c.plain(out/'modproject.json'))
    plant = doc['fighters']['packun']
    banks = [b for b in plant['scoped_acmd'] if 'attack_air_hi' in b['edits'].get('acmd',{})
             and 'attack_air_hi' in b['edits'].get('move_sources',{})
             and 0 in b['binding']['scope']['slots']]
    bank = deepcopy(ctx.b.unique(banks,'Source de l’aérien haut'))
    scope = bank['binding']['scope']
    check(scope['slots']==list(range(8)) and scope['fighter']=='packun'
          and scope['key']=='packun' and bank['binding'].get('authored_name_id') is None,
          'Identité de la Plante différente')
    bank['edits'] = {k:{'attack_air_hi':bank['edits'][k]['attack_air_hi']} for k in ('acmd','move_sources')}
    record = bank['edits']['acmd']['attack_air_hi']
    check(record['fighter']=='packun' and record['move_name']=='attack_air_hi'
          and len(record['hitboxes_pristine'])==1 and record['hitboxes_pristine'][0]['damage']==10,
          'Référence native de la Plante à vérifier')
    project = dict(version=25,name=NAME,fighters={'packun':dict(scoped_acmd=[bank])})
    return project, dict(run=plan['config']['run'], commands=sites[:2], injections=injected)


# Ce test hors jeu ne fait pas partie de l’exécutable lancé. Le projet est
# reconstruit par l’éditeur, enregistré, puis rouvert avant les deux compositions.
RUST = r'''
#[test]
fn c08_pair_on_copy() {
    use crate::data::{FighterEntry, FighterSource};
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("VISIONARY_C08_OUT").unwrap());
    let path = root.join("Essai75/modproject.json");
    let mut model: ModProjectFile = serde_json::from_slice(&fs::read(root.join("source.json")).unwrap()).unwrap();
    model.migrate().unwrap();
    let bank = &mut model.fighters.get_mut("packun").unwrap().scoped_acmd[0].edits;
    let base = crate::acmd::parse_acmd_script(&bank.move_sources["attack_air_hi"].body);
    let edit = bank.acmd.get_mut("attack_air_hi").unwrap();
    edit.hitboxes = edit.hitboxes_pristine.clone();
    assert_eq!(edit.hitboxes.len(),1);
    let hit = &mut edit.hitboxes[0];
    assert_eq!((hit.active_start,hit.active_end,hit.id),(7,9,0));
    hit.active_start = 4;
    hit.active_end = 11;
    hit.size = 35.;
    edit.script = rebuild_script_from_hitboxes(&base,&edit.hitboxes);
    fs::write(&path,serde_json::to_vec_pretty(&model).unwrap()).unwrap();
    let load = || {
        let mut project: ModProjectFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        project.migrate().unwrap();
        crate::mod_export::validate_project(&project).unwrap();
        project
    };
    let mut input = load();
    let mut app = VisionaryApp::initial_state(
        egui::Context::default(), Default::default(), None, Vec::new(), Default::default(), false,
    );
    let who = "packun";
    let slots: Vec<u8> = (0..8).collect();
    app.state.fighters.push(FighterEntry {
        name: who.into(), display_name: who.into(), param_path: PathBuf::new(),
        slots: slots.clone(), fighter_dir: PathBuf::new(), source: FighterSource::DataRoot,
    });
    app.cancel_base_slots.insert(who.into(), slots);
    app.scoped_acmd_banks.insert(who.into(), input.fighters.remove(who).unwrap().scoped_acmd);
    let report = app.rebuild_all_saved_live_rules();
    assert!(report.replayed_moves==1 && report.inactive_acmd_banks==0 &&
        report.missing_fighter.is_empty() && report.missing_source.is_empty() &&
        report.missing_capture_donor.is_empty() && report.missing_runtime_constant.is_empty() &&
        report.rejected_rates.is_empty(), "{}", report.status_suffix());
    let mut rows = vec![];
    app.send_scoped_acmd_union(&app.hitbox_rules_store, |bank| &bank.hitboxes, |rules| {
        for &(kind, slots, rule) in rules {
            rows.push(scoped_wire(kind, slots, rule).unwrap());
        }
    });
    crate::rule_identity::order_hits(&mut rows);
    let project = load();
    let snapshot = build_snapshot(&project, |b| app.verified_acmd_binding(b), Vec::new()).unwrap();
    assert_eq!(snapshot[H],json!(rows));
    let dest = root.join("package");
    let (package, source) = shared_export::package(&path,&dest,snapshot,None,&project).unwrap();
    assert!(source.is_none());
    let bytes = serde_json::to_vec_pretty(&package).unwrap();
    let id = crate::mod_project::read_mod_id(&path).unwrap().unwrap();
    assert_eq!(package["id"],json!(id));
    let mut registry = compose::Registry::default();
    assert!(registry.insert(package,bytes.len()).unwrap().starts_with("registered "));
    let (installed, notes) = registry.plan().unwrap();
    assert!(notes.is_empty());
    let mut live = compose::empty();
    live[H] = json!(rows);
    let defaults = json!({"global":{},"fighters":{}});
    live["wavedash_mechanics"] = defaults.clone();
    let removed = registry.without(&id).unwrap();
    for baseline in [&installed, &removed] {
        let (result, _) = compose::preview_report(baseline,&live,&defaults).unwrap();
        assert_eq!(result[H],installed[H]);
    }
    fs::write(dest.join("runtime_rules.json"),bytes).unwrap();
    fs::write(root.join("live.json"),serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
    println!("C08_PROJECT_READY");
}
'''


def project_at(root):
    return root/NAME/'modproject.json'


def inspect_project(c, root, ref):
    path = c.plain(project_at(root))
    side = c.plain(path.with_suffix('.visionary-id'))
    ident = side.read_text('ascii').strip()
    doc = c.read(path)
    pack = c.read(c.plain(root/'package/runtime_rules.json'))
    rows = c.read(c.plain(root/'live.json'))
    rules = pack['rules']
    check(doc['name']==pack['name']==NAME and set(doc['fighters'])=={'packun'}
          and pack['id']==ident and re.fullmatch('[a-f0-9]{32}',ident)
          and not os.path.lexists(path.with_suffix('.visionary-pending'))
          and not pack['files'] and not pack['scripts'] and pack['abi']==1
          and rules['game_version']=='13.0.5' and rows==rules[FAMILY] and len(rows)==4
          and all(not v for k,v in rules.items() if k not in ('game_version','format_version',FAMILY)),
          'Projet, identité ou règles du paquet différents')
    scope = all(r['fighter_kind']==81 and r['motion']==MOVE and r['costume_slots']==list(range(8))
                for r in rows)
    sites = [(r.get('category',0),bool(r.get('inject'))) for r in rows]
    check(scope and sorted(sites)==[(0,False),(0,True),(37,False),(37,True)]
          and rows[sites.index((0,False))]['suppress']
          and {r['inject']['command']:r['inject'] for r in rows if r.get('inject')}==ref['injections'],
          'Création ou retrait de zone différents du témoin C3')
    return dict(id=ident, project=c.digest(path), sidecar=c.digest(side),
                manifest=c.digest(root/'package/runtime_rules.json'), commands=ref['commands'])


def compile_all(ctx, c, root, temp, history):
    a, d1 = ctx.d.a, ctx.h.net.d1
    project, ref = reference(ctx,c,history)
    c.write_new(root/'source.json',project)
    c.write_new(root/'reference.json',ref)
    for name in (NAME,'package','editeur'):
        c.plain(root/name).mkdir()
    check(shutil.disk_usage(temp).free>=7*2**30 and not os.environ.get('CARGO_BUILD_TARGET'),
          '7 Gio libres nécessaires pour les compilations temporaires, sans cible personnalisée')
    local = ctx.m.reader('bsd_ecarts.py').tool('bsd_impact_local.py')
    check((local['BEFORE'],local['AFTER'])==(ctx.e.BEFORE,ctx.t.BUILD), 'Révision inattendue')
    repo = temp/'s'
    repo.mkdir()
    git = local['checkout'](repo)
    def clean():
        check(git('rev-parse','HEAD')==ctx.t.BUILD and not git('diff','--name-only','HEAD'),
              'Sources de la copie temporaire différentes')
    clean()
    env = {k:v for k,v in os.environ.items() if not k.upper().startswith('VISIONARY_')}
    env.update(CARGO_TERM_COLOR='never',TEMP=str(temp),TMP=str(temp))
    args = ['--locked','--release','--bin','visionary','--target-dir',str(temp/'target')]
    a.show('C08 + C21 • Éditeur', 'Compilation Windows dans une copie temporaire. Plusieurs minutes possibles.')
    d1.execute(['cargo','+stable','build',*args],repo,root/'compilation-editeur.log',env)
    clean()
    binary = c.plain(temp/'target/release/visionary.exe')
    image = c.plain(root/'editeur/visionary.exe')
    shutil.copyfile(binary,image)
    sha = c.digest(image)
    with image.open('rb') as exe:
        check(exe.read(2)==b'MZ' and c.digest(binary)==sha, 'Éditeur Windows différent')
    a.record('Éditeur vérifié • '+ctx.t.BUILD[:12]+' • '+sha)
    a.show('C08 + C21 • Projet','Vérification de la réouverture et des deux compositions avant installation.')
    testfile = c.plain(repo/'src/app/standalone_runtime/nro3.rs')
    original = testfile.read_bytes()
    try:
        testfile.write_bytes(original+RUST.encode())
        check(git('diff','--name-only')=='src/app/standalone_runtime/nro3.rs', 'Autre changement temporaire')
        log = root/'preparation.log'
        d1.execute(['cargo','+stable','test',*args,'c08_pair_on_copy','--','--nocapture'],repo,log,
                   dict(env,VISIONARY_C08_OUT=str(root)))
        text = log.read_text('utf-8',errors='replace')
        check(text.count('C08_PROJECT_READY')==1 and 'test result: ok. 1 passed; 0 failed' in text,
              'Réouverture ou parité hors jeu à vérifier')
    finally:
        testfile.write_bytes(original)
    clean()
    proof = inspect_project(c,root,ref)
    a.show('C08 + C21 • Paquet','Compilation du seul paquet de la Plante. Aucun déploiement par l’éditeur.')
    import shlex
    def wsl(path):
        value = c.plain(path).as_posix()
        check(re.fullmatch('[A-Za-z]:/[^\r\n]+',value), 'Lecteur Windows non reconnu')
        return shlex.quote('/mnt/'+value[0].lower()+value[2:])
    src = repo/'plugins/slight_replica'
    folder = root/'package'
    cmd = (f'cd {wsl(src)} && git rev-parse HEAD | grep -Fxq {ctx.t.BUILD} && '
           'unset VISIONARY_STANDALONE_SOURCE && CARGO_TERM_COLOR=never '
           f'VISIONARY_RUNTIME_RULES={wsl(folder/"runtime_rules.json")} CARGO_TARGET_DIR=target-runtime-sound '
           "RUSTFLAGS='-C link-arg=-Wl,--gc-sections' "
           'cargo skyline build --release --features shared-runtime,effect-transform-test')
    d1.execute(['wsl.exe','--','bash','-lc',cmd],src,root/'compilation-paquet.log',env)
    clean()
    release=Path('target-runtime-sound/aarch64-skyline-switch/release')/c.LIVE.name
    binary=ctx.b.unique([c.plain(base/release) for base in (src,repo) if (base/release).is_file()],
                        'Sortie du paquet')
    raw = binary.read_bytes()
    a.verify_package(raw,(folder/'runtime_rules.json').read_bytes())
    check(('nro3-'+ctx.t.BUILD).encode() in raw and c.digest(image)==sha,
          'Révision du paquet ou empreinte de l’éditeur différente')
    with (folder/'plugin.nro').open('xb') as f:
        f.write(raw)
    with (folder/'info.toml').open('x',encoding='utf-8',newline='\n') as f:
        f.write('display_name = "Essai75"\n')
    files = a.contents(c,folder)
    check(set(files)=={'.','info.toml','runtime_rules.json','plugin.nro'}
          and inspect_project(c,root,ref)==proof, 'Paquet ou identité modifié pendant la compilation')
    proof.update(build=ctx.t.BUILD,sha=sha,files=files,ref=c.digest(root/'reference.json'),
                 test=sha256(RUST.encode()).hexdigest())
    c.write_new(root/'preparation.json',proof)
    a.record('Projet rouvert hors jeu • superposition et remplacement vérifiés par le planificateur.')
    a.record('Paquet • '+files['plugin.nro'])
    return proof,repo


def check_files(c, root, proof):
    path = c.plain(project_at(root))
    side = c.plain(path.with_suffix('.visionary-id'))
    check(c.digest(path)==proof['project'] and c.digest(side)==proof['sidecar']
          and side.read_text('ascii').strip()==proof['id']
          and not os.path.lexists(path.with_suffix('.visionary-pending')),
          'Le projet jetable ou son identité a changé')


# Le Hub écrit ces deux préférences lorsqu’un projet est ouvert. Seuls les
# contenus produits par l’ouverture de ce projet peuvent être remis en place.
HUB = ('project_path','recent_projects')


def hub_files(c):
    folder = c.plain(Path(os.environ['APPDATA'])/'visionary')
    check(folder.is_absolute() and folder.is_dir(), 'Profil du Hub à vérifier')
    return [c.plain(folder/name) for name in HUB]


def backup_hub(c, root):
    dest = c.plain(root/'hub')
    dest.mkdir()
    saved = {}
    for path in hub_files(c):
        if not path.exists():
            saved[path.name] = None
            continue
        check(path.is_file() and path.stat().st_nlink==1 and path.stat().st_size<131072,
              'Préférence du Hub non ordinaire')
        shutil.copyfile(path,dest/path.name)
        saved[path.name] = c.digest(path)
        check(c.digest(dest/path.name)==saved[path.name], 'Sauvegarde du Hub différente')
    c.write_new(dest/'avant.json',saved)


def fingerprint(paths):
    return [(v.stat().st_mtime_ns,v.stat().st_size) if v.exists() else None for v in paths]


def is_test_path(value, root):
    return Path(value.removeprefix('\\\\?\\'))==project_at(root)


def opened(c, root, before):
    paths = hub_files(c)
    if not all(path.exists() for path in paths):
        return False
    try:
        if not all(new!=old for new,old in zip(fingerprint(paths),before)):
            return False
        return all(is_test_path(path.read_text('utf-8').splitlines()[0].strip(),root) for path in paths)
    except (OSError,IndexError,UnicodeError):
        return False


def restore_hub(c, root):
    c.closed()
    folder = c.plain(root/'hub')
    saved = c.read(c.plain(folder/'avant.json'))
    check(set(saved)==set(HUB), 'Sauvegarde du Hub inconnue')
    for path in hub_files(c):
        f = c.plain(folder/path.name)
        prior = saved[path.name]
        check((not f.exists() and prior is None) or (prior is not None and c.digest(f)==prior),
              'Préférence sauvegardée différente')
        if not path.exists() and prior is None:
            continue
        if prior is not None and path.is_file() and c.digest(path)==prior:
            continue
        check(path.is_file() and path.stat().st_nlink==1, 'Préférence du Hub à contrôler')
        current = path.read_text('utf-8')
        old = [] if prior is None else [x.strip() for x in f.read_text('utf-8').splitlines() if x.strip()]
        lines = current.splitlines()
        check(lines and is_test_path(lines[0],root)
              and lines[1:]==(old[:9] if path.name=='recent_projects' else []),
              'Préférence extérieure à l’essai, conservée • '+path.name)
        changed = c.digest(path)
        if prior is None:
            check(not (folder/(path.name+'.essai')).exists(), 'Sauvegarde du test déjà présente')
            path.rename(folder/(path.name+'.essai'))
        else:
            tmp = c.plain(path.parent/('.'+root.name+'-'+path.name))
            with f.open('rb') as src, tmp.open('xb') as out:
                shutil.copyfileobj(src,out)
            check(c.digest(tmp)==prior and c.digest(path)==changed, 'Préférence modifiée en parallèle')
            tmp.replace(path)
        check((not path.exists() if prior is None else c.digest(path)==prior), 'Restauration du Hub incomplète')
    if not (folder/'retabli.json').exists():
        c.write_new(folder/'retabli.json',saved)


def scenario(ident):
    return dict(filter=dict(kind=81,motion=MOVE,bones=[],ticks=10800,stride=1),
                checks=[],registered=[ident])


def pair(row):
    return row['client'],row['generation']


def trace_type(net):
    class Session(net.Trace):
        def start(self,c,sd,select=None):
            self.rows = []
            net.a.Trace.start(self,c,sd,select)
            raw = self.path.read_text('utf-8-sig')
            check(not any(x in raw for x in ('NRO2 refused','NRO2 late package refused',
                  'NRO2 generation refused','NRO2 Live refused','ARCropolis conflict','ACMD conflict')),
                  'Conflit ou refus au démarrage')
        def poll(self):
            batch = super().poll()
            self.rows.extend(batch)
            if batch:
                self.tick = batch[-1]['tick']
                self.done = batch[-1]['event']=='end'
            return batch
        def step(self):
            self.read()
            check(not self.done and time.monotonic()<self.deadline, 'Fin de capture avant le signal')
            time.sleep(.055)
        def last_install(self,start):
            for row in reversed(self.rows):
                if row['seq']<=start:
                    break
                if row['event']=='installed':
                    return row
            return None
    return Session


def marks(c, root, proof, image, proc, args, index, game, net, peer):
    # Le handle de Popen reste celui de l’instance lancée ici. Pas de recherche
    # de processus par nom, de commande globale, ni d’arrêt du second éditeur.
    check(index==1 and proc.args==args==[str(root/'editeur/visionary.exe'),'--no-auto-deploy']
          and proc.pid!=game.pid and game.poll() is None and proc.poll() is None
          and c.digest(c.plain(image))==proof['sha'], 'Arrêt forcé refusé • autre exécutable ou processus')
    check_files(c,root,proof)
    check(opened(c,root,[None,None]) and net.paired(net.sockets(),7878,game.pid,proc.pid)==[peer]
          and proc.poll() is None, 'Arrêt forcé refusé • projet ou connexion à vérifier')


def status_code(ctx, trace, proof, proc):
    # Le préfixe n’est jamais donné par le panneau. Le jeu le fournit en réponse
    # au remplacement. Une nouvelle génération seule ne dit pas quel mode a servi.
    a=ctx.d.a
    a.show('2/2 • Dans Status, déplie « Installed settings overridden… »',
           'Lis les 8 caractères après « Replaced project ». Recopie-les ci-dessous, puis valide.')
    ctx.ui.put(('code',None))
    try:
        while True:
            trace.step()
            check(proc.poll() is None,'Deuxième éditeur fermé pendant la lecture de Status')
            try:
                reply=ctx.answers.get_nowait()
            except queue.Empty:
                continue
            if reply is None:
                return None
            if re.fullmatch('[a-f0-9]{8}',reply) and reply==proof['id'][:8]:
                return reply
            a.show('Vérifie les 8 caractères','Dans Status, déplie « Installed settings overridden… ». Ligne « Replaced project ».')
    finally:
        ctx.ui.put(('clear',None))


def guard(trace, start, proc, game):
    check(game.poll() is None and proc.poll() is None, 'Fermeture avant le signal')
    last = trace.last_install(start)
    if last:
        check(not last['data']['partial'],'Mise à jour partielle')
    return last


def project_loaded(ctx,c,root,trace,proc,image,index,start,proof,before):
    net,a=ctx.h.net,ctx.d.a
    game=trace.process
    peer=None
    tag=f'{index}/2 • '
    deadline=time.monotonic()+35
    while True:
        trace.step()
        installed=guard(trace,start,proc,game)
        check(time.monotonic()<deadline, 'Première confirmation Live absente')
        if installed and trace.tick>=installed['tick']+30:
            peers=net.paired(net.sockets(),7878,game.pid,proc.pid)
            if len(peers)==1:
                peer=peers[0]
                break
    blank=installed['seq']
    check(not opened(c,root,before), 'Projet ouvert avant le signal')
    if index==1:
        ctx.ui.put(('copy',str(project_at(root))))
        a.show(tag+'Ouvre le projet de test',
               'Clique sur « Copier le chemin » ici. Dans Visionary, clique sur « Open project… ». Colle avec Ctrl+V dans le nom du fichier et valide.')
    else:
        a.show(tag+'Dans Visionary, clique sur « Resume Essai75 »',
               'Attends le prochain message avant de toucher à Status.')
    try:
        while True:
            trace.step()
            loaded=guard(trace,start,proc,game)
            if (loaded['seq']>blank and trace.tick>=loaded['tick']+35 and opened(c,root,before)):
                break
    finally:
        ctx.ui.put(('clear',None))
    check_files(c,root,proof)
    a.record(tag+'Projet de test relu par le Hub. Mise à jour '+str(loaded['generation'])+'.')
    code=None
    if index==2:
        a.show('2/2 • Dans Visionary, ouvre Status',
               'Coche « Preview instead of installed mod » une seule fois, en bas du menu. Garde Status ouvert.')
        missing=False
        begin=time.monotonic()
        try:
            while True:
                trace.step()
                update=guard(trace,start,proc,game)
                if update['seq']>loaded['seq'] and trace.tick>=update['tick']+25:
                    break
                if not missing and time.monotonic()-begin>15:
                    ctx.ui.put(('missing',None))
                    missing=True
                if ctx.skip.is_set():
                    a.record('Case de remplacement non confirmée. Je conserve le contrôle de relance.')
                    break
        finally:
            ctx.ui.put(('clear',None))
        if not ctx.skip.is_set():
            code=status_code(ctx,trace,proof,proc)
        check(trace.last_install(start)==update,'Nouvel envoi pendant la lecture de Status')
    else:
        update=loaded
    check(pair(loaded)[0]==pair(update)[0] and net.paired(net.sockets(),7878,game.pid,proc.pid)==[peer],
          'Connexion au Live de la copie différente')
    return dict(peer=peer,blank=blank,loaded=loaded['seq'],installed=update['seq'],prefix=code,
                client=update['client'],generation=update['generation'])


def perform(ctx,trace,proc,entry,index):
    a,b=ctx.d.a,ctx.d.b
    tag=f'{index}/2 • '
    key=pair(entry)
    previous=''
    onset=None
    cue=None
    while True:
        begin=len(trace.rows)
        trace.step()
        last=guard(trace,entry['blank'],proc,trace.process)
        check(last and last['seq']==entry['installed'], 'Le projet actif a changé pendant le placement ou le coup')
        for r in trace.rows[begin:]:
            check(r['event'] not in ('restored','refused','superseded'),'Projet refusé ou déconnecté')
            if r['event']!='fighter' or r['data']['kind']!=81:
                continue
            d=r['data']
            if d['motion']==MOVE:
                check(cue is not None, 'Coup avant le vert')
                if onset is None:
                    onset=r['seq']
                    a.show(tag+'Coup détecté','Relâche tout. Laisse la Plante retomber. Ne refais pas le coup.')
            elif onset is not None and not d['air'] and not d['attacks'] and d['status']==0:
                return dict(go=cue,onset=onset,end=r['seq'])
        if onset or cue:
            continue
        ticks=b.stable_ticks(trace.rows,key)
        if not ticks:
            continue
        end=ticks[max(ticks)]
        actors=sorted(end,key=lambda actor:actor[2])
        check([x[2:] for x in actors]==[(0,0),(81,0)], 'Plante J1 et un seul Mario CPU, premiers costumes')
        cpu,player=actors
        gap=abs(end[cpu]['x']-end[player]['x'])
        if gap>16:
            if previous!='approach':
                a.show(tag+'Marche vers Mario','Dans Smash, va jusqu’à toucher Mario. Relâche le stick et attends le vert.')
                previous='approach'
        elif all(not d['air'] and not d['stopped'] and not d['attacks'] and d['status']==0
                 for values in ticks.values() for d in values.values()):
            check(not end[player]['damage'] and (index==2 or not end[cpu]['damage']),
                  'Dégâts initiaux inattendus')
            cue=trace.seq
            a.show(tag+'À toi • Un aérien haut',
                   'Dans Smash, fais un grand saut sur place. En montant, fais une attaque aérienne vers le haut. Relâche tout.',GREEN)
        elif previous!='stop':
            previous='stop'
            a.show(tag+'Arrête-toi ici','Lâche le stick. Attends le vert.')


def one(ctx,c,root,repo,trace,sd,proof,index):
    a,net=ctx.d.a,ctx.h.net
    tag=f'{index}/2 • '
    game=trace.process
    image=c.plain(root/'editeur/visionary.exe')
    check(net.a.port_of(sd)==7878 and c.digest(image)==proof['sha'], 'Éditeur ou port différent')
    check_files(c,root,proof)
    elapsed,skyline=net.wait_server(trace,7878,index)
    env={k:v for k,v in os.environ.items() if not k.upper().startswith('VISIONARY_')}
    env.update(VISIONARY_SD_DIR=str(sd),VISIONARY_PLUGIN_ADDR='127.0.0.1:7878',
               VISIONARY_SKYLINE_LOGGER='1',VISIONARY_SKIP_AUTO_DEPLOY='1',
               VISIONARY_CACHE_DIR=str(root/'cache'))
    before=fingerprint(hub_files(c))
    a.show(tag+'Visionary va s’ouvrir','Laisse Smash ouvert. Attends l’instruction avant de cliquer.')
    args=[str(image),'--no-auto-deploy']
    check(game.poll() is None and not trace.done and pair(trace.rows[-1])==(0,0),
          'Pas de retour au jeu de base avant ouverture')
    start=trace.seq
    with (root/f'editeur-{index}.log').open('xb') as log:
        proc=subprocess.Popen(args,cwd=repo,env=env,stdin=subprocess.DEVNULL,stdout=log,stderr=subprocess.STDOUT)
        try:
            op=project_loaded(ctx,c,root,trace,proc,image,index,start,proof,before)
            op.update(pid=proc.pid,game=game.pid,sha=proof['sha'],project=proof['project'],
                      port=7878,start=start,wait_s=elapsed,skyline=skyline)
            op.update(perform(ctx,trace,proc,op,index))
            op['cue']=trace.seq
            c.write_new(root/f'geste-{index}.json',op)
            check_files(c,root,proof)
            if index==1:
                a.show('Arrêt du premier éditeur de test','Ne ferme rien. Visionary va rouvrir le projet avec toi.')
                marks(c,root,proof,image,proc,args,index,game,net,op['peer'])
                proc.terminate()
            else:
                a.show('Ferme uniquement Visionary','Clique sur la croix de Visionary. Garde Smash en entraînement sans pause.',GREEN)
            restored=None
            while True:
                begin=len(trace.rows)
                trace.step()
                for r in trace.rows[begin:]:
                    if r['event']=='restored':
                        check(restored is None,'Restauration répétée')
                        restored=r
                result=proc.poll()
                if restored and trace.tick>=restored['tick']+30 and result is not None:
                    break
            check((result!=0)==(index==1), 'Sortie de l’éditeur à vérifier')
            check_files(c,root,proof)
            op.update(restored=restored['seq'],after=trace.seq,exit=result,forced=index==1)
            c.write_new(root/f'ouverture-{index}.json',op)
            a.record(tag+('Arrêt forcé de l’éditeur de test' if index==1 else 'Fermeture normale')+
                     ' • retour à la base observé.')
            return op
        finally:
            ctx.ui.put(('clear',None))
            if proc.poll() is None:
                a.show('Ferme Visionary','Ferme uniquement Visionary. Attends ensuite la consigne pour la copie de Ryujinx.','#ffc891')
                proc.wait()


def journal(ctx, c, root, proof, plan, rows, opens):
    ident = c.plain(project_at(root).with_suffix('.visionary-id')).read_text('ascii').strip()
    log = dict(run=plan['config']['run'], opens=opens, comparison=[])
    # Repérer la cible au moment de la hausse, jamais en fonction de son numéro
    # au lancement. Le suivi du CPU peut être segmenté avant le début du saut.
    for index,op in enumerate(opens):
        span = rows[op['installed']:op['end']]
        cpu = [r['data'] for r in span if r['event']=='fighter' and r['data']['kind']==0]
        rises = [y['serial'] for x,y in zip(cpu,cpu[1:]) if ctx.d.b.actor(x)==ctx.d.b.actor(y)
                 and y['damage']>x['damage']]
        target = rises[0] if len(rises)==1 else None
        mode = ident if index==1 and op['prefix']==ident[:8] else None
        log['comparison'].append(dict(replace=mode,target=target,
            **{k:op[k] for k in ('installed','end','client','generation')}))
    log['reopened'] = dict(id=proof['id'],sidecar=ident,installed_id=plan['registered'][0],
                           commands=proof['commands'],project=proof['project'],deltas=[12.0])
    return log


def guide(ctx,root,repo,proof):
    def play(c,p,out,trace,sd):
        trace.deadline=time.monotonic()+360
        ops=[one(ctx,c,root,repo,trace,sd,proof,i) for i in (1,2)]
        check_files(c,root,proof)
        c.write_new(out/'client.json',journal(ctx,c,root,proof,trace.plan,trace.rows,ops))
        ctx.d.a.show('Deux passages enregistrés','Garde Visionary fermé. Laisse Smash tourner au repos jusqu’au signal.')
    return play


def strike(ctx,rows,op,trial,proof):
    from capture import target_changes
    b=ctx.d.b
    window=rows[op['installed']:op['end']]
    player=[r for r in window if r['event']=='fighter' and r['data']['kind']==81]
    action=[r for r in player if r['data']['motion']==MOVE]
    check(action and op['installed']<op['go']<op['onset']==action[0]['seq'] and
          action[-1]['seq']<op['end']<=op['cue'] and not player[-1]['data']['air']
          and player[-1]['data']['status']==0, 'Début ou fin du coup à contrôler')
    jump=player[player.index(action[0])-1]
    src=b.actor(action[0]['data'])
    check(jump['data']['motion'] in (b.hash40('jump_f'),b.hash40('jump_b')) and
          jump['data']['air'] and jump['data']['status']==11 and jump['tick']+1==action[0]['tick']
          and b.actor(jump['data'])==src, 'Grand saut avant le coup à vérifier')
    span=[r for r in action if r['data']['frame']<13]
    ds=[r['data'] for r in span]
    check(ds and span==action[:len(span)] and len(span)<len(action) and
          ds[0]['frame'] in (0,1) and {int(d['frame']) for d in ds}>=set(range(1,13))
          and all(y['tick']==x['tick']+1 and y['data']['frame']>=x['data']['frame']
                  for x,y in zip(span,span[1:]))
          and all(b.actor(d)==src and d['air'] and not d['shield'] and not d['damage']
                  and d['attacks']==int(3<=d['frame']<11) for d in ds),
          'Masque de frappe ou suivi de la Plante différent')
    calls=[r for r in window if r['event']=='dispatch']
    check([[r['data']['command'],r['data']['site']] for r in calls]==proof['commands']
          and len(calls)==2, 'Commandes du coup absentes, différentes ou répétées')
    for call,category,frame in zip(calls,(0,37),(3,11)):
        data=call['data']
        first=next(r for r in span if r['data']['frame']>=frame)
        check((data['object'],data['kind'],data['costume'],data['motion'])==(src[0],81,0,MOVE)
              and data['category']==category and frame<=data['frame']<=frame+.001
              and first['seq']>call['seq'] and first['tick']==call['tick']
              and first['data']['frame']==data['frame'],'Commande décalée ou étrangère')
    following={lo['seq']:[r for r in rows[lo['seq']:hi['seq']-1] if r['event']=='fighter']
               for lo,hi in zip(span,action[1:])}
    targets=[r for batch in following.values() for r in batch]
    check(targets and all(r['data']['kind']==0 and r['data']['costume']==0 and not r['data']['attacks']
                          and r['data']['serial']==trial['target'] for r in targets),
          'Suivi de Mario absent ou ambigu pendant le coup')
    delta=target_changes(span,following,dict(kind=0,costume=0,deltas=[12.0]))
    hits=[r for r in span if r['data']['hit']]
    frozen=[r for r in targets if r['data']['stopped']]
    rise=next(r for r in targets if r['data']['damage']>targets[0]['data']['damage'])
    check(hits and frozen and abs(rise['tick']-frozen[0]['tick'])<=1
          and abs(rise['tick']-hits[0]['tick'])<=2 and 3<=hits[0]['data']['frame']<11,
          'Dégâts, contact et arrêt de Mario à contrôler')
    return dict(deltas=delta,stops=len(frozen),frame=hits[0]['data']['frame'],
                sites=[r['data']['site'] for r in calls])


def verify_item(ctx,c,root,work,proof,plan,rows,log,source,key):
    ops=log['opens']
    check(len(ops)==2 and log==journal(ctx,c,root,proof,plan,rows,ops), 'Journal pilote différent')
    for i,op in enumerate(ops,1):
        check(op==c.read(c.plain(root/f'ouverture-{i}.json')) and
              c.read(c.plain(root/f'geste-{i}.json'))=={k:v for k,v in op.items()
                  if k not in ('restored','after','exit','forced')}, 'Fermeture ou chronologie différente')
        check(op['sha']==proof['sha'] and op['project']==proof['project']
              and op['start']<op['blank']<op['loaded']<=op['installed']<op['cue']
              and all(rows[op[k]-1]['event']=='installed' and rows[op[k]-1]['client']==op['client']
                      for k in ('blank','loaded','installed'))
              and pair(rows[op['installed']-1])==pair(op), 'Projet ou client non établi')
    if key=='C08':
        check(ops[0]['installed']==ops[0]['loaded'] and ops[0]['prefix'] is None
              and ops[1]['installed']>ops[1]['loaded'] and ops[1]['prefix']==proof['id'][:8],
              'Remplacement à confirmer dans Status')
    ctx.witness.specific(work,key,[source],['pilot'],[(plan,rows)],ctx.t.BUILD)
    if key=='C21':
        for op in ops:
            ctx.d.a.record(f"Client {op['client']} • projet rouvert • génération {op['generation']} • "
                           f"retour à la base au passage {rows[op['restored']-1]['tick']}.")
        return 'Arrêt forcé, réouverture du même projet sur un autre client et deux retours à la base.'
    reports=[strike(ctx,rows,op,trial,proof) for op,trial in zip(ops,log['comparison'])]
    for label,rep in zip(('Superposition','Remplacement'),reports):
        ctx.d.a.record(f"{label} • hausse {rep['deltas']} • {rep['stops']} relevés à l’arrêt • contact à {rep['frame']:.3f}.")
    return 'Même identité et deux commandes par geste. Une hausse de 12 % sur Mario dans chacun des deux modes.'


def review(ctx,c,root,info,code):
    a,d2=ctx.d.a,ctx.h.net.d2
    work=root/'session'
    out=work/'pilot'
    proof=c.read(c.plain(root/'preparation.json'))
    plan,rows=c.verify(out,ctx.t.BUILD)
    check_files(c,root,proof)
    check(c.digest(root/'preparation.json')==info['dossier'] and proof['build']==ctx.t.BUILD
          and c.digest(c.plain(root/'editeur/visionary.exe'))==proof['sha']
          and proof['ref']==c.digest(c.plain(root/'reference.json'))
          and proof['files']==a.contents(c,work/'package')==a.contents(c,root/'package')
          and proof['manifest']==c.digest(work/'package/runtime_rules.json')
          and info['candidate']==c.digest(c.plain(work/'live.nro'))==c.digest(info['live'])
          and plan['before']==d2.expected(c,info,True) and plan['mode']=='live'
          and plan['project']==proof['project'] and plan['registered']==[proof['id']]
          and plan['sd']==str(info['sd']) and plan['previous']==c.digest(work/'diag-precedent.txt')
          and ctx.m.THIRD_PARTY<=ctx.b.plugins(c,work), 'Installation, modules tiers ou version différente')
    check(code in (0,0xC0000374),'Sortie BSD inattendue à examiner')
    a.check_boot(c,work)
    a.record(f"Séance {plan['config']['run']} • {rows[-1]['data']['samples']} observations • zéro perte.")
    source=work/'pilote.json'
    if not source.exists():
        shutil.copyfile(out/'client.json',source)
    check(c.digest(c.plain(source))==c.digest(out/'client.json'), 'Journal pilote différent')
    log=c.read(source)
    items={}
    for key,name,expected,limit in [
        ('C21','Relance éditeur','Même jeu et même projet après arrêt forcé du premier éditeur.',
         'Une relance sur la copie BSD avec le projet local de la Plante.'),
        ('C08','Même identité, superposition et remplacement','Même zone et un impact par mode, même identifiant.',
         'Aérien haut de la Plante sur Mario, code de remplacement observé dans Status.')]:
        item=items[key]=dict(name=name,status='remaining')
        try:
            observation=verify_item(ctx,c,root,work,proof,plan,rows,log,source,key)
        except (ValueError,TypeError,KeyError,IndexError,StopIteration) as error:
            item['limit']=str(error) or 'Observation manquante'
            a.record(key+' • À vérifier • '+item['limit'])
            continue
        note=work/(key+'-note.json')
        c.write_new(note,dict(id=key,build=ctx.t.BUILD,outcome='confirmed',expected=expected,
                    observed=observation,source=source.name,source_sha256=c.digest(source),
                    witness='Journal V75 et deux ouvertures de Visionary'))
        item.update(status='verified',expected=expected,observed=observation,runs=['pilot'],
                    evidence=[dict(file=note.name,sha256=c.digest(note))],
                    limit=limit+(' Sortie BSD anormale après capture.' if code else ''))
        a.record(key+' • '+observation)
    c.write_new(work/'bilan.json',dict(build=ctx.t.BUILD,run=plan['config']['run'],previous=ctx.c01,
                dossier=info['dossier'],items=items,finish=c.digest(out/'finish.json'),
                restoration=c.digest(work/'restored.json'),hub=c.digest(root/'hub/retabli.json'),
                console=c.digest(work/'console-ryujinx.log'),exit=code))
    a.record('Empreinte du bilan • '+c.digest(work/'bilan.json'))
    done=all(x['status']=='verified' for x in items.values())
    title='C08 et C21 vérifiés' if done else 'Archives conservées • bilan à examiner'
    a.show(title,'Copie et Hub restaurés. '+('Sortie BSD anormale après capture. ' if code else '')+
           'Envoie le bilan sans relancer.', GREEN if done and not code else '#ffc891')


def configure(ctx):
    a,net=ctx.d.a,ctx.h.net
    record=a.record
    check(net.a is net.d2.a and net.d1 is net.d2.d1 and net.a.STORE==a.STORE,
          'Modules de restauration incohérents')
    net.a.REV=a.REV=ctx.t.BUILD
    net.a.STAGE=a.STAGE=STAGE
    net.a.show=a.show
    net.a.record=lambda s:record(s.replace('Live et D1','Live et Essai75'))
    net.d1.NAME=NAME


def restore(ctx,c,root,info):
    a=ctx.d.a
    work=c.plain(root/'session')
    try:
        if c.plain(work/'intent.json').exists():
            if not c.plain(work/'restored.json').exists():
                ctx.h.net.d2.restore(c,work,info,True)
            ctx.b.original_files(a,c,info,work)
        check(c.inventory(info['source'])==info['before']==c.inventory(info['sd'])
              and not c.plain(info['sd']/c.ARM).exists(),'Restauration ou fin de mesure à vérifier')
        a.record('Copie restaurée et vérifiée. Inventaire de la source inchangé.')
    finally:
        if c.plain(root/'hub/avant.json').exists() and not c.plain(root/'hub/retabli.json').exists():
            restore_hub(c,root)
            a.record('Préférences de projet du Hub vérifiées.')


def recover(ctx,c,root):
    a=ctx.d.a
    prior={p.parent.parent for f in ('session/intent.json','hub/avant.json')
           for p in a.STORE.glob('A75_'+STAGE+'_*/'+f)}
    pending=[v for v in prior if ((v/'session/intent.json').exists() and not (v/'session/restored.json').exists())
             or ((v/'hub/avant.json').exists() and not (v/'hub/retabli.json').exists())]
    if pending:
        check(len(pending)==1,'Plusieurs restaurations en attente. Aucun lancement.')
        old=c.plain(pending[0])
        info=ctx.s.location(a,c,root)
        info['dossier']=c.digest(c.plain(old/'preparation.json'))
        configure(ctx)
        restore(ctx,c,old,info)
        a.show('Restauration vérifiée','Aucun redémarrage du jeu. Envoie ce bilan.')
        return True
    check(not any((v/'session/intent.json').exists() for v in prior),
          'Une préparation a déjà atteint l’installation. Aucun rejeu automatique.')
    return False


def session(ctx,c,p,root,info,exe,proof,repo):
    a,d2=ctx.d.a,ctx.h.net.d2
    sd=info['sd']
    work=c.plain(root/'session')
    work.mkdir()
    diag=c.plain(sd/c.DIAG)
    shutil.copyfile(diag,work/'diag-precedent.txt')
    check(c.digest(diag)==c.digest(work/'diag-precedent.txt'),'Ancien diagnostic différent')
    spec=scenario(proof['id'])
    c.write_new(work/'scenario.json',spec)
    check_files(c,root,proof)
    c.closed()
    backup_hub(c,root)
    try:
        a.show('C08 + C21 • Un seul lancement','La copie va démarrer. Laisse Visionary fermé.')
        wanted=d2.install(c,work,info,True)
        plan=c.prepare(sd,work/'pilot',ctx.t.BUILD,'live',work/'scenario.json',project_at(root))
        check(plan['before']==wanted and plan['registered']==spec['registered']
              and plan['project']==proof['project'] and plan['previous']==c.digest(work/'diag-precedent.txt'),
              'Installation ou projet différent')
        code=a.capture_live(c,p,work,sd,exe,plan,guide(ctx,root,repo,proof),SETUP,
                            reader=trace_type(ctx.h.net)) & 0xFFFFFFFF
        c.write_new(work/'sortie.json',dict(exit=code,run=plan['config']['run']))
    finally:
        restore(ctx,c,root,info)
    review(ctx,c,root,info,code)


def run(c,p,root,ctx):
    a,t=ctx.d.a,ctx.t
    check(root.parent==a.STORE and a.REV==ctx.e.BEFORE and ctx.d.c1.a is a and ctx.stage==STAGE
          and root.name.startswith('A75_'+STAGE+'_'),'Autre lecteur ou dossier')
    c.closed()
    if recover(ctx,c,root):
        return
    a.show('C08 + C21 • Relecture','Garde les applications fermées. Je vérifie les archives et le Live.')
    info,live,history=previous(ctx,c)
    check(a.REV==ctx.e.BEFORE and history['candidate']==t.BUILD and
          not os.path.lexists(c.plain(info['sd']/c.MODS/'visionary_dev')) and
          not os.environ.get('VISIONARY_EDEN_MOD_DIR'),'Révision ou cible personnalisée à contrôler')
    live_hash=c.digest(live)
    exe=t.ensure_setup(a,c,info,root)
    hub_files(c)
    tempbase=c.plain(Path.home()/'AppData/Local/Temp')
    with TemporaryDirectory(dir=tempbase,prefix='v75_') as name:
        proof,repo=compile_all(ctx,c,root,Path(name),history)
        check(t.ensure_setup(a,c,info,root)==exe and c.digest(live)==live_hash,
              'Copie ou Live différent après compilation')
        configure(ctx)
        info=dict(info,work=root,live=live,package=proof['files'],candidate=c.digest(live),
                  identity=proof['id'],dossier=c.digest(root/'preparation.json'))
        session(ctx,c,p,root,info,exe,proof,repo)


def panel(ctx):
    import tkinter as tk
    from tkinter import ttk
    import threading
    a=ctx.d.a
    win=tk.Tk()
    win.title('Visionary 75   •   La Plante   •   C08 et C21')
    win.geometry(f'590x252+{max(0,win.winfo_screenwidth()-625)}+55')
    win.minsize(360,190)
    win.attributes('-topmost',True)
    win.protocol('WM_DELETE_WINDOW',win.bell)
    bar=ttk.Frame(win)
    bar.pack(side='bottom',fill='x',padx=8,pady=6)
    scroll=ttk.Scrollbar(win)
    area=tk.Text(win,wrap='word',font=('Segoe UI',12),bg='#211c30',fg='white',padx=16,pady=10,
                 state='disabled',width=1,height=1,yscrollcommand=scroll.set)
    area.tag_configure('title',font=('Segoe UI',15,'bold'),spacing3=6)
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

    def copy(value,button):
        win.clipboard_clear()
        win.clipboard_append(value)
        button.configure(text='Copié')

    def controls(kind,path):
        for widget in bar.winfo_children():
            widget.destroy()
        if kind=='copy':
            btn=ttk.Button(bar,text='Copier le chemin',command=lambda:copy(path,btn))
            btn.pack(side='left')
        elif kind=='missing':
            ttk.Button(bar,text='Case introuvable • garder la relance seule',command=ctx.skip.set).pack(side='left')
        elif kind=='code':
            box=ttk.Entry(bar,width=12,font=('Consolas',14))
            box.pack(side='left',padx=5)
            def submit(*_):
                text=box.get().strip().lower()
                if not re.fullmatch('[a-f0-9]{8}',text):
                    win.bell()
                    box.selection_range(0,'end')
                    return
                ctx.answers.put(text)
            box.bind('<Return>',submit)
            ttk.Button(bar,text='Valider',command=submit).pack(side='left')
            ttk.Button(bar,text='Incertain',command=lambda:ctx.answers.put(None)).pack(side='right')
        elif kind=='end':
            btn=ttk.Button(bar,text='Copier le bilan',command=lambda:copy('\n'.join(a.history),btn))
            btn.pack(side='left')
            ttk.Button(bar,text='Voir le bilan',command=lambda:render('C08 + C21','\n'.join(a.history),
                       '#a6cbff')).pack(side='left',padx=5)
            ttk.Button(bar,text='Fermer',command=win.destroy).pack(side='right')
            win.protocol('WM_DELETE_WINDOW',win.destroy)

    def refresh():
        try:
            while True:
                event=a.messages.get_nowait()
                if event is None:
                    controls('end',None)
                    return
                render(*event)
        except queue.Empty:
            pass
        try:
            while True:
                controls(*ctx.ui.get_nowait())
        except queue.Empty:
            pass
        win.after(90,refresh)

    render('C08 et C21','Vérification de la copie en cours.','#a6cbff')
    ctx.skip=threading.Event()
    threading.Thread(target=ctx.d.c1.worker,args=(ctx,),daemon=False).start()
    refresh()
    win.mainloop()


def main(bilan,relecture,c01):
    check(os.name=='nt' and sys.version_info>=(3,10) and
          all(re.fullmatch('[a-f0-9]{64}',s) for s in (bilan,relecture,c01)),
          'Windows, Python 3.10+ et trois empreintes attendus')
    check(not any(k in os.environ for k in ('GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','GIT_OBJECT_DIRECTORY')),
          'Contexte Git externe')
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    print('C08 et C21 • Vérification des lecteurs. Garde Visionary et Ryujinx fermés.',flush=True)
    s=reader()
    x=s.reader()
    v=x.reader()
    z=v.reader()
    t=z.reader()
    e=t.module(t.EXPORTS,'scripts/bsd_exports.py',t.EXPORT_SHA)
    m=e.reader()
    b=m.reader('bsd_bilan.py')
    with TemporaryDirectory() as temp:
        h,d=b.readers(Path(temp))
        ctx=types.SimpleNamespace(stage=STAGE,s=s,x=x,v=v,z=z,t=t,e=e,m=m,b=b,h=h,d=d,
            bilan=bilan,relecture=relecture,c01=c01,ui=queue.SimpleQueue(),answers=queue.SimpleQueue())
        d.c1.run=run
        panel(ctx)


if __name__=='__main__':
    main(*sys.argv[1:])

