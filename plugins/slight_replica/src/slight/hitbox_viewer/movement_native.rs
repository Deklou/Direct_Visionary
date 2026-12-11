//! Native movement observation and scoped getter overrides; separate from ACMD capture ownership.
use super::{is_injecting, rule_target, RuntimeTarget, RULES, HitboxRule, LuaArg, CAT_MOVEMENT_TRIAL, CAT_MOVEMENT_NATIVE_PARAM,
    CAT_SPEED, CAT_SPEED_EX, CAT_ADD_SPEED_NO_LIMIT, CAT_CLR_SPEED, CAT_CHANGE_KINETIC,
    CAT_KINETIC_ADD_SPEED, CAT_KINETIC_CLEAR_SPEED_ALL, CAT_KINETIC_SUSPEND_ENERGY,
    CAT_KINETIC_RESUME_ENERGY, CAT_KINETIC_ENABLE_ENERGY, CAT_KINETIC_UNABLE_ENERGY,
    CAT_SET_AIR, CAT_KINETIC_SET_CONSIDER_GROUND_FRICTION, CAT_WORK_FLAG};
use smash::app::{self, BattleObjectModuleAccessor, lua_bind::{FighterKineticEnergyGravity,
    KineticEnergy, KineticModule, MotionModule, PostureModule, StatusModule, StopModule, WorkModule}};
use std::{collections::{HashMap, HashSet, VecDeque}, sync::{LazyLock, atomic::{AtomicBool, Ordering}}};
use parking_lot::Mutex;
use crate::rust_extender::net::simple_server as net;

#[allow(dead_code)]
mod model { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/movement_native.rs")); }
pub(super) use model::Value;
pub use model::Trace;
use model::{Read, Sample, Energy, MAX_SAMPLES, ParamEdit, Route, CapeTiming};

static ENABLED: AtomicBool = AtomicBool::new(false);
static CLEAR: AtomicBool = AtomicBool::new(false);
static HAVE_EDITS: AtomicBool = AtomicBool::new(false);
static HAVE_CAPE_TIMING: AtomicBool = AtomicBool::new(false);
static TIMING_LOG_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static TRACED: LazyLock<Mutex<HashSet<(i32, i32, u64, Route, u32)>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));

#[derive(Default)]
struct State {
    client: u64,
    seq: u64,
    visits: HashMap<u32, Visit>,
    pending: VecDeque<Trace>,
}
struct Visit {
    accessor: usize,
    last_frame: f32,
    prefix_sent: bool,
    trace: Trace,
}
#[derive(Clone, Copy)]
struct Context {
    client: u64,
    target: RuntimeTarget,
    boid: u32,
    accessor: usize,
    motion: u64,
    status: i32,
    frame: f32,
    changing: bool,
    rules_active: bool,
}

pub(super) fn install() {
    let enabled = crate::slight::ver::is_13_0_5()
        && !crate::slight::smash_utils::subsystem_disabled("movementnative");
    ENABLED.store(enabled, Ordering::Release);
    if enabled { skyline::install_hooks!(hook_cape_flag); }
    crate::slight::diag::note(format!("MOVEMENT_NATIVE version=3 enabled={enabled}"));
}

pub(super) fn note_rules(rules: &[HitboxRule]) {
    HAVE_EDITS.store(rules.iter().any(|r| r.category == CAT_MOVEMENT_NATIVE_PARAM), Ordering::Release);
    HAVE_CAPE_TIMING.store(rules.iter().any(|r| parse_cape_timing(r).is_some()), Ordering::Release);
}

fn parse_cape_timing(rule: &HitboxRule) -> Option<CapeTiming> {
    let injection = rule.inject.as_ref()?;
    if rule.category != CAT_MOVEMENT_NATIVE_PARAM || rule.fighter_kind != Some(0)
        || rule.motion != model::MARIO_CAPE || rule.suppress
        || rule.costume_slots.as_ref().is_none_or(|s| s.is_empty())
        || rule.hitbox_id != Some(model::MAX_NATIVE_EDITS as u64 + 1)
        || injection.command.as_deref() != Some("MOVEMENT_CAPE_TIMING_V1")
        || injection.frame != 0.0 { return None; }
    let [LuaArg::Int(start), LuaArg::Int(end)] = injection.args.as_slice() else { return None; };
    let timing = CapeTiming { start: u32::try_from(*start).ok()?, end: u32::try_from(*end).ok()? };
    (timing.valid(0, rule.motion) && timing != CapeTiming::STOCK).then_some(timing)
}

