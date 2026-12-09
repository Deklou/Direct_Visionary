//! Edge cancel and experimental early actionability for wavedashes.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use smash::app::lua_bind::{CancelModule, FighterWorkModuleImpl, GroundModule, KineticEnergy, KineticEnergyNormal, KineticModule, MotionModule, PostureModule, StatusModule, StopModule, WorkModule};
use smash::app::{BattleObjectModuleAccessor, GroundCliffCheckKind, SituationKind};
use smash::lib::lua_const::*;
use smash::phx::{Vector2f, Vector3f};

static DIAG_SAMPLES: AtomicU32 = AtomicU32::new(0);
static REPORTED_APPLIED: AtomicBool = AtomicBool::new(false);
static REPORTED_SKIPPED: AtomicBool = AtomicBool::new(false);
static REPORTED_INIT: AtomicBool = AtomicBool::new(false);
static REPORTED_WALK: AtomicBool = AtomicBool::new(false);
static REPORTED_TURN: AtomicBool = AtomicBool::new(false);
static REPORTED_INIT_SKIPPED: AtomicBool = AtomicBool::new(false);
const MAX_DODGE_FRAMES: i32 = 14;
#[path = "wavedash_config.rs"]
mod config;
use config::{Settings, Snapshot};

static CONFIG: parking_lot::Mutex<Option<Snapshot>> = parking_lot::Mutex::new(None);
static CONFIG_ACTIVE: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub fn supported() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

pub fn receive(value: &serde_json::Value, client: Option<u64>) {
    if !supported() || client.is_none() || client != Some(crate::rust_extender::net::simple_server::client_id()) {
        return;
    }
    let Ok(snapshot) = serde_json::from_value::<Snapshot>(value.clone()) else { return; };
    if !snapshot.valid() { return; }
    let active = snapshot.active();
    *CONFIG.lock() = Some(snapshot);
    CONFIG_ACTIVE.store(active, Ordering::Release);
    crate::slight::diag::note(format!("WAVEDASH_CONFIG active={active}"));
}

unsafe fn settings_for(boma: *mut BattleObjectModuleAccessor) -> Settings {
    if !CONFIG_ACTIVE.load(Ordering::Acquire) || boma.is_null()
        || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
    {
        return Settings::default();
    }
    let kind = smash::app::utility::get_kind(&mut *boma);
    CONFIG.try_lock().and_then(|s| s.as_ref().map(|s| s.for_kind(kind))).unwrap_or_default()
}
static STALING_SAMPLES: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct DodgeParams {
    speed: f32,
    brake: f32,
    duration: f32,
}

#[derive(Clone, Copy)]
struct DodgeProfile {
    address: usize,
    id: u32,
    rate: f32,
    used_at_calc: f32,
    max_count: i32,
    fresh: DodgeParams,
    actual: DodgeParams,
}
static DODGE_PROFILES: parking_lot::Mutex<Vec<DodgeProfile>> = parking_lot::Mutex::new(Vec::new());

unsafe fn dodge_params(boma: *mut BattleObjectModuleAccessor) -> DodgeParams {
    // The native calculator writes these three runtime parameters.
    DodgeParams {
        speed: WorkModule::get_param_float(boma, 0x166ed053cc, 0),
        brake: WorkModule::get_param_float(boma, 0x163c0a9bdf, 0).abs(),
        duration: WorkModule::get_param_float(boma, 0x15f2c6719b, 0),
    }
}

// Read the fresh curve, then restore the exact native staled parameters.
// No dodge penalty counter, flags, or aerial velocity are changed here.
#[skyline::hook(replace = smash::app::lua_bind::FighterWorkModuleImpl::calc_escape_air_slide_param)]
unsafe fn visionary_wavedash_dodge_params(boma: *mut BattleObjectModuleAccessor, rate: f32) -> u64 {
    if !settings_for(boma).ignore_staling || boma.is_null()
        || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        || (!is_dodge(StatusModule::status_kind(boma))
            && !is_dodge(StatusModule::status_kind_interrupt(boma) as i32))
        || !WorkModule::is_flag(boma, *FIGHTER_STATUS_ESCAPE_AIR_FLAG_SLIDE)
        || !rate.is_finite() || !(0.0..=1.0).contains(&rate)
    {
        return original!()(boma, rate);
    }
    let used_at_calc = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_USED_ESCAPE_AIR);
    let max_count = WorkModule::get_param_int(boma, smash::hash40("common"), smash::hash40("escape_penalty_max_count"));
    let fresh = if rate > 0.0 {
        original!()(boma, 0.0);
        Some(dodge_params(boma))
    } else {
        None
    };
    let result = original!()(boma, rate);
    let actual = dodge_params(boma);
    let mut profiles = DODGE_PROFILES.lock();
    profiles.retain(|p| p.address != boma as usize);
    if profiles.len() < 32 {
        profiles.push(DodgeProfile {
            address: boma as usize, id: (*boma).battle_object_id, rate,
            used_at_calc, max_count,
            fresh: fresh.unwrap_or(actual), actual,
        });
    }
    result
}

fn valid_dodge_params(p: DodgeParams) -> bool {
    p.speed.is_finite() && p.speed > 0.0
        && p.brake.is_finite() && p.brake > 0.0
        && p.duration.is_finite() && p.duration > 0.0
}

// Remove only a confirmed single dodge contribution. A saturated input rate
// does not identify the previous count, so leave it untouched.
fn previous_air_dodge_count(rate: f32, max_count: i32, at_calc: f32, at_landing: f32) -> Option<f32> {
    if max_count <= 0 || !rate.is_finite() || !(0.0..1.0).contains(&rate)
        || !at_calc.is_finite() || !at_landing.is_finite()
    {
        return None;
    }
    let previous = rate * max_count as f32;
    let incremented = previous + 1.0;
    let near = |a: f32, b: f32| (a - b).abs() <= 0.001;
    if near(at_landing, incremented)
        && (near(at_calc, previous) || near(at_calc, incremented))
    {
        Some(previous)
    } else {
        None
    }
}

