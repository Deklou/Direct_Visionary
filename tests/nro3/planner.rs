//! Cross-package observations. Keep known failures explicit until each fix
//! replaces its characterization with the intended invariant.
use super::*;
#[path = "../../plugins/slight_replica/src/standalone_probe/live/window.rs"]
mod measurement_window;
#[path = "../../plugins/slight_replica/src/slight/hitbox_viewer/native_state.rs"]
mod native_state;
#[path = "../../plugins/slight_replica/src/slight/walk_speed.rs"]
mod walk_speed;
#[path = "session.rs"]
mod session;

#[test]
fn t04_disjoint_sites_survive_all_three_paths() {
    for (category, func, first) in [
        (8, "PLAY_SE", 101),
        (3, "HIT_NODE", 101),
        (32, "WorkModule::on_flag", 1),
        (29, "MotionModule::set_rate", 33),
    ] {
        let row = |id: u64, start: f64| {
            let fields = match category {
                8 => json!({"sound_hashes":[1234+id]}),
                3 => json!({"hit_status":2}),
                29 => json!({"motion_module_rate":1.5}),
                _ => json!({"work_flag":id+10}),
            };
            json!({"category":category,"fighter_kind":1,"motion":123,"hitbox_id":id,
                "costume_slots":[0],"frame_start":start,"frame_end":start+0.5,
                "suppress":false,"func":func,"overrides":fields})
        };
        let a = row(first, 1.);
        let b = row(first + 1, 15.);
        let mut both = compose::empty();
        both[H] = json!([a, b]);
        let one = plan(&[package(1, both.clone())]).unwrap();
        assert_eq!(one.0[H], both[H]);
        let mut base = compose::empty();
        base[H] = json!([a]);
        let mut second = compose::empty();
        second[H] = json!([b]);
        let other = fixture(3, 2, 123, 1, 7.);
        let (split, notes) =
            permutations([package(1, base.clone()), package(2, second), other.clone()]);
        let expected = json!([a, b, other["rules"][H][0]]);
        assert!(notes.is_empty(), "{func}: {notes:?}");
        assert_eq!(split[H], expected, "{func}");
        let mut live = live_rules();
        live[H] = json!([b, other["rules"][H][0]]);
        let (out, masks) =
            compose::preview_report(&base, &live, &live["wavedash_mechanics"]).unwrap();
        assert_eq!(out[H], expected, "{func}");
        assert!(masks.is_empty());
        assert_eq!(preview(&base, &live_rules()).unwrap()[H], base[H]);

        // Touching closed windows, unknown payloads and coupled operations remain linked.
        let mut touching = b.clone();
        touching["frame_start"] = json!(1.5);
        touching["frame_end"] = json!(2.);
        let mut unknown = b.clone();
        unknown["overrides"]["unknown"] = json!(0);
        let mut linked = b.clone();
        match category {
            8 => {
                linked["func"] = json!("STOP_SE");
                linked["suppress"] = json!(true);
                linked.as_object_mut().unwrap().remove("overrides");
            }
            3 => {
                linked["func"] = json!("WHOLE_HIT");
                linked["hitbox_id"] = json!(u64::MAX - 1);
            }
            32 => linked["func"] = json!("WorkModule::off_flag"),
            _ => linked["inject"] = json!({"frame":15.}),
        }
        for conflict in [touching, unknown, linked.clone()] {
            let mut other_rules = compose::empty();
            other_rules[H] = json!([conflict]);
            let (out, notes) = permutations([
                package(1, base.clone()),
                package(2, other_rules),
                other.clone(),
            ]);
            assert_eq!(out[H], other["rules"][H]);
            assert!(!notes.is_empty());
            live[H] = json!([conflict]);
            assert_eq!(preview(&base, &live).unwrap()[H], live[H]);
        }
        // Coupling on c00 must not consume c01 or leave the partner on c00.
        let mut a = a.clone();
        a["costume_slots"] = json!([0, 1]);
        base[H] = json!([a, linked]);
        let mut b = b.clone();
        b["costume_slots"] = json!([0, 1]);
        live[H] = json!([b]);
        let mut c01 = a;
        c01["costume_slots"] = json!([1]);
        assert_eq!(preview(&base, &live).unwrap()[H], json!([c01, b]));
        let mut second = compose::empty();
        second[H] = json!([b]);
        b["costume_slots"] = json!([1]);
        let (out, _) = permutations([package(1, base), package(2, second), other.clone()]);
        assert_eq!(out[H], json!([c01, b, other["rules"][H][0]]));
    }
}

