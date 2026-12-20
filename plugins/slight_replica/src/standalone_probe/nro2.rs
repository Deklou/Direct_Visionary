//! Campaign 2: two controlled ATTACK fixtures, never enabled by normal exports.
use super::{decode, RULES_JSON};
use crate::slight::{diag, hitbox_viewer};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static READY: AtomicBool = AtomicBool::new(false);
static JOINED: AtomicBool = AtomicBool::new(false);
static EVENTS: AtomicUsize = AtomicUsize::new(0);

fn token() -> usize {
    std::ptr::addr_of!(READY) as usize
}

pub(crate) fn log(message: String) {
    let line = format!("NRO2 module={:#x} {message}", token());
    diag::note(line);
}

pub(crate) fn trace(motion: u64) -> bool {
    matches!(motion, 41277334910 | 46371980006)
        && EVENTS.fetch_add(1, Ordering::Relaxed) < 48
}

// Validate both sides of the ABI. Never append arbitrary or overlapping snapshots.
fn fixture(raw: &str) -> Option<usize> {
    let json: serde_json::Value = serde_json::from_str(raw).ok()?;
    let rules = json["hitbox_rules_scoped"].as_array()?;
    let (kind, motion, damage) = match rules.len() {
        4 => (21, 41277334910u64, 20.0),
        3 => (18, 46371980006u64, 30.0),
        _ => return None,
    };
    let expected: Vec<_> = (0..rules.len()).map(|id| serde_json::json!({
        "fighter_kind": kind, "motion": motion, "hitbox_id": id,
        "costume_slots": [0,1,2,3,4,5,6,7], "suppress": false,
        "overrides": {"damage": damage}
    })).collect();
    let valid = json == serde_json::json!({
        "format_version": 1, "game_version": "13.0.5",
        "hitbox_rules_scoped": expected, "cancel_rules_scoped": [],
        "spawn_rules_scoped": [], "recovery_rules_scoped": []
    });
    valid.then_some(rules.len())
}

type Register = unsafe extern "C" fn(*const u8, usize) -> usize;

#[cfg(feature = "nro2-share")]
#[no_mangle]
pub unsafe extern "C" fn visionary_nro2_register_v1(data: *const u8, len: usize) -> usize {
    if data.is_null() && len == 0 {
        return token();
    }
    if data.is_null() || len == 0 || len > 8192 || !READY.load(Ordering::Acquire) {
        return 0;
    }
    // The calling probe supplies its static UTF-8 bytes for this synchronous call.
    let Ok(raw) = std::str::from_utf8(std::slice::from_raw_parts(data, len)) else { return 0 };
    let (Some(a), Some(b)) = (fixture(RULES_JSON), fixture(raw)) else { return 0 };
    if a == b { return 0; }
    let (Ok(mut base), Ok(extra)) = (decode(RULES_JSON), decode(raw)) else { return 0 };
    if JOINED.swap(true, Ordering::AcqRel) { return 0; }
    base.hitbox_rules_scoped.extend(extra.hitbox_rules_scoped);
    hitbox_viewer::set_rules(base.hitbox_rules_scoped);
    log(format!("accepted own={a} peer={b} total=7"));
    token()
}

fn status(count: usize, message: String) {
    let line = format!("NRO2 local={:#x} rules={count} {message}", token());
    skyline::println!("{}", line);
    let _ = std::fs::write(format!("sd:/slight/nro2_{count}.txt"), line);
}

pub(crate) fn install_here() -> bool {
    let Some(count) = fixture(RULES_JSON) else {
        skyline::println!("[NRO2] unsupported fixture");
        return false;
    };
    if !cfg!(feature = "nro2-share") {
        diag::start_session();
        log(format!("trace rules={count} payload={:p}", RULES_JSON.as_ptr()));
        return true;
    }
    let mut address = 0usize;
    let rc = unsafe {
        skyline::nn::ro::LookupSymbol(&mut address, b"visionary_nro2_register_v1\0".as_ptr().cast())
    };
    if rc != 0 || address == 0 {
        status(count, format!("lookup failed rc={rc:?}"));
        return false;
    }
    let register: Register = unsafe { std::mem::transmute(address) };
    let owner = unsafe { register(std::ptr::null(), 0) };
    status(count, format!("register={address:#x} owner={owner:#x}"));
    if owner == token() {
        diag::start_session();
        log(format!("owner rules={count} endpoint={address:#x} payload={:p}", RULES_JSON.as_ptr()));
        return true;
    }
    if owner != 0 {
        let result = unsafe { register(RULES_JSON.as_ptr(), RULES_JSON.len()) };
        status(count, format!("register={address:#x} owner={owner:#x} accepted={}", result == owner));
    }
    // Never install a second set of hooks as fallback after a rejected join.
    false
}

pub(crate) fn ready() {
    READY.store(true, Ordering::Release);
}