// 13.0.5 WorkModule::is_flag_impl (main+0x208dc80): the Cape status reads
// SPECIAL_FALL to select its native gravity branch. Only substitute this read;
// the actual WorkModule flag, the HOP flag and all ACMD calls remain native.
#[skyline::hook(replace = WorkModule::is_flag)]
unsafe fn hook_cape_flag(boma: *mut BattleObjectModuleAccessor, flag: i32) -> bool {
    let old = original!()(boma, flag);
    if flag != model::MARIO_CAPE_FALL_FLAG || !HAVE_CAPE_TIMING.load(Ordering::Acquire)
        || !ENABLED.load(Ordering::Acquire) || is_injecting() { return old; }
    let Some(target) = rule_target(boma) else { return old; };
    if target.fighter_kind != 0 { return old; }
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid) || app::sv_battle_object::module_accessor(boid) != boma {
        return old;
    }
    let motion = MotionModule::motion_kind(boma);
    let status = StatusModule::status_kind(boma);
    let airborne = StatusModule::situation_kind(boma) == *smash::lib::lua_const::SITUATION_KIND_AIR;
    let changing = StatusModule::is_changing(boma);
    if motion != model::MARIO_CAPE || status != 477 || !airborne || changing { return old; }
    let frame = MotionModule::frame(boma);
    let timing = {
        let Some(rules) = RULES.try_lock() else { return old; };
        let mut matched = None;
        for rule in rules.iter().filter(|r| r.motion == motion
            && target.matches(r.fighter_kind, r.costume_slots.as_deref())) {
            // Do not compete with other authored flag/physics changes on this move.
            if matches!(rule.category, CAT_WORK_FLAG | CAT_MOVEMENT_TRIAL
                | CAT_SPEED | CAT_SPEED_EX | CAT_ADD_SPEED_NO_LIMIT | CAT_CLR_SPEED | CAT_CHANGE_KINETIC
                | CAT_KINETIC_ADD_SPEED | CAT_KINETIC_CLEAR_SPEED_ALL | CAT_KINETIC_SUSPEND_ENERGY
                | CAT_KINETIC_RESUME_ENERGY | CAT_KINETIC_ENABLE_ENERGY | CAT_KINETIC_UNABLE_ENERGY
                | CAT_SET_AIR | CAT_KINETIC_SET_CONSIDER_GROUND_FRICTION) { return old; }
            if let Some(timing) = parse_cape_timing(rule) {
                if matched.replace(timing).is_some() { return old; }
            }
        }
        matched
    };
    let Some(timing) = timing else { return old; };
    let Some(value) = timing.flag_at(target.fighter_kind, motion, status, airborne, changing, frame) else { return old; };
    if value != old && TIMING_LOG_COUNT.fetch_update(Ordering::Relaxed, Ordering::Relaxed,
        |n| (n < 64).then_some(n + 1)).is_ok() {
        crate::slight::diag::note(format!("MOVEMENT_CAPE_TIMING boid={boid} costume={} raw={frame} start={} end={} original={old} value={value}",
            target.costume, timing.start, timing.end));
    }
    value
}

fn parse_value(arg: &LuaArg) -> Option<Value> {
    match arg {
        LuaArg::Num(v) if v.is_finite() => Some(Value::Float(*v)),
        LuaArg::Int(v) => i32::try_from(*v).ok().map(Value::Int),
        _ => None,
    }
}