// Called after the native dodge end has multiplied horizontal speed, and
// before LANDING consumes it. Only correct a matching, unimpeded slide curve.
unsafe fn unstall_wavedash(boma: *mut BattleObjectModuleAccessor, frame: i32) {
    let id = (*boma).battle_object_id;
    let profile = {
        let mut profiles = DODGE_PROFILES.lock();
        profiles.iter().position(|p| p.address == boma as usize && p.id == id)
            .map(|index| profiles.swap_remove(index))
    };
    let report = STALING_SAMPLES.fetch_add(1, Ordering::Relaxed) < 256;
    let Some(p) = profile else {
        if report { crate::slight::diag::note("WAVEDASH_UNSTALE applied=false reason=no_profile"); }
        return;
    };
    // The landing classifier has already confirmed a short downward slide.
    // Preserve usage from earlier ordinary air dodges and all recovery timers.
    let used = WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_USED_ESCAPE_AIR);
    let previous = previous_air_dodge_count(p.rate, p.max_count, p.used_at_calc, used);
    if let Some(previous) = previous {
        WorkModule::set_float(boma, previous, *FIGHTER_INSTANCE_WORK_ID_FLOAT_USED_ESCAPE_AIR);
    }
    if report {
        crate::slight::diag::note(format!(
            "WAVEDASH_STALE_COUNT applied={} rate={:.4} max={} at_calc={:.4} landing={:.4} after={:.4}",
            previous.is_some(), p.rate, p.max_count, p.used_at_calc, used,
            WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_USED_ESCAPE_AIR)
        ));
    }
    if p.rate <= 0.0 {
        if report { crate::slight::diag::note("WAVEDASH_UNSTALE applied=false reason=fresh rate=0"); }
        return;
    }
    let dir = WorkModule::get_float(boma, *FIGHTER_STATUS_ESCAPE_AIR_SLIDE_WORK_FLOAT_DIR_X);
    let mul = WorkModule::get_param_float(boma, smash::hash40("param_motion"), smash::hash40("landing_speed_mul_escape_air_slide"));
    let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        as *mut smash::app::KineticEnergy;
    if !valid_dodge_params(p.fresh) || !valid_dodge_params(p.actual)
        || !dir.is_finite() || dir.abs() < 0.05 || dir.abs() > 1.001
        || !mul.is_finite() || mul <= 0.0
        || stop.is_null() || !KineticModule::is_enable_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        // STOP reset type at +0xa0 is read by native STOP update in 13.0.5.
        || *((stop as *const u8).add(0xa0) as *const u32) != *ENERGY_STOP_RESET_TYPE_ESCAPE_AIR_SLIDE as u32
    {
        if report {
            crate::slight::diag::note(format!(
                "WAVEDASH_UNSTALE applied=false reason=parameters rate={:.4} fresh={:.4}/{:.4}/{:.1} actual={:.4}/{:.4}/{:.1} dir={dir:.4} mul={mul:.4}",
                p.rate, p.fresh.speed, p.fresh.brake, p.fresh.duration, p.actual.speed, p.actual.brake, p.actual.duration
            ));
        }
        return;
    }
    let before = KineticEnergy::get_speed_x(stop);
    let normalized = before / (dir * mul);
    let elapsed = (p.actual.speed - normalized) / p.actual.brake;
    let ticks = elapsed.round();
    let back_end = WorkModule::get_int(boma, *FIGHTER_STATUS_ESCAPE_AIR_SLIDE_WORK_INT_SLIDE_BACK_END_FRAME);
    let expected_ticks = (frame - back_end) as f32;
    // Refuse to replace speed after a collision, direction change, or a curve
    // we cannot identify. Use the same elapsed forward-motion ticks.
    if !normalized.is_finite() || normalized <= 0.0
        || !elapsed.is_finite() || ticks < 0.0
        || ticks > p.actual.duration || ticks > p.fresh.duration
        || (elapsed - ticks).abs() > 0.2
        || (ticks - expected_ticks).abs() > 2.0
    {
        if report {
            crate::slight::diag::note(format!(
                "WAVEDASH_UNSTALE applied=false reason=curve rate={:.4} speed={before:.4} fresh={:.4}/{:.4}/{:.1} actual={:.4}/{:.4}/{:.1} dir={dir:.4} mul={mul:.4} elapsed={elapsed:.3} expected={expected_ticks:.1}",
                p.rate, p.fresh.speed, p.fresh.brake, p.fresh.duration, p.actual.speed, p.actual.brake, p.actual.duration
            ));
        }
        return;
    }
    let fresh_speed = (p.fresh.speed - p.fresh.brake * ticks).max(0.0);
    let correction = (fresh_speed - normalized).max(0.0);
    let after = before + correction * dir * mul;
    if !after.is_finite() || correction <= 0.001 {
        if report { crate::slight::diag::note(format!("WAVEDASH_UNSTALE applied=false reason=no_loss rate={:.4}", p.rate)); }
        return;
    }
    let speed = PaddedVector([after, KineticEnergy::get_speed_y(stop), 0.0, 0.0]);
    KineticEnergyNormal::set_speed(
        stop as *mut smash::app::KineticEnergyNormal,
        &speed as *const PaddedVector as *const Vector2f,
    );
    if report {
        crate::slight::diag::note(format!(
            "WAVEDASH_UNSTALE applied=true rate={:.4} frame={frame} ticks={ticks:.0} speed={before:.4}->{:.4} fresh={:.4}/{:.4} actual={:.4}/{:.4}",
            p.rate, KineticEnergy::get_speed_x(stop),
            p.fresh.speed, p.fresh.brake, p.actual.speed, p.actual.brake
        ));
    }
}
static REPORTED_LANDING_TRACTION: AtomicBool = AtomicBool::new(false);
static REPORTED_ATTACK_TRACTION: AtomicBool = AtomicBool::new(false);
static REPORTED_WAIT_TRACTION: AtomicBool = AtomicBool::new(false);
static EXIT_SAMPLES: AtomicU32 = AtomicU32::new(0);
static ENTRY_SAMPLES: AtomicU32 = AtomicU32::new(0);
static PENDING: parking_lot::Mutex<Vec<(usize, u32, bool, Settings)>> = parking_lot::Mutex::new(Vec::new());

