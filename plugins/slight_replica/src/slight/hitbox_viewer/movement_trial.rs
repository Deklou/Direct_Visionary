use super::*;
use smash::app::{self, BattleObjectModuleAccessor, lua_bind::{FighterKineticEnergyGravity, KineticEnergy, KineticEnergyNormal, KineticModule, MotionModule, PostureModule, StatusModule, StopModule}};
use smash::lib::lua_const::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

mod model {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/movement_trial_model.rs"));
}
use model::{Action, Direction, FallSpeeds, Operation, Point, Schedule};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TRACKING: AtomicBool = AtomicBool::new(false);
static TRACE_COUNT: AtomicUsize = AtomicUsize::new(0);
static RULE_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct Brake {
    address: usize,
    original: f32,
    applied: f32,
}

struct Stall {
    point: Point,
    address: usize,
    kinetic: i32,
    original: f32,
    applied: f32,
    suspended: bool,
    scale_native: bool,
    start_frame: f32,
    end_frame: u32,
    getter_reads: u32,
    fast_fall_clamps: u32,
    fall_cap: Option<(FallSpeeds, FallSpeeds)>,
    brake: Option<Brake>,
    start_y: f32,
    samples: u8,
}

struct Visit {
    target: RuntimeTarget,
    accessor: usize,
    boid: u32,
    status: i32,
    motion: u64,
    events: Vec<Point>,
    schedule: Schedule,
    stall: Option<Stall>,
    cancelled: bool,
    impulse_sample: Option<f32>,
}

static VISITS: LazyLock<Mutex<HashMap<u32, Visit>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

struct AirUse {
    target: RuntimeTarget,
    accessor: usize,
    motions: HashSet<u64>,
}
static AIR_USES: LazyLock<Mutex<HashMap<u32, AirUse>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static AIR_TRACKING: AtomicBool = AtomicBool::new(false);

// Preserve usage through status changes, but never across a landing or object identity change.
fn update_air_use(boid: u32, target: RuntimeTarget, accessor: usize, reset: bool) {
    if !AIR_TRACKING.load(Ordering::Acquire) { return; }
    let mut uses = AIR_USES.lock();
    if reset || uses.get(&boid).is_some_and(|u| u.target != target || u.accessor != accessor) {
        uses.remove(&boid);
    }
    AIR_TRACKING.store(!uses.is_empty(), Ordering::Release);
}

unsafe fn air_use_available(boid: u32, target: RuntimeTarget, accessor: usize, motion: u64, once: bool) -> bool {
    let mut uses = AIR_USES.lock();
    if uses.len() >= 32 && !uses.contains_key(&boid) {
        uses.retain(|id, u| app::sv_battle_object::is_active(*id)
            && app::sv_battle_object::module_accessor(*id) as usize == u.accessor);
        if uses.len() >= 32 { return false; }
    }
    let u = uses.entry(boid).or_insert_with(|| AirUse { target, accessor, motions: HashSet::new() });
    AIR_TRACKING.store(true, Ordering::Release);
    (!once || !u.motions.contains(&motion)) && (u.motions.len() < 64 || u.motions.contains(&motion))
}

fn record_air_use(boid: u32, motion: u64) {
    if let Some(u) = AIR_USES.lock().get_mut(&boid) { u.motions.insert(motion); }
}

pub(super) fn install() {
    let enabled = crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("movementtrial");
    if enabled { skyline::install_hooks!(hook_gravity_update); }
    ENABLED.store(enabled, Ordering::Release);
    crate::slight::diag::note(format!("MOVEMENT_DIAG version=10 enabled={enabled}"));
}

pub(super) fn note_rules(rules: &[HitboxRule]) {
    ACTIVE.store(rules.iter().any(|rule| rule.category == CAT_MOVEMENT_TRIAL), Ordering::Release);
    for rule in rules.iter().filter(|rule| rule.category == CAT_MOVEMENT_TRIAL) {
        if RULE_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 96).then_some(n + 1)).is_ok() {
            crate::slight::diag::note(format!("MOVEMENT_DIAG rule kind={:?} slots={:?} motion={:#x} id={:?} inject={:?}",
                rule.fighter_kind, rule.costume_slots, rule.motion, rule.hitbox_id, rule.inject));
        }
    }
}

fn events_for(target: RuntimeTarget, motion: u64) -> Result<Vec<Point>, &'static str> {
    let rules = RULES.lock();
    events_from_rules(&rules, target, motion)
}

