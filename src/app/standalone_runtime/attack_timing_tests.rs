//! Exercise the export preflight and the plugin's actual scoped selectors.
use super::*;
use crate::data::{Hitbox, HurtTarget, HurtboxStatus};
use crate::game_link::{test_attack_rule, test_preserved_attack_ids, CAT_ATTACK_LIFETIME, CAT_HURT};

const ATTACK: &str = r#"macros::ATTACK(agent, 0, 0, Hash40::new("top"), 10.0, 85, 104, 0, 40, 4.0, 0.0, 8.0, 0.0, None, None, None, 1.0, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_M, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);"#;
const CLEAR_ALL: &str = "AttackModule::clear_all(agent.module_accessor);";
const CLEAR_ZERO: &str = "AttackModule::clear(agent.module_accessor, 0, false);";

fn source(events: &[(u32, &str)]) -> MoveSourceSnapshot {
    let mut body = String::from("unsafe extern \"C\" fn game_attackairhi(agent: &mut L2CAgentBase) {\n");
    for (frame, call) in events {
        body.push_str(&format!(
            "frame(agent.lua_state_agent, {frame}.0);\nif macros::is_excute(agent) {{\n{call}\n}}\n"
        ));
    }
    body.push_str("}\n");
    MoveSourceSnapshot { body, captures: Vec::new() }
}

fn edit(src: &MoveSourceSnapshot, change: impl FnOnce(&mut Vec<Hitbox>)) -> EditRecord {
    let original = crate::acmd::parse_acmd_script(&src.body);
    let pristine = original.editor_hitboxes();
    let mut current = pristine.clone();
    change(&mut current);
    EditRecord {
        fighter: "packun".into(), fighter_display: "Plant".into(), move_name: "attack_air_hi".into(),
        script: rebuild_script_from_hitboxes(&original, &current),
        hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: vec![],
    }
}

fn alternatives(second: &str) -> MoveSourceSnapshot {
    let mut src = source(&[(9, ATTACK), (13, CLEAR_ALL)]);
    let first = format!("if macros::is_excute(agent) {{\n{ATTACK}\n}}");
    let other = first.replace(ATTACK, second);
    src.body = src.body.replacen(&first, &format!("if powered {{\n{first}\n}} else {{\n{other}\n}}"), 1);
    src
}

#[test]
fn variant_attack_keeps_branches_on_second_save() {
    let src = alternatives(&ATTACK.replace("10.0, 85", "6.5, 85"));
    let mut r = edit(&src, |h| h[0].damage = 21.);
    assert!(collision_rules(&r, &src, 123, &[]).is_ok());
    r.script = rebuild_script_from_hitboxes(&r.script, &r.hitboxes);
    collision_rules(&r, &src, 123, &[]).unwrap();
}
#[test]
fn variant_attack_accepts_normalized_skeleton_name() {
    let src = alternatives(&ATTACK.replace("10.0, 85", "6.5, 85"));
    let mut r = edit(&src, |h| h[0].damage = 21.);
    for h in r.hitboxes_pristine.iter_mut().chain(r.hitboxes.iter_mut()) {
        h.bone_name = "trans".into();
    }
    collision_rules(&r, &src, 123, &[]).unwrap();
}

#[test]
fn variant_attack_capture_keeps_variant_selector() {
    use super::super::edit_consistency_tests::editor;
    use crate::game_link::CaptureLine;
    let mut app = editor();
    let name = "attack_air_hi";
    let motion = VisionaryApp::motion_hash_from_name(name);
    let selected = app.state.selected_move.as_mut().unwrap();
    selected.name = name.into();
    selected.hash = motion;
    let key = app.current_move_key().unwrap();
    let mut src = alternatives(&ATTACK.replace("10.0, 85", "6.5, 85"));
    app.state.script = crate::acmd::parse_acmd_script(&src.body);
    app.state.hitboxes_pristine = app.state.script.editor_hitboxes();
    app.state.hitboxes = app.state.hitboxes_pristine.clone();
    app.state.loaded_body = src.body.clone();
    app.state.acmd_source = "GitHub".into();
    app.state.hitboxes[0].damage = 21.;
    let args = VisionaryApp::attack_args_from_hitbox(&app.state.hitboxes_pristine[0]).unwrap();
    let line = |func: &str, frame, args| CaptureLine {
        kind: 0,
        costume: Some(0),
        motion,
        run: 1,
        frame,
        func: func.into(),
        common: false,
        args,
    };
    src.captures = vec![line("ATTACK", 8., args), line("ATTACK_CLEAR_ALL", 12., vec![])];
    app.move_source_cache.insert(key.clone(), src);
    app.commit_current_edits();
    app.push_hitbox_rules();
    let before = json!(app.hitbox_rules_store[&key]);
    assert_eq!(before[0]["func"], "ATTACK_VARIANT");
    assert_eq!(app.captures_for_selected_fighter(motion).len(), 2);
    app.load_from_capture();
    let after = json!(app.hitbox_rules_store.get(&key));
    assert_eq!(
        after,
        before,
        "pristine={} current={} before={before} after={after}",
        app.state.hitboxes_pristine.len(),
        app.state.hitboxes.len()
    );
}

