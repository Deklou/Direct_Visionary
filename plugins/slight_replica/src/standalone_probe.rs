//! Load an immutable gameplay snapshot without the editor transport.
use crate::slight::{hitbox_viewer, jab_cancel, smash_utils, ver};
use crate::slight::hitbox_viewer::{
    HitboxRule, LuaArg, CAT_MOTION_MODULE_SET_RATE, CAT_SELF_DAMAGE_ACMD, CAT_SELF_DAMAGE_PARAM,
    CAT_SELF_DAMAGE_ADD, CAT_SHIELDSTUN, CAT_SHIELD_PUSHBACK, CAT_ATTACKER_HITLAG,
    CAT_ADDITIONAL_HITSTUN, CAT_MOVEMENT_NATIVE_PARAM, CAT_ATTACK_LIFETIME,
};
use std::collections::{HashMap, HashSet};

#[cfg(feature = "standalone-probe")]
const RULES_JSON: &str = include_str!("standalone_probe.json");
#[cfg(all(feature = "standalone-runtime", not(any(feature = "standalone-probe", feature = "shared-live"))))]
const RULES_JSON: &str = include_str!(env!("VISIONARY_RUNTIME_RULES"));

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    format_version: u32,
    game_version: String,
    hitbox_rules_scoped: Vec<hitbox_viewer::HitboxRule>,
    cancel_rules_scoped: Vec<jab_cancel::CancelRule>,
    #[serde(default)]
    recovery_rules_scoped: Vec<crate::slight::recovery_trace::policy::RuleWire>,
    #[serde(default)]
    spawn_rules_scoped: Vec<crate::slight::effect_viewer::spawn_rules::SpawnRule>,
    #[serde(default)]
    mechanics: Option<crate::slight::wavedash_edge::config::Snapshot>,
    #[serde(default)]
    trait_rules: Vec<crate::slight::fighter_traits::TraitRule>,
}

fn valid_scope(slots: Option<&[u8]>) -> bool {
    slots.is_some_and(|slots| !slots.is_empty() && slots.windows(2).all(|pair| pair[0] < pair[1]))
}

fn valid_motion(motion: u64) -> bool {
    (1..=0xff_ffff_ffff).contains(&motion)
}

fn exact_overrides(raw: &serde_json::Value, keys: &[&str]) -> bool {
    raw["overrides"].as_object().is_some_and(|fields|
        fields.len() == keys.len() && keys.iter().all(|key| fields.contains_key(*key)))
}

fn valid_expression_payload(func: &str, args: &[LuaArg]) -> bool {
    use LuaArg::{Bool, Hash, Int};
    let int_ok = |n: i64| (0..=i32::MAX as i64).contains(&n);
    match (func, args) {
        ("QUAKE", [Int(kind)]) => (0..=14).contains(kind),
        ("FT_ATTACK_ABS_CAMERA_QUAKE", [Int(kind), Int(quake)]) =>
            (0..=2).contains(kind) && (0..=14).contains(quake),
        ("RUMBLE_HIT", [Hash(kind), Int(value)]) => valid_motion(*kind) && int_ok(*value),
        ("ControlModule::set_rumble", [Hash(kind), Int(duration), Bool(_), Int(target)]) =>
            valid_motion(*kind) && int_ok(*duration) && matches!(*target, 0x50000000 | 0xffffffff),
        _ => false,
    }
}

fn validate_combat_rule(rule: &HitboxRule, raw: &serde_json::Value) -> bool {
    let untimed = rule.frame_start.is_none() && rule.frame_end.is_none();
    let multiplier = rule.overrides.as_ref().and_then(|o| o.atk_mod_value);
    let injected = rule.func.as_deref() == Some("ATTACK_INJECTED");
    let injected_window = || rule.frame_start.zip(rule.frame_end).is_some_and(|(start,end)|
        start.is_finite() && end.is_finite() && start >= 0.0 && end <= 9998.0
            && start.fract() == 0.0 && end.fract() == 0.0 && start < end);
    let value_in = |min, max| multiplier.is_some_and(|v| v.is_finite() && v >= min && v <= max);
    match rule.category {
        CAT_SHIELDSTUN | CAT_SHIELD_PUSHBACK => untimed && rule.inject.is_none()
            && rule.hitbox_id.is_none() && rule.func.is_none()
            && exact_overrides(raw, &["atk_mod_value"])
            && value_in(if rule.category == CAT_SHIELDSTUN { 0.1 } else { 0.0 }, 100.0),
        CAT_ATTACKER_HITLAG => rule.hitbox_id.is_some_and(|id| id < 8)
            && rule.inject.is_none() && (rule.func.is_none() || injected)
            && exact_overrides(raw, &["atk_mod_value"]) && value_in(0.0, 5.0)
            && if injected { injected_window() } else {
                rule.frame_start.zip(rule.frame_end).is_some_and(|(start,end)|
                    start.is_finite() && end.is_finite() && start >= 0.0 && end <= 100000.0 && start < end)
            },
        CAT_ADDITIONAL_HITSTUN if injected => rule.hitbox_id.is_some_and(|id| id < 8)
            && rule.inject.is_none() && injected_window()
            && exact_overrides(raw, &["atk_mod_value"])
            && value_in(-40.0, 60.0) && multiplier.is_some_and(|v| (v * 2.0).fract() == 0.0),
        CAT_ADDITIONAL_HITSTUN => untimed && rule.inject.is_none()
            && rule.hitbox_id.is_some_and(|id| id < 8)
            && matches!(rule.func.as_deref(), Some("ATTACK" | "ATTACK_ABS"))
            && (rule.func.as_deref() != Some("ATTACK_ABS") || (rule.hitbox_id == Some(0)
                && ["throw_lw", "throw_f", "throw_b", "throw_hi"].iter()
                    .any(|name| smash::phx::Hash40::new(name).hash == rule.motion)))
            && exact_overrides(raw, &["source_attack", "atk_mod_value"])
            && rule.overrides.as_ref().and_then(|o| o.source_attack)
                .is_some_and(|source| source.iter().all(|v| v.is_finite()))
            && value_in(-40.0, 60.0) && multiplier.is_some_and(|v| (v * 2.0).fract() == 0.0),
        CAT_MOTION_MODULE_SET_RATE => rule.overrides.is_none() && rule.hitbox_id.is_none()
            && rule.func.is_none() && rule.frame_start.is_none()
            && rule.inject.as_ref().is_some_and(|inj| {
                let [LuaArg::Num(rate)] = inj.args.as_slice() else { return false; };
                inj.command.as_deref() == Some("MotionModule::set_rate")
                    && inj.frame.is_finite() && inj.frame.fract() == 0.0 && (1.0..=100001.0).contains(&inj.frame)
                    && rate.is_finite() && (0.1..=10.0).contains(rate)
                    && match rule.frame_end {
                        Some(end) => end.is_finite() && end.fract() == 0.0 && inj.frame <= end && end <= 100000.0,
                        None => *rate == 1.0,
                    }
            }),
        CAT_SELF_DAMAGE_ACMD | CAT_SELF_DAMAGE_PARAM => rule.func.is_none()
            && exact_overrides(raw, &["damage"]) && hitbox_viewer::validate_standalone_special_rule(rule),
        CAT_SELF_DAMAGE_ADD | CAT_MOVEMENT_NATIVE_PARAM => rule.func.is_none() && rule.overrides.is_none()
            && (rule.category != CAT_MOVEMENT_NATIVE_PARAM || untimed)
            && hitbox_viewer::validate_standalone_special_rule(rule),
        _ => false,
    }
}