#[derive(Clone, Copy)]
struct LandingCancel {
    settings: Settings,
    address: usize,
    id: u32,
    ticks: u32,
    reported: bool,
    early_cancel: bool,
    native_cancel: bool,
    in_wait: bool,
    brake: Option<f32>,
    last_speed: Option<SpeedSample>,
}
static ACTIVE: parking_lot::Mutex<Vec<LandingCancel>> = parking_lot::Mutex::new(Vec::new());

// Trace and one-shot momentum transfer for attacks entered from a wavedash.
const MOMENTUM_LIMIT: u32 = 64;
const MOMENTUM_TICKS: u32 = 4;
static MOMENTUM_SAMPLES: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug)]
struct SpeedSample {
    kinetic: i32,
    motion_frame: f32,
    pos_x: f32,
    main_x: f32,
    stop_x: Option<f32>,
    motion_x: Option<f32>,
    control_x: Option<f32>,
}

struct MomentumTrace {
    settings: Settings,
    address: usize,
    id: u32,
    status: i32,
    source_status: i32,
    brake: Option<f32>,
    sample: u32,
    ticks: u32,
    transfer_checked: bool,
    incoming: SpeedSample,
    stop_brake: Option<BrakeOverride>,
}
static MOMENTUM: parking_lot::Mutex<Vec<MomentumTrace>> = parking_lot::Mutex::new(Vec::new());

#[repr(C, align(16))]
struct PaddedVector([f32; 4]);

#[derive(Clone, Copy)]
struct BrakeOverride {
    energy: usize,
    original: [f32; 4],
    scaled: [f32; 4],
}

// Verified in 13.0.5: KineticEnergyNormal::set_brake writes 16 bytes at +0x60.
unsafe fn brake_values(energy: *mut smash::app::KineticEnergy) -> [f32; 4] {
    std::ptr::read_unaligned((energy as *const u8).add(0x60) as *const [f32; 4])
}

unsafe fn set_brake(energy: *mut smash::app::KineticEnergy, values: [f32; 4]) {
    let v = PaddedVector(values);
    KineticEnergyNormal::set_brake(
        energy as *mut smash::app::KineticEnergyNormal,
        &v as *const PaddedVector as *const Vector2f,
    );
}

unsafe fn scale_brake(energy: *mut smash::app::KineticEnergy, inherited: Option<f32>, multiplier: f32) -> Option<BrakeOverride> {
    let original = brake_values(energy);
    if !original[0].is_finite() || original[0] <= 0.0 {
        return None;
    }
    let mut scaled = original;
    scaled[0] = inherited.unwrap_or(original[0] * multiplier);
    set_brake(energy, scaled);
    Some(BrakeOverride { energy: energy as usize, original, scaled })
}

unsafe fn restore_brake(saved: BrakeOverride, energy: *mut smash::app::KineticEnergy) {
    if !energy.is_null() && saved.energy == energy as usize && brake_values(energy) == saved.scaled {
        set_brake(energy, saved.original);
    }
}

unsafe fn clear_trace_brake(boma: *mut BattleObjectModuleAccessor, trace: &MomentumTrace) {
    if trace.id == (*boma).battle_object_id {
        if let Some(saved) = trace.stop_brake {
            let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
                as *mut smash::app::KineticEnergy;
            restore_brake(saved, stop);
        }
    }
}

// These offsets are used by the native motion update itself in main 13.0.5.
unsafe fn animation_drives_motion(
    energy: *mut smash::app::KineticEnergy,
    boma: *mut BattleObjectModuleAccessor,
) -> bool {
    let reset_type = *((energy as *const u8).add(0x84) as *const u32);
    let module = *((boma as *const u8).add(0x88) as *const *const usize);
    if module.is_null() {
        return false;
    }
    let vtable = *(module as *const *const usize);
    if vtable.is_null() {
        return false;
    }
    let slot = if reset_type == 8 { 0x1f0 } else { 0x1e8 };
    let address = *vtable.add(slot / 8);
    if address == 0 {
        return false;
    }
    let check: extern "C" fn(*const usize) -> bool = std::mem::transmute(address);
    check(module)
}

