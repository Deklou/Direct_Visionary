// Validate both sides of the ABI. Never append arbitrary or overlapping snapshots.
pub(crate) fn fixture(raw: &str) -> Option<usize> {
    let json: serde_json::Value = serde_json::from_str(raw).ok()?;
    let rules = json["hitbox_rules_scoped"].as_array()?;
    let (kind, motion, damage) = match rules.len() {
        4 => (21, 41277334910u64, 20.0),
        3 => (18, 46371980006u64, 30.0),
        _ => return None,
    };
    let expected: Vec<_> = (0..rules.len()).map(|id| serde_json::json!({
        "fighter_kind": kind, "motion": motion, "hitbox_id": id,
        "costume_slots": [0,1,2,3,4,5,6,7], "suppress": false,
        "overrides": {"damage": damage}
    })).collect();
    let valid = json == serde_json::json!({
        "format_version": 1, "game_version": "13.0.5",
        "hitbox_rules_scoped": expected, "cancel_rules_scoped": [],
        "spawn_rules_scoped": [], "recovery_rules_scoped": []
    });
    valid.then_some(rules.len())
}

// A previous connection's snapshot must not override a newly joined game.
pub(crate) fn active(session: u64, published: u64) -> bool {
    session != 0 && session == published
}

pub(crate) fn damage(base: f32, live: Option<f32>, session: u64, published: u64) -> f32 {
    if active(session, published) { live.unwrap_or(base) } else { base }
}