#[test]
fn variant_attack_linked_source_uses_editor_frames() {
    let mut src = alternatives(&ATTACK.replace("10.0, 85", "6.5, 85"));
    src.body = src.body.replace("} else {", "frame(agent.lua_state_agent, 12.0);\n} else {");
    let r = edit(&src, |hits| hits[1].damage = 23.);
    let (actual, report) =
        crate::acmd_src::rewrite_hitboxes(&src.body, "case", &r.hitboxes_pristine, &r.hitboxes).unwrap();
    assert_eq!(report.changed, 1, "{:?}", report.skipped);
    assert_eq!(crate::acmd::parse_acmd_script(&actual).editor_hitboxes(), r.hitboxes);
}

#[test]
fn variant_attack_does_not_close_a_throw_with_the_same_id() {
    let abs = r#"macros::ATTACK_ABS(agent, *FIGHTER_ATTACK_ABSOLUTE_KIND_THROW, 0, 3.0, 50, 90, 0, 35, 0.0, 1.0, *ATTACK_LR_CHECK_F, 0.0, true, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_NONE, *ATTACK_REGION_THROW);"#;
    let mut src = alternatives(ATTACK);
    src.body =
        src.body.replacen("if powered", &format!("if macros::is_excute(agent) {{\n{abs}\n}}\nif powered"), 1);
    let r = edit(&src, |hits| {
        assert_eq!(hits.len(), 3);
        assert_eq!((hits[0].category, hits[0].active_end), (crate::data::CAT_ABS, 9999));
        for h in &mut hits[1..] {
            assert_eq!((h.active_start, h.active_end), (9, 12));
            h.damage = 6.;
        }
    });
    let rules = collision_rules(&r, &src, 123, &[]).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].func.as_deref(), Some("ATTACK_VARIANT"));
}

#[test]
fn variant_attack_replacements_close_the_previous_pair() {
    let pair = alternatives(ATTACK);
    let mut src = pair.clone();
    let a = pair.body.find("if powered").unwrap();
    let b = pair.body.find("frame(agent.lua_state_agent, 13.0);").unwrap();
    src.body.insert_str(b, &format!("frame(agent.lua_state_agent, 11.0);\n{}", &pair.body[a..b]));
    let hits = crate::acmd::parse_acmd_script(&src.body).editor_hitboxes();
    assert!(hits[2..].iter().all(|h| h.transition == crate::data::HitTransition::Automatic));
    assert_eq!(
        hits.iter().map(|h| (h.active_start, h.active_end)).collect::<Vec<_>>(),
        [(9, 10), (9, 10), (11, 12), (11, 12)]
    );
}
#[test]
fn variant_attack_after_a_loop_stays_in_its_branch() {
    let mut src = alternatives(ATTACK);
    src.body = src.body.replace(
        "frame(agent.lua_state_agent, 9.0);",
        "for _ in 0..2 {\nwait(agent.lua_state_agent, 1.0);\n}\nframe(agent.lua_state_agent, 9.0);",
    );
    let r = edit(&src, |h| h.iter_mut().for_each(|x| x.damage = 18.));
    collision_rules(&r, &src, 123, &[]).unwrap();
}

#[test]
fn variant_attack_migrates_an_unedited_inverted_window_without_losing_another_id() {
    let extra = ATTACK.replacen("agent, 0,", "agent, 7,", 1);
    let mut src = alternatives(ATTACK);
    src.body = src.body.replace("frame(agent.lua_state_agent, 13.0);",
        &format!("if macros::is_excute(agent) {{\n{extra}\n}}\nframe(agent.lua_state_agent, 13.0);"));
    let mut old = edit(&src, |hits| hits[2].damage = 12.);
    old.hitboxes_pristine[0].active_end = 8;
    old.hitboxes[0].active_end = 8;
    old.script = rebuild_script_from_hitboxes(&crate::acmd::parse_acmd_script(&src.body), &old.hitboxes);
    assert!(collision_rules(&old, &src, 123, &[]).is_err());
    let mut records = std::collections::HashMap::from([(old.move_name.clone(), old)]);
    let sources = std::collections::HashMap::from([("attack_air_hi".into(), src.clone())]);
    crate::app::restore_variant_timing(&mut records, &sources);
    let saved = &records["attack_air_hi"];
    assert_eq!(saved.hitboxes[0].active_end, 12);
    let rules = collision_rules(saved, &src, 123, &[]).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].hitbox_id, Some(7));
}

