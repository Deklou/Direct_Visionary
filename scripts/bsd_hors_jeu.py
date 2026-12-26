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
    let child=std::env::var_os("V75_PRIORITY_PROBE");
    let path=child.clone().map(std::path::PathBuf::from).unwrap_or_else(||folder.path().join("priorite.json"));
    let boot=|| {
        let mut r=Registry::default();
        for m in [&b,&a] { r.insert(m.clone(),m.to_string().len()).unwrap(); }
        r.priorities = compose::priorities::read(&path).unwrap();
        r.plan_report().unwrap()
    };
    let winner=a["id"].as_str().unwrap();
    if child.is_some() {
        let (snapshot,_,picked)=boot();
        assert_eq!(picked.len(),8);
        assert!(picked.iter().all(|c|c.applied.as_deref()==Some(winner)));
        let mut slots=Vec::new();
        for row in snapshot[H].as_array().unwrap() {
            assert_eq!(row["overrides"]["damage"],7.0);
            for slot in row["costume_slots"].as_array().unwrap(){slots.push(slot.as_u64().unwrap());}
        }
        slots.sort_unstable();
        assert_eq!(slots,(0..8).collect::<Vec<u64>>());
        println!("SNAPSHOT={snapshot}");
        return;
    }
    let (initial,_,choices)=boot();
    assert_eq!(choices.len(),8);
    assert!(choices.iter().all(|c|c.applied.is_none()));
    let mut keys=compose::priorities::Priorities::new();
    for choice in choices {keys.insert(choice.key,winner.into());}
    assert_eq!(keys.len(),8);
    let bytes=serde_json::to_vec(&keys).unwrap();
    std::fs::write(&path,&bytes).unwrap();
    let mut first=None;
    for _ in 0..2 {
        let reply=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["hors_jeu_c22_priorite_relue_au_redemarrage","--nocapture"])
            .env("V75_PRIORITY_PROBE",&path).output().unwrap();
        assert!(reply.status.success(),"{}",String::from_utf8_lossy(&reply.stderr));
        let out=String::from_utf8(reply.stdout).unwrap();
        let data=out.split_once("SNAPSHOT=").unwrap().1.lines().next().unwrap();
        let snapshot:Value=serde_json::from_str(data).unwrap();
        if let Some(old)=first {assert_eq!(snapshot,old);}
        first=Some(snapshot);
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
    std::fs::remove_file(&path).unwrap();
    let (after,_,choices)=boot();
    assert_eq!(after,initial);
    assert_eq!(choices.len(),8);
    assert!(choices.iter().all(|c|c.applied.is_none()));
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


MIXED = r'''
#[test]
fn hors_jeu_c07_cape_en_conflit_temoin_avec_trait_et_annulation() {
    let mut doctor = fixture(1,18,56559821323,1,8.);
    doctor["rules"][H][0]["costume_slots"]=json!([1,3,7]);
    let cancel=json!({"fighter":"mariod","motion":56559821323_u64,
        "costume_slots":[0,1],"enabled":true,"condition":"anytime","target":"grab",
        "start_frame":4,"end_frame":10,"sync_combo":false});
    doctor["rules"][C]=json!([cancel]);
    let mut marth=fixture(2,21,41277334910,1,6.);
    marth["requires"]=json!(["runtime-v1","traits-v1"]);
    let weight=json!({"fighter":"marth","fields":{"weight":{"Float":100.0}}});
    marth["rules"]["trait_rules"]=json!([weight]);
    let mut edit = fixture(3,18,56559821323,1,10.)["rules"][H][0].clone();
    edit["frame_start"]=json!(10.5);
    edit["frame_end"]=json!(11.499999);
    let plant=fixture(4,81,59565922613,1,9.)["rules"][H][0].clone();
    let mut rows = doctor_side_b()["rules"][H].as_array().unwrap()[2..].to_vec();
    for row in &mut rows {
        row["costume_slots"]=edit["costume_slots"].clone();
        if row["hitbox_id"].is_u64() {row["hitbox_id"]=json!(0);}
        if row["inject"]["command"]=="ATTACK" {row["inject"]["args"][0]["v"]=json!(0);}
    }
    rows.push(edit);
    rows.push(plant.clone());
    let mut witness = live_rules();
    witness[H]=json!([plant]);
    for mods in [[doctor.clone(),marth.clone()],[marth.clone(),doctor.clone()]] {
        let (base,notes)=plan(&mods).unwrap();
        assert!(notes.is_empty());
        assert_eq!(base[C],json!([cancel]));
        assert_eq!(base["trait_rules"],json!([weight]));
        let clean=partial(&base,&witness).unwrap();
        assert!(clean.2.is_empty());
        for _ in 0..2 {
            rows.reverse();
            let mut live=live_rules();
            live[H]=json!(rows);
            assert!(preview(&base,&live).unwrap_err().starts_with("ambiguous Live ATTACK "));
            let (out,masks,conflicts)=partial(&base,&live).unwrap();
            assert!(masks.is_empty());
            assert_eq!(conflicts,vec![json!({"fighter_kind":18,"motion":56559821323_u64,
                "slots":[1,3,7],"ids":[0],"reason":"ambiguous"})]);
            assert_eq!(out[C],json!([cancel]));
            assert_eq!(out["trait_rules"],json!([weight]));
            let kept=out[H].as_array().unwrap();
            assert_eq!(kept.len(),rows.len()+2);
            for row in clean.0[H].as_array().unwrap() {
                assert_eq!(kept.iter().filter(|x|*x==row).count(),1,"{row}");
            }
            assert_eq!(preview(&base,&live_rules()).unwrap()[H],base[H]);
        }
    }
}

#[test]
fn hors_jeu_c08_remplacement_et_superposition_sans_doublon() {
    let package=doctor_side_b();
    let ref_id=package["id"].as_str().unwrap();
    let neighbor=fixture(2,21,41277334910,1,6.);
    let mut registry=Registry::default();
    for p in [&package,&neighbor] {registry.insert(p.clone(),p.to_string().len()).unwrap();}
    let base=registry.plan().unwrap().0;
    for replace in [false,true] {
        let mut live=live_rules();
        live[H]=package["rules"][H].clone();
        let original=if replace {registry.without(ref_id).unwrap()} else {base.clone()};
        let result=preview(&original,&live).unwrap();
        let seen=result[H].as_array().unwrap();
        assert_eq!(seen.len(),base[H].as_array().unwrap().len());
        for row in base[H].as_array().unwrap() {
            assert_eq!(seen.iter().filter(|x|*x==row).count(),1,"{row}");
        }
        assert_eq!(registry.plan().unwrap().0,base);
    }
}
'''

