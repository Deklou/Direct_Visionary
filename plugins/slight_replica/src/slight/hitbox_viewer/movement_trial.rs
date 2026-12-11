use super::*;
use smash::app::{self, BattleObjectModuleAccessor, lua_bind::{FighterKineticEnergyGravity, KineticEnergy, KineticEnergyNormal, KineticModule, MotionModule, PostureModule, StatusModule, StopModule, WorkModule}};
use smash::lib::lua_const::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

mod model {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/movement_trial_model.rs"));
}
use model::{Crossing, Direction, Operation, Point};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TRACKING: AtomicBool = AtomicBool::new(false);
static TRACE_COUNT: AtomicUsize = AtomicUsize::new(0);
static CONTEXT_COUNT: AtomicUsize = AtomicUsize::new(0);
static RULE_COUNT: AtomicUsize = AtomicUsize::new(0);
static LAST_CONTEXT: LazyLock<Mutex<Option<(u32, i32, i32, u32)>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Clone, Copy, PartialEq)]
struct Event {
    frame: f32,
    operation: Operation,
    x: f32,
    y: f32,
    direction: Direction,
    stall: Option<(f32, f32)>,
}

struct Stall {
    address: usize,
    kinetic: i32,
    original: f32,
    suspended: bool,
    start_y: f32,
    samples: u8,
}

struct Visit {
    target: RuntimeTarget,
    accessor: usize,
    boid: u32,
    status: i32,
    motion: u64,
    event: Event,
    crossing: Crossing,
    stall_crossing: Crossing,
    stall: Option<Stall>,
    cancelled: bool,
    impulse_sample: Option<f32>,
}

static VISIT: LazyLock<Mutex<Option<Visit>>> = LazyLock::new(|| Mutex::new(None));

pub(super) fn install() {
    let enabled = crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("movementtrial");
    ENABLED.store(enabled, Ordering::Release);
    crate::slight::diag::note(format!("MOVEMENT_DIAG version=2.2 enabled={enabled}"));
}

pub(super) fn note_rules(rules: &[HitboxRule]) {
    ACTIVE.store(rules.iter().any(|rule| rule.category == CAT_MOVEMENT_TRIAL), Ordering::Release);
    for rule in rules.iter().filter(|rule| rule.category == CAT_MOVEMENT_TRIAL) {
        if RULE_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 24).then_some(n + 1)).is_ok() {
            crate::slight::diag::note(format!("MOVEMENT_DIAG rule kind={:?} slots={:?} motion={:#x} id={:?} inject={:?}",
                rule.fighter_kind, rule.costume_slots, rule.motion, rule.hitbox_id, rule.inject));
        }
    }
}

fn event_for(target: RuntimeTarget, motion: u64) -> Result<Event, &'static str> {
    let rules = RULES.lock();
    let mut trial = None;
    for rule in rules.iter().filter(|rule| rule.motion == motion
        && target.matches(rule.fighter_kind, rule.costume_slots.as_deref())) {
        if matches!(rule.category, CAT_SPEED | CAT_SPEED_EX | CAT_ADD_SPEED_NO_LIMIT
            | CAT_CLR_SPEED | CAT_CHANGE_KINETIC | CAT_KINETIC_ADD_SPEED
            | CAT_KINETIC_CLEAR_SPEED_ALL | CAT_KINETIC_SUSPEND_ENERGY
            | CAT_KINETIC_RESUME_ENERGY | CAT_KINETIC_ENABLE_ENERGY | CAT_KINETIC_UNABLE_ENERGY
            | CAT_SET_AIR | CAT_KINETIC_SET_CONSIDER_GROUND_FRICTION) {
            return Err("conflicting_kinetic_rule");
        }
        if rule.category != CAT_MOVEMENT_TRIAL { continue; }
        if trial.is_some() || rule.hitbox_id != Some(1)
            || rule.costume_slots.as_ref().map(Vec::len) != Some(1) { return Err("duplicate_or_invalid_scope"); }
        let injection = rule.inject.as_ref().ok_or("missing_injection")?;
        if injection.command.as_deref() != Some("MOVEMENT_TRIAL_V2")
            || !injection.frame.is_finite() || !(1.0..=9999.0).contains(&injection.frame)
            || injection.frame.fract() != 0.0 { return Err("invalid_command_or_frame"); }
        let [LuaArg::Int(code), LuaArg::Num(x), LuaArg::Num(y), LuaArg::Int(dir), LuaArg::Int(start), LuaArg::Int(end)] = injection.args.as_slice() else { return Err("invalid_args"); };
        let direction = match *dir { 0 => Direction::World, 1 => Direction::Facing, _ => return Err("invalid_direction") };
        let point = Point {
            frame: injection.frame as u32 + 1,
            operation: Operation::from_code(*code).ok_or("invalid_operation")?,
            x: *x, y: *y, direction,
            stall: *start != 0 || *end != 0,
            stall_start: u32::try_from(*start).map_err(|_| "invalid_start")?,
            stall_end: u32::try_from(*end).map_err(|_| "invalid_end")?,
        };
        if !point.valid() { return Err("invalid_point"); }
        trial = Some(Event { frame: injection.frame, operation: point.operation, x: *x, y: *y,
            direction, stall: point.stall.then(|| ((point.stall_start - 1) as f32, point.stall_end as f32)) });
    }
    trial.ok_or("no_matching_rule")
}

