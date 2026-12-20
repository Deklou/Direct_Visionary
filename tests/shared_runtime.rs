#[path = "../plugins/slight_replica/src/standalone_probe/compose.rs"]
mod compose;
use compose::Registry;
use serde_json::{json, Value};

const H: &str = "hitbox_rules_scoped";
const C: &str = "cancel_rules_scoped";

fn package(id: usize, rules: Value) -> Value {
    json!({"abi":1,"id":format!("{id:032x}"),"requires":["runtime-v1"],"rules":rules})
}

fn fixture(id: usize, fighter: i32, motion: u64, count: usize, damage: f32) -> Value {
    let rows: Vec<_> = (0..count).map(|i| json!({"fighter_kind":fighter,"motion":motion,
        "hitbox_id":i,"costume_slots":[0,1,2,3,4,5,6,7],"suppress":false,
        "overrides":{"damage":damage}})).collect();
    package(id, json!({"format_version":1,"game_version":"13.0.5","hitbox_rules_scoped":rows,
        "cancel_rules_scoped":[],"recovery_rules_scoped":[],"spawn_rules_scoped":[]}))
}

fn plan(mods: &[Value]) -> Result<(Value, Vec<String>), String> {
    let mut registry = Registry::default();
    for m in mods { registry.insert(m.clone(), m.to_string().len())?; }
    registry.plan()
}

fn permutations([a,b,c]: [Value;3]) -> (Value, Vec<String>) {
    let mut result = None;
    for order in [[&a,&b,&c],[&a,&c,&b],[&b,&a,&c],[&b,&c,&a],[&c,&a,&b],[&c,&b,&a]] {
        let next = plan(&order.map(Clone::clone)).unwrap();
        if let Some(old) = &result { assert_eq!(old, &next); }
        result = Some(next);
    }
    result.unwrap()
}

#[test]
fn original_probes_and_third_package() {
    let a = fixture(1,21,41277334910,4,20.);
    let b = fixture(2,18,46371980006,3,30.);
    assert_eq!(plan(&[a.clone(),a.clone()]).unwrap().0,a["rules"]);
    let pair = plan(&[a.clone(),b.clone()]).unwrap();
    assert_eq!(pair,plan(&[b.clone(),a.clone()]).unwrap());
    assert_eq!(pair.0[H].as_array().unwrap().len(),7);
    let all = permutations([a,b,fixture(3,24,41277334910,1,6.)]);
    assert_eq!(all.0[H].as_array().unwrap().len(),8);
    assert!(all.1.is_empty());
}

#[test]
fn partial_conflict_never_resurrects_a_third_vote() {
    let mut a = fixture(1,21,41277334910,1,20.);
    a["rules"][H][0]["overrides"]["size"] = json!(5);
    let mut b = fixture(2,21,41277334910,1,30.);
    b["rules"][H][0]["costume_slots"] = json!([2]);
    let c = fixture(3,21,41277334910,1,20.);
    let (out, notes) = permutations([a,b,c]);
    assert_eq!(notes.len(),1);
    for r in out[H].as_array().unwrap() {
        assert_eq!(r["overrides"]["size"],5);
        assert_eq!(r["overrides"]["damage"].is_null(),r["costume_slots"] == json!([2]));
    }
}

#[test]
fn two_revisions_are_both_suspended() {
    let a = fixture(1,21,41277334910,1,20.);
    let b = fixture(1,21,41277334910,1,40.);
    let c = fixture(3,18,46371980006,3,30.);
    assert_eq!(permutations([a,b,c.clone()]).0,c["rules"]);
}

#[test]
fn protocol_and_caps() {
    let a = fixture(1,21,41277334910,1,20.);
    for field in ["abi","requires","id"] {
        let mut bad = a.clone();
        bad[field] = Value::Null;
        assert!(plan(&[bad]).is_err());
    }
    for field in ["game_version","format_version"] {
        let mut bad = a.clone();
        bad["rules"][field] = json!("unknown");
        assert!(plan(&[bad]).is_err());
    }
    assert!(Registry::default().insert(a.clone(),compose::MAX_BYTES+1).is_err());
    for (field, limit) in [(C,512),("spawn_rules_scoped",4096)] {
        let mut b = fixture(2,18,46371980006,1,30.);
        b["rules"][field] = json!(vec![json!({"motion":123});limit]);
        assert!(plan(&[a.clone(),b.clone()]).is_ok());
        b["rules"][field].as_array_mut().unwrap().push(json!({"motion":124}));
        assert!(plan(&[a.clone(),b]).is_err());
    }
}

