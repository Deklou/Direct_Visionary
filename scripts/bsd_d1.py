"""D1 hors jeu. Exercer le diagnostic de l'éditeur avec des dossiers temporaires."""
from datetime import datetime
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile
import zipfile


def launcher():
    src=Path(__file__).with_name('bsd.py')
    if src.is_symlink() or hashlib.sha256(src.read_bytes()).hexdigest()!='e214439c6018086ccb133eb96f45b55ea03ead17b84f74966c726950dd7aebe5':
        raise ValueError('Lecteur BSD différent')
    spec=importlib.util.spec_from_file_location('bsd',src)
    mod=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    mod.REV=mod.CANDIDATE
    return mod


a=launcher()
check=a.check
NAME='Visionary75D'
ARTICLES={'mario':('fireball','fire_ball'),'link':('swordbeam',)}


# Le test est ajouté à installation.rs dans une archive temporaire du candidat.
RUST=r'''
#[cfg(test)]
mod validation_d75 {
    use super::{check, packages, PLUGINS};
    use super::super::{build_snapshot, hybrid_acmd_source, nro3::compose, shared_export};
    use crate::articles::WeaponParams;
    use crate::mod_project::{AcmdEdits, ModProjectFile, MoveSourceSnapshot, ScopedAcmdEdits};
    use anyhow::{ensure, Context, Result};
    use prc::ParamKind as K;
    use serde_json::{json, Value};
    use std::{fs, path::{Path, PathBuf}};

    fn field<'a>(s: &'a mut prc::ParamStruct, name: &str) -> Option<&'a mut K> {
        let hash=hash40::hash40(name).0;
        let mut items=s.0.iter_mut().filter(|(h,_)| h.0==hash);
        let (_,v)=items.next()?;
        if items.next().is_some() { return None; }
        Some(v)
    }

    fn duration<'a>(root: &'a mut prc::ParamStruct, weapon: &str) -> Option<&'a mut K> {
        let entry=match field(root,&format!("param_{weapon}"))? {
            K::Struct(s)=>s,
            K::List(v)=>match v.0.first_mut()? { K::Struct(s)=>s, _=>return None },
            _=>return None,
        };
        field(entry,"life")
    }

    fn resource(work: &Path) -> Result<Value> {
        // La durée doit être relue avec le lecteur d'articles du candidat.
        for (fighter,weapon) in [("mario","fireball"),("mario","fire_ball"),("link","swordbeam")] {
            let path=format!("fighter/{fighter}/param/vl.prc");
            let input=work.join("reference").join(&path);
            let Some(native)=WeaponParams::read(&input,weapon) else { continue };
            println!("D75_PARAM {fighter} {weapon} {native:?}");
            let Some(life)=native.life else { continue };
            if !(20..=300).contains(&life) { continue; }
            let mut tree=prc::open(&input).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let Some(v)=duration(&mut tree,weapon) else { continue };
            let old=v.clone();
            *v=match old.clone() {
                K::I32(x) if x==life as i32=>K::I32(4),
                K::U32(x) if x==life=>K::U32(4),
                K::I16(x) if i32::from(x)==life as i32=>K::I16(4),
                K::U16(x) if u32::from(x)==life=>K::U16(4),
                K::I8(x) if i32::from(x)==life as i32=>K::I8(4),
                K::U8(x) if u32::from(x)==life=>K::U8(4),
                K::Float(x) if x==life as f32=>K::Float(4.0),
                _=>continue,
            };
            let overlay=crate::project_hub::workspace_romfs(&work.join("project"));
            let out=overlay.join(&path);
            fs::create_dir_all(out.parent().unwrap())?;
            prc::save(&out,&tree).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let after=WeaponParams::read(&out,weapon).context("lecture du projectile modifié")?;
            let expected=WeaponParams{life:Some(4),..native};
            ensure!(after==expected,"autre changement du projectile");
            let mut reread=prc::open(&out).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            *duration(&mut reread,weapon).context("durée absente après écriture")?=old;
            let original=prc::open(&input).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            ensure!(format!("{reread:?}")==format!("{original:?}"),"autre champ PRC modifié");
            let package=work.join("package");
            let (n,skipped)=crate::project_hub::merge_romfs_overlay(&overlay,&package)?;
            ensure!(n==1 && skipped.is_empty() && fs::read(&out)?==fs::read(package.join(&path))?);
            return Ok(json!({"fighter":fighter,"weapon":weapon,"path":path,"before":life,"after":4,
                "speed":native.speed,"original":shared_export::file_digest(&input)?,
                "changed":shared_export::file_digest(&out)?}));
        }
        anyhow::bail!("aucune durée de projectile compatible")
    }

    fn project(work: &Path) -> Result<Value> {
        let mut model:ModProjectFile=serde_json::from_slice(&fs::read(work.join("base.json"))?)?;
        model.migrate()?;
        model.name="Visionary75D".into();
        let fighter=model.fighters.get_mut("mario").context("Mario absent")?;
        ensure!(fighter.recovery_rules.len()==8 && fighter.scoped_acmd.is_empty());
        let binding=fighter.recovery_rules[0].binding.clone();
        ensure!(binding.scope.slots==vec![1u8] && binding.scope.fighter=="mario"
                && binding.authored_name_id.is_none());
        // Un repère visuel de test indépendant du projectile et de ses dégâts.
        let source=r#"unsafe extern "C" fn effect_specialn(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 3.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sys_smash_flash"), Hash40::new("top"), 0, 27, 0, 0, 0, 0, 1.8, true);
    }
}"#;
        let mut edits=AcmdEdits::default();
        edits.move_sources.insert("special_n".into(),MoveSourceSnapshot{body:source.into(),captures:Vec::new()});
        let mut calls=crate::acmd::parse_effect_script(source).to_effect_calls();
        ensure!(calls.len()==1);
        calls[0].active_start=8;
        calls[0].active_end=8;
        edits.effect_calls_full.insert("special_n".into(),calls);
        fighter.scoped_acmd.push(ScopedAcmdEdits{binding:binding.clone(),edits});
        let path=work.join("project/modproject.json");
        fs::write(&path,serde_json::to_vec_pretty(&model)?)?;
        let saved:ModProjectFile=serde_json::from_slice(&fs::read(&path)?)?;
        let mut runtime=saved.clone();
        let source=hybrid_acmd_source(&mut runtime,&saved.roster,&|owner| owner==&binding)?
            .context("script structurel non généré")?;
        let rules=build_snapshot(&runtime,|owner| owner==&binding,Vec::new())?;
        let (package,source)=shared_export::package(&path,&work.join("package"),rules,Some(source),&saved)?;
        let text=source.context("source absente")?;
        ensure!(text.contains("shared::enabled()") && text.contains("effect_specialn")
                && text.contains("sys_smash_flash") && text.contains("set_costume(vec![1])"));
        fs::write(work.join("effect.rs"),text)?;
        fs::write(work.join("package/runtime_rules.json"),serde_json::to_vec_pretty(&package)?)?;
        Ok(package)
    }

    fn planner(pkg:&Value, path:&str, original:&Value) -> Result<()> {
        ensure!(packages::supported(pkg));
        let id=pkg["id"].as_str().context("identité absente")?;
        let insert=|reg:&mut compose::Registry, p:&Value| -> Result<()> {
            let bytes=serde_json::to_vec(p)?.len();
            reg.insert(p.clone(),bytes).map_err(anyhow::Error::msg)?;
            Ok(())
        };
        let mut reg=compose::Registry::default();
        insert(&mut reg,pkg)?;
        let (base,notes)=reg.plan().map_err(anyhow::Error::msg)?;
        ensure!(notes.is_empty() && base==pkg["rules"] && reg.scripts_enabled(id));
        ensure!(reg.replaceable().is_empty() && reg.without(id).is_err());
        // Concurrent simulé uniquement dans le planificateur. Aucun binaire pour ce cas.
        let mut second=pkg.clone();
        let other=if id.starts_with('a') {"b".repeat(32)} else {"a".repeat(32)};
        second["id"]=json!(other);
        second["files"][path]=original.clone();
        let mut report=Vec::new();
        packages::check_scripts(&[("A".into(),pkg.clone()),("B".into(),second.clone())],&mut report);
        ensure!(report.iter().any(|s| s.contains("ACMD conflict")));
        insert(&mut reg,&second)?;
        let (filtered,notes)=reg.plan().map_err(anyhow::Error::msg)?;
        ensure!(!reg.scripts_enabled(id) && !reg.scripts_enabled(&other));
        ensure!(notes.iter().any(|s| s.contains(&format!("ARCropolis conflict {path} ")))
                && notes.iter().any(|s| s.contains("ACMD conflict"))
                && filtered["recovery_rules_scoped"]==json!([]));
        Ok(())
    }

    fn inspect(work:&Path, file:&Value, package:&Value, built:bool) -> Result<Value> {
        let path=file["path"].as_str().context("chemin PRC")?;
        let tmp=tempfile::tempdir_in(work)?;
        let root=tmp.path();
        let dirs=root.join("ultimate/mods");
        let probe=dirs.join("B").join(path);
        fs::create_dir_all(probe.parent().unwrap())?;
        let dest=dirs.join("A");
        fs::create_dir_all(dest.join(path).parent().unwrap())?;
        fs::copy(work.join("package").join(path),dest.join(path))?;
        fs::write(dest.join("README.md"),"A")?;
        fs::write(dirs.join("B/readme.md"),"B")?;
        ensure!(check(root,None)?.is_empty(),"les deux README déclenchent un conflit");
        if built {
            fs::create_dir_all(root.join(PLUGINS))?;
            fs::copy(work.join("live.nro"),root.join(PLUGINS).join("lib_effect_viewer.nro"))?;
            for name in ["runtime_rules.json","plugin.nro","info.toml"] {
                fs::copy(work.join("package").join(name),dest.join(name))?;
            }
            let warnings=check(root,None)?;
            ensure!(warnings.is_empty(),"diagnostic du paquet complet : {warnings:?}");
            let manifest=fs::read(dest.join("runtime_rules.json"))?;
            let image=fs::read(dest.join("plugin.nro"))?;
            ensure!(super::matches_plugin(&image,&manifest) && serde_json::from_slice::<Value>(&manifest)?==*package);
        }
        fs::copy(dest.join(path),&probe)?;
        ensure!(check(root,None)?.is_empty(),"faux conflit sur deux PRC identiques");
        fs::copy(work.join("reference").join(path),&probe)?;
        let notes=check(root,None)?;
        ensure!(notes.len()==1 && notes[0].contains(&format!("A / B: different copies of {path}.")),
                "conflit de fichiers non isolé : {notes:?}");
        ensure!(shared_export::file_digest(&probe)?==file["original"].as_str().unwrap()
                && shared_export::file_digest(&dest.join(path))?==file["changed"].as_str().unwrap());
        // Seuls les fichiers du répertoire d'essai créé ici sont déplacés.
        fs::rename(&dest,root.join("retired"))?;
        let candidate=check(root,Some(package))?;
        ensure!(candidate.len()==1 && candidate[0].contains(&format!("New export / B: different copies of {path}.")),
                "contrôle avant export : {candidate:?}");
        if built {
            fs::rename(dirs.join("B"),root.join("other"))?;
            fs::rename(root.join("retired"),&dest)?;
            fs::rename(dest.join(path),root.join("saved.prc"))?;
            let missing=check(root,None)?;
            ensure!(missing.len()==1 && missing[0].contains(&format!("missing resource {path}.")));
            fs::copy(root.join("other").join(path),dest.join(path))?;
            let changed=check(root,None)?;
            ensure!(changed.len()==1 && changed[0].contains(&format!("{path} has changed since export.")));
            fs::copy(root.join("saved.prc"),dest.join(path))?;
            ensure!(check(root,None)?.is_empty());
        }
        Ok(json!({"conflict":notes,"candidate":candidate,"compiled":built}))
    }

    #[test]
    fn d75_offline_resource() -> Result<()> {
        let work=PathBuf::from(std::env::var_os("VISIONARY_D75_OUT").context("dossier absent")?);
        let phase=std::env::var("VISIONARY_D75_PHASE")?;
        let built=phase=="compiled";
        let (file,package)=if built {
            (serde_json::from_slice::<Value>(&fs::read(work.join("resource.json"))?)?,
             serde_json::from_slice::<Value>(&fs::read(work.join("package/runtime_rules.json"))?)?)
        } else {
            ensure!(phase=="prepare");
            let file=resource(&work)?;
            fs::write(work.join("resource.json"),serde_json::to_vec_pretty(&file)?)?;
            (file,project(&work)?)
        };
        let path=file["path"].as_str().unwrap();
        ensure!(package["files"][path]==file["changed"] && file["changed"]!=file["original"]);
        planner(&package,path,&file["original"])?;
        let report=inspect(&work,&file,&package,built)?;
        fs::write(work.join(format!("{phase}.json")),serde_json::to_vec_pretty(&report)?)?;
        println!("D75_READY {phase}");
        Ok(())
    }
}
'''


