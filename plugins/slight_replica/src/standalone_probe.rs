//! Load an immutable gameplay snapshot without the editor transport.
use crate::slight::{hitbox_viewer, jab_cancel, smash_utils, ver};
use crate::slight::hitbox_viewer::{
    HitboxRule, LuaArg, CAT_MOTION_MODULE_SET_RATE, CAT_SELF_DAMAGE_ACMD, CAT_SELF_DAMAGE_PARAM,
    CAT_SELF_DAMAGE_ADD, CAT_SHIELDSTUN, CAT_SHIELD_PUSHBACK, CAT_ATTACKER_HITLAG,
    CAT_ADDITIONAL_HITSTUN, CAT_MOVEMENT_NATIVE_PARAM,
};
use std::collections::HashSet;

#[cfg(feature = "standalone-probe")]
const RULES_JSON: &str = include_str!("standalone_probe.json");
#[cfg(all(feature = "standalone-runtime", not(feature = "standalone-probe")))]
const RULES_JSON: &str = include_str!(env!("VISIONARY_RUNTIME_RULES"));

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    format_version: u32,
    game_version: String,
    hitbox_rules_scoped: Vec<hitbox_viewer::HitboxRule>,
    cancel_rules_scoped: Vec<jab_cancel::CancelRule>,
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

fn validate_combat_rule(rule: &HitboxRule, raw: &serde_json::Value) -> bool {
    let untimed = rule.frame_start.is_none() && rule.frame_end.is_none();
    let multiplier = rule.overrides.as_ref().and_then(|o| o.atk_mod_value);
    let value_in = |min, max| multiplier.is_some_and(|v| v.is_finite() && v >= min && v <= max);
    match rule.category {
        CAT_SHIELDSTUN | CAT_SHIELD_PUSHBACK => untimed && rule.inject.is_none()
            && rule.hitbox_id.is_none() && rule.func.is_none()
            && exact_overrides(raw, &["atk_mod_value"])
            && value_in(if rule.category == CAT_SHIELDSTUN { 0.1 } else { 0.0 }, 100.0),
        CAT_ATTACKER_HITLAG => rule.hitbox_id.is_some_and(|id| id < 8)
            && rule.inject.is_none() && rule.func.is_none()
            && exact_overrides(raw, &["atk_mod_value"]) && value_in(0.0, 5.0)
            && rule.frame_start.zip(rule.frame_end).is_some_and(|(start,end)|
                start.is_finite() && end.is_finite() && start >= 0.0 && end <= 100000.0 && start < end),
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

fn decode(raw: &str) -> Result<Snapshot, String> {
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    let snapshot: Snapshot = serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
    if snapshot.format_version != 1 || snapshot.game_version != "13.0.5" {
        return Err("unsupported snapshot version".into());
    }
    if snapshot.hitbox_rules_scoped.is_empty() && snapshot.cancel_rules_scoped.is_empty() {
        return Err("empty snapshot".into());
    }
    let raw_rules = value["hitbox_rules_scoped"].as_array().ok_or("missing hitbox rules")?;
    let mut attacks = HashSet::new();
    for (rule, raw_rule) in snapshot.hitbox_rules_scoped.iter().zip(raw_rules) {
        let kind = rule.fighter_kind.filter(|kind| *kind >= 0).ok_or("missing fighter")?;
        if !valid_scope(rule.costume_slots.as_deref()) || !valid_motion(rule.motion) || rule.suppress {
            return Err("invalid scoped hitbox or movement rule".into());
        }
        match rule.category {
            hitbox_viewer::CAT_ATTACK => {
                let id = rule.hitbox_id.ok_or("missing hitbox id")?;
                let damage_only = raw_rule["overrides"].as_object().is_some_and(|fields|
                    fields.len() == 1 && fields.contains_key("damage"));
                if !damage_only || !rule.overrides.as_ref().and_then(|o| o.damage)
                    .is_some_and(|damage| damage.is_finite() && damage >= 0.0)
                    || rule.inject.is_some() || rule.frame_start.is_some() || rule.frame_end.is_some()
                    || rule.func.as_deref().is_some_and(|func| func != "ATTACK")
                {
                    return Err("only unique native ATTACK damage overrides are supported".into());
                }
                for &slot in rule.costume_slots.as_deref().unwrap() {
                    if !attacks.insert((kind, slot, rule.motion, id)) {
                        return Err("overlapping attack rules".into());
                    }
                }
            }
            hitbox_viewer::CAT_MOVEMENT_TRIAL if rule.overrides.is_none()
                && rule.frame_start.is_none() && rule.frame_end.is_none() => {}
            _ if validate_combat_rule(rule, raw_rule) => {}
            _ => return Err(format!("invalid or unsupported runtime category {}", rule.category)),
        }
    }
    hitbox_viewer::validate_standalone_movement(&snapshot.hitbox_rules_scoped)?;
    if snapshot.cancel_rules_scoped.len() > jab_cancel::MAX_RULES
        || snapshot.cancel_rules_scoped.iter().any(|rule|
            !rule.valid() || !valid_motion(rule.motion) || !valid_scope(rule.costume_slots.as_deref()))
    {
        return Err("invalid scoped cancel rules".into());
    }
    Ok(snapshot)
}

pub(crate) fn prepare() -> Result<Snapshot, String> {
    if !ver::is_13_0_5() {
        return Err("Smash 13.0.5 required".into());
    }
    for name in ["hitbox", "agent", "systems", "movementtrial"] {
        if smash_utils::subsystem_disabled(name) {
            return Err(format!("required subsystem disabled: {name}"));
        }
    }
    let snapshot = decode(RULES_JSON)?;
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
        || snapshot.hitbox_rules_scoped.iter().any(|rule|
            rule.fighter_kind != Some(0) || rule.costume_slots.as_deref() != Some(&[0][..]))
        || snapshot.cancel_rules_scoped.iter().any(|rule|
            rule.fighter != "mario" || rule.costume_slots.as_deref() != Some(&[0][..]))
    {
        return Err("invalid standalone probe scope".into());
    }
    Ok(snapshot)
}

pub(crate) fn apply(snapshot: Snapshot) {
    let hitboxes = snapshot.hitbox_rules_scoped.len();
    let cancels = snapshot.cancel_rules_scoped.len();
    hitbox_viewer::set_rules(snapshot.hitbox_rules_scoped);
    jab_cancel::set_rules(snapshot.cancel_rules_scoped);
    skyline::println!("[Visionary standalone] Loaded {hitboxes} hitbox/movement rules, {cancels} cancel rules; TCP disabled");
}
