#[path = "nro3/planner.rs"]
mod nro3;
#[path = "nro3/regressions.rs"]
mod regressions;
#[path = "../plugins/slight_replica/src/standalone_probe/compose.rs"]
mod compose;
#[path = "../plugins/slight_replica/src/standalone_probe/live/state.rs"]
mod live_state;
#[path = "../plugins/slight_replica/src/slight/hitbox_viewer/work_flags.rs"]
mod work_flags;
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
#[ignore = "requires the original private exports"]
fn replay_real_exports() {
    let dir = std::env::var_os("VISIONARY_REPLAY").unwrap();
    let mods = ["Marth","Dr_Mario","bowser_test"].map(|name| {
        let bytes = std::fs::read(std::path::Path::new(&dir).join(name).join("runtime_rules.json")).unwrap();
        let id = match name { "Marth" => 1,"Dr_Mario" => 2,_ => 3 };
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        if value.get("abi").is_some() { value } else { package(id, value) }
    });
    let mut live = live_rules();
    live[H] = mods[2]["rules"][H].clone();
    let (out, notes) = permutations(mods.clone());
    let rows = out[H].as_array().unwrap();
    assert_eq!(rows.len(),223);
    assert_eq!(out[C].as_array().unwrap().len(),45);
    assert_eq!(out["recovery_rules_scoped"].as_array().unwrap().len(),2);
    assert_eq!(rows.iter().filter(|r| r["motion"] == 56559821323u64 && r["category"] == 45).count(),1);
    assert!(notes.iter().all(|n| n.contains("56559821323")));
    let horizontal = rows.iter().find(|r| r["motion"] == 56559821323u64 && r["category"] == 45).unwrap();
    let mut registry = Registry::default();
    for m in &mods { registry.insert(m.clone(), m.to_string().len()).unwrap(); }
    let (_, _, choices) = registry.plan_report().unwrap();
    let choice = choices.iter().find(|c| c.target.contains("gravity")).unwrap();
    assert_eq!(choice.options.len(),2);
    for id in choice.options.keys() {
        registry.priorities.insert(choice.key.clone(),id.clone());
        let (selected, _, _) = registry.plan_report().unwrap();
        let hits = selected[H].as_array().unwrap();
        assert_eq!(hits.len(),224);
        assert!(hits.contains(horizontal));
        let provider = mods.iter().find(|m| m["id"] == *id).unwrap();
        assert!(provider["rules"][H].as_array().unwrap().iter().any(|r|
            r["motion"] == 56559821323u64 && r["category"] == 45 && r != horizontal && hits.contains(r)));
    }
    let changed = preview(&out, &live).unwrap();
    assert!(changed[H].as_array().unwrap().contains(horizontal));
    assert_eq!(out["mechanics"]["global"]["early_cancel"],true);
    assert!(!out["mechanics"]["fighters"].as_object().unwrap().is_empty());
    measure_sessions(&mods, &live);
}

fn measure_sessions(mods: &[Value], live: &Value) {
    use std::time::Instant;
    let mut session = compose::Session::default();
    let base = plan(mods).unwrap().0;
    let expected = preview(&base, live).unwrap();
    let mut plans = Vec::new();
    let mut previews = Vec::new();
    for client in 1..=100 {
        let msg = json!({"client":client,"generation":1});
        assert_eq!(session.accept(client, &msg).unwrap(), 1);
        assert!(session.accept(client, &msg).is_err());
        let start = Instant::now();
        let next = plan(mods).unwrap().0;
        plans.push(start.elapsed().as_micros());
        let start = Instant::now();
        let result = preview(&next, live).unwrap();
        previews.push(start.elapsed().as_micros());
        assert_eq!(result, expected);
        assert_eq!(next, base);
    }
    plans.sort_unstable();
    previews.sort_unstable();
    println!("{} packages, 100 sessions, median/p95 us: plan {}/{}, preview {}/{}",
        mods.len(), plans[49], plans[94], previews[49], previews[94]);
}

