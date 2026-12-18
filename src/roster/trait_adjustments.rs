//! Read-only preview of verified native parameter adjustments (Ultimate 13.0.5).
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use prc::{ParamKind, ParamStruct};

use super::css::fighter_kind_hash;

#[derive(Debug)]
enum Source {
    Missing,
    Unreadable(String),
    Absent,
    Points { movement: f32, attack: f32 },
}

fn field<'a>(root: &'a ParamStruct, name: &str) -> Option<&'a ParamKind> {
    let hash = hash40::hash40(name).0;
    root.0.iter().find(|(key, _)| key.0 == hash).map(|(_, value)| value)
}

fn read_source(roots: &[PathBuf], fighter: &str) -> Source {
    let Some(path) = roots.iter().map(|root| root.join("fighter").join(fighter).join("param/vl.prc"))
        .find(|path| path.is_file()) else {
        return Source::Missing;
    };
    let root = match prc::open(&path) {
        Ok(root) => root,
        Err(error) => return Source::Unreadable(format!("{}: {error:?}", path.display())),
    };
    let points = match field(&root, "param_adjust") {
        None => return Source::Absent,
        Some(ParamKind::Struct(points)) => points,
        _ => return Source::Unreadable(format!("{}: invalid param_adjust", path.display())),
    };
    let float = |key| match field(points, key) {
        Some(ParamKind::Float(value)) if value.is_finite() => Some(*value),
        _ => None,
    };
    match (float("move_point"), float("attack_point")) {
        (Some(movement), Some(attack)) => Source::Points { movement, attack },
        _ => Source::Unreadable(format!("{}: invalid or missing adjustment points", path.display())),
    }
}

// main+0x453e090: 27 keys; main+0x453e7ec: positive / negative bounds.
// The five generated vertical jump speed keys aren't editable height fields.
const DIRECT: &[(&str, f32, f32)] = &[
    ("walk_accel_mul", 1.8, 0.58),
    ("walk_accel_add", 1.8, 0.58),
    ("walk_speed_max", 1.8, 0.58),
    ("ground_brake", 1.5, 1.0),
    ("dash_speed", 2.0, 0.58),
    ("run_accel_mul", 2.0, 0.58),
    ("run_accel_add", 2.0, 0.58),
    ("run_speed_max", 2.0, 0.58),
    ("air_accel_x_mul", 1.9, 0.52),
    ("air_accel_x_add", 1.9, 0.52),
    ("air_speed_x_stable", 2.0, 0.52),
    ("air_brake_x", 1.8, 0.52),
    ("air_accel_y", 1.1, 1.0),
    ("air_speed_y_stable", 1.5, 1.0),
    ("dive_speed_y", 1.8, 1.0),
    ("jump_speed_x", 1.5, 0.72),
    ("jump_speed_x_mul", 1.5, 0.72),
    ("jump_speed_x_max", 1.5, 0.72),
    ("jump_aerial_speed_x_mul", 1.5, 0.72),
    ("passive_wall_x_speed", 1.8, 0.72),
    ("passive_wall_jump_x_speed", 1.8, 0.72),
    ("passive_wall_jump_y_speed", 1.5, 0.72),
];

fn curve_at(index: u32) -> f32 {
    let thousandths = match index {
        0..=50 => index * 8,
        51..=100 => 400 + (index - 50) * 6,
        _ => 700 + (index - 100) * 3,
    };
    thousandths as f32 / 1000.0
}

fn factor(point: f32, max: f32, min: f32) -> Option<f32> {
    if !point.is_finite() {
        return None;
    }
    let magnitude = point.abs();
    if magnitude > 200.0 {
        return Some(1.0);
    }
    let index = magnitude as u32;
    let low = curve_at(index);
    let t = if index == 200 {
        low
    } else {
        low + (curve_at(index + 1) - low) * (magnitude - index as f32)
    };
    Some(if point < 0.0 { 1.0 - (1.0 - min) * t } else { 1.0 + (max - 1.0) * t })
}

fn field_factor(point: f32, key: &str) -> Option<f32> {
    let hash = key.strip_prefix("0x")
        .and_then(|hex| u64::from_str_radix(hex, 16).ok())
        .unwrap_or_else(|| hash40::hash40(key).0);
    let (_, max, min) = DIRECT.iter().find(|(name, _, _)| hash40::hash40(name).0 == hash)?;
    factor(point, *max, *min).filter(|factor| *factor != 1.0)
}

fn verified_route(fighter: &str) -> bool {
    // The setup routine at main+0xcc8f20 is specific to Dr. Mario.
    // Finding the same PRC keys elsewhere does not establish a native caller.
    fighter == "mariod"
}

pub(super) struct Audit {
    roots: Vec<PathBuf>,
    rows: BTreeSet<u64>,
    sources: BTreeMap<String, Source>,
    unresolved: usize,
}

