//! Edge cancel and experimental early actionability for wavedashes.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use smash::app::lua_bind::{CancelModule, GroundModule, MotionModule, StatusModule, StopModule, WorkModule};
use smash::app::{BattleObjectModuleAccessor, GroundCliffCheckKind, SituationKind};
use smash::lib::lua_const::*;

static DIAG_SAMPLES: AtomicU32 = AtomicU32::new(0);
static REPORTED_APPLIED: AtomicBool = AtomicBool::new(false);
static REPORTED_SKIPPED: AtomicBool = AtomicBool::new(false);
static REPORTED_INIT: AtomicBool = AtomicBool::new(false);
static REPORTED_WALK: AtomicBool = AtomicBool::new(false);
static REPORTED_INIT_SKIPPED: AtomicBool = AtomicBool::new(false);
const MAX_DODGE_FRAMES: i32 = 14;
const LANDING_TICKS: u32 = 6;
static PENDING: parking_lot::Mutex<Vec<(usize, u32, bool)>> = parking_lot::Mutex::new(Vec::new());

struct LandingCancel {
    address: usize,
    id: u32,
    ticks: u32,
    reported: bool,
    early_cancel: bool,
}
static ACTIVE: parking_lot::Mutex<Vec<LandingCancel>> = parking_lot::Mutex::new(Vec::new());

unsafe fn is_dodge(status: i32) -> bool {
    status == *FIGHTER_STATUS_KIND_ESCAPE_AIR || status == *FIGHTER_STATUS_KIND_ESCAPE_AIR_SLIDE
}

#[skyline::hook(replace = smash::app::lua_bind::WorkModule::on_flag)]
unsafe fn visionary_wavedash_landing_flag(boma: *mut BattleObjectModuleAccessor, flag: i32) {
    original!()(boma, flag);
    if flag != *FIGHTER_INSTANCE_WORK_ID_FLAG_ENABLE_LANDING_CLIFF_STOP
        || boma.is_null()
        || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
    {
        return;
    }

    let status = StatusModule::status_kind(boma);
    let next = StatusModule::status_kind_next(boma);
    let prev = StatusModule::prev_status_kind(boma, 0);
    let situation = StatusModule::situation_kind(boma);
    let slide = is_dodge(status) && WorkModule::is_flag(boma, *FIGHTER_STATUS_ESCAPE_AIR_FLAG_SLIDE);
    let motion = MotionModule::motion_kind(boma);
    let landing = (is_dodge(status) && next == *FIGHTER_STATUS_KIND_LANDING)
        || (status == *FIGHTER_STATUS_KIND_LANDING && is_dodge(prev));
    let directional = slide || motion == smash::hash40("escape_air_slide");
    let apply = landing && directional && situation == *SITUATION_KIND_GROUND;

    // Read dodge-local work only before the landing resets it.
    let mut eligible = false;
    if landing && is_dodge(status) && situation == *SITUATION_KIND_GROUND {
        let frame = WorkModule::get_int(boma, *FIGHTER_STATUS_ESCAPE_WORK_INT_FRAME);
        let downward = slide && WorkModule::get_float(boma, *FIGHTER_STATUS_ESCAPE_AIR_SLIDE_WORK_FLOAT_DIR_Y) < 0.0;
        eligible = apply && downward && (1..=MAX_DODGE_FRAMES).contains(&frame);
        let sample = DIAG_SAMPLES.fetch_add(1, Ordering::Relaxed);
        if sample < 256 {
            let motion_frame = MotionModule::frame(boma);
            let lag = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_LANDING_FRAME);
            let (slide_frame, dir_x, dir_y) = if directional {
                (
                    Some(WorkModule::get_int(boma, *FIGHTER_STATUS_ESCAPE_AIR_SLIDE_WORK_INT_SLIDE_FRAME)),
                    Some(WorkModule::get_float(boma, *FIGHTER_STATUS_ESCAPE_AIR_SLIDE_WORK_FLOAT_DIR_X)),
                    Some(WorkModule::get_float(boma, *FIGHTER_STATUS_ESCAPE_AIR_SLIDE_WORK_FLOAT_DIR_Y)),
                )
            } else {
                (None, None, None)
            };
            let kind = smash::app::utility::get_kind(&mut *boma);
            let object = (*boma).battle_object_id;
            crate::slight::diag::note(format!(
                "WAVEDASH_SAMPLE n={} fighter={kind} object={object:#x} directional={directional} eligible={eligible} frame={frame} slide_frame={slide_frame:?} motion_frame={motion_frame:.2} dir_x={dir_x:?} dir_y={dir_y:?} landing_lag={lag:.2}",
                sample + 1
            ));
        }
    }

    {
        let mut pending = PENDING.lock();
        pending.retain(|&(address, _, _)| address != boma as usize);
        if apply {
            pending.push((boma as usize, (*boma).battle_object_id, eligible));
        }
    }

    if apply {
        // Prevent the late landing init from restoring the cliff-stop correction.
        WorkModule::off_flag(boma, flag);
    }

    if is_dodge(status) || is_dodge(prev) || directional {
        let reported = if apply { &REPORTED_APPLIED } else { &REPORTED_SKIPPED };
        if !reported.swap(true, Ordering::Relaxed) {
            crate::slight::diag::note(format!(
                "WAVEDASH_EDGE applied={apply} status={status:#x} prev={prev:#x} next={next:#x} situation={situation:#x} slide={slide} motion={motion:#x}"
            ));
        }
    }
}

