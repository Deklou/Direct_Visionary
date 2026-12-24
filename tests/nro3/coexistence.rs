use super::*;

#[test]
fn config_is_local_but_shared_resources_still_conflict() {
    let mut a = fixture(1, 1, 123, 1, 7.);
    let mut b = fixture(2, 2, 123, 1, 9.);
    let witness = fixture(3, 3, 123, 1, 10.);
    a["files"] = json!({"config.json":"first"});
    b["files"] = json!({"config.json":"second"});
    let (base, notes) = permutations([a.clone(), b.clone(), witness.clone()]);
    assert!(notes.is_empty(), "false resource conflict: {notes:?}");
    for key in ["fighter/common/param/fighter_param.prc", "effect/common/test.eff", "other/config.json"] {
        a["files"] = json!({"config.json":"first", (key):"a"});
        b["files"] = json!({"config.json":"second", (key):"b"});
        let (actual, notes) = permutations([a.clone(), b.clone(), witness.clone()]);
        assert_eq!(base, actual);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains(key));
    }
}

#[test]
fn hybrid_report_identifies_the_actual_clash_and_the_collateral_suspension() {
    let mut a = fixture(1, 18, 123, 1, 7.);
    let mut b = fixture(2, 18, 123, 1, 9.);
    let witness = fixture(3, 3, 123, 1, 10.);
    for entry in [&mut a, &mut b] {
        entry["scripts"] = json!("compiled");
        entry["script_groups"] = json!([{"agent":91,"slots":[0],"scripts":[1]}]);
        entry["script_fighters"] = json!({"91":[18,"mariod"]});
    }
    a["script_groups"].as_array_mut().unwrap().insert(0, json!({"agent":92,"slots":[2],"scripts":[2]}));
    a["script_fighters"]["92"] = json!([21,"marth"]);
    let (out, notes) = permutations([a, b, witness.clone()]);
    assert_eq!(out, witness["rules"]);
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|note| note.contains("clash: mariod [0]")), "{notes:?}");
    assert!(notes.iter().any(|note| note.contains("precaution: marth [2]")), "{notes:?}");
}

#[test]
fn config_still_distinguishes_revisions_and_legacy_scope_is_unknown() {
    let mut a = fixture(1, 1, 123, 1, 7.);
    let witness = fixture(3, 3, 123, 1, 10.);
    a["files"] = json!({"config.json":"first"});
    let mut b = a.clone();
    b["files"]["config.json"] = json!("second");
    assert_eq!(permutations([a.clone(), b, witness.clone()]).0, witness["rules"]);
    a["scripts"] = json!("legacy");
    let mut modern = fixture(2, 2, 123, 1, 9.);
    modern["scripts"] = json!("compiled");
    modern["script_groups"] = json!([{"agent":91,"slots":[0],"scripts":[1]}]);
    let (active, notes) = permutations([a, modern, witness.clone()]);
    assert_eq!(active, witness["rules"]);
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().all(|note| note.contains("unknown ACMD scope")));
}

#[test]
fn phase_requirements_follow_the_rules_even_with_legacy_packages() {
    let mut legacy = fixture(1, 1, 123, 1, 7.);
    legacy["rules"][H][0]["inject"] = json!({"command":"ATTACK_PHASE","frame":6,"args":[{"t":"i","v":0}]});
    let mut modern = legacy.clone();
    modern["required_phase_commands"] = json!(["ATTACK_PHASE"]);
    let witness = fixture(3, 3, 123, 1, 10.);
    let (out, notes) = permutations([modern.clone(), legacy.clone(), witness.clone()]);
    assert_eq!(out, plan(&[legacy, witness]).unwrap().0);
    assert!(notes.is_empty());
    for bad in [Value::Null, json!([]), json!(["ATTACK_NEW"]), json!(["ATTACK_PHASE", "ATTACK_PHASE"]), json!(["UNKNOWN"])] {
        modern["required_phase_commands"] = bad;
        assert!(plan(&[modern.clone()]).is_err(), "inconsistent phase declaration accepted");
    }
}
