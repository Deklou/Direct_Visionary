//! One independent witness per Live family, shared by editor and planner tests.
use serde_json::{json, Value};

const H: &str = "hitbox_rules_scoped";
const C: &str = "cancel_rules_scoped";
const RECOVERY: &str = "recovery_rules_scoped";
const SPAWNS: &str = "spawn_rules_scoped";
const CONTROL: &str = "effect_control_rules_scoped";
const GEOMETRY: &str = "hurtbox_geometry_rules_scoped";
const TRAITS: &str = "trait_rules";
const MECHANICS: &str = "wavedash_mechanics";

// This order is the driver's installation contract, independent of Live key order.
pub(super) const INPUTS: [&str; 8] = [MECHANICS, H, C, RECOVERY, SPAWNS, CONTROL, GEOMETRY, TRAITS];

pub(super) const ALL: usize = (1 << INPUTS.len()) - 1;

pub(super) fn witnesses(slots: &[u8], defaults: &Value) -> [Value; INPUTS.len()] {
    let mut settings = defaults.clone();
    settings["global"]["early_cancel"] = json!(true);
    [
        settings,
        json!([{"fighter_kind":2,"motion":789,"hitbox_id":0,"costume_slots":slots,
            "suppress":false,"overrides":{"damage":9.0}}]),
        json!([{"fighter":"zelda","motion":456,"costume_slots":slots,"enabled":true,
            "condition":"anytime","target":"jump","start_frame":4,"end_frame":10,"sync_combo":false}]),
        json!([{"fighter_kind":18,"motions":[456],"costume_slots":slots,"status":-1,
            "expected":"normal","freefall":"add","trigger":{"manual_frame":12},"reuse":null}]),
        json!([{"fighter_kind":18,"motion":456,"eff_hash":125,"costume_slots":slots,
            "frame_start":3.5,"frame_end":4.5,"rate":1.5}]),
        json!([{"fighter_kind":18,"motion":456,"costume_slots":slots,
            "func":"EFFECT_OFF_KIND","suppress":true,"args":[]}]),
        json!([{"fighter_kind":18,"costume_slots":slots,"index":1,"bone":12,
            "endpoint1":[0.,0.,0.],"endpoint2":[1.,1.,1.],"radius":3.0,"status":0,"apply_geometry":true}]),
        json!([{"fighter":"mario","fields":{"weight":{"Float":100.0}}}]),
    ]
}

pub(super) fn selection(mask: usize, values: &[Value; INPUTS.len()], defaults: &Value) -> Value {
    let mut rules = json!({});
    for (i, key) in INPUTS.iter().enumerate() {
        rules[*key] = if mask & (1 << i) != 0 {
            values[i].clone()
        } else if *key == MECHANICS {
            defaults.clone()
        } else {
            json!([])
        };
    }
    rules
}