fn valid_native_point_rule(rule: &HitboxRule, raw: &serde_json::Value) -> bool {
    use hitbox_viewer::*;
    if rule.category == CAT_MOTION_RATE {
        return !rule.suppress && rule.inject.is_none() && rule.func.is_none()
            && rule.hitbox_id.is_none() && exact_overrides(raw, &["motion_rate"])
            && rule.frame_start.zip(rule.frame_end).is_some_and(|(start,end)|
                valid_window(rule) && start < end && end - start <= 1.0)
            && raw["overrides"]["motion_rate"].as_f64().is_some_and(|v|
                v.is_finite() && v > 0.0 && v <= 100000.0);
    }
    let actual = rule.func.as_deref().unwrap_or("");
    let (func, fields, keyed): (&str, &[&str], bool) = match rule.category {
        CAT_CORRECT => ("CORRECT", &["correct_kind"], true),
        CAT_CLR_SPEED => ("CLR_SPEED", &["clr_speed_kinetic_kind"], true),
        CAT_CHANGE_KINETIC => ("KineticModule::change_kinetic", &["change_kinetic_type"], true),
        CAT_KINETIC_SUSPEND_ENERGY => ("KineticModule::suspend_energy", &["kinetic_energy_id"], true),
        CAT_KINETIC_RESUME_ENERGY => ("KineticModule::resume_energy", &["kinetic_energy_id"], true),
        CAT_KINETIC_ENABLE_ENERGY => ("KineticModule::enable_energy", &["kinetic_energy_id"], true),
        CAT_KINETIC_UNABLE_ENERGY => ("KineticModule::unable_energy", &["kinetic_energy_id"], true),
        CAT_WORK_FLAG if matches!(actual, "WorkModule::on_flag" | "WorkModule::off_flag") =>
            (actual, &["work_flag"], true),
        CAT_WORK_TRANSITION_TERM if matches!(actual, "WorkModule::enable_transition_term"
            | "WorkModule::unable_transition_term" | "WorkModule::enable_transition_term_group"
            | "WorkModule::unable_transition_term_group_ex") => (actual, &["work_transition_term"], true),
        CAT_WORK_MODULE_INC_INT => ("WorkModule::inc_int", &["work_module_inc_int_slot"], true),
        CAT_WORK_MODULE_SET if actual == "WorkModule::set_int" =>
            (actual, &["work_module_set_int_value", "work_module_set_slot"], true),
        CAT_WORK_MODULE_SET if actual == "WorkModule::set_int64" =>
            (actual, &["work_module_set_int64_value", "work_module_set_slot"], true),
        CAT_WORK_MODULE_SET if actual == "WorkModule::set_float" =>
            (actual, &["work_module_set_float_value", "work_module_set_slot"], true),
        CAT_SPEED => ("SET_SPEED", &["speed_x", "speed_y"], false),
        CAT_SPEED_EX => ("SET_SPEED_EX", &["speed_x", "speed_y"], true),
        CAT_ADD_SPEED_NO_LIMIT => ("ADD_SPEED_NO_LIMIT", &["speed_x", "speed_y"], false),
        CAT_KINETIC_ADD_SPEED => ("KineticModule::add_speed", &["speed_x", "speed_y"], true),
        CAT_FT_CATCH_STOP => ("FT_CATCH_STOP", &["ft_catch_stop_arg1", "ft_catch_stop_arg2"], true),
        CAT_FT_START_ADJUST_MOTION_FRAME => ("FT_START_ADJUST_MOTION_FRAME_arg1", &["ft_start_adjust_motion_frame_value"], true),
        CAT_MOTION_MODULE_SET_RATE => ("MotionModule::set_rate", &["motion_module_rate"], true),
        CAT_MOTION_MODULE_SET_HELPER_CALCULATION => ("MotionModule::set_helper_calculation", &["motion_module_helper_calculation"], true),
        CAT_MOTION_MODULE_SET_RATE_PARTIAL => ("MotionModule::set_rate_partial", &["motion_module_rate_partial"], true),
        CAT_MOTION_MODULE_SET_FRAME_PARTIAL => ("MotionModule::set_frame_partial", &["motion_module_frame_partial", "motion_module_frame_partial_sync"], true),
        _ => return false,
    };
    let Some((start,end)) = rule.frame_start.zip(rule.frame_end) else { return false; };
    if rule.suppress || rule.inject.is_some() || rule.overrides.is_none()
        || rule.func.as_deref() != Some(func) || rule.hitbox_id.is_some() != keyed
        || !valid_window(rule) || start >= end || end - start > 1.0 {
        return false;
    }
    if rule.category == CAT_WORK_MODULE_SET && !exact_overrides(raw, fields) { return false; }
    raw["overrides"].as_object().is_some_and(|values| !values.is_empty()
        && values.iter().all(|(field,value)| {
            if !fields.contains(&field.as_str()) { return false; }
            match field.as_str() {
                "correct_kind" | "clr_speed_kinetic_kind" | "change_kinetic_type" | "kinetic_energy_id"
                | "work_flag" | "work_transition_term" | "work_module_set_slot"
                | "work_module_set_int_value" | "work_module_inc_int_slot" =>
                    value.as_i64().is_some_and(|v| i32::try_from(v).is_ok()),
                "work_module_set_int64_value" => value.as_i64().is_some(),
                "work_module_set_float_value" => value.as_f64().is_some_and(|v| (v as f32).is_finite()),
                "motion_module_helper_calculation" | "motion_module_frame_partial_sync" => value.is_boolean(),
                "motion_module_rate" | "motion_module_rate_partial" =>
                    value.as_f64().is_some_and(|v| v.is_finite() && v > 0.0 && v <= 100000.0),
                "motion_module_frame_partial" =>
                    value.as_f64().is_some_and(|v| v.is_finite() && (0.0..=100000.0).contains(&v)),
                _ => value.as_f64().is_some_and(|v| v.is_finite() && v.abs() <= 100000.0),
            }
        }))
}

fn valid_window(rule: &HitboxRule) -> bool {
    match (rule.frame_start, rule.frame_end) {
        (None, None) => true,
        (Some(start), Some(end)) => start.is_finite() && end.is_finite()
            && start >= -0.5 && end >= start && end <= 100000.0,
        _ => false,
    }
}

mod attack_window;

fn attack_window(rule: &HitboxRule) -> attack_window::Window {
    attack_window::Window::new(rule.frame_start, rule.frame_end, rule.func.as_deref(),
        rule.overrides.as_ref().and_then(|o| o.source_attack))
}

