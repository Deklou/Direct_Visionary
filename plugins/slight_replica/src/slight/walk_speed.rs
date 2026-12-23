//! Bridge the native WALK getter only while we own the corresponding table field.
use std::collections::BTreeMap;

// 13.0.5 sub_walk_uniq_process_{init,main}_common: get_param_float(walk_speed_max, 0).
pub const WALK_SPEED_MAX: u64 = 0xee2ec2860;

#[derive(Default)]
pub struct WalkSpeeds {
    edits: BTreeMap<String, Edit>,
}

struct Edit {
    address: usize,
    original: u32,
    written: u32,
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
