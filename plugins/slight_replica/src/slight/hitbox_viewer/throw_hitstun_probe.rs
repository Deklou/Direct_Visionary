//! Temporary Marth-only throw isolation probe. Never merge into dev.
use super::{additional_hitstun::{verified_fighter_setter, verified_text}, any_rules, is_injecting, numeric_arg_f32, rule_target, LuaArg};
use parking_lot::Mutex;
use smash::app::{lua_bind::{AttackModule, DamageModule, MotionModule, StatusModule, StopModule, WorkModule}, sv_battle_object, sv_system, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use std::{collections::HashMap, sync::LazyLock};

const ADDED: f32 = 40.0;

#[derive(Clone, Copy)]
struct Owned {
    accessor: usize,
    slot: usize,
    native: f32,
}
struct Sample {
    accessor: usize,
    costume: i32,
    motion: u64,
    start: u64,
    initial_damage: f32,
    seen_damage: bool,
}
static OWNED: LazyLock<Mutex<HashMap<u32, Owned>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static SAMPLES: LazyLock<Mutex<HashMap<u32, Sample>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

unsafe fn active_accessor(boid: u32) -> Option<*mut BattleObjectModuleAccessor> {
    if !sv_battle_object::is_active(boid) { return None; }
    let boma = sv_battle_object::module_accessor(boid);
    if boma.is_null() || (*boma).battle_object_id != boid || rule_target(boma).is_none() { return None; }
    Some(boma)
}

unsafe fn absolute_slot(boma: *mut BattleObjectModuleAccessor) -> Option<usize> {
    let (text, _) = verified_text()?;
    if !verified_fighter_setter(boma) { return None; }
    let module = ((boma as usize + 0xa0) as *const usize).read();
    let vtable = (module as *const usize).read();
    if ((vtable + 0x78) as *const usize).read() != text + 0x3dc940
        || ((vtable + 0x80) as *const usize).read() != text + 0x3dcab0
        || ((vtable + 0x88) as *const usize).read() != text + 0x3dcd40
        || *FIGHTER_ATTACK_ABSOLUTE_KIND_THROW != 0 { return None; }
    let slot = ((module + 0x78) as *const usize).read();
    if slot == 0 || slot % 8 != 0 || ((slot + 0x148) as *const u8).read() == 0 { return None; }
    Some(slot)
}

unsafe fn reaction(slot: usize) -> f32 { ((slot + 0xc0) as *const f32).read() }

fn normal_throw(motion: u64) -> bool {
    ["throw_lw", "throw_f", "throw_b", "throw_hi"].iter()
        .any(|name| smash::phx::Hash40::new(name).hash == motion)
}

// Use the spawn path validated by V1. Restore our own value before applying
// another override, even when live rules have subsequently been enabled.
pub(super) unsafe fn after_spawn(lua_state: u64, args: &[LuaArg]) {
    if args.first().and_then(numeric_arg_f32) != Some(0.0) { return; }
    let boma = sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let Some(target) = rule_target(boma) else { return; };
    if target.fighter_kind != *FIGHTER_KIND_MARTH { return; }
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma { return; }
    let motion = MotionModule::motion_kind(boma);
    let Some(mut owned) = OWNED.try_lock() else { return; };
    if let Some(previous) = owned.get(&boid).copied() {
        if previous.accessor != boma as usize {
            owned.remove(&boid);
        } else {
            let Some(slot) = absolute_slot(boma) else {
                crate::slight::diag::note("THROW_HITSTUN restore unavailable: unsupported or inactive slot");
                return;
            };
            let before = reaction(slot);
            if slot == previous.slot && before.to_bits() == ADDED.to_bits() {
                AttackModule::set_add_reaction_frame_revised(boma, 0, previous.native, true);
                let after = reaction(slot);
                crate::slight::diag::note(format!("THROW_HITSTUN restore boid={boid:#x} motion={motion:#x} before={before} native={} after={after}", previous.native));
                if after.to_bits() != previous.native.to_bits() { return; }
            } else {
                crate::slight::diag::note(format!("THROW_HITSTUN restore skipped boid={boid:#x} current={before} slot_changed={}", slot != previous.slot));
            }
            owned.remove(&boid);
        }
    }

    if !(0..=1).contains(&target.costume) || !normal_throw(motion) { return; }
    if any_rules() || is_injecting() || crate::slight::smash_utils::subsystem_disabled("additional_hitstun") {
        crate::slight::diag::note("THROW_HITSTUN spawn skipped: live rules, injection or disabled subsystem");
        return;
    }
    if args.get(1).and_then(numeric_arg_f32) != Some(0.0) {
        crate::slight::diag::note("THROW_HITSTUN spawn skipped: unexpected absolute id");
        return;
    }
    let Some(slot) = absolute_slot(boma) else {
        crate::slight::diag::note("THROW_HITSTUN spawn skipped: unsupported or inactive slot");
        return;
    };
    let before = reaction(slot);
    if !before.is_finite() { return; }
    let modified = target.costume == 1 && motion == smash::phx::Hash40::new("throw_lw").hash;
    if modified && before.to_bits() != ADDED.to_bits() {
        if owned.len() >= 8 { return; }
        AttackModule::set_add_reaction_frame_revised(boma, 0, ADDED, true);
        if reaction(slot).to_bits() == ADDED.to_bits() {
            owned.insert(boid, Owned { accessor: boma as usize, slot, native: before });
        }
    }
    let after = reaction(slot);
    drop(owned);
    let start = crate::slight::frame_context::match_ticks();
    crate::slight::diag::note(format!("THROW_HITSTUN spawn boid={boid:#x} costume={} motion={motion:#x} tick={start} modified={modified} before={before} after={after}", target.costume));

    // Sampling is independent of the setter. In a two-fighter test the only
    // other live fighter is the potential victim; never guess in a larger match.
    let mut candidates = crate::slight::agents::all_records().into_iter()
        .filter(|rec| rec.category == 0 && rec.boid != boid)
        .filter_map(|rec| active_accessor(rec.boid).map(|ptr| (rec.boid, ptr)));
    let Some((victim, victim_boma)) = candidates.next() else {
        crate::slight::diag::note("THROW_HITSTUN measurement skipped: no live opponent");
        return;
    };
    if candidates.next().is_some() {
        crate::slight::diag::note("THROW_HITSTUN measurement skipped: multiple opponents");
        return;
    }
    let initial_damage = DamageModule::damage(victim_boma, 0);
    if let Some(mut samples) = SAMPLES.try_lock() {
        if samples.len() < 8 || samples.contains_key(&victim) {
            samples.insert(victim, Sample { accessor: victim_boma as usize, costume: target.costume, motion, start, initial_damage, seen_damage: false });
        }
    }
}

// Read-only victim measurements; no change to the hitlag or damage path.
pub(super) fn tick() {
    if let Some(mut owned) = OWNED.try_lock() {
        owned.retain(|&boid, previous| unsafe { active_accessor(boid).is_some_and(|boma| boma as usize == previous.accessor) });
    }
    let Some(mut samples) = SAMPLES.try_lock() else { return; };
    let now = crate::slight::frame_context::match_ticks();
    samples.retain(|&victim, sample| unsafe {
        let Some(boma) = active_accessor(victim) else { return false; };
        if boma as usize != sample.accessor || now < sample.start { return false; }
        let elapsed = now - sample.start;
        if elapsed > 180 { return false; }
        let status = StatusModule::status_kind(boma);
        let stopped = StopModule::is_stop(boma);
        let damage = DamageModule::damage(boma, 0);
        sample.seen_damage |= damage > sample.initial_damage;
        if !sample.seen_damage { return true; }
        let damage_status = [*FIGHTER_STATUS_KIND_DAMAGE, *FIGHTER_STATUS_KIND_DAMAGE_AIR,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY, *FIGHTER_STATUS_KIND_DAMAGE_FLY_ROLL,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_METEOR].contains(&status);
        let reaction = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_DAMAGE_REACTION_FRAME);
        let last = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_DAMAGE_REACTION_FRAME_LAST);
        let raw = damage_status.then(|| WorkModule::get_float(boma, *FIGHTER_STATUS_DAMAGE_WORK_FLOAT_REACTION_FRAME));
        crate::slight::diag::note(format!("THROW_HITSTUN sample victim={victim:#x} costume={} motion={:#x} spawn_tick={} elapsed={elapsed} status={status:#x} stop={stopped} damage={damage:.3} reaction={reaction:.3} last={last:.3} raw={raw:?}", sample.costume, sample.motion, sample.start));
        stopped || reaction > 0.0 || damage_status
    });
}