fn valid_attack_rule(rule: &HitboxRule, raw: &serde_json::Value, live: bool) -> bool {
    if let Some(inj) = &rule.inject {
        return !rule.suppress && rule.hitbox_id.is_none() && rule.overrides.is_none()
            && rule.frame_start.is_none() && rule.frame_end.is_none() && rule.func.is_none()
            && (matches!(inj.command.as_deref(), Some("ATTACK" | "ATTACK_PHASE" | "ATTACK_NEW"))
                || (live && inj.command.as_deref() == Some("ATTACK_IGNORE_THROW")))
            && inj.args.len() == 36
            && matches!(inj.args.first(), Some(LuaArg::Int(id)) if (0..=7).contains(id))
            && inj.frame.is_finite() && (0.0..=9998.0).contains(&inj.frame)
            && matches!(inj.args.get(1), Some(LuaArg::Int(_)))
            && matches!(inj.args.get(2), Some(LuaArg::Hash(_)))
            && matches!(inj.args.get(32), Some(LuaArg::Hash(_)))
            && inj.args[3..12].iter().chain(&inj.args[15..17])
                .all(|arg| matches!(arg, LuaArg::Num(_) | LuaArg::Int(_)))
            && (inj.args[12..15].iter().all(|arg| matches!(arg, LuaArg::Nil))
                || inj.args[12..15].iter().all(|arg| matches!(arg, LuaArg::Num(_) | LuaArg::Int(_))))
            && inj.args[17..32].iter().chain(&inj.args[33..36])
                .all(|arg| matches!(arg, LuaArg::Num(_) | LuaArg::Int(_) | LuaArg::Bool(_)))
            && inj.args.iter().all(|arg| !matches!(arg, LuaArg::Num(v) if !v.is_finite()));
    }
    if rule.func.as_deref() == Some("ATTACK_VARIANT") {
        return !rule.suppress && rule.inject.is_none() && rule.hitbox_id.is_some_and(|id| id < 8)
            && valid_window(rule) && rule.frame_start.is_some()
            && exact_overrides(raw, &["source_attack", "damage"])
            && rule.overrides.as_ref().is_some_and(|o| {
                o.source_attack.is_some_and(|a| a.iter().all(|v| v.is_finite()))
                    && (o.damage.is_some_and(|v| v.is_finite() && v >= 0.)
                        || (live && raw["overrides"]["damage"].is_null()))
            });
    }
    if !rule.hitbox_id.is_some_and(|id| id < 8) || !valid_window(rule)
        || rule.func.as_deref().is_some_and(|func| !matches!(func, "ATTACK" | "ATTACK_IGNORE_THROW"))
    { return false; }
    if rule.suppress {
        return rule.frame_start.is_some()
            && (rule.overrides.is_none() || exact_overrides(raw, &["source_attack"]));
    }
    // Only the modeled ATTACK payload, never other categories' override slots.
    let allowed = ["source_attack", "part", "bone", "damage", "angle", "kbg", "fkb", "bkb",
        "size", "x", "y", "z", "x2", "y2", "z2", "capsule", "hitlag", "sdi", "setoff", "lr_check",
        "clang", "add_attack", "hitbox_attr", "ground_or_air", "mtk", "shield_disable",
        "reflectable", "absorbable", "landing_attack", "situation_mask", "category_mask",
        "part_mask", "no_finish_camera", "collision_attr", "sound_level", "sound_attr", "attack_region"];
    rule.overrides.is_some() && raw["overrides"].as_object()
        .is_some_and(|fields| fields.keys().all(|key| allowed.contains(&key.as_str())))
}

fn valid_specialized_rule(rule: &HitboxRule, raw: &serde_json::Value) -> bool {
    use hitbox_viewer::{CAT_ABS, CAT_GRAB, CAT_SEARCH, CAT_ATTACK_FP};
    if rule.suppress || rule.inject.is_some() || rule.func.is_some()
        || !rule.hitbox_id.is_some_and(|id| id < 8)
        || rule.frame_start.is_none() || !valid_window(rule)
    { return false; }
    let geometry = ["bone", "size", "x", "y", "z", "x2", "y2", "z2", "capsule"];
    let fp = ["part", "damage", "angle", "kbg", "fkb", "bkb", "hitlag", "sdi",
        "clang", "ground_or_air", "reflectable", "absorbable", "collision_attr",
        "sound_level", "sound_attr", "attack_region", "lr_check"];
    let abs = ["damage", "angle", "kbg", "fkb", "bkb", "hitlag", "lr_check",
        "collision_attr", "sound_level", "sound_attr", "attack_region"];
    let allowed: &[&str] = match rule.category {
        CAT_ABS if matches!(rule.hitbox_id, Some(0 | 1)) => &abs,
        CAT_GRAB | CAT_SEARCH => &geometry,
        CAT_ATTACK_FP => &fp,
        _ => return false,
    };
    rule.overrides.is_some() && raw["overrides"].as_object().is_some_and(|fields|
        !fields.is_empty() && fields.iter().all(|(key,value)| allowed.contains(&key.as_str()) && !value.is_null()))
}

// Wind replacement uses the existing live suppression, injection and optional erase.
fn wind_rule_part(rule: &HitboxRule) -> Option<(u64, usize, f32)> {
    if rule.func.is_some() || rule.overrides.is_some() { return None; }
    if rule.suppress {
        if rule.inject.is_some() || !valid_window(rule) { return None; }
        let (start, end) = rule.frame_start.zip(rule.frame_end)?;
        let frame = start + 0.5;
        if frame.fract() != 0.0 || !(0.0..=9998.0).contains(&frame)
            || end < frame || end > frame + 0.5 { return None; }
        return rule.hitbox_id.filter(|id| *id < 8).map(|id| (id, 0, frame));
    }
    if rule.hitbox_id.is_some() || rule.frame_start.is_some() || rule.frame_end.is_some() {
        return None;
    }
    let inj = rule.inject.as_ref()?;
    if !inj.frame.is_finite() || !(0.0..=9999.0).contains(&inj.frame) || inj.frame.fract() != 0.0 {
        return None;
    }
    if inj.command.as_deref() == Some("AREA_WIND_ERASE") {
        return match inj.args.as_slice() {
            [LuaArg::Int(id)] if (0..=7).contains(id) => Some((*id as u64, 2, inj.frame)),
            _ => None,
        };
    }
    let arity = match inj.command.as_deref()? {
        "AREA_WIND_2ND_RAD" => 8,
        "AREA_WIND_2ND" | "AREA_WIND_2ND_RAD_arg9" => 9,
        "AREA_WIND_2ND_arg10" => 10,
        _ => return None,
    };
    if inj.args.len() != arity || !inj.args.iter().all(|arg| matches!(arg, LuaArg::Num(v) if v.is_finite())) {
        return None;
    }
    match inj.args.first()? {
        LuaArg::Num(id) if (0.0..=7.0).contains(id) && id.fract() == 0.0 => Some((*id as u64, 1, inj.frame)),
        _ => None,
    }
}