fn parse_edit(rule: &HitboxRule) -> Option<ParamEdit> {
    let injection = rule.inject.as_ref()?;
    if injection.command.as_deref() != Some("MOVEMENT_NATIVE_PARAM_V1")
        || rule.fighter_kind.is_none() || rule.costume_slots.as_ref().is_none_or(|s| s.is_empty())
        || rule.suppress || !rule.hitbox_id.is_some_and(|id| (1..=model::MAX_NATIVE_EDITS as u64).contains(&id)) {
        return None;
    }
    let [LuaArg::Int(status), LuaArg::Hash(parent), LuaArg::Hash(child), LuaArg::Int(entry), original, value] = injection.args.as_slice() else {
        return None;
    };
    let route = Route { status: i32::try_from(*status).ok()?, parent: *parent, child: *child,
        entry: match *entry { 0 => false, 1 => true, _ => return None } };
    let edit = ParamEdit { route, original: parse_value(original)?, value: parse_value(value)? };
    edit.valid(rule.fighter_kind?, rule.motion).then_some(edit)
}

// Existing WorkModule getter hook calls this before returning the value to the game.
pub(super) unsafe fn replacement(boma: *mut BattleObjectModuleAccessor, parent: u64, child: u64, old: Value) -> Value {
    if !ENABLED.load(Ordering::Acquire) || !HAVE_EDITS.load(Ordering::Acquire)
        || !model::candidate(parent, child) || is_injecting() { return old; }
    let Some(target) = rule_target(boma) else { return old; };
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid) || app::sv_battle_object::module_accessor(boid) != boma {
        return old;
    }
    let motion = MotionModule::motion_kind(boma);
    let status = StatusModule::status_kind(boma);
    let changing = StatusModule::is_changing(boma);
    let airborne = StatusModule::situation_kind(boma) == *smash::lib::lua_const::SITUATION_KIND_AIR;
    let route = Route { status, parent, child, entry: changing };
    let resolved = {
        let rules = RULES.lock();
        let mut matched = None;
        for rule in rules.iter().filter(|r| r.category == CAT_MOVEMENT_NATIVE_PARAM
            && target.matches(r.fighter_kind, r.costume_slots.as_deref())) {
            let Some(edit) = parse_edit(rule) else { continue; };
            if edit.route != route || !route.matches(target.fighter_kind, rule.motion, motion, status, changing, airborne) {
                continue;
            }
            // Two rules claiming the same getter are ambiguous, even if one baseline differs.
            if matched.is_some() { return old; }
            matched = Some((rule.motion, edit));
        }
        matched
    };
    let Some((selected, edit)) = resolved else { return old; };
    let Some(value) = edit.replacement(target.fighter_kind, selected, motion, status, changing, airborne, old) else { return old; };
    let bits = match value { Value::Float(v) => v.to_bits(), Value::Int(v) => v as u32 };
    let first = TRACED.try_lock().is_some_and(|mut seen|
        seen.len() < 256 && seen.insert((target.fighter_kind, target.costume, selected, route, bits)));
    if first {
        crate::slight::diag::note(format!("MOVEMENT_NATIVE_EDIT kind={} costume={} motion={selected:#x} read_motion={motion:#x} status={status:#x} parent={parent:#x} child={child:#x} entry={changing} original={old:?} value={value:?}",
            target.fighter_kind, target.costume));
    }
    value
}

fn listening() -> bool { ENABLED.load(Ordering::Acquire) && net::has_client() }
fn finite(value: f32) -> Option<f32> { value.is_finite().then_some(value) }