pub(super) fn events_from_rules(rules: &[HitboxRule], target: RuntimeTarget, motion: u64) -> Result<Vec<Point>, &'static str> {
    let mut events = Vec::new();
    let mut scope = None;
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
        let id = rule.hitbox_id.ok_or("missing_id")?;
        let slots = rule.costume_slots.as_deref().filter(|s| !s.is_empty()).ok_or("missing_scope")?;
        if rule.fighter_kind.is_none() || scope.is_some_and(|old| old != slots)
            || events.len() >= model::MAX_EVENTS || !(1..=model::MAX_EVENTS as u64).contains(&id)
            || events.iter().any(|(old, _)| *old == id) { return Err("duplicate_or_invalid_scope"); }
        scope = Some(slots);
        let injection = rule.inject.as_ref().ok_or("missing_injection")?;
        let (args, fall_speed_cap, horizontal_brake, keep_initial_y) = match (injection.command.as_deref(), injection.args.as_slice()) {
            (Some("MOVEMENT_TRIAL_V3"), args) if args.len() == 9 => (args, None, None, false),
            (Some("MOVEMENT_TRIAL_V4"), [args @ .., LuaArg::Num(cap)]) if args.len() == 9
                && model::valid_fall_cap(*cap) && model::fall_cap_supported(target.fighter_kind, motion) => (args, Some(*cap), None, false),
            (Some("MOVEMENT_TRIAL_V5"), [args @ .., LuaArg::Num(cap), LuaArg::Num(brake)]) if args.len() == 9
                && (*cap == 0.0 || (model::valid_fall_cap(*cap) && model::fall_cap_supported(target.fighter_kind, motion)))
                && model::valid_horizontal_brake(*brake) && model::horizontal_brake_supported(motion) =>
                    (args, (*cap != 0.0).then_some(*cap), Some(*brake), false),
            (Some("MOVEMENT_TRIAL_V6"), [args @ .., LuaArg::Num(cap), LuaArg::Num(brake), LuaArg::Int(keep)]) if args.len() == 9
                && (*cap == 0.0 || (model::valid_fall_cap(*cap) && model::fall_cap_supported(target.fighter_kind, motion)))
                && (*brake == -1.0 || (model::valid_horizontal_brake(*brake) && model::horizontal_brake_supported(motion)))
                && matches!(*keep, 0 | 1) => (args, (*cap != 0.0).then_some(*cap), (*brake != -1.0).then_some(*brake), *keep == 1),
            _ => return Err("invalid_command_or_physics"),
        };
        if !injection.frame.is_finite() || !(1.0..=9999.0).contains(&injection.frame)
            || injection.frame.fract() != 0.0 { return Err("invalid_command_or_frame"); }
        let [LuaArg::Int(code), LuaArg::Num(x), LuaArg::Num(y), LuaArg::Int(dir),
            LuaArg::Int(start), LuaArg::Int(end), LuaArg::Int(percent), LuaArg::Num(initial_y),
            LuaArg::Int(once)] = args else { return Err("invalid_args"); };
        let direction = match *dir { 0 => Direction::World, 1 => Direction::Facing, _ => return Err("invalid_direction") };
        let once_per_airtime = match *once { 0 => false, 1 => true, _ => return Err("invalid_once") };
        let point = Point {
            frame: injection.frame as u32 + 1,
            operation: Operation::from_code(*code).ok_or("invalid_operation")?,
            x: *x, y: *y, direction,
            stall: *start != 0 || *end != 0,
            stall_start: u32::try_from(*start).map_err(|_| "invalid_start")?,
            stall_end: u32::try_from(*end).map_err(|_| "invalid_end")?,
            gravity_percent: u32::try_from(*percent).map_err(|_| "invalid_gravity")?,
            initial_y: *initial_y, once_per_airtime, fall_speed_cap, horizontal_brake, keep_initial_y,
        };
        events.push((id, point));
    }
    events.sort_by_key(|(id, _)| *id);
    let points: Vec<_> = events.into_iter().map(|(_, p)| p).collect();
    if !model::valid_points(&points) { return Err("invalid_or_empty_schedule"); }
    Ok(points)
}

unsafe fn gravity(boma: *mut BattleObjectModuleAccessor) -> *mut app::KineticEnergy {
    KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) as *mut app::KineticEnergy
}

