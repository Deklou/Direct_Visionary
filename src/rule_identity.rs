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