#[test]
fn t08_independent_rows_reversed_under_the_same_id() {
    let mut a = fixture(1, 1, 123, 1, 5.);
    let template = a["rules"][H][0].clone();
    a["rules"][H] = Value::Array(
        (100..132)
            .map(|motion| {
                let mut row = template.clone();
                row["motion"] = json!(motion);
                row
            })
            .collect(),
    );
    let mut b = a.clone();
    b["rules"][H].as_array_mut().unwrap().reverse();
    assert_eq!(
        plan(&[a.clone(), a.clone()]).unwrap().0[H]
            .as_array()
            .unwrap()
            .len(),
        32
    );
    let other = fixture(3, 2, 123, 1, 7.);
    let (out, notes) = permutations([a, b, other.clone()]);
    assert_eq!(out[H].as_array().unwrap().len(), 33);
    assert!(notes.is_empty());
}

#[test]
fn t08_equivalent_f32_hitlag_survives_on_all_slots() {
    let mut a = fixture(1, 1, 123, 1, 5.);
    let mut b = fixture(2, 1, 123, 1, 5.);
    a["rules"][H][0]["overrides"] = json!({"hitlag":0.7});
    b["rules"][H][0]["overrides"] = json!({"hitlag":0.7f32});
    let value = |p: &Value| p["rules"][H][0]["overrides"]["hitlag"].as_f64().unwrap();
    assert_ne!(value(&a), value(&b));
    assert_eq!(value(&a) as f32, value(&b) as f32);
    let other = fixture(3, 2, 123, 1, 7.);
    let mut revision = b.clone();
    revision["id"] = a["id"].clone();
    let (duplicate, warnings) = permutations([a.clone(), revision, other.clone()]);
    assert!(warnings.is_empty());
    assert_eq!(duplicate[H].as_array().unwrap().len(), 2);

    let mut live = live_rules();
    live[H] = b["rules"][H].clone();
    let (_, masks) =
        compose::preview_report(&a["rules"], &live, &live["wavedash_mechanics"]).unwrap();
    assert!(masks.is_empty());
    let (merged, notes) = permutations([a, b, other.clone()]);
    assert!(notes.is_empty());
    let rows = merged[H].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    assert!(rows.contains(&other["rules"][H][0]));
    assert!(rows
        .iter()
        .filter(|r| r["fighter_kind"] == 1)
        .all(|r| r["overrides"]["hitlag"].as_f64().unwrap() as f32 == 0.7f32));
}

#[test]
fn t09_combined_cancel_limit_is_atomic_and_recoverable() {
    let cancel = |motion: u64| {
        json!({"fighter":"mario","motion":motion,"costume_slots":[0],
        "enabled":true,"condition":"anytime","target":"jump","start_frame":4,"end_frame":10,"sync_combo":false})
    };
    let mut base = fixture(1, 2, 123, 1, 7.);
    base["rules"][C] = json!([cancel(1)]);
    let mut live = live_rules();
    for count in [510, 511, 512, 513, 511] {
        let mut extra = compose::empty();
        extra[C] = Value::Array((2..count + 2).map(cancel).collect());
        live[C] = extra[C].clone();
        let other = package(2, extra);
        let forward = plan(&[base.clone(), other.clone()]);
        let reverse = plan(&[other, base.clone()]);
        assert_eq!(forward, reverse);
        let overlay = preview(&base["rules"], &live);
        if count <= 511 {
            for out in [forward.unwrap().0, overlay.unwrap()] {
                assert_eq!(out[C].as_array().unwrap().len(), count as usize + 1);
                assert_eq!(out[H], base["rules"][H]);
                assert!(out[C].as_array().unwrap().contains(&cancel(1)));
            }
        } else {
            let standalone = if count == 512 { "combined" } else { "project" };
            let shared = if count == 512 { "combined" } else { "Live" };
            assert_eq!(
                forward.unwrap_err(),
                format!("{standalone} limit exceeded: {C}")
            );
            assert_eq!(
                overlay.unwrap_err(),
                format!("{shared} limit exceeded: {C}")
            );
        }
    }
}