def hash40(key):
    import zlib
    raw=key.encode('ascii')
    return (len(raw)<<32)|zlib.crc32(raw)


def inputs(c,finish):
    check(re.fullmatch('[a-f0-9]{64}',finish),'Empreinte de C8 invalide')
    matches=[p.parent for p in a.STORE.glob('A75_C8_*/C8/pilot/finish.json') if c.digest(c.plain(p))==finish]
    check(len(matches)==1,'Archive C8 absente ou ambiguë')
    out=matches[0]
    plan,rows=c.verify(out,a.REV)
    stamp=c.read(c.plain(out.parent/'conforme.json'))
    check(stamp['finish']==finish and stamp['run']==plan['config']['run'] and stamp['exit_code']==0
          and plan['mode']=='live' and plan['registered']==[] and rows[-1]['data']['lost']==0,
          'Séance C8 ou fin de capture différente')
    installed=c.read(c.plain(a.STORE/'A75_Premier/backup.json'))
    sd=c.plain(Path(installed['sd']))
    before=installed['before']
    source,base,copy=a.isolated(c,sd)
    check(installed['build']==a.PREVIOUS and before==stamp['info']['before']
          and str(sd)==plan['sd']==stamp['info']['sd'] and c.PRIORITIES.as_posix() not in before,
          'Autre installation ou priorités inattendues')
    a.check_pair(c,a.STORE/'A75_Premier',source,base,copy,sd,before)
    live=c.plain(out.parent/'live.nro')
    check(c.digest(live)==stamp['info']['candidate']==plan['before'][c.LIVE.as_posix()]
          and ('nro3-'+a.REV).encode() in live.read_bytes(),'Live du candidat différent')
    project=c.plain(out/'modproject.json')
    model=c.read(project)
    check(model['name']=='Visionary75_C8' and model['version']==25 and set(model['fighters'])=={'mario'}
          and set(model['fighters']['mario'])=={'recovery_rules'},'Projet de référence différent')
    step,=plan['script']['sessions'][0]
    rules=step['message']['rules']['recovery_rules_scoped']
    jumps={hash40(n) for n in ('jump_f','jump_b','jump_f_mini','jump_b_mini')}
    check(len(rules)==8 and all(r['fighter_kind']==0 and r['costume_slots']==[1] for r in rules)
          and {(tuple(r['motions']),r['status']) for r in rules}=={((j,),n) for j in jumps for n in (-2,-1)},
          'Règles C8 inattendues')
    folders=a.targets(c)[1:]
    def markdown(folder):
        return {Path(k).relative_to(folder).as_posix().casefold() for k in before if
                Path(k).is_relative_to(folder) and Path(k).suffix.casefold()=='.md'}
    common=markdown(folders[0]) & markdown(folders[1])
    print('Chemin Markdown commun • '+('README.md à la racine, ignoré par le diagnostic.'
          if common=={'readme.md'} else 'autre cas à vérifier.'),flush=True)
    return dict(sd=sd,source=source,copy=copy,base=base,before=before,project=project,live=live,
                rules=rules,run=stamp['run'],finish=finish,readme=common=={'readme.md'})