#[test]
fn variant_attack_restores_both_legacy_pairs_with_an_independent_edit() {
    use crate::data::HitTransition;
    let pair = alternatives(ATTACK);
    let mut src = pair.clone();
    let a = pair.body.find("if powered").unwrap();
    let b = pair.body.find("frame(agent.lua_state_agent, 13.0);").unwrap();
    let extra = ATTACK.replacen("agent, 0,", "agent, 7,", 1);
    src.body.insert_str(b, &format!("frame(agent.lua_state_agent, 11.0);\n{}if macros::is_excute(agent) {{\n{extra}\n}}\n", &pair.body[a..b]));
    let mut old = edit(&src, |hits| hits[4].damage = 12.);
    for rows in [&mut old.hitboxes_pristine, &mut old.hitboxes] {
        rows[0].active_end = 8;
        rows[2].active_end = 10;
        rows[3].transition = HitTransition::Legacy;
        rows[4].transition = HitTransition::Legacy;
    }
    old.script = rebuild_script_from_hitboxes(&crate::acmd::parse_acmd_script(&src.body), &old.hitboxes);
    let mut records = std::collections::HashMap::from([(old.move_name.clone(), old)]);
    let sources = std::collections::HashMap::from([("attack_air_hi".into(), src.clone())]);
    crate::app::restore_variant_timing(&mut records, &sources);
    let saved = &records["attack_air_hi"];
    assert_eq!(saved.hitboxes[0].active_end, 10);
    assert_eq!(saved.hitboxes[2].active_end, 12);
    let rules = collision_rules(saved, &src, 123, &[]).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].hitbox_id, Some(7));
}

#[test]
fn variant_attack_restores_a_throw_cut_off_by_the_same_id() {
    let abs = r#"macros::ATTACK_ABS(agent, *FIGHTER_ATTACK_ABSOLUTE_KIND_THROW, 0, 3.0, 50, 90, 0, 35, 0.0, 1.0, *ATTACK_LR_CHECK_F, 0.0, true, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_NONE, *ATTACK_REGION_THROW);"#;
    use crate::data::{AcmdStmt as St, ExcuteStmt as Ex};
    let cmd = "AttackModule::set_catch_only_all(agent.module_accessor, true, false);";
    let src = source(&[(1, abs), (14, &format!("{ATTACK}\n{cmd}")), (15, CLEAR_ALL)]);
    for index in [0, 1] {
        let mut old = edit(&src, |hits| hits[index].damage = 12.);
        assert_eq!(old.hitboxes[0].active_end, 9999);
        old.hitboxes[0].active_end = 13;
        old.hitboxes_pristine[0].active_end = 13;
        // The former editor put the modifier in its own block before the ATTACK.
        let pos = old.script.stmts.iter().position(|s| matches!(s, St::Frame(14.))).unwrap();
        old.script.stmts.truncate(pos + 1);
        old.script.stmts.extend([
            St::Excute(vec![Ex::Raw(cmd.into())]),
            St::Excute(vec![Ex::Attack(old.hitboxes[1].to_attack_call())]),
            St::Frame(15.),
            St::Excute(vec![Ex::Clear(0)]),
        ]);
        let original_script = json!(old.script);
        let mut records = std::collections::HashMap::from([(old.move_name.clone(), old)]);
        let sources = std::collections::HashMap::from([("attack_air_hi".into(), src.clone())]);
        crate::app::restore_variant_timing(&mut records, &sources);
        let saved = &records["attack_air_hi"];
        assert_eq!(saved.hitboxes[0].active_end, 9999);
        assert_eq!(json!(saved.script), original_script);
        assert_eq!(saved.hitboxes[index].damage, 12.);
        assert_eq!(collision_rules(saved, &src, 123, &[]).unwrap().len(), 1);
    }
}

