//! Native per-source-ATTACK reaction frame override, Smash 13.0.5.
use super::{is_injecting, numeric_arg_f32, rule_target, LuaArg, HitboxRule, RuntimeTarget, RULES, CAT_ADDITIONAL_HITSTUN};
use smash::app::{lua_bind::AttackModule, sv_battle_object, sv_system, BattleObjectModuleAccessor};
use std::sync::{OnceLock, atomic::{AtomicBool, Ordering::{Acquire, Release, Relaxed}}};

static HAVE_RULES: AtomicBool = AtomicBool::new(false);
static UNSUPPORTED_REPORTED: AtomicBool = AtomicBool::new(false);

pub(super) fn note_rules(rules: &[HitboxRule]) {
    HAVE_RULES.store(rules.iter().any(|rule| rule.category == CAT_ADDITIONAL_HITSTUN), Release);
}

fn matching_value(rules: &[HitboxRule], target: RuntimeTarget, motion: u64, id: i32, args: &[LuaArg]) -> Option<f32> {
    let mut matching = rules.iter().filter(|rule| {
        rule.category == CAT_ADDITIONAL_HITSTUN && rule.motion == motion
            && rule.hitbox_id == Some(id as u64) && rule.func.as_deref() == Some("ATTACK")
            && !rule.suppress && rule.inject.is_none()
            && target.matches(rule.fighter_kind, rule.costume_slots.as_deref())
            && rule.overrides.as_ref().and_then(|o| o.source_attack).is_some_and(|source|
                source.iter().enumerate().all(|(i, value)| value.is_finite()
                    && args.get(i + 3).and_then(numeric_arg_f32) == Some(*value)))
    });
    let rule = matching.next()?;
    if matching.next().is_some() { return None; }
    rule.overrides.as_ref()?.atk_mod_value.filter(|v| v.is_finite()
        && (-40.0..=60.0).contains(v) && (*v * 2.0).fract() == 0.0)
}

pub(super) unsafe fn value_for(boma: *mut BattleObjectModuleAccessor, motion: u64, args: &[LuaArg]) -> Option<(i32, f32)> {
    if !HAVE_RULES.load(Acquire) || is_injecting()
        || crate::slight::smash_utils::subsystem_disabled("additional_hitstun") { return None; }
    let id = args.first().and_then(super::shieldstun_id)?;
    if args.get(1).and_then(numeric_arg_f32) != Some(0.0) { return None; }
    let target = rule_target(boma)?;
    let rules = RULES.try_lock()?;
    matching_value(&rules, target, motion, id, args).map(|frames| (id, frames))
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
                crate::slight::diag::note(format!("HITSTUN skipped: unexpected wrapper at main+{offset:#x}"));
                return None;
            }
        }
        Some((text, rodata))
    })
}

// The typed setter is only enabled for the fighter implementation verified by the probe.
unsafe fn verified_fighter_setter(boma: *mut BattleObjectModuleAccessor) -> bool {
    let Some((text, rodata)) = verified_text() else { return false; };
    let module = ((boma as usize + 0xa0) as *const usize).read();
    if module == 0 || module % 8 != 0 { return false; }
    let table = (module as *const usize).read();
    if table == 0 || table % 8 != 0 { return false; }
    let address = ((table + 0x718) as *const usize).read();
    address >= text && address < rodata && address - text == 0x3e2c80
}