#[test]
fn repeated_sessions_keep_the_same_base_and_preview() {
    let mut mods = [1, 2, 3].map(|id| {
        let mut m = fixture(id, id as i32, 123, 75, 4.);
        for (i, row) in m["rules"][H].as_array_mut().unwrap().iter_mut().enumerate() {
            row["motion"] = json!(123 + i / 3);
            row["hitbox_id"] = json!(i % 3);
        }
        m
    });
    let mut live = live_rules();
    live[H] = json!([mods[0]["rules"][H][0]]);
    live[H][0]["overrides"]["damage"] = json!(7.);
    for m in &mut mods {
        m["requires"] = json!(["runtime-v1","traits-v1"]);
        m["rules"]["trait_rules"] = json!([{"fighter":"mario","fields":{"weight":{"Float":100.0}}}]);
    }
    let combined = plan(&mods).unwrap().0;
    assert_eq!(combined[H].as_array().unwrap().len(), 225);
    let mut one = package(4, combined);
    one["requires"] = mods[0]["requires"].clone();
    measure_sessions(&[one], &live);
    measure_sessions(&mods, &live);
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
    let mut registry = Registry::default();
    for m in [&b, &a] { registry.insert(m.clone(),500).unwrap(); }
    let (_,_,choices) = registry.plan_report().unwrap();
    assert_eq!(choices.len(),1);
    for m in [&b, &a] {
        let winner = m["id"].as_str().unwrap();
        registry.priorities.insert(choices[0].key.clone(),winner.to_owned());
        let (picked,_,report) = registry.plan_report().unwrap();
        assert_eq!(report[0].applied.as_deref(),Some(winner));
        let hits = picked[H].as_array().unwrap();
        assert_eq!(hits.len(),2);
        assert!(hits.contains(&x) && hits.contains(&m["rules"][H][0]));
    }
    let mut live = live_rules();
    live[H] = a["rules"][H].clone();
    for base in [&first.0, &b["rules"]] {
        let changed = preview(base, &live).unwrap();
        assert_eq!(changed[H], json!([x, live[H][0]]));
    }
    let mut partial = live.clone();
    partial[H][0]["costume_slots"] = json!([0]);
    let changed = preview(&b["rules"], &partial).unwrap();
    let hits = changed[H].as_array().unwrap();
    assert_eq!(hits.len(), 4);
    for slot in [0,1] {
        let mut impulse = x.clone();
        impulse["costume_slots"] = json!([slot]);
        let mut stall = if slot == 0 { partial[H][0].clone() } else { b["rules"][H][0].clone() };
        stall["costume_slots"] = json!([slot]);
        assert!(hits.contains(&impulse) && hits.contains(&stall));
    }
    live[H][0]["inject"]["args"][0]["v"] = json!(2); // Clear also affects X.
    assert_eq!(preview(&first.0, &live).unwrap()[H], live[H]);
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

fn live_rules() -> Value {
    let mut rules = compose::empty();
    rules["wavedash_mechanics"] = json!({"global":{"early_cancel":false},"fighters":{}});
    rules
}

fn preview(base: &Value, live: &Value) -> Result<Value,String> {
    compose::preview(base, live, &live_rules()["wavedash_mechanics"])
}

#[test]
fn shared_traits_compose_by_field_and_restore_after_live() {
    let make = |id, fields: Value| {
        let mut p = fixture(id, id as i32, 123, 1, 5.);
        p["requires"] = json!(["runtime-v1","traits-v1"]);
        p["rules"]["trait_rules"] = json!([{"fighter":"mario","fields":fields}]);
        p
    };
    let a = make(1, json!({"weight":{"Float":100.0},"dash_speed":{"Float":1.5}}));
    let b = make(2, json!({"weight":{"Float":105.0},"ground_brake":{"Float":0.1}}));
    let c = make(3, json!({"weight":{"Float":100.0}}));
    let (base, notes) = permutations([a.clone(), b, c]);
    let fields = &base["trait_rules"][0]["fields"];
    assert!(fields.get("weight").is_none());
    assert_eq!(fields["dash_speed"]["Float"], 1.5);
    assert_eq!(fields["ground_brake"]["Float"], 0.1);
    assert!(notes.iter().any(|note| note.contains("mario.weight")));
    let mut live = live_rules();
    live["trait_rules"] = json!([{"fighter":"mario","fields":{"dash_speed":{"Float":2.0}}}]);
    let (changed,masks) = compose::preview_report(&base,&live,&live_rules()["wavedash_mechanics"]).unwrap();
    assert_eq!(masks.len(),1);
    assert!(masks[0].contains("mario.dash_speed"));
    assert_eq!(changed["trait_rules"][0]["fields"]["dash_speed"]["Float"], 2.0);
    assert_eq!(changed["trait_rules"][0]["fields"]["ground_brake"]["Float"], 0.1);
    assert_eq!(preview(&base, &live_rules()).unwrap()["trait_rules"], base["trait_rules"]);
    let mut old = a;
    old["requires"] = json!(["runtime-v1"]);
    assert!(plan(&[old]).is_err());
}

#[test]
fn live_phase_sequence_replaces_and_restores_the_installed_slot() {
    let mut base = compose::empty();
    let first = json!({"fighter_kind":24,"motion":123,"costume_slots":[0],"hitbox_id":0,
        "overrides":{"damage":12}});
    let late = json!({"fighter_kind":24,"motion":123,"costume_slots":[0],
        "inject":{"command":"ATTACK_PHASE","frame":6,"args":[{"t":"i","v":0}]}});
    let clear = json!({"fighter_kind":24,"motion":123,"costume_slots":[0],"category":37,
        "hitbox_id":0,"inject":{"command":"ATTACK_CLEAR_ID","frame":8}});
    base[H] = json!([first,late,clear]);
    let mut live = live_rules();
    live[H] = json!([first]);
    assert!(preview(&base,&live).is_err());
    live[H] = base[H].clone();
    live[H][0]["overrides"]["damage"] = json!(16);
    assert_eq!(preview(&base,&live).unwrap()[H], live[H]);
    assert_eq!(preview(&base,&live_rules()).unwrap()[H], base[H]);
}

#[test]
fn live_priority_is_sparse_and_reversible() {
    let mut marth = fixture(1,21,41277334910,4,20.);
    marth["rules"][H][0]["overrides"]["size"] = json!(5);
    let doctor = fixture(2,18,46371980006,3,30.);
    let mut base = plan(&[marth.clone(),doctor]).unwrap().0;
    base["mechanics"] = json!({"global":{"early_cancel":true},"fighters":{}});
    let mut live = live_rules();
    assert_eq!(preview(&base,&live).unwrap(),base);
    let mut row = marth["rules"][H][0].clone();
    row["costume_slots"] = json!([2]);
    row["overrides"] = json!({"damage":40});
    live[H] = json!([row]);
    let result = preview(&base,&live).unwrap();
    let rows = result[H].as_array().unwrap();
    let changed = rows.last().unwrap();
    assert_eq!(changed["overrides"],json!({"damage":40,"size":5}));
    assert_eq!(changed["costume_slots"],json!([2]));
    assert!(rows.iter().any(|r| r["fighter_kind"] == 18 && r["overrides"]["damage"] == 30.));
    assert!(rows.iter().any(|r| r["fighter_kind"] == 21 && r["hitbox_id"] == 0
        && r["costume_slots"] == json!([0,1,3,4,5,6,7]) && r["overrides"]["damage"] == 20.));
    live[H] = json!([]);
    assert_eq!(preview(&base,&live).unwrap(),base);
}

#[test]
fn replacement_is_explicit_and_never_mutates_registry() {
    let mut registry = Registry::default();
    let a = fixture(1,21,41277334910,4,20.);
    let b = fixture(2,18,46371980006,3,30.);
    for m in [&a,&b] { registry.insert(m.clone(),m.to_string().len()).unwrap(); }
    let base = registry.plan().unwrap().0;
    assert_eq!(registry.without(a["id"].as_str().unwrap()).unwrap(),b["rules"]);
    assert!(registry.without("other").is_err());
    assert_eq!(registry.plan().unwrap().0,base);
}

#[test]
fn late_or_replayed_live_generations_are_ignored() {
    let mut session = compose::Session::default();
    let frame = |client,generation| json!({"client":client,"generation":generation});
    assert_eq!(session.accept(1,&frame(1,2)),Ok(2));
    assert!(session.accept(1,&frame(1,2)).is_err());
    assert!(session.accept(1,&frame(1,1)).is_err());
    assert!(session.accept(0,&frame(1,3)).is_err());
    assert!(session.accept(2,&frame(1,4)).is_err());
    assert_eq!(session.accept(2,&frame(2,1)),Ok(1));
}

#[test]
fn live_refuses_partial_or_over_capacity_snapshots() {
    let mut live = live_rules();
    for family in compose::FAMILIES {
        let mut partial = live.clone();
        partial.as_object_mut().unwrap().remove(family);
        assert!(preview(&compose::empty(),&partial).is_err());
    }
    let base = fixture(1,21,41277334910,1,20.)["rules"].clone();
    live[H] = base[H].clone();
    live[H][0]["frame_end"] = json!(8);
    assert!(preview(&base,&live).is_err());
    live[H] = json!([]);
    live[C] = json!(vec![json!({"costume_slots":[0]});512]);
    assert!(preview(&base,&live).is_ok());
    live[C].as_array_mut().unwrap().push(json!({}));
    assert!(preview(&base,&live).is_err());
}

#[test]
#[ignore = "requires the private #58 test pack"]
fn live_replay_58() {
    let dir = std::path::PathBuf::from(std::env::var_os("VISIONARY_LOT_58").unwrap());
    let packages = ["A_Marth","B_Dr_Mario","C_Ganon_test"].map(|folder| {
        serde_json::from_slice::<Value>(&std::fs::read(dir.join(folder).join("runtime_rules.json")).unwrap()).unwrap()
    });
    let mut registry = Registry::default();
    for package in &packages { registry.insert(package.clone(),package.to_string().len()).unwrap(); }
    let base = permutations(packages.clone()).0;
    assert_eq!(base[H].as_array().unwrap().len(),157);
    assert_eq!(base[C].as_array().unwrap().len(),5);
    let mut live = live_rules();
    let mut hit = packages[0]["rules"][H][0].clone();
    hit["overrides"] = json!({"damage":40.});
    live[H] = json!([hit]);
    let changed = preview(&base,&live).unwrap();
    let hits = changed[H].as_array().unwrap();
    assert_eq!(hits.len(),157);
    assert_eq!(hits.last().unwrap()["overrides"]["damage"],40.);
    assert_eq!(hits.last().unwrap()["overrides"]["hitlag"],packages[0]["rules"][H][0]["overrides"]["hitlag"]);
    for kind in [18,24] {
        let rows = |v:&Value| v[H].as_array().unwrap().iter().filter(|r| r["fighter_kind"] == kind).cloned().collect::<Vec<_>>();
        assert_eq!(rows(&changed),rows(&base));
    }
    let without = registry.without(packages[0]["id"].as_str().unwrap()).unwrap();
    assert!(!without[H].as_array().unwrap().iter().any(|r| r["fighter_kind"] == 21));
    assert_eq!(preview(&base,&live_rules()).unwrap(),base);
    assert_eq!(registry.plan().unwrap().0,base);

    let cape = base[H].as_array().unwrap().iter().find(|r| r["fighter_kind"] == 18
        && r["motion"] == 56559821323u64 && r["category"].is_null() && r["hitbox_id"] == 0).unwrap();
    let mut edit = cape.clone();
    edit["costume_slots"] = json!([0]);
    edit["overrides"] = json!({"damage":9.});
    live[H] = json!([edit]);
    let changed = preview(&base, &live).unwrap();
    let hits = changed[H].as_array().unwrap();
    assert_eq!(hits.len(), 158);
    for row in base[H].as_array().unwrap() {
        if row != cape { assert!(hits.contains(row), "lost {row}"); }
    }
    let mut rest = cape.clone();
    rest["costume_slots"] = json!([1,2,3,4,5,6,7]);
    assert!(hits.contains(&rest));
    edit["overrides"] = cape["overrides"].clone();
    edit["overrides"]["damage"] = json!(9.);
    assert!(hits.contains(&edit));
    assert_eq!(preview(&base, &live_rules()).unwrap(), base);
}

#[test]
fn explicit_native_masks_only_one_field_until_cleared() {
    let mut base = fixture(1,21,41277334910,1,20.)["rules"].clone();
    base[H][0]["overrides"]["hitlag"] = json!(1.7);
    let mut live = live_rules();
    live[H] = base[H].clone();
    live[H][0]["overrides"] = json!({"damage":null});
    let (combined, masks) = compose::preview_report(&base,&live,&live_rules()["wavedash_mechanics"]).unwrap();
    assert_eq!(combined[H][0]["overrides"],json!({"hitlag":1.7}));
    assert_eq!(masks.len(),1);
    assert!(masks[0].contains("damage") && masks[0].contains("native") && !masks[0].contains("hitlag"));
    live[H] = json!([]);
    assert_eq!(preview(&base,&live).unwrap()[H],base[H]);
}

fn doctor_side_b() -> Value {
    // Same relationships as the aerial cape: two native IDs and a timed addition.
    let mut doctor = fixture(1, 18, 56559821323, 2, 7.);
    let common = json!({"fighter_kind":18,"motion":56559821323u64,"costume_slots":[0,1]});
    let hits = doctor["rules"][H].as_array_mut().unwrap();
    for mut row in [
        json!({"inject":{"frame":13,"command":"ATTACK","args":[{"t":"i","v":2}]}}),
        json!({"category":37,"hitbox_id":2,"frame_start":12.5,"frame_end":16.5}),
        json!({"category":37,"hitbox_id":2,"inject":{"frame":17,"command":"ATTACK_CLEAR_ID"}}),
        json!({"category":43,"hitbox_id":2,"func":"ATTACK_INJECTED","overrides":{"atk_mod_value":1.0}}),
        json!({"category":44,"hitbox_id":2,"func":"ATTACK_INJECTED","overrides":{"atk_mod_value":5.0}}),
    ] {
        row.as_object_mut().unwrap().extend(common.as_object().unwrap().clone());
        hits.push(row);
    }
    doctor
}

#[test]
fn cape_native_edit_preserves_the_added_hit_and_its_modifiers() {
    let doctor = doctor_side_b();
    let mut other = fixture(2, 18, 56559821323, 1, 40.);
    other["rules"][H][0]["costume_slots"] = json!([0]);
    let mut live = live_rules();
    live[H] = other["rules"][H].clone();
    let changed = preview(&doctor["rules"], &live).unwrap();
    let (merged, _) = permutations([doctor.clone(), other, fixture(3, 21, 123, 1, 10.)]);
    for result in [changed, merged] {
        let hits = result[H].as_array().unwrap();
        for row in &doctor["rules"][H].as_array().unwrap()[1..] {
            assert!(hits.contains(row), "lost {row}");
        }
    }
}

#[test]
fn disputed_injection_is_suspended_as_a_unit_only_on_shared_costumes() {
    let doctor = doctor_side_b();
    let mut other = fixture(2, 18, 56559821323, 1, 40.);
    other["rules"][H][0]["costume_slots"] = json!([0]);
    other["rules"][H][0]["hitbox_id"] = json!(2);
    let unrelated = fixture(3, 21, 123, 1, 10.);
    let (out, notes) = permutations([doctor.clone(), other, unrelated.clone()]);
    assert!(!notes.is_empty());
    let hits = out[H].as_array().unwrap();
    assert!(hits.contains(&unrelated["rules"][H][0]));
    assert_eq!(hits.len(), 8);
    for row in &doctor["rules"][H].as_array().unwrap()[2..] {
        let mut kept = row.clone();
        kept["costume_slots"] = json!([1]);
        assert!(hits.contains(&kept), "expected {kept}");
    }
}

#[test]
fn independent_mechanics_survive_conflicting_traction() {
    let mut a = fixture(1, 21, 123, 1, 20.);
    let mut b = fixture(2, 18, 123, 1, 20.);
    let mut c = fixture(3, 24, 123, 1, 20.);
    a["rules"]["mechanics"] = json!({"global":{"edge_cancel":true,"traction_percent":50},
        "fighters":{"18":{"edge_cancel":false}}});
    b["rules"]["mechanics"] = json!({"global":{"early_cancel":true,"edge_cancel":false,
        "traction_percent":75},"ledge_hogging":true});
    c["rules"]["mechanics"] = json!({"global":{"traction_percent":50}});
    let (out, notes) = permutations([a,b,c]);
    let m = &out["mechanics"];
    assert_eq!(m["global"]["traction_percent"],100);
    assert_eq!(m["global"]["edge_cancel"],true);
    assert_eq!(m["global"]["early_cancel"],true);
    assert_eq!(m["ledge_hogging"],true);
    assert_eq!(m["fighters"]["18"]["edge_cancel"],false);
    assert_eq!(notes.len(),1);
}

#[test]
fn explicit_global_reset_keeps_other_settings_and_fighter_overrides() {
    let base = json!({"ledge_hogging":true,"global":{"edge_cancel":true,"traction_percent":50},
        "fighters":{"18":{"traction_percent":65}}});
    let defaults = json!({"global":{"edge_cancel":false,"traction_percent":100}});
    let mut m = base.clone();
    compose::reset_globals(&mut m, &defaults, &json!(["ledge_hogging","traction_percent"])).unwrap();
    assert!(m.get("ledge_hogging").is_none());
    assert_eq!(m["global"]["traction_percent"],100);
    assert_eq!(m["global"]["edge_cancel"],true);
    assert_eq!(m["fighters"],base["fighters"]);
    assert!(compose::reset_globals(&mut m, &defaults, &json!(["unknown"])).is_err());
}

#[test]
fn hybrids_reject_partial_smashline_groups() {
    let mut a = fixture(1,21,123,1,1.);
    let mut b = fixture(2,18,123,1,2.);
    let mut c = fixture(3,24,123,1,3.);
    for (m, agent, slots) in [(&mut a,21,json!([0,1])),
        (&mut b,21,json!([2])), (&mut c,18,json!([0]))] {
        m["scripts"] = json!("compiled");
        m["script_groups"] = json!([{"agent":agent,"slots":slots,"scripts":[100]}]);
    }
    let (out, notes) = permutations([a.clone(), b.clone(), c.clone()]);
    assert!(notes.is_empty());
    assert_eq!(out[H].as_array().unwrap().len(),3);
    b["script_groups"][0]["slots"] = json!([1,2]);
    let (out, notes) = permutations([a.clone(), b.clone(), c.clone()]);
    assert_eq!(out,c["rules"]);
    assert_eq!(notes.len(),2);
    b["script_groups"][0]["slots"] = json!([1,1]);
    assert!(plan(&[a,b]).is_err());
}

#[test]
fn live_alone_can_apply_and_remove_a_full_sequence() {
    let empty = compose::empty();
    let mut live = live_rules();
    live[H] = doctor_side_b()["rules"][H].clone();
    assert_eq!(preview(&empty, &live).unwrap()[H], live[H]);
    assert_eq!(preview(&empty, &live_rules()).unwrap()[H], json!([]));
}

#[test]
fn native_modifiers_are_scoped_by_id_and_suppressed_hits_refuse_field_edits() {
    let mut a = fixture(1,18,123,1,7.);
    let mut b = fixture(2,18,123,1,8.);
    let mut live = live_rules();
    live[H] = b["rules"][H].clone();
    a["rules"][H][0]["suppress"] = json!(true);
    assert!(preview(&a["rules"], &live).is_err());
    for (m,id) in [(&mut a,0),(&mut b,1)] {
        m["rules"][H] = json!([{"fighter_kind":18,"motion":123,"costume_slots":[0],
            "category":43,"hitbox_id":id,"overrides":{"atk_mod_value":1.2}}]);
    }
    live[H] = b["rules"][H].clone();
    let changed = preview(&a["rules"], &live).unwrap();
    let (merged,notes) = plan(&[a,b]).unwrap();
    assert!(notes.is_empty());
    assert_eq!(merged[H].as_array().unwrap().len(),2);
    assert_eq!(changed[H],merged[H]);
}

#[test]
fn disputed_script_revisions_reserve_all_their_costumes_in_any_order() {
    let mut first = fixture(1,21,123,1,7.);
    first["scripts"] = json!("first");
    first["script_groups"] = json!([{"agent":21,"slots":[0],"scripts":[100]}]);
    let mut second = first.clone();
    second["scripts"] = json!("second");
    second["script_groups"][0]["slots"] = json!([1]);
    let mut competitor = fixture(2,21,124,1,8.);
    competitor["scripts"] = json!("other");
    competitor["script_groups"] = second["script_groups"].clone();
    let independent = fixture(3,18,125,1,9.);
    for pair in [[first.clone(),second.clone()],[second,first]] {
        let (out,_) = plan(&[pair[0].clone(),competitor.clone(),pair[1].clone(),independent.clone()]).unwrap();
        assert_eq!(out,independent["rules"]);
    }
}

#[test]
fn separate_effect_windows_and_recovery_motions_survive_on_the_same_costume() {
    let effects = "spawn_rules_scoped";
    let recovery = "recovery_rules_scoped";
    let mut a = package(1, compose::empty());
    let mut b = package(2, compose::empty());
    for (m, motion, frame) in [(&mut a,123,3.), (&mut b,456,9.)] {
        m["rules"][effects] = json!([{"fighter_kind":18,"motion":123,"eff_hash":125,"costume_slots":[0],
            "frame_start":frame-0.5,"frame_end":frame+0.5,"rate":1.5}]);
        m["rules"][recovery] = json!([{"fighter_kind":18,"motions":[motion],"costume_slots":[0],
            "status":-1,"expected":"normal","freefall":"add","trigger":{"manual_frame":12},"reuse":null}]);
    }
    let mut live = live_rules();
    let c = fixture(3,21,789,1,1.);
    for key in [effects,recovery] { live[key] = b["rules"][key].clone(); }
    let changed = preview(&a["rules"], &live).unwrap();
    let (merged,notes) = permutations([a.clone(), b.clone(), c.clone()]);
    assert!(notes.is_empty());
    for key in [effects,recovery] {
        assert_eq!(merged[key].as_array().unwrap().len(),2);
        assert_eq!(changed[key],merged[key]);
    }

    // A manual rule owns the motion across statuses. Touching windows share a frame.
    b["rules"][recovery][0]["motions"] = json!([123]);
    b["rules"][recovery][0]["status"] = json!(54);
    b["rules"][recovery][0]["trigger"] = json!("natural_end");
    b["rules"][effects][0]["frame_start"] = json!(3.5);
    b["rules"][effects][0]["frame_end"] = json!(4.5);
    for key in [effects,recovery] { live[key] = b["rules"][key].clone(); }
    let changed = preview(&a["rules"], &live).unwrap();
    let (merged,notes) = permutations([a,b,c]);
    assert_eq!(notes.len(),4);
    for key in [effects,recovery] {
        assert_eq!(merged[key],json!([]));
        assert_eq!(changed[key],live[key]);
    }
}

#[test]
fn same_costume_group_can_install_different_scripts_but_not_the_same_one() {
    // Dr. Mario's down air and aerial cape both use c00-c07.
    let mut a = fixture(1,18,123,1,7.);
    let mut b = fixture(2,18,456,1,8.);
    let c = fixture(3,21,789,1,9.);
    for (m,script) in [(&mut a,100),(&mut b,200)] {
        m["scripts"] = json!("compiled");
        m["script_groups"] = json!([{"agent":18,"slots":[0,1,2,3,4,5,6,7],"scripts":[script]}]);
    }
    let (out,notes) = permutations([a.clone(), b.clone(), c.clone()]);
    assert!(notes.is_empty());
    assert_eq!(out[H].as_array().unwrap().len(),3);
    b["script_groups"][0]["scripts"] = json!([100,200]);
    assert_eq!(permutations([a.clone(),b.clone(),c.clone()]).0,c["rules"]);
    b["script_groups"][0]["scripts"] = json!([200]);
    b["script_groups"][0]["slots"] = json!([0,1]);
    assert_eq!(permutations([a,b,c.clone()]).0,c["rules"]);
}

#[test]
fn disconnect_restores_traits_and_hits_across_frame_threads() {
    fn rules(damage: u8, speed: u8) -> live_state::Families {
        let mut families = live_state::Families::default();
        families[1] = vec![damage];
        families[7] = vec![speed];
        families
    }

    let base = rules(6, 10);
    let install = |next| {
        let mut writes = [false; 8];
        live_state::install(&base, next, |changed| {
            writes = changed;
            Ok(())
        }).unwrap();
        writes
    };

    let mut hits = [false; 8];
    hits[1] = true;
    let mut traits = [false; 8];
    traits[7] = true;

    assert_eq!(install(Some(rules(20, 10))), hits);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            assert_eq!(install(Some(rules(20, 2))), traits);
            assert_eq!(install(Some(rules(20, 10))), traits);
            assert_eq!(install(Some(rules(20, 2))), traits);
        }).join().unwrap();
    });
    let mut both = hits;
    both[7] = true;
    // T05: a failed restoration must not advance the installed snapshot.
    let failed = live_state::install(&base, None, |changed| {
        assert_eq!(changed, both);
        Err("restore failed")
    });
    assert_eq!(failed, Err("restore failed"));
    assert_eq!(install(Some(rules(20, 2))), [false; 8]);
    assert_eq!(install(None), both);
    assert_eq!(install(Some(base.clone())), [false; 8]);
    assert_eq!(install(None), [false; 8]);
}

