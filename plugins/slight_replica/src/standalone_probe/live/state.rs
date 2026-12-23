use super::compose::config;
use serde_json::{json, Value};
use std::sync::Mutex;

// Compare exact serialized families so changing a hit never resets unrelated latches.
pub(super) type Families = [Vec<u8>; 8];

pub(super) const KEYS: [&str; 8] = [
    "mechanics",
    "hitbox_rules_scoped",
    "cancel_rules_scoped",
    "recovery_rules_scoped",
    "spawn_rules_scoped",
    "effect_control_rules_scoped",
    "hurtbox_geometry_rules_scoped",
    "trait_rules",
];

pub(super) fn families(rules: &Value, extras: &Value) -> Families {
    std::array::from_fn(|i| {
        let v = if i < 5 || i == 7 {
            &rules[KEYS[i]]
        } else {
            &extras[KEYS[i]]
        };
        if v.is_null()
            || v.as_array().is_some_and(Vec::is_empty)
            || (i == 0 && *v == json!(config::Snapshot::default()))
        {
            Vec::new()
        } else {
            v.to_string().into_bytes()
        }
    })
}

// The installed rules belong to the game, even if the next frame runs on another thread.
static INSTALLED: Mutex<Option<Families>> = Mutex::new(None);

pub(super) fn install(
    base: &Families,
    next: Option<Families>,
    apply: impl FnOnce([bool; 8]) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let mut installed = INSTALLED.try_lock().map_err(|_| "Live state unavailable")?;
    let old = installed.as_ref().unwrap_or(base);
    let new = next.as_ref().unwrap_or(base);
    apply(std::array::from_fn(|i| old[i] != new[i]))?;
    *installed = next;
    Ok(())
}
