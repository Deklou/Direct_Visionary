//! Independent attacker hitlag on direct fighter collisions (main 13.0.5).
use super::{rule_target, HitboxRule, CAT_ATTACKER_HITLAG, RULES};
use parking_lot::Mutex;
use smash::app::{lua_bind::{AttackModule, MotionModule}, sv_battle_object, BattleObjectModuleAccessor};
use std::collections::HashMap;
use std::sync::{LazyLock, atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::{Acquire, Release, Relaxed}}};

const CALLER: usize = 0x406fd8;
const CALC_IN: usize = 0x4067c8;
const CALC_OUT: usize = 0x4067e0;
const RECEIVER_SET: usize = 0x4048a4;
// The complete calculator reads only offsets <= 0xdc. Native AttackData slots are 0x130 apart.
const COPY_WORDS: usize = 0xe0 / 8;
static HAVE_RULES: AtomicBool = AtomicBool::new(false);
static TEXT: AtomicUsize = AtomicUsize::new(0);
static REPORTS: AtomicU32 = AtomicU32::new(0);
static LAST_RULES: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));

struct Pending {
    data: Box<[u64; COPY_WORDS]>,
    boid: u32,
    victim: u32,
    id: u8,
    motion: u64,
    frame: f32,
    previous: f32,
    multiplier: f32,
}
static PENDING: LazyLock<Mutex<HashMap<usize, Pending>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn note_rules(rules: &[HitboxRule]) {
    HAVE_RULES.store(rules.iter().any(|r| r.category == CAT_ATTACKER_HITLAG), Release);
    let summary = rules.iter().filter(|r| r.category == CAT_ATTACKER_HITLAG)
        .map(|r| format!("kind={:?} slots={:?} motion={:#x} id={:?} frames={:?}..{:?} mul={:?}",
            r.fighter_kind, r.costume_slots, r.motion, r.hitbox_id, r.frame_start, r.frame_end,
            r.overrides.as_ref().and_then(|o| o.atk_mod_value)))
        .collect::<Vec<_>>().join("; ");
    let mut last = LAST_RULES.lock();
    if *last != summary {
        REPORTS.store(0, Relaxed);
        crate::slight::diag::note(format!("HITLAG RULES {summary}"));
        *last = summary;
    }
}

fn report(message: impl FnOnce() -> String) {
    if REPORTS.fetch_add(1, Relaxed) < 256 {
        crate::slight::diag::note(message());
    }
}

fn multiplier_for(target: super::RuntimeTarget, motion: u64, id: u8, frame: f32) -> Option<f32> {
    let rules = RULES.try_lock()?;
    let same_move = |r: &&HitboxRule| {
        r.category == CAT_ATTACKER_HITLAG && r.motion == motion
            && target.matches(r.fighter_kind, r.costume_slots.as_deref())
    };
    let mut matching = rules.iter().filter(same_move).filter(|r| {
        r.hitbox_id == Some(id as u64) && r.inject.is_none()
            && r.frame_start.is_some_and(|start| frame >= start)
            && r.frame_end.is_some_and(|end| frame < end)
    });
    let Some(rule) = matching.next() else {
        if rules.iter().any(|r| same_move(&r)) {
            report(|| format!("HITLAG MISS kind={} costume={} motion={motion:#x} id={id} frame={frame:.3}",
                target.fighter_kind, target.costume));
        }
        return None;
    };
    if matching.next().is_some() || rule.suppress { return None; }
    rule.overrides.as_ref()?.atk_mod_value.filter(|v| v.is_finite() && (0.0..=5.0).contains(v))
}