#[test]
fn t08_overlapping_costumes_only_dispute_the_shared_field() {
    // All nonempty subsets of four slots, with equal or independent field names.
    let slots = |mask: u8| (0..4).filter(|i| mask & (1 << i) != 0).collect::<Vec<_>>();
    let other = fixture(3, 2, 123, 1, 7.)["rules"][H][0].clone();
    for left in 1..16 {
        for right in 1..16 {
            for field in ["damage", "size"] {
                let mut a = fixture(1, 1, 123, 1, 7.);
                let mut b = fixture(2, 1, 123, 1, 30.);
                a["rules"][H][0]["costume_slots"] = json!(slots(left));
                b["rules"][H][0]["costume_slots"] = json!(slots(right));
                b["rules"][H][0]["overrides"] = json!({field:30.});
                let mut live = live_rules();
                live[H] = json!([b["rules"][H][0], other]);
                let overlay = preview(&a["rules"], &live).unwrap();
                assert!(overlay[H].as_array().unwrap().contains(&other));
                let (merged, _) = plan(&[a.clone(), b.clone()]).unwrap();
                assert_eq!(merged, plan(&[b, a]).unwrap().0);
                for slot in 0..4 {
                    let has_left = left & (1 << slot) != 0;
                    let has_right = right & (1 << slot) != 0;
                    for (data, is_live) in [(&merged, false), (&overlay, true)] {
                        let mut matches = data[H].as_array().unwrap().iter().filter(|r| {
                            r["fighter_kind"] == 1
                                && r["costume_slots"]
                                    .as_array()
                                    .unwrap()
                                    .contains(&json!(slot))
                        });
                        let fields = matches.next().map_or(&Value::Null, |r| &r["overrides"]);
                        assert!(matches.next().is_none());
                        let damage = match (has_left, has_right && field == "damage", is_live) {
                            (true, true, false) => None,
                            (_, true, _) => Some(30.),
                            (true, false, _) => Some(7.),
                            _ => None,
                        };
                        assert_eq!(fields["damage"].as_f64(), damage);
                        assert_eq!(
                            fields["size"].as_f64(),
                            (has_right && field == "size").then_some(30.)
                        );
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires two local manifests and the corresponding Live rule captures"]
fn t01_replay_local_conflict_and_control() {
    let dir = std::path::PathBuf::from(std::env::var_os("VISIONARY_NRO3_REPLAY").unwrap());
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap()
    };
    let (a, b) = (read("a.json"), read("b.json"));
    let (conflict, control) = (read("conflict.json"), read("control.json"));
    assert_ne!(a["id"], b["id"]);
    let (base, _) = plan(&[a.clone(), b.clone()]).unwrap();
    assert!(base == plan(&[b.clone(), a.clone()]).unwrap().0);
    let error = preview(&base, &conflict).unwrap_err();
    assert!(error.starts_with("ambiguous Live ATTACK "));
    let (accepted, _, report) = partial(&base, &conflict).unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report[0]["reason"], "ambiguous");
    let other: Vec<_> = conflict[H]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| {
            !base[H]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["fighter_kind"] == row["fighter_kind"])
        })
        .collect();
    assert!(!other.is_empty());
    assert!(other
        .iter()
        .all(|row| accepted[H].as_array().unwrap().contains(*row)));
    assert!(partial(&base, &control).unwrap().2.is_empty());
    assert_eq!(
        preview(&plan(&[a]).unwrap().0, &conflict).unwrap_err(),
        error
    );
    assert!(preview(&plan(&[b]).unwrap().0, &conflict).is_ok());
    let output = preview(&base, &control).unwrap();
    let independent = control[H].as_array().unwrap().iter().filter(|row| {
        !base[H]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["fighter_kind"] == row["fighter_kind"])
    });
    assert!(independent.clone().count() > 0);
    assert!(independent
        .into_iter()
        .all(|row| output[H].as_array().unwrap().contains(row)));
}

#[test]
fn t02_only_distinct_native_rate_sites_are_independent() {
    let rate = |frame: f32, value: f32| {
        json!({
            "fighter_kind":1,"motion":123,"costume_slots":[0,1],"category":9,
            "frame_start":frame-0.5,"frame_end":(frame+0.5).next_down(),
            "suppress":false,"overrides":{"motion_rate":value}
        })
    };
    let first = rate(3., 1.5);
    let late = rate(13., 0.75);
    let mut a = compose::empty();
    a[H] = json!([first]);
    let mut b = compose::empty();
    b[H] = json!([late]);
    let witness = fixture(3, 2, 123, 1, 7.);
    let (merged, notes) = permutations([
        package(1, a.clone()),
        package(2, b.clone()),
        witness.clone(),
    ]);
    assert!(notes.is_empty());
    assert_eq!(merged[H], json!([first, late, witness["rules"][H][0]]));
    let mut live = live_rules();
    live[H] = json!([late]);
    assert_eq!(preview(&a, &live).unwrap()[H], json!([first, late]));

    // A real override masks just the first site on c00. Removing it restores both.
    let mut base = a.clone();
    base[H] = json!([first, late]);
    live[H] = json!([rate(3., 2.)]);
    live[H][0]["costume_slots"] = json!([0]);
    let out = preview(&base, &live).unwrap();
    let mut untouched = first.clone();
    untouched["costume_slots"] = json!([1]);
    assert_eq!(out[H], json!([untouched, late, live[H][0]]));
    assert_eq!(preview(&base, &live_rules()).unwrap()[H], base[H]);

    let mut wide = late.clone();
    wide["frame_end"] = json!(14.);
    let mut other_family = late.clone();
    other_family["category"] = json!(29);
    for disputed in [rate(3., 2.), wide, other_family] {
        b[H] = json!([disputed]);
        let (merged, notes) = permutations([
            package(1, a.clone()),
            package(2, b.clone()),
            witness.clone(),
        ]);
        assert_eq!(merged[H], witness["rules"][H]);
        assert!(!notes.is_empty());
    }
}

#[test]
fn t08_dependent_order_integer_keys_and_adjacent_floats_stay_distinct() {
    for field in ["hitlag", "angle", "bone"] {
        let mut a = fixture(1, 1, 123, 1, 5.);
        let mut b = fixture(2, 1, 123, 1, 5.);
        a["rules"][H][0]["overrides"] = json!({field:16777216});
        b["rules"][H][0]["overrides"] = json!({field:16777217});
        if field == "hitlag" {
            a["rules"][H][0]["overrides"] = json!({"hitlag":0.7f32});
            b["rules"][H][0]["overrides"] = json!({"hitlag":f32::from_bits(0.7f32.to_bits()+1)});
        }
        let other = fixture(3, 2, 123, 1, 7.);
        assert_eq!(permutations([a, b, other.clone()]).0[H], other["rules"][H]);
    }
    for a in [fixture(1, 1, 123, 2, 5.), doctor_side_b()] {
        let mut b = a.clone();
        b["rules"][H].as_array_mut().unwrap().reverse();
        let other = fixture(3, 2, 123, 1, 7.);
        assert_eq!(permutations([a, b, other.clone()]).0[H], other["rules"][H]);
    }
}

#[test]
fn t03_transitive_handoffs_only_suspend_the_shared_costumes() {
    let lifetime = |id, start, end| {
        json!({"category":37,"fighter_kind":1,"motion":123,
        "hitbox_id":id,"frame_start":start,"frame_end":end,"costume_slots":[0,1,2,3,4,5,6,7]})
    };
    let mut a = compose::empty();
    a[H] = json!([
        lifetime(0, 1.5, 4.5),
        lifetime(1, 3.5, 7.5),
        lifetime(2, 6.5, 10.5),
        lifetime(3, 14.5, 16.5)
    ]);
    let other = fixture(3, 2, 123, 1, 8.);
    for mask in 1..=255 {
        let mut b = fixture(2, 1, 123, 1, 8.);
        let affected: Vec<_> = (0..8).filter(|i| mask & (1 << i) != 0).collect();
        let kept: Vec<_> = (0..8).filter(|i| mask & (1 << i) == 0).collect();
        b["rules"][H][0]["costume_slots"] = json!(affected);
        let (out, warnings) = permutations([package(1, a.clone()), b, other.clone()]);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("IDs=[0, 1, 2]"));
        let rows = out[H].as_array().unwrap();
        assert_eq!(rows.len(), if kept.is_empty() { 2 } else { 5 });
        assert!(rows.contains(&a[H][3]));
        assert!(rows.contains(&other["rules"][H][0]));
        if !kept.is_empty() {
            for id in 0..3 {
                let mut expected = a[H][id].clone();
                expected["costume_slots"] = json!(kept);
                assert!(rows.contains(&expected));
            }
        }
    }
}

