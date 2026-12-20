//! Host for the two existing Share probes. Only native ATTACK damage is layered.
use super::{HbOverrides, HitboxRule, RuntimeTarget, LuaArg, select_attack_rule};
use crate::{nro2_fixture, rust_extender::net::simple_server, slight::diag};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

static READY: AtomicBool = AtomicBool::new(false);
static MARTH: OnceLock<Vec<HitboxRule>> = OnceLock::new();
static DOCTOR: OnceLock<Vec<HitboxRule>> = OnceLock::new();
static PUBLISHED: AtomicU64 = AtomicU64::new(0);
static LOGS: AtomicUsize = AtomicUsize::new(0);

fn token() -> usize {
    std::ptr::addr_of!(READY) as usize
}

pub(crate) fn is_host() -> bool {
    if !crate::slight::ver::is_13_0_5() || crate::slight::smash_utils::subsystem_disabled("hitbox") {
        skyline::println!("[NRO2] unsupported game or hitbox disabled");
        return false;
    }
    let mut address = 0usize;
    let rc = unsafe {
        skyline::nn::ro::LookupSymbol(&mut address, b"visionary_nro2_register_v1\0".as_ptr().cast())
    };
    if rc != 0 || address == 0 {
        skyline::println!("[NRO2] Live lookup failed");
        return false;
    }
    let register: unsafe extern "C" fn(*const u8, usize) -> usize =
        unsafe { std::mem::transmute(address) };
    let owner = unsafe { register(std::ptr::null(), 0) };
    if owner != token() {
        skyline::println!("[NRO2] Live is not the first owner");
        return false;
    }
    diag::note(format!("NRO2 Live owner={owner:#x} endpoint={address:#x}"));
    true
}

pub(crate) fn ready() {
    READY.store(true, Ordering::Release);
}

// Same synchronous ABI as #57 Share. No pointers retained across NROs.
#[no_mangle]
pub unsafe extern "C" fn visionary_nro2_register_v1(data: *const u8, len: usize) -> usize {
    if data.is_null() && len == 0 { return token(); }
    if data.is_null() || len == 0 || len > 8192 || !READY.load(Ordering::Acquire) {
        return 0;
    }
    let Ok(raw) = std::str::from_utf8(std::slice::from_raw_parts(data, len)) else { return 0 };
    let slot = match nro2_fixture::fixture(raw) {
        Some(4) => &MARTH,
        Some(3) => &DOCTOR,
        _ => return 0,
    };
    #[derive(serde::Deserialize)]
    struct Payload { hitbox_rules_scoped: Vec<HitboxRule> }
    let Ok(payload) = serde_json::from_str::<Payload>(raw) else { return 0 };
    let count = payload.hitbox_rules_scoped.len();
    if slot.set(payload.hitbox_rules_scoped).is_err() { return 0; }
    diag::note(format!("NRO2 Live accepted={count} total={}",
        MARTH.get().map_or(0, Vec::len) + DOCTOR.get().map_or(0, Vec::len)));
    token()
}

pub(super) fn registered() -> bool {
    MARTH.get().is_some() || DOCTOR.get().is_some()
}

fn session() -> u64 {
    if simple_server::has_client() { simple_server::client_id() } else { 0 }
}

pub(super) fn published() {
    PUBLISHED.store(session(), Ordering::Release);
}

pub(super) fn compose(
    target: RuntimeTarget, motion: u64, id: u64, frame: f32, args: &[LuaArg],
    live: Option<&HitboxRule>,
) -> Option<(bool, Option<HbOverrides>)> {
    let rules = match target.fighter_kind {
        21 => MARTH.get()?,
        18 => DOCTOR.get()?,
        _ => return None,
    };
    let base = select_attack_rule(rules, target, motion, id, frame, args, "ATTACK", false)?
        .overrides.as_ref()?.damage?;
    let cid = session();
    let published = PUBLISHED.load(Ordering::Acquire);
    let current = live.filter(|_| nro2_fixture::active(cid, published));
    if current.is_some_and(|rule| rule.suppress) { return Some((true, None)); }
    let mut overrides = current.and_then(|rule| rule.overrides.clone()).unwrap_or_default();
    let requested = overrides.damage;
    let applied = nro2_fixture::damage(base, requested, cid, published);
    overrides.damage = Some(applied);
    if id == 0 && LOGS.fetch_add(1, Ordering::Relaxed) < 96 {
        diag::note(format!("NRO2 Live kind={} session={cid} published={published} base={base} live={requested:?} applied={applied}", target.fighter_kind));
    }
    Some((false, Some(overrides)))
}