fn valid_native_attack_mod_rule(rule: &HitboxRule, raw: &serde_json::Value) -> bool {
    !rule.suppress && rule.inject.is_none() && rule.func.is_none()
        && rule.hitbox_id.is_some_and(|id| id < 8)
        && rule.frame_start.is_some() && valid_window(rule)
        && exact_overrides(raw, &["atk_mod_value"])
        && rule.overrides.as_ref().and_then(|o| o.atk_mod_value)
            .is_some_and(|v| v.is_finite() && v >= 0.0)
}

fn valid_native_hurt_rule(rule: &HitboxRule, raw: &serde_json::Value) -> bool {
    if rule.suppress || rule.inject.is_some() || rule.overrides.is_none()
        || rule.frame_start.is_none() || !valid_window(rule) { return false; }
    let Some(id) = rule.hitbox_id else { return false; };
    let status = exact_overrides(raw, &["hit_status"])
        && raw["overrides"]["hit_status"].as_i64().is_some_and(|v| (0..=3).contains(&v));
    match rule.func.as_deref() {
        Some("HIT_NODE") => valid_motion(id) && status,
        Some("HIT_NO") => id < 128 && status,
        Some("WHOLE_HIT") => id == u64::MAX - 1 && status,
        Some("DAMAGE_NO_REACTION") => id == u64::MAX - 3
            && exact_overrides(raw, &["hurt_condition_mode", "hurt_condition_value"])
            && raw["overrides"]["hurt_condition_mode"].as_i64().is_some_and(|v| (-1..=4).contains(&v))
            && raw["overrides"]["hurt_condition_value"].as_f64().is_some_and(|v|
                v.is_finite() && v >= 0.0 && v <= f32::MAX as f64),
        _ => false,
    }
}

fn new_hurt_endpoint(rule: &HitboxRule) -> Option<(f32, i64)> {
    if rule.suppress || rule.overrides.is_some() || rule.frame_start.is_some()
        || rule.frame_end.is_some() || rule.func.as_deref() != Some("HIT_NO") { return None; }
    let inj = rule.inject.as_ref()?;
    if inj.command.as_deref() != Some("HIT_NO") || !inj.frame.is_finite()
        || !(0.0..=9998.0).contains(&inj.frame) || inj.frame.fract() != 0.0 { return None; }
    match inj.args.as_slice() {
        [LuaArg::Int(index), LuaArg::Int(status)] if (0..128).contains(index)
            && (0..=3).contains(status) && rule.hitbox_id == Some(*index as u64) => Some((inj.frame, *status)),
        _ => None,
    }
}

fn valid_lifetime_rule(rule: &HitboxRule) -> bool {
    if rule.suppress || rule.overrides.is_some() || rule.func.is_some()
        || !rule.hitbox_id.is_some_and(|id| id < 8) { return false; }
    match &rule.inject {
        None => rule.frame_start.is_some() && valid_window(rule),
        Some(inj) => rule.frame_start.is_none()
            && inj.command.as_deref() == Some("ATTACK_CLEAR_ID")
            && matches!(inj.args.as_slice(), [LuaArg::Int(id)] if Some(*id as u64) == rule.hitbox_id)
            && inj.frame.is_finite() && (0.0..=9999.0).contains(&inj.frame)
            && rule.frame_end.is_none_or(|end| end.is_finite() && end >= inj.frame && end <= inj.frame + 0.5),
    }
}

fn structural_point_frame(rule: &HitboxRule) -> Option<f32> {
    use hitbox_viewer::{CAT_REVERSE_LR, CAT_SET_AIR, CAT_KINETIC_CLEAR_SPEED_ALL};
    let (command, key, func) = match rule.category {
        CAT_REVERSE_LR => ("REVERSE_LR", 0, None),
        CAT_SET_AIR => ("SET_AIR", u64::MAX - 2, Some("SET_AIR")),
        CAT_KINETIC_CLEAR_SPEED_ALL => ("KineticModule::clear_speed_all", u64::MAX - 3,
            Some("KineticModule::clear_speed_all")),
        _ => return None,
    };
    if rule.func.as_deref() != func || rule.overrides.is_some() { return None; }
    if rule.suppress {
        let (start, end) = rule.frame_start.zip(rule.frame_end)?;
        let frame = start + 0.5;
        (rule.inject.is_none() && rule.hitbox_id == Some(key) && valid_window(rule)
            && (0.0..=99999.0).contains(&frame) && frame.fract() == 0.0
            && end > frame && end <= frame + 0.5).then_some(frame)
    } else {
        let inj = rule.inject.as_ref()?;
        (rule.hitbox_id.is_none() && rule.frame_start.is_none() && rule.frame_end.is_none()
            && inj.command.as_deref() == Some(command) && inj.args.is_empty()
            && (0.0..=99999.0).contains(&inj.frame) && inj.frame.fract() == 0.0)
            .then_some(inj.frame)
    }
}

fn friction_point_frame(rule: &HitboxRule, raw: &serde_json::Value) -> Option<f32> {
    let func = "KineticModule::set_consider_ground_friction";
    if rule.func.as_deref() != Some(func) { return None; }
    if let Some(inj) = &rule.inject {
        return (!rule.suppress && rule.overrides.is_none() && rule.hitbox_id.is_none()
            && rule.frame_start.is_none() && rule.frame_end.is_none()
            && inj.command.as_deref() == Some(func)
            && matches!(inj.args.as_slice(), [LuaArg::Bool(_), LuaArg::Int(attribute)]
                if i32::try_from(*attribute).is_ok())
            && (0.0..=99999.0).contains(&inj.frame) && inj.frame.fract() == 0.0)
            .then_some(inj.frame);
    }
    let (start, end) = rule.frame_start.zip(rule.frame_end)?;
    let frame = start + 0.5;
    let payload_valid = if rule.suppress { rule.overrides.is_none() } else {
        raw["overrides"].as_object().is_some_and(|fields| !fields.is_empty()
            && fields.iter().all(|(field,value)| match field.as_str() {
                "kinetic_ground_friction" => value.is_boolean(),
                "kinetic_ground_friction_energy" => value.as_i64().is_some_and(|v| i32::try_from(v).is_ok()),
                _ => false,
            }))
    };
    (rule.hitbox_id.is_some() && valid_window(rule) && (0.0..=99999.0).contains(&frame)
        && frame.fract() == 0.0 && end > frame && end <= frame + 0.5 && payload_valid).then_some(frame)
}