#[test]
fn t03_known_different_parts_can_survive_a_simultaneous_conflict() {
    let mut a = compose::empty();
    let mut rows = vec![];
    for (id, part) in [(0, 0), (1, 0), (2, 1)] {
        rows.push(json!({"fighter_kind":1,"motion":123,"costume_slots":[0],
            "inject":{"command":"ATTACK_NEW","frame":4,"args":[{"v":id},{"v":part}]}}));
        rows.push(
            json!({"category":37,"fighter_kind":1,"motion":123,"costume_slots":[0],
            "hitbox_id":id,"frame_start":3.5,"frame_end":6.5}),
        );
        rows.push(
            json!({"category":37,"fighter_kind":1,"motion":123,"costume_slots":[0],
            "hitbox_id":id,"inject":{"command":"ATTACK_CLEAR_ID","frame":7}}),
        );
    }
    a[H] = json!(rows);
    let mut b = fixture(2, 1, 123, 1, 9.);
    b["rules"][H][0]["costume_slots"] = json!([0]);
    let (out, warnings) = permutations([package(1, a), b, fixture(3, 1, 123, 1, 12.)]);
    assert_eq!(warnings.len(), 1);
    let result = out[H].as_array().unwrap();
    assert_eq!(result.len(), 4);
    assert!(rows[6..].iter().all(|r| result.contains(r)));
    assert!(result
        .iter()
        .any(|r| r["costume_slots"] == json!([1, 2, 3, 4, 5, 6, 7])));
}

