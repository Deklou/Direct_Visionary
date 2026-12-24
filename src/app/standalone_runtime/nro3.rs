//! Feed editor-generated rows to the same planner as the NRO.
use super::*;
use crate::data::{HitTransition, Hitbox};

#[allow(dead_code)]
#[path = "../../../plugins/slight_replica/src/standalone_probe/compose.rs"]
pub(super) mod compose;

const H: &str = "hitbox_rules_scoped";

fn hit(id: u32, start: u32, end: u32, transition: HitTransition) -> Hitbox {
    Hitbox {
        id,
        active_start: start,
        active_end: end,
        transition,
        ..Default::default()
    }
}

fn rules(kind: i32, original: &[Hitbox], edited: &[Hitbox]) -> Value {
    let (rows, missing, error, refused) =
        VisionaryApp::collision_rules_for(123, original, edited, &[]);
    assert_eq!((missing, error, refused), (false, None, false));
    let mut result = compose::empty();
    result[H] = Value::Array(
        rows.iter()
            .map(|r| scoped_wire(kind, &[0], r).unwrap())
            .collect(),
    );
    result
}

fn witness() -> Value {
    let original = hit(0, 12, 13, HitTransition::Legacy);
    let mut edited = original.clone();
    edited.damage = 22.;
    rules(2, &[original], &[edited])[H][0].clone()
}

#[test]
fn t01_reusing_a_native_id_changes_the_live_window() {
    use HitTransition::Legacy;
    let original = [hit(0, 12, 13, Legacy)];
    let mut installed = original.clone();
    installed[0].hitlag_mult = 0.7;
    let base = rules(1, &original, &installed);
    assert_eq!(base[H].as_array().unwrap().len(), 1);
    assert!(base[H][0]["frame_start"].is_null());
    assert!(base[H][0]["overrides"]["hitlag"].is_number());
    let defaults = json!({"global":{},"fighters":{}});
    let other = witness();
    for added in [None, Some(1), Some(0)] {
        let mut edited = original.to_vec();
        edited[0].damage = 19.;
        if let Some(id) = added {
            edited.push(hit(id, 14, 16, Legacy));
        }
        let mut live = rules(1, &original, &edited);
        live["wavedash_mechanics"] = defaults.clone();
        let rows = live[H].as_array_mut().unwrap();
        assert_eq!(
            rows.iter()
                .filter(|r| r["inject"]["command"] == "ATTACK")
                .count(),
            usize::from(added.is_some())
        );
        rows.push(other.clone());
        let result = compose::preview(&base, &live, &defaults);
        if added == Some(0) {
            assert_eq!(live[H][0]["frame_start"], 10.5);
            let (accepted, masks, report) =
                compose::preview_live(&base, &live, &defaults, true).unwrap();
            assert_eq!(accepted[H], json!([base[H][0], other]));
            assert!(masks.is_empty());
            assert_eq!(report.len(), 1);
            assert_eq!(report[0]["reason"], "ambiguous");
            // A client that cannot display a partial result still gets a refusal.
            assert_eq!(
                result.unwrap_err(),
                "ambiguous Live ATTACK 1:123:attack:0 slot=0"
            );
            live[H].as_array_mut().unwrap().remove(0);
            assert!(compose::preview(&base, &live, &defaults).unwrap()[H]
                .as_array()
                .unwrap()
                .contains(&other));
        } else {
            assert!(live[H][0]["frame_start"].is_null());
            let output = result.unwrap();
            let rows = output[H].as_array().unwrap();
            assert!(rows.contains(&other));
            assert!(rows.iter().any(|r| r["overrides"]["damage"] == 19.
                && r["overrides"]["hitlag"] == base[H][0]["overrides"]["hitlag"]));
        }
    }
}