unsafe fn active_gravity(boma: *mut BattleObjectModuleAccessor, p: *mut app::KineticEnergy) -> bool {
    !p.is_null() && KineticEnergy::is_enable(p)
        && !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY)
}

unsafe fn fall_speeds(p: *mut app::KineticEnergy) -> FallSpeeds {
    FallSpeeds {
        stable: FighterKineticEnergyGravity::get_stable_speed(p.cast()),
        limit: FighterKineticEnergyGravity::get_limit_speed(p.cast()),
    }
}

unsafe fn restore_fall_speeds(p: *mut app::KineticEnergy, original: FallSpeeds, applied: FallSpeeds) {
    let current = fall_speeds(p);
    if current.stable.to_bits() == applied.stable.to_bits() {
        FighterKineticEnergyGravity::set_stable_speed(p.cast(), original.stable);
    }
    if current.limit.to_bits() == applied.limit.to_bits() {
        FighterKineticEnergyGravity::set_limit_speed(p.cast(), original.limit);
    }
}

// The pinned skyline-smash binding declares get_brake as f32, but the
// 13.0.5 implementation returns a pointer. The setter copies all 16 bytes.
extern "C" {
    #[link_name = "\u{1}_ZN3app8lua_bind35KineticEnergyNormal__get_brake_implEPNS_19KineticEnergyNormalE"]
    fn normal_brake_ptr(energy: *mut app::KineticEnergyNormal) -> *const [u32; 4];
}

unsafe fn control(boma: *mut BattleObjectModuleAccessor) -> *mut app::KineticEnergy {
    KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL) as *mut app::KineticEnergy
}

unsafe fn active_control(boma: *mut BattleObjectModuleAccessor, p: *mut app::KineticEnergy) -> bool {
    !p.is_null() && KineticEnergy::is_enable(p)
        && !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL)
}

unsafe fn control_brake(p: *mut app::KineticEnergy) -> Option<[u32; 4]> {
    if p.is_null() { return None; }
    let raw = normal_brake_ptr(p.cast());
    if raw.is_null() { return None; }
    Some(raw.read_unaligned())
}

unsafe fn set_control_brake_x(p: *mut app::KineticEnergy, x: f32) -> bool {
    let Some(raw) = control_brake(p) else { return false; };
    #[repr(C, align(16))]
    struct BrakeVector(smash::phx::Vector2f, [u32; 2]);
    let value = BrakeVector(smash::phx::Vector2f { x, y: f32::from_bits(raw[1]) }, [raw[2], raw[3]]);
    KineticEnergyNormal::set_brake(p.cast(), &value.0);
    control_brake(p).is_some_and(|r| r[0] == x.to_bits())
}

