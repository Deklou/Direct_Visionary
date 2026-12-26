use super::*;
use crate::cancel_rules::CancelBinding;
use crate::data::{FighterEntry, FighterSource};
use crate::mod_project::{AdditionalHitstunEdit, AnimationSpeedEdit, AnimationSpeedRange, AttackerHitlagEdit, ShieldPushbackEdit, ShieldstunEdit};
use crate::self_damage::{Edit as SelfDamageEdit, Source};

const MOTION: u64 = 0x1234;
const OTHER_MOTION: u64 = 0x5678;

pub(super) fn editor() -> VisionaryApp {
    let mut app = VisionaryApp::initial_state(
        egui::Context::default(),
        Default::default(),
        None,
        Vec::new(),
        Default::default(),
        false,
    );
    for fighter in ["mario", "luigi"] {
        app.state.fighters.push(FighterEntry {
            name: fighter.into(),
            display_name: fighter.into(),
            param_path: PathBuf::new(),
            slots: vec![0],
            fighter_dir: PathBuf::new(),
            source: FighterSource::DataRoot,
        });
        app.cancel_base_slots.insert(fighter.into(), vec![0]);
    }
    app.state.selected_fighter = Some(0);
    app.state.selected_move = Some(MoveEntry {
        name: "attack_11".into(),
        hash: MOTION,
        frame_count: 30,
        anim_path: None,
    });
    app.state.total_frames = 30;
    app.active_acmd_binding = Some(app.acmd_binding_for_slot("mario", 0).expect("verified Mario owner"));
    assert!(app.self_damage_context().is_some());
    let hitbox = Hitbox {
        id: 0,
        part: 0,
        category: 0,
        func: "ATTACK".into(),
        active_start: 4,
        active_end: 7,
        ..Default::default()
    };
    app.state.hitboxes = vec![hitbox.clone()];
    app.state.hitboxes_pristine = vec![hitbox];
    app
}

fn speed(binding: CancelBinding, motion: u64) -> AnimationSpeedEdit {
    AnimationSpeedEdit {
        binding,
        motion,
        ranges: vec![AnimationSpeedRange { start: 5, end: 9, speed: 2.0 }],
    }
}

// Exercise the real frame-history transaction and restore path. The other move
// and fighter must survive both undo and redo, even when they share the same family.
fn history_round_trip<E: Clone + std::fmt::Debug + PartialEq>(
    store: fn(&mut VisionaryApp) -> &mut Vec<E>,
    make_edit: fn(CancelBinding, u64) -> E,
) {
    let mut app = editor();
    let owner = app.active_acmd_binding.clone().unwrap();
    let other_owner = app.acmd_binding_for_slot("luigi", 0).unwrap();
    let unrelated = vec![
        make_edit(owner.clone(), OTHER_MOTION),
        make_edit(other_owner, MOTION),
    ];
    *store(&mut app) = unrelated.clone();

    app.begin_history_frame();
    let mut edited = unrelated.clone();
    edited.push(make_edit(owner, MOTION));
    *store(&mut app) = edited.clone();
    app.finish_history_frame();

    assert!(app.has_undo(), "specialized edit must create an undo entry");
    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(*store(&mut app), unrelated);
    assert!(app.has_redo());
    app.apply_history_action(HistoryAction::Redo);
    assert_eq!(*store(&mut app), edited);
    assert!(app.has_undo());
}

#[test]
fn edit_consistency_animation_speed_history() {
    history_round_trip(|app| &mut app.animation_speed_edits, speed);
}

#[test]
fn last_edited_move_tracks_speed_edit_not_browsing() {
    let mut app = editor();
    app.begin_history_frame();
    app.finish_history_frame();
    assert_eq!(app.last_edited_move, None);

    let owner = app.active_acmd_binding.clone().unwrap();
    app.begin_history_frame();
    app.animation_speed_edits.push(speed(owner, MOTION));
    app.finish_history_frame();
    let mario = ("mario".to_string(), 0, "attack_11".to_string());
    assert_eq!(app.last_edited_move, Some(mario.clone()));

    app.begin_history_frame();
    app.state.selected_fighter = Some(1);
    app.active_acmd_binding = app.acmd_binding_for_slot("luigi", 0);
    app.finish_history_frame();
    assert_eq!(app.last_edited_move, Some(mario.clone()));

    app.begin_history_frame();
    app.finish_history_frame();
    assert_eq!(app.last_edited_move, Some(mario));

    let owner = app.active_acmd_binding.clone().unwrap();
    app.begin_history_frame();
    app.animation_speed_edits.push(speed(owner, MOTION));
    app.finish_history_frame();
    assert_eq!(app.last_edited_move, Some(("luigi".into(), 0, "attack_11".into())));
}

fn additional_hitstun(binding: CancelBinding, motion: u64) -> AdditionalHitstunEdit {
    let hb = Hitbox::default();
    AdditionalHitstunEdit {
        absolute: false, injected: false,
        binding, motion, hitbox_id: 0, active_start: 4, active_end: 7,
        source_attack: [hb.damage, hb.angle as f32, hb.kb_scaling as f32, hb.fkb as f32, hb.kb_base as f32],
        frames: 10.0,
    }
}

#[test]
fn edit_consistency_additional_hitstun_history() {
    history_round_trip(|app| &mut app.additional_hitstun_edits, additional_hitstun);
}

#[test]
fn edit_consistency_additional_hitstun_moved_spawn() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let owner = app.active_acmd_binding.clone().unwrap();
    let edit = additional_hitstun(owner, MOTION);
    app.additional_hitstun_edits.push(edit.clone());
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    app.begin_history_frame();
    app.state.hitboxes[0].active_start += 1;
    app.commit_current_edits();
    app.finish_history_frame();
    assert!(app.additional_hitstun_wire_rules().is_empty());
    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    app.apply_history_action(HistoryAction::Redo);
    assert!(app.additional_hitstun_wire_rules().is_empty());
    assert_eq!(app.additional_hitstun_edits, vec![edit]);
}

#[test]
fn edit_consistency_additional_hitstun_duration_changes() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let owner = app.active_acmd_binding.clone().unwrap();
    let edit = additional_hitstun(owner, MOTION);
    app.additional_hitstun_edits.push(edit.clone());
    app.begin_history_frame();
    app.state.hitboxes[0].active_end += 2;
    app.commit_current_edits();
    app.finish_history_frame();
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    app.apply_history_action(HistoryAction::Redo);
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    assert_eq!(app.additional_hitstun_edits, vec![edit]);
}