// main+0x6d5cb0, motion-energy update, referenced by its native vtable.
#[skyline::hook(offset = 0x6d5cb0)]
unsafe fn visionary_wavedash_motion_update(
    energy: *mut smash::app::KineticEnergy,
    boma: *mut BattleObjectModuleAccessor,
) {
    if boma.is_null() || energy.is_null() {
        original!()(energy, boma);
        return;
    }
    let address = boma as usize;
    let id = (*boma).battle_object_id;
    let glide = ACTIVE.try_lock().and_then(|entries| {
        entries.iter().find(|entry| entry.address == address && entry.id == id).copied()
    });
    let attack = MOMENTUM.try_lock().and_then(|traces| {
        traces.iter().find(|t| t.address == address && t.id == id)
            .map(|t| (t.status, t.source_status, t.sample, t.transfer_checked, t.brake, t.incoming, t.ticks, t.settings))
    });
    if glide.is_none() && attack.is_none() {
        original!()(energy, boma);
        return;
    }
    let status = StatusModule::status_kind(boma);
    let prev = StatusModule::prev_status_kind(boma, 0);
    let landing = glide.map_or(false, |entry| !entry.in_wait)
        && status == *FIGHTER_STATUS_KIND_LANDING && is_dodge(prev);
    let waiting = glide.map_or(false, |entry| entry.in_wait)
        && status == *FIGHTER_STATUS_KIND_WAIT && prev == *FIGHTER_STATUS_KIND_LANDING;
    let attack = attack.filter(|&(target, source, _, _, _, _, _, _)| target == status && prev == source);
    if (!landing && !waiting && attack.is_none())
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND
        || KineticModule::get_kinetic_type(boma) != *FIGHTER_KINETIC_TYPE_MOTION
        || KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_MOTION) as usize != energy as usize
    {
        original!()(energy, boma);
        return;
    }

    let animated = animation_drives_motion(energy, boma);
    let transfer = attack.filter(|&(target, _, _, checked, _, initial, ticks, _)| {
        !checked && (animated || (special_smash(target) && ticks == 0 && initial.stop_x.is_some()))
    });
    let incoming = transfer.map(|_| speed_sample(boma));
    let before = KineticEnergy::get_speed_x(energy);
    let inherited = if waiting {
        glide.and_then(|entry| entry.brake)
    } else {
        attack.and_then(|(_, _, _, _, brake, _, _, _)| brake)
    };
    let multiplier = if landing || waiting {
        glide.map(|entry| entry.settings.multiplier()).unwrap_or(1.0)
    } else {
        attack.map(|(_, _, _, _, _, _, _, settings)| settings.multiplier()).unwrap_or(1.0)
    };
    let saved = if animated { None } else { scale_brake(energy, inherited, multiplier) };
    original!()(energy, boma);
    if let Some(saved) = saved {
        let after = KineticEnergy::get_speed_x(energy);
        if landing {
            if let Some(mut entries) = ACTIVE.try_lock() {
                if let Some(entry) = entries.iter_mut().find(|entry| entry.address == address && entry.id == id) {
                    if entry.brake.is_none() && ENTRY_SAMPLES.fetch_add(1, Ordering::Relaxed) < 256 {
                        crate::slight::diag::note(format!(
                            "WAVEDASH_ENTRY object={id:#x} speed={before:.4}->{after:.4} brake={:.4}->{:.4}",
                            saved.original[0], saved.scaled[0]
                        ));
                    }
                    entry.brake = Some(saved.scaled[0]);
                }
            }
        }
        let report = if landing { &REPORTED_LANDING_TRACTION }
            else if waiting { &REPORTED_WAIT_TRACTION }
            else { &REPORTED_ATTACK_TRACTION };
        if !report.swap(true, Ordering::Relaxed) {
            crate::slight::diag::note(format!(
                "WAVEDASH_TRACTION status={status:#x} multiplier={multiplier:.2} brake={:.4}->{:.4} speed={before:.4}->{after:.4}",
                saved.original[0], saved.scaled[0]
            ));
        }
        restore_brake(saved, energy);
    }

    if let (Some((target, _, sample, _, brake, initial, ticks, settings)), Some(incoming)) = (transfer, incoming) {
        // Smashes can switch energy types after status init, or replace motion
        // with animation displacement. Keep the residual glide separate.
        if special_smash(target) {
            let current = speed_sample(boma);
            let restored = inherit_smash_motion(boma, initial, incoming, current, animated, ticks == 0, sample);
            if restored || animated {
                if let Some(mut traces) = MOMENTUM.try_lock() {
                    if let Some(trace) = traces.iter_mut().find(|t| t.address == address && t.id == id && t.sample == sample) {
                        trace.transfer_checked = true;
                    }
                }
            }
            return;
        }
        {
            let mut traces = MOMENTUM.lock();
            let Some(trace) = traces.iter_mut().find(|t| t.address == address && t.id == id && t.sample == sample) else { return; };
            if trace.transfer_checked { return; }
            trace.transfer_checked = true;
        }
        // The native motion update has run, but the fighter's position has not been integrated yet.
        let current = speed_sample(boma);
        let saved = preserve_momentum(boma, incoming, current, sample, brake, settings.multiplier());
        if let Some(saved) = saved {
            let mut traces = MOMENTUM.lock();
            if let Some(trace) = traces.iter_mut().find(|t| t.address == address && t.id == id && t.sample == sample) {
                trace.stop_brake = Some(saved);
            } else {
                drop(traces);
                restore_brake(saved, saved.energy as *mut smash::app::KineticEnergy);
            }
        }
        if sample <= MOMENTUM_LIMIT {
            crate::slight::diag::note(format!(
                "WAVEDASH_NATIVE_UPDATE n={sample} incoming={:.4} native={:.4} actual={:.4}",
                incoming.main_x, current.main_x,
                KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN)
            ));
        }
    }
}


unsafe fn smash_family(status: i32) -> Option<u8> {
    if [*FIGHTER_STATUS_KIND_ATTACK_S4_START, *FIGHTER_STATUS_KIND_ATTACK_S4_HOLD, *FIGHTER_STATUS_KIND_ATTACK_S4].contains(&status) {
        Some(0)
    } else if [*FIGHTER_STATUS_KIND_ATTACK_HI4_START, *FIGHTER_STATUS_KIND_ATTACK_HI4_HOLD, *FIGHTER_STATUS_KIND_ATTACK_HI4].contains(&status) {
        Some(1)
    } else if [*FIGHTER_STATUS_KIND_ATTACK_LW4_START, *FIGHTER_STATUS_KIND_ATTACK_LW4_HOLD, *FIGHTER_STATUS_KIND_ATTACK_LW4].contains(&status) {
        Some(2)
    } else {
        None
    }
}

unsafe fn special_smash(status: i32) -> bool {
    matches!(smash_family(status), Some(0) | Some(1))
}

unsafe fn reset_glide_stop(boma: *mut BattleObjectModuleAccessor, speed_x: f32) -> bool {
    let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        as *mut smash::app::KineticEnergy;
    if stop.is_null() || !speed_x.is_finite() || speed_x.abs() <= 0.001 {
        return false;
    }
    let speed = PaddedVector([speed_x, 0.0, 0.0, 0.0]);
    let zero = PaddedVector([0.0; 4]);
    KineticEnergy::reset_energy(
        stop, *ENERGY_STOP_RESET_TYPE_GROUND,
        &speed as *const PaddedVector as *const Vector2f,
        &zero as *const PaddedVector as *const Vector3f, boma
    );
    KineticEnergy::enable(stop);
    true
}