#[test]
fn shared_cancel_does_not_remove_siblings_or_disjoint_windows() {
    let a = package(1, compose::empty());
    let cancel = |target: &str, start, end| json!({"fighter":"zelda","motion":123,
        "costume_slots":[0,1],"enabled":true,"condition":"anytime","target":target,
        "start_frame":start,"end_frame":end,"sync_combo":false});
    let mut group = a;
    group["rules"][C] = json!([cancel("grab",4,10),cancel("jump",4,10)]);
    let mut b = package(2, compose::empty());
    b["rules"][C] = json!([cancel("grab",4,10),cancel("input",11,15)]);
    let (merged, warnings) = permutations([group.clone(), b.clone(), fixture(3,18,123,1,1.)]);
    assert!(warnings.is_empty());
    assert_eq!(merged[C].as_array().unwrap().len(),3);
    let mut live = live_rules();
    live[C] = b["rules"][C].clone();
    assert_eq!(preview(&group["rules"], &live).unwrap()[C].as_array().unwrap().len(),3);
    b["rules"][C] = json!([cancel("input",10,15)]);
    assert_eq!(plan(&[group.clone(), b.clone()]).unwrap().0[C],json!([]));
    b["rules"][C][0]["start_frame"] = json!(12);
    b["rules"][C][0]["sync_combo"] = json!(true);
    assert_eq!(plan(&[group, b]).unwrap().0[C],json!([]));
}