unsafe fn gravity(boma: *mut BattleObjectModuleAccessor) -> *mut app::KineticEnergy {
    KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) as *mut app::KineticEnergy
}

unsafe fn active_gravity(boma: *mut BattleObjectModuleAccessor, p: *mut app::KineticEnergy) -> bool {
    !p.is_null() && KineticEnergy::is_enable(p)
        && !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY)
}

fn trace(message: String) {
    if TRACE_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 128).then_some(n + 1)).is_ok() {
        crate::slight::diag::note(message);
    }
}

impl Visit {
    unsafe fn same(&self, boma: *mut BattleObjectModuleAccessor, target: RuntimeTarget) -> bool {
        self.target == target && self.accessor == boma as usize
            && self.boid == (*boma).battle_object_id
            && self.status == StatusModule::status_kind(boma)
            && self.motion == MotionModule::motion_kind(boma)
    }

    unsafe fn start_stall(&mut self, boma: *mut BattleObjectModuleAccessor) {
        let p = gravity(boma);
        if !active_gravity(boma, p) {
            trace("MOVEMENT_STALL result=gravity_disabled_or_missing".into());
            return;
        }
        let original = FighterKineticEnergyGravity::get_accel(p.cast());
        if !original.is_finite() || original >= 0.0 || original < -2.0 {
            trace(format!("MOVEMENT_STALL result=unexpected_accel original={original}"));
            return;
        }
        let speed = KineticEnergy::get_speed_y(p);
        if !speed.is_finite() { return; }
        let _guard = InjectGuard::new();
        // On the cape the native status restores acceleration each tick. Test
        // suspension instead, leaving the engine's acceleration untouched.
        let suspended = self.target.fighter_kind == *FIGHTER_KIND_MARIOD
            && self.motion == smash::phx::Hash40::new("special_air_s").hash
            && KineticModule::get_kinetic_type(boma) == *FIGHTER_KINETIC_TYPE_UNIQ;
        if suspended {
            KineticModule::suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
            if !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) {
                trace("MOVEMENT_STALL result=suspend_unconfirmed".into());
                return;
            }
        } else {
            // Do not fall back to the known ineffective acceleration method on the cape.
            if self.target.fighter_kind == *FIGHTER_KIND_MARIOD {
                trace("MOVEMENT_STALL result=unexpected_cape_kinetic".into());
                return;
            }
            FighterKineticEnergyGravity::set_accel(p.cast(), 0.0);
            if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() != 0 {
                trace("MOVEMENT_STALL result=accel_write_unconfirmed".into());
                return;
            }
        }
        FighterKineticEnergyGravity::set_speed(p.cast(), 0.0);
        let start_y = PostureModule::pos(boma).as_ref().map(|pos| pos.y).unwrap_or(f32::NAN);
        self.stall = Some(Stall { address: p as usize, kinetic: KineticModule::get_kinetic_type(boma), original, suspended, start_y, samples: 0 });
        trace(format!("MOVEMENT_STALL phase=begin kind={} motion={:#x} frame={} method={} accel_before={original} accel_after={} y_before={speed} y_after={} pos_y={start_y}",
            self.target.fighter_kind, self.motion, MotionModule::frame(boma),
            if suspended { "suspend" } else { "accel" },
            FighterKineticEnergyGravity::get_accel(p.cast()), KineticEnergy::get_speed_y(p)));
    }

    unsafe fn restore(&mut self, boma: *mut BattleObjectModuleAccessor, reason: &str) {
        let Some(stall) = self.stall.take() else { return; };
        let p = gravity(boma);
        let result = if p as usize != stall.address || p.is_null()
            || KineticModule::get_kinetic_type(boma) != stall.kinetic {
            "context_changed_no_restore"
        } else if stall.suspended {
            if !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) {
                "engine_resumed_no_restore"
            } else {
                let _guard = InjectGuard::new();
                KineticModule::resume_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
                if !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) {
                    "resumed"
                } else { "resume_unconfirmed" }
            }
        } else if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() != 0 {
            "engine_changed_no_restore"
        } else {
            let _guard = InjectGuard::new();
            FighterKineticEnergyGravity::set_accel(p.cast(), stall.original);
            if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() == stall.original.to_bits() {
                "restored"
            } else { "restore_unconfirmed" }
        };
        let pos_y = PostureModule::pos(boma).as_ref().map(|pos| pos.y).unwrap_or(f32::NAN);
        trace(format!("MOVEMENT_STALL phase=end reason={reason} result={result} kind={} motion={:#x} frame={} original={} pos_y={pos_y} delta_y={}",
            self.target.fighter_kind, self.motion, MotionModule::frame(boma), stall.original, pos_y - stall.start_y));
    }

    unsafe fn sample(&mut self, boma: *mut BattleObjectModuleAccessor) {
        let Some(stall) = self.stall.as_mut() else { return; };
        let p = gravity(boma);
        let intact = !p.is_null() && p as usize == stall.address
            && KineticEnergy::is_enable(p)
            && KineticModule::get_kinetic_type(boma) == stall.kinetic
            && if stall.suspended {
                KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY)
            } else {
                active_gravity(boma, p) && FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() == 0
            };
        if !intact {
            self.restore(boma, "engine_changed");
            // A failed stall must not cancel the independently scheduled impulse.
            return;
        }
        if stall.samples < 3 {
            stall.samples += 1;
            let y = KineticEnergy::get_speed_y(p);
            let total = KineticModule::get_sum_speed_y(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL);
            let pos = PostureModule::pos(boma).as_ref().map(|p| p.y).unwrap_or(f32::NAN);
            trace(format!("MOVEMENT_STALL phase=sample frame={} gravity_y={y} all_y={total} pos_y={pos} suspended={} accel={}", MotionModule::frame(boma),
                KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY),
                FighterKineticEnergyGravity::get_accel(p.cast())));
        }
    }
}

