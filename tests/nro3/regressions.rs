//! Synthetic inputs only. Compare the plan, the installation payload and the
//! reported conflict independently, including rules that bypass composition.
use super::*;

#[path = "inputs.rs"]
mod inputs;
use inputs::{selection, witnesses, ALL, INPUTS};

fn ambiguous_attack() -> Vec<Value> {
    let mut edit = fixture(2, 1, 123, 1, 10.)["rules"][H][0].clone();
    edit["frame_start"] = json!(10.5);
    edit["frame_end"] = json!(11.499999);
    let mut rows = doctor_side_b()["rules"][H].as_array().unwrap()[2..].to_vec();
    for row in &mut rows {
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
    rows.push(edit);
    rows
}

fn full() -> bool {
    std::env::var_os("VISIONARY_REGRESSION_FULL").is_some()
}

fn costume_sets() -> impl Iterator<Item = Vec<u8>> {
    let full = full();
    (1..=255u8)
        .filter(move |mask| full || mask.is_power_of_two())
        .map(|mask| (0..8).filter(|i| mask & (1 << i) != 0).collect())
}

#[test]
fn local_conflict_preserves_independent_changes() {
    let defaults = json!(compose::config::Snapshot::default());
    let base = fixture(1, 1, 123, 1, 8.)["rules"].clone();
    let conflict = ambiguous_attack();
    let mut cases = 0;
    for slots in costume_sets() {
        let values = witnesses(&slots, &defaults);
        for mask in 1..=ALL {
            let clean = selection(mask, &values, &defaults);
            let (plan, masks, report) = compose::preview_live(&base, &clean, &defaults, true).unwrap();
            assert!(report.is_empty() && masks.is_empty());
            let expected = live_state::families(&plan, &clean);
            // A second execution of the same code alone cannot catch a loss common to both.
            for (i, key) in INPUTS.iter().enumerate() {
                let mut want = clean[*key].clone();
                if *key == H {
                    want.as_array_mut().unwrap().insert(0, base[H][0].clone());
                }
                if *key != H && mask & (1 << i) == 0 {
                    assert!(expected[i].is_empty(), "{key} mask={mask} slots={slots:?}");
                } else {
                    assert!(!expected[i].is_empty(), "missing {key} mask={mask} slots={slots:?}");
                    assert_eq!(serde_json::from_slice::<Value>(&expected[i]).unwrap(), want,
                        "{key} mask={mask} slots={slots:?}");
                }
            }
            let mut disputed = clean.clone();
            for reverse in [false, true] {
                let rows = disputed[H].as_array_mut().unwrap();
                if reverse {
                    rows.reverse();
                } else {
                    rows.extend(conflict.iter().cloned());
                }
                let context = || format!("mask={mask} slots={slots:?} reverse={reverse}");
                let (actual, overrides, conflicts) = compose::preview_live(&base, &disputed, &defaults, true)
                    .unwrap_or_else(|e| panic!("global refusal {}: {e}", context()));
                assert_eq!(conflicts, vec![json!({"fighter_kind":1,"motion":123,"ids":[0],
                    "slots":[0,1,2,3,4,5,6,7],"reason":"ambiguous"})], "{}", context());
                assert_eq!(overrides, masks, "{}", context());
                let applied = live_state::families(&actual, &disputed);
                for (i, key) in INPUTS.iter().enumerate() {
                    assert_eq!(applied[i], expected[i], "lost {key} {}", context());
                }
                assert_eq!(actual, plan, "{}", context());
                cases += 1;
            }
        }
    }
    let sets = if full() { 255 } else { 8 };
    assert_eq!(cases, sets * ALL * 2);
    println!("{cases} Live conflict comparisons");
}

#[test]
fn export_and_live_agree_for_independent_changes() {
    let defaults = json!(compose::config::Snapshot::default());
    let installed = fixture(1, 1, 123, 1, 8.);
    let base = &installed["rules"];
    let mut cases = 0;
    let live_only = INPUTS.iter().enumerate()
        .filter(|(_, key)| matches!(**key, "effect_control_rules_scoped" | "hurtbox_geometry_rules_scoped"))
        .fold(0, |mask, (i, _)| mask | (1usize << i));
    for slots in costume_sets() {
        let values = witnesses(&slots, &defaults);
        for mask in 1..=ALL {
            // Control and geometry are session-only. Do not compare them to absent exports.
            if mask & live_only != 0 {
                continue;
            }
            let live = selection(mask, &values, &defaults);
            let mut rules = compose::empty();
            for key in compose::FAMILIES {
                rules[key] = live[key].clone();
            }
            rules["mechanics"] = live["wavedash_mechanics"].clone();
            rules["trait_rules"] = live["trait_rules"].clone();
            let mut extra = package(2, rules);
            extra["requires"] = json!(["runtime-v1","traits-v1"]);
            let (preview, masks, conflicts) = compose::preview_live(base, &live, &defaults, true).unwrap();
            assert!(masks.is_empty() && conflicts.is_empty());
            let (merged, warnings) = plan(&[installed.clone(), extra.clone()]).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            let reversed = plan(&[extra, installed.clone()]).unwrap();
            assert_eq!(reversed, (merged.clone(), warnings));
            assert_eq!(live_state::families(&preview, &live), live_state::families(&merged, &Value::Null),
                "mask={mask} slots={slots:?}");
            cases += 1;
        }
    }
    assert_eq!(cases, if full() { 255 * 63 } else { 8 * 63 });
    println!("{cases} Live/standalone comparisons");
}

// A private instance keeps the driver's global installation history isolated
// from other tests even with the default parallel Rust test runner.
#[path = "../../plugins/slight_replica/src/standalone_probe/live/state.rs"]
mod state;

#[test]
fn every_family_restores_after_failed_and_repeated_updates() {
    let defaults = json!(compose::config::Snapshot::default());
    let values = witnesses(&[0, 7], &defaults);
    let snapshots: Vec<_> = (0..=ALL).map(|mask| {
        let live = selection(mask, &values, &defaults);
        let (plan, _, _) = compose::preview_live(&compose::empty(), &live, &defaults, true).unwrap();
        state::families(&plan, &live)
    }).collect();
    let base = &snapshots[0];
    let write = |old: usize, new: usize, fail: bool| {
        let next = (new != 0).then(|| snapshots[new].clone());
        let mut applied = None;
        let result = state::install(base, next, |changed| {
            applied = Some(changed);
            if fail { Err("simulated failure") } else { Ok(()) }
        });
        let expected = std::array::from_fn(|i| (old ^ new) & (1 << i) != 0);
        assert_eq!(applied, Some(expected), "wrong families {old} -> {new}");
        assert_eq!(result.is_err(), fail);
    };
    for mask in 1..=ALL {
        write(0, mask, false);
        write(mask, mask, false);
        write(mask, 0, true);
        write(mask, 0, false);
    }
    if full() {
        for a in 0..=ALL {
            write(0, a, false);
            for b in 0..=ALL {
                write(a, b, false);
                write(b, a, false);
            }
            write(a, 0, false);
        }
    }
}
