//! Temporary measured hitstun probe: Marth ftilt only, on an empty live-rule set.
use super::{any_rules, is_injecting, numeric_arg_f32, rule_target, LuaArg};
use smash::app::{lua_bind::{AttackModule, DamageModule, KineticModule, MotionModule, PostureModule, StatusModule, StopModule, WorkModule}, sv_battle_object, sv_system, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use std::sync::{OnceLock, atomic::{AtomicBool, Ordering::{Acquire, Release}}};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::LazyLock;
use super::RuntimeTarget;

const MOTION: u64 = 0xb7dd72b57;
const ID: i32 = 2;

fn test_case(costume: i32) -> Option<(&'static str, Option<f32>)> {
    match costume {
        0 => Some(("vanilla", None)),
        1 => Some(("revised-5", Some(-5.0))),
        2 => Some(("revised+10", Some(10.0))),
        3 => Some(("revised-40", Some(-40.0))),
        4 => Some(("revised+60", Some(60.0))),
        5 => Some(("revised+2.5", Some(2.5))),
        _ => None,
    }
}

fn pristine_tipper(args: &[LuaArg]) -> bool {
    [(0, 2.0), (1, 0.0), (3, 12.0), (4, 361.0), (5, 85.0), (6, 0.0), (7, 55.0)]
        .iter().all(|(index, expected)| args.get(*index).and_then(numeric_arg_f32) == Some(*expected))
}

static TEXT_RANGE: OnceLock<Option<(usize, usize)>> = OnceLock::new();

fn verified_text() -> Option<(usize, usize)> {
    *TEXT_RANGE.get_or_init(|| unsafe {
        let text = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
        let rodata = skyline::hooks::getRegionAddress(skyline::hooks::Region::Rodata) as usize;
        let wrappers = [
            (0x1fd0fa0usize, [0x00, 0x50, 0x40, 0xf9, 0x08, 0x00, 0x40, 0xf9, 0x03, 0x89, 0x43, 0xf9, 0x42, 0x00, 0x00, 0x12, 0x60, 0x00, 0x1f, 0xd6]),
            (0x1fd0fc0usize, [0x00, 0x50, 0x40, 0xf9, 0x08, 0x00, 0x40, 0xf9, 0x03, 0x8d, 0x43, 0xf9, 0x42, 0x00, 0x00, 0x12, 0x60, 0x00, 0x1f, 0xd6]),
        ];
        for (offset, expected) in wrappers {
            let addr = text.checked_add(offset)?;
            if text == 0 || addr.checked_add(expected.len())? > rodata
                || std::slice::from_raw_parts(addr as *const u8, expected.len()) != expected.as_slice()
            {
                crate::slight::diag::note(format!("HITSTUN probe skipped: unexpected wrapper at main+{offset:#x}"));
                return None;
            }
        }
        Some((text, rodata))
    })
}

// Resolve only the five virtual slots established in the Ghidra wrappers.
// Never call the raw pointers; use skyline-smash's typed public binding.
unsafe fn virtual_targets(boma: *mut BattleObjectModuleAccessor, text: usize, rodata: usize) -> Option<[usize; 5]> {
    let module = ((boma as usize + 0xa0) as *const usize).read();
    if module == 0 || module % 8 != 0 { return None; }
    let table = (module as *const usize).read();
    if table == 0 || table % 8 != 0 { return None; }
    let mut result = [0; 5];
    for (out, slot) in result.iter_mut().zip([0x710usize, 0x718, 0x68, 0x58, 0x1e8]) {
        let address = ((table + slot) as *const usize).read();
        if address < text || address >= rodata || address % 4 != 0 { return None; }
        *out = address - text;
    }
    Some(result)
}

pub(super) unsafe fn after_attack(lua_state: u64, args: &[LuaArg]) {
    if any_rules() || is_injecting() || !pristine_tipper(args)
        || crate::slight::smash_utils::subsystem_disabled("hitstun_probe")
    {
        return;
    }
    let boma = sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let Some(target) = rule_target(boma) else { return; };
    if target.fighter_kind != *smash::lib::lua_const::FIGHTER_KIND_MARTH
        || MotionModule::motion_kind(boma) != MOTION
    {
        return;
    }
    let Some((label, delta)) = test_case(target.costume) else { return; };
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma
        || !AttackModule::is_attack(boma, ID, false)
        || AttackModule::attack_data(boma, ID, false).is_null()
    {
        return;
    }
    let Some((text, rodata)) = verified_text() else { return; };
    if virtual_targets(boma, text, rodata) != Some([0x3e2c00, 0x3e2c80, 0x3dc180, 0x3dbdf0, 0x3dda80]) {
        crate::slight::diag::note("HITSTUN probe skipped: unexpected virtual target");
        return;
    }
    let before = reaction_values(boma);
    if let Some(value) = delta {
        AttackModule::set_add_reaction_frame_revised(boma, ID, value, false);
    }
    let after = reaction_values(boma);
    crate::slight::diag::note(format!(
        "HITSTUN spawn case={label} costume={} id={ID} motion_frame={:.2} before={before:?} after={after:?}",
        target.costume, MotionModule::frame(boma),
    ));
    ARMED.store(true, Release);
}

// Verified fighter revised(false) stores s0 at ordinary slot +0xb0, and
// attack_data(false) returns that slot's base (stride 0x130).
unsafe fn reaction_values(boma: *mut BattleObjectModuleAccessor) -> [Option<f32>; 3] {
    std::array::from_fn(|id| {
        if !AttackModule::is_attack(boma, id as i32, false) { return None; }
        let data = AttackModule::attack_data(boma, id as i32, false) as usize;
        if data == 0 { return None; }
        Some(((data + 0xb0) as *const f32).read_unaligned())
    })
}

static ARMED: AtomicBool = AtomicBool::new(false);
pub(super) fn armed() -> bool { ARMED.load(Acquire) }

struct Sample {
    victim_ptr: usize,
    case: &'static str,
    id: u8,
    start: u64,
    seen_damage: bool,
    zero_since: Option<u64>,
}
static PENDING: LazyLock<Mutex<HashMap<u32, Sample>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

// Called only from the existing verified fighter attacker hitlag callsite,
// after its live AttackData, collision type, part and victim checks.
pub(super) unsafe fn collision(boma: *mut BattleObjectModuleAccessor, target: RuntimeTarget,
    motion: u64, id: u8, frame: f32, victim: u32, data: usize)
{
    if !armed() || any_rules() || target.fighter_kind != *FIGHTER_KIND_MARTH
        || motion != MOTION || id > 2
    { return; }
    let Some((label, _)) = test_case(target.costume) else { return; };
    let Some((text, rodata)) = verified_text() else { return; };
    if virtual_targets(boma, text, rodata) != Some([0x3e2c00, 0x3e2c80, 0x3dc180, 0x3dbdf0, 0x3dda80]) { return; }
    let victim_boma = sv_battle_object::module_accessor(victim);
    if victim_boma.is_null() || (*victim_boma).battle_object_id != victim { return; }
    let Some(mut pending) = PENDING.try_lock() else { return; };
    if pending.len() >= 8 && !pending.contains_key(&victim) { return; }
    let start = crate::slight::frame_context::match_ticks();
    let added = ((data + 0xb0) as *const f32).read_unaligned();
    let damage = DamageModule::damage(victim_boma, 0);
    let status = StatusModule::status_kind(victim_boma);
    crate::slight::diag::note(format!("HITSTUN hit case={label} id={id} victim={victim:#x} tick={start} frame={frame:.2} added={added:.3} damage_at_call={damage:.3} status={status:#x}"));
    pending.insert(victim, Sample { victim_ptr: victim_boma as usize, case: label, id, start, seen_damage: false, zero_since: None });
}

// Once per existing game-frame driver. Read only; the engine's reaction values
// are recorded separately from hitlag and damage velocity.
pub(super) fn tick() {
    if !armed() { return; }
    let Some(mut pending) = PENDING.try_lock() else { return; };
    if any_rules() { pending.clear(); return; }
    let now = crate::slight::frame_context::match_ticks();
    pending.retain(|&victim, sample| unsafe {
        if !sv_battle_object::is_active(victim) || sv_battle_object::category(victim) != 0 { return false; }
        let boma = sv_battle_object::module_accessor(victim);
        if boma.is_null() || boma as usize != sample.victim_ptr || (*boma).battle_object_id != victim { return false; }
        let elapsed = now.saturating_sub(sample.start);
        if elapsed > 180 {
            crate::slight::diag::note(format!("HITSTUN end case={} id={} hit_tick={} reason=timeout", sample.case, sample.id, sample.start));
            return false;
        }
        let status = StatusModule::status_kind(boma);
        let damage_status = [*FIGHTER_STATUS_KIND_DAMAGE, *FIGHTER_STATUS_KIND_DAMAGE_AIR,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY, *FIGHTER_STATUS_KIND_DAMAGE_FLY_ROLL,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_METEOR].contains(&status);
        let stopped = StopModule::is_stop(boma);
        let reaction = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_DAMAGE_REACTION_FRAME);
        let last = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_DAMAGE_REACTION_FRAME_LAST);
        let status_reaction = damage_status.then(|| WorkModule::get_float(boma, *FIGHTER_STATUS_DAMAGE_WORK_FLOAT_REACTION_FRAME));
        let vx = KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_DAMAGE);
        let vy = KineticModule::get_sum_speed_y(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_DAMAGE);
        let damage = DamageModule::damage(boma, 0);
        let frame = MotionModule::frame(boma);
        let x = PostureModule::pos_x(boma);
        let y = PostureModule::pos_y(boma);
        crate::slight::diag::note(format!("HITSTUN sample case={} id={} victim={victim:#x} hit_tick={} tick={now} elapsed={elapsed} status={status:#x} stop={stopped} reaction={reaction:.3} last={last:.3} status_reaction={status_reaction:?} vx={vx:.4} vy={vy:.4} damage={damage:.3} motion_frame={frame:.2} x={x:.4} y={y:.4}", sample.case, sample.id, sample.start));
        sample.seen_damage |= damage_status;
        // Continue through landing, even if damage status ends before reaction reaches zero.
        if !stopped && reaction <= 0.0 {
            let since = *sample.zero_since.get_or_insert(now);
            if now.saturating_sub(since) >= 10 {
                crate::slight::diag::note(format!("HITSTUN end case={} id={} hit_tick={} reason=zero zero_tick={since}", sample.case, sample.id, sample.start));
                return false;
            }
        } else {
            sample.zero_since = None;
        }
        true
    });
}
