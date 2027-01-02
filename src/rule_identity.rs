//! Identity shared by the editor and the plugin. Only independent motions
//! commute. Within a motion, keep authored order even across IDs and slots.
use serde_json::Value;

// Ice Climbers share a motion between two native scripts. A legacy engine
// checks this signature only when the animation speed changes.
pub fn signed_climber(row: &Value) -> bool {
    matches!(row["fighter_kind"].as_i64(), Some(0x4b | 0x4c))
        && row["func"] == "ATTACK" && row["overrides"]["source_attack"].is_array()
}

pub fn order_hits(rows: &mut [Value]) {
    if rows
        .iter()
        .all(|r| r["fighter_kind"].is_i64() && r["motion"].is_u64())
    {
        rows.sort_by_cached_key(|r| (r["fighter_kind"].as_i64(), r["motion"].as_u64()));
    }
}

// Callers have already selected the fighter, motion, ID and overlapping
// costume. This is the legacy wire discriminator, not proof of source lineage.
pub fn attack_site(row: &Value) -> [Value; 4] {
    let source = &row["overrides"]["source_attack"];
    let mut site = [row["func"].clone(), row["frame_start"].clone(), row["frame_end"].clone(), source.clone()];
    // The hook compares f32 values, including both spellings of zero.
    if row["func"] == "ATTACK_VARIANT" {
        let canonical = |v: &mut Value| {
            if let Some(x) = v.as_f64().map(|n| n as f32).filter(|n| n.is_finite()) {
                *v = Value::from(if x == 0. { 0. } else { x });
            }
        };
        canonical(&mut site[1]);
        canonical(&mut site[2]);
        if let Some(args) = site[3].as_array_mut() {
            args.iter_mut().for_each(canonical);
        }
    }
    site
}

/// Stable key for a point call whose payload is a fixed list of numeric `ToF32` arguments.
///
/// The plugin derives the same key from the Lua stack before applying an override. Keeping the
/// function name in the hash prevents two numeric point families from sharing a rule by accident.
pub fn numeric_point_key(func: &str, args: &[f32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in func.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    for arg in args {
        for byte in arg.to_bits().to_le_bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
    }
    hash
}