fn decode(raw: &str, scripts: bool) -> Result<Snapshot, String> {
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    let snapshot: Snapshot = serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
    if snapshot.format_version != 1 || snapshot.game_version != "13.0.5" {
        return Err("unsupported snapshot version".into());
    }
    if snapshot.mechanics.as_ref().is_some_and(|m| !m.valid() || (!m.active() && !m.ledge_hogging)) {
        return Err("invalid mechanics settings".into());
    }
    if snapshot.hitbox_rules_scoped.is_empty() && snapshot.cancel_rules_scoped.is_empty()
        && snapshot.recovery_rules_scoped.is_empty() && snapshot.spawn_rules_scoped.is_empty()
        && snapshot.mechanics.is_none()
        && snapshot.trait_rules.is_empty()
        && !scripts {
        return Err("empty snapshot".into());
    }

    if snapshot.spawn_rules_scoped.len() > 4096 { return Err("effect rule limit exceeded".into()); }
    let mut spawn_windows: HashMap<(i32, u8, u64, u64), Vec<(f32, f32)>> = HashMap::new();
    if !snapshot.spawn_rules_scoped.is_empty() {
        let raw_spawns = value["spawn_rules_scoped"].as_array().ok_or("missing effect rules")?;
        for (rule, raw_rule) in snapshot.spawn_rules_scoped.iter().zip(raw_spawns) {
            let kind = rule.fighter_kind.filter(|kind| *kind >= 0).ok_or("missing effect fighter")?;
            let motion = rule.motion.filter(|m| valid_motion(*m)).ok_or("invalid effect motion")?;
            let (start, end) = rule.frame_start.zip(rule.frame_end).ok_or("missing effect window")?;
            let allowed = ["fighter_kind", "costume_slots", "eff_hash", "suppress", "motion",
                "frame_start", "frame_end", "pos", "rot", "scale", "rate", "tint", "alpha",
                "particle_tint", "camera_offset", "scale_w"];
            let transform = rule.pos.is_some() || rule.rot.is_some() || rule.scale.is_some();
            let modifiers = rule.rate.is_some() || rule.tint.is_some() || rule.alpha.is_some()
                || rule.particle_tint.is_some() || rule.camera_offset.is_some() || rule.scale_w.is_some();
            if !raw_rule.as_object().is_some_and(|fields| fields.keys().all(|key| allowed.contains(&key.as_str())))
                || !valid_scope(rule.costume_slots.as_deref()) || !valid_motion(rule.eff_hash)
                || (rule.suppress && (transform || modifiers)) || !start.is_finite() || !end.is_finite()
                || start < -0.5 || end > 100000.0 || start >= end || end - start > 1.0
                || (!rule.suppress && !transform && !modifiers)
                || (transform && (!rule.pos.is_some_and(|v| v.iter().all(|x| x.is_finite()))
                    || !rule.rot.is_some_and(|v| v.iter().all(|x| x.is_finite()))
                    || !rule.scale.is_some_and(|v| v.is_finite() && v > 0.0)))
                || rule.rate.is_some_and(|v| !v.is_finite() || v <= 0.0)
                || rule.tint.is_some_and(|v| v.iter().any(|x| !x.is_finite() || *x < 0.0))
                || rule.alpha.is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
                || rule.particle_tint.is_some_and(|v| v.iter().any(|x| !x.is_finite() || *x < 0.0))
                || rule.camera_offset.is_some_and(|v| !v.is_finite())
                || rule.scale_w.as_ref().is_some_and(|v| !(1..=3).contains(&v.len()) || v.iter().any(|x| !x.is_finite()))
            {
                return Err("invalid or unsupported native effect rule".into());
            }
            for &slot in rule.costume_slots.as_deref().unwrap() {
                let windows = spawn_windows.entry((kind, slot, motion, rule.eff_hash)).or_default();
                if windows.iter().any(|&(a, b)| start <= b && end >= a) {
                    return Err("overlapping native effect rules".into());
                }
                windows.push((start, end));
            }
        }
    }
    let raw_rules = value["hitbox_rules_scoped"].as_array().ok_or("missing hitbox rules")?;
    let mut seen = HashSet::new();
    let mut attack_windows: HashMap<(i32, u8, u64, u64), Vec<attack_window::Window>> = HashMap::new();
    let mut attack_injections = HashSet::new();
    let mut attack_slots = std::collections::HashMap::new();
    let mut specialized_ids = HashSet::new();
    let mut attack_mod_windows: HashMap<(i32, u8, u64, u8, u64), Vec<(f32, f32)>> = HashMap::new();
    let mut shieldstun_scopes = HashSet::new();
    let mut setoff_scopes = HashSet::new();
    let mut hurt_structural = HashSet::new();
    let mut hurt_endpoints: HashMap<(i32, u8, u64), (u64, Vec<(f32, i64)>)> = HashMap::new();
    let mut hurt_windows: HashMap<(i32, u8, u64, String, u64), Vec<(f32, f32)>> = HashMap::new();
    let mut wind_parts: HashMap<(i32, u8, u64, u64), [Option<f32>; 3]> = HashMap::new();
    let mut sound_windows: HashMap<(i32, u8, u64, String, u64), Vec<(f32, f32)>> = HashMap::new();
    let mut sound_injections = HashSet::new();
    let mut expression_windows: HashMap<(i32, u8, u64, String, u64), Vec<(f32, f32)>> = HashMap::new();
    let mut expression_injections = HashSet::new();
    let mut point_windows: HashMap<(i32, u8, u64, u8, u64), Vec<(f32, f32)>> = HashMap::new();
    let mut structural_points = HashSet::new();
    for (rule, raw_rule) in snapshot.hitbox_rules_scoped.iter().zip(raw_rules) {
        let kind = rule.fighter_kind.filter(|kind| *kind >= 0).ok_or("missing fighter")?;
        if !valid_scope(rule.costume_slots.as_deref()) || !valid_motion(rule.motion)
            || (rule.suppress && !matches!(rule.category, hitbox_viewer::CAT_ATTACK | hitbox_viewer::CAT_WIND | hitbox_viewer::CAT_SOUND | hitbox_viewer::CAT_EXPRESSION
                | hitbox_viewer::CAT_REVERSE_LR | hitbox_viewer::CAT_SET_AIR | hitbox_viewer::CAT_KINETIC_CLEAR_SPEED_ALL
                | hitbox_viewer::CAT_KINETIC_SET_CONSIDER_GROUND_FRICTION))
            || !seen.insert(raw_rule.to_string())
        {
            return Err("invalid or duplicate scoped rule".into());
        }
        match rule.category {
            hitbox_viewer::CAT_ATTACK if valid_attack_rule(rule, raw_rule, false) => {
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    if let Some(inj) = &rule.inject {
                        let LuaArg::Int(id) = &inj.args[0] else { unreachable!() };
                        let key = (kind, slot, rule.motion, *id);
                        let phased = inj.command.as_deref() != Some("ATTACK");
                        if attack_slots.insert(key, phased).is_some_and(|past| !past || !phased)
                            || !attack_injections.insert((key, inj.frame.max(0.0).to_bits()))
                        {
                            return Err("multiple injected ATTACK phases for one ID".into());
                        }
                    } else {
                        let id = rule.hitbox_id.unwrap();
                        let windows = attack_windows.entry((kind, slot, rule.motion, id)).or_default();
                        let next = attack_window(rule);
                        if windows.iter().any(|w| w.conflicts(next)) {
                            return Err("overlapping native ATTACK rules".into());
                        }
                        windows.push(next);
                    }
                }
            }
            hitbox_viewer::CAT_EXPRESSION => {
                let func = rule.func.as_deref().ok_or("missing expression command")?;
                if !matches!(func, "QUAKE" | "FT_ATTACK_ABS_CAMERA_QUAKE" | "RUMBLE_HIT" | "ControlModule::set_rumble") {
                    return Err("unknown expression command".into());
                }
                let id = rule.hitbox_id.ok_or("missing expression key")?;
                if let Some(inj) = &rule.inject {
                    if rule.suppress || rule.overrides.is_some() || rule.frame_start.is_some()
                        || rule.frame_end.is_some() || inj.command.as_deref() != Some(func)
                        || !inj.frame.is_finite() || !(0.0..=99999.0).contains(&inj.frame)
                        || inj.frame.fract() != 0.0 || !valid_expression_payload(func, &inj.args)
                        || !(0x4558_5052_0000_0000..0x4558_5052_0000_0200).contains(&id)
                    { return Err("invalid expression injection".into()); }
                    for &slot in rule.costume_slots.as_deref().unwrap() {
                        if !expression_injections.insert((kind, slot, rule.motion, id)) {
                            return Err("duplicate expression injection".into());
                        }
                    }
                } else {
                    let (start, end) = rule.frame_start.zip(rule.frame_end).ok_or("missing expression window")?;
                    let valid_payload = if rule.suppress {
                        rule.overrides.is_none()
                    } else {
                        exact_overrides(raw_rule, &["expression_args"])
                            && rule.overrides.as_ref().and_then(|o| o.expression_args.as_ref())
                                .is_some_and(|args| valid_expression_payload(func, args))
                    };
                    if !start.is_finite() || !end.is_finite() || start < -0.5
                        || end > 100000.0 || start >= end || end - start > 1.0 || !valid_payload
                    { return Err("invalid native expression rule".into()); }
                    for &slot in rule.costume_slots.as_deref().unwrap() {
                        let windows = expression_windows.entry((kind, slot, rule.motion, func.to_owned(), id)).or_default();
                        if windows.iter().any(|&(a,b)| a <= end && start <= b) {
                            return Err("overlapping expression rules".into());
                        }
                        windows.push((start,end));
                    }
                }
            }
            hitbox_viewer::CAT_SOUND => {
                let func = rule.func.as_deref().ok_or("missing sound command")?;
                let count = hitbox_viewer::sound_hooks::injection_arg_count(func).ok_or("unknown sound command")?;
                let id = rule.hitbox_id.ok_or("missing sound key")?;
                if let Some(inj) = &rule.inject {
                    if rule.suppress || rule.overrides.is_some() || rule.frame_start.is_some()
                        || rule.frame_end.is_some() || inj.command.as_deref() != Some(func)
                        || func == "SET_PLAY_INHIVIT" || !inj.frame.is_finite()
                        || !(0.0..=99999.0).contains(&inj.frame) || inj.frame.fract() != 0.0
                        || inj.args.len() != count
                        || !inj.args.iter().all(|arg| matches!(arg, LuaArg::Hash(h) if valid_motion(*h)))
                        || !(0x5355_4e44_0000_0000..0x5355_4e44_0000_0200).contains(&id)
                    { return Err("invalid sound injection".into()); }
                    for &slot in rule.costume_slots.as_deref().unwrap() {
                        if !sound_injections.insert((kind, slot, rule.motion, id)) {
                            return Err("duplicate sound injection".into());
                        }
                    }
                } else {
                    let (start, end) = rule.frame_start.zip(rule.frame_end).ok_or("missing sound window")?;
                    let valid_payload = if rule.suppress {
                        rule.overrides.is_none() && func != "SET_PLAY_INHIVIT"
                    } else {
                        exact_overrides(raw_rule, &["sound_hashes"])
                            && rule.overrides.as_ref().and_then(|o| o.sound_hashes.as_ref())
                                .is_some_and(|hashes| hashes.len() == count - usize::from(func == "SET_PLAY_INHIVIT")
                                    && hashes.iter().all(|h| valid_motion(*h)))
                    };
                    if !valid_motion(id) || !start.is_finite() || !end.is_finite()
                        || start < -0.5 || end > 100000.0 || start >= end || end - start > 1.0
                        || !valid_payload { return Err("invalid native sound rule".into()); }
                    for &slot in rule.costume_slots.as_deref().unwrap() {
                        let windows = sound_windows.entry((kind, slot, rule.motion, func.to_owned(), id)).or_default();
                        if windows.iter().any(|&(a,b)| a <= end && start <= b) {
                            return Err("overlapping sound rules".into());
                        }
                        windows.push((start,end));
                    }
                }
            }
            hitbox_viewer::CAT_WIND => {
                let (id, part, frame) = wind_rule_part(rule).ok_or("invalid WIND replacement rule")?;
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    let parts = wind_parts.entry((kind, slot, rule.motion, id)).or_default();
                    if parts[part].replace(frame).is_some() {
                        return Err("duplicate WIND replacement part".into());
                    }
                }
            }
            hitbox_viewer::CAT_ABS | hitbox_viewer::CAT_GRAB | hitbox_viewer::CAT_SEARCH | hitbox_viewer::CAT_ATTACK_FP
                if valid_specialized_rule(rule, raw_rule) => {
                    for &slot in rule.costume_slots.as_deref().unwrap() {
                        if !specialized_ids.insert((kind, slot, rule.motion, rule.category, rule.hitbox_id.unwrap())) {
                            return Err("duplicate native specialized collision ID".into());
                        }
                    }
                }
            hitbox_viewer::CAT_ATK_POWER | hitbox_viewer::CAT_ATK_SETOFF_MUL
                if valid_native_attack_mod_rule(rule, raw_rule) => {
                    let (start, end) = rule.frame_start.zip(rule.frame_end).unwrap();
                    for &slot in rule.costume_slots.as_deref().unwrap() {
                        let windows = attack_mod_windows.entry((kind, slot, rule.motion,
                            rule.category, rule.hitbox_id.unwrap())).or_default();
                        if windows.iter().any(|&(a, b)| a <= end && start <= b) {
                            return Err("overlapping attack modifier rules".into());
                        }
                        windows.push((start, end));
                        if rule.category == hitbox_viewer::CAT_ATK_SETOFF_MUL {
                            setoff_scopes.insert((kind, slot, rule.motion));
                        }
                    }
                }
            CAT_SHIELDSTUN if validate_combat_rule(rule, raw_rule) => {
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    shieldstun_scopes.insert((kind, slot, rule.motion));
                }
            }
            hitbox_viewer::CAT_HURT if hitbox_viewer::valid_standalone_hurt_range(rule) => {
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    hurt_structural.insert((kind, slot, rule.motion));
                }
            }
            hitbox_viewer::CAT_HURT if rule.inject.is_some() => {
                let endpoint = new_hurt_endpoint(rule).ok_or("invalid hurtbox endpoint")?;
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    let entry = hurt_endpoints.entry((kind, slot, rule.motion))
                        .or_insert_with(|| (rule.hitbox_id.unwrap(), Vec::new()));
                    if entry.0 != rule.hitbox_id.unwrap() || entry.1.len() >= 2 {
                        return Err("multiple new hurtbox targets or endpoints".into());
                    }
                    entry.1.push(endpoint);
                }
            }
            hitbox_viewer::CAT_HURT if valid_native_hurt_rule(rule, raw_rule) => {
                let (start, end) = rule.frame_start.zip(rule.frame_end).unwrap();
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    let windows = hurt_windows.entry((kind, slot, rule.motion,
                        rule.func.clone().unwrap(), rule.hitbox_id.unwrap())).or_default();
                    if windows.iter().any(|&(a, b)| a <= end && start <= b) {
                        return Err("overlapping native hurtbox rules".into());
                    }
                    windows.push((start,end));
                }
            }
            CAT_ATTACK_LIFETIME if valid_lifetime_rule(rule) => {}
            hitbox_viewer::CAT_MOVEMENT_TRIAL if rule.overrides.is_none()
                && rule.frame_start.is_none() && rule.frame_end.is_none() => {}
            hitbox_viewer::CAT_REVERSE_LR | hitbox_viewer::CAT_SET_AIR | hitbox_viewer::CAT_KINETIC_CLEAR_SPEED_ALL => {
                let frame = structural_point_frame(rule).ok_or("invalid structural point rule")?;
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    if !structural_points.insert((kind, slot, rule.motion, rule.category, frame as u32)) {
                        return Err("duplicate or conflicting structural point rule".into());
                    }
                }
            }
            hitbox_viewer::CAT_KINETIC_SET_CONSIDER_GROUND_FRICTION => {
                let frame = friction_point_frame(rule, raw_rule).ok_or("invalid ground friction rule")?;
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    if !structural_points.insert((kind, slot, rule.motion, rule.category, frame as u32)) {
                        return Err("duplicate or conflicting ground friction rule".into());
                    }
                }
            }
            _ if valid_native_point_rule(rule, raw_rule) => {
                let (start,end) = rule.frame_start.zip(rule.frame_end).unwrap();
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    let key = (kind, slot, rule.motion, rule.category, rule.hitbox_id.unwrap_or(0));
                    let windows = point_windows.entry(key).or_default();
                    if windows.iter().any(|&(a,b)| a <= end && start <= b) {
                        return Err("overlapping native point rules".into());
                    }
                    windows.push((start,end));
                }
            }
            _ if validate_combat_rule(rule, raw_rule) => {}
            _ => return Err(format!("invalid or unsupported runtime category {}", rule.category)),
        }
    }
    if snapshot.hitbox_rules_scoped.iter().any(|rule| rule.category == CAT_MOTION_MODULE_SET_RATE
        && rule.inject.is_some() && rule.costume_slots.as_ref().is_some_and(|slots|
            slots.iter().any(|slot| point_windows.keys().any(|(kind, s, motion, cat, _)|
                Some(*kind) == rule.fighter_kind && *s == *slot && *motion == rule.motion
                && *cat == CAT_MOTION_MODULE_SET_RATE)))) {
        return Err("native playback rate conflicts with Animation Speed".into());
    }
    if !shieldstun_scopes.is_disjoint(&setoff_scopes) {
        return Err("native shield setoff conflicts with Shieldstun".into());
    }
    for (key, (_, endpoints)) in &hurt_endpoints {
        if !matches!(endpoints.as_slice(), [(start, 1..=3), (end, 0)] if start < end)
            || !hurt_structural.insert(*key) {
            return Err("unpaired or conflicting hurtbox endpoints".into());
        }
    }
    if hurt_windows.keys().any(|(kind, slot, motion, _, _)|
        hurt_structural.contains(&(*kind, *slot, *motion))) {
        return Err("mixed structural and native hurtbox rules".into());
    }
    for [native, spawn, erase] in wind_parts.values() {
        if native.is_none() || native != spawn || erase.is_some_and(|end| end <= spawn.unwrap_or(f32::INFINITY)) {
            return Err("unpaired WIND replacement".into());
        }
    }
    validate_dependencies(&snapshot)?;
    Ok(snapshot)
}