EDITOR = r'''
#[test]
fn hors_jeu_c08_identite_du_projet_rouvert() {
    use crate::mod_project::{ModProjectFile,read_mod_id,PROJECT_VERSION};
    let project=ModProjectFile{version:PROJECT_VERSION,name:"Temoin".into(),..Default::default()};
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("test.json");
    let id="ab".repeat(16);
    crate::mod_export::write_portable_project(&project,&path,"assets").unwrap();
    std::fs::write(path.with_extension("visionary-id"),&id).unwrap();
    for client in [1,2] {
        let mut fresh:ModProjectFile=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        fresh.migrate().unwrap();
        crate::mod_export::validate_project(&fresh).unwrap();
        assert_eq!(fresh.name,"Temoin");
        let link=GameLink::default();
        for replace in [false,true] {
            {
                let mut s=link.shared.lock().unwrap();
                s.client_id=Some(client);
                let live=&mut s.live;
                live.enabled=true;
                live.installed=vec![id.clone()];
                live.id=read_mod_id(&path).unwrap();
                assert_eq!(live.id.as_ref(),Some(&id));
                live.replace=replace;
                live.dirty=true;
                for key in KEYS {live.rules[key]=json!([]);}
            }
            link.flush_shared_live(Some(&path));
            let message=link.shared.lock().unwrap().live.pending.take().unwrap();
            let body:serde_json::Value=serde_json::from_str(message.strip_prefix("<TCP_MESSAGE>").unwrap()
                .strip_suffix("</TCP_MESSAGE>").unwrap()).unwrap();
            let msg=&body["nro2_live"];
            assert_eq!(msg["client"],client);
            assert_eq!(msg["generation"],if replace {2}else{1});
            assert_eq!(msg["replace"],if replace {json!(id)}else{serde_json::Value::Null});
            link.flush_shared_live(Some(&path));
            assert!(link.shared.lock().unwrap().live.pending.is_none());
        }
    }
}
'''

HOOKS = r'''
#[test]
fn hors_jeu_g10_refus_sans_perdre_la_generation() {
    use std::cell::Cell;
    thread_local! { static ABSENT: Cell<u8> = const { Cell::new(0) }; }
    mod sound_hooks {pub fn installed()->bool{ABSENT.with(|x|x.get()!=8)}}
    mod rate_hooks {pub fn installed()->bool{ABSENT.with(|x|x.get()!=9)}}
    mod attacker_hitlag {pub fn signatures_verified()->bool{ABSENT.with(|x|x.get()!=43)}}
    mod additional_hitstun {pub fn verified_text()->Option<()>{ABSENT.with(|x|(x.get()!=44).then_some(()))}}
    struct HitboxRule { category: u8, motion: u64 }
    // CATEGORIES_VERIFIEES
    // HOOKS_VERIFIES
    fn check(category: u8) -> Result<(), String> {
        let hits=&[HitboxRule{category:0,motion:123},HitboxRule{category,motion:123}];
        // REFUS_DU_LIVE
        Ok(())
    }
    for (c,subsystem) in [(8,8),(9,9),(29,9),(30,9),(31,9),(36,9),(43,43),(44,44)] {
        let mut q = Delivery::default();
        q.connect(1);
        ABSENT.with(|x|x.set(subsystem));
        assert!(check(0).is_ok());
        q.submit(1,check(c).and_then(|_|next(1)));
        assert!(q.publish(|_|panic!()).is_none());
        let (state,detail)=q.receipt();
        assert_eq!(state.active,0);
        assert!(detail.overrides.is_empty());
        assert_eq!(state.rejection.as_deref(),Some("invalid rules or unavailable hooks"));
        q.submit(2,check(0).and_then(|_|next(2)));
        assert_eq!(q.publish(|_|Ok(())),Some((2,None)));
        q.submit(3,check(c).and_then(|_|next(3)));
        assert!(q.publish(|_|panic!()).is_none());
        let (state,detail)=q.receipt();
        assert_eq!(state.active,2);
        assert_eq!(state.requested,3);
        assert_eq!(state.rejection.as_deref(),Some("invalid rules or unavailable hooks"));
        assert_eq!(detail.overrides,["edit 2"]);
        ABSENT.with(|x|x.set(0));
        q.submit(4,check(c).and_then(|_|next(4)));
        assert_eq!(q.publish(|_|Ok(())),Some((4,None)));
    }
}
'''

ROTATIONS = r'''
    #[test]
    fn hors_jeu_g11_migration_non_vide_et_idempotente() {
        for v in 1..=25 {
            let mut call=fixture_effect_call("sys_attack_arc");
            call.rotation=[80.0,15.0,0.0];
            let mut fighter=FighterMod::default();
            fighter.effect_calls.insert("attack_hi3".into(),vec![
                EffectCallEdit{index:0,op:EffectCallOp::Modify(call.clone()),pristine:Some(call.clone())}
            ]);
            fighter.effect_calls_full.insert("attack_hi3".into(),vec![call]);
            let p=ModProjectFile{version:v,name:"Temoin".into(),
                fighters:HashMap::from([("pit".to_string(),fighter)]),roster:Default::default()};
            let mut bytes=serde_json::to_vec(&p).unwrap();
            let expected=if v<4 {[0.0,15.0,80.0]}else{[80.0,15.0,0.0]};
            for _ in 0..2 {
                let mut loaded:ModProjectFile=serde_json::from_slice(&bytes).unwrap();
                loaded.migrate().unwrap();
                assert_eq!(loaded.version,25);
                let fighter=&loaded.fighters["pit"];
                let edit=&fighter.effect_calls["attack_hi3"][0];
                let EffectCallOp::Modify(value)=&edit.op else {panic!()};
                assert_eq!(value.rotation,expected);
                assert_eq!(edit.pristine.as_ref().unwrap().rotation,expected);
                assert_eq!(fighter.effect_calls_full["attack_hi3"][0].rotation,expected);
                bytes=serde_json::to_vec(&loaded).unwrap();
            }
        }
    }
'''

