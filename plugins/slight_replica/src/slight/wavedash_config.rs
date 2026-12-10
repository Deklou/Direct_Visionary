use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub edge_cancel: bool,
    pub early_cancel: bool,
    pub cancel_frames: u32,
    pub allow_walk: bool,
    pub allow_turn: bool,
    pub preserve_momentum: bool,
    pub traction_percent: u32,
    pub ignore_staling: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            edge_cancel: false,
            early_cancel: false,
            cancel_frames: 6,
            allow_walk: false,
            allow_turn: false,
            preserve_momentum: false,
            traction_percent: 100,
            ignore_staling: false,
        }
    }
}

impl Settings {
    pub fn valid(self) -> bool {
        self.cancel_frames <= 20 && (10..=200).contains(&self.traction_percent)
    }

    pub fn active(self) -> bool {
        self.edge_cancel || self.early_cancel || self.preserve_momentum
            || self.traction_percent != 100 || self.ignore_staling
    }

    pub fn track_glide(self) -> bool {
        self.early_cancel || self.preserve_momentum || self.traction_percent != 100
    }

    pub fn multiplier(self) -> f32 {
        self.traction_percent as f32 / 100.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snapshot {
    #[serde(skip_serializing_if = "is_false")]
    pub ledge_hogging: bool,
    pub global: Settings,
    pub fighters: BTreeMap<i32, Settings>,
}

fn is_false(value: &bool) -> bool { !*value }

impl Snapshot {
    pub fn valid(&self) -> bool {
        self.global.valid() && self.fighters.len() <= 128
            && self.fighters.iter().all(|(kind, settings)| *kind >= 0 && *kind < 256 && settings.valid())
    }

    pub fn for_kind(&self, kind: i32) -> Settings {
        self.fighters.get(&kind).copied().unwrap_or(self.global)
    }

    // This gate is for wavedash hooks only.
    pub fn active(&self) -> bool {
        self.global.active() || self.fighters.values().any(|s| s.active())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_snapshot_is_vanilla() {
        let s: Snapshot = serde_json::from_str("{}").unwrap();
        assert!(!s.active());
        assert!(!s.ledge_hogging);
        assert!(!s.global.track_glide());
        assert_eq!(s.global.multiplier(), 1.0);
    }

    #[test]
    fn ledge_hogging_is_global_and_independent() {
        let mut s = Snapshot::default();
        assert!(serde_json::to_value(&s).unwrap().get("ledge_hogging").is_none());
        s.ledge_hogging = true;
        assert!(s.valid());
        assert!(!s.active());
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Snapshot>(&json).unwrap(), s);
    }

    #[test]
    fn options_are_independent() {
        let mut settings = Settings::default();
        settings.edge_cancel = true;
        assert!(settings.active());
        assert!(!settings.track_glide());
        settings.edge_cancel = false;
        settings.ignore_staling = true;
        assert!(settings.active());
        assert!(!settings.track_glide());
        settings.ignore_staling = false;
        settings.traction_percent = 50;
        assert!(settings.track_glide());
        assert!(!settings.early_cancel && !settings.preserve_momentum);
        assert_eq!(settings.multiplier(), 0.5);
    }

    #[test]
    fn explicit_vanilla_override_wins_over_global() {
        let mut s = Snapshot::default();
        s.global.early_cancel = true;
        s.global.traction_percent = 50;
        s.fighters.insert(84, Settings::default());
        assert!(!s.for_kind(84).active());
        assert!(s.for_kind(0).active());
        assert!(s.valid());
        let round_trip: Snapshot = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, round_trip);
        s.fighters.get_mut(&84).unwrap().traction_percent = 201;
        assert!(!s.valid());
    }
}
