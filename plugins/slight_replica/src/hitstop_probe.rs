//! Temporary hitstop experiment (main 13.0.5): Marth F-tilt tipper, direct hit only.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

use smash::app::{lua_bind::{AttackModule, MotionModule, StopModule}, sv_battle_object, BattleObjectModuleAccessor};
use smash::lib::lua_const::FIGHTER_KIND_MARTH;

use crate::slight::{agents::AgentRecord, diag, frame_context, smash_utils};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ARMED: AtomicBool = AtomicBool::new(false);
static REPORTED: AtomicBool = AtomicBool::new(false);
static TEXT: AtomicUsize = AtomicUsize::new(0);
static RODATA: AtomicUsize = AtomicUsize::new(0);
static IN_COUNT: AtomicU32 = AtomicU32::new(0);
static OUT_COUNT: AtomicU32 = AtomicU32::new(0);
static RECEIVER_COUNT: AtomicU32 = AtomicU32::new(0);
static SAMPLE_COUNT: AtomicU32 = AtomicU32::new(0);
static ATTACK_COUNT: AtomicU32 = AtomicU32::new(0);
const SAMPLE_LIMIT: u32 = 4800;

const CALC_IN: usize = 0x4067c8;
const CALC_OUT: usize = 0x4067e0;
const RECEIVER_SET: usize = 0x4048a4;
const ATTACK_RESULT: usize = 0x406fdc;
const ATTACK_S3_S: u64 = 0x0b7dd72b57;

fn tick() -> u64 {
    frame_context::match_ticks()
}

fn allow(counter: &AtomicU32, limit: u32) -> bool {
    ARMED.load(Relaxed) && counter.fetch_add(1, Relaxed) < limit
}

fn text_offset(addr: usize) -> Option<usize> {
    let base = TEXT.load(Relaxed);
    (base != 0 && addr >= base && addr < RODATA.load(Relaxed)).then(|| addr - base)
}

// At both sites x29 still points to the frame record: saved x29, then saved x30.
// Pair entries/exits by frame pointer and callsite, not by a global current hitbox.
unsafe fn origin(ctx: &skyline::hooks::InlineCtx) -> (usize, Option<usize>) {
    let fp = ctx.registers[29].x() as usize;
    let lr = *((fp + 8) as *const usize);
    (fp, lr.checked_sub(4).and_then(text_offset))
}

#[skyline::hook(offset = 0x4067c8, inline)]
unsafe fn calc_in(ctx: &skyline::hooks::InlineCtx) {
    if !allow(&IN_COUNT, 512) {
        return;
    }
    let data = ctx.registers[1].x() as usize;
    if data == 0 {
        return;
    }
    let (fp, caller) = origin(ctx);
    let mul = ((data + 0x3c) as *const f32).read_unaligned();
    let disabled = *((data + 0x6d) as *const u8);
    diag::note(format!(
        "HITSTOP CALC_IN tick={} fp={fp:#x} caller={caller:?} data={data:#x} mul={mul:.4} disabled={disabled} category={} flags={}/{}/{}",
        tick(), ctx.registers[0].w(), ctx.registers[2].w(), ctx.registers[3].w(), ctx.registers[4].w()
    ));
}

#[skyline::hook(offset = 0x4067e0, inline)]
unsafe fn calc_out(ctx: &skyline::hooks::InlineCtx) {
    if !allow(&OUT_COUNT, 512) {
        return;
    }
    let (fp, caller) = origin(ctx);
    let frames = ctx.registers[21].w() as i32;
    diag::note(format!(
        "HITSTOP CALC_OUT tick={} fp={fp:#x} caller={caller:?} frames={frames}", tick()
    ));
}