#[test]
fn edit_consistency_throw_hitstun_coexists_with_attack_and_excludes_catch() {
    for fighter in ["marth", "mario", "koopa", "gaogaen", "trail"] {
        let mut app = editor();
        app.state.fighters[0].name = fighter.into();
        app.cancel_base_slots.insert(fighter.into(), vec![0]);
        let owner = app.acmd_binding_for_slot(fighter, 0).unwrap();
        app.active_acmd_binding = Some(owner.clone());
        let motion = hash40::hash40("throw_lw").0;
        let selected = app.state.selected_move.as_mut().unwrap();
        selected.name = "throw_lw".into();
        selected.hash = motion;
        assert_eq!(app.current_motion_hash(), Some(motion));

        let mut absolute = additional_hitstun(owner.clone(), motion);
        absolute.absolute = true;
        absolute.active_end = u32::MAX;
        let throw = Hitbox {
            category: crate::data::CAT_ABS, func: "ATTACK_ABS".into(),
            id: 0, active_start: 4, active_end: u32::MAX,
            abs: Some(crate::data::AbsExtras {
                kind: "FIGHTER_ATTACK_ABSOLUTE_KIND_THROW".into(), unknowns: (1.0, 0.0, true),
            }),
            ..Default::default()
        };
        let mut catch = throw.clone();
        catch.abs.as_mut().unwrap().kind = "FIGHTER_ATTACK_ABSOLUTE_KIND_CATCH".into();
        app.state.hitboxes.extend([throw.clone(), catch.clone()]);
        app.state.hitboxes_pristine.extend([throw, catch]);
        app.additional_hitstun_edits.extend([additional_hitstun(owner, motion), absolute]);
        let rules = app.additional_hitstun_wire_rules();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|(_, _, rule)| rule.func.as_deref() == Some("ATTACK_ABS")));
        assert!(rules.iter().any(|(_, _, rule)| rule.func.as_deref() == Some("ATTACK")));
        assert!(app.additional_hitstun_controls(1).is_some());
        assert!(app.additional_hitstun_controls(2).is_none());
        app.state.hitboxes[1].active_start += 1;
        let rules = app.additional_hitstun_wire_rules();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].2.func.as_deref(), Some("ATTACK"));
    }
}

#[test]
fn edit_consistency_attacker_hitlag_history() {
    history_round_trip(|app| &mut app.attacker_hitlag_edits, |binding, motion| AttackerHitlagEdit {
        injected: false,
        binding, motion, hitbox_id: 0, active_start: 4, active_end: 7, multiplier: 0.5,
    });
}

#[test]
fn edit_consistency_self_damage_history() {
    history_round_trip(|app| &mut app.self_damage_edits, |binding, motion| SelfDamageEdit {
        binding, motion, source: Source::Added { id: 1, frame: 5, interval: 1, count: 1 }, amount: 4.0,
    });
}

#[test]
fn edit_consistency_shieldstun_history() {
    history_round_trip(|app| &mut app.shieldstun_edits, |binding, motion| ShieldstunEdit {
        binding, motion, multiplier: 2.0,
    });
}

#[test]
fn edit_consistency_shield_pushback_history() {
    history_round_trip(|app| &mut app.shield_pushback_edits, |binding, motion| ShieldPushbackEdit {
        binding, motion, multiplier: 2.0,
    });
}

#[test]
fn edit_consistency_reset_of_saved_speed_can_be_undone() {
    let mut app = editor();
    let owner = app.active_acmd_binding.clone().unwrap();
    let other = speed(owner.clone(), OTHER_MOTION);
    let current = speed(owner, MOTION);
    app.animation_speed_edits = vec![other.clone(), current.clone()];
    assert!(app.current_move_has_edits());

    app.begin_history_frame();
    app.restore_current_move_edits();
    app.finish_history_frame();

    assert_eq!(app.animation_speed_edits, vec![other.clone()]);
    assert!(app.has_undo(), "reset must create an undo entry");
    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.animation_speed_edits, vec![other.clone(), current]);
    app.apply_history_action(HistoryAction::Redo);
    assert_eq!(app.animation_speed_edits, vec![other]);
}

#[test]
fn edit_consistency_reset_does_not_restore_saved_speed_from_session_baseline() {
    let mut app = editor();
    let owner = app.active_acmd_binding.clone().unwrap();
    let saved = speed(owner, MOTION);
    app.animation_speed_edits = vec![saved.clone()];

    app.begin_history_frame();
    app.animation_speed_edits[0].ranges[0].speed = 3.0;
    app.finish_history_frame();
    assert!(app.has_undo());
    let modified = app.animation_speed_edits.clone();

    app.begin_history_frame();
    app.restore_current_move_edits();
    app.finish_history_frame();
    assert!(app.animation_speed_edits.is_empty());
    assert!(app.animation_speed_wire_rules().is_empty());

    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.animation_speed_edits, modified);
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.animation_speed_edits, vec![saved]);
    app.apply_history_action(HistoryAction::Redo);
    app.apply_history_action(HistoryAction::Redo);
    assert!(app.animation_speed_edits.is_empty());
}

#[test]
fn edit_consistency_speed_and_shieldstun_undo_independently() {
    let mut app = editor();
    let owner = app.active_acmd_binding.clone().unwrap();
    app.begin_history_frame();
    app.animation_speed_edits.push(speed(owner.clone(), MOTION));
    app.finish_history_frame();

    app.begin_history_frame();
    app.shieldstun_edits.push(ShieldstunEdit {
        binding: owner, motion: MOTION, multiplier: 2.0,
    });
    app.finish_history_frame();
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
    assert_eq!(app.shieldstun_wire_rules().len(), 1);

    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
    assert!(app.shieldstun_wire_rules().is_empty());
    app.apply_history_action(HistoryAction::Undo);
    assert!(app.animation_speed_wire_rules().is_empty());
    app.apply_history_action(HistoryAction::Redo);
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
    assert!(app.shieldstun_wire_rules().is_empty());
    app.apply_history_action(HistoryAction::Redo);
    assert_eq!(app.shieldstun_wire_rules().len(), 1);
}

fn independent_hitlag(binding: CancelBinding, motion: u64) -> AttackerHitlagEdit {
    AttackerHitlagEdit {
        injected: false,
        binding, motion, hitbox_id: 0, active_start: 4, active_end: 7, multiplier: 0.5,
    }
}

// Save a structural collision change through the editor, then leave the move.
// Keep a second collision so deletion cannot be mistaken for an unloaded move.
fn hitlag_after_structural_change(delete: bool, park_owner: bool) {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let owner = app.active_acmd_binding.clone().unwrap();
    let other_owner = app.acmd_binding_for_slot("luigi", 0).unwrap();
    let original = app.state.hitboxes[0].clone();
    let mut surviving = original.clone();
    surviving.id = 1;
    app.state.hitboxes.push(surviving.clone());
    app.state.hitboxes_pristine.push(surviving);
    app.attacker_hitlag_edits = vec![
        independent_hitlag(owner.clone(), MOTION),
        independent_hitlag(other_owner, OTHER_MOTION),
    ];
    assert_eq!(app.attacker_hitlag_wire_rules().len(), 2);

    if delete {
        app.state.hitboxes.remove(0);
    } else {
        app.state.hitboxes[0].active_start = 10;
        app.state.hitboxes[0].active_end = 13;
    }
    app.commit_current_edits();
    let record = &app.state.edit_log.entries["mario"][&format!("0x{MOTION:x}")];
    assert_eq!(record.hitboxes, app.state.hitboxes);
    assert_eq!(app.attacker_hitlag_wire_rules().len(), 1,
        "an incompatible phase must already be inactive while selected");

    // Simulate the selection boundary without asset loading or asynchronous fetching.
    // The edit record and bank operations above/below are the real editor paths.
    if park_owner {
        app.park_acmd_workspace();
        app.open_acmd_workspace("luigi", 0);
        app.state.selected_fighter = Some(1);
        assert!(app.scoped_acmd_banks["mario"].iter().any(|bank| bank.binding == owner));
    }
    app.state.selected_move = Some(MoveEntry {
        name: format!("0x{OTHER_MOTION:x}"),
        hash: OTHER_MOTION,
        frame_count: 30,
        anim_path: None,
    });
    app.state.hitboxes = vec![original.clone()];
    app.state.hitboxes_pristine = vec![original];
    let rules = app.attacker_hitlag_wire_rules();
    assert!(rules.iter().any(|(kind, _, rule)| Some(*kind) == fighter_kind_id("luigi")
        && rule.motion == OTHER_MOTION), "the valid independent rule must survive");
    assert!(!rules.iter().any(|(kind, _, rule)| Some(*kind) == fighter_kind_id("mario")
        && rule.motion == MOTION), "leaving the move must not reactivate the stale phase");
}

