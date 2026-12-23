//! Live scalar edits of fighter/common/param/fighter_param.prc (Smash 13.0.5 only).
//! All writes occur in the existing game-frame driver; no PRC reload or new hook.

#[path = "fighter_trait_fields.rs"]
mod fields;
#[path = "walk_speed.rs"]
mod walk_speed;

use fields::{lookup, ValueKind};
use parking_lot::{Mutex, RwLock};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Deserialize)]
pub enum TraitValue {
    Bool(bool),
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    Float(f32),
    Hash(u64),
}

#[derive(Clone, Debug, Deserialize)]
pub struct TraitRule {
    pub fighter: String,
    pub fields: BTreeMap<String, TraitValue>,
}

const FIGHTER_TABLE_SINGLETON_13_0_5: usize = 0x52bc3b0;
pub(crate) const ROW_COUNT: usize = 94;
const ROW_SIZE: usize = 0x628;
const HASH40_MASK: u64 = 0xffffffffff;

static ENABLED: AtomicBool = AtomicBool::new(false);
static RULES: RwLock<Vec<TraitRule>> = RwLock::new(Vec::new());
static STATE: LazyLock<Mutex<LiveState>> = LazyLock::new(|| Mutex::new(LiveState::default()));

#[derive(Default)]
struct LiveState {
    table: Option<(usize, usize)>,
    applied: Vec<AppliedValue>,
    air_motion: BTreeMap<String, AirMotion>,
    walk: walk_speed::WalkSpeeds,
    walking: walk_speed::Walking,
    dirty: bool,
    frames: u64,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct AirMotion {
    pub gravity: Option<f32>,
    pub fall_speed: Option<f32>,
    pub brake: Option<f32>,
}

/// Keep the native value for unrelated parameters, statuses and fighters.
/// A fighter already in play can still read the old maximum after a table edit.
pub(super) unsafe fn walk_param(
    boma: *mut smash::app::BattleObjectModuleAccessor, parent: u64, child: u64, native: f32,
) -> f32 {
    use smash::app::{lua_bind::StatusModule, utility};
    use smash::lib::lua_const::{BATTLE_OBJECT_CATEGORY_FIGHTER, FIGHTER_STATUS_KIND_WALK};
    if parent != walk_speed::WALK_SPEED_MAX || child != 0 || !ENABLED.load(Ordering::Acquire)
        || boma.is_null() || utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        || StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_WALK
    {
        return native;
    }
    let kind = utility::get_kind(&mut *boma);
    let Some(fighter) = crate::slight::slight_consts::fighters::game_kind_name(kind) else {
        return native;
    };
    let Some(state) = STATE.try_lock() else { return native; };
    if state.dirty { return native; }
    state.walk.resolve(fighter, native)
}

pub(crate) unsafe fn walk_ratios(boma: *mut smash::app::BattleObjectModuleAccessor) -> [f32; 3] {
    use smash::app::lua_bind::WorkModule;
    use smash::lib::lua_const::*;
    [
        *FIGHTER_STATUS_WALK_WORK_FLOAT_SPEED_FAST_RATIO,
        *FIGHTER_STATUS_WALK_WORK_FLOAT_SPEED_MIDDLE_RATIO,
        *FIGHTER_STATUS_WALK_WORK_FLOAT_SPEED_SLOW_RATIO,
    ].map(|id| WorkModule::get_float(boma, id))
}

pub(super) fn forget_walk(object: u32) {
    STATE.lock().walking.leave(object);
}

pub(super) fn forget_walks() {
    STATE.lock().walking = walk_speed::Walking::default();
}

/// WALK stores three motion ratios at entry. Re-reading walk_speed_max alone
/// changes the acceleration calculation but leaves these ratios in place.
pub(super) unsafe fn refresh_walk(
    agent: &mut smash::lua2cpp::L2CFighterBase, boma: *mut smash::app::BattleObjectModuleAccessor,
) {
    use smash::app::{lua_bind::{MotionModule, StatusModule, WorkModule}, utility};
    use smash::lib::lua_const::*;
    use smash::lua2cpp::{L2CFighterBase, L2CFighterCommon};

    if !ENABLED.load(Ordering::Acquire) || boma.is_null()
        || utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
    {
        return;
    }
    const MOTIONS: [u64; 3] = [
        smash::hash40("walk_fast"), smash::hash40("walk_middle"), smash::hash40("walk_slow"),
    ];
    let object = (*boma).battle_object_id;
    if StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_WALK
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND
        || !MOTIONS.contains(&MotionModule::motion_kind(boma))
    {
        forget_walk(object);
        return;
    }
    let kind = utility::get_kind(&mut *boma);
    let Some(name) = super::slight_consts::fighters::game_kind_name(kind) else { return; };
    let current = walk_speed::Walk {
        object, accessor: boma as usize, kind, ratios: walk_ratios(boma).map(f32::to_bits),
    };
    let entering = StatusModule::is_changing(boma);
    let (address, target) = {
        let mut state = STATE.lock();
        if state.dirty { return; }
        let LiveState { walk, walking, .. } = &mut *state;
        if entering { walking.leave(object); }
        let Some(change) = walking.observe(current, name, walk) else { return; };
        change
    };
    // A restore may have lost ownership. Never use a saved address without
    // checking the current table and the effective getter, which re-enters us.
    let speed = f32::from_bits(target);
    let skipped = |reason: &str| {
        super::diag::note(format!("TRAITS {name} walk_speed_max refresh skipped: {reason} (target={speed})"));
    };
    let Some(table) = read_table() else { return skipped("table unavailable"); };
    if read_bits(table, address, ValueKind::Float) != Some(Bits::Float(target)) {
        return skipped("field changed");
    }
    let effective = WorkModule::get_param_float(boma, walk_speed::WALK_SPEED_MAX, 0);
    if effective.to_bits() != target {
        return skipped(&format!("getter={effective}"));
    }
    // init_move_speed limits the input. The separate ratio reset does not.
    let limit = WorkModule::get_param_float(boma, smash::hash40("common"), smash::hash40("ground_speed_x_limit"));
    if !(speed > 0.0 && limit.is_finite() && speed <= limit) {
        return skipped(&format!("ground limit={limit}"));
    }

    // 13.0.5 FighterStatusUniqProcessWalk_calc_param only re-evaluates
    // walk_fast, walk_middle and walk_slow. It does not restart the status.
    let fighter = &mut *(agent as *mut L2CFighterBase as *mut L2CFighterCommon);
    fighter.FighterStatusUniqProcessWalk_calc_param();
    let updated = walk_ratios(boma).map(f32::to_bits);
    if updated == current.ratios {
        super::diag::note(format!("TRAITS {name} walk_speed_max ratios unchanged after refresh (target={speed})"));
    }
    STATE.lock().walking.refreshed(object, updated);
}

/// Only successful writes count. A saved field equal to its base value is inert.
pub(super) fn applied_air_motion(fighter: &str) -> Option<AirMotion> {
    let state = STATE.try_lock()?;
    Some(state.air_motion.get(fighter).copied().unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bits {
    Float(u32),
    Integer(i32),
    Bool(u8),
    Hash(u64),
}

impl TraitValue {
    fn as_bits(self, kind: ValueKind) -> Option<Bits> {
        match (self, kind) {
            (Self::Float(v), ValueKind::Float) if v.is_finite() && v.abs() <= 1_000_000.0 =>
                Some(Bits::Float(v.to_bits())),
            (Self::Bool(v), ValueKind::Bool) => Some(Bits::Bool(u8::from(v))),
            (Self::I8(v), ValueKind::Integer) => Some(Bits::Integer(i32::from(v))),
            (Self::U8(v), ValueKind::Integer) => Some(Bits::Integer(i32::from(v))),
            (Self::I16(v), ValueKind::Integer) => Some(Bits::Integer(i32::from(v))),
            (Self::U16(v), ValueKind::Integer) => Some(Bits::Integer(i32::from(v))),
            (Self::I32(v), ValueKind::Integer) => Some(Bits::Integer(v)),
            (Self::U32(v), ValueKind::Integer) => i32::try_from(v).ok().map(Bits::Integer),
            (Self::Hash(v), ValueKind::Hash) if v <= HASH40_MASK => Some(Bits::Hash(v)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct AppliedValue {
    offset: usize,
    original: Bits,
    written: Bits,
}

#[derive(Clone, Copy)]
struct Table {
    start: usize,
    end: usize,
}

impl TraitRule {
    pub(crate) fn supported(&self) -> bool {
        let mut offsets = BTreeSet::new();
        self.valid() && self.fields.iter().all(|(key, value)| {
            lookup(key).is_some_and(|field| {
                offsets.insert(field.offset) && value.as_bits(field.kind).is_some()
            })
        })
    }

    pub(crate) fn valid(&self) -> bool {
        !self.fighter.is_empty()
            && self.fighter.len() <= 40
            && self.fighter.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            && !self.fields.is_empty()
            && self.fields.len() <= 369
            && self.fields.keys().all(|key| !key.is_empty() && key.len() <= 96)
    }
}

/// Full project snapshot. Invalid fields are skipped individually, not coerced.
pub fn set_rules(rules: Vec<TraitRule>) {
    let mut accepted = Vec::new();
    for rule in rules {
        if rule.valid()
            && accepted.len() < ROW_COUNT
            && !accepted.iter().any(|r: &TraitRule| r.fighter == rule.fighter)
        {
            accepted.push(rule);
        }
    }
    let count = accepted.len();
    let field_count: usize = accepted.iter().map(|r| r.fields.len()).sum();
    *RULES.write() = accepted;
    STATE.lock().dirty = true;
    crate::slight::diag::note(format!("trait rules applied: {count} fighters, {field_count} fields"));
}

/// Ghidra 13.0.5: singleton -> object -> [begin,end] of 94 x 0x628-byte rows.
unsafe fn read_table() -> Option<Table> {
    if !crate::slight::ver::is_13_0_5() {
        return None;
    }
    let text = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
    if text == 0 {
        return None;
    }
    let slot = text.checked_add(FIGHTER_TABLE_SINGLETON_13_0_5)?;
    let owner = (slot as *const usize).read_volatile();
    if owner < 0x10000 || owner & 7 != 0 {
        return None;
    }
    let vector = (owner as *const usize).read_volatile();
    if vector < 0x10000 || vector & 7 != 0 {
        return None;
    }
    let start = ((vector + 8) as *const usize).read_volatile();
    let end = ((vector + 16) as *const usize).read_volatile();
    if start < 0x10000 || start & 7 != 0 || end <= start
        || end.checked_sub(start)? != ROW_COUNT * ROW_SIZE
    {
        return None;
    }
    if ((start as *const u64).read_volatile() & HASH40_MASK)
        != (smash::hash40("fighter_kind_mario") & HASH40_MASK)
    {
        return None;
    }
    Some(Table { start, end })
}

unsafe fn read_bits(table: Table, offset: usize, kind: ValueKind) -> Option<Bits> {
    let width = match kind { ValueKind::Hash => 8, ValueKind::Bool => 1, _ => 4 };
    if offset < table.start || offset.checked_add(width)? > table.end {
        return None;
    }
    match kind {
        ValueKind::Float => {
            let bits = (offset as *const u32).read_volatile();
            f32::from_bits(bits).is_finite().then_some(Bits::Float(bits))
        }
        ValueKind::Integer => Some(Bits::Integer((offset as *const i32).read_volatile())),
        ValueKind::Bool => {
            let v = (offset as *const u8).read_volatile();
            (v <= 1).then_some(Bits::Bool(v))
        }
        ValueKind::Hash => {
            let v = (offset as *const u64).read_volatile();
            (v <= HASH40_MASK).then_some(Bits::Hash(v))
        }
    }
}

unsafe fn write_bits(table: Table, offset: usize, value: Bits) -> bool {
    let kind = match value {
        Bits::Float(_) => ValueKind::Float,
        Bits::Integer(_) => ValueKind::Integer,
        Bits::Bool(_) => ValueKind::Bool,
        Bits::Hash(_) => ValueKind::Hash,
    };
    if read_bits(table, offset, kind).is_none() {
        return false;
    }
    match value {
        Bits::Float(v) => (offset as *mut u32).write_volatile(v),
        Bits::Integer(v) => (offset as *mut i32).write_volatile(v),
        Bits::Bool(v) => (offset as *mut u8).write_volatile(v),
        Bits::Hash(v) => (offset as *mut u64).write_volatile(v),
    };
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldOwnership {
    Ours,
    BackToBase,
    Foreign,
}

impl AppliedValue {
    fn kind(self) -> ValueKind {
        match self.written {
            Bits::Float(_) => ValueKind::Float,
            Bits::Integer(_) => ValueKind::Integer,
            Bits::Bool(_) => ValueKind::Bool,
            Bits::Hash(_) => ValueKind::Hash,
        }
    }
}

/// A match transition can reload the same table in place. Its pointer stays unchanged,
/// but our written values return to their captured base values.
fn ownership(previous: AppliedValue, current: Option<Bits>) -> FieldOwnership {
    match current {
        Some(value) if value == previous.written => FieldOwnership::Ours,
        Some(value) if value == previous.original => FieldOwnership::BackToBase,
        _ => FieldOwnership::Foreign,
    }
}

unsafe fn restore(table: Table, previous: AppliedValue) -> bool {
    if ownership(previous, read_bits(table, previous.offset, previous.kind()))
        != FieldOwnership::Ours
    {
        return false;
    }
    write_bits(table, previous.offset, previous.original)
}

/// Game-thread application. Rechecks the table identity periodically after a reload.
pub fn tick() {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let mut state = STATE.lock();
    state.frames = state.frames.wrapping_add(1);
    // With active edits, inspect a bounded number of fields every frame.
    // The game can rebuild the same table in place during a match transition.
    if !state.dirty && state.applied.is_empty() && state.frames % 120 != 0 {
        return;
    }
    if state.applied.is_empty() && RULES.read().is_empty() {
        state.dirty = false;
        return;
    }
    let Some(table) = (unsafe { read_table() }) else {
        if !state.walk.is_empty() {
            state.walk.clear();
            state.dirty = true;
        }
        if state.dirty && state.frames % 240 == 0 {
            crate::slight::diag::note("TRAITS table not ready; no memory written");
        }
        return;
    };
    let identity = (table.start, table.end);
    if state.table != Some(identity) {
        // A reallocated table invalidates all old field pointers.
        state.applied.clear();
        state.table = Some(identity);
        state.dirty = true;
    }
    if !state.dirty && !state.applied.is_empty() {
        // Sample up to eight fields in addition to the active WALK overrides
        // while still detecting a simultaneous reset of all edited fields immediately.
        let len = state.applied.len();
        let start = (state.frames as usize).wrapping_mul(8) % len;
        let reset = (0..len.min(8)).any(|i| {
            let previous = state.applied[(start + i) % len];
            let current = unsafe { read_bits(table, previous.offset, previous.kind()) };
            ownership(previous, current) == FieldOwnership::BackToBase
        });
        if reset {
            state.dirty = true;
            crate::slight::diag::note("TRAITS table restored its base values in place; reapplying edits");
        }
    }
    if !state.dirty {
        // Keep volatile reads on the game driver, outside the WorkModule hook.
        state.walk.verify(|address| match unsafe { read_bits(table, address, ValueKind::Float) } {
            Some(Bits::Float(bits)) => Some(bits),
            _ => None,
        });
        return;
    }
    state.dirty = false;
    state.walk.clear();

    state.air_motion.clear();
    let mut restored = 0;
    let mut back_to_base = 0;
    let mut conflicts = BTreeSet::new();
    for previous in std::mem::take(&mut state.applied) {
        let current = unsafe { read_bits(table, previous.offset, previous.kind()) };
        match ownership(previous, current) {
            FieldOwnership::Ours if unsafe { restore(table, previous) } => restored += 1,
            FieldOwnership::BackToBase => back_to_base += 1,
            _ => { conflicts.insert(previous.offset); }
        }
    }

    // Clone only on a change or a table reload, never during the steady-state scan.
    let rules = RULES.read().clone();
    let mut matched = 0usize;
    let mut written = 0usize;
    let mut skipped = 0usize;
    for rule in &rules {
        let hash = smash::hash40(&format!("fighter_kind_{}", rule.fighter)) & HASH40_MASK;
        let row = (0..ROW_COUNT)
            .map(|i| table.start + i * ROW_SIZE)
            .find(|&addr| unsafe { (addr as *const u64).read_volatile() & HASH40_MASK } == hash);
        let Some(row) = row else {
            crate::slight::diag::note(format!("TRAITS fighter not found in table: {}", rule.fighter));
            skipped += rule.fields.len();
            continue;
        };
        matched += 1;
        let mut per_fighter_offsets = BTreeSet::new();
        for (key, value) in &rule.fields {
            let Some(spec) = lookup(key) else {
                skipped += 1;
                continue;
            };
            let Some(wanted) = value.as_bits(spec.kind) else {
                skipped += 1;
                continue;
            };
            let Some(offset) = row.checked_add(spec.offset) else {
                skipped += 1;
                continue;
            };
            if !per_fighter_offsets.insert(offset) || conflicts.contains(&offset) {
                skipped += 1;
                continue;
            }
            let Some(original) = (unsafe { read_bits(table, offset, spec.kind) }) else {
                skipped += 1;
                continue;
            };
            if original == wanted {
                continue;
            }
            if !unsafe { write_bits(table, offset, wanted) } {
                skipped += 1;
                continue;
            }
            if written < 20 {
                crate::slight::diag::note(format!(
                    "TRAITS {} {} +{:#x}: {:?} -> {:?}",
                    rule.fighter, key, spec.offset, original, wanted
                ));
            }
            if let Bits::Float(bits) = wanted {
                let value = Some(f32::from_bits(bits));
                match spec.name {
                    "walk_speed_max" => {
                        if let Bits::Float(base) = original {
                            if unsafe { read_bits(table, offset, spec.kind) } == Some(wanted) {
                                state.walk.register(&rule.fighter, offset, base, bits);
                            }
                        }
                    }
                    "air_accel_y" => state.air_motion.entry(rule.fighter.clone()).or_default().gravity = value,
                    "air_speed_y_stable" => state.air_motion.entry(rule.fighter.clone()).or_default().fall_speed = value,
                    "air_brake_x" => state.air_motion.entry(rule.fighter.clone()).or_default().brake = value,
                    _ => {}
                }
            }
            state.applied.push(AppliedValue { offset, original, written: wanted });
            written += 1;
        }
    }
    crate::slight::diag::note(format!(
        "TRAITS table snapshot: matched={matched}/{} written={written} restored={restored} back_to_base={back_to_base} changed_elsewhere={} skipped={skipped}",
        rules.len(), conflicts.len()
    ));
}

pub fn install() {
    if !crate::slight::ver::is_13_0_5() {
        skyline::println!("[SLight] Traits disabled: requires Smash 13.0.5");
        return;
    }
    ENABLED.store(true, Ordering::Release);
    skyline::println!("[SLight] Fighter trait table overrides enabled (experimental)");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restored_base_is_not_a_foreign_write() {
        let previous = AppliedValue {
            offset: 0x80,
            original: Bits::Float(135.0_f32.to_bits()),
            written: Bits::Float(1.0_f32.to_bits()),
        };
        assert_eq!(ownership(previous, Some(previous.written)), FieldOwnership::Ours);
        assert_eq!(ownership(previous, Some(previous.original)), FieldOwnership::BackToBase);
        assert_eq!(ownership(previous, Some(Bits::Float(25.0_f32.to_bits()))), FieldOwnership::Foreign);
        assert_eq!(ownership(previous, None), FieldOwnership::Foreign);
    }

    #[test]
    fn matching_variant_is_required() {
        assert_eq!(TraitValue::Float(2.0).as_bits(ValueKind::Float), Some(Bits::Float(2.0_f32.to_bits())));
        assert_eq!(TraitValue::Bool(true).as_bits(ValueKind::Bool), Some(Bits::Bool(1)));
        assert_eq!(TraitValue::I16(7).as_bits(ValueKind::Integer), Some(Bits::Integer(7)));
        assert_eq!(TraitValue::Hash(0xff).as_bits(ValueKind::Hash), Some(Bits::Hash(0xff)));
        assert_eq!(TraitValue::Hash(4).as_bits(ValueKind::Float), None);
        assert_eq!(TraitValue::U32(u32::MAX).as_bits(ValueKind::Integer), None);
        assert_eq!(TraitValue::Float(f32::NAN).as_bits(ValueKind::Float), None);
    }
}
