"""Rejouer les cas de clôture sur une archive temporaire de la révision testée."""
import os
from pathlib import Path
import re
import subprocess
import tempfile
import zipfile

BUILD = '1e194e7c2c6fcc0f3df2feb391b34bc19e5c3d89'
TREE = '5793d3174bb6fcba6c57cf1e41b88b507a35b06f'

# Tests dans les modules existants pour garder les fonctions privées.
VERSIONS = r'''
#[test]
fn hors_jeu_g11_versions_et_second_chargement() {
    use crate::mod_project::{ModProjectFile, PROJECT_VERSION};
    assert_eq!(PROJECT_VERSION, 25);
    for v in 0..=26 {
        let input = serde_json::json!({"version":v, "name":"Temoin", "fighters":{"mario":{}}});
        let mut p: ModProjectFile = serde_json::from_value(input).unwrap();
        let original = serde_json::to_value(&p).unwrap();
        let result = p.migrate();
        if v == 0 || v == 26 {
            assert!(result.is_err());
            assert_eq!(serde_json::to_value(p).unwrap(), original);
            continue;
        }
        result.unwrap();
        assert_eq!(p.version, 25);
        assert!(p.fighters.contains_key("mario") && p.is_empty());
        assert_eq!(p.name, "Temoin");
        let saved = serde_json::to_vec(&p).unwrap();
        let mut again: ModProjectFile = serde_json::from_slice(&saved).unwrap();
        again.migrate().unwrap();
        assert_eq!(serde_json::to_value(again).unwrap(), serde_json::to_value(p).unwrap());
    }
}

#[test]
fn hors_jeu_c14_historique_avec_et_sans_proprietaire() {
    use crate::cancel_rules::{CancelRule, CancelTarget, resolved_wires};
    use crate::mod_project::ModProjectFile;
    use std::{fs, collections::HashMap};
    let root = tempfile::tempdir().unwrap();
    for v in [24, 25] {
        let file = root.path().join(format!("v{v}.json"));
        let mut project = ModProjectFile {version:v, name:"Temoin".into(), ..Default::default()};
        let inactive = CancelRule {enabled:true, targets:vec![CancelTarget::Grab], ..Default::default()};
        let active = CancelRule {binding:Some(binding()), targets:vec![CancelTarget::Jump],
            start_frame:10, end_frame:20, ..inactive.clone()};
        let rules = vec![inactive, active];
        let reference = json!(rules);
        project.fighters.entry("mario".into()).or_default().cancel_rules.insert("attack_air_n".into(), rules);
        fs::write(&file, serde_json::to_vec(&project).unwrap()).unwrap();
        for expected in [v, 25] {
            let bytes = fs::read(&file).unwrap();
            let mut p: ModProjectFile = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(p.version, expected);
            p.migrate().unwrap();
            crate::mod_export::validate_project(&p).unwrap();
            crate::mod_export::resolve_project_assets(&mut p, &file).unwrap();
            let stored = &p.fighters["mario"].cancel_rules;
            assert_eq!(json!(stored["attack_air_n"]), reference);
            let store = HashMap::from([("mario".to_owned(), stored.clone())]);
            let sent = resolved_wires(&store, |_,_| Some(binding()));
            assert_eq!(sent.len(),1);
            assert_eq!(sent[0].target, CancelTarget::Jump);
            assert_eq!(sent[0].costume_slots, Some(vec![0]));
            assert!(resolved_wires(&store, |_,_| None).is_empty());
            let mut copy = p.clone();
            assert_eq!(exclude_inactive_legacy(&mut copy).len(),1);
            let snapshot = build_snapshot(&copy, |_| true, Vec::new()).unwrap();
            assert_eq!(snapshot["cancel_rules_scoped"],json!(sent));
            assert_eq!(json!(p.fighters["mario"].cancel_rules["attack_air_n"]), reference);
            assert_eq!(fs::read(&file).unwrap(), bytes);
            crate::mod_export::write_portable_project(&p,&file,"assets").unwrap();
        }
    }
}
'''