#[test]
fn a_field_edit_preserves_other_attack_phases_and_a_native_lifetime() {
    let mut a = fixture(1,24,123,0,0.);
    let phase = |frame,damage| json!({"fighter_kind":24,"motion":123,"hitbox_id":0,
        "costume_slots":[0],"frame_start":frame,"frame_end":frame,"func":"ATTACK",
        "overrides":{"source_attack":[damage,70,85,0,50],"damage":damage}});
    let mut b = fixture(2,24,123,0,0.);
    let mut change = phase(9,12);
    change["overrides"].as_object_mut().unwrap().remove("damage");
    change["overrides"]["size"] = json!(6);
    b["rules"][H] = json!([change]);
    let other = phase(12,9);
    a["rules"][H] = json!([phase(9,12),other]);
    for lifetime in [false,true] {
        if lifetime {
            a["rules"][H].as_array_mut().unwrap().extend([
                json!({"category":37,"fighter_kind":24,"motion":123,"hitbox_id":0,
                    "costume_slots":[0],"frame_start":18.5,"frame_end":20.5}),
                json!({"category":37,"fighter_kind":24,"motion":123,"hitbox_id":0,
                    "costume_slots":[0],"inject":{"command":"ATTACK_CLEAR_ID","frame":21}})
            ]);
        }
        let (out, warnings) = plan(&[a.clone(), b.clone()]).unwrap();
        assert!(warnings.is_empty());
        let rows = out[H].as_array().unwrap();
        assert_eq!(rows.len(), if lifetime {4} else {2});
        assert!(rows.contains(&other));
        assert!(rows.iter().any(|r| r["overrides"]["size"]==6 && r["overrides"]["damage"]==12));
    }
}

