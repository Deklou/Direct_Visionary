//! Load an immutable gameplay snapshot without the editor transport.
use crate::slight::{hitbox_viewer, jab_cancel, smash_utils, ver};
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
            _ => return Err(format!("unsupported runtime category {}", rule.category)),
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