#[test]
fn edit_consistency_retimed_hitlag_stays_inactive_after_move_switch() {
    hitlag_after_structural_change(false, false);
}

#[test]
fn edit_consistency_deleted_hitlag_stays_inactive_after_move_switch() {
    hitlag_after_structural_change(true, false);
}

#[test]
fn edit_consistency_deleted_hitlag_stays_inactive_in_parked_bank() {
    hitlag_after_structural_change(true, true);
}

#[test]
fn edit_consistency_last_deleted_hitbox_survives_json_round_trip() {
    let mut app = editor();
    let name = format!("0x{MOTION:x}");
    app.state.selected_move.as_mut().unwrap().name = name.clone();
    let owner = app.active_acmd_binding.clone().unwrap();
    let edit = independent_hitlag(owner.clone(), MOTION);
    app.attacker_hitlag_edits.push(edit.clone());
    assert_eq!(app.attacker_hitlag_wire_rules().len(), 1);
    app.state.hitboxes.clear();
    let project = app.build_project();
    let json = serde_json::to_string(&project).unwrap();
    let mut decoded: crate::mod_project::ModProjectFile = serde_json::from_str(&json).unwrap();
    let fighter = decoded.fighters.remove("mario").unwrap();
    assert_eq!(fighter.attacker_hitlag, vec![edit]);
    let bank = fighter.scoped_acmd.iter().find(|bank| bank.binding == owner).unwrap();
    let record = &bank.edits.acmd[&name];
    assert!(record.hitboxes.is_empty(), "deletion of the last collision must be saved");
    assert_eq!(record.hitboxes_pristine.len(), 1);

    // Rehydrate just the persisted rule inputs, without project loading side effects.
    let mut reopened = editor();
    reopened.active_acmd_binding = None;
    reopened.state.selected_move = None;
    reopened.state.selected_fighter = None;
    reopened.attacker_hitlag_edits = fighter.attacker_hitlag;
    reopened.scoped_acmd_banks.insert("mario".into(), fighter.scoped_acmd);
    assert!(reopened.attacker_hitlag_wire_rules().is_empty());
    reopened.open_acmd_workspace("mario", 0);
    reopened.state.selected_fighter = Some(0);
    reopened.state.selected_move = Some(MoveEntry {
        name, hash: MOTION, frame_count: 30, anim_path: None,
    });
    assert!(reopened.apply_saved_hitbox_edits_to_current());
    assert!(reopened.state.hitboxes.is_empty());
    assert!(reopened.attacker_hitlag_wire_rules().is_empty());
}

#[test]
fn edit_consistency_hitlag_returns_on_undo_and_stays_inactive_on_redo() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let owner = app.active_acmd_binding.clone().unwrap();
    app.attacker_hitlag_edits.push(independent_hitlag(owner, MOTION));

    app.begin_history_frame();
    app.state.hitboxes.clear();
    app.commit_current_edits();
    app.finish_history_frame();
    assert!(app.attacker_hitlag_wire_rules().is_empty());

    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.attacker_hitlag_wire_rules().len(), 1);
    app.apply_history_action(HistoryAction::Redo);
    assert!(app.attacker_hitlag_wire_rules().is_empty());
    assert_eq!(app.attacker_hitlag_edits.len(), 1, "keep authored hitlag for undo");
}

#[test]
fn edit_consistency_native_rate_undo_rebuilds_wire_alongside_custom_speed() {
    use crate::data::AcmdStmt;
    let mut app = editor();
    app.state.script.stmts = vec![AcmdStmt::Frame(4.0), AcmdStmt::MotionRate(1.0)];
    app.state.motion_rate_pristine = app.state.script.motion_rate_events();
    let owner = app.active_acmd_binding.clone().unwrap();
    app.animation_speed_edits.push(speed(owner, MOTION));
    app.push_motion_rate_rules();
    let key = format!("{}#rate", app.current_move_key().unwrap());
    assert!(!app.hitbox_rules_store.contains_key(&key));
    app.begin_history_frame();
    *app.state.script.motion_rate_mut(1).unwrap() = 0.5;
    app.push_motion_rate_rules();
    app.finish_history_frame();
    let changed = serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap();
    assert_eq!(changed[0]["overrides"]["motion_rate"], 0.5);
    app.apply_history_action(HistoryAction::Undo);
    assert_eq!(app.state.script.motion_rate_sites()[0].2, 1.0);
    assert!(!app.hitbox_rules_store.contains_key(&key));
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
    app.apply_history_action(HistoryAction::Redo);
    assert_eq!(serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap(), changed);
}

#[test]
fn edit_consistency_added_search_live_and_saved_rules_agree() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    app.state.hitboxes.push(Hitbox {
        category: crate::data::CAT_SEARCH,
        id: 2,
        active_start: 10,
        active_end: 13,
        ..Default::default()
    });
    let owner = app.active_acmd_binding.clone().unwrap();
    app.animation_speed_edits.push(speed(owner, MOTION));
    app.push_hitbox_rules();
    let key = app.current_move_key().unwrap();
    let live = serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap();
    assert!(app.hitbox_rules_store[&key].iter().any(|rule|
        rule.category == crate::game_link::wire_category(crate::data::CAT_SEARCH)
            && rule.inject.as_ref().is_some_and(|inject| inject.args.len() == 17)));
    app.commit_current_edits();
    app.hitbox_rules_store.clear();
    assert!(app.push_all_saved_hitbox_rules().is_empty());
    assert_eq!(serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap(), live);
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
}