#[test]
fn variant_attack_checks_original_arguments_frame_fighter_and_costume() {
    let src = alternatives(&ATTACK.replace("10.0, 85", "6.5, 85"));
    let record = edit(&src, |hits| {
        assert_eq!(hits.len(), 2);
        hits[0].damage = 21.;
    });
    let saved: EditRecord = serde_json::from_value(json!(record)).unwrap();
    let rules = collision_rules(&saved, &src, 123, &[]).unwrap();
    let (live, missing, error, refused) = VisionaryApp::collision_rules_for(
        123, &saved.hitboxes_pristine, &saved.hitboxes, &[],
    );
    assert!(!missing && error.is_none() && !refused);
    assert_eq!(json!(live), json!(rules));
    assert_eq!(rules.len(), 1);
    let matcher = |index: usize, frame, kind, slot, injected| {
        let args = VisionaryApp::attack_args_from_hitbox(&saved.hitboxes_pristine[index]).unwrap();
        test_attack_rule(&rules, 123, 0, frame, &args, "ATTACK", injected, kind, slot)
    };
    assert_eq!(matcher(0, 8., 0, 0, false), Some((false, Some(21.))));
    assert_eq!(matcher(1, 8., 0, 0, false), None);
    assert_eq!(matcher(0, 9., 0, 0, false), None);
    assert_eq!(matcher(0, 8., 1, 0, false), None);
    assert_eq!(matcher(0, 8., 0, 1, false), None);
    assert_eq!(matcher(0, 8., 0, 0, true), None);
    assert!(saved.hitboxes.iter().all(|h| (h.active_start,h.active_end) == (9,12)));
    assert!(crate::acmd::preview_game_fn(&saved.script, "attack_air_n").contains("if powered"));
    check_package_round_trip(saved, src.clone(), 1);
    let both = edit(&src, |hits| {
        hits[0].damage = 14.;
        hits[1].damage = 12.;
    });
    check_package_round_trip(both, src, 2);
}

#[test]
fn variant_attack_refuses_one_indistinguishable_call_and_allows_explicit_group_edit() {
    let src = alternatives(ATTACK);
    let record = edit(&src, |hits| hits[0].damage = 23.);
    let (live, _, error, refused) = VisionaryApp::collision_rules_for(
        123, &record.hitboxes_pristine, &record.hitboxes, &[],
    );
    assert!(live.is_empty() && (error.is_some() || refused));
    assert!(collision_rules(&record, &src, 123, &[]).is_err());
    let both = edit(&src, |hits| hits.iter_mut().for_each(|h| h.damage = 23.));
    let rules = collision_rules(&both, &src, 123, &[]).unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].overrides.as_ref().unwrap().damage, Some(23.));
    let moved = edit(&src, |hits| hits[0].active_start += 1);
    assert!(collision_rules(&moved, &src, 123, &[]).is_err());
}

#[test]
fn variant_attack_leaves_an_unrelated_id_on_the_normal_planner() {
    let source = alternatives(ATTACK);
    let mut hits = crate::acmd::parse_acmd_script(&source.body).editor_hitboxes();
    let mut independent = hits[0].clone();
    independent.id = 7;
    hits.push(independent);
    let mut edited = hits.clone();
    edited[2].damage = 14.;
    let (rules, missing, error, refused) =
        VisionaryApp::collision_rules_for(123, &hits, &edited, &[]);
    assert!(!missing && error.is_none() && !refused);
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].hitbox_id, Some(7));
    assert!(rules[0].frame_start.is_none());
    assert!(rules[0].overrides.as_ref().unwrap().source_attack.is_none());
}

#[test]
fn variant_attack_starts_the_else_arm_at_the_branch_entry() {
    let mut src = alternatives(&ATTACK.replace("10.0, 85", "6.5, 85"));
    src.body = src.body.replace("} else {", "frame(agent.lua_state_agent, 17.0);\n} else {");
    let hits = crate::acmd::parse_acmd_script(&src.body).editor_hitboxes();
    assert_eq!(hits.iter().map(|h| h.active_start).collect::<Vec<_>>(), [9,9]);
}

fn preserved(rules: &[HitboxRuleWire], frame: f32, costume: i32) -> Vec<i32> {
    let scoped: Vec<_> = rules.iter().map(|r| (0, &[0u8][..], r)).collect();
    test_preserved_attack_ids(&scoped, 123, frame, 0, costume)
}