PLANNER = r'''
#[test]
fn hors_jeu_c04_trois_contributions_exactes() {
    let a = fixture(1,21,41277334910,4,20.);
    let b = fixture(2,18,46371980006,3,30.);
    let c = fixture(3,24,41277334910,1,6.);
    let expected = [&a,&b,&c].into_iter().flat_map(|x| x["rules"][H].as_array().unwrap()).collect::<Vec<_>>();
    let (all,warnings) = permutations([a.clone(), b.clone(), c.clone()]);
    assert!(warnings.is_empty());
    assert_eq!(all[H].as_array().unwrap().len(),8);
    for row in expected {
        assert_eq!(all[H].as_array().unwrap().iter().filter(|x| *x == row).count(), 1);
    }
}

#[test]
fn hors_jeu_c22_priorite_relue_au_redemarrage() {
    let a = fixture(1,21,123,1,7.);
    let b = fixture(2,21,123,1,9.);
    let folder=tempfile::tempdir().unwrap();
    let path=folder.path().join("priorite.json");
    let boot=|| {
        let mut r=Registry::default();
        for m in [&b,&a] { r.insert(m.clone(),m.to_string().len()).unwrap(); }
        r.priorities = compose::priorities::read(&path).unwrap();
        r.plan_report().unwrap()
    };
    let (initial,_,choices)=boot();
    assert_eq!(choices.len(),1);
    assert!(choices[0].applied.is_none());
    let mut keys=compose::priorities::Priorities::new();
    let winner=a["id"].as_str().unwrap();
    keys.insert(choices[0].key.clone(),winner.into());
    let bytes=serde_json::to_vec(&keys).unwrap();
    std::fs::write(&path,&bytes).unwrap();
    let mut first=None;
    for _ in 0..2 {
        let (snapshot,_,picked)=boot();
        assert_eq!(picked.len(),1);
        assert_eq!(picked[0].applied.as_deref(),Some(winner));
        assert_eq!(snapshot[H][0]["overrides"]["damage"],7.0);
        assert_eq!(snapshot[H].as_array().unwrap().len(),1);
        if let Some(old)=first {assert_eq!(snapshot,old);}
        first=Some(snapshot);
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
    std::fs::remove_file(&path).unwrap();
    let (after,_,choices)=boot();
    assert_eq!(after,initial);
    assert!(choices[0].applied.is_none());
}

#[test]
fn hors_jeu_g11_contrats_des_paquets() {
    for abi in [0,1,2] {
        for format in [0,1,2] {
            for game in ["13.0.4","13.0.5","13.0.6"] {
                for traits in [false,true] {
                    for requires in [json!(["runtime-v1"]),json!(["runtime-v1","traits-v1"]),json!(["inconnu"])] {
                        let mut p=fixture(1,21,123,1,7.);
                        p["abi"]=json!(abi);
                        p["rules"]["format_version"]=json!(format);
                        p["rules"]["game_version"]=json!(game);
                        if traits {p["rules"]["trait_rules"]=json!([]);}
                        p["requires"]=requires.clone();
                        let expected = abi==1 && format==1 && game=="13.0.5" &&
                            requires == if traits {json!(["runtime-v1","traits-v1"])} else {json!(["runtime-v1"])};
                        let mut registry=Registry::default();
                        assert_eq!(registry.insert(p.clone(),p.to_string().len()).is_ok(),expected,"{p}");
                    }
                }
            }
        }
    }
}
'''

RECEIPTS = r'''
#[test]
fn hors_jeu_g10_refus_sans_perdre_la_generation() {
    fn check(hooks: bool) -> Result<(), String> {
        struct Input { hitbox_rules_scoped: bool }
        mod hitbox_viewer {
            pub fn verified_runtime_hooks(available: &bool) -> bool { *available }
        }
        let checked = Input { hitbox_rules_scoped: hooks };
        // REFUS_DU_LIVE
        Ok(())
    }
    let mut q = Delivery::default();
    q.connect(1);
    q.submit(1,check(true).and_then(|_|next(1)));
    assert_eq!(q.publish(|_|Ok(())),Some((1,None)));
    q.submit(2,check(false).and_then(|_|next(2)));
    assert!(q.publish(|_|panic!()).is_none());
    let (state,detail)=q.receipt();
    assert_eq!(state.active,1);
    assert_eq!(state.requested,2);
    assert_eq!(state.rejection.as_deref(),Some("unavailable Live ATTACK hooks"));
    assert_eq!(detail.overrides,["edit 1"]);
    q.submit(3,check(true).and_then(|_|next(3)));
    assert_eq!(q.publish(|_|Ok(())),Some((3,None)));
}

#[test]
fn hors_jeu_g07_silence_et_reprise() {
    let expired=|delay:u64, len:usize| {
        let last_input=10_u64;
        let tick_now=|| delay+last_input;
        let elapsed_ms=|x:u64|x as f64;
        struct Buffer(usize);
        impl Buffer{fn len(&self)->usize{self.0}}
        let buf=Buffer(len);
        /* DELAI_DU_SERVEUR */
    };
    assert!(!expired(20_000,0));
    assert!(expired(20_001,0));
    assert!(!expired(1,64*1024*1024));
    assert!(expired(1,64*1024*1024+1));
    let mut q=Delivery::default();
    q.connect(1);
    q.submit(1,next(1));
    assert_eq!(q.publish(|_|Ok(())),Some((1,None)));
    q.submit(2,next(2));
    q.connect(if expired(20_001,0) {0} else {1});
    assert!(q.restoring() && q.pending().is_none());
    q.connect(2);
    q.submit(1,next(3));
    assert!(q.publish(|_|panic!()).is_none());
    q.restored();
    assert_eq!(q.publish(|value|{assert_eq!(value,3);Ok(())}),Some((1,None)));
}
'''