pub(super) unsafe fn apply(lua_state: u64, id: i32, frames: f32) {
    let boma = sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let Some(target) = rule_target(boma) else { return; };
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma
        || !AttackModule::is_attack(boma, id, false) { return; }
    if !verified_fighter_setter(boma) {
        if !UNSUPPORTED_REPORTED.swap(true, Relaxed) {
            crate::slight::diag::note(format!("HITSTUN unsupported setter fighter={} costume={} id={id}", target.fighter_kind, target.costume));
        }
        return;
    }
    AttackModule::set_add_reaction_frame_revised(boma, id, frames, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> HitboxRule {
        serde_json::from_str(r#"{"fighter_kind":24,"costume_slots":[0],"motion":123,"category":44,"hitbox_id":2,"func":"ATTACK","overrides":{"source_attack":[12,361,85,0,55],"atk_mod_value":10}}"#).unwrap()
    }

    #[test]
    fn native_phase_scope_and_signature_are_exact() {
        let target = RuntimeTarget { fighter_kind: 24, costume: 0 };
        let args = [LuaArg::Int(2), LuaArg::Int(0), LuaArg::Hash(0), LuaArg::Num(12.0),
            LuaArg::Int(361), LuaArg::Int(85), LuaArg::Int(0), LuaArg::Int(55)];
        let r = rule();
        assert_eq!(matching_value(&[r.clone()], target, 123, 2, &args), Some(10.0));
        assert_eq!(matching_value(&[r.clone()], target, 123, 1, &args), None);
        assert_eq!(matching_value(&[r.clone()], RuntimeTarget { fighter_kind: 24, costume: 1 }, 123, 2, &args), None);
        assert_eq!(matching_value(&[r.clone(), r.clone()], target, 123, 2, &args), None);
        let mut different = args.clone();
        different[3] = LuaArg::Num(9.0);
        assert_eq!(matching_value(&[r], target, 123, 2, &different), None);
    }
}

// Temporary throw probe: only native Marth down throw, with no live edits.
static THROW_PROBE_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(super) unsafe fn probe_throw(lua_state: u64, args: &[LuaArg]) {
    use smash::app::lua_bind::MotionModule;
    use smash::lib::lua_const::*;
    if super::any_rules() || is_injecting()
        || crate::slight::smash_utils::subsystem_disabled("additional_hitstun")
        || args.first().and_then(numeric_arg_f32) != Some(*FIGHTER_ATTACK_ABSOLUTE_KIND_THROW as f32)
        || args.get(1).and_then(numeric_arg_f32) != Some(0.0) { return; }
    let boma = sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    let Some(target) = rule_target(boma) else { return; };
    if target.fighter_kind != *FIGHTER_KIND_MARTH || !(0..=1).contains(&target.costume)
        || MotionModule::motion_kind(boma) != smash::phx::Hash40::new("throw_lw").hash { return; }
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma { return; }
    if THROW_PROBE_COUNT.fetch_add(1, Relaxed) >= 32 { return; }
    let Some((text, _)) = verified_text() else { return; };
    if !verified_fighter_setter(boma) { crate::slight::diag::note("THROW_HITSTUN unsupported setter"); return; }
    let module = ((boma as usize + 0xa0) as *const usize).read();
    let vtable = (module as *const usize).read();
    if ((vtable + 0x78) as *const usize).read() != text + 0x3dc940
        || ((vtable + 0x80) as *const usize).read() != text + 0x3dcab0
        || ((vtable + 0x88) as *const usize).read() != text + 0x3dcd40 {
        crate::slight::diag::note("THROW_HITSTUN unsupported absolute implementation");
        return;
    }
    let kind = *FIGHTER_ATTACK_ABSOLUTE_KIND_THROW;
    // The verified absolute setter indexes by kind, not the ACMD id.
    if kind != 0 { return; }
    let slots = ((module + 0x78) as *const usize).read();
    if slots == 0 || slots % 8 != 0 { return; }
    let slot = slots + kind as usize * 0x150;
    if ((slot + 0x148) as *const u8).read() == 0 {
        crate::slight::diag::note("THROW_HITSTUN inactive absolute slot");
        return;
    }
    let field = (slot + 0xc0) as *const f32;
    let before = field.read();
    let frames = if target.costume == 1 { 40.0 } else { 0.0 };
    if target.costume == 1 {
        AttackModule::set_add_reaction_frame_revised(boma, kind, frames, true);
    }
    let after = field.read();
    crate::slight::diag::note(format!("THROW_HITSTUN costume={} kind={kind} before={before} requested={frames} after={after}", target.costume));
}