// Live also accepts editor-only operations. Check shared invariants without
// imposing the standalone exporter's narrower list of supported commands.
fn validate_dependencies(snapshot: &Snapshot) -> Result<(), String> {
    // A group index can alias any bone. Only distinct named nodes may
    // share a motion and costume, with one complete schedule per node.
    let mut ranges = HashMap::new();
    for rule in &snapshot.hitbox_rules_scoped {
        if rule.inject.as_ref().and_then(|i| i.command.as_deref()) != Some("HURT_RANGE_NATIVE") {
            continue;
        }
        let kind = rule.fighter_kind.filter(|k| *k >= 0).ok_or("missing hurtbox fighter")?;
        if !hitbox_viewer::valid_standalone_hurt_range(rule)
            || !valid_scope(rule.costume_slots.as_deref()) || !valid_motion(rule.motion)
        {
            return Err(format!("invalid hurtbox range fighter {kind} motion {} target {:?}", rule.motion, rule.hitbox_id));
        }
        let bone = rule.func.as_deref() == Some("HIT_NODE");
        let target = rule.hitbox_id.unwrap();
        for &slot in rule.costume_slots.iter().flatten() {
            let (named, ids) = ranges.entry((kind, slot, rule.motion))
                .or_insert_with(|| (bone, HashSet::new()));
            if (!ids.is_empty() && (!bone || !*named)) || !ids.insert(target) {
                return Err(format!("conflicting hurtbox range fighter {kind} c{slot:02} motion {} target {target}", rule.motion));
            }
        }
    }
    let traits = &snapshot.trait_rules;
    if traits.len() > crate::slight::fighter_traits::ROW_COUNT
        || traits.iter().enumerate().any(|(i, row)| !row.supported()
            || traits[..i].iter().any(|other| other.fighter == row.fighter)) {
        return Err("unsupported or duplicate fighter traits".into());
    }
    // Added-hitbox modifiers must refer to the same scoped runtime spawn and
    // its actual clear, never a native ATTACK or an ACMD source replacement.
    for rule in snapshot.hitbox_rules_scoped.iter().filter(|r| r.func.as_deref() == Some("ATTACK_INJECTED")) {
        let id = rule.hitbox_id.ok_or("missing injected combat ID")?;
        let (start, end) = rule.frame_start.zip(rule.frame_end).ok_or("missing injected combat window")?;
        for slot in rule.costume_slots.as_deref().ok_or("missing injected combat owner")? {
            let same_scope = |other: &&HitboxRule| other.fighter_kind == rule.fighter_kind
                && other.motion == rule.motion
                && other.costume_slots.as_ref().is_some_and(|slots| slots.contains(slot));
            let mut spawns = snapshot.hitbox_rules_scoped.iter().filter(same_scope)
                .filter(|other| other.category == hitbox_viewer::CAT_ATTACK)
                .filter_map(|other| other.inject.as_ref())
                .filter(|inj| matches!(inj.args.first(), Some(LuaArg::Int(value)) if *value == id as i64));
            let spawn = spawns.next().ok_or("missing injected combat ATTACK")?;
            if spawns.next().is_some() || spawn.frame != start
                || !matches!(spawn.args.get(1), Some(LuaArg::Int(0)))
            {
                return Err("ambiguous injected combat ATTACK".into());
            }
            let clears = snapshot.hitbox_rules_scoped.iter().filter(same_scope).filter(|other|
                other.category == CAT_ATTACK_LIFETIME && other.hitbox_id == Some(id)
                    && other.inject.as_ref().is_some_and(|inj|
                        inj.command.as_deref() == Some("ATTACK_CLEAR_ID") && inj.frame == end)).count();
            if clears != 1 {
                return Err("missing or ambiguous injected combat clear".into());
            }
        }
    }
    hitbox_viewer::validate_standalone_movement(&snapshot.hitbox_rules_scoped)?;
    if snapshot.cancel_rules_scoped.len() > jab_cancel::MAX_RULES
        || snapshot.cancel_rules_scoped.iter().any(|rule|
            !rule.valid() || !valid_motion(rule.motion) || !valid_scope(rule.costume_slots.as_deref()))
    {
        return Err("invalid scoped cancel rules".into());
    }
    if !crate::slight::recovery_trace::policy::valid_snapshot(&snapshot.recovery_rules_scoped)
        || snapshot.recovery_rules_scoped.iter().any(|rule| !valid_scope(Some(&rule.costume_slots)))
    {
        return Err("invalid scoped recovery rules".into());
    }
    Ok(())
}