#[test]
fn t03_conflict_on_one_id_suspends_the_continuing_part() {
    use HitTransition::*;
    let original = [
        hit(0, 8, 10, Legacy),
        hit(1, 8, 10, Legacy),
        hit(0, 11, 13, Legacy),
        hit(1, 11, 13, Legacy),
        hit(0, 14, 17, Legacy),
        hit(1, 14, 17, Legacy),
    ];
    let mut edited = vec![hit(2, 7, 10, NewHit), hit(3, 7, 10, NewHit)];
    for mut h in original[2..].iter().cloned() {
        h.damage = 6.;
        h.transition = Continue;
        edited.push(h);
    }
    let phases = rules(1, &original, &edited);
    assert_eq!(phases[H].as_array().unwrap().len(), 18);
    let mut competitor = witness();
    competitor["fighter_kind"] = json!(1);
    let other = witness();
    let mut second = compose::empty();
    second[H] = json!([competitor, other]);
    let defaults = json!({"global":{},"fighters":{}});
    second["wavedash_mechanics"] = defaults.clone();
    let (preview, masks, conflicts) =
        compose::preview_live(&phases, &second, &defaults, true).unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0]["ids"], json!([0, 1, 2, 3]));
    assert!(masks.is_empty());
    let mut expected = phases[H].clone();
    expected.as_array_mut().unwrap().push(other.clone());
    assert_eq!(preview[H], expected);
    second.as_object_mut().unwrap().remove("wavedash_mechanics");
    let mut registry = compose::Registry::default();
    for (id, source) in [phases, second].into_iter().enumerate() {
        let package =
            json!({"abi":1,"id":format!("{:032x}",id+1),"requires":["runtime-v1"],"rules":source});
        let len = package.to_string().len();
        registry.insert(package, len).unwrap();
    }
    let (out, notes) = registry.plan().unwrap();
    assert!(!notes.is_empty());
    let rows = out[H].as_array().unwrap();
    assert!(rows.contains(&other));
    assert_eq!(rows, &[other]);
}

#[test]
fn t02_t10_source_only_rates_never_mask_installed_edits() {
    use super::super::edit_consistency_tests::{editor, editor_with_native_rate};
    let mut app = editor_with_native_rate();
    app.move_source_cache.insert(
        "mario/attack_11".into(),
        MoveSourceSnapshot {
            body: app.state.loaded_body.clone(),
            ..Default::default()
        },
    );
    let site = app.state.script.motion_rate_sites()[0].0;
    *app.state.script.motion_rate_mut(site).unwrap() = 0.5;
    app.push_motion_rate_rules();
    let mut project = app.build_project();
    let bank = &mut project.fighters.get_mut("mario").unwrap().scoped_acmd[0];
    let body = r#"unsafe extern "C" fn game_attack12(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 2.0);
    macros::FT_MOTION_RATE(agent, 0.75);
    frame(agent.lua_state_agent, 6.0);
    macros::FT_MOTION_RATE(agent, 1.0);
}"#;
    let native = crate::acmd::parse_acmd_script(body);
    bank.edits.move_sources.insert(
        "attack_12".into(),
        MoveSourceSnapshot {
            body: body.into(),
            ..Default::default()
        },
    );
    let motion = VisionaryApp::motion_hash_from_name("attack_12");
    let mut faster = native.clone();
    let first = native.motion_rate_sites()[0].0;
    *faster.motion_rate_mut(first).unwrap() = 1.5;
    let mut base = compose::empty();
    let standalone = motion_rate_edits(&native, &mut faster, motion).unwrap();
    assert_eq!(standalone.len(), 1);
    base[H] = json!([scoped_wire(0, &[0], &standalone[0]).unwrap()]);

    let decode = |bytes: &[u8]| {
        let mut decoded: ModProjectFile = serde_json::from_slice(bytes).unwrap();
        decoded.migrate().unwrap();
        let mut reopened = editor();
        reopened.active_acmd_binding = None;
        reopened.scoped_acmd_banks.insert(
            "mario".into(),
            decoded.fighters.remove("mario").unwrap().scoped_acmd,
        );
        let report = reopened.rebuild_all_saved_live_rules();
        assert!(
            report.missing_source.is_empty(),
            "{:?}",
            report.missing_source
        );
        assert!(report.rejected_rates.is_empty());
        let mut rows: Vec<_> = reopened
            .parked_live_acmd
            .iter()
            .flat_map(|b| b.hitboxes.values().flatten())
            .filter(|r| r.category == crate::game_link::CAT_MOTION_RATE)
            .map(|r| scoped_wire(0, &[0], r).unwrap())
            .collect();
        rows.sort_by_key(|r| r["motion"].as_u64());
        (rows, reopened.build_project())
    };
    let reload = |project: &ModProjectFile| decode(&serde_json::to_vec(project).unwrap());
    let defaults = json!({"global":{},"fighters":{}});
    let overlay = |rows: Vec<Value>| {
        let mut live = compose::empty();
        live[H] = Value::Array(rows);
        live["wavedash_mechanics"] = defaults.clone();
        let (output, notes) = compose::preview_report(&base, &live, &defaults).unwrap();
        let rates = output[H]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["motion"] == motion)
            .map(|r| r["overrides"]["motion_rate"].as_f64().unwrap())
            .collect::<Vec<_>>();
        (rates, notes)
    };
    let (rows, saved) = reload(&project);
    assert_eq!(rows, reload(&saved).0);
    assert!(rows.iter().any(
        |r| r["motion"] == VisionaryApp::motion_hash_from_name("attack_11")
            && r["overrides"]["motion_rate"] == 0.5
    ));
    assert_eq!(rows.len(), 1);
    assert_eq!(overlay(rows), (vec![1.5], vec![]));
    project.fighters.get_mut("mario").unwrap().scoped_acmd[0]
        .edits
        .acmd
        .clear();
    assert_eq!(overlay(reload(&project).0), (vec![1.5], vec![]));

    // An actual edit on N must survive both paths. Its second site is inherited.
    let mut script = native.clone();
    *script.motion_rate_mut(first).unwrap() = 0.25;
    let mut validation = script.clone();
    let delta = motion_rate_edits(&native, &mut validation, motion).unwrap();
    assert_eq!(delta.len(), 1);
    assert_eq!(validation.motion_rate_events(), native.motion_rate_events());
    let record = EditRecord {
        fighter: "mario".into(),
        fighter_display: "Mario".into(),
        move_name: "attack_12".into(),
        hitboxes: vec![],
        hitboxes_pristine: vec![],
        script,
        slot_scope: Some(0),
        slot_scopes: vec![],
    };
    project.fighters.get_mut("mario").unwrap().scoped_acmd[0]
        .edits
        .acmd
        .insert("attack_12".into(), record);
    let (rows, saved) = reload(&project);
    assert_eq!(rows, [scoped_wire(0, &[0], &delta[0]).unwrap()]);
    assert_eq!(rows, reload(&saved).0);
    // Reload both supported inputs, export into independent roots, then
    // register both copies as the game does. Names do not own the rules.
    let temp = tempfile::tempdir().unwrap();
    let original = temp.path().join("original");
    std::fs::create_dir(&original).unwrap();
    let mut previous = None;
    let mut registry = compose::Registry::default();
    for version in [24, 25] {
        let mut input = project.clone();
        input.version = version;
        let mut path = original.join("modproject.json");
        std::fs::write(&path, serde_json::to_vec_pretty(&input).unwrap()).unwrap();
        if version == 25 {
            let moved = temp.path().join("projet déplacé");
            std::fs::rename(&original, &moved).unwrap();
            path = moved.join("modproject.json");
        }
        let (live, reopened) = decode(&std::fs::read(&path).unwrap());
        assert_eq!(live, rows);
        let root = temp.path().join(version.to_string());
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("config.json"), b"{}").unwrap();
        let snapshot = build_snapshot(&reopened, |_| true, Vec::new()).unwrap();
        assert_eq!(snapshot[H], json!(live));
        let (package, _) = shared_export::package(&path, &root, snapshot, None, &reopened).unwrap();
        let encoded = serde_json::to_vec_pretty(&package).unwrap();
        if let Some(first) = &previous { assert_eq!(first, &encoded); }
        let message = registry.insert(package, encoded.len()).unwrap();
        assert!(message.starts_with(if previous.is_none() { "registered " } else { "duplicate " }));
        previous = Some(encoded);
    }
    assert_eq!(registry.plan().unwrap().0[H], json!(rows));
    let (rates, notes) = overlay(rows);
    assert_eq!(rates, [0.25]);
    assert!(!notes.is_empty());
}