#[test]
fn equivalent_recovery_and_native_hitlag_apply_once() {
    let mut a = package(1,compose::empty());
    a["rules"][H] = json!([{"fighter_kind":17,"motion":123,"category":43,"costume_slots":[0,1],
        "hitbox_id":3,"frame_start":32.5,"frame_end":33.5,"overrides":{"atk_mod_value":0.0}}]);
    a["rules"]["recovery_rules_scoped"] = json!([{"fighter_kind":6,"motions":[456],
        "costume_slots":[0,1],"status":509,"trigger":"forced_descent","freefall":{"limit":20}}]);
    let b = package(2,a["rules"].clone());
    let (out, notes) = plan(&[a.clone(),b]).unwrap();
    assert!(notes.is_empty());
    assert_eq!(out,a["rules"]);
}

#[test]
fn priority_is_scoped_to_the_property_and_invalidates_only_if_it_changes() {
    let a = fixture(1,21,123,1,7.);
    let mut b = fixture(2,21,123,1,9.);
    b["rules"][H][0]["costume_slots"] = json!([2]);
    let build = |b: &Value| {
        let mut registry = Registry::default();
        for m in [b, &a] { registry.insert(m.clone(),500).unwrap(); }
        registry
    };
    let (_,_,choices) = build(&b).plan_report().unwrap();
    assert_eq!(choices.len(),1);
    let winner = b["id"].as_str().unwrap().to_owned();
    let mut priorities = compose::priorities::Priorities::new();
    priorities.insert(choices[0].key.clone(),winner.clone());
    b["rules"][H][0]["overrides"]["size"] = json!(8.);
    let mut registry = build(&b);
    registry.priorities = priorities.clone();
    let (active,_,choices) = registry.plan_report().unwrap();
    assert_eq!(choices[0].applied.as_deref(),Some(winner.as_str()));
    assert!(active[H].as_array().unwrap().iter().any(|r| r["costume_slots"] == json!([2])
        && r["overrides"] == json!({"size":8.,"damage":9.})));
    assert_eq!(registry.without(&winner).unwrap(),a["rules"]);
    b["rules"][H][0]["overrides"]["damage"] = json!(11.);
    let mut changed = build(&b);
    changed.priorities = priorities;
    let (active,_,choices) = changed.plan_report().unwrap();
    assert!(choices[0].applied.is_none());
    assert!(active[H].as_array().unwrap().iter().any(|r| r["costume_slots"] == json!([2])
        && r["overrides"] == json!({"size":8.})));
}