fn trace(message: String) {
    if TRACE_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 768).then_some(n + 1)).is_ok() {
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

    unsafe fn start_stall(&mut self, boma: *mut BattleObjectModuleAccessor, point: Point) -> bool {
        if self.stall.is_some() { return false; }
        let p = gravity(boma);
        if !active_gravity(boma, p) {
            trace("MOVEMENT_STALL result=gravity_disabled_or_missing".into());
            return false;
        }
        let original = FighterKineticEnergyGravity::get_accel(p.cast());
        if !original.is_finite() || original >= 0.0 || original < -2.0 {
            trace(format!("MOVEMENT_STALL result=unexpected_accel original={original}"));
            return false;
        }
        let speed = KineticEnergy::get_speed_y(p);
        if !speed.is_finite() { return false; }
        let fall_cap = if let Some(cap) = point.fall_speed_cap {
            let original = fall_speeds(p);
            let Some(applied) = original.capped(cap) else {
                trace("MOVEMENT_STALL result=unexpected_fall_speeds".into());
                return false;
            };
            Some((original, applied))
        } else { None };
        let brake = if let Some(applied) = point.horizontal_brake {
            let c = control(boma);
            if self.status != *FIGHTER_STATUS_KIND_ATTACK_AIR
                || KineticModule::get_kinetic_type(boma) != *FIGHTER_KINETIC_TYPE_MOTION_FALL
                || !active_control(boma, c) {
                trace("MOVEMENT_BRAKE result=unsupported_control_context".into());
                return false;
            }
            let Some(raw) = control_brake(c) else { return false; };
            let original = f32::from_bits(raw[0]);
            if !original.is_finite() || !(0.0..=1.0).contains(&original) {
                trace(format!("MOVEMENT_BRAKE result=unexpected_original original={original}"));
                return false;
            }
            Some(Brake { address: c as usize, original, applied })
        } else { None };
        let _guard = InjectGuard::new();
        let cape = self.target.fighter_kind == *FIGHTER_KIND_MARIOD
            && self.motion == smash::phx::Hash40::new("special_air_s").hash;
        let cape_context = cape && self.status == *FIGHTER_STATUS_KIND_SPECIAL_S
            && KineticModule::get_kinetic_type(boma) == *FIGHTER_KINETIC_TYPE_UNIQ;
        if cape && !cape_context {
            trace("MOVEMENT_STALL result=unexpected_cape_kinetic".into());
            return false;
        }
        // Keep the validated suspension path for a true stationary cape stall.
        // Partial gravity or vertical movement requires an active gravity energy.
        let suspended = cape_context && point.can_suspend(&self.events);
        let applied = if point.gravity_percent == 0 { 0.0 } else { original * point.gravity_percent as f32 / 100.0 };
        if suspended {
            KineticModule::suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
            if !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY) {
                trace("MOVEMENT_STALL result=suspend_unconfirmed".into());
                return false;
            }
        } else {
            FighterKineticEnergyGravity::set_accel(p.cast(), applied);
            if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() != applied.to_bits() {
                trace("MOVEMENT_STALL result=accel_write_unconfirmed".into());
                return false;
            }
        }
        if let Some((before, after)) = fall_cap {
            FighterKineticEnergyGravity::set_stable_speed(p.cast(), after.stable);
            FighterKineticEnergyGravity::set_limit_speed(p.cast(), after.limit);
            if !fall_speeds(p).matches(after) {
                restore_fall_speeds(p, before, after);
                if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() == applied.to_bits() {
                    FighterKineticEnergyGravity::set_accel(p.cast(), original);
                }
                trace("MOVEMENT_STALL result=fall_cap_write_unconfirmed".into());
                return false;
            }
            trace(format!("MOVEMENT_FALL_CAP phase=begin boid={} original={before:?} applied={after:?}", self.boid));
        }
        let start_y = PostureModule::pos(boma).as_ref().map(|pos| pos.y).unwrap_or(f32::NAN);
        self.stall = Some(Stall { point, address: p as usize, kinetic: KineticModule::get_kinetic_type(boma),
            original, applied, suspended, scale_native: cape_context && !suspended,
            start_frame: MotionModule::frame(boma), end_frame: point.stall_end, getter_reads: 0, fast_fall_clamps: 0, fall_cap, brake, start_y, samples: 0 });
        if let Some(b) = brake {
            let c = control(boma);
            if c as usize != b.address || !set_control_brake_x(c, b.applied) {
                self.restore(boma, "brake_write_unconfirmed");
                return false;
            }
            trace(format!("MOVEMENT_BRAKE phase=begin boid={} frame={} original={} applied={} control_x={}",
                self.boid, MotionModule::frame(boma), b.original, b.applied, KineticEnergy::get_speed_x(c)));
        }
        if !point.keep_initial_y { FighterKineticEnergyGravity::set_speed(p.cast(), point.initial_y); }
        trace(format!("MOVEMENT_STALL phase=begin boid={} kind={} costume={} motion={:#x} frame={} method={} percent={} initial_y={} keep_initial_y={} accel_before={original} accel_after={} y_before={speed} y_after={} pos_y={start_y}",
            self.boid, self.target.fighter_kind, self.target.costume, self.motion, MotionModule::frame(boma),
            if suspended { "suspend" } else if cape_context { "native_getter" } else { "accel" }, point.gravity_percent, point.initial_y, point.keep_initial_y,
            FighterKineticEnergyGravity::get_accel(p.cast()), KineticEnergy::get_speed_y(p)));
        if !point.keep_initial_y && KineticEnergy::get_speed_y(p) != point.initial_y {
            self.restore(boma, "initial_speed_unconfirmed");
            return false;
        }
        true
    }

    unsafe fn restore_brake(&self, boma: *mut BattleObjectModuleAccessor, brake: Brake, kinetic: i32, reason: &str) {
        let c = control(boma);
        let result = if c.is_null() || c as usize != brake.address || KineticModule::get_kinetic_type(boma) != kinetic {
            "context_changed_no_restore"
        } else if !control_brake(c).is_some_and(|r| r[0] == brake.applied.to_bits()) {
            "engine_changed_no_restore"
        } else {
            let _guard = InjectGuard::new();
            if set_control_brake_x(c, brake.original) { "restored" } else { "restore_unconfirmed" }
        };
        trace(format!("MOVEMENT_BRAKE phase=end boid={} reason={reason} result={result} frame={} original={}",
            self.boid, MotionModule::frame(boma), brake.original));
    }

    unsafe fn restore(&mut self, boma: *mut BattleObjectModuleAccessor, reason: &str) {
        let Some(stall) = self.stall.take() else { return; };
        if let Some(brake) = stall.brake { self.restore_brake(boma, brake, stall.kinetic, reason); }
        let p = gravity(boma);
        if let Some((original, applied)) = stall.fall_cap {
            if !p.is_null() && p as usize == stall.address
                && KineticModule::get_kinetic_type(boma) == stall.kinetic {
                let _guard = InjectGuard::new();
                restore_fall_speeds(p, original, applied);
                let current = fall_speeds(p);
                trace(format!("MOVEMENT_FALL_CAP phase=end boid={} reason={reason} restored={} current={current:?}",
                    self.boid, current.matches(original)));
            } else {
                trace(format!("MOVEMENT_FALL_CAP phase=end boid={} reason={reason} result=context_changed_no_restore", self.boid));
            }
        }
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
        } else if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() != stall.applied.to_bits() {
            "engine_changed_no_restore"
        } else {
            let _guard = InjectGuard::new();
            FighterKineticEnergyGravity::set_accel(p.cast(), stall.original);
            if FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() == stall.original.to_bits() {
                "restored"
            } else { "restore_unconfirmed" }
        };
        let pos_y = PostureModule::pos(boma).as_ref().map(|pos| pos.y).unwrap_or(f32::NAN);
        trace(format!("MOVEMENT_STALL phase=end reason={reason} result={result} boid={} kind={} costume={} motion={:#x} frame={} original={} pos_y={pos_y} delta_y={} getter_reads={} fast_fall_clamps={}",
            self.boid, self.target.fighter_kind, self.target.costume, self.motion, MotionModule::frame(boma), stall.original, pos_y - stall.start_y, stall.getter_reads, stall.fast_fall_clamps));
    }

    unsafe fn sample(&mut self, boma: *mut BattleObjectModuleAccessor) {
        if let Some((brake, kinetic)) = self.stall.as_ref().and_then(|s| s.brake.map(|b| (b, s.kinetic))) {
            let c = control(boma);
            if c as usize != brake.address || KineticModule::get_kinetic_type(boma) != kinetic
                || !active_control(boma, c) || !control_brake(c).is_some_and(|r| r[0] == brake.applied.to_bits()) {
                self.stall.as_mut().unwrap().brake = None;
                self.restore_brake(boma, brake, kinetic, "engine_changed");
            }
        }
        let Some(stall) = self.stall.as_mut() else { return; };
        let p = gravity(boma);
        let intact = !p.is_null() && p as usize == stall.address
            && KineticEnergy::is_enable(p)
            && KineticModule::get_kinetic_type(boma) == stall.kinetic
            && stall.fall_cap.is_none_or(|(_, applied)| fall_speeds(p).matches(applied))
            && if stall.suspended {
                KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY)
            } else {
                active_gravity(boma, p)
                    && FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() == stall.applied.to_bits()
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
            trace(format!("MOVEMENT_STALL phase=sample boid={} frame={} gravity_y={y} all_y={total} pos_y={pos} suspended={} accel={}", self.boid, MotionModule::frame(boma),
                KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY),
                FighterKineticEnergyGravity::get_accel(p.cast())));
        }
    }
}