unsafe fn inherit_smash_motion(
    boma: *mut BattleObjectModuleAccessor,
    initial: SpeedSample,
    before: SpeedSample,
    after: SpeedSample,
    animated: bool,
    first_tick: bool,
    sample: u32,
) -> bool {
    if after.control_x.is_some() || !after.main_x.is_finite() {
        return false;
    }
    // Existing STOP is already carrying the glide. Do not inject a second copy.
    if after.stop_x.is_some() {
        return true;
    }
    let glide = if let Some(x) = before.stop_x {
        x
    } else if first_tick && initial.stop_x.is_some() {
        initial.stop_x.unwrap_or(0.0)
    } else if residual_speed(before) {
        before.main_x
    } else if first_tick && residual_speed(initial) {
        initial.main_x
    } else {
        return false;
    };
    // Non-animated MOTION already carries the velocity when the native reset
    // retained it. Animated displacement is independent of the inherited glide.
    if !animated && after.main_x.abs() > 0.001 {
        return false;
    }
    if !reset_glide_stop(boma, glide) {
        return false;
    }
    if sample <= MOMENTUM_LIMIT {
        crate::slight::diag::note(format!(
            "WAVEDASH_SMASH_TRANSFER n={sample} animated={animated} glide={glide:.4} native={:.4} actual={:.4}",
            after.main_x, KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN)
        ));
    }
    true
}

// main+0x6d6650: native STOP update, referenced by its vtables in 13.0.5.
#[skyline::hook(offset = 0x6d6650)]
unsafe fn visionary_wavedash_stop_update(
    energy: *mut smash::app::KineticEnergy,
    boma: *mut BattleObjectModuleAccessor,
) {
    if boma.is_null() || energy.is_null() {
        original!()(energy, boma);
        return;
    }
    let address = boma as usize;
    let id = (*boma).battle_object_id;
    let trace = MOMENTUM.try_lock().and_then(|traces| {
        traces.iter().find(|t| t.address == address && t.id == id)
            .map(|t| (t.status, t.source_status, t.brake, t.sample, t.ticks, t.settings))
    });
    let Some((status, source, brake, sample, ticks, settings)) = trace else {
        original!()(energy, boma);
        return;
    };
    let kinetic = KineticModule::get_kinetic_type(boma);
    if !special_smash(status)
        || StatusModule::status_kind(boma) != status
        || StatusModule::prev_status_kind(boma, 0) != source
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND
        || (kinetic != *FIGHTER_KINETIC_TYPE_GROUND_STOP && kinetic != *FIGHTER_KINETIC_TYPE_MOTION)
        || !KineticModule::is_enable_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        || KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP) as usize != energy as usize
    {
        original!()(energy, boma);
        return;
    }
    let before = KineticEnergy::get_speed_x(energy);
    let saved = scale_brake(energy, brake, settings.multiplier());
    original!()(energy, boma);
    if let Some(saved) = saved {
        if ticks == 0 && sample <= MOMENTUM_LIMIT {
            crate::slight::diag::note(format!(
                "WAVEDASH_SMASH_STOP n={sample} status={status:#x} brake={:.4}->{:.4} speed={before:.4}->{:.4}",
                saved.original[0], saved.scaled[0], KineticEnergy::get_speed_x(energy)
            ));
        }
        restore_brake(saved, energy);
    }
}

unsafe fn basic_attack(status: i32) -> bool {
    status == *FIGHTER_STATUS_KIND_ATTACK
        || status == *FIGHTER_STATUS_KIND_ATTACK_S3
        || status == *FIGHTER_STATUS_KIND_ATTACK_HI3
        || status == *FIGHTER_STATUS_KIND_ATTACK_LW3
        || status == *FIGHTER_STATUS_KIND_CATCH
        || status == *FIGHTER_STATUS_KIND_CATCH_DASH
        || status == *FIGHTER_STATUS_KIND_CATCH_TURN
        || smash_family(status).is_some()
}

fn residual_speed(speed: SpeedSample) -> bool {
    speed.main_x.is_finite() && speed.main_x.abs() > 0.001
        && speed.control_x.is_none()
        && ((speed.stop_x.is_none()
            && speed.motion_x.map_or(false, |x| (x - speed.main_x).abs() <= 0.001))
            || (speed.motion_x.map_or(true, |x| x.abs() <= 0.001)
                && speed.stop_x.map_or(false, |x| (x - speed.main_x).abs() <= 0.001)))
}

// Ground-stop statuses use STOP directly instead of the animated MOTION update.
// Keep native movement if it survived the status init; only restore a complete loss.
unsafe fn inherit_stop(
    boma: *mut BattleObjectModuleAccessor,
    incoming: SpeedSample,
    trace: &mut MomentumTrace,
) {
    if !residual_speed(incoming) { return; }
    let current = speed_sample(boma);
    let ground_stop = current.kinetic == *FIGHTER_KINETIC_TYPE_GROUND_STOP;
    let motion = current.kinetic == *FIGHTER_KINETIC_TYPE_MOTION;
    if (!ground_stop && !(motion && incoming.stop_x.is_some()))
        || current.control_x.is_some()
        || current.motion_x.map_or(false, |x| x.abs() > 0.001)
        || !current.main_x.is_finite()
    {
        return;
    }
    let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        as *mut smash::app::KineticEnergy;
    if stop.is_null() { return; }
    if current.main_x.abs() <= 0.001 {
        // Do not change the kinetic type or enable an additional movement source.
        let speed = PaddedVector([incoming.main_x, 0.0, 0.0, 0.0]);
        let zero = PaddedVector([0.0; 4]);
        KineticEnergy::reset_energy(
            stop, *ENERGY_STOP_RESET_TYPE_GROUND,
            &speed as *const PaddedVector as *const Vector2f,
            &zero as *const PaddedVector as *const Vector3f, boma
        );
        KineticEnergy::enable(stop);
    } else if current.stop_x.map_or(true, |x| (x - current.main_x).abs() > 0.001)
        || current.main_x * incoming.main_x <= 0.0
        || current.main_x.abs() > incoming.main_x.abs() + 0.001
    {
        return;
    }
    trace.stop_brake = scale_brake(stop, trace.brake, trace.settings.multiplier());
    trace.transfer_checked = true;
    if trace.sample <= MOMENTUM_LIMIT {
        crate::slight::diag::note(format!(
            "WAVEDASH_GROUND_STOP n={} status={:#x} incoming={:.4} native={:.4} actual={:.4} brake={:?}",
            trace.sample, trace.status, incoming.main_x, current.main_x,
            KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN),
            trace.stop_brake.map(|saved| saved.scaled[0])
        ));
    }
}