def staged(c,work,info,built):
    data=c.read(c.plain(work/'resource.json'))
    who=data['fighter']
    check(who in ARTICLES and data['weapon'] in ARTICLES[who] and data['path']==f'fighter/{who}/param/vl.prc'
          and type(data['before']) is int and 20<=data['before']<=300 and data['after']==4,'Durée non vérifiée')
    path=data['path']
    package=work/'package'
    src=c.plain(work/'effect.rs')
    raw=c.plain(package/'runtime_rules.json')
    doc=c.read(raw)
    check(c.digest(c.plain(work/'reference'/path))==data['original']==c.digest(c.plain(a.REPO.parent/path))
          and c.digest(c.plain(work/'project/romfs'/path))==data['changed']==c.digest(c.plain(package/path))
          and data['original']!=data['changed'] and doc['files']=={path:data['changed']},'Empreintes PRC différentes')
    rules=dict(game_version='13.0.5',format_version=1,hitbox_rules_scoped=[],cancel_rules_scoped=[],
               recovery_rules_scoped=info['rules'],spawn_rules_scoped=[])
    agent=hash40('mario')
    check(doc['name']==NAME and doc['abi']==1 and doc['requires']==['runtime-v1'] and doc['rules']==rules
          and re.fullmatch('[0-9a-f]{32}',doc['id'])
          and doc['id']==c.plain(work/'project/modproject.visionary-id').read_text('utf-8').strip()
          and doc['scripts']==c.digest(src)
          and doc['script_groups']==[dict(agent=agent,slots=[1],scripts=[hash40('effect_specialn')])]
          and doc['script_fighters']=={str(agent):[0,'mario']},'Portée, identité ou règles du paquet différentes')
    revision=json.dumps([rules,doc['scripts'],doc['files']],sort_keys=True,separators=(',',':')).encode()
    check(doc['revision']==hashlib.sha256(revision).hexdigest(),'Révision du paquet différente')
    base=c.read(work/'base.json')
    saved=c.read(c.plain(work/'project/modproject.json'))
    check(c.digest(work/'base.json')==c.digest(info['project']) and saved['name']==NAME
          and saved['fighters']['mario']['recovery_rules']==base['fighters']['mario']['recovery_rules']
          and c.digest(work/'live.nro')==c.digest(info['live']),'Base ou référence modifiées')
    for phase in (['prepare','compiled'] if built else ['prepare']):
        report=c.read(c.plain(work/(phase+'.json')))
        msg=f'different copies of {path}. Only one file can be loaded. Resolve this before installing.'
        check(report==dict(compiled=phase=='compiled',conflict=['A / B: '+msg],candidate=['New export / B: '+msg]),
              'Rapport de conflit différent')
    if built:
        image=c.plain(package/'plugin.nro').read_bytes()
        a.verify_package(image,raw.read_bytes())
        check(('nro3-'+a.REV).encode() in image,'Révision du moteur autonome différente')
    return data