fn combined_rule_snapshot(speed_first: bool) -> (VisionaryApp, serde_json::Value) {
    let mut app = editor();
    let owner = app.active_acmd_binding.clone().unwrap();
    if speed_first {
        app.animation_speed_edits.push(speed(owner.clone(), MOTION));
    }
    app.state.hitboxes[0].damage = 17.0;
    app.push_hitbox_rules();
    let sound = crate::acmd::parse_sound_script(r#"
unsafe extern "C" fn sound_attack11(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 6.0);
    if macros::is_excute(agent) {
        macros::PLAY_SE(agent, Hash40::new("se_common_swing_m"));
    }
}
"#);
    app.state.sounds_pristine = sound.to_sound_events();
    assert_eq!(app.state.sounds_pristine.len(), 1);
    app.state.sounds = app.state.sounds_pristine.clone();
    app.state.sounds[0].call.sounds[0] = "se_common_swing_l".into();
    app.push_sound_rules();

    let effect = crate::acmd::parse_effect_script(r#"
unsafe extern "C" fn effect_attack11(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 6.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sys_smash_flash"), Hash40::new("top"), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, true);
    }
}
"#);
    app.state.effects_pristine = effect.to_effect_calls();
    assert_eq!(app.state.effects_pristine.len(), 1);
    app.state.effects = app.state.effects_pristine.clone();
    app.state.effects[0].scale = 2.0;
    app.push_effect_rules();
    use crate::data::{AcmdStmt, ExcuteStmt, HurtTarget};
    app.state.script.stmts = vec![
        AcmdStmt::Frame(6.0),
        AcmdStmt::Excute(vec![ExcuteStmt::HitStatus {
            target: HurtTarget::Bone("head".into()), status: "*HIT_STATUS_XLU".into(),
        }]),
        AcmdStmt::Frame(9.0),
        AcmdStmt::Excute(vec![ExcuteStmt::HitResetAll]),
    ];
    app.push_hurtbox_rules();
    if !speed_first {
        app.animation_speed_edits.push(speed(owner, MOTION));
    }
    app.send_live_hitbox_rules();
    let key = app.current_move_key().unwrap();
    assert!(app.hitbox_rules_store[&key].iter().any(|rule|
        rule.overrides.as_ref().is_some_and(|overrides| overrides.damage == Some(17.0))));
    assert!(app.hitbox_rules_store.contains_key(&format!("{key}#sound")));
    assert!(app.hitbox_rules_store.contains_key(&format!("{key}#hurt")));
    assert!(app.effect_rules_store.contains_key(&key));
    assert_eq!(app.animation_speed_wire_rules().len(), 2);
    let snapshot = serde_json::json!({
        "hitbox": app.hitbox_rules_store,
        "effects": app.effect_rules_store,
        "speed": app.animation_speed_wire_rules(),
    });
    (app, snapshot)
}

#[test]
fn edit_consistency_speed_order_keeps_collision_sound_effect_and_hurtbox_rules() {
    let (mut app, first) = combined_rule_snapshot(true);
    let (_, last) = combined_rule_snapshot(false);
    assert_eq!(first, last);
    app.animation_speed_edits.clear();
    app.send_live_hitbox_rules();
    assert_eq!(serde_json::to_value(&app.hitbox_rules_store).unwrap(), first["hitbox"]);
    assert_eq!(serde_json::to_value(&app.effect_rules_store).unwrap(), first["effects"]);
    assert!(app.animation_speed_wire_rules().is_empty());
}

pub(super) fn editor_with_native_rate() -> VisionaryApp {
    let mut app = editor();
    app.state.loaded_body = r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 4.0);
    macros::FT_MOTION_RATE(agent, 1.0);
}
"#.into();
    let script = crate::acmd::parse_acmd_script(&app.state.loaded_body);
    assert_eq!(script.motion_rate_sites().len(), 1);
    app.state.hitboxes = script.to_hitboxes();
    app.state.hitboxes_pristine = app.state.hitboxes.clone();
    app.state.set_script(script);
    app
}

#[test]
fn edit_consistency_native_rate_reset_rebuilds_wire() {
    let mut app = editor_with_native_rate();
    let owner = app.active_acmd_binding.clone().unwrap();
    app.animation_speed_edits.push(speed(owner, MOTION));
    let site = app.state.script.motion_rate_sites()[0].0;
    *app.state.script.motion_rate_mut(site).unwrap() = 0.5;
    app.push_motion_rate_rules();
    let key = format!("{}#rate", app.current_move_key().unwrap());
    app.restore_current_move_edits();
    assert_eq!(app.state.script.motion_rate_sites()[0].2, 1.0);
    assert_eq!(
        app.hitbox_rules_store[&key][0].overrides.as_ref().unwrap().motion_rate,
        Some(1.0),
    );
    assert!(app.animation_speed_wire_rules().is_empty());
}

#[test]
fn edit_consistency_native_rate_only_edit_is_saved() {
    let mut app = editor_with_native_rate();
    let site = app.state.script.motion_rate_sites()[0].0;
    *app.state.script.motion_rate_mut(site).unwrap() = 0.5;
    app.push_motion_rate_rules();
    let project = app.build_project();
    let encoded = serde_json::to_string(&project).unwrap();
    let decoded: crate::mod_project::ModProjectFile = serde_json::from_str(&encoded).unwrap();
    let record = decoded.fighters.get("mario")
        .and_then(|fm| fm.scoped_acmd.iter().find(|bank|
            Some(&bank.binding) == app.active_acmd_binding.as_ref()))
        .and_then(|bank| bank.edits.acmd.get("attack_11"))
        .expect("editing FT_MOTION_RATE alone must create a saved ACMD record");
    assert_eq!(record.script.motion_rate_sites()[0].2, 0.5);

    let mut reopened = editor_with_native_rate();
    reopened.state.edit_log.entries.entry("mario".into()).or_default()
        .insert("attack_11".into(), record.clone());
    assert!(reopened.apply_saved_hitbox_edits_to_current());
    assert_eq!(reopened.state.script.motion_rate_events(), vec![(4.0, 0.5)]);
    assert_eq!(reopened.state.motion_rate_pristine, vec![(4.0, 1.0)]);
    reopened.push_motion_rate_rules();
    let key = format!("{}#rate", reopened.current_move_key().unwrap());
    assert_eq!(reopened.hitbox_rules_store[&key][0].overrides.as_ref().unwrap().motion_rate, Some(0.5));
    reopened.restore_current_move_edits();
    reopened.commit_current_edits();
    assert_eq!(reopened.state.script.motion_rate_events(), vec![(4.0, 1.0)]);
    assert!(!reopened.state.edit_log.entries.get("mario").is_some_and(|moves| moves.contains_key("attack_11")));
}

#[test]
fn edit_consistency_unedited_native_rate_does_not_create_record() {
    let mut app = editor_with_native_rate();
    app.commit_current_edits();
    assert!(!app.state.edit_log.entries.get("mario").is_some_and(|moves| moves.contains_key("attack_11")));
}


fn attack_rules_with_speed(app: &mut VisionaryApp) -> Vec<crate::game_link::HitboxRuleWire> {
    let owner = app.active_acmd_binding.clone().unwrap();
    app.animation_speed_edits.push(speed(owner, MOTION));
    app.push_hitbox_rules();
    let key = app.current_move_key().unwrap();
    let mut rules = app.hitbox_rules_store[&key].clone();
    let speed_rules = app.animation_speed_wire_rules();
    assert_eq!(speed_rules.len(), 2);
    assert!(speed_rules.iter().all(|(kind, slots, _)| *kind == 0 && *slots == &[0u8]));
    rules.extend(speed_rules.into_iter().map(|(_, _, rule)| rule));
    rules
}

fn native_attack_match(
    rules: &[crate::game_link::HitboxRuleWire], hit: &Hitbox, frame: f32,
) -> Option<(bool, Option<f32>)> {
    let args = VisionaryApp::attack_args_from_hitbox(hit).unwrap();
    crate::game_link::test_attack_rule(rules, MOTION, hit.id as u64, frame, &args, &hit.func, false, 0, 0)
}