#[test]
fn one_frame_advance_keeps_the_five_native_node_ranges_after_reload() {
    let bones = ["mouth", "neck6", "neck8", "lipd3", "lipu3"];
    let nodes = |status: &str| bones.iter().map(|bone| {
        format!("macros::HIT_NODE(agent, Hash40::new(\"{bone}\"), *HIT_STATUS_{status});")
    }).collect::<Vec<_>>().join("\n");
    let src = source(&[(7, &format!("{ATTACK}\n{}", nodes("XLU"))),
        (10, &format!("{CLEAR_ALL}\n{}", nodes("NORMAL")))]);
    let native = crate::acmd::parse_acmd_script(&src.body);
    let old = native.to_hurtboxes().0;
    let mut record = edit(&src, |hits| {
        hits[0].active_start = 6;
        hits[0].active_end = 11;
    });
    for bone in bones {
        let target = HurtTarget::Bone(bone.to_owned());
        record.script.replace_native_hurtbox_range_matching(
            &old, 6, 11, HurtboxStatus::Xlu, |candidate| candidate == &target,
        ).unwrap();
    }
    let saved: EditRecord = serde_json::from_value(json!(record)).unwrap();
    let rules = collision_rules(&saved, &src, 123, &[]).unwrap();
    assert_eq!(json!(rules), json!(collision_rules(&record, &src, 123, &[]).unwrap()));
    assert_eq!(rules.len(), 9);
    assert!(preserved(&rules, 8.0, 0).is_empty()); // no guard needed before F10
    assert_eq!(preserved(&rules, 9.0, 0), [0]); // native clear_all at F10
    assert!(preserved(&rules, 9.0, 1).is_empty());
    assert!(preserved(&rules, 11.0, 0).is_empty());
    let hurt: Vec<_> = rules.iter().filter(|r| r.category == CAT_HURT).collect();
    assert_eq!(hurt.len(), 5);
    for bone in bones {
        let key = VisionaryApp::hurtbox_target_key(&HurtTarget::Bone(bone.into()));
        let inj = hurt.iter().find(|r| r.hitbox_id == Some(key)).unwrap().inject.as_ref().unwrap();
        assert_eq!(inj.command.as_deref(), Some("HURT_RANGE_NATIVE"));
        assert_eq!(inj.frame, 5.);
        assert_eq!(inj.args[2], crate::game_link::LuaArgWire::Num(11.));
    }
    check_package_round_trip(saved, src, 9);
}

fn check_package_round_trip(record: EditRecord, source: MoveSourceSnapshot, expected: usize) {
    use crate::mod_project::{AcmdEdits, ScopedAcmdEdits};
    use crate::roster::{edit_scope::EditScope, RosterKey};
    let binding = CancelBinding {
        scope: EditScope { key: RosterKey::fighter("packun"), fighter: "packun".into(), slots: vec![0] },
        authored_name_id: None,
    };
    let mut edits = AcmdEdits::default();
    edits.move_sources.insert(record.move_name.clone(), source);
    edits.acmd.insert(record.move_name.clone(), record);
    let mut project = ModProjectFile {
        version: 25, name: "Timing".into(), fighters: Default::default(), roster: Default::default(),
    };
    project.fighters.entry("packun".into()).or_default().scoped_acmd.push(
        ScopedAcmdEdits { binding: binding.clone(), edits },
    );
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("modproject.json");
    let mut registry = super::nro3::compose::Registry::default();
    let mut previous = None;
    for version in [24, 25] {
        project.version = version;
        let input = serde_json::to_vec(&project).unwrap();
        std::fs::write(&path, &input).unwrap();
        let mut loaded: ModProjectFile = serde_json::from_slice(&input).unwrap();
        loaded.migrate().unwrap();
        let snapshot = build_snapshot(&loaded, |owner| owner == &binding, Vec::new()).unwrap();
        assert_eq!(snapshot["hitbox_rules_scoped"].as_array().unwrap().len(), expected);
        let root = temp.path().join(version.to_string());
        std::fs::create_dir(&root).unwrap();
        let (package, _) = shared_export::package(&path, &root, snapshot, None, &loaded).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), input);
        let bytes = serde_json::to_vec_pretty(&package).unwrap();
        if let Some(first) = &previous { assert_eq!(first, &bytes); }
        let message = registry.insert(package, bytes.len()).unwrap();
        assert!(message.starts_with(if version == 24 { "registered " } else { "duplicate " }));
        previous = Some(bytes);
    }
    let (active, _) = registry.plan().unwrap();
    assert_eq!(active["hitbox_rules_scoped"].as_array().unwrap().len(), expected);
}