pub(super) unsafe fn end(boma: *mut BattleObjectModuleAccessor) {
    if !TRACKING.load(Ordering::Acquire) { return; }
    let Some(target) = rule_target(boma) else { return; };
    if app::sv_battle_object::module_accessor((*boma).battle_object_id) != boma { return; }
    let Some(mut slot) = VISIT.try_lock() else { return; };
    if slot.as_ref().is_some_and(|visit| visit.same(boma, target)) {
        if let Some(mut visit) = slot.take() { visit.restore(boma, "status_end"); }
        TRACKING.store(false, Ordering::Release);
    }
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if !ENABLED.load(Ordering::Acquire) { return; }
    let active = ACTIVE.load(Ordering::Acquire);
    if !active && !TRACKING.load(Ordering::Acquire) { return; }
    let Some(target) = rule_target(boma) else { return; };
    let entry = WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_ENTRY_ID);
    let boid = (*boma).battle_object_id;
    let valid_accessor = app::sv_battle_object::module_accessor(boid) == boma;
    // Observe both player slots on the experimental cape without widening write eligibility.
    if active && target.fighter_kind == *FIGHTER_KIND_MARIOD && valid_accessor {
        let motion = MotionModule::motion_kind(boma);
        if motion == smash::phx::Hash40::new("special_air_s").hash {
            let frame = MotionModule::frame(boma);
            let status = StatusModule::status_kind(boma);
            let situation = StatusModule::situation_kind(boma);
            if frame.is_finite() && frame >= 0.0 {
                let key = (boid, status, situation, frame as u32 / 5);
                let changed = LAST_CONTEXT.try_lock().map(|mut last| {
                    let changed = *last != Some(key);
                    *last = Some(key);
                    changed
                }).unwrap_or(false);
                if changed && CONTEXT_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 80).then_some(n + 1)).is_ok() {
                    let p = gravity(boma);
                    let enabled = !p.is_null() && KineticEnergy::is_enable(p);
                    let suspended = KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
                    let accel = if p.is_null() { f32::NAN } else { FighterKineticEnergyGravity::get_accel(p.cast()) };
                    let gy = if p.is_null() { f32::NAN } else { KineticEnergy::get_speed_y(p) };
                    let rule = match event_for(target, motion) { Ok(_) => "matched", Err(reason) => reason };
                    crate::slight::diag::note(format!("MOVEMENT_DIAG cape entry={entry} costume={} status={status:#x} expected_status={:#x} situation={situation} expected_air={} frame={frame} training={} stop={} changing={} kinetic={} gravity_enabled={enabled} gravity_suspended={suspended} accel={accel} gravity_y={gy} rule={rule}",
                        target.costume, *FIGHTER_STATUS_KIND_SPECIAL_S, *SITUATION_KIND_AIR,
                        app::smashball::is_training_mode(), StopModule::is_stop(boma), StatusModule::is_changing(boma),
                        KineticModule::get_kinetic_type(boma)));
                }
            }
        }
    }
    if entry != 0 || !valid_accessor { return; }
    let motion = MotionModule::motion_kind(boma);
    let status = StatusModule::status_kind(boma);
    let frame = MotionModule::frame(boma);
    let supported = model::MOVES.iter().any(|name| model::supports_move(target.fighter_kind, name)
        && smash::phx::Hash40::new(name).hash == motion
        && if *name == "special_air_s" { status == *FIGHTER_STATUS_KIND_SPECIAL_S }
            else { status == *FIGHTER_STATUS_KIND_ATTACK_AIR });
    let eligible = supported && app::smashball::is_training_mode()
        && StatusModule::situation_kind(boma) == *SITUATION_KIND_AIR;
    let stopped = StopModule::is_stop(boma) || StatusModule::is_changing(boma);
    let event = if active && eligible { event_for(target, motion).ok() } else { None };
    let Some(mut slot) = VISIT.try_lock() else { return; };
    if slot.as_ref().is_some_and(|v| !v.same(boma, target)) {
        if slot.as_ref().is_some_and(|v| v.stall.is_some()) {
            trace("MOVEMENT_STALL result=identity_or_status_changed_no_restore".into());
        }
        *slot = None;
    }
    if stopped || !frame.is_finite() || frame < 0.0 { return; }
    if !eligible {
        if let Some(mut v) = slot.take() { v.restore(boma, "left_air"); }
        TRACKING.store(false, Ordering::Release);
        return;
    }
    if slot.is_none() {
        let Some(event) = event else { TRACKING.store(false, Ordering::Release); return; };
        *slot = Some(Visit { target, accessor: boma as usize, boid, status, motion, event,
            crossing: Crossing::default(), stall_crossing: Crossing::default(), stall: None, cancelled: false, impulse_sample: None });
    }
    TRACKING.store(true, Ordering::Release);
    let visit = slot.as_mut().unwrap();
    if event != Some(visit.event) {
        visit.restore(boma, "rule_changed");
        visit.cancelled = true;
    }
    if visit.cancelled { return; }
    if let Some(previous_frame) = visit.impulse_sample.take() {
        let all_x = KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL);
        let pos_x = PostureModule::pos(boma).as_ref().map(|pos| pos.x).unwrap_or(f32::NAN);
        trace(format!("MOVEMENT_TRIAL_NEXT previous_frame={previous_frame} frame={frame} all_x={all_x} pos_x={pos_x}"));
    }
    let event = visit.event;
    if let Some((start, end)) = event.stall {
        if frame >= end { visit.restore(boma, "range_end"); }
        let due = visit.stall_crossing.observe(frame, Some(start), false);
        if due && frame < end { visit.start_stall(boma); }
        visit.sample(boma);
    }
    if !visit.cancelled && visit.crossing.observe(frame, Some(event.frame), false)
        && event.operation != Operation::None {
        apply(boma, target, motion, frame, event);
        visit.impulse_sample = Some(frame);
    }
}