unsafe fn context(boma: *mut BattleObjectModuleAccessor) -> Option<Context> {
    let target = rule_target(boma)?;
    u8::try_from(target.costume).ok()?;
    let boid = (*boma).battle_object_id;
    if !app::sv_battle_object::is_active(boid)
        || app::sv_battle_object::module_accessor(boid) != boma { return None; }
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    if !(1..=0xff_ffff_ffff).contains(&motion)
        || !frame.is_finite() || !(0.0..=10000.0).contains(&frame) { return None; }
    let status = StatusModule::status_kind(boma);
    // If contention prevents proof, label the observation as potentially modified.
    let rules_active = RULES.try_lock().map_or(true, |rules| rules.iter().any(|r|
        r.motion == motion && target.matches(r.fighter_kind, r.costume_slots.as_deref())
        && matches!(r.category, CAT_MOVEMENT_NATIVE_PARAM | CAT_MOVEMENT_TRIAL | CAT_SPEED | CAT_SPEED_EX
            | CAT_ADD_SPEED_NO_LIMIT | CAT_CLR_SPEED | CAT_CHANGE_KINETIC
            | CAT_KINETIC_ADD_SPEED | CAT_KINETIC_CLEAR_SPEED_ALL | CAT_KINETIC_SUSPEND_ENERGY
            | CAT_KINETIC_RESUME_ENERGY | CAT_KINETIC_ENABLE_ENERGY | CAT_KINETIC_UNABLE_ENERGY
            | CAT_SET_AIR | CAT_KINETIC_SET_CONSIDER_GROUND_FRICTION)));
    Some(Context { client: net::client_id(), target, boid, accessor: boma as usize, motion,
        status, frame, changing: StatusModule::is_changing(boma), rules_active })
}

impl State {
    fn sync(&mut self, client: u64) {
        let clear = CLEAR.swap(false, Ordering::AcqRel);
        if self.client != client || clear {
            self.client = client;
            self.visits.clear();
            self.pending.clear();
        }
    }

    fn enqueue(&mut self, trace: Trace) {
        if !trace.valid() { return; }
        if let Some(index) = self.pending.iter().position(|old| old.key() == trace.key()) {
            if self.pending[index].sequence > trace.sequence { return; }
            self.pending.remove(index);
        }
        if self.pending.len() >= 32 { self.pending.pop_front(); }
        self.pending.push_back(trace);
    }

    fn finish(&mut self, boid: u32) {
        if let Some(mut visit) = self.visits.remove(&boid) {
            visit.trace.complete = true;
            self.enqueue(visit.trace);
        }
    }

    fn visit(&mut self, c: Context) -> Option<&mut Visit> {
        self.sync(c.client);
        let changed = self.visits.get(&c.boid).is_some_and(|v|
            v.accessor != c.accessor || v.trace.kind != c.target.fighter_kind
            || i32::from(v.trace.costume) != c.target.costume || v.trace.status != c.status
            || v.trace.motion != c.motion || c.frame + 0.5 < v.last_frame);
        let mut entry_reads = Vec::new();
        if changed {
            // Status-entry reads may report the preceding motion. Preserve that identity.
            let carry = self.visits.get(&c.boid).is_some_and(|v|
                v.accessor == c.accessor && v.trace.status == c.status
                && v.trace.kind == c.target.fighter_kind && i32::from(v.trace.costume) == c.target.costume
                && v.trace.samples.is_empty() && c.frame <= 2.0
                && v.trace.reads.iter().all(|r| r.changing));
            if carry {
                if let Some(v) = self.visits.remove(&c.boid) { entry_reads = v.trace.reads; }
            } else { self.finish(c.boid); }
        }
        if !self.visits.contains_key(&c.boid) {
            if self.visits.len() >= 32 {
                if let Some(old) = self.visits.iter().min_by_key(|(_, v)| v.trace.sequence).map(|(id, _)| *id) {
                    self.finish(old);
                }
            }
            self.seq = self.seq.wrapping_add(1).max(1);
            self.visits.insert(c.boid, Visit { accessor: c.accessor, last_frame: c.frame,
                prefix_sent: false, trace: Trace { client: c.client, sequence: self.seq,
                    kind: c.target.fighter_kind, costume: u8::try_from(c.target.costume).ok()?,
                    motion: c.motion, status: c.status, samples: Vec::new(), reads: entry_reads,
                    complete: false, truncated: false, rules_active: c.rules_active } });
        }
        let v = self.visits.get_mut(&c.boid)?;
        v.last_frame = c.frame;
        v.trace.rules_active |= c.rules_active;
        Some(v)
    }
}