def execute(args,cwd,log,env=None):
    with log.open('xb') as stream:
        r=subprocess.run(args,cwd=cwd,env=env,stdout=stream,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL)
    if r.returncode:
        lines=log.read_text('utf-8',errors='replace').splitlines()
        selected=[i for i,l in enumerate(lines) if re.search(r'^(error|Error:|thread .*panicked|D75_PARAM)',l)]
        detail=sorted({n for i in selected[:4] for n in range(i,min(i+5,len(lines)))})
        raise ValueError(f'{log.name} • '+ '\n'.join(lines[i][:250] for i in (detail or list(range(len(lines))[-9:]))))


def editor(c,src,work,phase):
    env=dict(os.environ,VISIONARY_D75_OUT=str(work),VISIONARY_D75_PHASE=phase,CARGO_TERM_COLOR='never')
    log=work/(phase+'.log')
    execute(['cargo','+stable','test','--locked','--release','--bin','visionary','--target-dir',
             str(c.plain(a.REPO/'target')),'d75_offline_resource','--','--nocapture'],src,log,env)
    check(log.read_text('utf-8',errors='replace').count('D75_READY '+phase)==1,'Test éditeur absent ou répété')


def compile_hybrid(c,work):
    def wsl(path):
        path=c.plain(path)
        check(re.fullmatch(r'[A-Za-z]:[\\/][^\r\n]+',str(path)),'Chemin WSL incompatible')
        return shlex.quote('/mnt/'+path.drive[0].lower()+path.as_posix()[2:])
    root=c.plain(a.REPO/'plugins/slight_replica')
    package=work/'package'
    out=c.plain(root/'target-runtime-sound/aarch64-skyline-switch/release'/c.LIVE.name)
    if out.exists():
        shutil.copyfile(out,work/'compilation-precedente.nro')
    args=(f'cd {wsl(root)} && CARGO_TERM_COLOR=never VISIONARY_RUNTIME_RULES={wsl(package/"runtime_rules.json")} '
          f'VISIONARY_STANDALONE_SOURCE={wsl(work/"effect.rs")} CARGO_TARGET_DIR=target-runtime-sound '
          "RUSTFLAGS='-C link-arg=-Wl,--gc-sections' cargo skyline build --release "
          '--features shared-runtime,effect-transform-test,standalone-source-effects')
    execute(['wsl.exe','--','bash','-lc',args],root,work/'skyline.log')
    image=c.plain(out).read_bytes()
    a.verify_package(image,(package/'runtime_rules.json').read_bytes())
    with (package/'plugin.nro').open('xb') as dest:
        dest.write(image)


