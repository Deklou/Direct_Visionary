//! Shared by the training sampler and the host tests. No native handles on the wire.
use std::collections::BTreeMap;

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub run: String,
    pub build: String,
    pub ticks: u64,
    pub stride: u64,
    pub kind: i32,
    pub motion: u64,
    pub bones: Vec<u64>,
}

impl Config {
    pub fn valid(&self, revision: &str) -> bool {
        let hex = |s: &str, len| s.len() == len && s.bytes().all(|c| c.is_ascii_hexdigit());
        self.build == revision && hex(revision, 40) && hex(&self.run, 32)
            && matches!(self.stride, 1 | 60)
            && (60..=288000).contains(&self.ticks)
            && self.ticks % 60 == 0 && self.ticks / self.stride <= 10800
            && (0..=127).contains(&self.kind) && (1..=0xff_ffff_ffff).contains(&self.motion)
            && self.bones.len() <= 8 && self.bones.iter().enumerate().all(|(i,b)|
                (1..=0xff_ffff_ffff).contains(b) && !self.bones[..i].contains(b))
    }
}

#[derive(Default)]
pub struct Ledger {
    pub seq: u64,
    pub tick: u64,
    pub client: u64,
    pub generation: u64,
    pub events: usize,
    objects: BTreeMap<u32, Object>,
    next: u64,
}

struct Object {
    key: (usize, i32, i32),
    rebirth: bool,
    serial: u64,
    last: u64,
}

impl Ledger {
    // A serial is local to this capture. Do not equate two lives across a gap.
    pub fn observe(&mut self, id: u32, key: (usize, i32, i32), rebirth: bool) -> Option<u64> {
        if let Some(obj) = self.objects.get_mut(&id) {
            if obj.key == key && !(rebirth && !obj.rebirth) && self.tick <= obj.last + 1 {
                obj.last = self.tick;
                obj.rebirth = rebirth;
                return Some(obj.serial);
            }
        }
        if self.objects.len() >= 64 {
            self.objects.retain(|_, obj| self.tick <= obj.last + 1);
            if self.objects.len() >= 64 { return None; }
        }
        self.next += 1;
        self.objects.insert(id, Object { key, rebirth, serial: self.next, last: self.tick });
        Some(self.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_bounded_runs_for_the_loaded_build() {
        let mut c = Config {run:"b".repeat(32), build:"a".repeat(40), ticks:3600, stride:1, kind:81, motion:123, bones:vec![2,5]};
        assert!(c.valid(&c.build));
        assert!(!c.valid(&"b".repeat(40)));
        c.ticks = 216000;
        assert!(!c.valid(&c.build));
        c.stride = 60;
        assert!(c.valid(&c.build));
        c.bones.push(2);
        assert!(!c.valid(&c.build));
        c.bones.clear();
        c.stride = 0;
        assert!(!c.valid(&c.build));
    }

    #[test]
    fn mirror_rebirth_and_recycled_objects_do_not_share_samples() {
        let mut l = Ledger::default();
        let k = (1,18,0);
        let a = l.observe(0,k,false).unwrap();
        let b = l.observe(1,k,false).unwrap();
        assert_ne!(a,b);
        l.tick += 1;
        assert_eq!(l.observe(1,k,false),Some(b));
        let next = l.observe(0,k,true).unwrap();
        assert_ne!(a,next);
        assert_eq!(l.observe(0,k,true),Some(next));
        assert_ne!(l.observe(0,(2,18,0),false),Some(next));
        l.tick += 3;
        assert_ne!(l.observe(1,k,false),Some(b));
        for id in 2..64 { assert!(l.observe(id,k,false).is_some()); }
        for id in 64..=65 { let _ = l.observe(id,k,false); }
        assert!(l.observe(66,k,false).is_none());
    }
}