// Only Dr. Mario's observed cape route needs the native getter override.
// It is owned by a successfully started gravity range, not by a global trait.
// 13.0.5: GRAVITY update, vtable +0x18. RESERVE_DIVE selects dive_speed_y
// instead of the normal acceleration/limit path. Run native physics first;
// clamp the live energy before its caller reads the resulting speed.
#[skyline::hook(offset = 0x6d5030)]
unsafe fn hook_gravity_update(p: *mut app::KineticEnergy, boma: *mut BattleObjectModuleAccessor) {
    original!()(p, boma);
    if !ENABLED.load(Ordering::Acquire) || !ACTIVE.load(Ordering::Acquire)
        || !TRACKING.load(Ordering::Acquire) || is_injecting()
        || boma.is_null() || p.is_null() { return; }
    let Some(target) = rule_target(boma) else { return; };
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid)
        || app::sv_battle_object::module_accessor(boid) != boma
        || StatusModule::is_changing(boma) || StopModule::is_stop(boma)
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_AIR
        || StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_ATTACK_AIR
        || KineticModule::get_kinetic_type(boma) != *FIGHTER_KINETIC_TYPE_MOTION_FALL
        || !smash::app::lua_bind::WorkModule::is_flag(boma, *FIGHTER_STATUS_WORK_ID_FLAG_RESERVE_DIVE)
        || gravity(boma) != p || !active_gravity(boma, p) { return; }
    let Some(mut visits) = VISITS.try_lock() else { return; };
    let Some(visit) = visits.get_mut(&boid) else { return; };
    if visit.cancelled || !visit.same(boma, target) { return; }
    let Some(stall) = visit.stall.as_mut() else { return; };
    let Some((_, applied)) = stall.fall_cap else { return; };
    if stall.address != p as usize || stall.suspended
        || stall.kinetic != *FIGHTER_KINETIC_TYPE_MOTION_FALL
        || !fall_speeds(p).matches(applied)
        || FighterKineticEnergyGravity::get_accel(p.cast()).to_bits() != stall.applied.to_bits() { return; }
    let frame = MotionModule::frame(boma);
    let speed = KineticEnergy::get_speed_y(p);
    let Some(value) = model::fast_fall_cap_value(speed, applied.limit, frame, stall.start_frame, stall.end_frame) else { return; };
    let _guard = InjectGuard::new();
    FighterKineticEnergyGravity::set_speed(p.cast(), value);
    let current = KineticEnergy::get_speed_y(p);
    if current.to_bits() == value.to_bits() {
        if stall.fast_fall_clamps == 0 {
            trace(format!("MOVEMENT_FAST_FALL phase=clamp boid={boid} frame={frame} before={speed} after={current}"));
        }
        stall.fast_fall_clamps = stall.fast_fall_clamps.saturating_add(1);
    } else {
        trace(format!("MOVEMENT_FAST_FALL result=unconfirmed boid={boid} frame={frame} before={speed} expected={value} current={current}"));
    }
}