#[test]
fn scripted_fighters_are_isolated_only_with_complete_ownership() {
    let mut a = fixture(1,18,123,1,7.);
    let mut b = fixture(2,18,123,1,8.);
    for m in [&mut a,&mut b] {
        m["scripts"] = json!("compiled");
        m["script_groups"] = json!([{"agent":91,"slots":[0],"scripts":[100]}]);
        m["script_fighters"] = json!({"91":[18,"mariod"]});
    }
    let other = fixture(4,21,321,1,6.);
    a["rules"][H].as_array_mut().unwrap().push(other["rules"][H][0].clone());
    a["rules"][C] = json!([{"fighter":"mariod","motion":123},{"fighter":"marth","motion":321}]);
    let c = fixture(3,24,789,1,9.);
    let (out,notes) = permutations([a.clone(),b.clone(),c]);
    assert_eq!(notes.len(),2);
    assert_eq!(out[H].as_array().unwrap().len(),2);
    assert!(out[H].as_array().unwrap().contains(&other["rules"][H][0]));
    assert_eq!(out[C], json!([{"fighter":"marth","motion":321}]));
    let mut registry = Registry::default();
    for m in [&a,&b] { registry.insert(m.clone(),500).unwrap(); }
    assert!(registry.replaceable().is_empty());
    assert!(registry.ids().all(|id| !registry.scripts_enabled(id)));
    a["script_fighters"] = json!({"92":[18,"mariod"]});
    assert!(plan(&[a,b]).is_err());
}

