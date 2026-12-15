//! Fixed offline fixture. The editor/exporter is deliberately not involved in this probe.
use crate::slight::{hitbox_viewer, jab_cancel, smash_utils, ver};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    hitbox_rules_scoped: Vec<hitbox_viewer::HitboxRule>,
    cancel_rules_scoped: Vec<jab_cancel::CancelRule>,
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
    let snapshot: Snapshot = serde_json::from_str(include_str!("standalone_probe.json"))
        .map_err(|error| error.to_string())?;
    // The fixture is restricted to Mario c00; never allow a broad or incomplete probe.
    if snapshot.hitbox_rules_scoped.len() != 2
        || snapshot.cancel_rules_scoped.len() != 1
        || snapshot.hitbox_rules_scoped.iter().any(|rule|
            rule.fighter_kind != Some(0) || rule.costume_slots.as_deref() != Some(&[0][..]))
        || snapshot.cancel_rules_scoped.iter().any(|rule|
            rule.fighter != "mario" || rule.costume_slots.as_deref() != Some(&[0][..]) || !rule.enabled)
    {
        return Err("invalid standalone probe scope".into());
    }
    Ok(snapshot)
}

pub(crate) fn apply(snapshot: Snapshot) {
    hitbox_viewer::set_rules(snapshot.hitbox_rules_scoped);
    jab_cancel::set_rules(snapshot.cancel_rules_scoped);
    skyline::println!("[Visionary standalone] Embedded probe loaded; TCP disabled");
}