fn partial(base: &Value, live: &Value) -> Result<(Value, Vec<String>, Vec<Value>), String> {
    compose::preview_live(base, live, &live["wavedash_mechanics"], true)
}

#[test]
fn t01_only_the_disputed_slots_keep_the_complete_installed_attack() {
    let mut base = fixture(1, 1, 123, 1, 8.)["rules"].clone();
    base[H][0]["costume_slots"] = json!([1, 3, 7]);
    let mut edit = fixture(2, 1, 123, 1, 10.)["rules"][H][0].clone();
    edit["frame_start"] = json!(10.5);
    edit["frame_end"] = json!(11.499999);
    let mut add = doctor_side_b()["rules"][H].as_array().unwrap()[2..].to_vec();
    for row in &mut add {
        row["fighter_kind"] = json!(1);
        row["motion"] = json!(123);
        row["costume_slots"] = edit["costume_slots"].clone();
        if row["hitbox_id"].is_u64() {
            row["hitbox_id"] = json!(0);
        }
        if row["inject"]["command"] == "ATTACK" {
            row["inject"]["args"][0]["v"] = json!(0);
        }
    }
    let other = fixture(3, 2, 123, 1, 9.)["rules"][H][0].clone();
    add.push(edit);
    let mut live = live_rules();
    for reverse in [false, true] {
        if reverse {
            add.reverse();
        }
        live[H] = json!(add);
        live[H].as_array_mut().unwrap().push(other.clone());
        let (output, masks, conflicts) = partial(&base, &live).unwrap();
        assert!(masks.is_empty());
        assert_eq!(
            conflicts,
            vec![
                json!({"fighter_kind":1,"motion":123,"slots":[1,3,7],"ids":[0],"reason":"ambiguous"})
            ]
        );
        let rows = output[H].as_array().unwrap();
        assert_eq!(rows.len(), add.len() + 2);
        assert!(rows.contains(&base[H][0]) && rows.contains(&other));
        for row in &add {
            let mut kept = row.clone();
            kept["costume_slots"] = json!([0, 2, 4, 5, 6]);
            assert!(rows.contains(&kept));
        }
    }
    // A malformed scope or a combined capacity error is still global.
    live[H][0]["costume_slots"] = json!([1, 1]);
    assert!(partial(&base, &live).is_err());
    live[H][0]["costume_slots"] = json!([1]);
    live[C] = json!(vec![json!({}); 513]);
    assert!(partial(&base, &live)
        .unwrap_err()
        .contains("limit exceeded"));
}