TCP = r'''
mod boucle_locale {
    use super::{Delivery,next};
    use std::{io::{Read,Write,ErrorKind},net::{TcpListener,TcpStream},
              sync::{OnceLock,atomic::{AtomicI32,AtomicU64,AtomicUsize,Ordering}},
              time::{Instant,Duration}};
    static CLIENT_FD: AtomicI32=AtomicI32::new(1);
    static CLIENT_ID: AtomicU64=AtomicU64::new(1);
    static NOTICES: AtomicUsize=AtomicUsize::new(0);
    static RECEIVED: AtomicUsize=AtomicUsize::new(0);
    static SOCKET: OnceLock<TcpStream>=OnceLock::new();
    static START: OnceLock<Instant>=OnceLock::new();
    static APPLIED: AtomicU64=AtomicU64::new(71);
    struct TxBatch;
    impl TxBatch {
        fn requeue(self){panic!()}
        fn write_step(&mut self,_:i32,_:bool,_:i32)->Result<bool,()>{panic!()}
    }
    fn take_batch()->Option<TxBatch>{None}
    fn elapsed_ms(ms:u64)->f64{ms as f64}
    fn tick_now()->u64{START.get_or_init(Instant::now).elapsed().as_millis() as u64}
    fn sleep_ms(ms:u64){
        assert!(tick_now()<30_000,"pas d'expiration");
        std::thread::sleep(Duration::from_millis(ms));
    }
    fn recv_once(_:i32,buf:&mut String,_:&mut Vec<u8>,chunk:&mut [u8],_:i32)->Result<bool,()>{
        match SOCKET.get().unwrap().read(chunk) {
            Ok(0)=>panic!("fin de connexion inattendue"),
            Ok(n)=>{buf.push_str(std::str::from_utf8(&chunk[..n]).unwrap());Ok(true)}
            Err(e) if e.kind()==ErrorKind::WouldBlock=>Ok(false),
            Err(e)=>panic!("{e}"),
        }
    }
    fn inbound_push(p:String){panic!("{p}")}
    #[derive(Default)]
    struct Receiver;
    impl Receiver {
        fn receive(&mut self,p:&str){
            assert_eq!(p,r#"{"nro2_live":{"client":1,"generation":1}}"#);
            RECEIVED.fetch_add(1,Ordering::SeqCst);
        }
        fn service(&mut self){}
    }
    fn note(text:&str){
        assert_eq!(text,"NRO2 Live timeout or oversized frame");
        NOTICES.fetch_add(1,Ordering::SeqCst);
    }
    // EXTRAIT_SERVEUR
    struct Base{snapshot:u64}
    #[derive(Default)]
    struct Extras;
    fn install(_: &Base,value:u64,_:Extras,_:Option<u8>)->Result<(),String>{
        APPLIED.store(value,Ordering::SeqCst);
        Ok(())
    }
    mod diag{pub fn note(s:impl AsRef<str>){assert_eq!(s.as_ref(),"NRO2 Live restored base")}}
    mod measure{pub fn set(c:u64,g:u64,_:Option<u8>){assert_eq!((c,g),(0,0));}}
    mod events{pub fn update(s:&str,c:u64,g:u64,b:bool){assert_eq!((s,c,g,b),("restored",0,0,false));}}
    fn restore(base:&Base,queue:&mut Delivery<u64>){
        // EXTRAIT_TICK
    }
    #[test]
    fn hors_jeu_g07_socket_ouverte_et_retour_au_prochain_tick(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server,_)=listener.accept().unwrap();
        server.set_nonblocking(true).unwrap();
        SOCKET.set(server).unwrap();
        let mut q=Delivery::default();
        q.connect(1);
        q.submit(1,next(71));
        assert_eq!(q.publish(|_|Ok(())),Some((1,None)));
        q.submit(2,next(72));
        peer.write_all(br#"<TCP_MESSAGE>{"nro2_live":{"client":1,"generation":1}}</TCP_MESSAGE>"#).unwrap();
        let started=tick_now();
        unsafe {serve_client(1,0)};
        let duration=tick_now()-started;
        assert!(duration>20_000 && duration<30_000,"{duration} ms");
        assert_eq!(RECEIVED.load(Ordering::SeqCst),1);
        assert!(peer.peer_addr().is_ok());
        assert_eq!(NOTICES.load(Ordering::SeqCst),1);
        assert!(!has_client());
        restore(&Base{snapshot:8},&mut q);
        assert_eq!(APPLIED.load(Ordering::SeqCst),8);
        assert!(q.pending().is_none() && !q.restoring());
        assert_eq!(q.receipt().0.active,0);
        q.connect(2);
        q.submit(1,next(73));
        assert_eq!(q.publish(|v|{assert_eq!(v,73);Ok(())}),Some((1,None)));
    }
}
'''

def socket_test(root, tcp, live):
    def extract(pattern):
        found,=re.findall(pattern,tcp,re.M|re.S)
        return found
    parts='\n'.join([extract('^const '+name+r': [^\n]+') for name in ('RECV_CHUNK_BYTES','FRAME_OPEN','FRAME_CLOSE')]+[
        extract(r'^unsafe fn serve_client\(.*?^}'),extract(r'^fn extract_payloads\(.*?^}'),
        extract(r'^pub fn has_client\(.*?^}'),extract(r'^pub fn client_id\(.*?^}')])
    parts=(parts.replace('#[cfg(feature = "shared-live")]','')
           .replace('crate::standalone_probe::live::Receiver','Receiver')
           .replace('crate::slight::diag::note','note'))
    body=live[live.index('    let current = if tcp::has_client()'):live.index('    if current == 0 || !tcp::has_client()')]
    body=body.replace('tcp::','').replace('super::validation::update','events::update')
    add(root,'tests/nro3/session.rs',TCP.replace('// EXTRAIT_SERVEUR',parts).replace('// EXTRAIT_TICK',body))