unsafe fn energy_x(boma: *mut BattleObjectModuleAccessor, id: i32) -> Option<f32> {
    if !KineticModule::is_enable_energy(boma, id) {
        return None;
    }
    let energy = KineticModule::get_energy(boma, id) as *mut smash::app::KineticEnergy;
    if energy.is_null() {
        return None;
    }
    Some(KineticEnergy::get_speed_x(energy))
}

unsafe fn speed_sample(boma: *mut BattleObjectModuleAccessor) -> SpeedSample {
    SpeedSample {
        kinetic: KineticModule::get_kinetic_type(boma),
        motion_frame: MotionModule::frame(boma),
        pos_x: PostureModule::pos_x(boma),
        main_x: KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN),
        stop_x: energy_x(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP),
        motion_x: energy_x(boma, *FIGHTER_KINETIC_ENERGY_ID_MOTION),
        control_x: energy_x(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL),
    }
}

fn log_momentum(sample: u32, stage: &str, speed: SpeedSample) {
    crate::slight::diag::note(format!(
        "WAVEDASH_MOMENTUM n={sample} stage={stage} kinetic={:#x} motion_frame={:.2} pos_x={:.4} main_x={:.4} stop_x={:?} motion_x={:?} control_x={:?}",
        speed.kinetic, speed.motion_frame, speed.pos_x, speed.main_x,
        speed.stop_x, speed.motion_x, speed.control_x
    ));
}

unsafe fn momentum_tick(boma: *mut BattleObjectModuleAccessor) {
    let address = boma as usize;
    let id = (*boma).battle_object_id;
    let Some(mut traces) = MOMENTUM.try_lock() else { return; };
    let Some(index) = traces.iter().position(|t| t.address == address) else { return; };
    if traces[index].id != id
        || StatusModule::status_kind(boma) != traces[index].status
        || StatusModule::prev_status_kind(boma, 0) != traces[index].source_status
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND
    {
        let trace = traces.swap_remove(index);
        drop(traces);
        clear_trace_brake(boma, &trace);
        return;
    }
    if StopModule::is_stop(boma) || StatusModule::is_changing(boma) {
        return;
    }
    let t = &mut traces[index];
    if t.ticks >= MOMENTUM_TICKS { return; }
    t.ticks += 1;
    let sample = t.sample;
    let ticks = t.ticks;
    let checked = t.transfer_checked;
    drop(traces);
    if sample <= MOMENTUM_LIMIT {
        if ticks == 1 {
            crate::slight::diag::note(format!("WAVEDASH_MOMENTUM_CHECK n={sample} native_checked={checked}"));
        }
        log_momentum(sample, &format!("attack_tick_{ticks}"), speed_sample(boma));
    }
}


