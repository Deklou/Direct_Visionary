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
    TABLES.iter().chain(PHYSICS).find(|(h, _)| *h == hash).map(|(_, name)| *name)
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
}

fn valid_frame(frame: f32) -> bool { frame.is_finite() && (0.0..=10000.0).contains(&frame) }

impl Sample {
    fn valid(&self) -> bool {
        valid_frame(self.frame)
            && [self.lr, self.x, self.y, self.pos_x, self.pos_y,
                self.gravity_accel, self.gravity_stable, self.gravity_limit]
                .iter().flatten().all(|v| v.is_finite())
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

#[cfg(test)]
mod tests {
    use super::*;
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