#[test]
fn t03_an_ambiguous_live_member_cannot_publish_its_linked_peer() {
    let mut base = fixture(1, 1, 123, 1, 8.)["rules"].clone();
    let mut live = live_rules();
    let mut first = base[H][0].clone();
    first["frame_start"] = json!(1.5);
    first["frame_end"] = json!(2.5);
    let lifetime = |id, start, end| {
        json!({"fighter_kind":1,"motion":123,"costume_slots":[0,1],
        "category":37,"hitbox_id":id,"frame_start":start,"frame_end":end})
    };
    let next = json!({"fighter_kind":1,"motion":123,"costume_slots":[0,1],"inject":{
        "command":"ATTACK_PHASE","frame":5,"args":[{"t":"i","v":1},{"t":"i","v":0}]}});
    let mut sibling = base[H][0].clone();
    sibling["hitbox_id"] = json!(7);
    first["costume_slots"] = json!([0, 1]);
    live[H] = json!([
        first,
        lifetime(0, 1.5, 5.5),
        lifetime(1, 4.5, 7.5),
        next,
        sibling
    ]);
    let (out, masks, report) = partial(&base, &live).unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report[0]["ids"], json!([0, 1]));
    assert!(masks.is_empty());
    assert_eq!(out[H], json!([base[H][0], sibling]));
    base[H] = live[H].clone();
    live[H] = json!([first]);
    let (out, _, report) = partial(&base, &live).unwrap();
    assert_eq!(out[H], base[H]);
    assert_eq!(report[0]["reason"], "linked");
    live[H] = base[H].clone();
    let (out, _, report) = partial(&base, &live).unwrap();
    assert!(report.is_empty());
    assert_eq!(out[H], live[H]);
}

#[test]
fn t09_cardinality_at_every_live_boundary() {
    // Only the cardinality gate is being tested here. Decoding the payload
    // and expansion after composition are covered separately.
    for (family, max) in [
        (H, 16384),
        (C, 512),
        ("recovery_rules_scoped", 512),
        ("spawn_rules_scoped", 4096),
        ("effect_control_rules_scoped", 4096),
        ("hurtbox_geometry_rules_scoped", 128),
        ("trait_rules", 94),
    ] {
        for count in [max - 1, max, max + 1] {
            let mut rules = live_rules();
            rules[family] = Value::Array(vec![Value::Null; count]);
            let result = compose::check_limits(&rules, "Live");
            if count > max {
                assert_eq!(
                    result.unwrap_err(),
                    format!("Live limit exceeded: {family}")
                );
            } else {
                result.unwrap();
            }
        }
    }
}

#[test]
fn t09_movement_split_after_union_cannot_drop_the_last_rule() {
    // The two events on c00/c01 and c01 expand to three scoped rows.
    let mut group = compose::empty();
    group[H] = json!([
        {"category":45,"fighter_kind":1,"motion":123,"hitbox_id":1,"costume_slots":[0,1]},
        {"category":45,"fighter_kind":1,"motion":123,"hitbox_id":2,"costume_slots":[1]}
    ]);
    let mut live = live_rules();
    live[H] = group[H].clone();
    let mut base = compose::empty();
    let row = json!({"category":9,"fighter_kind":2,"motion":456,"costume_slots":[0]});
    for expected in [16383, 16384, 16385] {
        base[H] = Value::Array(vec![row.clone(); expected - 3]);
        let a = package(1, base.clone());
        let b = package(2, group.clone());
        let forward = plan(&[a.clone(), b.clone()]);
        assert_eq!(forward, plan(&[b, a]));
        let overlay = preview(&base, &live);
        for result in [forward.map(|v| v.0), overlay] {
            if expected > 16384 {
                assert_eq!(result.unwrap_err(), "combined movement limit exceeded");
            } else {
                let out = result.unwrap();
                let rows = out[H].as_array().unwrap();
                assert_eq!(rows.len(), expected);
                assert_eq!(rows.iter().filter(|r| **r == row).count(), expected - 3);
            }
        }
    }
}