pub(super) unsafe fn gravity_param(boma: *mut BattleObjectModuleAccessor, parent: u64, child: u64, base: f32) -> f32 {
    if parent != 0x0ba18057d9 || child != 0 || !TRACKING.load(Ordering::Acquire)
        || !ACTIVE.load(Ordering::Acquire) || is_injecting() || boma.is_null() { return base; }
    let Some(target) = rule_target(boma) else { return base; };
    if target.fighter_kind != *FIGHTER_KIND_MARIOD { return base; }
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid) || app::sv_battle_object::module_accessor(boid) != boma
        || StatusModule::is_changing(boma) || StatusModule::situation_kind(boma) != *SITUATION_KIND_AIR
        || StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_SPECIAL_S
        || MotionModule::motion_kind(boma) != 0xd2b3a620b { return base; }
    let Some(mut visits) = VISITS.try_lock() else { return base; };
    let Some(visit) = visits.get_mut(&boid) else { return base; };
    if visit.cancelled || !visit.same(boma, target) { return base; }
    let Some(stall) = visit.stall.as_mut() else { return base; };
    if !stall.scale_native || stall.suspended
        || KineticModule::get_kinetic_type(boma) != stall.kinetic { return base; }
    let p = gravity(boma);
    if p as usize != stall.address || !active_gravity(boma, p) { return base; }
    let frame = MotionModule::frame(boma);
    let Some(value) = model::gravity_getter_value(base, stall.original, stall.applied,
        frame, stall.start_frame, stall.end_frame) else { return base; };
    if stall.getter_reads == 0 {
        trace(format!("MOVEMENT_STALL phase=getter boid={boid} frame={frame} base={base} value={value}"));
    }
    stall.getter_reads = stall.getter_reads.saturating_add(1);
    value
}

