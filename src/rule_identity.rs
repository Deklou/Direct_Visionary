//! Identity shared by the editor and the plugin. Only independent motions
//! commute. Within a motion, keep authored order even across IDs and slots.
use serde_json::Value;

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
pub fn attack_site(row: &Value) -> [&Value; 4] {
    [
        &row["func"],
        &row["frame_start"],
        &row["frame_end"],
        &row["overrides"]["source_attack"],
    ]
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
