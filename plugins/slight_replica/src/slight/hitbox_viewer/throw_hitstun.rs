//! Native reaction override for a single normal THROW definition on compatible fighters.
use super::{additional_hitstun::{verified_fighter_setter, verified_text}, is_injecting, numeric_arg_f32, rule_target, HitboxRule, LuaArg, RuntimeTarget, RULES, CAT_ADDITIONAL_HITSTUN};
use parking_lot::Mutex;
use smash::app::{lua_bind::{AttackModule, MotionModule}, sv_battle_object, sv_system, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use std::{collections::HashMap, sync::{LazyLock, atomic::{AtomicBool, Ordering::{Acquire, Release, Relaxed}}}};

static HAVE_RULES: AtomicBool = AtomicBool::new(false);
static HAVE_PENDING: AtomicBool = AtomicBool::new(false);
static UNSUPPORTED_REPORTED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Owned {
    accessor: usize,
    slot: usize,
    native: f32,
    applied: f32,
}
static OWNED: LazyLock<Mutex<HashMap<u32, Owned>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn note_rules(rules: &[HitboxRule]) {
    HAVE_RULES.store(rules.iter().any(|rule| rule.category == CAT_ADDITIONAL_HITSTUN
        && rule.func.as_deref() == Some("ATTACK_ABS")), Release);
}

fn normal_throw(motion: u64) -> bool {
    ["throw_lw", "throw_f", "throw_b", "throw_hi"].iter()
        .any(|name| smash::phx::Hash40::new(name).hash == motion)
}

fn matching_value(rules: &[HitboxRule], target: RuntimeTarget, motion: u64, args: &[LuaArg]) -> Option<f32> {
    if args.first().and_then(numeric_arg_f32) != Some(0.0)
        || args.get(1).and_then(numeric_arg_f32) != Some(0.0) { return None; }
    let mut matching = rules.iter().filter(|rule| {
        rule.category == CAT_ADDITIONAL_HITSTUN && rule.motion == motion
            && rule.hitbox_id == Some(0) && rule.func.as_deref() == Some("ATTACK_ABS")
            && !rule.suppress && rule.inject.is_none()
            && target.matches(rule.fighter_kind, rule.costume_slots.as_deref())
            && rule.overrides.as_ref().and_then(|o| o.source_attack).is_some_and(|source|
                source.iter().enumerate().all(|(i, value)| value.is_finite()
                    && args.get(i + 2).and_then(numeric_arg_f32) == Some(*value)))
    });
    let rule = matching.next()?;
    if matching.next().is_some() { return None; }
    rule.overrides.as_ref()?.atk_mod_value.filter(|v| v.is_finite()
        && (-40.0..=60.0).contains(v) && (*v * 2.0).fract() == 0.0)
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

fn report_unsupported(target: RuntimeTarget) {
    if !UNSUPPORTED_REPORTED.swap(true, Relaxed) {
        crate::slight::diag::note(format!("THROW_HITSTUN unsupported or inactive absolute slot fighter={} costume={}", target.fighter_kind, target.costume));
    }
}

// Restore only a value still owned by us. Never reset immediately after
// ATK_HIT_ABS: the native queue references the actual slot.
pub(super) unsafe fn on_definition(lua_state: u64, args: &[LuaArg], apply: bool) {
    if !HAVE_RULES.load(Acquire) && !HAVE_PENDING.load(Acquire) { return; }
    if args.first().and_then(numeric_arg_f32) != Some(0.0) { return; }
    let boma = sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let Some(target) = rule_target(boma) else { return; };
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma { return; }
    let value = if apply && HAVE_RULES.load(Acquire) && !is_injecting()
        && !crate::slight::smash_utils::subsystem_disabled("additional_hitstun")
    {
        let motion = MotionModule::motion_kind(boma);
        if normal_throw(motion) {
            RULES.try_lock().and_then(|rules| matching_value(&rules, target, motion, args))
        } else { None }
    } else { None };

    let mut owned = OWNED.lock();
    if owned.get(&boid).is_some_and(|entry| entry.accessor != boma as usize) {
        owned.remove(&boid);
    }
    let previous = owned.get(&boid).copied();
    if previous.is_none() && value.is_none() {
        HAVE_PENDING.store(!owned.is_empty(), Release);
        return;
    }
    let Some(slot) = absolute_slot(boma) else { report_unsupported(target); return; };
    if let Some(previous) = previous {
        if slot == previous.slot && reaction(slot).to_bits() == previous.applied.to_bits() {
            AttackModule::set_add_reaction_frame_revised(boma, 0, previous.native, true);
            if reaction(slot).to_bits() != previous.native.to_bits() {
                report_unsupported(target);
                return;
            }
        }
        owned.remove(&boid);
    }

    if let Some(frames) = value {
        let native = reaction(slot);
        if native.is_finite() && native.to_bits() != frames.to_bits() && owned.len() < 8 {
            AttackModule::set_add_reaction_frame_revised(boma, 0, frames, true);
            if reaction(slot).to_bits() == frames.to_bits() {
                owned.insert(boid, Owned { accessor: boma as usize, slot, native, applied: frames });
            } else { report_unsupported(target); }
        }
    }
    HAVE_PENDING.store(!owned.is_empty(), Release);
}

pub(super) fn prune() {
    if !HAVE_PENDING.load(Acquire) { return; }
    let mut owned = OWNED.lock();
    owned.retain(|&boid, entry| unsafe {
        sv_battle_object::is_active(boid)
            && sv_battle_object::module_accessor(boid) as usize == entry.accessor
    });
    HAVE_PENDING.store(!owned.is_empty(), Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_throw_source_matches() {
        let target = RuntimeTarget { fighter_kind: 21, costume: 1 };
        let rule: HitboxRule = serde_json::from_str(r#"{"fighter_kind":21,"costume_slots":[1],"motion":123,"category":44,"hitbox_id":0,"func":"ATTACK_ABS","overrides":{"source_attack":[4,100,80,0,50],"atk_mod_value":40}}"#).unwrap();
        let mut args = [LuaArg::Int(0), LuaArg::Int(0), LuaArg::Num(4.0),
            LuaArg::Int(100), LuaArg::Int(80), LuaArg::Int(0), LuaArg::Int(50)];
        assert_eq!(matching_value(&[rule.clone()], target, 123, &args), Some(40.0));
        assert_eq!(matching_value(&[rule.clone()], RuntimeTarget { fighter_kind: 0, costume: 1 }, 123, &args), None);
        assert_eq!(matching_value(&[rule.clone()], RuntimeTarget { fighter_kind: 21, costume: 8 }, 123, &args), None);
        let mut added_slot_rule = rule.clone();
        added_slot_rule.fighter_kind = Some(15);
        added_slot_rule.costume_slots = Some(vec![8, 15]);
        assert_eq!(matching_value(&[added_slot_rule.clone()], RuntimeTarget { fighter_kind: 15, costume: 8 }, 123, &args), Some(40.0));
        assert_eq!(matching_value(&[added_slot_rule], RuntimeTarget { fighter_kind: 15, costume: 0 }, 123, &args), None);
        assert_eq!(matching_value(&[rule.clone(), rule.clone()], target, 123, &args), None);
        args[0] = LuaArg::Int(1);
        assert_eq!(matching_value(&[rule], target, 123, &args), None);
    }
}