pub(super) unsafe fn end(boma: *mut BattleObjectModuleAccessor) {
    if !TRACKING.load(Ordering::Acquire) { return; }
    let Some(target) = rule_target(boma) else { return; };
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid)
        || app::sv_battle_object::module_accessor(boid) != boma { return; }
    let Some(mut visits) = VISITS.try_lock() else { return; };
    if let Some(mut visit) = visits.remove(&boid) {
        if visit.same(boma, target) {
            visit.restore(boma, "status_end");
        } else if visit.stall.is_some() {
            trace(format!("MOVEMENT_STALL boid={boid} result=identity_or_status_changed_no_restore"));
        }
    }
    TRACKING.store(!visits.is_empty(), Ordering::Release);
}

#[cfg(feature = "shared-runtime")]
pub(crate) unsafe fn measure_stall(boma: *mut BattleObjectModuleAccessor) -> Option<(u32, f32, f32, f32)> {
    let target = rule_target(boma)?;
    let (start, original, applied, address) = {
        let visits = VISITS.try_lock()?;
        let visit = visits.get(&(*boma).battle_object_id)?;
        if !visit.same(boma, target) { return None; }
        let stall = visit.stall.as_ref()?;
        (stall.start_frame.to_bits(), stall.original, stall.applied, stall.address)
    };
    let p = gravity(boma);
    if p.is_null() || p as usize != address { return None; }
    Some((start, original, applied, FighterKineticEnergyGravity::get_accel(p.cast())))
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if !ENABLED.load(Ordering::Acquire) { return; }
    let active = ACTIVE.load(Ordering::Acquire);
    if !active && !TRACKING.load(Ordering::Acquire) && !AIR_TRACKING.load(Ordering::Acquire) { return; }
    let Some(target) = rule_target(boma) else { return; };
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid)
        || app::sv_battle_object::module_accessor(boid) != boma { return; }
    let motion = MotionModule::motion_kind(boma);
    let status = StatusModule::status_kind(boma);
    let frame = MotionModule::frame(boma);
    let situation = StatusModule::situation_kind(boma);
    let airborne = situation == *SITUATION_KIND_AIR;
    let reset_airtime = [*FIGHTER_STATUS_KIND_ENTRY, *FIGHTER_STATUS_KIND_DEAD,
        *FIGHTER_STATUS_KIND_REBIRTH].contains(&status)
        || crate::slight::frame_context::is_after_win();
    let eligible = model::valid_motion(motion)
        && (airborne || situation == *SITUATION_KIND_GROUND) && !reset_airtime;
    let stopped = StopModule::is_stop(boma) || StatusModule::is_changing(boma);
    update_air_use(boid, target, boma as usize, reset_airtime
        || situation == *SITUATION_KIND_GROUND || situation == *SITUATION_KIND_CLIFF);
    let events = if active && eligible { events_for(target, motion).ok() } else { None };
    let Some(mut visits) = VISITS.try_lock() else { return; };

    if visits.get(&boid).is_some_and(|visit| !visit.same(boma, target)) {
        if let Some(visit) = visits.remove(&boid) {
            if visit.stall.is_some() {
                trace(format!("MOVEMENT_STALL boid={boid} result=identity_or_status_changed_no_restore"));
            }
        }
    }
    TRACKING.store(!visits.is_empty(), Ordering::Release);
    if stopped || !frame.is_finite() || frame < 0.0 { return; }
    if !eligible {
        if let Some(mut visit) = visits.remove(&boid) { visit.restore(boma, "ineligible"); }
        TRACKING.store(!visits.is_empty(), Ordering::Release);
        return;
    }
    if !visits.contains_key(&boid) {
        let Some(events) = events.clone() else { return; };
        // Do not evict live visits with outstanding restorations.
        if visits.len() >= 32 {
            visits.retain(|id, v| app::sv_battle_object::is_active(*id)
                && app::sv_battle_object::module_accessor(*id) as usize == v.accessor);
            if visits.len() >= 32 { return; }
        }
        let schedule = Schedule::new(events.len());
        visits.insert(boid, Visit { target, accessor: boma as usize, boid, status, motion, events,
            schedule, stall: None, cancelled: false, impulse_sample: None });
    }
    TRACKING.store(true, Ordering::Release);
    let visit = visits.get_mut(&boid).unwrap();
    if visit.cancelled { return; }
    let Some(events) = events else {
        visit.restore(boma, "rule_changed");
        visit.cancelled = true;
        return;
    };
    if events != visit.events {
        if visit.stall.as_ref().is_some_and(|s| !events.iter().any(|p| p.same_stall(s.point))
            || s.point.can_suspend(&visit.events) != s.point.can_suspend(&events)) {
            visit.restore(boma, "rule_changed");
        }
        visit.schedule.reconcile(&visit.events, &events);
        visit.events = events;
    }
    if let Some(previous_frame) = visit.impulse_sample.take() {
        let all_x = KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL);
        let pos_x = PostureModule::pos(boma).as_ref().map(|pos| pos.x).unwrap_or(f32::NAN);
        trace(format!("MOVEMENT_TRIAL_NEXT boid={boid} previous_frame={previous_frame} frame={frame} all_x={all_x} pos_x={pos_x}"));
    }
    if !airborne { visit.restore(boma, "left_air"); }
    if visit.stall.as_ref().is_some_and(|s| frame >= s.end_frame as f32) {
        visit.restore(boma, "range_end");
    }
    visit.sample(boma);

    let due = visit.schedule.observe(&visit.events, frame, airborne);
    for (_, action, i) in due {
        let point = visit.events[i];
        if action == Action::Gravity {
            if air_use_available(boid, target, boma as usize, motion, point.once_per_airtime) {
                if visit.start_stall(boma, point) {
                    record_air_use(boid, motion);
                    visit.sample(boma);
                }
            } else {
                trace(format!("MOVEMENT_STALL boid={boid} motion={motion:#x} result=airtime_limit"));
            }
        } else {
            apply(boma, target, motion, frame, point);
            visit.impulse_sample = Some(frame);
        }
    }
}