ADDITIONAL = r'''
#[test]
fn hors_jeu_g08_meme_identite_et_refus_etranger() {
    use crate::mod_project::ModProjectFile;
    let folder=tempfile::tempdir().unwrap();
    let src=folder.path().join("a.json");
    let dst=folder.path().join("b.json");
    let alt=folder.path().join("c.json");
    let mut p=ModProjectFile{name:"a".into(),..Default::default()};
    save_copy(&p,None,&src,"assets",false).unwrap();
    let id=identity(&src).unwrap();
    save_copy(&p,Some(&src),&dst,"assets",false).unwrap();
    p.name="b".into();
    save_copy(&p,Some(&src),&dst,"assets",false).unwrap();
    let bytes=std::fs::read(&dst).unwrap();
    assert_eq!(serde_json::from_slice::<ModProjectFile>(&bytes).unwrap().name,"b");
    let other=identity(&alt).unwrap();
    assert_ne!(other,id);
    p.name="c".into();
    assert!(save_copy(&p,Some(&alt),&dst,"assets",false).is_err());
    assert_eq!(std::fs::read(&dst).unwrap(),bytes);
    assert_eq!(identity(&dst).unwrap(),id);
}
'''

ASSETS = r'''
    #[test]
    fn hors_jeu_g08_ressource_suivante_absente() {
        let temp = tempfile::tempdir().unwrap();
        let input=temp.path().join("test.png");
        let target=temp.path().join("bundle/projet.json");
        std::fs::write(&input,b"premiere").unwrap();
        let mut p=ModProjectFile{version:PROJECT_VERSION,name:"Un".into(),..Default::default()};
        let mut eff=EffMod{source_rel:"effect/fighter/kirby/ef_kirby.eff".into(),..Default::default()};
        eff.textures.push(TextureImport{texture_name:"texture".into(),png_path:input.to_string_lossy().to_string(),raw:false});
        p.fighters.entry("kirby".into()).or_default().eff=Some(eff);
        write_portable_project(&p,&target,"assets").unwrap();
        let before=std::fs::read(&target).unwrap();
        let saved:ModProjectFile=serde_json::from_slice(&before).unwrap();
        let first=target.parent().unwrap().join(&saved.fighters["kirby"].eff.as_ref().unwrap().textures[0].png_path);
        assert_eq!(std::fs::read(&first).unwrap(),b"premiere");
        std::fs::write(&input,b"seconde").unwrap();
        p.name="Deux".into();
        let edits=&mut p.fighters.get_mut("kirby").unwrap().eff.as_mut().unwrap().textures;
        edits.push(TextureImport{texture_name:"autre".into(),png_path:temp.path().join("absent.png").to_string_lossy().to_string(),raw:false});
        assert!(write_portable_project(&p,&target,"assets").is_err());
        assert_eq!(std::fs::read(&target).unwrap(),before);
        assert_eq!(std::fs::read(&first).unwrap(),b"premiere","G08_RESSOURCE_MODIFIEE");
        p.fighters.get_mut("kirby").unwrap().eff.as_mut().unwrap().textures.pop();
        write_portable_project(&p,&target,"assets").unwrap();
        let updated:ModProjectFile=serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
        let next=target.parent().unwrap().join(&updated.fighters["kirby"].eff.as_ref().unwrap().textures[0].png_path);
        assert_eq!(std::fs::read(&next).unwrap(),b"seconde");
    }
'''


LEGACY = r'''
    #[test]
    fn hors_jeu_c14_banques_et_historique_inactif() {
        use crate::cancel_rules::{CancelRule, CancelTarget, resolved_wires};
        use crate::mod_project::ModProjectFile;
        use std::{fs,collections::HashMap};
        let folder=tempfile::tempdir().unwrap();
        for v in [24,25] {
            let path=folder.path().join(format!("legacy{v}.json"));
            let mut project=ModProjectFile{version:v,name:"Temoin".into(),..Default::default()};
            let edits=project.fighters.entry("mario".into()).or_default();
            for name in ["attack_11","attack_12","attack_air_n","throw_f","throw_hi"] {
                edits.acmd.insert(name.into(),crate::data::EditRecord{
                    fighter:"mario".into(),fighter_display:"Mario".into(),move_name:name.into(),
                    script:crate::acmd::parse_acmd_script("frame(lua_state, 8.0);"),
                    hitboxes_pristine:Vec::new(),hitboxes:Vec::new(),slot_scope:None,slot_scopes:Vec::new()
                });
            }
            let unowned=CancelRule{enabled:true,targets:vec![CancelTarget::Grab],..Default::default()};
            let mut rules=vec![unowned;9];
            rules.extend(vec![CancelRule::default();7]);
            rules.push(CancelRule{enabled:true,targets:vec![CancelTarget::Jump],binding:Some(binding()),
                ..Default::default()});
            edits.cancel_rules.insert("attack_air_n".into(),rules);
            let original=json!(project);
            fs::write(&path,serde_json::to_vec(&project).unwrap()).unwrap();
            for _ in 0..2 {
                let mut p:ModProjectFile=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                p.migrate().unwrap();
                crate::mod_export::validate_project(&p).unwrap();
                assert_eq!(json!(p)["fighters"],original["fighters"]);
                let store=HashMap::from([("mario".to_owned(),p.fighters["mario"].cancel_rules.clone())]);
                let sent=resolved_wires(&store,|_,_|Some(binding()));
                assert_eq!(sent.len(),1);
                assert_eq!(sent[0].target,CancelTarget::Jump);
                let mut active=p.clone();
                let notes=exclude_inactive_legacy(&mut active);
                assert_eq!(notes.iter().filter(|n|n.contains("unassigned legacy ACMD edits")).count(),5);
                assert_eq!(notes.iter().filter(|n|n.contains("unassigned cancel")).count(),9);
                assert!(active.fighters["mario"].acmd.is_empty());
                let out=build_snapshot(&active,|_|true,Vec::new()).unwrap();
                assert_eq!(out["cancel_rules_scoped"],json!(sent));
                assert_eq!(out["hitbox_rules_scoped"],json!([]));
                crate::mod_export::write_portable_project(&p,&path,"assets").unwrap();
            }
            let file:serde_json::Value=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(file["version"],25);
            assert_eq!(file["fighters"],original["fighters"]);
        }
    }
'''