unsafe fn apply(boma: *mut BattleObjectModuleAccessor, target: RuntimeTarget, motion: u64, frame: f32, event: Event) {
    let _guard = InjectGuard::new();
    let lr = PostureModule::lr(boma);
    let Some(x) = model::effective_x(event.operation, event.direction, event.x, lr) else { return; };
    let reserve = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN;
    let all = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL;
    let before = (KineticModule::get_sum_speed_x(boma, reserve), KineticModule::get_sum_speed_y(boma, reserve));
    let total_before = (KineticModule::get_sum_speed_x(boma, all), KineticModule::get_sum_speed_y(boma, all));
    let control = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL) as *mut app::KineticEnergy;
    let gravity = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) as *mut app::KineticEnergy;
    let enabled = |p: *mut app::KineticEnergy| !p.is_null() && KineticEnergy::is_enable(p);
    let energy_xy = |p: *mut app::KineticEnergy| {
        if enabled(p) { (KineticEnergy::get_speed_x(p), KineticEnergy::get_speed_y(p)) }
        else { (f32::NAN, f32::NAN) }
    };
    let control_before = energy_xy(control);
    let gravity_before = energy_xy(gravity);
    let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP) as *mut app::KineticEnergy;
    let motion_energy = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_MOTION) as *mut app::KineticEnergy;
    let stop_before = energy_xy(stop);
    let motion_before = energy_xy(motion_energy);
    let result = match event.operation {
        Operation::Add => {
            KineticModule::add_speed(boma, &smash::phx::Vector3f { x, y: event.y, z: 0.0 });
            "called"
        }
        Operation::Clear => {
            KineticModule::clear_speed_all(boma);
            "called"
        }
        Operation::SetGravityY if enabled(gravity) => {
            FighterKineticEnergyGravity::set_speed(gravity.cast(), event.y);
            "called"
        }
        Operation::SetControlX if enabled(control) => {
            let y = KineticEnergy::get_speed_y(control);
            if !y.is_finite() { "invalid_control_speed" } else {
                // Native setter reads 16 bytes, not just Vector2f.
                #[repr(C, align(16))]
                struct Speed(smash::phx::Vector2f, [f32; 2]);
                let speed = Speed(smash::phx::Vector2f { x, y }, [0.0; 2]);
                KineticEnergyNormal::set_speed(control.cast(), &speed.0);
                "called"
            }
        }
        Operation::MultiplyEnergies if enabled(control) && enabled(gravity) && control != gravity => {
            KineticEnergy::mul_speed(control, &smash::phx::Vector3f { x, y: 1.0, z: 1.0 });
            KineticEnergy::mul_speed(gravity, &smash::phx::Vector3f { x: 1.0, y: event.y, z: 1.0 });
            "called"
        }
        _ => "energy_disabled_or_missing",
    };
    let control_after = energy_xy(control);
    let gravity_after = energy_xy(gravity);
    let stop_after = energy_xy(stop);
    let motion_after = energy_xy(motion_energy);
    let pos_x = PostureModule::pos(boma).as_ref().map(|pos| pos.x).unwrap_or(f32::NAN);
    let after = (KineticModule::get_sum_speed_x(boma, reserve), KineticModule::get_sum_speed_y(boma, reserve));
    let total_after = (KineticModule::get_sum_speed_x(boma, all), KineticModule::get_sum_speed_y(boma, all));
    if TRACE_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 64).then_some(n + 1)).is_ok() {
        crate::slight::diag::note(format!("MOVEMENT_TRIAL kind={} costume={} motion={motion:#x} frame={frame} operation={:?} result={result} lr={lr} x={x} y={} MAIN_before={before:?} MAIN_after={after:?} ALL_before={total_before:?} ALL_after={total_after:?} CONTROL_before={control_before:?} CONTROL_after={control_after:?} GRAVITY_before={gravity_before:?} GRAVITY_after={gravity_after:?} STOP_before={stop_before:?} STOP_after={stop_after:?} MOTION_before={motion_before:?} MOTION_after={motion_after:?} pos_x={pos_x}",
            target.fighter_kind, target.costume, event.operation, event.y));
    }
}