#[test]
fn edit_consistency_distinct_phase_override_matches_shifted_frame() {
    let mut app = editor();
    let early = Hitbox { active_start: 6, active_end: 7, damage: 12.0, ..Default::default() };
    let late = Hitbox { active_start: 8, active_end: 9, damage: 4.0, ..early.clone() };
    app.state.hitboxes_pristine = vec![early.clone(), late.clone()];
    app.state.hitboxes = app.state.hitboxes_pristine.clone();
    app.state.hitboxes[0].damage = 20.0;
    let rules = attack_rules_with_speed(&mut app);
    let frame = VisionaryApp::script_to_motion_frame(early.active_start) + 0.75;
    assert_eq!(native_attack_match(&rules, &early, frame), Some((false, Some(20.0))));
    assert_eq!(native_attack_match(&rules, &late, frame), None);
    let args = VisionaryApp::attack_args_from_hitbox(&early).unwrap();
    assert_eq!(crate::game_link::test_attack_rule(&rules, MOTION, 0, frame, &args, "ATTACK", false, 1, 0), None);
    assert_eq!(crate::game_link::test_attack_rule(&rules, MOTION, 0, frame, &args, "ATTACK", false, 0, 1), None);
}

#[test]
fn edit_consistency_deleted_attack_matches_shifted_frame() {
    let mut app = editor();
    let original = Hitbox { active_start: 6, active_end: 7, ..Default::default() };
    app.state.hitboxes_pristine = vec![original.clone()];
    app.state.hitboxes.clear();
    let rules = attack_rules_with_speed(&mut app);
    let frame = VisionaryApp::script_to_motion_frame(original.active_start);
    assert_eq!(native_attack_match(&rules, &original, frame), Some((true, None)));
    assert_eq!(native_attack_match(&rules, &original, frame + 0.75), Some((true, None)),
        "EC04: a shifted native attack must still be suppressed");
    let mut different = original.clone();
    different.damage += 1.0;
    assert_eq!(native_attack_match(&rules, &different, frame + 0.75), None);
    let mut wrong_macro = original.clone();
    wrong_macro.func = "ATTACK_IGNORE_THROW".into();
    assert_eq!(native_attack_match(&rules, &wrong_macro, frame + 0.75), None);
    let no_speed: Vec<_> = rules.iter().filter(|r| r.category == 0).cloned().collect();
    assert_eq!(native_attack_match(&no_speed, &original, frame), Some((true, None)));
    assert_eq!(native_attack_match(&no_speed, &original, frame + 0.75), None);
}

#[test]
fn edit_consistency_retimed_attack_matches_shifted_original_frame() {
    let mut app = editor();
    let original = Hitbox { active_start: 6, active_end: 7, ..Default::default() };
    let moved = Hitbox { active_start: 10, active_end: 12, ..original.clone() };
    app.state.hitboxes_pristine = vec![original.clone()];
    app.state.hitboxes = vec![moved.clone()];
    let rules = attack_rules_with_speed(&mut app);
    let frame = VisionaryApp::script_to_motion_frame(original.active_start);
    let injected_frame = VisionaryApp::script_to_motion_frame(moved.active_start);
    let injection = rules.iter().find(|r| r.category == 0 &&
        r.inject.as_ref().is_some_and(|i| i.frame == injected_frame)).unwrap();
    let args = &injection.inject.as_ref().unwrap().args;
    assert_eq!(crate::game_link::test_attack_rule(&rules, MOTION, 0, injected_frame, args, "ATTACK", true, 0, 0), None);
    assert_eq!(crate::game_link::test_attack_rule(&rules, MOTION, 0, frame, args, "ATTACK", true, 0, 0), None);
    assert_eq!(native_attack_match(&rules, &original, frame), Some((true, None)));
    assert_eq!(native_attack_match(&rules, &original, frame + 0.75), Some((true, None)),
        "EC04: retiming must suppress the shifted original as well as inject its replacement");
}


#[test]
fn edit_consistency_repeated_attack_deletion_keeps_frame_scope() {
    let mut app = editor();
    let early = Hitbox { active_start: 6, active_end: 7, ..Default::default() };
    let late = Hitbox { active_start: 8, active_end: 9, ..early.clone() };
    app.state.hitboxes_pristine = vec![early.clone(), late.clone()];
    app.state.hitboxes = vec![late.clone()];
    let rules = attack_rules_with_speed(&mut app);
    let frame = VisionaryApp::script_to_motion_frame(early.active_start);
    assert_eq!(native_attack_match(&rules, &early, frame), Some((true, None)));
    assert_eq!(native_attack_match(&rules, &late, VisionaryApp::script_to_motion_frame(late.active_start)), None);
    assert_eq!(native_attack_match(&rules, &early, frame + 0.75), None);
}

#[test]
fn edit_consistency_shifted_suppression_live_and_saved_rules_agree() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let original = Hitbox { active_start: 6, active_end: 7, ..Default::default() };
    app.state.hitboxes_pristine = vec![original.clone()];
    app.state.hitboxes.clear();
    let rules = attack_rules_with_speed(&mut app);
    let key = app.current_move_key().unwrap();
    let live = serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap();
    app.commit_current_edits();
    app.hitbox_rules_store.clear();
    assert!(app.push_all_saved_hitbox_rules().is_empty());
    assert_eq!(serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap(), live);
    let frame = VisionaryApp::script_to_motion_frame(original.active_start) + 0.75;
    assert_eq!(native_attack_match(&rules, &original, frame), Some((true, None)));
}


#[test]
fn edit_consistency_extended_attack_lifetime_is_fighter_and_costume_scoped() {
    let original = Hitbox { id: 2, active_start: 4, active_end: 6, ..Default::default() };
    let extended = Hitbox { active_end: 12, ..original.clone() };
    let rules = VisionaryApp::attack_lifetime_rules(MOTION, &original, &extended, &[extended.clone()]).unwrap();
    let scoped: Vec<_> = rules.iter().map(|rule| (0, &[8u8, 9][..], rule)).collect();
    let frame = VisionaryApp::script_to_motion_frame(7);
    let preserve = |fighter, costume| crate::game_link::test_preserved_attack_ids(&scoped, MOTION, frame, fighter, costume);
    assert_eq!(preserve(0, 8), vec![2]);
    assert_eq!(preserve(0, 9), vec![2]);
    assert!(preserve(1, 8).is_empty(), "EC10: another fighter must clear its hitboxes normally");
    assert!(preserve(0, 0).is_empty(), "EC10: another costume must clear its hitboxes normally");
    assert!(preserve(-1, 8).is_empty());
    assert!(preserve(0, -1).is_empty());
    assert!(preserve(0, 256).is_empty());
    assert!(crate::game_link::test_preserved_attack_ids(&scoped, OTHER_MOTION, frame, 0, 8).is_empty());
    for outside in [VisionaryApp::script_to_motion_frame(5), VisionaryApp::script_to_motion_frame(14)] {
        assert!(crate::game_link::test_preserved_attack_ids(&scoped, MOTION, outside, 0, 8).is_empty());
    }
}


