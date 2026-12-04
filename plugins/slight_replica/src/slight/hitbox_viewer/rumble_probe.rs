//! Temporary 13.0.5 rumble trace. Reads only, restricted to three fighter motions.
use super::{is_injecting, read_args_exact, rule_target, LuaArg, ATTACK_ARGC};
use smash::app::{lua_bind::{AttackModule, MotionModule}, sv_battle_object, sv_system, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use std::fmt::{Arguments, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Release, Relaxed}};

const CONTROL_VTABLE: usize = 0x4f85de0;
const CONTROL_SLOT: usize = 0x48;
const ATTACK_SLOT: usize = 0xa0;
const TABLE: usize = 0x668;
const STRIDE: usize = 0x20;
const EMPTY_KIND: u64 = 0xba532d747; // rbkind_none
const MAX_EVENTS: usize = 2500;
const MAIN_SIZE: usize = 0x7ce6000;
static TEXT: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static EVENTS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn enabled() -> bool {
    ACTIVE.load(Acquire) && EVENTS.load(Relaxed) < MAX_EVENTS
}

fn relative(address: usize) -> Option<usize> {
    address.checked_sub(TEXT.load(Relaxed)).filter(|offset| *offset < MAIN_SIZE)
}

unsafe fn ptr_at(address: usize, offset: usize) -> usize {
    ((address + offset) as *const usize).read_unaligned()
}

unsafe fn tracked(boma: *mut BattleObjectModuleAccessor) -> bool {
    if !enabled() || boma.is_null() { return false; }
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma {
        return false;
    }
    let Some(target) = rule_target(boma) else { return false; };
    let motion = MotionModule::motion_kind(boma);
    (target.fighter_kind == *FIGHTER_KIND_GANON && motion == 0xdde67d935)
        || (target.fighter_kind == *FIGHTER_KIND_CLOUD && motion == 0xa5598d745)
        || (target.fighter_kind == *FIGHTER_KIND_TOONLINK && motion == 0xc33f869bc)
}

unsafe fn snapshot(boma: *mut BattleObjectModuleAccessor, event: &str, detail: Arguments<'_>) {
    if !tracked(boma) { return; }
    let n = EVENTS.fetch_add(1, Relaxed);
    if n >= MAX_EVENTS { return; }
    let Some(target) = rule_target(boma) else { return; };
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    let boid = (*boma).battle_object_id;
    let control = ptr_at(boma as usize, CONTROL_SLOT);
    let attack = ptr_at(boma as usize, ATTACK_SLOT);
    let active = if attack != 0 {
        (0..8).fold(0u8, |mask, id| {
            if AttackModule::is_attack(boma, id, false) { mask | (1 << id) } else { mask }
        })
    } else { 0 };
    let mut line = format!(
        "RUMBLE {n} {event} boid={boid:#x} fighter={} costume={} motion={motion:#x} frame={frame:.3} injected={} active={active:#04x} {detail}",
        target.fighter_kind, target.costume, is_injecting() as u8
    );
    if attack != 0 {
        let vt = ptr_at(attack, 0);
        if relative(vt).is_some_and(|o| o <= MAIN_SIZE - 0x458) {
            let _ = write!(line, " attack_vt={:?} set={:?} clear_all={:?} clear={:?} keep={:?}",
                relative(vt), relative(ptr_at(vt, 0x68)), relative(ptr_at(vt, 0x50)),
                relative(ptr_at(vt, 0x58)), relative(ptr_at(vt, 0x450)));
        }
    }
    let control_vt = if control != 0 { relative(ptr_at(control, 0)) } else { None };
    if control_vt != Some(CONTROL_VTABLE) {
        let _ = write!(line, " control_vt_mismatch={control_vt:?}");
        crate::slight::diag::note(line);
        return;
    }
    // Read the table only for the exact vtable identified in the 13.0.5 binary.
    line.push_str(" rumble=[");
    for slot in 0..10 {
        let entry = control + TABLE + slot * STRIDE;
        let kind = (entry as *const u64).read_unaligned() & 0xffffffffff;
        let pending = *((entry + 0x18) as *const u8);
        if kind == EMPTY_KIND && pending == 0 { continue; }
        let arg = ((entry + 8) as *const i32).read_unaligned();
        let status = *((entry + 0xc) as *const u8);
        let target = ((entry + 0x10) as *const u32).read_unaligned();
        let key = ((entry + 0x14) as *const i32).read_unaligned();
        let _ = write!(line, "{slot}:{kind:#x}/{arg}/{status}/{target:#x}/{key}/{pending};");
    }
    line.push(']');
    crate::slight::diag::note(line);
}

unsafe fn from_lua(lua_state: u64) -> *mut BattleObjectModuleAccessor {
    sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor
}

pub(super) unsafe fn attack_before(lua_state: u64, func: &str) {
    if !enabled() { return; }
    let boma = from_lua(lua_state);
    if !tracked(boma) { return; }
    // After any existing argument overrides, before the original consumes the stack.
    let args = read_args_exact(lua_state, ATTACK_ARGC);
    snapshot(boma, "ATTACK before", format_args!("func={func} args={args:?}"));
}