#[test]
fn t04_native_nodes_restore_independently_and_reordering_is_not_an_edit() {
    use crate::data::{HurtTarget, HurtboxStatus};
    use crate::game_link::LuaArgWire as A;
    let native = crate::acmd::parse_acmd_script(
        r#"unsafe extern "C" fn game_attackairhi(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 7.0);
if macros::is_excute(agent) {
    macros::HIT_NODE(agent, Hash40::new("mouth"), *HIT_STATUS_XLU);
    macros::HIT_NODE(agent, Hash40::new("neck6"), *HIT_STATUS_XLU);
}
wait(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    macros::HIT_NODE(agent, Hash40::new("mouth"), *HIT_STATUS_NORMAL);
    macros::HIT_NODE(agent, Hash40::new("neck6"), *HIT_STATUS_NORMAL);
}
}"#,
    );
    let (old, _) = native.to_hurtboxes();
    let live = |script: &crate::data::AcmdScript| {
        let (rules, warning) = VisionaryApp::hurtbox_rules_for(
            123,
            old.clone(),
            vec![],
            vec![],
            script.to_hurtboxes().0,
            vec![],
            vec![],
        );
        assert!(warning.is_none());
        json!(rules)
    };
    let export =
        |script: &crate::data::AcmdScript| structural_hurtbox_rules(&native, script, 123, "packun");
    let mut edited = native.clone();
    for stmt in &mut edited.stmts {
        if let crate::data::AcmdStmt::Excute(calls) = stmt {
            calls.reverse();
        }
    }
    assert!(export(&edited).unwrap().is_empty());
    assert_eq!(live(&edited), json!([]));
    for (bone, start, end) in [("neck6", 6, 9), ("mouth", 7, 11)] {
        let target = HurtTarget::Bone(bone.to_owned());
        edited
            .replace_native_hurtbox_range_matching(
                &old,
                start,
                end,
                HurtboxStatus::Xlu,
                |candidate| candidate == &target,
            )
            .unwrap();
        assert_eq!(live(&edited), json!(export(&edited).unwrap()));
    }
    let rules = export(&edited).unwrap();
    assert_eq!(rules.len(), 2);
    for (rule, (bone, start, end)) in rules.iter().zip([("mouth", 6., 11.), ("neck6", 5., 9.)]) {
        let inj = rule.inject.as_ref().unwrap();
        let id = VisionaryApp::hurtbox_target_key(&HurtTarget::Bone(bone.into()));
        assert_eq!(rule.hitbox_id, Some(id));
        assert_eq!(inj.command.as_deref(), Some("HURT_RANGE_NATIVE"));
        assert_eq!(inj.frame, start);
        assert_eq!(
            inj.args,
            [
                A::Hash(id),
                A::Int(2),
                A::Num(end),
                A::Num(start),
                A::Num(end)
            ]
        );
    }
    assert!(structural_hurtbox_rules(&native, &edited, 123, "kirby").is_err());
    let mut wrong = edited.clone();
    wrong
        .stmts
        .push(crate::data::AcmdStmt::Raw("unrelated();".into()));
    assert!(export(&wrong).is_err());
    for stmt in &mut edited.stmts {
        if let crate::data::AcmdStmt::Excute(calls) = stmt {
            calls.retain(|call| {
                !matches!(call, crate::data::ExcuteStmt::HitStatus {
                target: HurtTarget::Bone(name), status
            } if name == "mouth" && status == "HIT_STATUS_NORMAL")
            });
        }
    }
    assert!(export(&edited).unwrap_err().to_string().contains("mouth"));
}