// At main+0x406fd8 the first hitstop calculation returns. The next instruction
// stores w0 into the caller's result (*x19). The defender's calculation is a
// separate call (main+0x404654, confirmed in game).
// x23 = attacking BOMA, x24 = live AttackData, x22 = event (collision at +0x10).
// x27 is reused for a byte in the direct-hit branch, so do not dereference it here.
// Test the hypothesis that changing this result changes only the attacker's stop.
#[skyline::hook(offset = 0x406fdc, inline)]
unsafe fn attack_result(ctx: &mut skyline::hooks::InlineCtx) {
    if !ARMED.load(Relaxed) {
        return;
    }
    let boma = ctx.registers[23].x() as *mut BattleObjectModuleAccessor;
    let data = ctx.registers[24].x() as usize;
    let event = ctx.registers[22].x() as usize;
    if boma.is_null() || data == 0 || event == 0 {
        return;
    }
    let collision = *((event + 0x10) as *const usize);
    if collision == 0 {
        return;
    }
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma {
        return;
    }
    let collision_kind = *((collision + 0x2f) as *const u8);
    let id = *((collision + 0x33) as *const u8);
    let part = *((collision + 0x35) as *const u8);
    let victim = ((collision + 0x24) as *const u32).read_unaligned();
    let before = ctx.registers[0].w();
    let category = sv_battle_object::category(boid);
    let kind = if category == 0 { smash::app::utility::get_kind(&mut *boma) } else { -1 };
    let motion = if kind == *FIGHTER_KIND_MARTH { MotionModule::motion_kind(boma) } else { 0 };
    let target = category == 0
        && kind == *FIGHTER_KIND_MARTH
        && motion == ATTACK_S3_S
        && collision_kind == 1
        && id == 2 && part == 0
        && sv_battle_object::is_active(victim)
        && sv_battle_object::category(victim) == 0
        && AttackModule::is_attack(boma, 2, false)
        && AttackModule::attack_data(boma, 2, false) as usize == data;
    if target {
        ctx.registers[0].set_w(0);
    }
    if allow(&ATTACK_COUNT, 512) {
        let (_, caller) = origin(ctx);
        diag::note(format!(
            "HITSTOP ATTACK_RESULT tick={} caller={caller:?} boid={boid:#x} kind={kind} victim={victim:#x} motion={motion:#x} collision={collision_kind} id={id} part={part} data={data:#x} before={before} after={} applied={}",
            tick(), ctx.registers[0].w(), target as u8
        ));
    }
}

// Damage path: x19 is receiver BOMA, w1 is the final StopModule frame argument,
// x8 is the native virtual setter. Observe before MOV w2, #1 and BLR x8.
#[skyline::hook(offset = 0x4048a4, inline)]
unsafe fn receiver_set(ctx: &skyline::hooks::InlineCtx) {
    if !allow(&RECEIVER_COUNT, 512) {
        return;
    }
    let boma = ctx.registers[19].x();
    let frames = ctx.registers[1].w() as i32;
    let setter = text_offset(ctx.registers[8].x() as usize);
    diag::note(format!(
        "HITSTOP RECEIVER_SET tick={} boma={boma:#x} frames={frames} setter={setter:?}", tick()
    ));
}

unsafe fn slot(boma: *mut BattleObjectModuleAccessor, module: usize, entry: usize) -> Option<usize> {
    let module = *((boma as usize + module) as *const usize);
    if module == 0 {
        return None;
    }
    let vtable = *(module as *const usize);
    if vtable == 0 {
        return None;
    }
    text_offset(*((vtable + entry) as *const usize))
}