#[path = "nro3/coexistence.rs"]
mod coexistence;

#[allow(dead_code)]
#[path = "../plugins/slight_replica/src/standalone_probe/validation/ledger.rs"]
mod validation_ledger;

#[allow(dead_code)]
#[path = "../plugins/slight_replica/src/standalone_probe/validation/inbox.rs"]
mod validation_inbox;

#[test]
fn work_on_flag_has_one_owner() {
    // Skyline must never try to relocate a second hook over the first one's branch.
    let hitbox = include_str!("../plugins/slight_replica/src/slight/hitbox_viewer/mod.rs");
    let wavedash = include_str!("../plugins/slight_replica/src/slight/wavedash_edge.rs");
    let targets = [hitbox, wavedash].iter().flat_map(|src| src.lines())
        .filter(|s| !s.trim_start().starts_with("//"))
        .filter(|s| s.contains("WorkModule::on_flag") && !s.contains('"')).count();
    assert_eq!(targets, 1, "duplicate WorkModule::on_flag target");
    assert_eq!(hitbox.matches("skyline::install_hooks!(hook_work_module_on_flag)").count(), 1);
    let entry = include_str!("../plugins/slight_replica/src/lib.rs");
    assert_eq!(entry.matches("hitbox_viewer::install_on_flag()").count(), 1);
}