#[cfg(feature = "shared-runtime")]
mod compose;
#[cfg(feature = "shared-runtime")]
pub(crate) mod shared;
#[cfg(feature = "shared-runtime")]
pub(crate) mod validation;
#[cfg(feature = "shared-live")]
pub(crate) mod live;

#[cfg(not(feature = "shared-runtime"))]
pub(crate) fn prepare() -> Result<Snapshot, String> {
    validate(RULES_JSON, cfg!(feature = "standalone-source-effects"))
}

fn validate(raw: &str, scripts: bool) -> Result<Snapshot, String> {
    if !ver::is_13_0_5() {
        return Err("Smash 13.0.5 required".into());
    }
    for name in ["hitbox", "agent", "systems", "movementtrial"] {
        if smash_utils::subsystem_disabled(name) {
            return Err(format!("required subsystem disabled: {name}"));
        }
    }
    let snapshot = decode(raw, scripts)?;
    validate_subsystems(&snapshot)?;
    Ok(snapshot)
}

fn validate_subsystems(snapshot: &Snapshot) -> Result<(), String> {
    if !snapshot.trait_rules.is_empty() && smash_utils::subsystem_disabled("traits") {
        return Err("required traits subsystem disabled".into());
    }
    if let Some(mechanics) = &snapshot.mechanics {
        if mechanics.active() && smash_utils::subsystem_disabled("wavedash_edge") {
            return Err("required wavedash subsystem disabled".into());
        }
        if mechanics.ledge_hogging && smash_utils::subsystem_disabled("ledgehog") {
            return Err("required ledge hogging subsystem disabled".into());
        }
    }
    let spawn_hooks_disabled = if cfg!(feature = "effect-transform-test") {
        smash_utils::subsystem_disabled("acmdtransform")
    } else {
        smash_utils::subsystem_disabled("acmd")
    };
    if !snapshot.spawn_rules_scoped.is_empty()
        && (spawn_hooks_disabled || smash_utils::subsystem_disabled("effect"))
    {
        return Err("required effect subsystem disabled".into());
    }
    for (category, subsystem) in [
        (CAT_SELF_DAMAGE_ACMD, "selfdamage"),
        (CAT_SELF_DAMAGE_PARAM, "selfdamage"),
        (CAT_SELF_DAMAGE_ADD, "selfdamage"),
        (CAT_MOVEMENT_NATIVE_PARAM, "selfdamage"),
        (CAT_MOVEMENT_NATIVE_PARAM, "movementnative"),
        (CAT_ATTACKER_HITLAG, "attacker_hitlag"),
        (CAT_ADDITIONAL_HITSTUN, "additional_hitstun"),
    ] {
        if snapshot.hitbox_rules_scoped.iter().any(|rule| rule.category == category)
            && smash_utils::subsystem_disabled(subsystem)
        {
            return Err(format!("required subsystem disabled: {subsystem}"));
        }
    }
    #[cfg(feature = "standalone-probe")]
    if snapshot.hitbox_rules_scoped.len() != 2
        || snapshot.cancel_rules_scoped.len() != 1
        || !snapshot.recovery_rules_scoped.is_empty()
        || !snapshot.spawn_rules_scoped.is_empty()
        || snapshot.mechanics.is_some()
        || snapshot.hitbox_rules_scoped.iter().any(|rule|
            rule.fighter_kind != Some(0) || rule.costume_slots.as_deref() != Some(&[0][..]))
        || snapshot.cancel_rules_scoped.iter().any(|rule|
            rule.fighter != "mario" || rule.costume_slots.as_deref() != Some(&[0][..]))
    {
        return Err("invalid standalone probe scope".into());
    }
    Ok(())
}

