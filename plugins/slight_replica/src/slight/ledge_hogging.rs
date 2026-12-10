//! Prototype: refuse an occupied ledge without changing native cliff or lasso timers.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use smash::app::lua_bind::{GroundModule, StatusModule, WorkModule};
use smash::app::{sv_battle_object, BattleObjectModuleAccessor, GroundCliffCheckKind};
use smash::lib::lua_const::*;
use smash::phx::Vector2f;

const MARKER: &str = "sd:/slight/debug/ledgehog.txt";
static INSTALLED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static SAMPLES: AtomicU32 = AtomicU32::new(0);
static LAST: parking_lot::Mutex<Vec<(u32, &'static str, String)>> =
    parking_lot::Mutex::new(Vec::new());

fn note_changed(id: u32, event: &'static str, detail: String) {
    if SAMPLES.load(Ordering::Relaxed) >= 1024 { return; }
    let Some(mut last) = LAST.try_lock() else { return; };
    if let Some(record) = last.iter_mut().find(|r| r.0 == id && r.1 == event) {
        if record.2 == detail { return; }
        record.2 = detail.clone();
    } else {
        if last.len() >= 128 { return; }
        last.push((id, event, detail.clone()));
    }
    drop(last);
    if SAMPLES.fetch_add(1, Ordering::Relaxed) < 1024 {
        crate::slight::diag::note(format!("LEDGEHOG {event} object={id:#x} {detail}"));
    }
}

pub fn forget_match() {
    if let Some(mut last) = LAST.try_lock() { last.clear(); }
}

pub fn poll_sd() {
    if !INSTALLED.load(Ordering::Acquire) { return; }
    let enabled = std::path::Path::new(MARKER).exists();
    if ENABLED.swap(enabled, Ordering::AcqRel) != enabled {
        crate::slight::diag::note(format!("LEDGEHOG enabled={enabled}"));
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

#[derive(Clone, Copy, Debug)]
struct Owner {
    id: u32,
    status: i32,
    attach: bool,
    cliff: bool,
}

unsafe fn owner_for(boma: *mut BattleObjectModuleAccessor, cliff_id: u32) -> (Option<Owner>, bool) {
    if cliff_id == u32::MAX { return (None, false); }
    let Some(ids) = crate::slight::agents::try_fighter_ids() else { return (None, false); };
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
            return (Some(Owner { id: other, status, attach, cliff }), true);
        }
    }
    (None, true)
}

unsafe fn checked(
    boma: *mut BattleObjectModuleAccessor,
    path: &'static str,
    before: u32,
    native: u64,
    may_block: bool,
) -> u64 {
    let status = StatusModule::status_kind(boma);
    let allowed = native & 1 != 0;
    let special = special_tether_status(boma, status);
    // The usual transition checker runs frequently far from any ledge.
    if !allowed && !tether_status(status) && !special { return native; }
    let lasso_check = special && WorkModule::is_flag(boma, *FIGHTER_STATUS_AIR_LASSO_FLAG_CHECK);
    let kind = smash::app::utility::get_kind(&mut *boma);
    let target = GroundModule::get_cliff_id_uint32(boma);
    let (owner, scanned) = if allowed { owner_for(boma, target) } else { (None, false) };
    let enabled = ENABLED.load(Ordering::Acquire);
    let blocked = enabled && may_block && allowed && owner.is_some();
    let owner_text = owner.map(|o| format!("{:#x}/{:#x}/{}/{}", o.id, o.status, o.attach, o.cliff))
        .unwrap_or_else(|| "-".into());
    note_changed((*boma).battle_object_id, path, format!(
        "kind={kind} status={status:#x} special_tether={special} lasso_check={lasso_check} id_before={before:#x} id_after={target:#x} native={allowed} scanned={scanned} owner={owner_text} enabled={enabled} blocked={blocked} attach={} cliff={}",
        GroundModule::is_attach_cliff(boma), GroundModule::is_status_cliff(boma)
    ));
    if blocked { 0 } else { native }
}

#[skyline::hook(replace = GroundModule::can_entry_cliff)]
unsafe fn visionary_ledgehog_can_entry(boma: *mut BattleObjectModuleAccessor) -> u64 {
    if !in_scope(boma) { return original!()(boma); }
    let before = GroundModule::get_cliff_id_uint32(boma);
    let native = original!()(boma);
    let status = StatusModule::status_kind(boma);
    let special_check = special_tether_status(boma, status)
        && WorkModule::is_flag(boma, *FIGHTER_STATUS_AIR_LASSO_FLAG_CHECK);
    let may_block = !tether_status(status) && !special_check;
    checked(boma, "normal", before, native, may_block)
}

#[skyline::hook(replace = GroundModule::can_entry_cliff_same)]
unsafe fn visionary_ledgehog_can_entry_same(boma: *mut BattleObjectModuleAccessor, pos: *mut Vector2f) -> u64 {
    if !in_scope(boma) { return original!()(boma, pos); }
    let before = GroundModule::get_cliff_id_uint32(boma);
    let native = original!()(boma, pos);
    let may_block = StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_AIR_LASSO_HANG;
    checked(boma, "same", before, native, may_block)
}

#[skyline::hook(replace = GroundModule::can_entry_cliff_hang_data)]
unsafe fn visionary_ledgehog_hang_data(
    boma: *mut BattleObjectModuleAccessor, data: u32, kind: GroundCliffCheckKind,
) -> u64 {
    if !in_scope(boma) { return original!()(boma, data, kind); }
    let before = GroundModule::get_cliff_id_uint32(boma);
    let native = original!()(boma, data, kind);
    checked(boma, "hang_data", before, native, false)
}

/// Arbitrate status requests before the lasso's native rewind starts.
#[derive(Clone, Copy)]
pub enum TetherRequest {
    Native,
    Hold,
    Fall,
}

pub unsafe fn tether_request(
    boma: *mut BattleObjectModuleAccessor, target: i32, source: &'static str,
) -> TetherRequest {
    let capture = target == *FIGHTER_STATUS_KIND_CLIFF_CATCH_MOVE
        || target == *FIGHTER_STATUS_KIND_CLIFF_CATCH
        || target == *FIGHTER_STATUS_KIND_CLIFF_WAIT;
    let rewind = target == *FIGHTER_STATUS_KIND_AIR_LASSO_REWIND;
    let lasso_entry = target == *FIGHTER_STATUS_KIND_AIR_LASSO_REACH
        || target == *FIGHTER_STATUS_KIND_AIR_LASSO_HANG;
    if !(capture || rewind || lasso_entry) || !INSTALLED.load(Ordering::Acquire) || !in_scope(boma) {
        return TetherRequest::Native;
    }
    let status = StatusModule::status_kind(boma);
    let hang = status == *FIGHTER_STATUS_KIND_AIR_LASSO_HANG;
    let special = special_tether_status(boma, status);
    if (!tether_status(status) && !special) || (rewind && !hang && !special)
        || (lasso_entry && !special) {
        return TetherRequest::Native;
    }
    let cliff_id = GroundModule::get_cliff_id_uint32(boma);
    let (owner, scanned) = owner_for(boma, cliff_id);
    let timer = if hang {
        Some(WorkModule::get_int(boma, *FIGHTER_STATUS_AIR_LASSO_HANG_WORK_INT_FRAME))
    } else { None };
    let enabled = ENABLED.load(Ordering::Acquire);
    let decision = if enabled && owner.is_some() && !lasso_entry {
        if special {
            // A special may start the lasso, but must not take an occupied ledge
            // directly. Do not apply a HANG timer or force a FALL in a special.
            TetherRequest::Hold
        } else if timer.is_some_and(|frames| frames > 0) {
            TetherRequest::Hold
        } else {
            // At expiry, or if a late capture races with a new occupant, use the
            // normal FALL exit rather than entering a ledge state or resetting a timer.
            TetherRequest::Fall
        }
    } else {
        TetherRequest::Native
    };
    let label = match decision {
        TetherRequest::Native => "native",
        TetherRequest::Hold => "hold",
        TetherRequest::Fall => "fall",
    };
    let kind = smash::app::utility::get_kind(&mut *boma);
    note_changed((*boma).battle_object_id, source, format!(
        "kind={kind} status={status:#x} target={target:#x} special_tether={special} id={cliff_id:#x} scanned={scanned} owner={:?} timer_bucket={:?} enabled={enabled} action={label}",
        owner.map(|o| o.id), timer.map(|n| if n <= 0 { n } else { n.saturating_add(14) / 15 * 15 })
    ));
    decision
}

#[skyline::hook(replace = StatusModule::change_status_request)]
unsafe fn visionary_ledgehog_native_request(
    boma: *mut BattleObjectModuleAccessor, status: i32, clear_buffer: bool,
) -> u64 {
    match tether_request(boma, status, "request_native") {
        TetherRequest::Native => original!()(boma, status, clear_buffer),
        TetherRequest::Hold => 0,
        TetherRequest::Fall => original!()(boma, *FIGHTER_STATUS_KIND_FALL, false),
    }
}

pub unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if !INSTALLED.load(Ordering::Acquire) || !in_scope(boma) { return; }
    let status = StatusModule::status_kind(boma);
    let prev = StatusModule::prev_status_kind(boma, 0);
    if !ledge_status(status) && !tether_status(status) && status != *FIGHTER_STATUS_KIND_CLIFF_ROBBED
        && !ledge_status(prev) && !tether_status(prev) && prev != *FIGHTER_STATUS_KIND_CLIFF_ROBBED
        && !special_tether_status(boma, status) && !special_tether_status(boma, prev) {
        return;
    }
    let timer = if status == *FIGHTER_STATUS_KIND_AIR_LASSO_HANG {
        Some(WorkModule::get_int(boma, *FIGHTER_STATUS_AIR_LASSO_HANG_WORK_INT_FRAME))
    } else { None };
    let special = special_tether_status(boma, status);
    let lasso_check = special && WorkModule::is_flag(boma, *FIGHTER_STATUS_AIR_LASSO_FLAG_CHECK);
    // Report status/attachment changes and coarse timer progress, not every frame.
    note_changed((*boma).battle_object_id, "state", format!(
        "kind={} status={status:#x} prev={prev:#x} special_tether={special} lasso_check={lasso_check} situation={} id={:#x} attach={} cliff={} hang_timer_bucket={:?} enabled={}",
        smash::app::utility::get_kind(&mut *boma), StatusModule::situation_kind(boma),
        GroundModule::get_cliff_id_uint32(boma), GroundModule::is_attach_cliff(boma),
        GroundModule::is_status_cliff(boma), timer.map(|n| if n <= 0 { n } else { n.saturating_add(14) / 15 * 15 }),
        ENABLED.load(Ordering::Acquire)
    ));
}

pub fn install() {
    if !crate::slight::ver::is_13_0_5() || crate::slight::smash_utils::subsystem_disabled("ledgehog") {
        return;
    }
    skyline::install_hooks!(visionary_ledgehog_can_entry, visionary_ledgehog_can_entry_same, visionary_ledgehog_hang_data, visionary_ledgehog_native_request);
    INSTALLED.store(true, Ordering::Release);
    poll_sd();
    crate::slight::diag::note(format!("LEDGEHOG installed scope=all_fighters enabled={}", ENABLED.load(Ordering::Acquire)));
}