pub(super) unsafe fn param_read(boma: *mut BattleObjectModuleAccessor, parent: u64, child: u64, value: Value) {
    if !listening() || !model::candidate(parent, child) || is_injecting() { return; }
    let Some(c) = context(boma) else { return; };
    let Some(mut state) = STATE.try_lock() else { return; };
    if let Some(visit) = state.visit(c) {
        visit.trace.add_read(Read { motion: c.motion, status: c.status, frame: c.frame,
            changing: c.changing, parent, child, value, count: 1 });
    }
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if !listening() || is_injecting() { return; }
    let Some(c) = context(boma) else { return; };
    if c.changing || StopModule::is_stop(boma) { return; }
    // Never hold the capture lock across native getters.
    {
        let Some(mut state) = STATE.try_lock() else { return; };
        let Some(v) = state.visit(c) else { return; };
        if v.trace.samples.len() >= MAX_SAMPLES {
            v.trace.truncated = true;
            return;
        }
        if v.trace.samples.last().is_some_and(|s| s.frame == c.frame) { return; }
    }
    let all = *smash::lib::lua_const::KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL;
    let mut energies = [None; 4];
    let (mut accel, mut stable, mut limit) = (None, None, None);
    for id in 0..4 {
        let p = KineticModule::get_energy(boma, id) as *mut app::KineticEnergy;
        if p.is_null() { continue; }
        let enabled = KineticEnergy::is_enable(p);
        energies[id as usize] = Some(Energy {
            enabled, suspended: KineticModule::is_suspend_energy(boma, id),
            x: if enabled { finite(KineticEnergy::get_speed_x(p)) } else { None },
            y: if enabled { finite(KineticEnergy::get_speed_y(p)) } else { None },
        });
        if id == 1 && enabled {
            accel = finite(FighterKineticEnergyGravity::get_accel(p.cast()));
            stable = finite(FighterKineticEnergyGravity::get_stable_speed(p.cast()));
            limit = finite(FighterKineticEnergyGravity::get_limit_speed(p.cast()));
        }
    }
    let pos = PostureModule::pos(boma).as_ref();
    let sample = Sample { frame: c.frame, situation: StatusModule::situation_kind(boma),
        kinetic: KineticModule::get_kinetic_type(boma), lr: finite(PostureModule::lr(boma)),
        x: finite(KineticModule::get_sum_speed_x(boma, all)), y: finite(KineticModule::get_sum_speed_y(boma, all)),
        pos_x: pos.and_then(|p| finite(p.x)), pos_y: pos.and_then(|p| finite(p.y)),
        energies, gravity_accel: accel, gravity_stable: stable, gravity_limit: limit };
    let Some(mut state) = STATE.try_lock() else { return; };
    if state.client != c.client || CLEAR.load(Ordering::Acquire) { return; }
    let Some(v) = state.visits.get_mut(&c.boid) else { return; };
    if v.accessor != c.accessor || v.trace.status != c.status || v.trace.motion != c.motion
        || v.last_frame != c.frame || v.trace.samples.len() >= MAX_SAMPLES { return; }
    v.trace.samples.push(sample);
    if v.trace.samples.len() == MAX_SAMPLES && !v.prefix_sent {
        v.prefix_sent = true;
        let prefix = v.trace.clone();
        state.enqueue(prefix);
    }
}

pub(super) unsafe fn end(boma: *mut BattleObjectModuleAccessor) {
    if !listening() || boma.is_null() { return; }
    let Some(mut state) = STATE.try_lock() else { return; };
    state.sync(net::client_id());
    let boid = (*boma).battle_object_id;
    if state.visits.get(&boid).is_some_and(|v| v.accessor == boma as usize) {
        state.finish(boid);
    }
}

pub(super) fn request_clear() { CLEAR.store(true, Ordering::Release); }

pub(super) fn take_pending(max: usize) -> Vec<Trace> {
    if !listening() || max == 0 { return Vec::new(); }
    let Some(mut state) = STATE.try_lock() else { return Vec::new(); };
    state.sync(net::client_id());
    let count = max.min(state.pending.len());
    state.pending.drain(..count).collect()
}