#[test]
fn one_frame_moves_suppress_only_the_native_attack_and_clear_once() {
    let src = source(&[(7, ATTACK), (10, CLEAR_ALL)]);
    for start in [5, 6, 8, 9] {
        let rec = edit(&src, |hits| hits[0].active_start = start);
        let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
        let (live, missing, err, refused) = VisionaryApp::collision_rules_for(
            123, &rec.hitboxes_pristine, &rec.hitboxes, &[],
        );
        assert_eq!((missing, err, refused), (false, None, false));
        assert_eq!(json!(live), json!(rules));
        let events: Vec<_> = rules.iter().filter_map(|r| r.inject.as_ref()).collect();
        assert_eq!(events.len(), 2);
        let spawn = events[0];
        assert_eq!(spawn.command.as_deref(), Some("ATTACK"));
        assert_eq!(spawn.args.len(), 36);
        assert_eq!(spawn.frame, (start - 1) as f32);
        assert_eq!(events[1].command.as_deref(), Some("ATTACK_CLEAR_ID"));
        assert_eq!(events[1].frame, 9.);
        let select = |at, injected| test_attack_rule(
            &rules, 123, 0, at, &spawn.args, "ATTACK", injected, 0, 0,
        );
        assert_eq!(select(6., false), Some((true, None)));
        assert_eq!(select(spawn.frame, false), None);
        assert_eq!(select(6., true), None); // even if one tick crosses both starts
    }
}

#[test]
fn deleting_either_adjacent_phase_never_reinjects_the_other() {
    let late = ATTACK.replace("10.0, 85", "5.0, 85");
    let src = source(&[(6, ATTACK), (7, &late), (10, CLEAR_ALL)]);
    for removed in [0, 1] {
        let rec = edit(&src, |hits| { hits.remove(removed); });
        let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
        assert_eq!(rules.iter().filter(|r| r.suppress).count(), 1);
        assert!(!rules.iter().any(|r| r.category == 0 && r.inject.is_some()));
        let clears: Vec<_> = rules.iter().filter(|r| r.category == CAT_ATTACK_LIFETIME)
            .map(|r| r.inject.as_ref().unwrap().frame).collect();
        assert_eq!(clears, if removed == 1 { vec![6.] } else { vec![] });
        let select = |at| test_attack_rule(&rules, 123, 0, at, &[], "ATTACK", false, 0, 0);
        assert_eq!(select(5. + removed as f32), Some((true, None)));
        assert_eq!(select(6. - removed as f32), None);
    }
    let repeated = source(&[(6, ATTACK), (7, ATTACK), (10, CLEAR_ALL)]);
    let rec = edit(&repeated, |hits| { hits.remove(0); });
    assert!(collision_rules(&rec, &repeated, 123, &[]).unwrap_err().is::<AmbiguousAttack>());
}

#[test]
fn ordinary_extension_cannot_cross_a_native_clear_of_its_own_id() {
    let src = source(&[(7, ATTACK), (10, CLEAR_ZERO)]);
    for start in [7, 5, 6, 8] {
        let rec = edit(&src, |hits| {
            hits[0].active_start = start;
            hits[0].active_end = 11;
        });
        let error = collision_rules(&rec, &src, 123, &[]).unwrap_err();
        assert!(error.to_string().contains("clear(0)"), "{error}");
        assert!(!can_replace_attack_script(&error, &rec.hitboxes));
        assert!(VisionaryApp::live_clear_protections(&rec.hitboxes, &src.body).is_err());
    }
    let rec = edit(&src, |hits| hits[0].damage += 1.);
    assert_eq!(collision_rules(&rec, &src, 123, &[]).unwrap().len(), 1);
    let other = source(&[(7, ATTACK), (9, "AttackModule::clear(agent.module_accessor, 1, false);"), (10, CLEAR_ALL)]);
    let rec = edit(&other, |hits| hits[0].active_end = 11);
    assert!(collision_rules(&rec, &other, 123, &[]).is_ok());
    assert!(VisionaryApp::live_clear_protections(&rec.hitboxes, &other.body).is_ok());
}

#[test]
fn advancing_across_an_earlier_global_clear_protects_only_the_new_window() {
    let src = source(&[(6, CLEAR_ALL), (7, ATTACK), (10, CLEAR_ALL)]);
    let rec = edit(&src, |hits| hits[0].active_start = 5);
    let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
    assert_eq!(preserved(&rules, 5., 0), [0]);
    assert!(preserved(&rules, 3., 0).is_empty());
    assert!(preserved(&rules, 9., 0).is_empty());

    let late = edit(&src, |hits| {
        hits[0].active_start = 12;
        hits[0].active_end = 13;
    });
    let rules = collision_rules(&late, &src, 123, &[]).unwrap();
    assert!(preserved(&rules, 9., 0).is_empty()); // no occupant at the native clear
    assert_eq!(preserved(&rules, 11., 0), [0]);
    assert!(preserved(&rules, 13., 0).is_empty());
}

