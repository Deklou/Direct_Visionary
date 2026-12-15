// Read-only native movement observations, independent of editable ACMD donors.
use serde::{Deserialize, Serialize};

pub const MAX_SAMPLES: usize = 96;
pub const MAX_READS: usize = 64;
pub const MAX_TRACES: usize = 512;

const fn hash40(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let mut crc = 0xffff_ffffu32;
    let mut i = 0;
    while i < bytes.len() {
        crc ^= bytes[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
            bit += 1;
        }
        i += 1;
    }
    ((bytes.len() as u64) << 32) | (!crc as u64)
}

macro_rules! names {
    ($($name:literal),* $(,)?) => { &[$((hash40($name), $name)),*] };
}
const TABLES: &[(u64, &str)] = names![
    "param_special_n", "param_special_s", "param_special_hi", "param_special_lw",
    "param_private", "param_motion"
];
const PHYSICS: &[(u64, &str)] = names![
    "air_accel_y", "air_speed_y_stable", "air_speed_y_limit",
    "air_speed_y_limit_fall", "air_accel_x_mul", "air_accel_x_add",
    "air_speed_x_stable", "air_brake_x", "fall_speed_max", "ground_brake",
    "walk_speed_max", "run_speed_max", "dash_speed", "run_accel_mul",
    "run_accel_add", "jump_speed_y", "jump_aerial_speed_y", "jump_speed_x",
    "jump_speed_x_mul", "jump_speed_x_max"
];

pub fn candidate(parent: u64, child: u64) -> bool {
    TABLES.iter().any(|(hash, _)| *hash == parent)
        || PHYSICS.iter().any(|(hash, _)| *hash == parent || *hash == child)
}

pub fn known_name(hash: u64) -> Option<&'static str> {
    TABLES.iter().chain(PHYSICS).chain(names!["air_limit_x", "limit_x_dec", "buoyancy"].iter())
        .find(|(h, _)| *h == hash).map(|(_, name)| *name)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum Value { Float(f32), Int(i32) }

