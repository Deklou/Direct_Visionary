// A stop, reset, injection or unknown operation can couple the entire
// sequence. Even a third, otherwise independent call must respect it.
use super::{category, distinct_windows, rate_site, scope, slots, HITS, SPAWNS};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn window(row: &Value) -> bool {
    let Some((lo, hi)) = row["frame_start"].as_f64().zip(row["frame_end"].as_f64()) else {
        return false;
    };
    let (lo, hi) = (lo as f32, hi as f32);
    lo >= -0.5 && hi <= 100000. && lo < hi && hi - lo <= 1.
}

fn point(r: &Value) -> bool {
    if !r["inject"].is_null()
        || r["suppress"] != false
        || !window(r)
        || !r["overrides"].as_object().is_some_and(|o| o.len() == 1)
    {
        return false;
    }
    let Some(id) = r["hitbox_id"].as_u64() else {
        return false;
    };
    let fields = &r["overrides"];
    let hash = |v| (1..=0xff_ffff_ffffu64).contains(&v);
    match (category(r), r["func"].as_str()) {
        (3, Some("HIT_NODE")) => hash(id) && matches!(fields["hit_status"].as_u64(), Some(0..=3)),
        (8, Some("PLAY_SE")) => {
            hash(id)
                && fields["sound_hashes"]
                    .as_array()
                    .is_some_and(|a| a.len() == 1 && a[0].as_u64().is_some_and(hash))
        }
        (32, Some("WorkModule::on_flag")) => fields["work_flag"]
            .as_i64()
            .is_some_and(|v| i32::try_from(v).is_ok()),
        (29, Some("MotionModule::set_rate")) => fields["motion_module_rate"]
            .as_f64()
            .is_some_and(|v| v > 0. && v <= 100000.),
        _ => false,
    }
}

pub(super) fn separate(a: &Value, b: &Value) -> bool {
    if category(a) != category(b) || !point(a) || !point(b) || !distinct_windows(a, b) {
        return false;
    }
    // A native setter is addressed by its original value and frame.
    if category(a) == 29 {
        return true;
    }
    if a["hitbox_id"] == b["hitbox_id"] {
        return false;
    }
    match category(a) {
        3 => true,
        8 => {
            let x = &a["overrides"]["sound_hashes"][0];
            let y = &b["overrides"]["sound_hashes"][0];
            x != y && x != &b["hitbox_id"] && y != &a["hitbox_id"]
        }
        32 => {
            let destination = |r: &Value| {
                super::rule_identity::numeric_point_key(
                    "WorkModule::on_flag",
                    &[r["overrides"]["work_flag"].as_i64().unwrap() as f32],
                )
            };
            let (x, y) = (destination(a), destination(b));
            x != y && b["hitbox_id"] != x && a["hitbox_id"] != y
        }
        _ => false,
    }
}

pub(super) fn linked_slots<'a>(
    family: &str,
    rows: impl Iterator<Item = (usize, &'a Value)>,
) -> Result<BTreeMap<String, BTreeSet<u64>>, String> {
    let mut linked = BTreeMap::<String, BTreeSet<u64>>::new();
    let mut seen = BTreeMap::new();
    for (author, row) in rows {
        // A second call on the same target may close the first one.
        // Never keep only one endpoint when a third site overlaps it.
        if family == HITS && matches!(category(row), 3 | 8 | 32) && point(row) {
            let key = scope(family, row);
            let id = row["hitbox_id"].as_u64().unwrap();
            let mask = seen
                .entry((author, key.clone(), id))
                .or_insert([false; 256]);
            for slot in slots(row)?.iter().filter_map(Value::as_u64) {
                if std::mem::replace(&mut mask[slot as usize], true) {
                    linked.entry(key.clone()).or_default().insert(slot);
                }
            }
            continue;
        }
        let linked_site = match family {
            HITS => match category(row) {
                3 | 8 | 32 => true,
                29 => !point(row),
                9 => !rate_site(row),
                30 | 31 => true,
                _ => false,
            },
            SPAWNS => !effect(row),
            _ => false,
        };
        if linked_site {
            linked
                .entry(scope(family, row))
                .or_default()
                .extend(slots(row)?.iter().filter_map(Value::as_u64));
        }
    }
    Ok(linked)
}

pub(super) fn effect(row: &Value) -> bool {
    window(row)
        && row["inject"].is_null()
        && row["color_inject"].is_null()
        && row["stop_func"].is_null()
        && row["color"].is_null()
        && row["transition"].is_null()
}