#[test]
fn missing_or_duplicate_parts_never_validate_as_a_move() {
    let src = source(&[(6, CLEAR_ALL), (7, ATTACK), (10, CLEAR_ALL)]);
    let rec = edit(&src, |hits| hits[0].active_start = 6);
    let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
    let validate = |plan: &[HitboxRuleWire]| {
        verify_moved_attack(plan, &rec.hitboxes_pristine[0], &rec.hitboxes[0], true)
    };
    assert_eq!(rules.len(), 4);
    validate(&rules).unwrap();
    for i in 0..rules.len() {
        let mut bad = rules.clone();
        bad.remove(i);
        assert!(validate(&bad).is_err());
        let mut duplicate = rules.clone();
        duplicate.push(rules[i].clone());
        assert!(validate(&duplicate).is_err());
    }
    let mut unsigned = rules.clone();
    unsigned.iter_mut().find(|r| r.suppress).unwrap().overrides = None;
    assert!(validate(&unsigned).is_err());
    let missing = MoveSourceSnapshot { body: String::new(), captures: vec![] };
    assert!(collision_rules(&rec, &missing, 123, &[]).unwrap_err().to_string().contains("missing original"));
}

#[test]
fn native_clear_at_a_boundary_distinguishes_a_retained_spawn_from_an_injection() {
    let src = source(&[(7, &format!("{CLEAR_ZERO}\n{ATTACK}")), (10, CLEAR_ALL)]);
    let kept = edit(&src, |hits| hits[0].damage += 1.);
    assert!(collision_rules(&kept, &src, 123, &[]).is_ok());
    let moved = edit(&src, |hits| hits[0].active_start = 6);
    let err = collision_rules(&moved, &src, 123, &[]).unwrap_err().to_string();
    assert!(err.contains("clear(0) at F7"), "{err}");

    let same_frame = source(&[(7, &format!("{ATTACK}\n{CLEAR_ZERO}"))]);
    let longer = edit(&same_frame, |hits| hits[0].active_end = 9);
    assert!(VisionaryApp::live_clear_protections(&longer.hitboxes, &same_frame.body)
        .unwrap_err().contains("clear(0) at F7"));

    let src = source(&[(7, ATTACK), (10, CLEAR_ZERO)]);
    let valid = edit(&src, |hits| hits[0].active_start = 6);
    assert!(collision_rules(&valid, &src, 123, &[]).is_ok()); // clear at end + 1
    let moved = edit(&src, |hits| {
        hits[0].active_start = 10;
        hits[0].active_end = 12;
    });
    let err = collision_rules(&moved, &src, 123, &[]).unwrap_err().to_string();
    assert!(err.contains("clear(0) at F10"), "{err}");
}

#[test]
fn live_reopened_bank_and_standalone_agree_on_native_clears() {
    use super::super::edit_consistency_tests::editor;
    for clear in [CLEAR_ALL, CLEAR_ZERO] {
        let src = source(&[(7, ATTACK), (10, clear)]);
        let mut app = editor();
        let name = "attack_air_hi";
        let selected = app.state.selected_move.as_mut().unwrap();
        selected.name = name.into();
        selected.hash = VisionaryApp::motion_hash_from_name(name);
        let key = app.current_move_key().unwrap();
        app.state.script = crate::acmd::parse_acmd_script(&src.body);
        app.state.hitboxes_pristine = app.state.script.editor_hitboxes();
        app.state.hitboxes = app.state.hitboxes_pristine.clone();
        app.state.hitboxes[0].active_start = 6;
        app.state.hitboxes[0].active_end = 11;
        app.move_source_cache.insert(key.clone(), src);
        app.push_hitbox_rules();

        let mut saved: ModProjectFile = serde_json::from_value(json!(app.build_project())).unwrap();
        let snapshot = build_snapshot(&saved, |_| true, Vec::new());
        let mut reopened = editor();
        reopened.active_acmd_binding = None;
        reopened.state.selected_move = None;
        reopened.state.selected_fighter = None;
        let banks = saved.fighters.remove("mario").unwrap().scoped_acmd;
        assert_eq!(banks[0].edits.acmd[name].hitboxes[0].active_start, 6);
        reopened.scoped_acmd_banks.insert("mario".into(), banks);
        reopened.open_acmd_workspace("mario", 0);
        reopened.rebuilding_project_live = true;
        let errors = reopened.push_all_saved_hitbox_rules();
        if clear == CLEAR_ALL {
            assert!(errors.is_empty(), "{errors:?}");
            let live = &app.hitbox_rules_store[&key];
            assert_eq!(live.len(), 4);
            assert_eq!(json!(reopened.hitbox_rules_store[&key]), json!(live));
            let mut scoped: Vec<_> = live.iter().map(|r| scoped_wire(0, &[0], r).unwrap()).collect();
            crate::rule_identity::order_hits(&mut scoped);
            assert_eq!(snapshot.unwrap()["hitbox_rules_scoped"], json!(scoped));
        } else {
            let reason = "clear(0) at F10";
            assert!(app.state.status.contains(reason));
            assert!(errors.iter().any(|e| e.contains(reason)));
            assert!(format!("{:#}", snapshot.unwrap_err()).contains(reason));
            assert!(!app.hitbox_rules_store.contains_key(&key));
            assert!(!reopened.hitbox_rules_store.contains_key(&key));
        }
    }
}