impl Value {
    fn valid(self) -> bool {
        match self { Self::Float(v) => v.is_finite(), Self::Int(_) => true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Read {
    pub motion: u64,
    pub status: i32,
    pub frame: f32,
    pub changing: bool,
    pub parent: u64,
    pub child: u64,
    pub value: Value,
    pub count: u32,
}

impl Read {
    pub fn same_route(&self, other: &Self) -> bool {
        self.motion == other.motion && self.status == other.status
            && self.changing == other.changing && self.parent == other.parent
            && self.child == other.child && self.value == other.value
    }
    fn valid(&self) -> bool {
        self.motion <= 0xff_ffff_ffff && valid_frame(self.frame)
            && self.parent <= 0xff_ffff_ffff && self.child <= 0xff_ffff_ffff
            && candidate(self.parent, self.child) && self.value.valid() && self.count > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Energy {
    pub enabled: bool,
    pub suspended: bool,
    pub x: Option<f32>,
    pub y: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub frame: f32,
    pub situation: i32,
    pub kinetic: i32,
    pub lr: Option<f32>,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub pos_x: Option<f32>,
    pub pos_y: Option<f32>,
    // Native energy IDs in order: MOTION, GRAVITY, CONTROL, STOP.
    pub energies: [Option<Energy>; 4],
    pub gravity_accel: Option<f32>,
    pub gravity_stable: Option<f32>,
    pub gravity_limit: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<ControlState>,
}

fn valid_frame(frame: f32) -> bool { frame.is_finite() && (0.0..=10000.0).contains(&frame) }

impl Sample {
    fn valid(&self) -> bool {
        valid_frame(self.frame)
            && [self.lr, self.x, self.y, self.pos_x, self.pos_y,
                self.gravity_accel, self.gravity_stable, self.gravity_limit]
                .iter().flatten().all(|v| v.is_finite())
            && self.control.is_none_or(ControlState::valid)
            && self.energies.iter().flatten().all(|e|
                [e.x, e.y].iter().flatten().all(|v| v.is_finite()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub client: u64,
    pub sequence: u64,
    pub kind: i32,
    pub costume: u8,
    pub motion: u64,
    pub status: i32,
    pub samples: Vec<Sample>,
    pub reads: Vec<Read>,
    pub complete: bool,
    pub truncated: bool,
    pub rules_active: bool,
}

impl Trace {
    pub fn key(&self) -> (i32, u8, u64) { (self.kind, self.costume, self.motion) }

    pub fn valid(&self) -> bool {
        self.sequence != 0 && (0..1024).contains(&self.kind)
            && (1..=0xff_ffff_ffff).contains(&self.motion)
            && (!self.samples.is_empty() || !self.reads.is_empty())
            && self.samples.len() <= MAX_SAMPLES && self.reads.len() <= MAX_READS
            && self.samples.iter().all(Sample::valid)
            && self.reads.iter().all(Read::valid)
            && self.reads.iter().all(|r| r.status == self.status)
    }

    pub fn add_read(&mut self, read: Read) {
        if !read.valid() || read.status != self.status { return; }
        if let Some(existing) = self.reads.iter_mut().find(|r| r.same_route(&read)) {
            existing.count = existing.count.saturating_add(read.count);
        } else if self.reads.len() < MAX_READS {
            self.reads.push(read);
        } else { self.truncated = true; }
    }

    pub fn sample_at(&self, frame: f32) -> Option<&Sample> {
        self.samples.iter().min_by(|a, b|
            (a.frame - frame).abs().total_cmp(&(b.frame - frame).abs()))
    }
}

// Native edits return a replacement at a recognized getter, not a velocity write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Route {
    pub status: i32,
    pub parent: u64,
    pub child: u64,
    pub entry: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamEdit {
    pub route: Route,
    pub original: Value,
    pub value: Value,
}

#[derive(Clone, Copy)]
pub struct Spec {
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub integer: bool,
}

impl Spec {
    pub fn accepts(self, v: Value) -> bool {
        match v {
            Value::Float(x) => !self.integer && x.is_finite() && (self.min..=self.max).contains(&x),
            Value::Int(x) => self.integer && (self.min..=self.max).contains(&(x as f32)),
        }
    }
}

impl Value {
    pub fn display(self) -> String {
        match self { Self::Float(v) => format!("{v:.4}"), Self::Int(v) => v.to_string() }
    }
}

fn float(label: &'static str, min: f32, max: f32, step: f32) -> Spec {
    Spec { label, min, max, step, integer: false }
}

// These special routes were observed in the V6 captures. Labels were resolved
// against ParamLabels.csv. Entry routes are deliberately more restrictive.
pub const MARIO_CAPE: u64 = hash40("special_air_s");
pub const GW_BUCKET_START: u64 = hash40("special_air_lw_start");
pub const GW_BUCKET: u64 = hash40("special_air_lw");
pub const MARIOD_CYCLONE: u64 = hash40("special_air_lw");
pub const CONTROL_TUNING_ID: u64 = MAX_NATIVE_EDITS as u64 + 2;

pub fn cyclone_context(kind: i32, motion: u64, status: i32, kinetic: i32, airborne: bool, changing: bool) -> bool {
    kind == 18 && motion == MARIOD_CYCLONE && status == 479 && kinetic == 0x65
        && airborne && !changing
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlTuning {
    pub speed_mul: f32,
    pub accel_mul: f32,
}
impl ControlTuning {
    pub const STOCK: Self = Self { speed_mul: 1.0, accel_mul: 1.0 };
    pub const MIN_MULTIPLIER: f32 = 0.1;
    pub const MAX_MULTIPLIER: f32 = 20.0;
    pub fn valid(self, kind: i32, motion: u64) -> bool {
        kind == 18 && motion == MARIOD_CYCLONE
            && (Self::MIN_MULTIPLIER..=Self::MAX_MULTIPLIER).contains(&self.speed_mul)
            && (Self::MIN_MULTIPLIER..=Self::MAX_MULTIPLIER).contains(&self.accel_mul)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlState {
    pub stable_x: f32,
    pub limit_x: f32,
    pub accel_mul: f32,
    pub accel_add: f32,
}
impl ControlState {
    pub fn valid(self) -> bool {
        [self.stable_x, self.limit_x, self.accel_mul, self.accel_add]
            .iter().all(|v| v.is_finite() && v.abs() <= 10000.0)
    }
    pub fn tuned(self, tuning: ControlTuning, decelerating: bool) -> Option<Self> {
        if !self.valid() || !tuning.valid(18, MARIOD_CYCLONE)
            || self.accel_mul < 0.0 || self.accel_add < 0.0 { return None; }
        // Negative speed values are native unlimited sentinels. Do not scale them,
        // or the explicitly authored/native shrinking hard cap during the end phase.
        let scaled = Self {
            stable_x: if self.stable_x >= 0.0 { self.stable_x * tuning.speed_mul } else { self.stable_x },
            limit_x: if !decelerating && self.limit_x >= 0.0 { self.limit_x * tuning.speed_mul } else { self.limit_x },
            accel_mul: self.accel_mul * tuning.accel_mul,
            accel_add: self.accel_add * tuning.accel_mul,
        };
        scaled.valid().then_some(scaled)
    }
}

/// The Cape's SPECIAL_FALL branch is confirmed in 13.0.5's Mario NRO.
pub const MARIO_CAPE_FALL_FLAG: i32 = 0x2100000d;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapeTiming {
    pub start: u32,
    pub end: u32,
}

impl CapeTiming {
    pub const STOCK: Self = Self { start: 12, end: 21 };

    pub fn valid(self, kind: i32, motion: u64) -> bool {
        kind == 0 && motion == MARIO_CAPE && (2..=34).contains(&self.start)
            && self.end > self.start && self.end <= 35
    }

    /// The observed ACMD calls are at raw 11 and 20. Do not extend
    /// into the separate kinetic phase starting at editor frame 35.
    pub fn flag_at(self, kind: i32, motion: u64, status: i32,
        airborne: bool, changing: bool, frame: f32) -> Option<bool> {
        (self.valid(kind, motion) && status == 477 && airborne && !changing
            && frame.is_finite() && (0.0..34.0).contains(&frame))
            .then_some(frame >= (self.start - 1) as f32 && frame < (self.end - 1) as f32)
    }
}

impl Route {
    pub fn from_read(r: &Read) -> Self {
        Self { status: r.status, parent: r.parent, child: r.child, entry: r.changing }
    }

    pub fn spec(self, kind: i32, motion: u64) -> Option<Spec> {
        if !(0..1024).contains(&kind) || !(0..=0xffff).contains(&self.status)
            || !(1..=0xff_ffff_ffff).contains(&motion) { return None; }
        if kind == 0 && motion == MARIO_CAPE && self.status == 477
            && self.parent == hash40("param_special_s") {
            match (self.child, self.entry) {
                (0x193c3b8a67, true) => return Some(float("Initial horizontal speed multiplier", 0.0, 5.0, 0.05)),
                (0x199065d7af, true) => return Some(float("Horizontal brake", 0.0, 0.2, 0.0005)),
                (0x1664318577, false) => return Some(float("Stall vertical impulse", -5.0, 5.0, 0.05)),
                (0x1632aee85c, false) => return Some(float("Stall gravity", 0.0, 0.5, 0.005)),
                (0x164678c67a, false) => return Some(float("Stall fall speed limit", 0.0, 5.0, 0.05)),
                _ => {}
            }
        }
        if kind == 28 && motion == GW_BUCKET && self.status == 484
            && self.parent == hash40("param_special_lw") {
            match (self.child, self.entry) {
                (0x0f18fe813e, true) => return Some(float("Horizontal speed multiplier", 0.0, 5.0, 0.05)),
                (0x0efa42dfa9, false) => return Some(Spec {
                    label: "Minimum hold duration (frames)", min: 1.0, max: 180.0, step: 1.0, integer: true
                }),
                _ => {}
            }
        }
        if kind == 18 && motion == MARIOD_CYCLONE && self.status == 479
            && self.parent == hash40("param_special_lw") && !self.entry {
            match self.child {
                0xbf118d6f8 => return Some(float("Cyclone end speed limit", 0.0, 20.0, 0.05)),
                0xb42ef71d6 => return Some(float("Cyclone speed limit decay", 0.0, 0.5, 0.005)),
                _ => {}
            }
        }
        // Common physics parameters are scoped to the exact observed status and motion.
        // Never allow an arbitrary hash, a transition, or an unknown table.
        if self.entry || self.child != 0 { return None; }
        match self.parent {
            x if x == hash40("air_accel_y") => Some(float("Normal gravity", 0.0, 0.5, 0.005)),
            x if x == hash40("air_speed_y_stable") => Some(float("Normal fall speed", 0.0, 5.0, 0.05)),
            x if x == hash40("air_speed_x_stable") => Some(float("Air speed limit", 0.0, 5.0, 0.05)),
            x if x == hash40("air_accel_x_mul") => Some(float("Air acceleration multiplier", 0.0, 2.0, 0.01)),
            x if x == hash40("air_accel_x_add") => Some(float("Air acceleration", 0.0, 2.0, 0.01)),
            x if x == hash40("air_brake_x") => Some(float("Air brake", 0.0, 0.5, 0.005)),
            _ => None,
        }
    }

    pub fn matches(self, kind: i32, selected: u64, motion: u64, status: i32,
        changing: bool, airborne: bool) -> bool {
        if self.status != status || self.entry != changing || self.spec(kind, selected).is_none() {
            return false;
        }
        if kind == 18 && selected == MARIOD_CYCLONE && self.parent == hash40("param_special_lw") && !airborne {
            return false;
        }
        if self.entry {
            airborne && ((kind == 0 && selected == MARIO_CAPE)
                || (kind == 28 && selected == GW_BUCKET && motion == GW_BUCKET_START))
        } else {
            motion == selected
        }
    }
}

impl ParamEdit {
    pub fn valid(self, kind: i32, motion: u64) -> bool {
        self.route.spec(kind, motion).is_some_and(|s| s.accepts(self.original)
            && s.accepts(self.value) && self.original != self.value)
    }

    pub fn replacement(self, kind: i32, selected: u64, motion: u64, status: i32,
        changing: bool, airborne: bool, original: Value) -> Option<Value> {
        (self.valid(kind, selected) && self.original == original
            && self.route.matches(kind, selected, motion, status, changing, airborne)).then_some(self.value)
    }
}

pub const MAX_NATIVE_EDITS: usize = 16;

pub fn valid_edits(kind: i32, motion: u64, edits: &[ParamEdit]) -> bool {
    edits.len() <= MAX_NATIVE_EDITS && edits.iter().enumerate().all(|(i, e)|
        e.valid(kind, motion) && !edits[..i].iter().any(|other| other.route == e.route))
}

pub fn editable_reads(trace: &Trace) -> Vec<(Route, Value)> {
    let mut out = Vec::new();
    for read in &trace.reads {
        let route = Route::from_read(read);
        let Some(spec) = route.spec(trace.kind, trace.motion) else { continue; };
        let air = trace.samples.first().is_some_and(|s| s.situation == 2);
        if !spec.accepts(read.value) || !route.matches(trace.kind, trace.motion, read.motion, read.status, read.changing, air) {
            continue;
        }
        // A varying original value is not one editable constant.
        if trace.reads.iter().any(|other| Route::from_read(other) == route && other.value != read.value) {
            continue;
        }
        if !out.iter().any(|(old, _)| *old == route) { out.push((route, read.value)); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cape_timing_is_scoped_and_uses_raw_frame_boundaries() {
        let t = CapeTiming { start: 8, end: 26 };
        let flag = |raw| t.flag_at(0, MARIO_CAPE, 477, true, false, raw);
        assert_eq!(flag(6.99), Some(false));
        assert_eq!(flag(7.0), Some(true));
        assert_eq!(flag(24.99), Some(true));
        assert_eq!(flag(25.0), Some(false));
        assert_eq!(flag(34.0), None);
        assert_eq!(flag(f32::NAN), None);
        assert_eq!(t.flag_at(18, MARIO_CAPE, 477, true, false, 10.0), None);
        assert_eq!(t.flag_at(0, MARIO_CAPE, 477, false, false, 10.0), None);
        assert_eq!(t.flag_at(0, MARIO_CAPE, 477, true, true, 10.0), None);
        assert_eq!(t.flag_at(0, MARIO_CAPE, 478, true, false, 10.0), None);
        assert!(!CapeTiming { start: 21, end: 21 }.valid(0, MARIO_CAPE));
        assert!(!CapeTiming { start: 12, end: 36 }.valid(0, MARIO_CAPE));
    }
    #[test]
    fn native_edit_is_exact_and_preserves_transition_scope() {
        let route = Route { status: 477, parent: hash40("param_special_s"), child: 0x1632aee85c, entry: false };
        let edit = ParamEdit { route, original: Value::Float(0.031), value: Value::Float(0.01) };
        assert_eq!(edit.replacement(0, MARIO_CAPE, MARIO_CAPE, 477, false, true, edit.original), Some(edit.value));
        assert!(edit.replacement(18, MARIO_CAPE, MARIO_CAPE, 477, false, true, edit.original).is_none());
        assert!(edit.replacement(0, MARIO_CAPE, MARIO_CAPE, 478, false, true, edit.original).is_none());
        assert!(edit.replacement(0, MARIO_CAPE, MARIO_CAPE, 477, false, true, Value::Float(0.04)).is_none());
        assert!(!valid_edits(0, MARIO_CAPE, &[edit, edit]));
        let entry = Route { status: 484, parent: hash40("param_special_lw"), child: 0x0f18fe813e, entry: true };
        let e = ParamEdit { route: entry, original: Value::Float(1.0), value: Value::Float(2.0) };
        assert_eq!(e.replacement(28, GW_BUCKET, GW_BUCKET_START, 484, true, true, e.original), Some(e.value));
        assert!(e.replacement(28, GW_BUCKET, GW_BUCKET_START, 484, true, false, e.original).is_none());
        assert!(e.replacement(28, GW_BUCKET, GW_BUCKET, 484, true, true, e.original).is_none());
        assert!(e.replacement(28, GW_BUCKET, GW_BUCKET_START, 484, false, true, e.original).is_none());
    }
    #[test]
    fn cyclone_routes_and_control_are_scoped() {
        let route = Route { status: 479, parent: hash40("param_special_lw"), child: hash40("air_limit_x"), entry: false };
        let edit = ParamEdit { route, original: Value::Float(0.9), value: Value::Float(1.5) };
        assert_eq!(edit.replacement(18, MARIOD_CYCLONE, MARIOD_CYCLONE, 479, false, true, edit.original), Some(edit.value));
        assert!(edit.replacement(18, MARIOD_CYCLONE, MARIOD_CYCLONE, 479, false, false, edit.original).is_none());
        assert!(edit.replacement(0, MARIOD_CYCLONE, MARIOD_CYCLONE, 479, false, true, edit.original).is_none());
        assert!(edit.replacement(18, MARIOD_CYCLONE, MARIOD_CYCLONE, 479, true, true, edit.original).is_none());
        assert!(Route { child: hash40("limit_x_dec"), ..route }.spec(18, MARIOD_CYCLONE).is_some());
        assert!(Route { child: hash40("limit_x"), ..route }.spec(18, MARIOD_CYCLONE).is_none());
        let t = ControlTuning { speed_mul: 2.0, accel_mul: 1.5 };
        let stock = ControlState { stable_x: 0.8, limit_x: 0.9, accel_mul: 0.04, accel_add: 0.01 };
        let scaled = stock.tuned(t, false).unwrap();
        assert_eq!(scaled.stable_x, 1.6);
        assert_eq!(scaled.limit_x, 1.8);
        assert_eq!(scaled.accel_add, 0.01 * 1.5);
        assert_eq!(stock.tuned(t, true).unwrap().limit_x, 0.9);
        assert_eq!(ControlState { limit_x: -1.0, ..stock }.tuned(t, false).unwrap().limit_x, -1.0);
        assert_eq!(stock.tuned(ControlTuning::STOCK, false), Some(stock));
        assert!(stock.tuned(ControlTuning { speed_mul: f32::NAN, ..t }, false).is_none());
        let high = ControlTuning { speed_mul: 20.0, accel_mul: 20.0 };
        assert!(high.valid(18, MARIOD_CYCLONE));
        let scaled_high = stock.tuned(high, false).unwrap();
        assert_eq!(scaled_high.stable_x, stock.stable_x * 20.0);
        assert_eq!(scaled_high.limit_x, stock.limit_x * 20.0);
        assert_eq!(scaled_high.accel_mul, stock.accel_mul * 20.0);
        assert_eq!(stock.tuned(high, true).unwrap().limit_x, stock.limit_x);
        assert!(!ControlTuning { speed_mul: 20.01, ..high }.valid(18, MARIOD_CYCLONE));
        assert!(!ControlTuning { accel_mul: 20.01, ..high }.valid(18, MARIOD_CYCLONE));
        assert!(route.spec(18, MARIOD_CYCLONE).unwrap().accepts(Value::Float(20.0)));
        assert!(!route.spec(18, MARIOD_CYCLONE).unwrap().accepts(Value::Float(20.01)));
        assert!(!t.valid(0, MARIOD_CYCLONE));
        assert!(cyclone_context(18, MARIOD_CYCLONE, 479, 0x65, true, false));
        assert!(!cyclone_context(18, MARIOD_CYCLONE, 479, 0x64, true, false));
        assert!(!cyclone_context(18, MARIOD_CYCLONE, 479, 0x65, true, true));
    }
    #[test]
    fn exact_parameter_hashes() {
        assert_eq!(hash40("param_special_s"), 0xfea97fe73);
        assert_eq!(hash40("param_special_lw"), 0x1018dfb2f4);
        assert!(candidate(hash40("param_special_s"), hash40("some_field")));
        assert!(candidate(hash40("air_accel_y"), 0));
        assert!(!candidate(hash40("param_other"), hash40("something_else")));
    }
    #[test]
    fn validates_and_deduplicates_reads_without_rounding_integers() {
        let mut t = Trace { client: 1, sequence: 1, kind: 0, costume: 4, motion: 7,
            status: 12, samples: vec![], reads: vec![], complete: true, truncated: false, rules_active: false };
        let r = Read { motion: 7, status: 12, frame: 0.0, changing: false,
            parent: hash40("param_special_s"), child: 8, value: Value::Int(i32::MAX), count: 1 };
        t.add_read(r.clone());
        t.add_read(Read { frame: 3.0, ..r.clone() });
        t.add_read(Read { status: 13, ..r.clone() });
        t.add_read(Read { value: Value::Float(f32::NAN), ..r.clone() });
        assert!(t.valid());
        assert_eq!(t.reads.len(), 1);
        assert_eq!(t.reads[0].count, 2);
        let round: Trace = serde_json::from_str(&serde_json::to_string(&t).unwrap()).unwrap();
        assert_eq!(round, t);
    }
}