impl Audit {
    pub(super) fn scan(roots: &[PathBuf], rows: BTreeSet<u64>, fighters: impl IntoIterator<Item = String>) -> Self {
        let mut names: BTreeSet<String> = fighters.into_iter().collect();
        for root in roots {
            if let Ok(entries) = std::fs::read_dir(root.join("fighter")) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        if let Ok(name) = entry.file_name().into_string() {
                            names.insert(name);
                        }
                    }
                }
            }
        }
        let mut covered = BTreeSet::new();
        let mut sources = BTreeMap::new();
        for name in names {
            let hash = fighter_kind_hash(&name);
            if rows.contains(&hash) && covered.insert(hash) {
                sources.insert(name.clone(), read_source(roots, &name));
            }
        }
        let unresolved = rows.len().saturating_sub(covered.len());
        Self { roots: roots.to_vec(), rows, sources, unresolved }
    }

    pub(super) fn matches(&self, roots: &[PathBuf], rows: &BTreeSet<u64>) -> bool {
        self.roots.as_slice() == roots && &self.rows == rows
    }

    pub(super) fn multiplier(&self, fighter: &str, key: &str) -> Option<f32> {
        if !verified_route(fighter) {
            return None;
        }
        match self.sources.get(fighter)? {
            Source::Points { movement, .. } => field_factor(*movement, key),
            _ => None,
        }
    }

    pub(super) fn notice(&self, fighter: &str) -> Option<String> {
        match self.sources.get(fighter) {
            Some(Source::Points { movement, attack }) if verified_route(fighter) && (*movement != 0.0 || *attack != 0.0) =>
                Some(format!("Native adjustment: move_point {movement}, attack_point {attack}. Effective values are calculated from the installed PRC. Derived jump speeds and attack power are not raw Traits.")),
            Some(Source::Points { movement, attack }) if *movement != 0.0 || *attack != 0.0 =>
                Some("Adjustment points found, but their native application is not verified for this fighter.".into()),
            Some(Source::Missing | Source::Unreadable(_)) | None if verified_route(fighter) =>
                Some("Native adjustment data unavailable. Effective values cannot be calculated.".into()),
            _ => None,
        }
    }

    pub(super) fn report(&self) -> String {
        let mut lines = vec![
            format!("Native param_adjust audit: {} / {} trait rows resolved; {} unresolved.", self.sources.len(), self.rows.len(), self.unresolved),
            "Only the verified Dr. Mario setup is evaluated. Other runtime mechanisms are not covered.".into(),
        ];
        for (fighter, source) in &self.sources {
            let status = match source {
                Source::Missing => "vl.prc missing".into(),
                Source::Unreadable(error) => format!("unreadable: {error}"),
                Source::Absent => "no param_adjust".into(),
                Source::Points { movement, attack } => format!(
                    "move_point={movement}, attack_point={attack} ({})",
                    if verified_route(fighter) { "verified route" } else { "unverified route" }
                ),
            };
            lines.push(format!("{fighter}: {status}"));
        }
        lines.join("\n")
    }

    pub(super) fn summary(&self) -> String {
        let read = self.sources.values().filter(|source| matches!(source, Source::Absent | Source::Points { .. })).count();
        let active = self.sources.values().filter(|source| matches!(source, Source::Points { movement, attack } if *movement != 0.0 || *attack != 0.0)).count();
        format!("param_adjust: {read}/{} rows read, {active} with nonzero points. Not an audit of every runtime modifier.", self.rows.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prc::hash40::Hash40;

    fn close(actual: Option<f32>, expected: f32) {
        assert!((actual.unwrap() - expected).abs() < 0.000001);
    }

    #[test]
    fn native_curve_and_bounds() {
        close(field_factor(-65.0, "walk_speed_max"), 0.7942);
        close(field_factor(-65.0, "air_speed_x_stable"), 0.7648);
        close(field_factor(-65.0, "air_accel_x_mul"), 0.7648);
        close(field_factor(-65.0, "jump_speed_x"), 0.8628);
        close(field_factor(50.0, "air_speed_x_stable"), 1.4);
        close(field_factor(50.5, "air_speed_x_stable"), 1.403);
        close(field_factor(200.0, "air_speed_x_stable"), 2.0);
        close(field_factor(-200.0, "air_speed_x_stable"), 0.52);
        for key in ["weight", "jump_y", "mini_jump_y", "air_accel_y", "ground_brake", "dive_speed_y"] {
            assert_eq!(field_factor(-65.0, key), None, "{key}");
        }
        assert_eq!(field_factor(0.0, "walk_speed_max"), None);
        assert_eq!(field_factor(201.0, "walk_speed_max"), None);
        assert_eq!(field_factor(f32::NAN, "walk_speed_max"), None);
        close(field_factor(-65.0, &format!("0x{:x}", hash40::hash40("air_speed_x_stable").0)), 0.7648);
    }

    #[test]
    fn scans_all_rows_and_respects_first_root_and_verified_route() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        let write = |root: &PathBuf, fighter: &str, movement: f32| {
            let path = root.join("fighter").join(fighter).join("param/vl.prc");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let hash = |name| Hash40(hash40::hash40(name).0);
            let root = ParamStruct(vec![(hash("param_adjust"), ParamKind::Struct(ParamStruct(vec![
                (hash("move_point"), ParamKind::Float(movement)),
                (hash("attack_point"), ParamKind::Float(22.0)),
            ])))]);
            prc::save(&path, &root).unwrap();
        };
        write(&first, "mariod", -65.0);
        write(&second, "mariod", 0.0);
        write(&first, "mario", -65.0);
        let rows = ["mariod", "mario", "link", "unknown"].into_iter().map(fighter_kind_hash).collect();
        let audit = Audit::scan(&[first, second], rows, ["link".to_string()]);
        close(audit.multiplier("mariod", "air_speed_x_stable"), 0.7648);
        assert_eq!(audit.multiplier("mario", "air_speed_x_stable"), None);
        assert!(matches!(audit.sources.get("link"), Some(Source::Missing)));
        assert_eq!(audit.unresolved, 1);
    }
}