#[test]
fn t09_traits_are_checked_again_after_union() {
    let source = |start, end| {
        let mut v = live_rules();
        v["trait_rules"] = Value::Array(
            (start..end)
                .map(|i| json!({"fighter":format!("fighter{i}"),"fields":{"weight":100}}))
                .collect(),
        );
        v
    };
    let a = source(0, 47);
    assert_eq!(
        preview(&a, &source(47, 94)).unwrap()["trait_rules"]
            .as_array()
            .unwrap()
            .len(),
        94
    );
    assert_eq!(
        preview(&a, &source(47, 95)).unwrap_err(),
        "combined limit exceeded: trait_rules"
    );
}

#[test]
fn t04_a_contested_start_never_leaves_a_lone_reset() {
    let node = |id, frame: f32, status| {
        json!({"category":3,"fighter_kind":1,
        "motion":123,"costume_slots":[0],"hitbox_id":id,"func":"HIT_NODE",
        "frame_start":frame,"frame_end":frame+0.5,"suppress":false,
        "overrides":{"hit_status":status}})
    };
    let mut base = compose::empty();
    base[H] = json!([node(101, 1., 2), node(101, 15., 0)]);
    let mut other = compose::empty();
    other[H] = json!([node(102, 1., 1)]);
    let witness = fixture(3, 2, 123, 1, 7.);
    let (out, notes) = permutations([
        package(1, base.clone()),
        package(2, other.clone()),
        witness.clone(),
    ]);
    assert_eq!(out[H], witness["rules"][H]);
    assert_eq!(notes.len(), 2);
    let mut live = live_rules();
    live[H] = other[H].clone();
    assert_eq!(preview(&base, &live).unwrap()[H], live[H]);
}

#[test]
fn t04_effect_lifetime_control_is_not_a_second_spawn() {
    let key = "spawn_rules_scoped";
    let mut base = compose::empty();
    base[key] = json!([{"fighter_kind":1,"motion":123,"eff_hash":100,"costume_slots":[0],
        "suppress":false,"frame_start":1.0,"frame_end":1.5,"rate":1.5}]);
    let mut live = live_rules();
    live[key] = json!([{"fighter_kind":1,"motion":123,"eff_hash":100,"costume_slots":[0],
        "suppress":true,"frame_start":10.0,"frame_end":10.5,"stop_func":"EFFECT_OFF_KIND"}]);
    assert_eq!(preview(&base, &live).unwrap()[key], live[key]);
    assert_eq!(preview(&base, &live_rules()).unwrap()[key], base[key]);
}

#[test]
fn t04_destination_aliases_do_not_prove_independence() {
    #[allow(dead_code)]
    #[path = "../../src/rule_identity.rs"]
    mod identity;
    let key = |n: f32| identity::numeric_point_key("WorkModule::on_flag", &[n]);
    for (category, func, x, y, first, second) in [
        (
            32,
            "WorkModule::on_flag",
            key(1.),
            key(2.),
            json!({"work_flag":2}),
            json!({"work_flag":3}),
        ),
        (
            8,
            "PLAY_SE",
            11,
            12,
            json!({"sound_hashes":[12]}),
            json!({"sound_hashes":[13]}),
        ),
    ] {
        let row = |id: u64, fields: Value, frame: f32| {
            json!({"category":category,"func":func,
            "hitbox_id":id,"fighter_kind":1,"motion":123,"costume_slots":[0],"suppress":false,
            "overrides":fields,"frame_start":frame,"frame_end":frame+0.5})
        };
        let mut a = compose::empty();
        a[H] = json!([row(x, first, 1.)]);
        let mut b = compose::empty();
        b[H] = json!([row(y, second, 15.)]);
        let witness = fixture(3, 2, 123, 1, 7.);
        let (out, notes) = permutations([
            package(1, a.clone()),
            package(2, b.clone()),
            witness.clone(),
        ]);
        assert_eq!(notes.len(), 2);
        assert_eq!(out[H], witness["rules"][H]);
        let mut live = live_rules();
        live[H] = b[H].clone();
        assert_eq!(preview(&a, &live).unwrap()[H], live[H]);
    }
}
