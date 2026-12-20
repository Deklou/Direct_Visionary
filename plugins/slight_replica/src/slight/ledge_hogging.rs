//! Refuse an occupied ledge without changing native cliff or lasso timers.
use std::sync::atomic::{AtomicBool, Ordering};

use smash::app::lua_bind::{GroundModule, StatusModule, WorkModule};
use smash::app::{sv_battle_object, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::phx::Vector2f;

#[path = "ledge_tether.rs"]
mod tether;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn supported() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

pub fn set_enabled(enabled: bool) {
    let enabled = enabled && supported();
    if ENABLED.swap(enabled, Ordering::AcqRel) != enabled {
        if !enabled { tether::clear_commitments(); }
        crate::slight::diag::note(format!("LEDGE_HOG enabled={enabled} tether=scoped-v2"));
    }
}

unsafe fn in_scope(boma: *mut BattleObjectModuleAccessor) -> bool {
    if boma.is_null() || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
        return false;
    }
    let id = (*boma).battle_object_id;
    if sv_battle_object::is_null(id) || !sv_battle_object::is_active(id)
        || sv_battle_object::module_accessor(id) != boma {
        return false;
    }
    true
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if ENABLED.load(Ordering::Acquire) && !boma.is_null()
        && tether::supported(boma) && in_scope(boma) {
        tether::tick(boma);
    }
}

unsafe fn tether_status(status: i32) -> bool {
    status >= *FIGHTER_STATUS_KIND_AIR_LASSO && status <= *FIGHTER_STATUS_KIND_AIR_LASSO_LANDING
}

// The lasso check flag shares a status-local slot with unrelated specials.
// Only interpret it as a lasso flag in known tether recovery statuses.
unsafe fn special_tether_status(boma: *mut BattleObjectModuleAccessor, status: i32) -> bool {
    let kind = smash::app::utility::get_kind(&mut *boma);
    if status == *FIGHTER_STATUS_KIND_SPECIAL_HI {
        kind == *FIGHTER_KIND_JACK || kind == *FIGHTER_KIND_MASTER
            || kind == *FIGHTER_KIND_PFUSHIGISOU || kind == *FIGHTER_KIND_TANTAN
    } else if status == *FIGHTER_STATUS_KIND_SPECIAL_S {
        kind == *FIGHTER_KIND_SZEROSUIT || kind == *FIGHTER_KIND_SHIZUE
    } else {
        kind == *FIGHTER_KIND_TANTAN && status == *FIGHTER_TANTAN_STATUS_KIND_SPECIAL_HI_AIR
    }
}

unsafe fn ledge_status(status: i32) -> bool {
    status >= *FIGHTER_STATUS_KIND_CLIFF_CATCH_MOVE && status <= *FIGHTER_STATUS_KIND_CLIFF_JUMP3
}

unsafe fn occupant_for(boma: *mut BattleObjectModuleAccessor, cliff_id: u32) -> Option<*mut BattleObjectModuleAccessor> {
    if cliff_id == u32::MAX { return None; }
    let ids = crate::slight::agents::try_fighter_ids()?;
    let id = (*boma).battle_object_id;
    let entry = sv_battle_object::entry_id(id);
    for other in ids {
        if other == id || sv_battle_object::is_null(other) || !sv_battle_object::is_active(other)
            || sv_battle_object::category(other) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
            continue;
        }
        let other_entry = sv_battle_object::entry_id(other);
        if entry >= 0 && other_entry == entry { continue; }
        let ptr = sv_battle_object::module_accessor(other);
        if ptr.is_null() || ptr == boma || (*ptr).battle_object_id != other { continue; }
        let status = StatusModule::status_kind(ptr);
        if !ledge_status(status) { continue; }
        let attach = GroundModule::is_attach_cliff(ptr);
        let cliff = GroundModule::is_status_cliff(ptr);
        let hanging = status <= *FIGHTER_STATUS_KIND_CLIFF_WAIT;
        if !(attach || (hanging && cliff)) { continue; }
        if GroundModule::get_cliff_id_uint32(ptr) == cliff_id {
            return Some(ptr);
        }
    }
    None
}

unsafe fn owner_for(boma: *mut BattleObjectModuleAccessor, cliff_id: u32) -> bool {
    occupant_for(boma, cliff_id).is_some()
}