pub(super) unsafe fn attack_after(lua_state: u64, func: &str, args: &[LuaArg]) {
    if !enabled() { return; }
    snapshot(from_lua(lua_state), "ATTACK after", format_args!("func={func} id={:?}", args.first()));
}

pub(super) unsafe fn expression_after(lua_state: u64) {
    if !enabled() { return; }
    snapshot(from_lua(lua_state), "RUMBLE_HIT after", format_args!(""));
}

pub(super) unsafe fn clear(boma: *mut BattleObjectModuleAccessor, event: &str, id: i32) {
    snapshot(boma, event, format_args!("id={id}"));
}

pub(super) unsafe fn collision(boma: *mut BattleObjectModuleAccessor, id: u8, part: u8, victim: u32) {
    snapshot(boma, "HITLAG direct hit", format_args!("id={id} part={part} victim={victim:#x}"));
}

// Native bodies, not the lua_bind wrappers: RUMBLE_HIT and engine-internal callers
// use the virtual slots directly. x0 is the ControlModule instance at entry.
unsafe fn native_boma(ctx: &skyline::hooks::InlineCtx) -> Option<*mut BattleObjectModuleAccessor> {
    if !enabled() { return None; }
    let control = ctx.registers[0].x() as usize;
    if control == 0 || relative(ptr_at(control, 0)) != Some(CONTROL_VTABLE) { return None; }
    // ControlModule+8 is the owner, corroborated by the native set_rumble body.
    let boma = ptr_at(control, 8) as *mut BattleObjectModuleAccessor;
    if boma.is_null() || ptr_at(boma as usize, CONTROL_SLOT) != control { return None; }
    Some(boma)
}

#[skyline::hook(offset = 0x6ba230, inline)]
unsafe fn register(ctx: &skyline::hooks::InlineCtx) {
    if let Some(boma) = native_boma(ctx) {
        snapshot(boma, "REGISTER before", format_args!(
            "kind={:#x} arg={} status={} target={:#x} key={} lr={:?}",
            ctx.registers[1].x() & 0xffffffffff, ctx.registers[2].x() as i32,
            ctx.registers[3].x() & 1, ctx.registers[4].x() as u32,
            ctx.registers[5].x() as i32, relative(ctx.registers[30].x() as usize)
        ));
    }
}

#[skyline::hook(offset = 0x6ba4a0, inline)]
unsafe fn clear_data(ctx: &skyline::hooks::InlineCtx) {
    if let Some(boma) = native_boma(ctx) {
        snapshot(boma, "CLEAR_DATA before", format_args!("lr={:?}", relative(ctx.registers[30].x() as usize)));
    }
}

#[skyline::hook(offset = 0x6ba580, inline)]
unsafe fn request(ctx: &skyline::hooks::InlineCtx) {
    if let Some(boma) = native_boma(ctx) {
        snapshot(boma, "REQUEST before", format_args!("lr={:?}", relative(ctx.registers[30].x() as usize)));
    }
}

#[skyline::hook(offset = 0x6ba810, inline)]
unsafe fn dispatch(ctx: &skyline::hooks::InlineCtx) {
    if let Some(boma) = native_boma(ctx) {
        snapshot(boma, "DISPATCH", format_args!(
            "kind={:#x} arg={} loop={} target={:#x} lr={:?}",
            ctx.registers[1].x() & 0xffffffffff, ctx.registers[2].x() as i32,
            ctx.registers[3].x() & 1, ctx.registers[4].x() as u32,
            relative(ctx.registers[30].x() as usize)
        ));
    }
}

pub(super) fn install() {
    if crate::slight::smash_utils::subsystem_disabled("rumble_probe") { return; }
    unsafe {
        let text = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
        let rodata = skyline::hooks::getRegionAddress(skyline::hooks::Region::Rodata) as usize;
        let sites = [
            (0x6ba230, [0xfa, 0x67, 0xbc, 0xa9, 0xf8, 0x5f, 0x01, 0xa9]),
            (0x6ba4a0, [0xe8, 0xe8, 0x9a, 0xd2, 0x48, 0xa6, 0xb4, 0xf2]),
            (0x6ba580, [0xf3, 0x0f, 0x1e, 0xf8, 0xfd, 0x7b, 0x01, 0xa9]),
            (0x6ba810, [0xf7, 0x0f, 0x1c, 0xf8, 0xf6, 0x57, 0x01, 0xa9]),
        ];
        for (offset, expected) in sites {
            let Some(addr) = text.checked_add(offset) else { return; };
            if text == 0 || addr.checked_add(expected.len()).map_or(true, |end| end > rodata)
                || std::slice::from_raw_parts(addr as *const u8, expected.len()) != expected.as_slice()
            {
                crate::slight::diag::note(format!("RUMBLE probe skipped: unexpected bytes at main+{offset:#x}"));
                return;
            }
        }
        TEXT.store(text, Relaxed);
        skyline::install_hooks!(register, clear_data, request, dispatch);
        ACTIVE.store(true, Release);
    }
    crate::slight::diag::note("RUMBLE probe installed: 13.0.5, 2500 events max");
}