#[skyline::hook(replace = smash::app::lua_bind::StatusModule::init_settings)]
unsafe fn visionary_wavedash_landing_init(
    boma: *mut BattleObjectModuleAccessor,
    situation: SituationKind,
    kinetic: i32,
    ground_correct: u32,
    cliff_check: GroundCliffCheckKind,
    jostle: bool,
    keep_flag: i32,
    keep_int: i32,
    keep_float: i32,
    succeeds_bits: i32,
) -> u64 {
    let pending = if boma.is_null() {
        None
    } else {
        let id = (*boma).battle_object_id;
        // Every new status init invalidates the previous landing, even a new LANDING.
        ACTIVE.lock().retain(|entry| entry.address != boma as usize);
        let mut entries = PENDING.lock();
        entries.iter().position(|&(address, _, _)| address == boma as usize)
            .map(|index| entries.swap_remove(index))
            .filter(|&(_, object, _)| object == id)
    };
    let Some((_, _, eligible)) = pending else {
        return original!()(boma, situation, kinetic, ground_correct, cliff_check, jostle,
            keep_flag, keep_int, keep_float, succeeds_bits);
    };

    // Consume the marker once, and only for the landing reached from the recorded dodge.
    let status = StatusModule::status_kind(boma);
    let prev = StatusModule::prev_status_kind(boma, 0);
    let next = StatusModule::status_kind_next(boma);
    let interrupt = StatusModule::status_kind_interrupt(boma) as i32;
    let apply = situation.0 == *SITUATION_KIND_GROUND
        && ((status == *FIGHTER_STATUS_KIND_LANDING && is_dodge(prev))
            || (is_dodge(status) && next == *FIGHTER_STATUS_KIND_LANDING)
            || ((is_dodge(status) || is_dodge(prev))
                && interrupt == *FIGHTER_STATUS_KIND_LANDING));
    let correction = if apply { *GROUND_CORRECT_KIND_GROUND as u32 } else { ground_correct };
    let result = original!()(boma, situation, kinetic, correction, cliff_check, jostle,
        keep_flag, keep_int, keep_float, succeeds_bits);
    if apply && eligible {
        let mut active = ACTIVE.lock();
        if active.len() < 32 {
            active.push(LandingCancel {
                address: boma as usize,
                id: (*boma).battle_object_id,
                ticks: 0,
                reported: false,
                early_cancel: false,
            });
        }
    }
    let reported = if apply { &REPORTED_INIT } else { &REPORTED_INIT_SKIPPED };
    if !reported.swap(true, Ordering::Relaxed) {
        let actual = GroundModule::get_correct(boma);
        crate::slight::diag::note(format!(
            "WAVEDASH_EDGE_INIT applied={apply} status={status:#x} prev={prev:#x} next={next:#x} interrupt={interrupt:#x} situation={:#x} correction={ground_correct:#x}->{correction:#x} actual={actual:#x}",
            situation.0
        ));
    }
    result
}

pub unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if boma.is_null() { return; }
    let id = (*boma).battle_object_id;
    let address = boma as usize;
    let Some(mut active) = ACTIVE.try_lock() else { return; };
    let Some(index) = active.iter().position(|entry| entry.address == address || entry.id == id) else {
        return;
    };
    if active[index].id != id || active[index].address != address
        || StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_LANDING
        || !is_dodge(StatusModule::prev_status_kind(boma, 0))
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND
    {
        active.swap_remove(index);
        return;
    }
    if StopModule::is_stop(boma) || StatusModule::is_changing(boma)
        || StatusModule::status_kind_que_from_script(boma) as i32 != *FIGHTER_STATUS_KIND_NONE
    {
        return;
    }
    let entry = &mut active[index];
    if entry.early_cancel { return; }
    entry.ticks = entry.ticks.saturating_add(1);
    if entry.ticks < LANDING_TICKS { return; }
    let ticks = entry.ticks;
    let report = !entry.reported;
    entry.reported = true;
    drop(active);

    // Let the native landing loop reopen its own ground transition groups.
    // No status is forced and no input or transition-forbid check is bypassed.
    let before = CancelModule::is_enable_cancel(boma);
    if !before {
        CancelModule::enable_cancel(boma);
    }
    let enabled = CancelModule::is_enable_cancel(boma);
    if report {
        crate::slight::diag::note(format!(
            "WAVEDASH_CANCEL object={id:#x} ticks={ticks} motion_frame={:.2} before={before} enabled={enabled}",
            MotionModule::frame(boma)
        ));
    }
    if enabled {
        let mut active = ACTIVE.lock();
        if let Some(index) = active.iter().position(|entry| entry.address == address && entry.id == id) {
            if before {
                // Vanilla already unlocked the landing; leave walking unchanged.
                active.swap_remove(index);
            } else {
                // Keep the marker until the landing ends so only WALK is excluded.
                active[index].early_cancel = true;
            }
        }
    }
}

pub unsafe fn walk_blocked(boma: *mut BattleObjectModuleAccessor, term: i32) -> bool {
    if term != *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_WALK || boma.is_null() {
        return false;
    }
    let address = boma as usize;
    let id = (*boma).battle_object_id;
    let early = ACTIVE.try_lock().is_some_and(|active| {
        active.iter().any(|entry| entry.address == address && entry.id == id && entry.early_cancel)
    });
    if !early {
        return false;
    }
    let blocked = StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_LANDING
        && is_dodge(StatusModule::prev_status_kind(boma, 0))
        && StatusModule::situation_kind(boma) == *SITUATION_KIND_GROUND
        && !MotionModule::is_end(boma);
    if blocked && !REPORTED_WALK.swap(true, Ordering::Relaxed) {
        crate::slight::diag::note("WAVEDASH_WALK blocked=true");
    }
    blocked
}

pub fn install() {
    if crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("wavedash_edge")
    {
        skyline::install_hooks!(visionary_wavedash_landing_flag, visionary_wavedash_landing_init);
    }
}
