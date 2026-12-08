//! Allow directional airdodge landings to slide off an edge.
use std::sync::atomic::{AtomicBool, Ordering};
use smash::app::lua_bind::{MotionModule, StatusModule, WorkModule};
use smash::app::BattleObjectModuleAccessor;
use smash::lib::lua_const::*;

static REPORTED_APPLIED: AtomicBool = AtomicBool::new(false);
static REPORTED_SKIPPED: AtomicBool = AtomicBool::new(false);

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
    let slide = WorkModule::is_flag(boma, *FIGHTER_STATUS_ESCAPE_AIR_FLAG_SLIDE);
    let motion = MotionModule::motion_kind(boma);
    let is_dodge = |kind| kind == *FIGHTER_STATUS_KIND_ESCAPE_AIR
        || kind == *FIGHTER_STATUS_KIND_ESCAPE_AIR_SLIDE;
    // The status accessor may already expose the destination during the native END callback.
    let landing = (is_dodge(status) && next == *FIGHTER_STATUS_KIND_LANDING)
        || (status == *FIGHTER_STATUS_KIND_LANDING && is_dodge(prev));
    let directional = (is_dodge(status) && slide)
        || motion == smash::hash40("escape_air_slide");
    let apply = landing && directional && situation == *SITUATION_KIND_GROUND;

    if apply {
        // common+0x23089c consumes this instance flag during landing init.
        // Leave the native ground correction and all kinetic parameters untouched.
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

pub fn install() {
    if crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("wavedash_edge")
    {
        skyline::install_hooks!(visionary_wavedash_landing_flag);
    }
}