def run(c,info):
    store=c.plain(a.STORE)
    check(store.is_dir() and not {info['copy'],info['base'],a.REPO}.intersection([store,*store.parents]),
          'Dossier de validation hors périmètre')
    check(shutil.disk_usage(store).free>=4*2**30,'Moins de 4 Gio disponibles pour la compilation')
    work=store/('A75_D1_'+datetime.now().strftime('%Y%m%d_%H%M%S_%f'))
    work.mkdir()
    print('Résultats locaux •',work,flush=True)
    (work/'package').mkdir()
    (work/'project').mkdir()
    shutil.copyfile(info['project'],work/'base.json')
    shutil.copyfile(info['live'],work/'live.nro')
    for who in ARTICLES:
        rel=Path('fighter')/who/'param/vl.prc'
        stock=c.plain(a.REPO.parent/rel)
        check(stock.is_file() and 0<stock.stat().st_size<=2**20,'Fichier PRC absent ou taille inattendue')
        saved=work/'reference'/rel
        saved.parent.mkdir(parents=True)
        shutil.copyfile(stock,saved)
        check(c.digest(saved)==c.digest(stock),'Copie PRC différente')
    (work/'package/info.toml').write_text('display_name = "Visionary75D"\nauthors = "Visionary"\n'
            'version = "1.0.0"\ndescription = "Validation D"\ncategory = "Misc"\n',encoding='utf-8')
    temp=c.plain(Path(tempfile.gettempdir()))
    check(not {info['copy'],info['base'],a.REPO}.intersection([temp,*temp.parents]),
          'Dossier temporaire dans une installation')
    with tempfile.TemporaryDirectory(prefix='v75d_',dir=temp) as folder:
        tmp=c.plain(Path(folder))
        src=tmp/'src'
        print('D1 • Compilation du contrôle éditeur et vérification des conflits hors jeu.',flush=True)
        execute(['git','archive','--format=zip','-o',str(tmp/'src.zip'),a.REV],a.REPO,work/'archive.log')
        with zipfile.ZipFile(tmp/'src.zip') as archive:
            archive.extractall(src)
        with (src/'src/app/standalone_runtime/installation.rs').open('a',encoding='utf-8',newline='\n') as f:
            f.write(RUST)
        editor(c,src,work,'prepare')
        data=staged(c,work,info,False)
        print(f"D1 • {data['path']} • {data['weapon']} • durée {data['before']} → {data['after']} • vitesse lue {data['speed']}.",flush=True)
        print('D1 • Compilation du paquet hybride. Aucun déploiement.',flush=True)
        compile_hybrid(c,work)
        editor(c,src,work,'compiled')
        staged(c,work,info,True)
    check(all(c.digest(work/'reference'/f'fighter/{who}/param/vl.prc')==
              c.digest(a.REPO.parent/f'fighter/{who}/param/vl.prc') for who in ARTICLES),
          'Une référence de jeu a changé')
    return work