#[test]
fn raw_single_slot_clears_are_checked_without_rewriting_the_source() {
    for call in [
        "AttackModule::clear(agent.module_accessor, 0x0, false);",
        "AttackModule::clear (agent.module_accessor, 0, false);",
        "AttackModule::clear(agent.module_accessor, index, false);",
        CLEAR_ZERO,
    ] {
        let mut src = source(&[(7, ATTACK), (8, call), (10, CLEAR_ALL)]);
        if call == CLEAR_ZERO {
            src.body = src.body.replace(&format!("if macros::is_excute(agent) {{\n{call}\n}}"), call);
        }
        let rec = edit(&src, |hits| hits[0].active_start = 6);
        let err = collision_rules(&rec, &src, 123, &[]).unwrap_err();
        assert!(err.to_string().contains("F8"), "{err}");
        assert!(VisionaryApp::live_clear_protections(&rec.hitboxes, &src.body).unwrap_err().contains("F8"));
        let untouched = edit(&src, |hits| hits[0].damage += 1.);
        assert!(collision_rules(&untouched, &src, 123, &[]).is_ok());
    }
    let other = "AttackModule::clear (agent.module_accessor, 0x1, false);";
    let src = source(&[(7, ATTACK), (8, other), (10, CLEAR_ALL)]);
    let rec = edit(&src, |hits| hits[0].active_start = 6);
    assert!(collision_rules(&rec, &src, 123, &[]).is_ok());
}

#[test]
fn same_frame_global_clear_obeys_native_call_order() {
    for after in [true, false] {
        let calls = if after { format!("{ATTACK}\n{CLEAR_ALL}") } else { format!("{CLEAR_ALL}\n{ATTACK}") };
        let src = source(&[(7, &calls), (8, CLEAR_ALL)]);
        let rec = edit(&src, |hits| hits[0].active_end = 9);
        let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
        assert_eq!(preserved(&rules, 6., 0), if after { vec![0] } else { vec![] });
        assert_eq!(preserved(&rules, 7., 0), [0]);
        assert!(preserved(&rules, 9., 0).is_empty());
    }
}

#[test]
fn a_move_with_no_intervening_global_clear_needs_no_protection() {
    let src = source(&[(7, ATTACK), (10, CLEAR_ALL)]);
    let rec = edit(&src, |hits| hits[0].active_start = 6);
    let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
    assert_eq!(rules.len(), 3); // suppression, spawn, clear
    assert!(preserved(&rules, 5., 0).is_empty());
}

#[test]
fn first_frame_conflict_does_not_link_different_parts() {
    use super::nro3::compose;
    let second = ATTACK.replace("agent, 0, 0,", "agent, 1, 1,");
    let src = source(&[(1, CLEAR_ALL), (2, &format!("{ATTACK}\n{second}")), (5, CLEAR_ALL)]);
    let moved = edit(&src, |hits| {
        for h in hits { h.active_start = 1; }
    });
    let other = edit(&src, |hits| hits[0].damage += 1.);
    let mut registry = compose::Registry::default();
    let mut expected = Vec::new();
    for (id, rec) in [(1, moved), (2, other)] {
        let mut snapshot = compose::empty();
        let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
        let mut rows = Vec::new();
        for r in &rules {
            let wire = scoped_wire(0, &[0], r).unwrap();
            let slot = r.hitbox_id.or_else(|| r.inject.as_ref()?.args.first()?.as_i64().map(|n| n as u64));
            if id == 1 && slot == Some(1) { expected.push(wire.clone()); }
            rows.push(wire);
        }
        snapshot["hitbox_rules_scoped"] = json!(rows);
        let package = json!({"abi":1,"id":format!("{id:032x}"),"requires":["runtime-v1"],"rules":snapshot});
        let len = package.to_string().len();
        registry.insert(package, len).unwrap();
    }
    let (out, notes) = registry.plan().unwrap();
    assert!(!notes.is_empty());
    let remaining = out["hitbox_rules_scoped"].as_array().unwrap();
    assert_eq!(expected.len(), 4);
    assert_eq!(remaining.len(), expected.len());
    assert!(expected.iter().all(|r| remaining.contains(r)));
}