#[test]
fn edit_consistency_adjacent_attack_windows_do_not_depend_on_rule_order() {
    let mut app = editor();
    // Identical native signatures deliberately force the frame-window fallback.
    let early = Hitbox { active_start: 6, active_end: 6, ..Default::default() };
    let late = Hitbox { active_start: 7, active_end: 8, ..early.clone() };
    app.state.hitboxes_pristine = vec![early.clone(), late.clone()];
    app.state.hitboxes = app.state.hitboxes_pristine.clone();
    app.state.hitboxes[0].damage = 20.0;
    app.state.hitboxes[1].damage = 30.0;
    let rules = attack_rules_with_speed(&mut app);
    let boundary = VisionaryApp::script_to_motion_frame(early.active_start) + 0.5;
    assert_eq!(VisionaryApp::motion_to_script_frame(boundary), late.active_start);
    let mut reversed = rules.clone();
    reversed.reverse();
    for ordered in [&rules, &reversed] {
        assert_eq!(native_attack_match(ordered, &early, boundary - 0.01), Some((false, Some(20.0))));
        assert_eq!(native_attack_match(ordered, &early, boundary.next_down()), Some((false, Some(20.0))));
        assert_eq!(native_attack_match(ordered, &late, boundary + 0.01), Some((false, Some(30.0))));
        assert_eq!(native_attack_match(ordered, &late, boundary), Some((false, Some(30.0))),
            "EC05/EC08: the shared boundary belongs to the later phase, regardless of rule order");
    }
}

#[test]
fn edit_consistency_adjacent_attack_deletion_does_not_suppress_next_boundary() {
    let mut app = editor();
    let early = Hitbox { active_start: 6, active_end: 6, ..Default::default() };
    let late = Hitbox { active_start: 7, active_end: 8, ..early.clone() };
    app.state.hitboxes_pristine = vec![early.clone(), late.clone()];
    app.state.hitboxes = vec![late.clone()];
    let rules = attack_rules_with_speed(&mut app);
    let boundary = VisionaryApp::script_to_motion_frame(early.active_start) + 0.5;
    assert_eq!(VisionaryApp::motion_to_script_frame(boundary), late.active_start);
    assert_eq!(native_attack_match(&rules, &early, boundary - 0.01), Some((true, None)));
    assert_eq!(native_attack_match(&rules, &late, boundary), None,
        "EC05: suppressing the previous phase must not suppress the next phase at its first frame");
}

#[test]
fn edit_consistency_ganon_style_retime_emits_all_five_attacks() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    app.state.selected_move.as_mut().unwrap().frame_count = 100;
    app.state.total_frames = 100;
    let mut pristine: Vec<Hitbox> = (0..4).map(|id| Hitbox {
        id, damage: 0.0, active_start: 6, active_end: 52, ..Default::default()
    }).collect();
    for id in 0..4 {
        pristine.push(Hitbox {
            id, damage: 24.0, active_start: 60,
            active_end: if id == 3 { 61 } else { 63 }, ..Default::default()
        });
    }
    pristine.push(Hitbox { id: 3, damage: 13.0, active_start: 62, active_end: 63, ..Default::default() });
    let mut edited = pristine.clone();
    for hit in &mut edited[4..] {
        hit.active_start += 5;
        hit.active_end += 5;
        hit.damage = 5.0;
    }
    app.state.hitboxes_pristine = pristine.clone();
    app.state.hitboxes = edited.clone();
    let rules = attack_rules_with_speed(&mut app);
    let injections: Vec<_> = rules.iter().filter(|rule| rule.category == 0)
        .filter_map(|rule| rule.inject.as_ref())
        .map(|inj| (inj.args[0].as_i64().unwrap(), inj.frame, inj.args[3].as_f32().unwrap()))
        .collect();
    assert_eq!(injections, vec![(0, 64.0, 5.0), (1, 64.0, 5.0), (2, 64.0, 5.0),
        (3, 64.0, 5.0), (3, 66.0, 5.0)]);
    for hit in &pristine[4..] {
        let frame = VisionaryApp::script_to_motion_frame(hit.active_start);
        assert_eq!(native_attack_match(&rules, hit, frame + 0.6), Some((true, None)));
    }
    for hit in &pristine[..4] {
        let frame = VisionaryApp::script_to_motion_frame(hit.active_start);
        assert_eq!(native_attack_match(&rules, hit, frame + 0.6), None);
    }
    let clears: Vec<_> = rules.iter().filter(|rule| rule.category == crate::game_link::CAT_ATTACK_LIFETIME)
        .filter_map(|rule| rule.inject.as_ref().map(|inj| (rule, inj)))
        .filter(|(_, inj)| inj.command.as_deref() == Some("ATTACK_CLEAR_ID"))
        .collect();
    assert_eq!(clears.len(), 4);
    assert!(clears.iter().all(|(rule, inj)| rule.frame_end.is_none() && inj.frame == 68.0));
    let key = app.current_move_key().unwrap();
    let live = serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap();
    app.commit_current_edits();
    app.hitbox_rules_store.clear();
    assert!(app.push_all_saved_hitbox_rules().is_empty());
    assert_eq!(serde_json::to_value(&app.hitbox_rules_store[&key]).unwrap(), live);
}

