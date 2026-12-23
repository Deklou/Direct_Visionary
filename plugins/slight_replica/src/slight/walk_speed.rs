//! Bridge the native WALK getter only while we own the corresponding table field.
use std::collections::BTreeMap;

// 13.0.5 sub_walk_uniq_process_{init,main}_common: get_param_float(walk_speed_max, 0).
pub const WALK_SPEED_MAX: u64 = 0xee2ec2860;

#[derive(Default)]
pub struct WalkSpeeds {
    edits: BTreeMap<String, Edit>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Edit {
    address: usize,
    original: u32,
    written: u32,
}

// Keep the full battle object ID. Different fighters can share all 16 low bits.
#[derive(Clone, Copy)]
pub struct Walk {
    pub object: u32,
    pub accessor: usize,
    pub kind: i32,
    pub ratios: [u32; 3],
}

#[derive(Default)]
pub struct Walking(BTreeMap<u32, (Walk, Option<Edit>)>);

impl Walking {
    pub fn leave(&mut self, object: u32) {
        self.0.remove(&object);
    }

    // Only recalculate a continuing walk. Entry already initializes the ratios.
    pub fn observe(
        &mut self, current: Walk, fighter: &str, speeds: &WalkSpeeds,
    ) -> Option<(usize, u32)> {
        let next = speeds.edits.get(fighter).copied();
        let (last, old) = self.0.insert(current.object, (current, next))?;
        if old == next || last.accessor != current.accessor
            || last.kind != current.kind || last.ratios != current.ratios
        {
            return None;
        }
        let edit = next.or(old)?;
        if let Some(previous) = old {
            if previous.address != edit.address || previous.original != edit.original {
                return None;
            }
        }
        let target = next.map_or(edit.original, |e| e.written);
        Some((edit.address, target))
    }

    pub fn refreshed(&mut self, object: u32, ratios: [u32; 3]) {
        if let Some((walk, _)) = self.0.get_mut(&object) {
            walk.ratios = ratios;
        }
    }
}

impl WalkSpeeds {
    pub fn register(&mut self, fighter: &str, address: usize, original: u32, written: u32) {
        self.edits.insert(fighter.to_owned(), Edit { address, original, written });
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn clear(&mut self) {
        self.edits.clear();
    }

    pub fn verify(&mut self, mut read: impl FnMut(usize) -> Option<u32>) {
        self.edits.retain(|_, edit| read(edit.address) == Some(edit.written));
    }

    pub fn resolve(&self, fighter: &str, native: f32) -> f32 {
        match self.edits.get(fighter) {
            Some(edit) if native.to_bits() == edit.original => f32::from_bits(edit.written),
            _ => native,
        }
    }
}

#[test]
fn t05_walk_requires_the_original_getter_and_owned_field() {
    let mut speeds = WalkSpeeds::default();
    let base = 0.767_f32;
    assert_eq!(speeds.resolve("ganon", base), base);
    for value in [0.2_f32, 4.] {
        speeds.register("ganon", 16, base.to_bits(), value.to_bits());
        speeds.verify(|address| (address == 16).then_some(value.to_bits()));
        assert_eq!(speeds.resolve("ganon", base), value);
        assert_eq!(speeds.resolve("ganon", value), value);
        assert_eq!(speeds.resolve("ganon", 0.8), 0.8);
        assert_eq!(speeds.resolve("mario", base), base);
    }
    speeds.clear();
    assert_eq!(speeds.resolve("ganon", base), base);
    for lost in [None, Some(base.to_bits()), Some(1.0_f32.to_bits())] {
        speeds.register("ganon", 16, base.to_bits(), 4.0_f32.to_bits());
        speeds.verify(|_| lost);
        assert_eq!(speeds.resolve("ganon", base), base);
    }
    assert_eq!(WALK_SPEED_MAX, 63936669792);
}

#[test]
fn t05_walk_refreshes_each_continuing_object_once_including_restore() {
    let mut walking = Walking::default();
    let mut speeds = WalkSpeeds::default();
    let base = 0.767_f32.to_bits();
    let slow = 0.2_f32.to_bits();
    let fast = 4.0_f32.to_bits();
    let mut a = Walk { object: 0, accessor: 10, kind: 24, ratios: [1; 3] };
    let b = Walk { object: 0x10000, accessor: 20, ..a };
    assert_eq!(walking.observe(a, "ganon", &speeds), None);
    speeds.register("ganon", 16, base, slow);
    assert_eq!(walking.observe(a, "ganon", &speeds), Some((16, slow)));
    assert_eq!(walking.observe(b, "ganon", &speeds), None);
    a.ratios = [2; 3];
    walking.refreshed(a.object, a.ratios);
    speeds.register("ganon", 16, base, fast);
    for walk in [a, b] {
        assert_eq!(walking.observe(walk, "ganon", &speeds), Some((16, fast)));
        assert_eq!(walking.observe(walk, "ganon", &speeds), None);
    }
    speeds.clear();
    assert_eq!(walking.observe(a, "ganon", &speeds), Some((16, base)));
    walking.leave(b.object);
    assert_eq!(walking.observe(b, "ganon", &speeds), None);
}

#[test]
fn t05_walk_skips_recycled_objects_and_changed_ratios() {
    let a = Walk { object: 1, accessor: 10, kind: 24, ratios: [1; 3] };
    for other in [Walk { object: 513, ..a }, Walk { accessor: 11, ..a },
                  Walk { kind: 1, ..a }, Walk { ratios: [1, 2, 1], ..a }] {
        let mut walking = Walking::default();
        let mut speeds = WalkSpeeds::default();
        walking.observe(a, "ganon", &speeds);
        speeds.register("ganon", 16, 0.767_f32.to_bits(), 4.0_f32.to_bits());
        assert_eq!(walking.observe(other, "ganon", &speeds), None);
    }
}

#[test]
fn t05_idle_opponent_cannot_discard_a_live_walk() {
    for (object, opponent) in [(0, 0x10000), (0x10003, 3)] {
        let mut walking = Walking::default();
        let mut speeds = WalkSpeeds::default();
        let base = 0.767_f32.to_bits();
        let mut walk = Walk { object, accessor: 10, kind: 24, ratios: [1; 3] };
        assert_eq!(walking.observe(walk, "ganon", &speeds), None);
        for value in [Some(0.2_f32), Some(4.0), None] {
            walking.leave(opponent);
            speeds.clear();
            if let Some(v) = value {
                speeds.register("ganon", 16, base, v.to_bits());
            }
            let target = value.map_or(base, f32::to_bits);
            assert_eq!(walking.observe(walk, "ganon", &speeds), Some((16, target)));
            walk.ratios = [target; 3];
            walking.refreshed(object, walk.ratios);
            walking.leave(opponent);
            assert_eq!(walking.observe(walk, "ganon", &speeds), None);
        }
    }
}
