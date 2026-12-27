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
        assert!(VisionaryApp::live_phase_error(&rec.hitboxes, &src.body).is_some());
    }
    let rec = edit(&src, |hits| hits[0].damage += 1.);
    assert_eq!(collision_rules(&rec, &src, 123, &[]).unwrap().len(), 1);
    let other = source(&[(7, ATTACK), (9, "AttackModule::clear(agent.module_accessor, 1, false);"), (10, CLEAR_ALL)]);
    let rec = edit(&other, |hits| hits[0].active_end = 11);
    assert!(collision_rules(&rec, &other, 123, &[]).is_ok());
    assert!(VisionaryApp::live_phase_error(&rec.hitboxes, &other.body).is_none());
}

#[test]
fn advancing_across_an_earlier_global_clear_protects_only_the_new_window() {
    let src = source(&[(6, CLEAR_ALL), (7, ATTACK), (10, CLEAR_ALL)]);
    let rec = edit(&src, |hits| hits[0].active_start = 5);
    let rules = collision_rules(&rec, &src, 123, &[]).unwrap();
    assert_eq!(preserved(&rules, 5., 0), [0]);
    assert!(preserved(&rules, 3., 0).is_empty());
    assert!(preserved(&rules, 9., 0).is_empty());
}