#[test]
fn work_on_flag_only_notifies_after_the_effective_write() {
    use std::cell::RefCell;
    for edits in [false, true] {
        for landing in [false, true] {
            let hook = work_flags::OnFlag { edits, landing };
            assert_eq!(hook.enabled(), edits || landing);
            if !hook.enabled() { continue; }
            for change in [Some(7), Some(11), None] {
                let calls = RefCell::new(Vec::new());
                hook.apply(7,
                    |id| { calls.borrow_mut().push(("edit", id)); change },
                    |id| calls.borrow_mut().push(("native", id)),
                    |id| calls.borrow_mut().push(("landing", id)),
                );
                let mut expected = Vec::new();
                if edits { expected.push(("edit", 7)); }
                if let Some(actual) = if edits { change } else { Some(7) } {
                    expected.push(("native", actual));
                    if landing { expected.push(("landing", actual)); }
                }
                assert_eq!(calls.into_inner(), expected, "edits={edits} landing={landing} change={change:?}");
            }
        }
    }
}

#[path = "../plugins/slight_replica/src/standalone_probe/attack_window.rs"]
mod attack_window;

#[test]
fn variant_site_compares_native_float_values() {
    let row = |damage: Value| json!({"func":"ATTACK_VARIANT","frame_start":8,"frame_end":9,
        "overrides":{"source_attack":[damage,50,70,0,30]}});
    let a = row(json!(9.775));
    let b = row(json!(9.774999618530273));
    let c = row(json!(8.5));
    let pack = |id, mut rule: Value| {
        let mut p = fixture(id, 50, 123, 1, 21.);
        let original = &mut p["rules"][H][0];
        original.as_object_mut().unwrap().append(rule.as_object_mut().unwrap());
        original["costume_slots"] = json!([0]);
        original["overrides"]["damage"] = json!(20 + id);
        p
    };
    let (distinct, notes) = plan(&[pack(1, a.clone()), pack(2, c)]).unwrap();
    assert!(notes.is_empty());
    assert_eq!(distinct[H].as_array().unwrap().len(), 2);
    let mut same = pack(2, b.clone());
    same["rules"][H][0]["overrides"]["damage"] = json!(21);
    let (merged, notes) = plan(&[pack(1, a.clone()), same]).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(merged[H].as_array().unwrap().len(), 1);
    assert_eq!(merged[H][0]["overrides"]["source_attack"].as_array().unwrap().len(), 5);
    let (duplicate, notes) = plan(&[pack(1, a), pack(2, b)]).unwrap();
    assert!(!notes.is_empty());
    assert!(duplicate[H].as_array().unwrap().len() < 2);
}