LINKS = r'''
    #[test]
    fn hors_jeu_g11_changements_de_moteur() {
        let link = GameLink::default();
        link.shared.lock().unwrap().status = LinkStatus::Connected;
        for mask in (0u32..128).rev().chain([127,0,127]) {
            let opt=|index:u32|mask & (1u32<<index) != 0;
            let mut caps=serde_json::json!({"client_id":9});
            for (i,key) in ["nro2_live_v1","nro3_partial_attacks_v1","nro3_status_v1",
                "scoped_cancels","general_cancels_v3","scoped_acmd","scoped_hurtbox_ranges_v2"].iter().enumerate(){
                if opt(i as u32){caps[*key]=serde_json::json!(true);}
            }
            feed(&link,&[plugin_frame("GiveClientId",&serde_json::json!({"GiveClientId":caps}))]);
            let state=link.shared.lock().unwrap();
            assert_eq!(state.client_id,Some(9));
            assert_eq!(state.live.enabled,opt(0));
            assert_eq!(state.live.partial_attacks,opt(1));
            assert_eq!(state.live.status_supported,opt(2));
            assert_eq!(state.scoped_cancels_supported,opt(3));
            assert_eq!(state.general_cancels_supported,opt(3)&&opt(4));
            assert_eq!(state.scoped_acmd_supported,opt(5));
            assert_eq!(state.scoped_hurtbox_ranges_supported,opt(5)&&opt(6));
        }
    }
'''


def extend(root):
    anchor="    #[test]\n    fn ledge_hogging_capability_and_legacy_snapshot()"
    change(root,"src/game_link.rs",anchor,LINKS+"\n"+anchor)
    add(root,'tests/nro3/planner.rs',MIXED)
    for path, anchor, tests in [
        ('src/mod_export.rs','    #[test]\n    fn portable_project_copies_and_resolves_texture_assets()',ASSETS),
        ('src/game_link/shared_live.rs','    #[test]\n    fn replacement_never_follows_a_changed_or_missing_identity()',EDITOR),
        ('src/mod_project.rs','    #[test]\n    fn an_older_project_has_its_stored_effect_rotations_put_in_slot_order()',ROTATIONS),
    ]:
        change(root,path,anchor,tests+'\n'+anchor)
    base='plugins/slight_replica/src/'
    viewer=source(root,base+'slight/hitbox_viewer/mod.rs')
    live=source(root,base+'standalone_probe/live.rs')
    probe=source(root,base+'standalone_probe.rs')
    hooks,=re.findall(r'fn verified_runtime_hooks\([^\n]+(?:\n.+?)*?\n}',viewer)
    motion,=re.findall(r'fn valid_motion\([^\n]+\n[^\n]+\n}',probe)
    categories=set(re.findall(r'\bCAT_\w+',hooks))
    declarations=[s for s in viewer.splitlines() if s.startswith('pub const CAT_') and s.split(':')[0].split()[-1] in categories]
    if len(declarations)!=len(categories) or len(categories)!=8:
        raise ValueError('Catégories inattendues')
    guard=live[live.index("    if hits\n"):live.index('    if !extras.effect_control_rules_scoped')]
    guard=guard.replace('super::valid_motion','valid_motion').replace('hitbox_viewer::verified_runtime_hooks','verified_runtime_hooks')
    types="""struct Effect{fighter_kind:Option<i32>,costume_slots:Option<Vec<u8>>}
        struct Extras{effect_control_rules_scoped:Vec<Effect>}
        let extras=Extras{effect_control_rules_scoped:Vec::new()};"""
    scope,=re.findall(r'fn valid_scope\([^\n]+[\s\S]*?\n}',probe)
    guard=guard.replace('super::valid_scope','valid_scope')
    params='\n'.join(declarations+[motion,scope])
    prefix,rest=HOOKS.split('    use std::cell::Cell;')
    env,body=rest.split('    fn check(category: u8)')
    fixture=('mod disponibles {\n    use super::{Delivery,next};\n    use std::cell::Cell;'
        +env.replace('{ABSENT.with','{super::ABSENT.with').replace('// CATEGORIES_VERIFIEES',params)
        .replace('// HOOKS_VERIFIES',hooks)+'    fn check(category: u8)'+body.split('    for (c,subsystem)')[0]
        .replace('// REFUS_DU_LIVE',types+guard)+prefix+'    for (c,subsystem)'+body.split('    for (c,subsystem)')[1]+'}\n')
    add(root,'tests/nro3/session.rs',fixture)
    matrix=PLANNER[PLANNER.index('#[test]\nfn hors_jeu_g11_contrats_des_paquets'):].replace(
        'hors_jeu_g11_contrats_des_paquets','hors_jeu_g11_contrats_editeur').replace(
        'let mut p=fixture(1,21,123,1,7.);','let mut p=json!({"id":"a".repeat(32),"rules":{}});').replace(
        'let mut registry=Registry::default();','').replace('registry.insert(p.clone(),p.to_string().len()).is_ok()','supported(&p)')
    add(root,'src/app/standalone_runtime/installation/packages.rs','#[cfg(test)]\n'+matrix)