unsafe fn preserve_momentum(
    boma: *mut BattleObjectModuleAccessor,
    incoming: SpeedSample,
    current: SpeedSample,
    sample: u32,
    brake: Option<f32>,
    multiplier: f32,
) -> Option<BrakeOverride> {
    // Only compensate a complete loss of the incoming motion velocity.
    // Attacks that already carry momentum (such as an up tilt) are left alone.
    if incoming.kinetic != *FIGHTER_KINETIC_TYPE_MOTION
        || current.kinetic != *FIGHTER_KINETIC_TYPE_MOTION
        || !incoming.main_x.is_finite()
        || incoming.main_x.abs() <= 0.001
        || incoming.motion_x.map_or(true, |x| (x - incoming.main_x).abs() > 0.001)
        || incoming.stop_x.is_some()
        || incoming.control_x.is_some()
        || current.main_x.abs() > 0.001
        || current.motion_x.map_or(true, |x| x.abs() > 0.001)
        || current.stop_x.is_some()
        || current.control_x.is_some()
    {
        return None;
    }
    // STOP's native ground reset applies traction without replacing the attack's motion.
    let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        as *mut smash::app::KineticEnergy;
    if stop.is_null() {
        return None;
    }
    let speed = PaddedVector([incoming.main_x, 0.0, 0.0, 0.0]);
    let zero = PaddedVector([0.0; 4]);
    KineticEnergy::reset_energy(
        stop, *ENERGY_STOP_RESET_TYPE_GROUND,
        &speed as *const PaddedVector as *const Vector2f,
        &zero as *const PaddedVector as *const Vector3f, boma
    );
    let saved = scale_brake(stop, brake, multiplier);
    KineticEnergy::enable(stop);
    if sample <= MOMENTUM_LIMIT {
        if let Some(brake) = saved {
            crate::slight::diag::note(format!(
                "WAVEDASH_STOP_TRACTION n={sample} multiplier={multiplier:.2} brake={:.4}->{:.4}",
                brake.original[0], brake.scaled[0]
            ));
        }
    }
    if sample <= MOMENTUM_LIMIT {
        crate::slight::diag::note(format!(
            "WAVEDASH_MOMENTUM_RESTORE n={sample} incoming={:.4} actual={:.4} stop={:?}",
            incoming.main_x,
            KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN),
            energy_x(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)
        ));
    }
    saved
}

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

    let settings = settings_for(boma);
    if !settings.active() { return; }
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
        if settings.ignore_staling && eligible && next == *FIGHTER_STATUS_KIND_LANDING {
            unstall_wavedash(boma, frame);
        }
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
        pending.retain(|&(address, _, _, _)| address != boma as usize);
        if apply && (settings.edge_cancel || (eligible && settings.track_glide())) {
            pending.push((boma as usize, (*boma).battle_object_id, eligible, settings));
        }
    }

    if apply && settings.edge_cancel {
        // Prevent the late landing init from restoring the cliff-stop correction.
        WorkModule::off_flag(boma, flag);
    }

    if is_dodge(status) || is_dodge(prev) || directional {
        let apply = apply && settings.edge_cancel;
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
    let mut previous_glide = None;
    let mut previous_smash = None;
    let pending = if boma.is_null() {
        None
    } else {
        let id = (*boma).battle_object_id;
        DODGE_PROFILES.lock().retain(|p| p.address != boma as usize);
        // Every new status init invalidates the previous landing, even a new LANDING.
        {
            let mut active = ACTIVE.lock();
            if let Some(entry) = active.iter().find(|entry| {
                entry.address == boma as usize && entry.id == id
            }) {
                previous_glide = Some(*entry);
            }
            active.retain(|entry| entry.address != boma as usize);
        }
        let old_trace = {
            let mut traces = MOMENTUM.lock();
            traces.iter().position(|trace| trace.address == boma as usize)
                .map(|index| traces.swap_remove(index))
        };
        if let Some(trace) = old_trace {
            if trace.id == id && smash_family(trace.status).is_some()
                && StatusModule::prev_status_kind(boma, 0) == trace.status
            {
                let mut speed = speed_sample(boma);
                // Only carry the separate STOP glide, never the animation's
                // translation, from one smash phase into the next.
                if special_smash(trace.status) && speed.stop_x.is_some() {
                    speed.main_x = speed.stop_x.unwrap_or(0.0);
                    speed.motion_x = None;
                }
                if residual_speed(speed) {
                    previous_smash = Some((trace.status, trace.brake, speed, trace.settings));
                }
            }
            clear_trace_brake(boma, &trace);
        }
        let mut entries = PENDING.lock();
        entries.iter().position(|&(address, _, _, _)| address == boma as usize)
            .map(|index| entries.swap_remove(index))
            .filter(|&(_, object, _, _)| object == id)
    };
    let Some((_, _, eligible, settings)) = pending else {
        let mut carry_wait = None;
        let mut incoming_for_stop = None;
        let trace = if let Some(entry) = previous_glide {
            let status = StatusModule::status_kind(boma);
            let prev = StatusModule::prev_status_kind(boma, 0);
            let interrupt = StatusModule::status_kind_interrupt(boma) as i32;
            let target = if basic_attack(interrupt) { interrupt } else { status };
            if EXIT_SAMPLES.fetch_add(1, Ordering::Relaxed) < 256 {
                crate::slight::diag::note(format!(
                    "WAVEDASH_EXIT status={status:#x} prev={prev:#x} interrupt={interrupt:#x} kinetic={kinetic:#x} speed={:.4}",
                    KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN)
                ));
            }
            let source = if entry.in_wait { *FIGHTER_STATUS_KIND_WAIT } else { *FIGHTER_STATUS_KIND_LANDING };
            let grounded = situation.0 == *SITUATION_KIND_GROUND;
            let incoming = speed_sample(boma);
            let sliding = incoming.kinetic == *FIGHTER_KINETIC_TYPE_MOTION
                && incoming.main_x.is_finite() && incoming.main_x.abs() > 0.001
                && incoming.motion_x.map_or(false, |x| (x - incoming.main_x).abs() <= 0.001)
                && incoming.stop_x.is_none() && incoming.control_x.is_none();
            if grounded && (entry.settings.preserve_momentum || entry.settings.traction_percent != 100) && !entry.in_wait && sliding
                && (status == *FIGHTER_STATUS_KIND_WAIT || interrupt == *FIGHTER_STATUS_KIND_WAIT)
                && (status == source || prev == source)
            {
                carry_wait = Some(LandingCancel { in_wait: true, early_cancel: false, native_cancel: true, ..entry });
            }
            if grounded && entry.settings.preserve_momentum && basic_attack(target) && (status == source || prev == source)
                && (!entry.in_wait || sliding)
            {
                let sample = MOMENTUM_SAMPLES.fetch_add(1, Ordering::Relaxed) + 1;
                let id = (*boma).battle_object_id;
                if sample <= MOMENTUM_LIMIT {
                    let fighter = smash::app::utility::get_kind(&mut *boma);
                    crate::slight::diag::note(format!(
                        "WAVEDASH_MOMENTUM n={sample} fighter={fighter} object={id:#x} target={target:#x} requested_kinetic={kinetic:#x} status={status:#x} prev={prev:#x} interrupt={interrupt:#x}"
                    ));
                    if let Some(last) = entry.last_speed {
                        log_momentum(sample, "landing_last", last);
                    }
                    log_momentum(sample, "attack_pre_init", incoming);
                }
                incoming_for_stop = Some(incoming);
                Some(MomentumTrace { settings: entry.settings, address: boma as usize, id, status: target, source_status: source, brake: entry.brake, sample, ticks: 0, transfer_checked: false, incoming, stop_brake: None })
            } else { None }
        } else if let Some((source, brake, incoming, settings)) = previous_smash {
            let status = StatusModule::status_kind(boma);
            let interrupt = StatusModule::status_kind_interrupt(boma) as i32;
            let target = if smash_family(interrupt).is_some() { interrupt } else { status };
            if situation.0 == *SITUATION_KIND_GROUND && target != source
                && smash_family(target) == smash_family(source)
            {
                let sample = MOMENTUM_SAMPLES.fetch_add(1, Ordering::Relaxed) + 1;
                if sample <= MOMENTUM_LIMIT {
                    crate::slight::diag::note(format!(
                        "WAVEDASH_SMASH_PHASE n={sample} source={source:#x} target={target:#x} requested_kinetic={kinetic:#x}"
                    ));
                    log_momentum(sample, "attack_pre_init", incoming);
                }
                incoming_for_stop = Some(incoming);
                Some(MomentumTrace { settings, address: boma as usize, id: (*boma).battle_object_id, status: target, source_status: source, brake, sample, ticks: 0, transfer_checked: false, incoming, stop_brake: None })
            } else { None }
        } else { None };
        let result = original!()(boma, situation, kinetic, ground_correct, cliff_check, jostle,
            keep_flag, keep_int, keep_float, succeeds_bits);
        if let Some(entry) = carry_wait {
            let mut active = ACTIVE.lock();
            if active.len() < 32 {
                active.push(entry);
            }
        }
        if let Some(mut trace) = trace {
            if trace.sample <= MOMENTUM_LIMIT {
                log_momentum(trace.sample, "attack_post_init", speed_sample(boma));
            }
            if let Some(incoming) = incoming_for_stop {
                // A smash may switch between GROUND_STOP and MOTION at charge/release.
                // All other MOTION attacks still use the validated native update hook.
                if !special_smash(trace.status)
                    && (smash_family(trace.status).is_some()
                        || trace.status == *FIGHTER_STATUS_KIND_CATCH
                        || trace.status == *FIGHTER_STATUS_KIND_CATCH_DASH
                        || trace.status == *FIGHTER_STATUS_KIND_CATCH_TURN)
                {
                    inherit_stop(boma, incoming, &mut trace);
                }
            }
            let mut traces = MOMENTUM.lock();
            if traces.len() < 32 {
                traces.push(trace);
            }
        }
        return result;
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
    let correction = if apply && settings.edge_cancel { *GROUND_CORRECT_KIND_GROUND as u32 } else { ground_correct };
    let result = original!()(boma, situation, kinetic, correction, cliff_check, jostle,
        keep_flag, keep_int, keep_float, succeeds_bits);
    if apply && eligible && settings.track_glide() {
        let mut active = ACTIVE.lock();
        if active.len() < 32 {
            active.push(LandingCancel {
                settings,
                address: boma as usize,
                id: (*boma).battle_object_id,
                ticks: 0,
                reported: false,
                early_cancel: false,
                native_cancel: false,
                in_wait: false,
                brake: None,
                last_speed: None,
            });
        }
    }
    let apply = apply && settings.edge_cancel;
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
    momentum_tick(boma);
    let id = (*boma).battle_object_id;
    let address = boma as usize;
    let Some(mut active) = ACTIVE.try_lock() else { return; };
    let Some(index) = active.iter().position(|entry| entry.address == address || entry.id == id) else {
        return;
    };
    let status = StatusModule::status_kind(boma);
    let prev = StatusModule::prev_status_kind(boma, 0);
    let valid_phase = if active[index].in_wait {
        status == *FIGHTER_STATUS_KIND_WAIT && prev == *FIGHTER_STATUS_KIND_LANDING
    } else {
        status == *FIGHTER_STATUS_KIND_LANDING && is_dodge(prev)
    };
    if active[index].id != id || active[index].address != address
        || !valid_phase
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
    let speed = speed_sample(boma);
    if active[index].in_wait
        && (speed.kinetic != *FIGHTER_KINETIC_TYPE_MOTION
            || !speed.main_x.is_finite() || speed.main_x.abs() <= 0.001
            || speed.motion_x.map_or(true, |x| (x - speed.main_x).abs() > 0.001)
            || speed.stop_x.is_some() || speed.control_x.is_some())
    {
        active.swap_remove(index);
        return;
    }
    let entry = &mut active[index];
    entry.last_speed = Some(speed);
    if !entry.settings.early_cancel || entry.early_cancel || entry.native_cancel { return; }
    entry.ticks = entry.ticks.saturating_add(1);
    if entry.ticks < entry.settings.cancel_frames { return; }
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
                active[index].native_cancel = true;
            } else {
                // Keep the marker until the landing ends to preserve the glide.
                active[index].early_cancel = true;
            }
        }
    }
}

