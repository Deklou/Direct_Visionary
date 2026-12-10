use super::*;
use smash::app::{self, BattleObjectModuleAccessor, lua_bind::{KineticModule, MotionModule, StatusModule, StopModule}};
use smash::lib::lua_const::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

mod model {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/movement_trial_model.rs"));
}
use model::{Crossing, Operation};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TRACKING: AtomicBool = AtomicBool::new(false);
static TRACE_COUNT: AtomicUsize = AtomicUsize::new(0);

struct Visit {
    target: RuntimeTarget,
    accessor: usize,
    motion: u64,
    crossing: Crossing,
}

static VISITS: LazyLock<Mutex<HashMap<u32, Visit>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn install() {
    ENABLED.store(crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("movementtrial"), Ordering::Release);
}

pub(super) fn note_rules(rules: &[HitboxRule]) {
    ACTIVE.store(rules.iter().any(|rule| rule.category == CAT_MOVEMENT_TRIAL), Ordering::Release);
}

#[derive(Clone, Copy)]
struct Event {
    frame: f32,
    operation: Operation,
    x: f32,
    y: f32,
}

fn event_for(target: RuntimeTarget, motion: u64) -> Option<Event> {
    let rules = RULES.lock();
    let mut matching = rules.iter().filter(|rule| rule.motion == motion
        && target.matches(rule.fighter_kind, rule.costume_slots.as_deref()));
    let mut trial = None;
    for rule in &mut matching {
        // Do not mix the trial with live rewrites of original kinetic commands.
        if matches!(rule.category, CAT_SPEED | CAT_SPEED_EX | CAT_ADD_SPEED_NO_LIMIT
            | CAT_CLR_SPEED | CAT_CHANGE_KINETIC | CAT_KINETIC_ADD_SPEED
            | CAT_KINETIC_CLEAR_SPEED_ALL | CAT_KINETIC_SUSPEND_ENERGY
            | CAT_KINETIC_RESUME_ENERGY | CAT_KINETIC_ENABLE_ENERGY | CAT_KINETIC_UNABLE_ENERGY) {
            return None;
        }
        if rule.category != CAT_MOVEMENT_TRIAL {
            continue;
        }
        if trial.is_some() || rule.hitbox_id != Some(1)
            || rule.costume_slots.as_ref().map(Vec::len) != Some(1) {
            return None;
        }
        let injection = rule.inject.as_ref()?;
        if injection.command.as_deref() != Some("MOVEMENT_TRIAL")
            || !injection.frame.is_finite() || !(1.0..=9999.0).contains(&injection.frame)
            || injection.frame.fract() != 0.0 {
            return None;
        }
        let [LuaArg::Int(code), LuaArg::Num(x), LuaArg::Num(y)] = injection.args.as_slice() else { return None; };
        let operation = Operation::from_code(*code)?;
        if !operation.valid_values(*x, *y) {
            return None;
        }
        trial = Some(Event { frame: injection.frame, operation, x: *x, y: *y });
    }
    trial
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let active = ACTIVE.load(Ordering::Acquire);
    if !active && !TRACKING.load(Ordering::Acquire) {
        return;
    }
    let Some(target) = rule_target(boma) else { return; };
    let boid = (*boma).battle_object_id;
    if app::sv_battle_object::module_accessor(boid) != boma {
        return;
    }
    if StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_ATTACK_AIR {
        let mut visits = VISITS.lock();
        visits.remove(&boid);
        TRACKING.store(!visits.is_empty(), Ordering::Release);
        return;
    }
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    let stopped = StopModule::is_stop(boma) || StatusModule::is_changing(boma);
    let event = if active { event_for(target, motion) } else { None };
    let due = {
        let mut visits = VISITS.lock();
        if event.is_none() && !visits.contains_key(&boid) {
            return;
        }
        if visits.len() >= 32 && !visits.contains_key(&boid) {
            return;
        }
        let visit = visits.entry(boid).or_insert_with(|| Visit {
            target, accessor: boma as usize, motion, crossing: Crossing::default(),
        });
        if visit.target != target || visit.accessor != boma as usize || visit.motion != motion {
            *visit = Visit { target, accessor: boma as usize, motion, crossing: Crossing::default() };
        }
        TRACKING.store(true, Ordering::Release);
        visit.crossing.observe(frame, event.map(|event| event.frame), stopped)
    };
    let Some(event) = event.filter(|_| due) else { return; };

    let _guard = InjectGuard::new();
    let reserve = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN;
    let all = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL;
    let before = (KineticModule::get_sum_speed_x(boma, reserve), KineticModule::get_sum_speed_y(boma, reserve));
    let total_before = (KineticModule::get_sum_speed_x(boma, all), KineticModule::get_sum_speed_y(boma, all));
    let vector = smash::phx::Vector3f { x: event.x, y: event.y, z: 0.0 };
    match event.operation {
        Operation::Add => { KineticModule::add_speed(boma, &vector); }
        Operation::Multiply => {
            let factor = smash::phx::Vector3f { x: event.x, y: event.y, z: 1.0 };
            KineticModule::mul_speed(boma, &factor, reserve);
        }
        Operation::Clear => { KineticModule::clear_speed_all(boma); }
        Operation::ClearThenAdd => {
            KineticModule::clear_speed_all(boma);
            KineticModule::add_speed(boma, &vector);
        }
    }
    let after = (KineticModule::get_sum_speed_x(boma, reserve), KineticModule::get_sum_speed_y(boma, reserve));
    let total_after = (KineticModule::get_sum_speed_x(boma, all), KineticModule::get_sum_speed_y(boma, all));
    if TRACE_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 64).then_some(n + 1)).is_ok() {
        crate::slight::diag::note(format!("MOVEMENT_TRIAL kind={} costume={} motion={motion:#x} frame={frame} operation={:?} x={} y={} MAIN_before={before:?} MAIN_after={after:?} ALL_before={total_before:?} ALL_after={total_after:?}",
            target.fighter_kind, target.costume, event.operation, event.x, event.y));
    }
}