pub(crate) fn apply(snapshot: Snapshot) -> bool {
    if let Some(mechanics) = snapshot.mechanics {
        if let Err(error) = crate::slight::wavedash_edge::apply_standalone(mechanics) {
            crate::slight::diag::note(format!("MECHANICS refused: {error}"));
            skyline::println!("[Visionary standalone] Refused: {error}");
            return false;
        }
    }
    let hitboxes = snapshot.hitbox_rules_scoped.len();
    if !snapshot.trait_rules.is_empty() {
        crate::slight::fighter_traits::set_rules(snapshot.trait_rules);
        crate::slight::fighter_traits::tick();
    }
    let cancels = snapshot.cancel_rules_scoped.len();
    hitbox_viewer::set_rules(snapshot.hitbox_rules_scoped);
    jab_cancel::set_rules(snapshot.cancel_rules_scoped);
    let recovery = snapshot.recovery_rules_scoped.len();
    crate::slight::recovery_trace::set_standalone_rules(snapshot.recovery_rules_scoped);
    let spawns = snapshot.spawn_rules_scoped.len();
    if spawns != 0 {
        crate::slight::effect_viewer::spawn_rules::set_rules(snapshot.spawn_rules_scoped);
    }
    let mode = if cfg!(feature = "shared-live") { "Live base" } else { "TCP disabled" };
    skyline::println!("[Visionary standalone] Loaded {hitboxes} hitbox/movement rules, {cancels} cancel rules, {recovery} recovery rules, {spawns} spawn rules; {mode}");
    true
}