pub unsafe fn movement_blocked(boma: *mut BattleObjectModuleAccessor, term: i32) -> bool {
    let walk = term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_WALK;
    let turn = term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_TURN;
    if (!walk && !turn) || boma.is_null() {
        return false;
    }
    let address = boma as usize;
    let id = (*boma).battle_object_id;
    let early = ACTIVE.try_lock().is_some_and(|active| {
        active.iter().any(|entry| entry.address == address && entry.id == id && entry.early_cancel
            && ((walk && !entry.settings.allow_walk) || (turn && !entry.settings.allow_turn)))
    });
    if !early {
        return false;
    }
    let blocked = StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_LANDING
        && is_dodge(StatusModule::prev_status_kind(boma, 0))
        && StatusModule::situation_kind(boma) == *SITUATION_KIND_GROUND
        && !MotionModule::is_end(boma)
        && (!turn || KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN).abs() > 0.001);
    if blocked {
        let reported = if turn { &REPORTED_TURN } else { &REPORTED_WALK };
        if !reported.swap(true, Ordering::Relaxed) {
            crate::slight::diag::note(if turn { "WAVEDASH_TURN blocked=true" } else { "WAVEDASH_WALK blocked=true" });
        }
    }
    blocked
}

pub fn install() {
    if crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("wavedash_edge")
    {
        skyline::install_hooks!(visionary_wavedash_landing_flag, visionary_wavedash_landing_init, visionary_wavedash_motion_update, visionary_wavedash_stop_update, visionary_wavedash_dodge_params);
        INSTALLED.store(true, Ordering::Release);
    }
}