unsafe fn apply(boma: *mut BattleObjectModuleAccessor, target: RuntimeTarget, motion: u64, frame: f32, event: Point) {
    let _guard = InjectGuard::new();
    let lr = PostureModule::lr(boma);
    let Some(x) = model::effective_x(event.operation, event.direction, event.x, lr) else { return; };
    let native_x = if event.operation == Operation::Add {
        let Some(native_x) = model::native_add_x(event.direction, event.x, lr) else { return; };
        native_x
    } else { x };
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
    let control_active = enabled(control)
        && !KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL);
    let gravity_active = active_gravity(boma, gravity);
    let stop = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP) as *mut app::KineticEnergy;
    let motion_energy = KineticModule::get_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_MOTION) as *mut app::KineticEnergy;
    let stop_before = energy_xy(stop);
    let motion_before = energy_xy(motion_energy);
    let result = match event.operation {
        Operation::Add => {
            KineticModule::add_speed(boma, &smash::phx::Vector3f { x: native_x, y: event.y, z: 0.0 });
            "called"
        }
        Operation::Clear => {
            KineticModule::clear_speed_all(boma);
            "called"
        }
        Operation::SetGravityY | Operation::AddGravityY if gravity_active => {
            let y = if event.operation == Operation::AddGravityY { gravity_before.1 + event.y } else { event.y };
            if !y.is_finite() { "invalid_gravity_speed" } else {
                FighterKineticEnergyGravity::set_speed(gravity.cast(), y);
                "called"
            }
        }
        Operation::SetControlX | Operation::AddControlX if control_active => {
            let y = KineticEnergy::get_speed_y(control);
            let x = if event.operation == Operation::AddControlX { control_before.0 + x } else { x };
            if !x.is_finite() || !y.is_finite() { "invalid_control_speed" } else {
                // Native setter reads 16 bytes, not just Vector2f.
                #[repr(C, align(16))]
                struct Speed(smash::phx::Vector2f, [f32; 2]);
                let speed = Speed(smash::phx::Vector2f { x, y }, [0.0; 2]);
                KineticEnergyNormal::set_speed(control.cast(), &speed.0);
                "called"
            }
        }
        Operation::MultiplyEnergies if control_active && gravity_active && control != gravity => {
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
    let boid = (*boma).battle_object_id;
    trace(format!("MOVEMENT_TRIAL boid={boid} kind={} costume={} motion={motion:#x} frame={frame} operation={:?} result={result} lr={lr} x={x} native_x={native_x} y={} MAIN_before={before:?} MAIN_after={after:?} ALL_before={total_before:?} ALL_after={total_after:?} CONTROL_before={control_before:?} CONTROL_after={control_after:?} GRAVITY_before={gravity_before:?} GRAVITY_after={gravity_after:?} STOP_before={stop_before:?} STOP_after={stop_after:?} MOTION_before={motion_before:?} MOTION_after={motion_after:?} pos_x={pos_x}",
        target.fighter_kind, target.costume, event.operation, event.y));
}