#[test]
fn edit_consistency_added_attack_survives_json_without_capture() {
    let mut app = editor();
    let name = format!("0x{MOTION:x}");
    app.state.selected_move.as_mut().unwrap().name = name.clone();
    let added = Hitbox {
        id: 2,
        category: 0,
        func: "ATTACK".into(),
        bone_name: "top".into(),
        active_start: 14,
        active_end: 19,
        damage: 12.0,
        angle: 90,
        kb_scaling: 70,
        kb_base: 55,
        size: 7.0,
        offset_y: 17.0,
        offset_z: 0.5,
        setoff_kind: "ATTACK_SETOFF_KIND_OFF".into(),
        lr_check: "ATTACK_LR_CHECK_POS".into(),
        situation_mask: "COLLISION_SITUATION_MASK_GA".into(),
        category_mask: "COLLISION_CATEGORY_MASK_ALL".into(),
        part_mask: "COLLISION_PART_MASK_ALL".into(),
        collision_attr: "collision_attr_fire".into(),
        sound_level: "ATTACK_SOUND_LEVEL_L".into(),
        sound_attr: "COLLISION_SOUND_ATTR_BOMB".into(),
        attack_region: "ATTACK_REGION_MAGIC".into(),
        ..Default::default()
    };
    let early = Hitbox {
        id: 0, active_end: 16, damage: 17.0, size: 9.0,
        offset_y: 26.5, ..added.clone()
    };
    let late = Hitbox {
        active_start: 17, active_end: 19, damage: 12.0, ..early.clone()
    };
    app.state.hitboxes_pristine = vec![early, late];
    app.state.hitboxes = app.state.hitboxes_pristine.clone();
    app.state.hitboxes.push(added.clone());
    let owner = app.active_acmd_binding.clone().unwrap();
    let key = app.current_move_key().unwrap();

    assert!(app.captures_for_selected_fighter(MOTION).is_empty());
    app.push_hitbox_rules();
    let rules = &app.hitbox_rules_store[&key];
    assert_eq!(rules.len(), 3);
    assert!(!rules[0].suppress);
    assert_eq!(rules[1].category, crate::game_link::CAT_ATTACK_LIFETIME);
    assert_eq!(rules[1].hitbox_id, Some(2));
    assert_eq!(rules[1].frame_start, Some(12.5));
    assert_eq!(rules[1].frame_end, Some(18.5));
    let clear = rules[2].inject.as_ref().unwrap();
    assert_eq!(clear.command.as_deref(), Some("ATTACK_CLEAR_ID"));
    assert_eq!(clear.frame, 19.0);
    assert_eq!(clear.args[0].as_i64(), Some(2));
    let inject = rules[0].inject.as_ref().unwrap();
    assert_eq!(inject.command.as_deref(), Some("ATTACK"));
    assert_eq!(inject.frame, 13.0);
    assert_eq!(inject.args.len(), 36);
    assert_eq!(inject.args[0].as_i64(), Some(2));
    assert_eq!(inject.args[3].as_f32(), Some(12.0));
    assert_eq!(inject.args[8].as_f32(), Some(7.0));
    assert_eq!(inject.args[10].as_f32(), Some(17.0));
    let live = serde_json::to_value(rules).unwrap();

    let project = app.build_project();
    let json = serde_json::to_string(&project).unwrap();
    let mut decoded: crate::mod_project::ModProjectFile = serde_json::from_str(&json).unwrap();
    let fighter = decoded.fighters.remove("mario").unwrap();
    let bank = fighter.scoped_acmd.iter().find(|bank| bank.binding == owner).unwrap();
    let record = &bank.edits.acmd[&name];
    assert_eq!(record.hitboxes_pristine.len(), 2);
    assert_eq!(record.hitboxes.len(), 3);
    assert_eq!(record.hitboxes[2], added);

    let mut reopened = editor();
    reopened.active_acmd_binding = None;
    reopened.state.selected_move = None;
    reopened.state.selected_fighter = None;
    reopened.scoped_acmd_banks.insert("mario".into(), fighter.scoped_acmd);
    reopened.open_acmd_workspace("mario", 0);
    reopened.rebuilding_project_live = true;
    assert!(reopened.push_all_saved_hitbox_rules().is_empty());
    assert_eq!(serde_json::to_value(&reopened.hitbox_rules_store[&key]).unwrap(), live);

    let mut unknown = added;
    unknown.situation_mask = "UNKNOWN_SITUATION_MASK".into();
    assert!(VisionaryApp::added_attack_args(&unknown, None).is_none());
}

#[test]
fn edit_consistency_added_attacks_end_after_native_clear() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let hit = Hitbox {
        category: 0, func: "ATTACK".into(), bone_name: "top".into(),
        id: 0, active_start: 5, active_end: 6, damage: 7.0,
        setoff_kind: "ATTACK_SETOFF_KIND_ON".into(),
        lr_check: "ATTACK_LR_CHECK_POS".into(),
        situation_mask: "COLLISION_SITUATION_MASK_GA".into(),
        category_mask: "COLLISION_CATEGORY_MASK_ALL".into(),
        part_mask: "COLLISION_PART_MASK_ALL".into(),
        collision_attr: "collision_attr_normal".into(),
        sound_level: "ATTACK_SOUND_LEVEL_M".into(),
        sound_attr: "COLLISION_SOUND_ATTR_KICK".into(),
        attack_region: "ATTACK_REGION_KICK".into(),
        ..Default::default()
    };
    let other = Hitbox { id: 1, ..hit.clone() };
    let late = Hitbox { active_start: 7, active_end: 17, damage: 4.5, ..hit.clone() };
    let late_other = Hitbox { id: 1, ..late.clone() };
    app.state.hitboxes_pristine = vec![hit, other, late.clone(), late_other];
    app.state.hitboxes = app.state.hitboxes_pristine.clone();
    for id in [2, 3] {
        app.state.hitboxes.push(Hitbox {
            id, active_start: 18, active_end: 23, ..late.clone()
        });
    }
    app.push_hitbox_rules();
    let key = app.current_move_key().unwrap();
    let rules = &app.hitbox_rules_store[&key];
    assert_eq!(rules.len(), 6);
    for id in [2, 3] {
        let spawn = rules.iter().find_map(|r| r.inject.as_ref().filter(|inj|
            inj.command.as_deref() == Some("ATTACK") && inj.args[0].as_i64() == Some(id)
        )).unwrap();
        assert_eq!(spawn.frame, 17.0);
        let protect = rules.iter().find(|r| r.category == crate::game_link::CAT_ATTACK_LIFETIME
            && r.hitbox_id == Some(id as u64) && r.inject.is_none()).unwrap();
        assert_eq!(protect.frame_start, Some(16.5));
        assert_eq!(protect.frame_end, Some(22.5));
        let end = rules.iter().find_map(|r| r.inject.as_ref().filter(|inj|
            inj.command.as_deref() == Some("ATTACK_CLEAR_ID") && inj.args[0].as_i64() == Some(id)
        )).unwrap();
        assert_eq!(end.frame, 23.0);
    }
    let live = serde_json::to_value(rules).unwrap();
    let name = format!("0x{MOTION:x}");
    let project = app.build_project();
    let json = serde_json::to_string(&project).unwrap();
    let mut decoded: crate::mod_project::ModProjectFile = serde_json::from_str(&json).unwrap();
    let fighter = decoded.fighters.remove("mario").unwrap();
    assert_eq!(fighter.scoped_acmd[0].edits.acmd[&name].hitboxes.len(), 6);
    let mut reopened = editor();
    reopened.active_acmd_binding = None;
    reopened.state.selected_move = None;
    reopened.state.selected_fighter = None;
    reopened.scoped_acmd_banks.insert("mario".into(), fighter.scoped_acmd);
    reopened.open_acmd_workspace("mario", 0);
    reopened.rebuilding_project_live = true;
    assert!(reopened.push_all_saved_hitbox_rules().is_empty());
    assert_eq!(serde_json::to_value(&reopened.hitbox_rules_store[&key]).unwrap(), live);
}