// Optional local replay. Never copy private exports into the repository.
#[test]
fn replay_real_exports() {
    let Some(dir) = std::env::var_os("VISIONARY_REPLAY") else { return };
    let mods = ["Marth","Dr_Mario","bowser_test"].map(|name| {
        let bytes = std::fs::read(std::path::Path::new(&dir).join(name).join("runtime_rules.json")).unwrap();
        let id = match name { "Marth" => 1,"Dr_Mario" => 2,_ => 3 };
        package(id,serde_json::from_slice(&bytes).unwrap())
    });
    let (out, notes) = permutations(mods);
    let rows = out[H].as_array().unwrap();
    assert_eq!(rows.len(),223);
    assert_eq!(out[C].as_array().unwrap().len(),45);
    assert_eq!(out["recovery_rules_scoped"].as_array().unwrap().len(),2);
    assert_eq!(rows.iter().filter(|r| r["motion"] == 56559821323u64 && r["category"] == 45).count(),1);
    assert!(notes.iter().all(|n| n.contains("56559821323")));
    assert_eq!(out["mechanics"]["global"]["early_cancel"],true);
    assert!(!out["mechanics"]["fighters"].as_object().unwrap().is_empty());
}

#[test]
fn separate_windows_survive_but_touching_windows_are_ambiguous() {
    let mut a = fixture(1,21,41277334910,1,20.);
    let mut b = fixture(2,21,41277334910,1,30.);
    for (m, start, end) in [(&mut a,1,3),(&mut b,4,6)] {
        m["rules"][H][0]["costume_slots"] = json!([0]);
        m["rules"][H][0]["frame_start"] = json!(start);
        m["rules"][H][0]["frame_end"] = json!(end);
    }
    let (out,notes) = plan(&[a.clone(),b.clone()]).unwrap();
    assert!(notes.is_empty());
    assert_eq!(out[H].as_array().unwrap().len(),2);
    b["rules"][H][0]["frame_start"] = json!(3);
    let (out,notes) = plan(&[a,b]).unwrap();
    assert!(!notes.is_empty());
    assert_eq!(out[H],json!([]));
}

#[test]
fn script_conflict_does_not_disable_an_unrelated_fighter() {
    let mut a = fixture(1,21,41277334910,1,20.);
    let mut b = fixture(2,18,46371980006,1,30.);
    a["scripts"] = json!("one");
    b["scripts"] = json!("two");
    let c = fixture(3,24,41277334910,1,6.);
    let (out,notes) = permutations([a,b,c.clone()]);
    assert_eq!(out,c["rules"]);
    assert_eq!(notes.len(),2);
}

#[test]
fn registry_refuses_overflow_without_picking_the_first_packages() {
    let mut registry = Registry::default();
    for i in 0..32 { registry.insert(fixture(i,21,41277334910,1,20.),500).unwrap(); }
    assert!(registry.plan().is_ok());
    assert!(registry.insert(fixture(32,21,41277334910,1,20.),500).is_err());
    assert!(registry.overflowed());
    assert!(registry.plan().is_err());
}

#[test]
fn conflicting_stalls_keep_the_independent_horizontal_impulse() {
    fn movement(op:i64, x:f64, start:i64, end:i64, percent:i64) -> Value {
        json!({"fighter_kind":18,"motion":56559821323u64,"category":45,"costume_slots":[0,1],
            "hitbox_id":if op==0 {2} else {1},"inject":{"frame":9,"command":"MOVEMENT_TRIAL_V3",
                "args":[{"t":"i","v":op},{"t":"n","v":x},{"t":"n","v":0.0},{"t":"i","v":1},
                {"t":"i","v":start},{"t":"i","v":end},{"t":"i","v":percent},
                {"t":"n","v":0.0},{"t":"i","v":0}]}})
    }
    let mut a = fixture(1,18,56559821323,0,0.);
    let mut b = fixture(2,18,56559821323,0,0.);
    let x = movement(0,0.3,0,0,0);
    a["rules"][H] = json!([movement(8,0.,5,14,50)]);
    b["rules"][H] = json!([movement(10,0.,10,20,100),x]);
    let first = plan(&[a.clone(),b.clone()]).unwrap();
    assert_eq!(first,plan(&[b,a]).unwrap());
    assert_eq!(first.0[H],json!([x]));
    assert_eq!(first.1.len(),2);
}

#[test]
fn different_prc_files_are_reported_without_suppressing_gameplay() {
    let path = "fighter/common/param/fighter_param.prc";
    let mut a = fixture(1,21,41277334910,4,20.);
    let mut b = fixture(2,18,46371980006,3,30.);
    a["files"] = json!({(path):"first"});
    b["files"] = a["files"].clone();
    assert!(plan(&[a.clone(),b.clone()]).unwrap().1.is_empty());
    b["files"][path] = json!("second");
    let (out,notes) = plan(&[a,b]).unwrap();
    assert_eq!(out[H].as_array().unwrap().len(),7);
    assert_eq!(notes.len(),1);
    assert!(notes[0].contains(path));
}