def seal(c,work,info):
    return dict(build=a.REV,reader=c.digest(Path(__file__)),launcher=c.digest(Path(a.__file__)),
                c8=info['finish'],run=info['run'],live=c.digest(info['live']),readme=info['readme'],
                files={name:a.contents(c,c.plain(work/name)) for name in
                       ('project','package','reference','base.json','live.nro','resource.json',
                        'effect.rs','prepare.json','compiled.json','prepare.log','compiled.log','skyline.log')})


def main(finish):
    os.environ['GIT_OPTIONAL_LOCKS']='0'
    print('D1 • Hors jeu. Garde Ryujinx et Visionary fermés.',flush=True)
    try:
        c,_,_=a.load_code()
        c.closed()
        info=inputs(c,finish)
        try:
            work=run(c,info)
        finally:
            check(c.inventory(info['sd'])==c.inventory(info['source'])==info['before'],
                  'Inventaire différent après contrôle. Ne lance pas le jeu.')
            print('Inventaires de la copie et de la source inchangés.',flush=True)
        a.load_code()
        c.write_new(work/'dossier.json',seal(c,work,info))
        print('D1 • Deux PRC identiques acceptés. Versions différentes, fichier manquant et fichier modifié détectés.')
        print('D1 • Hybride seul accepté, remplacement à chaud refusé. Conflit de scripts simulé et isolé.')
        print('Paquet •',c.digest(work/'package/plugin.nro'))
        print('Dossier •',c.digest(work/'dossier.json'))
        print('D1 • Contrôles hors jeu terminés. Envoie ce bilan. Aucun chargement en jeu testé.')
    except Exception as exc:
        print('D1 • Contrôle interrompu •',exc,'\nEnvoie ce bilan sans relancer.')
        raise SystemExit(1)