# Le second passage modifie uniquement le dossier éphémère, jamais le dépôt testé.
ASSET_TRIAL=r'''// Never overwrite an asset referenced by the last published JSON.
fn copy_asset(source: &Path, root: &Path, mut name: PathBuf) -> Result<PathBuf> {
    use crate::mod_project::file_state as hash;
    if !source.is_file() {
        bail!("texture image does not exist: {}", source.display());
    }
    let dest = root.join(&name);
    let parent = dest.parent().context("missing asset folder")?;
    std::fs::create_dir_all(parent)?;
    if dest.try_exists()? && dest.canonicalize()? == source.canonicalize()? {
        return Ok(name);
    }
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    std::io::copy(&mut std::fs::File::open(source)?, &mut temp)
        .with_context(|| format!("copying {}", source.display()))?;
    temp.as_file().sync_all()?;
    if dest.try_exists()? {
        let checksum = hash(temp.path())?;
        if hash(&dest)? == checksum { return Ok(name); }
        let folder = name.parent().context("missing asset folder")?.join(&checksum);
        name = folder.join(name.file_name().context("missing asset name")?);
        std::fs::create_dir_all(root.join(&folder))?;
        let variant = root.join(&name);
        if variant.try_exists()? {
            anyhow::ensure!(hash(&variant)? == checksum, "changed asset: {}", variant.display());
            return Ok(name);
        }
    }
    temp.persist_noclobber(root.join(&name))?;
    Ok(name)
}

'''

WRITE_TRIAL=r'''    finish_identity(path)?;
    stage_project(project, path, asset_dir_name)?.persist(path)?;
    Ok(())
}

pub(crate) fn stage_project(
    project: &ModProjectFile, path: &Path, asset_dir_name: &str,
) -> Result<tempfile::NamedTempFile> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let portable = make_portable_project(project, parent, asset_dir_name)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut temp, &portable)
        .with_context(|| format!("writing {}", path.display()))?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

'''

JOURNAL_TRIAL=r'''pub(crate) fn file_state(path: &std::path::Path) -> anyhow::Result<String> {
    use sha2::{Digest, Sha256};
    if !path.try_exists()? { return Ok("-".into()); }
    let mut hash = Sha256::new();
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = [0; 16384];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 { break; }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PendingIdentity {
    id: String,
    before: String,
    after: String,
}

impl PendingIdentity {
    pub(crate) fn begin(project: &std::path::Path, staged: &std::path::Path, id: &str) -> anyhow::Result<std::fs::File> {
        let guard = Self { id: id.into(), before: file_state(project)?, after: file_state(staged)? };
        let mut temp = tempfile::NamedTempFile::new_in(project.parent().unwrap_or(std::path::Path::new(".")))?;
        serde_json::to_writer(&mut temp, &guard)?;
        temp.as_file().sync_all()?;
        temp.as_file().try_lock()?;
        Ok(temp.persist_noclobber(project.with_extension("visionary-pending"))?)
    }

    fn load(project: &std::path::Path) -> anyhow::Result<Option<(Self, std::fs::File)>> {
        let path = project.with_extension("visionary-pending");
        if !path.try_exists()? { return Ok(None); }
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        file.try_lock()?;
        let item: Self = serde_json::from_reader(&file)?;
        let hex = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
        anyhow::ensure!(hex(&item.id,32) && hex(&item.after,64)
            && (item.before == "-" || hex(&item.before,64)), "invalid identity recovery file");
        Ok(Some((item, file)))
    }
}

// Read-only, including after a crash. Only a subsequent write finishes the sidecar.
pub(crate) fn read_mod_id(project: &std::path::Path) -> anyhow::Result<Option<String>> {
    let Some((pending, _guard)) = PendingIdentity::load(project)? else { return read_sidecar(project) };
    pending_id(project, pending)
}

fn pending_id(project: &std::path::Path, pending: PendingIdentity) -> anyhow::Result<Option<String>> {
    let current = read_sidecar(project)?;
    let state = file_state(project)?;
    if state == pending.after {
        anyhow::ensure!(current.as_ref().is_none_or(|id| id == &pending.id), "identity changed during save");
        return Ok(Some(pending.id));
    }
    anyhow::ensure!(current.is_none() && state == pending.before, "project changed during save");
    Ok(None)
}

pub(crate) fn finish_identity(project: &std::path::Path) -> anyhow::Result<()> {
    let path = project.with_extension("visionary-pending");
    let Some((pending, _guard)) = PendingIdentity::load(project)? else { return Ok(()) };
    if let Some(id) = pending_id(project, pending)? {
        if read_sidecar(project)?.is_none() {
            write_id(project, &id)?;
        }
    }
    std::fs::remove_file(path)?;
    Ok(())
}

'''

def simulate(root):
    export=root/'src/mod_export.rs'
    old=export.read_text(encoding='utf-8')
    out=old[:old.index('fn copy_asset(')]+ASSET_TRIAL+old[old.index('fn valid_relative'):]
    out=out.replace('copy_asset(&source, &project_dir.join(&relative))?;', 'let relative = copy_asset(&source, project_dir, relative)?;')
    assert out.count('let relative = copy_asset(')==3
    a=out.index('    let parent = path.parent()',out.index('pub fn write_portable_project('))
    b=out.index('\n}',a)+3
    export.write_text(out[:a]+WRITE_TRIAL.replace('    finish_identity(path)?;', '    crate::mod_project::finish_identity(path)?;')+out[b:])
    shared=root/'src/app/standalone_runtime/shared_export.rs'
    out=shared.read_text(encoding='utf-8')
    a=out.index('fn write_id(')
    b=out.index('fn identity(')
    orig=out[a:b]
    ident=orig.replace('fn write_id(project: &Path, id: &str) -> Result<()> {', 'pub(crate) fn write_id(project: &std::path::Path, id: &str) -> anyhow::Result<()> {\n    use anyhow::Context;')
    ident=ident.replace('    temp.persist_noclobber', '    temp.as_file().sync_all()?;\n    temp.persist_noclobber')
    out=out[:a]+out[b:]
    out=out.replace('use crate::mod_project::read_mod_id;', 'use crate::mod_project::{finish_identity, read_mod_id, write_id, PendingIdentity};')
    out=out.replace('    if let Some(id) = read_mod_id(project)?', '    finish_identity(project)?;\n    if let Some(id) = read_mod_id(project)?')
    out=out.replace('    let existing = read_mod_id(dest)?;', '    finish_identity(dest)?;\n    let existing = read_mod_id(dest)?;')
    a=out.index('    crate::mod_export::write_portable_project(project, dest, assets)?;')
    b=out.index('\n}',a)
    out=out[:a]+'''    let temp = crate::mod_export::stage_project(project, dest, assets)?;
    if let (None, Some(id)) = (existing, id) {
        let guard = PendingIdentity::begin(dest, temp.path(), &id)?;
        temp.persist(dest)?;
        drop(guard);
        finish_identity(dest).context("Project saved, identity recovery pending")?;
    } else {
        temp.persist(dest)?;
    }
    Ok(())'''+out[b:]
    shared.write_text(out)
    mod=root/'src/mod_project.rs'
    x=mod.read_text(encoding='utf-8')
    assert x.count('pub(crate) fn read_mod_id(')==1
    mod.write_text(x.replace('pub(crate) fn read_mod_id(',ident+JOURNAL_TRIAL+'fn read_sidecar('))