#[test]
fn t04_export_preserves_native_write_boundaries() {
    use crate::game_link::{CAT_ATK_SETOFF_MUL, CAT_MOTION_MODULE_SET_RATE, CAT_MOTION_RATE, CAT_SHIELDSTUN};
    for (native, custom, reason) in [
        (CAT_MOTION_MODULE_SET_RATE, CAT_MOTION_MODULE_SET_RATE, "Animation Speed"),
        (CAT_ATK_SETOFF_MUL, CAT_SHIELDSTUN, "Shieldstun"),
    ] {
        let mut point = json!({"category":native,"fighter_kind":1,"motion":123,
            "costume_slots":[0,1],"overrides":{}});
        let mut edit = json!({"category":custom,"fighter_kind":1,"motion":123,"costume_slots":[1,2]});
        if custom == CAT_MOTION_MODULE_SET_RATE {
            edit["inject"] = json!({"frame":4});
            edit["frame_end"] = json!(8);
        }
        for frame in [3, 4, 8, 9, 10] {
            point["frame_start"] = json!(frame);
            point["frame_end"] = json!(frame);
            for order in [[point.clone(), edit.clone()], [edit.clone(), point.clone()]] {
                assert!(verify_native_writes(&order).unwrap_err().to_string().contains(reason));
            }
        }
        // The custom edit owns c01 and c02. Exercise every nonempty selection.
        for mask in 1..=255u8 {
            let slots: Vec<_> = (0..8u8).filter(|i| mask & (1 << i) != 0).collect();
            let mut selected = point.clone();
            selected["costume_slots"] = json!(slots);
            let result = verify_native_writes(&[selected, edit.clone()]);
            if mask & 0b0000_0110 == 0 {
                result.unwrap();
            } else {
                assert!(result.unwrap_err().to_string().contains(reason), "mask {mask}");
            }
        }
        for (field, value) in [("motion", json!(124)), ("fighter_kind", json!(2))] {
            let mut independent = point.clone();
            independent[field] = value;
            verify_native_writes(&[independent, edit.clone()]).unwrap();
        }
        if native == CAT_MOTION_MODULE_SET_RATE {
            point["category"] = json!(CAT_MOTION_RATE);
            verify_native_writes(&[point, edit]).unwrap();
        }
    }
}

#[test]
fn t04_script_fallback_uses_type_and_preserves_explicit_transitions() {
    let typed = anyhow::Error::new(AmbiguousAttack(0)).context("source");
    let same_text = anyhow::Error::msg(typed.to_string());
    let legacy = [hit(0, 4, 8, HitTransition::Legacy)];
    assert!(can_replace_attack_script(&typed, &legacy));
    assert!(!can_replace_attack_script(&same_text, &legacy));
    for transition in [HitTransition::Continue, HitTransition::NewHit] {
        assert!(!can_replace_attack_script(&typed, &[hit(0, 4, 8, transition)]));
    }
}