// Called by the existing global fighter frame dispatcher; no additional frame hook.
pub fn sample(records: &[AgentRecord], after_win: bool) {
    if !ENABLED.load(Relaxed) {
        return;
    }
    if after_win {
        ARMED.store(false, Relaxed);
        return;
    }

    unsafe {
        let marth = *FIGHTER_KIND_MARTH;
        let mut fighters = Vec::new();
        for rec in records.iter().filter(|rec| rec.category == 0) {
            if !sv_battle_object::is_active(rec.boid) {
                continue;
            }
            let boma = sv_battle_object::module_accessor(rec.boid);
            if boma.is_null() || boma as u64 != rec.module_accessor_addr
                || (*boma).battle_object_id != rec.boid
            {
                continue;
            }
            fighters.push((rec, boma));
        }
        let armed = fighters.iter().any(|(rec, _)| rec.kind == marth);
        ARMED.store(armed, Relaxed);
        if !armed || SAMPLE_COUNT.load(Relaxed) >= SAMPLE_LIMIT {
            return;
        }
        if !REPORTED.swap(true, Relaxed) {
            for &(rec, boma) in &fighters {
                let stop_set = slot(boma, 0x90, 0xd0);
                let stop_get = slot(boma, 0x90, 0xc8);
                let attack_data = slot(boma, 0xa0, 0x1e8);
                let damage_calc = slot(boma, 0xa8, 0x278);
                let hit_mul = slot(boma, 0xb0, 0x1e0);
                diag::note(format!(
                    "HITSTOP VTABLE boid={:#x} kind={} boma={:#x} stop_set={stop_set:?} stop_get={stop_get:?} attack_data={attack_data:?} damage_calc={damage_calc:?} hit_mul={hit_mul:?}",
                    rec.boid, rec.kind, boma as usize
                ));
            }
        }

        let mut attacks = Vec::new();
        let mut states = Vec::new();
        for &(rec, boma) in &fighters {
            if rec.kind == marth {
                for id in 0..8 {
                    if AttackModule::is_attack(boma, id, false) {
                        let data = AttackModule::attack_data(boma, id, false);
                        if !data.is_null() {
                            attacks.push((rec, boma, id, data as usize));
                        }
                    }
                }
            }
            let frames = StopModule::get_hit_stop_real_frame(boma) as i32;
            let hit = StopModule::is_hit(boma) as u8;
            let damage = StopModule::is_damage(boma) as u8;
            states.push((rec, boma, frames, hit, damage));
        }
        if attacks.is_empty() && !states.iter().any(|s| s.2 > 0 || s.3 != 0 || s.4 != 0) {
            return;
        }
        for (rec, boma, id, data) in attacks {
            if !allow(&SAMPLE_COUNT, SAMPLE_LIMIT) {
                break;
            }
            let motion = MotionModule::motion_kind(boma);
            let mul = ((data + 0x3c) as *const f32).read_unaligned();
            diag::note(format!(
                "HITSTOP BOX tick={} boid={:#x} motion={motion:#x} id={id} data={data:#x} mul={mul:.4}",
                tick(), rec.boid
            ));
        }
        for (rec, boma, frames, hit, damage) in states {
            if !allow(&SAMPLE_COUNT, SAMPLE_LIMIT) {
                break;
            }
            let motion = MotionModule::motion_kind(boma);
            let frame = MotionModule::frame(boma);
            diag::note(format!(
                "HITSTOP STATE tick={} boid={:#x} kind={} boma={:#x} motion={motion:#x} frame={frame:.3} remaining={frames} hit={hit} damage={damage}",
                tick(), rec.boid, rec.kind, boma as usize
            ));
        }
    }
}

pub fn install() {
    if smash_utils::subsystem_disabled("hitstop_probe") {
        diag::note("HITSTOP probe disabled");
        return;
    }
    unsafe {
        let text = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
        let rodata = skyline::hooks::getRegionAddress(skyline::hooks::Region::Rodata) as usize;
        // Exact instructions checked in Ghidra on main 13.0.5; refuse unexpected bytes
        // (different build, patched instructions, or incompatible hook at a probe site).
        let sites = [
            (CALC_IN, [0x28, 0xb4, 0x41, 0x39, 0xa8, 0x01, 0x00, 0x34]),
            (CALC_OUT, [0xe0, 0x03, 0x15, 0x2a, 0xed, 0x33, 0x42, 0x6d]),
            (RECEIVER_SET, [0xe2, 0x03, 0x00, 0x32, 0x00, 0x01, 0x3f, 0xd6]),
            (ATTACK_RESULT, [0x60, 0x02, 0x00, 0xb9, 0xfd, 0x7b, 0x46, 0xa9]),
        ];
        for (offset, expected) in sites {
            let Some(addr) = text.checked_add(offset) else { return; };
            if text == 0 || addr.checked_add(expected.len()).map_or(true, |end| end > rodata)
                || std::slice::from_raw_parts(addr as *const u8, expected.len()) != expected.as_slice()
            {
                diag::note(format!("HITSTOP probe skipped: unexpected bytes at main+{offset:#x}"));
                skyline::println!("[SLight] HITSTOP probe skipped at main+{offset:#x}");
                return;
            }
        }
        TEXT.store(text, Relaxed);
        RODATA.store(rodata, Relaxed);
        skyline::install_hooks!(calc_in, calc_out, receiver_set, attack_result);
    }
    ENABLED.store(true, Relaxed);
    diag::note("HITSTOP probe installed (Marth F-tilt tipper experiment; caller/setter/vtable offsets in decimal)");
    skyline::println!("[SLight] HITSTOP probe installed");
}