#[skyline::hook(replace = GroundModule::can_entry_cliff)]
unsafe fn visionary_ledgehog_can_entry(boma: *mut BattleObjectModuleAccessor) -> u64 {
    let native = original!()(boma);
    if native & 1 == 0 || !ENABLED.load(Ordering::Acquire) || !in_scope(boma) {
        return native;
    }
    let status = StatusModule::status_kind(boma);
    // Let Byleth's Up B keep searching for a wall or opponent when the ledge is occupied.
    let allow_occupied_search = special_tether_status(boma, status)
        && smash::app::utility::get_kind(&mut *boma) != *FIGHTER_KIND_MASTER
        && WorkModule::is_flag(boma, *FIGHTER_STATUS_AIR_LASSO_FLAG_CHECK);
    if tether_status(status) { return native; }
    if allow_occupied_search {
        if tether::supported(boma) {
            if let Some(owner) = occupant_for(boma, GroundModule::get_cliff_id_uint32(boma)) {
                if tether::should_attack(boma, owner) { return 0; }
            }
        }
        return native;
    }
    if owner_for(boma, GroundModule::get_cliff_id_uint32(boma)) {
        #[cfg(feature = "standalone-runtime")]
        {
            static REPORTED: AtomicBool = AtomicBool::new(false);
            if !REPORTED.swap(true, Ordering::Relaxed) {
                crate::slight::diag::note("LEDGE_HOG denied occupied ledge");
            }
        }
        return 0;
    }
    native
}

#[skyline::hook(replace = GroundModule::can_entry_cliff_same)]
unsafe fn visionary_ledgehog_can_entry_same(boma: *mut BattleObjectModuleAccessor, pos: *mut Vector2f) -> u64 {
    let native = original!()(boma, pos);
    if native & 1 != 0 && ENABLED.load(Ordering::Acquire) && in_scope(boma)
        && StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_AIR_LASSO_HANG
        && owner_for(boma, GroundModule::get_cliff_id_uint32(boma)) {
        return 0;
    }
    native
}

/// Arbitrate status requests before the lasso's native rewind starts.
#[derive(Clone, Copy)]
pub enum TetherRequest {
    Native,
    Hold,
    Fall,
}

pub unsafe fn tether_request(
    boma: *mut BattleObjectModuleAccessor, target: i32,
) -> TetherRequest {
    if !ENABLED.load(Ordering::Acquire) { return TetherRequest::Native; }
    let capture = target == *FIGHTER_STATUS_KIND_CLIFF_CATCH_MOVE
        || target == *FIGHTER_STATUS_KIND_CLIFF_CATCH
        || target == *FIGHTER_STATUS_KIND_CLIFF_WAIT;
    let rewind = target == *FIGHTER_STATUS_KIND_AIR_LASSO_REWIND;
    if !(capture || rewind) || !in_scope(boma) {
        return TetherRequest::Native;
    }
    let status = StatusModule::status_kind(boma);
    let hang = status == *FIGHTER_STATUS_KIND_AIR_LASSO_HANG;
    let special = special_tether_status(boma, status);
    if (!tether_status(status) && !special) || (rewind && !hang && !special) {
        return TetherRequest::Native;
    }
    if !owner_for(boma, GroundModule::get_cliff_id_uint32(boma)) {
        return TetherRequest::Native;
    }
    if special {
        // A special may start the lasso, but must not take an occupied ledge directly.
        return TetherRequest::Hold;
    }
    if hang && WorkModule::get_int(boma, *FIGHTER_STATUS_AIR_LASSO_HANG_WORK_INT_FRAME) > 0 {
        TetherRequest::Hold
    } else {
        // At expiry or a late capture race, use the normal FALL exit.
        TetherRequest::Fall
    }
}

#[skyline::hook(replace = StatusModule::change_status_request)]
unsafe fn visionary_ledgehog_native_request(
    boma: *mut BattleObjectModuleAccessor, status: i32, clear_buffer: bool,
) -> u64 {
    match tether_request(boma, status) {
        TetherRequest::Native => original!()(boma, status, clear_buffer),
        TetherRequest::Hold => 0,
        TetherRequest::Fall => original!()(boma, *FIGHTER_STATUS_KIND_FALL, false),
    }
}

pub fn install() {
    if !crate::slight::ver::is_13_0_5() || crate::slight::smash_utils::subsystem_disabled("ledgehog") {
        return;
    }
    skyline::install_hooks!(visionary_ledgehog_can_entry, visionary_ledgehog_can_entry_same, visionary_ledgehog_native_request);
    INSTALLED.store(true, Ordering::Release);
}