#[test]
fn added_attack_modifiers_survive_saved_bank_and_reject_stale_or_reused_ids() {
    let mut app = editor();
    let name = format!("0x{MOTION:x}");
    app.state.selected_move.as_mut().unwrap().name = name.clone();
    let owner = app.active_acmd_binding.clone().unwrap();
    let mut added = app.state.hitboxes[0].clone();
    added.id = 2;
    added.active_start = 14;
    added.active_end = 17;
    app.state.hitboxes.push(added.clone());

    let mut hitlag = independent_hitlag(owner.clone(), MOTION);
    hitlag.injected = true;
    hitlag.hitbox_id = 2;
    hitlag.active_start = 14;
    hitlag.active_end = 17;
    let mut hitstun = additional_hitstun(owner.clone(), MOTION);
    hitstun.injected = true;
    hitstun.hitbox_id = 2;
    hitstun.active_start = 14;
    hitstun.active_end = 17;
    hitstun.source_attack = [0.0; 5];
    app.attacker_hitlag_edits.push(hitlag.clone());
    app.additional_hitstun_edits.push(hitstun.clone());

    assert_eq!(app.attacker_hitlag_wire_rules().len(), 1);
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    app.state.hitboxes[1].damage += 1.0;
    assert_eq!(app.additional_hitstun_wire_rules().len(), 1);
    app.state.hitboxes.push(added.clone());
    assert!(app.attacker_hitlag_wire_rules().is_empty());
    assert!(app.additional_hitstun_wire_rules().is_empty());
    app.state.hitboxes.pop();
    app.state.hitboxes_pristine.push(added);
    assert!(app.attacker_hitlag_wire_rules().is_empty());
    assert!(app.additional_hitstun_wire_rules().is_empty());
    app.state.hitboxes_pristine.pop();

    let json = serde_json::to_string(&app.build_project()).unwrap();
    let mut decoded: crate::mod_project::ModProjectFile = serde_json::from_str(&json).unwrap();
    let fighter = decoded.fighters.remove("mario").unwrap();
    assert_eq!(fighter.attacker_hitlag, vec![hitlag]);
    assert_eq!(fighter.additional_hitstun, vec![hitstun]);

    let mut reopened = editor();
    reopened.active_acmd_binding = None;
    reopened.state.selected_move = None;
    reopened.state.selected_fighter = None;
    reopened.attacker_hitlag_edits = fighter.attacker_hitlag;
    reopened.additional_hitstun_edits = fighter.additional_hitstun;
    assert!(reopened.attacker_hitlag_wire_rules().is_empty());
    assert!(reopened.additional_hitstun_wire_rules().is_empty());
    reopened.scoped_acmd_banks.insert("mario".into(), fighter.scoped_acmd);
    assert_eq!(reopened.attacker_hitlag_wire_rules().len(), 1);
    assert_eq!(reopened.additional_hitstun_wire_rules().len(), 1);

    reopened.open_acmd_workspace("mario", 0);
    reopened.state.selected_fighter = Some(0);
    reopened.state.selected_move = Some(MoveEntry {
        name, hash: MOTION, frame_count: 30, anim_path: None,
    });
    assert!(reopened.apply_saved_hitbox_edits_to_current());
    assert_eq!(reopened.attacker_hitlag_wire_rules().len(), 1);
    assert_eq!(reopened.additional_hitstun_wire_rules().len(), 1);
    reopened.state.hitboxes.retain(|hb| hb.id != 2);
    reopened.commit_current_edits();
    assert!(reopened.attacker_hitlag_wire_rules().is_empty());
    assert!(reopened.additional_hitstun_wire_rules().is_empty());
    reopened.park_acmd_workspace();
    reopened.open_acmd_workspace("luigi", 0);
    reopened.state.selected_fighter = Some(1);
    assert!(reopened.attacker_hitlag_wire_rules().is_empty());
    assert!(reopened.additional_hitstun_wire_rules().is_empty());
}


#[test]
fn standalone_runtime_combat_uses_the_same_live_rules_and_refuses_omissions() {
    let mut app = editor();
    app.state.selected_move.as_mut().unwrap().name = format!("0x{MOTION:x}");
    let binding = app.active_acmd_binding.clone().unwrap();
    app.animation_speed_edits.push(speed(binding.clone(), MOTION));
    app.shieldstun_edits.push(ShieldstunEdit { binding: binding.clone(), motion: MOTION, multiplier: 2.0 });
    app.shield_pushback_edits.push(ShieldPushbackEdit { binding: binding.clone(), motion: MOTION, multiplier: 0.5 });
    app.attacker_hitlag_edits.push(AttackerHitlagEdit { binding: binding.clone(), motion: MOTION, hitbox_id: 0,
        active_start: 4, active_end: 7, multiplier: 0.5, injected: false });
    app.additional_hitstun_edits.push(additional_hitstun(binding.clone(), MOTION));
    app.self_damage_edits.push(SelfDamageEdit { binding, motion: MOTION, amount: 3.0,
        source: Source::Added { id: 1, frame: 5, interval: 1, count: 1 } });

    let project = app.build_project();
    let actual = app.checked_runtime_combat_rules(&project).unwrap();
    let mut live = app.self_damage_wire_rules();
    live.extend(app.shieldstun_wire_rules());
    live.extend(app.shield_pushback_wire_rules());
    live.extend(app.attacker_hitlag_wire_rules());
    live.extend(app.additional_hitstun_wire_rules());
    live.extend(app.animation_speed_wire_rules());
    assert_eq!(live.len(), 7);
    let expected: Vec<_> = live.iter().map(|(kind, slots, rule)| serde_json::to_value(
        crate::game_link::ScopedHitboxRuleWire { fighter_kind: *kind, costume_slots: slots, rule }
    ).unwrap()).collect();
    assert_eq!(actual, expected);
    drop(live);
    app.shieldstun_edits.push(app.shieldstun_edits[0].clone());
    let project = app.build_project();
    assert!(app.checked_runtime_combat_rules(&project).is_err());
}

#[test]
fn live_damage_edit_undo_and_redo_preserve_the_other_hitbox() {
    use std::time::{Duration, Instant};

    let mut app = editor();
    let ctx = egui::Context::default();
    let now = Instant::now();
    app.game_link.connect_test_live(7);
    let first = Hitbox { damage: 4.0, ..app.state.hitboxes[0].clone() };
    let other = Hitbox { id: 1, damage: 3.0, ..first.clone() };
    app.state.hitboxes_pristine = vec![first, other];
    app.state.hitboxes = app.state.hitboxes_pristine.clone();
    app.state.hitboxes[0].damage = 12.0;
    app.state.hitboxes[1].damage = 9.0;
    app.push_hitbox_rules();
    app.publish_live_rule_union();
    app.game_link.send_trait_rules(&app.live_trait_rules());
    app.poll_live_hitboxes(&ctx, now);

    let sent = |app: &VisionaryApp, generation: u64, damage: f64| {
        app.game_link.flush_shared_live(None);
        let update = app.game_link.take_test_live().expect("complete Live update");
        assert_eq!(update["client"], 7);
        assert_eq!(update["generation"], generation);
        assert_eq!(update["partial_attacks_v1"], true);
        let hits = update["rules"]["hitbox_rules_scoped"].as_array().unwrap();
        assert_eq!(hits.len(), 2, "{hits:?}");
        for (id, value) in [(0, damage), (1, 9.0)] {
            let rule = hits.iter().find(|row| row["hitbox_id"] == id).unwrap();
            assert_eq!(rule["fighter_kind"], 0);
            assert_eq!(rule["costume_slots"], serde_json::json!([0]));
            assert_eq!(rule["motion"], MOTION);
            assert_eq!(rule["overrides"]["damage"].as_f64(), Some(value));
        }
    };
    sent(&app, 1, 12.0);

    // In-place slider edit. No explicit resend or project reload.
    app.begin_history_frame();
    app.state.hitboxes[0].damage = 6.0;
    app.poll_live_hitboxes(&ctx, now);
    app.finish_history_frame();
    app.game_link.flush_shared_live(None);
    assert!(app.game_link.take_test_live().is_none());
    app.poll_live_hitboxes(&ctx, now + Duration::from_millis(301));
    sent(&app, 2, 6.0);

    app.apply_history_action(HistoryAction::Undo);
    sent(&app, 3, 12.0);
    app.apply_history_action(HistoryAction::Redo);
    sent(&app, 4, 6.0);
    app.poll_live_hitboxes(&ctx, now + Duration::from_secs(1));
    app.game_link.flush_shared_live(None);
    assert!(app.game_link.take_test_live().is_none());
}