BARRIERS = r'''
#[cfg(test)]
mod interruptions {
    use super::*;
    use crate::mod_project::ModProjectFile;
    use crate::mod_export::{stage_project,write_portable_project};
    use std::fs;


    #[test]
    fn hors_jeu_g08_arret_du_processus() {
        const VAR:&str="V75_CHILD_INTERRUPTION";
        if let Some(name)=std::env::var_os(VAR) {
            let path=std::path::PathBuf::from(name);
            let p=ModProjectFile{name:"apres".into(),..Default::default()};
            let staged=stage_project(&p,&path,"assets").unwrap();
            let _guard=PendingIdentity::begin(&path,staged.path(),&"ef".repeat(16)).unwrap();
            if std::env::var("V75_POST_RENAME").unwrap()=="oui" {
                staged.persist(&path).unwrap();
            }
            // Sortie sans dérouler la pile ni exécuter les destructeurs.
            std::process::exit(19);
        }
        for published in [false,true] {
            let dir=tempfile::tempdir().unwrap();
            let path=dir.path().join("simulation.json");
            let old=ModProjectFile{name:"avant".into(),..Default::default()};
            write_portable_project(&old,&path,"assets").unwrap();
            let status=std::process::Command::new(std::env::current_exe().unwrap())
                .arg("hors_jeu_g08_arret_du_processus").env(VAR,&path)
                .env("V75_POST_RENAME",if published {"oui"}else{"non"})
                .output().unwrap().status;
            assert_eq!(status.code(),Some(19));
            let expected=published.then(||"ef".repeat(16));
            assert_eq!(read_mod_id(&path).unwrap(),expected);
            finish_identity(&path).unwrap();
            let read:ModProjectFile=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(read.name,if published {"apres"}else{"avant"});
            assert_eq!(read_mod_id(&path).unwrap(),expected);
            assert!(!path.with_extension("visionary-pending").exists());
        }
    }

    #[test]
    fn hors_jeu_g08_reprise_entre_les_ecritures() {
        for exists in [false,true] {
            for cut in 0..=3 {
                let folder=tempfile::tempdir().unwrap();
                let path=folder.path().join("projet.json");
                let pending=path.with_extension("visionary-pending");
                let id="ab".repeat(16);
                let old=ModProjectFile{name:"avant".into(),..Default::default()};
                let new=ModProjectFile{name:"apres".into(),..Default::default()};
                if exists {write_portable_project(&old,&path,"assets").unwrap();}
                let before=fs::read(&path).ok();
                {
                    let staged=stage_project(&new,&path,"assets").unwrap();
                    if cut>=1 {
                        let guard=PendingIdentity::begin(&path,staged.path(),&id).unwrap();
                        assert!(finish_identity(&path).is_err());
                        if cut>=2 {staged.persist(&path).unwrap();}
                        drop(guard);
                        if cut==3 {write_id(&path,&id).unwrap();}
                    }
                }
                let expected=if cut<2 {None}else{Some(id.clone())};
                assert_eq!(read_mod_id(&path).unwrap(),expected);
                assert_eq!(pending.exists(),cut>=1);
                for _ in 0..2 {
                    finish_identity(&path).unwrap();
                    assert!(!pending.exists());
                    assert_eq!(read_mod_id(&path).unwrap(),expected);
                    if cut<2 {assert_eq!(fs::read(&path).ok(),before);}
                    else {
                        let p:ModProjectFile=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                        assert_eq!(p.name,"apres");
                        assert_eq!(identity(&path).unwrap(),id);
                    }
                }
            }
        }
    }

    #[test]
    fn hors_jeu_g08_journal_ou_destination_modifiee() {
        let folder=tempfile::tempdir().unwrap();
        let path=folder.path().join("projet.json");
        let pending=path.with_extension("visionary-pending");
        let id="12".repeat(16);
        let new=ModProjectFile{name:"apres".into(),..Default::default()};
        let staged=stage_project(&new,&path,"assets").unwrap();
        drop(PendingIdentity::begin(&path,staged.path(),&id).unwrap());
        fs::write(&path,b"autre").unwrap();
        assert!(finish_identity(&path).is_err());
        assert!(read_mod_id(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(),b"autre");
        assert!(pending.is_file());
        fs::write(&pending,b"{").unwrap();
        assert!(finish_identity(&path).is_err());
        assert!(read_mod_id(&path).is_err());
        assert_eq!(fs::read(&pending).unwrap(),b"{");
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


PUBLICATION = r'''
#[cfg(test)]
#[test]
fn hors_jeu_g08_deploiement_avant_renommage() {
    let tmp=tempfile::tempdir().unwrap();
    let sd=tmp.path();
    let current=active(sd);
    std::fs::create_dir_all(&current).unwrap();
    std::fs::write(current.join("modproject.json"),b"ancien").unwrap();
    std::fs::write(current.join("modproject.visionary-id"),b"1234").unwrap();
    let result=publish(sd,|path|{
        std::fs::write(path.join("interruption.test"),b"nouveau")?;
        Ok(())
    },||Ok(()));
    assert!(result.unwrap_err().to_string().contains("PANNE_RENOMMAGE"));
    assert!(!current.exists());
    let saved:Vec<_>=std::fs::read_dir(storage(sd)).unwrap().map(|x|x.unwrap().path().join(DEV_MOD_NAME)).filter(|x|x.is_dir()).collect();
    assert_eq!(saved.len(),1);
    assert_eq!(std::fs::read(saved[0].join("modproject.json")).unwrap(),b"ancien");
    assert_eq!(std::fs::read(saved[0].join("modproject.visionary-id")).unwrap(),b"1234");
    std::fs::rename(&saved[0],&current).unwrap();
    assert_eq!(std::fs::read(current.join("modproject.json")).unwrap(),b"ancien");
    assert!(!current.join("interruption.test").exists());
}
'''



def prepare(root,trial=True):
    anchor='        std::fs::rename(staging.path(), &dest)?;'
    change(root,'src/emulator.rs',anchor,
           '        #[cfg(test)]\n        if staging.path().join("interruption.test").exists() {anyhow::bail!("PANNE_RENOMMAGE");}\n'+anchor)
    add(root,'src/emulator.rs',PUBLICATION)
    extend(root)
    runtime = 'src/app/standalone_runtime.rs'
    anchor = '    #[test]\n    fn inactive_history_is_excluded_only_from_the_export_copy()'
    change(root, runtime, anchor, VERSIONS+LEGACY+'\n'+anchor)
    shared = 'src/app/standalone_runtime/shared_export.rs'
    if trial:
        entry = 'pub(crate) fn write_id(project: &std::path::Path, id: &str) -> anyhow::Result<()> {'
        add(root,shared,BARRIERS)
    else:
        entry = 'fn write_id(project: &Path, id: &str) -> Result<()> {'
    change(root,'src/mod_project.rs' if trial else shared, entry, entry+'''
    #[cfg(test)]
    if project.file_name() == Some(std::ffi::OsStr::new("interruption.json")) {
        anyhow::bail!("PANNE_SIMULEE");
    }''')
    add(root, shared, '#[cfg(test)]\n'+FILES+'\n#[cfg(test)]\n'+ADDITIONAL)
    add(root, 'tests/shared_runtime.rs', PLANNER)
    # Ne pas réécrire en Python les conditions de refus et d'expiration.
    base = 'plugins/slight_replica/src/'
    tcp = source(root, base+'rust_extender/net/simple_server.rs')
    socket_test(root,tcp,source(root,base+'standalone_probe/live.rs'))
    deadline, = re.findall(r'if (elapsed_ms\(tick_now\(\)\.saturating_sub\(last_input\)\).*) \{', tcp)
    add(root, 'tests/nro3/session.rs', RECEIPTS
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
        env = dict(os.environ,CARGO_TARGET_DIR=str(Path.cwd()/'target'),CARGO_INCREMENTAL='0')
        options = ['cargo','+stable','--config','profile.dev.package."*".opt-level=0',
                   '--config','profile.dev.opt-level=0','--config','profile.dev.debug=0',
                   'test','--locked','--no-fail-fast','--color','never']
        def cargo(args):
            return subprocess.run(options+args,cwd=root,env=env,stdout=subprocess.PIPE,text=True,
                                  encoding='utf-8',errors='replace')
        errors=[]
        for trial in [False, True]:
            root = folder/('simulation' if trial else 'source')
            with zipfile.ZipFile(archive) as files:
                files.extractall(root)
            if trial:
                simulate(root)
            prepare(root,trial)
            print('Simulation de sauvegarde sur copie temporaire, hors du candidat' if trial
                  else 'Tests sur copie temporaire',BUILD,TREE,flush=True)
            codes=[VERSIONS,PLANNER,RECEIPTS,FILES,HOOKS,MIXED,EDITOR,ROTATIONS,TCP,ASSETS,
                   ADDITIONAL,PUBLICATION,LEGACY,LINKS,'fn hors_jeu_g11_contrats_editeur(']
            if trial:
                codes.append(BARRIERS)
            expected=set(re.findall(r'^\s*fn (hors_jeu_\w+)\(', '\n'.join(codes),re.M))
            test=cargo(['hors_jeu_', '--','--test-threads=1'])
            print(test.stdout,flush=True)
            parts=re.findall(r'^test [\w:]*(hors_jeu_\w+) \.\.\. (\w+)$', test.stdout,re.M)
            failures={case for case,result in parts if result!='ok'}
            if len(parts)!=len(expected) or {n for n,_ in parts}!=expected:
                errors.append('Résultats absents ou répétés')
            if not trial:
                if failures!={'hors_jeu_g08_identite_et_ecriture_interrompue',
                             'hors_jeu_g08_ressource_suivante_absente'} or test.returncode!=101 or not all(
                        marker in test.stdout for marker in ('G08_PROJET_SANS_IDENTITE','G08_RESSOURCE_MODIFIEE')):
                    errors.append('Diagnostic du candidat différent de celui attendu')
                else:
                    print('Candidat • deux défauts G08 reproduits. Clôture bloquée.',flush=True)
                continue
            if test.returncode or failures:
                errors.append('Échecs sur la proposition • '+str(sorted(failures)))
                continue
            print(len(expected),'contrôles sur la variante expérimentale. Le candidat reste distinct.')
            regression=cargo(['--','--test-threads=1'])
            print('\n'.join(l for l in regression.stdout.splitlines()
                            if l.startswith(('test result:', 'failures:', '---- ')) or l.endswith('FAILED')),flush=True)
            if regression.returncode:
                print(regression.stdout[-3600:],flush=True)
                errors.append('Régression à vérifier')
        if errors:
            raise SystemExit('\n'.join(errors))
        print("Comparaison terminée. Aucun verdict de fusion.")


if __name__ == '__main__':
    run()