FILES = r'''
#[test]
fn hors_jeu_g08_identite_et_ecriture_interrompue() {
    use crate::mod_project::ModProjectFile;
    let folder=tempfile::tempdir().unwrap();
    let source=folder.path().join("base.json");
    let dest=folder.path().join("interruption.json");
    let p=ModProjectFile{name:"Source".into(),..Default::default()};
    save_copy(&p,None,&source,"assets",false).unwrap();
    let id=identity(&source).unwrap();
    let before=std::fs::read(&source).unwrap();
    let error=save_copy(&p,Some(&source),&dest,"assets",false).unwrap_err();
    assert!(format!("{error:#}").contains("PANNE_SIMULEE"));
    assert_eq!(std::fs::read(&source).unwrap(),before);
    assert_eq!(read_mod_id(&source).unwrap().as_ref(),Some(&id));
    // Une destination partielle ne doit pas devenir un nouveau mod à l’export.
    if dest.exists() {
        let loaded:ModProjectFile=serde_json::from_slice(&std::fs::read(&dest).unwrap()).unwrap();
        assert_eq!(loaded.name,p.name);
        assert_eq!(read_mod_id(&dest).unwrap().as_ref(),Some(&id),"G08_PROJET_SANS_IDENTITE");
    }
}
'''


def source(root, name):
    return (root/name).read_text(encoding="utf-8")


def change(root, name, old, new):
    text = source(root, name)
    if text.count(old) != 1:
        raise ValueError(f'Point de test absent ou ambigu dans {name}')
    (root/name).write_text(text.replace(old, new), encoding='utf-8')


def add(root, name, text):
    with (root/name).open('a', encoding='utf-8') as file:
        file.write('\n'+text+'\n')


def prepare(root):
    runtime = 'src/app/standalone_runtime.rs'
    anchor = '    #[test]\n    fn inactive_history_is_excluded_only_from_the_export_copy()'
    change(root, runtime, anchor, VERSIONS+'\n'+anchor)
    shared = 'src/app/standalone_runtime/shared_export.rs'
    entry = 'fn write_id(project: &Path, id: &str) -> Result<()> {'
    change(root, shared, entry, entry+'''
    #[cfg(test)]
    if project.file_name() == Some(std::ffi::OsStr::new("interruption.json")) {
        anyhow::bail!("PANNE_SIMULEE");
    }''')
    add(root, shared, '#[cfg(test)]\n'+FILES)
    add(root, 'tests/shared_runtime.rs', PLANNER)
    # Ne pas réécrire en Python les conditions de refus et d'expiration.
    base = 'plugins/slight_replica/src/'
    live = source(root, base+'standalone_probe/live.rs')
    tcp = source(root, base+'rust_extender/net/simple_server.rs')
    hook, = re.findall(r'if !hitbox_viewer::verified_runtime_hooks\(&checked.hitbox_rules_scoped\) \{[^}]+\}', live)
    deadline, = re.findall(r'if (elapsed_ms\(tick_now\(\)\.saturating_sub\(last_input\)\).*) \{', tcp)
    add(root, 'tests/nro3/session.rs', RECEIPTS.replace('// REFUS_DU_LIVE',hook)
        .replace('/* DELAI_DU_SERVEUR */',deadline))


def run():
    def git(*args):
        return subprocess.check_output(['git', *args],text=True).strip()
    if git('rev-parse',BUILD+'^{tree}') != TREE:
        raise ValueError('Arbre de la PR différent')
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        archive = folder/'src.zip'
        subprocess.run(['git','archive','--format=zip','-o',str(archive),BUILD],check=True)
        root = folder/'source'
        with zipfile.ZipFile(archive) as files:
            files.extractall(root)
        prepare(root)
        print('Tests sur copie temporaire',BUILD,TREE,flush=True)
        env = dict(os.environ,CARGO_TARGET_DIR=str(Path.cwd()/'target'),CARGO_INCREMENTAL='0')
        expected = set(re.findall(r'^fn (hors_jeu_\w+)\(', '\n'.join([VERSIONS,PLANNER,RECEIPTS,FILES]),re.M))
        test = subprocess.run(['cargo','+stable','test','--locked','--no-fail-fast','--color','never',
                               'hors_jeu_', '--','--test-threads=1'],cwd=root,env=env,
                              stdout=subprocess.PIPE, text=True,encoding='utf-8',errors='replace')
        print(test.stdout,flush=True)
        found = re.findall(r'^test [\w:]*(hors_jeu_\w+) \.\.\. ok$',test.stdout,re.M)
        if test.returncode or set(found)!=expected or len(found)!=len(expected):
            raise SystemExit('À examiner : '+str(sorted(expected-set(found))))
        print(len(expected),'contrôles hors jeu conformes')


if __name__ == '__main__':
    run()