// The saved LR identifies the precise fighter attacker call. x23/x24/x22 are
// still the caller's BOMA/live AttackData/event at the calculator entry.
#[skyline::hook(offset = 0x4067c8, inline)]
unsafe fn calc_in(ctx: &mut skyline::hooks::InlineCtx) {
    if !HAVE_RULES.load(Acquire) { return; }
    let fp = ctx.registers[29].x() as usize;
    let lr = *((fp + 8) as *const usize);
    if lr != TEXT.load(Relaxed) + CALLER + 4 { return; }
    let boma = ctx.registers[23].x() as *mut BattleObjectModuleAccessor;
    let data = ctx.registers[1].x() as usize;
    let event = ctx.registers[22].x() as usize;
    if boma.is_null() || data == 0 || data != ctx.registers[24].x() as usize || event == 0 { return; }
    let boid = (*boma).battle_object_id;
    if !sv_battle_object::is_active(boid) || sv_battle_object::module_accessor(boid) != boma { return; }
    let Some(target) = rule_target(boma) else { return; };
    let collision = *((event + 0x10) as *const usize);
    if collision == 0 || *((collision + 0x2f) as *const u8) != 1 { return; }
    let id = *((collision + 0x33) as *const u8);
    let part = *((collision + 0x35) as *const u8);
    let victim = ((collision + 0x24) as *const u32).read_unaligned();
    if id >= 8 || part != 0 || victim == boid
        || !sv_battle_object::is_active(victim) || sv_battle_object::category(victim) != 0
        || !AttackModule::is_attack(boma, id as i32, false)
        || AttackModule::attack_data(boma, id as i32, false) as usize != data
    { return; }
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    if !frame.is_finite() { return; }
    let Some(multiplier) = multiplier_for(target, motion, id, frame) else { return; };
    let previous = ((data + 0x3c) as *const f32).read_unaligned();
    if !previous.is_finite() { return; }
    if multiplier != 0.0 && previous == multiplier {
        report(|| format!("HITLAG MATCH native value unchanged kind={} motion={motion:#x} id={id} frame={frame:.3} mul={multiplier:.3}", target.fighter_kind));
        return;
    }
    // Preserve native disable_hitlag for nonzero overrides. Zero explicitly uses the
    // calculator's native early return. Never modify the live or defender AttackData.
    if *((data + 0x6d) as *const u8) != 0 { return; }
    let Some(mut pending) = PENDING.try_lock() else { return; };
    if pending.len() >= 64 || pending.contains_key(&fp) { return; }
    let mut copy = Box::new([0u64; COPY_WORDS]);
    std::ptr::copy_nonoverlapping(data as *const u8, copy.as_mut_ptr() as *mut u8, COPY_WORDS * 8);
    let ptr = copy.as_mut_ptr() as usize;
    ((ptr + 0x3c) as *mut f32).write_unaligned(multiplier);
    if multiplier == 0.0 { *((ptr + 0x6d) as *mut u8) = 1; }
    pending.insert(fp, Pending { data: copy, boid, victim, id, motion, frame, previous, multiplier });
    ctx.registers[1].set_x(ptr as u64);
}

// The common return has consumed all AttackData fields before this instruction.
#[skyline::hook(offset = 0x4067e0, inline)]
unsafe fn calc_out(ctx: &skyline::hooks::InlineCtx) {
    let fp = ctx.registers[29].x() as usize;
    let lr = *((fp + 8) as *const usize);
    if lr != TEXT.load(Relaxed) + CALLER + 4 { return; }
    let item = PENDING.lock().remove(&fp);
    if let Some(item) = item {
        let frames = ctx.registers[21].w();
        report(|| format!(
            "HITLAG ATTACKER boid={:#x} victim={:#x} motion={:#x} id={} frame={:.3} native={:.3} override={:.3} frames={}",
            item.boid, item.victim, item.motion, item.id, item.frame, item.previous, item.multiplier, frames
        ));
        drop(item.data);
    }
}

// Temporary bounded validation of the separate receiver setter.
#[skyline::hook(offset = 0x4048a4, inline)]
unsafe fn receiver_set(ctx: &skyline::hooks::InlineCtx) {
    if !HAVE_RULES.load(Acquire) { return; }
    report(|| format!("HITLAG RECEIVER boma={:#x} frames={}", ctx.registers[19].x(), ctx.registers[1].w()));
}

pub(super) fn install() {
    if crate::slight::smash_utils::subsystem_disabled("attacker_hitlag") { return; }
    unsafe {
        let text = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
        let rodata = skyline::hooks::getRegionAddress(skyline::hooks::Region::Rodata) as usize;
        let sites = [
            (CALLER, [0xf2, 0xfd, 0xff, 0x97, 0x60, 0x02, 0x00, 0xb9]),
            (CALC_IN, [0x28, 0xb4, 0x41, 0x39, 0xa8, 0x01, 0x00, 0x34]),
            (CALC_OUT, [0xe0, 0x03, 0x15, 0x2a, 0xed, 0x33, 0x42, 0x6d]),
            (RECEIVER_SET, [0xe2, 0x03, 0x00, 0x32, 0x00, 0x01, 0x3f, 0xd6]),
        ];
        for (offset, expected) in sites {
            let Some(addr) = text.checked_add(offset) else { return; };
            if text == 0 || addr.checked_add(expected.len()).map_or(true, |end| end > rodata)
                || std::slice::from_raw_parts(addr as *const u8, expected.len()) != expected.as_slice()
            {
                crate::slight::diag::note(format!("HITLAG hook skipped: unexpected bytes at main+{offset:#x}"));
                return;
            }
        }
        TEXT.store(text, Relaxed);
        skyline::install_hooks!(calc_in, calc_out, receiver_set);
    }
    crate::slight::diag::note("HITLAG scoped attacker hooks installed");
}
