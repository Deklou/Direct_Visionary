//! Scoped live recovery rules. No gameplay changes until the editor sends a valid snapshot.
use policy::RecoveryScope;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use smash::app::lua_bind::{MotionModule, StatusModule, StopModule, WorkModule};
use smash::app::BattleObjectModuleAccessor;
use smash::lib::lua_const::*;

#[path = "../../../../src/recovery_policy.rs"]
pub(crate) mod policy;
use policy::{Fall, Observation, ObservedSource, Request, RewriteReceipt, RuleWire, SourceObservation, Special, Step, Timer, Trigger};
pub(super) use policy::Plan;

const MAX_LINES: u32 = 512;
static LINES: AtomicU32 = AtomicU32::new(0);
const FALL_SPECIAL_MOTION: u64 = 0xc016dd1c6;

static RULES: parking_lot::RwLock<Vec<RuleWire>> = parking_lot::RwLock::new(Vec::new());
static RULES_SESSION: AtomicU64 = AtomicU64::new(0);

/// Called on the game thread by the scoped live snapshot receiver.
fn set_rules(mut rules: Vec<RuleWire>, session: u64) {
    if !policy::valid_snapshot(&rules) {
        crate::slight::diag::note("RECOVERY invalid snapshot — cleared".to_owned());
        rules.clear();
    }
    let mut current = RULES.write();
    if *current == rules && RULES_SESSION.load(Ordering::Acquire) == session { return; }
    let count = rules.len();
    let unchanged = |scope: RecoveryScope| scope.unchanged(&current, &rules);
    PREVIOUS.with(|v| v.retain(|p| unchanged(p.scope())));
    EARLY_PREVIOUS.with(|v| v.retain(|p| unchanged(p.scope())));
    REUSE_LOCKS.with(|v| v.retain(|p| p.source.locks(&rules, p.slot)));
    TIMERS.with(|v| v.retain(|p| unchanged(p.owner.scope(p.source_status, p.source_motion))));
    REWRITES.with(|v| v.retain(|(owner, r)| unchanged(owner.scope(r.source.status, r.source.motion))));
    NATIVE_PENDING.with(|v| v.retain(|p| p.client == session
        && p.owner.scope(p.source.status, p.source.motion).unmodified(&rules)));
    DESCENTS.with(|v| v.retain(|p| unchanged(p.source)));
    MANUAL_PHASES.with(|v| v.retain(|p| unchanged(p.sample.scope())));
    *current = rules;
    RULES_SESSION.store(session, Ordering::Release);
    crate::slight::diag::note(format!("RECOVERY rules={count} client={session}"));
}

/// The immutable snapshot has no client to disconnect.
#[cfg(any(feature = "standalone-probe", feature = "standalone-runtime"))]
pub(crate) fn set_standalone_rules(rules: Vec<RuleWire>) {
    set_rules(rules, 0);
}

fn session_current(session: u64) -> bool {
    use crate::rust_extender::net::simple_server;
    session != 0 && simple_server::has_client() && simple_server::client_id() == session
}

pub fn receive(value: &serde_json::Value, session: Option<u64>) {
    let Some(session) = session.filter(|id| session_current(*id)) else { return; };
    match serde_json::from_value::<Vec<RuleWire>>(value.clone()) {
        Ok(rules) => set_rules(rules, session),
        Err(error) => {
            crate::slight::diag::note(format!("RECOVERY snapshot parse error: {error}"));
            set_rules(Vec::new(), session);
        }
    }
}

fn sync_session() {
    let session = RULES_SESSION.load(Ordering::Acquire);
    if session != 0 && !session_current(session) {
        set_rules(Vec::new(), 0);
    }
}

// Fighter callbacks and snapshot publication may run on different threads.
// Only copied observations live here. Release the lock before native calls.
struct Entries<T>(parking_lot::Mutex<Vec<T>>);
impl<T> Entries<T> {
    const fn new() -> Self { Self(parking_lot::Mutex::new(Vec::new())) }

    fn with<R>(&self, action: impl FnOnce(&mut Vec<T>) -> R) -> R {
        action(&mut self.0.lock())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Owner {
    id: u32,
    address: usize,
    kind: i32,
    costume: u8,
}

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    owner: Owner,
    status: i32,
    motion: u64,
    frame: f32,
    situation: i32,
    queue: i32,
    stop: bool,
    changing: bool,
    end: bool,
    landing: f32,
}

impl Owner {
    fn scope(self, status: i32, motion: u64) -> RecoveryScope {
        RecoveryScope { kind: self.kind, costume: self.costume, status, motion }
    }
}

impl Snapshot {
    fn scope(self) -> RecoveryScope { self.owner.scope(self.status, self.motion) }

    unsafe fn read(boma: *mut BattleObjectModuleAccessor) -> Option<Self> {
        if (!cfg!(any(feature = "standalone-probe", feature = "standalone-runtime"))
                && RULES_SESSION.load(Ordering::Acquire) == 0) || boma.is_null()
            || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
            return None;
        }
        let kind = smash::app::utility::get_kind(&mut *boma);
        if !RULES.read().iter().any(|rule| rule.fighter_kind == kind) { return None; }
        let costume = u8::try_from(WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR)).ok()?;
        if !RULES.read().iter().any(|rule| rule.rule().owns(kind, costume)) { return None; }
        Some(Self::read_fields(boma, kind, costume))
    }

    unsafe fn read_fields(boma: *mut BattleObjectModuleAccessor, kind: i32, costume: u8) -> Self {
        Self {
            owner: Owner { id: (*boma).battle_object_id, address: boma as usize, kind, costume },
            status: StatusModule::status_kind(boma),
            motion: MotionModule::motion_kind(boma),
            frame: MotionModule::frame(boma),
            situation: StatusModule::situation_kind(boma),
            queue: StatusModule::status_kind_que_from_script(boma) as i32,
            stop: StopModule::is_stop(boma),
            changing: StatusModule::is_changing(boma),
            end: MotionModule::is_end(boma),
            landing: WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_LANDING_FRAME),
        }
    }

    unsafe fn read_unscoped(boma: *mut BattleObjectModuleAccessor) -> Option<Self> {
        if boma.is_null()
            || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
            return None;
        }
        let kind = smash::app::utility::get_kind(&mut *boma);
        let costume = u8::try_from(WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR)).ok()?;
        Some(Self::read_fields(boma, kind, costume))
    }

    unsafe fn relevant(self) -> bool {
        self.status == *FIGHTER_STATUS_KIND_FALL_SPECIAL
            || self.status == *FIGHTER_STATUS_KIND_LANDING_FALL_SPECIAL
            || RULES.read().iter().map(RuleWire::rule).any(|rule| {
                rule.owns(self.owner.kind, self.owner.costume) && rule.status == self.status
                    && rule.motions.contains(&self.motion)
            })
    }

    fn describe(self) -> String {
        format!(
            "id={} kind={} costume={} status={:#x} motion={:#x} frame={:.2} situation={} queue={:#x} stop={} changing={} end={} landing={:.2}",
            self.owner.id, self.owner.kind, self.owner.costume, self.status, self.motion,
            self.frame, self.situation, self.queue, self.stop, self.changing, self.end, self.landing
        )
    }
}

fn note(line: String) {
    if LINES.load(Ordering::Relaxed) < MAX_LINES
        && LINES.fetch_add(1, Ordering::Relaxed) < MAX_LINES {
        crate::slight::diag::note(line);
    }
}

unsafe fn fall_status(fall: Fall) -> i32 {
    match fall {
        Fall::Normal => *FIGHTER_STATUS_KIND_FALL,
        Fall::Special => *FIGHTER_STATUS_KIND_FALL_SPECIAL,
    }
}

unsafe fn fall_kind(status: i32) -> Option<Fall> {
    if status == *FIGHTER_STATUS_KIND_FALL { Some(Fall::Normal) }
    else if status == *FIGHTER_STATUS_KIND_FALL_SPECIAL { Some(Fall::Special) }
    else { None }
}

// Separate budget for confirmed native sources, including sessions with zero rules.
static DISCOVERY_LINES: AtomicU32 = AtomicU32::new(0);

fn discovery_note(line: impl FnOnce() -> String) {
    if DISCOVERY_LINES.load(Ordering::Relaxed) < 256
        && DISCOVERY_LINES.fetch_add(1, Ordering::Relaxed) < 256 {
        crate::slight::diag::note(line());
    }
}

/// Capture only native motion-end requests, outside a custom cancel scope.
pub(super) unsafe fn before_native_observation(
    boma: *mut BattleObjectModuleAccessor, target: i32, clear_buffer: bool, cancel_active: bool,
) -> Option<NativeCandidate> {
    use crate::rust_extender::net::simple_server;
    let expected = fall_kind(target)?;
    if !simple_server::has_client() { return None; }
    let client = simple_server::client_id();
    let s = Snapshot::read_unscoped(boma)?;
    let source = ObservedSource { fighter_kind: s.owner.kind, status: s.status,
        motion: s.motion, expected };
    let reason = if cancel_active { "cancel_scope" }
        else if clear_buffer { "clear_buffer" }
        else if crate::slight::frame_context::is_after_win() { "after_win" }
        else if !source.valid() { "source" }
        else if s.situation != *SITUATION_KIND_AIR { "situation" }
        else if !s.end { "motion_end" }
        else if s.stop { "stop" }
        else if s.changing { "changing" }
        else if s.queue != *FIGHTER_STATUS_KIND_NONE { "queue" }
        else { "candidate" };
    if reason != "candidate" { return None; }
    // A configured rule may alter the path: do not learn from a modified move,
    // even if its requested destination happens to remain unchanged.
    if RULES.read().iter().map(RuleWire::rule).any(|rule| {
        rule.owns(s.owner.kind, s.owner.costume) && (rule.status == s.status || rule.trigger.is_manual())
            && rule.motions.contains(&s.motion)
    }) {
        return None;
    }
    Some(NativeCandidate { owner: s.owner, source, client, target,
        tick: crate::slight::frame_context::match_ticks() })
}

#[derive(Clone, Copy)]
pub(super) struct NativeCandidate {
    owner: Owner,
    source: ObservedSource,
    client: u64,
    target: i32,
    tick: u64,
}

pub(super) unsafe fn after_native_observation(
    boma: *mut BattleObjectModuleAccessor, candidate: Option<NativeCandidate>,
) {
    let Some(candidate) = candidate else { return; };
    let after = StatusModule::status_kind(boma);
    let queue = StatusModule::status_kind_que_from_script(boma) as i32;
    if after != candidate.target && queue != candidate.target { return; }
    NATIVE_PENDING.with(|pending| {
        pending.retain(|p| p.owner.id != candidate.owner.id);
        if pending.len() >= 16 { pending.remove(0); }
        pending.push(candidate);
    });
}

/// Confirm actual entry on the fighter callback before advertising a source.
/// An accepted queue alone does not establish a native recovery path.
unsafe fn observe_native_entry(boma: *mut BattleObjectModuleAccessor) {
    if boma.is_null() || NATIVE_PENDING.with(|pending| pending.is_empty()) { return; }
    let id = (*boma).battle_object_id;
    let Some(candidate) = NATIVE_PENDING.with(|pending| {
        pending.iter().find(|p| p.owner.id == id).copied()
    }) else { return; };
    let now = crate::slight::frame_context::match_ticks();
    let current = Snapshot::read_unscoped(boma);
    let valid = session_current(candidate.client)
        && now >= candidate.tick && now - candidate.tick <= 4
        && !crate::slight::frame_context::is_after_win();
    let reached = valid && current.is_some_and(|s| s.owner == candidate.owner
        && s.status == candidate.target && s.situation == *SITUATION_KIND_AIR);
    let waiting = valid && current.is_some_and(|s| s.owner == candidate.owner
        && s.status == candidate.source.status && s.motion == candidate.source.motion
        && s.queue == candidate.target && s.situation == *SITUATION_KIND_AIR);
    if !reached && waiting { return; }
    NATIVE_PENDING.with(|pending| pending.retain(|p| p.owner.id != id));
    if reached {
        let observation = SourceObservation { client: candidate.client,
            costume: candidate.owner.costume, source: candidate.source };
        crate::rust_extender::debuggable_server::notify_recovery_source(&observation);
        discovery_note(|| format!("RECOVERY discovery emitted {:?}", observation));
    }
}

pub(super) unsafe fn before_request(
    boma: *mut BattleObjectModuleAccessor, target: i32,
) -> Option<Snapshot> {
    sync_session();
    let source = Snapshot::read(boma)?;
    (source.relevant() || target == *FIGHTER_STATUS_KIND_FALL_SPECIAL
        || target == *FIGHTER_STATUS_KIND_LANDING_FALL_SPECIAL).then_some(source)
}

unsafe fn policy_request(s: Snapshot, target: i32, clear_buffer: bool) -> Option<Request> {
    Some(Request {
        kind: s.owner.kind, costume: s.owner.costume, status: s.status, motion: s.motion,
        target: fall_kind(target)?, air: s.situation == *SITUATION_KIND_AIR,
        ended: s.end, stopped: s.stop, changing: s.changing,
        queued: s.queue != *FIGHTER_STATUS_KIND_NONE, clear_buffer,
    })
}

pub(super) unsafe fn request_plan(
    boma: *mut BattleObjectModuleAccessor, source: Option<Snapshot>,
    target: i32, clear_buffer: bool, cancel_active: bool,
) -> Option<Plan> {
    if boma.is_null() { return None; }
    let id = (*boma).battle_object_id;
    let now = crate::slight::frame_context::match_ticks();
    let allowed = !cancel_active && !crate::slight::frame_context::is_after_win();
    let request = source.and_then(|s| policy_request(s, target, clear_buffer));
    let repeat = REWRITES.with(|entries| {
        let i = entries.iter().position(|(owner, _)| owner.id == id)?;
        let (owner, receipt) = entries[i];
        let plan = if allowed {
            source.zip(request).and_then(|(s, request)| {
                if owner != s.owner { return None; }
                receipt.repeat(request, fall_kind(s.queue), s.frame.to_bits(), now)
            })
        } else { None };
        // Any intervening nonmatching request invalidates this receipt.
        if plan.is_none() { entries.remove(i); }
        plan
    });
    if let Some(plan) = repeat {
        note(format!("RECOVERY repeat rewrite id={id} target={target:#x} applied={:#x} tick={now}",
            fall_status(plan.target)));
        return Some(plan);
    }
    if !allowed { return None; }
    policy::plan_iter(RULES.read().iter().map(RuleWire::rule), request?)
}

pub(super) unsafe fn applied_target(target: i32, plan: Option<Plan>) -> i32 {
    match plan {
        Some(plan) => fall_status(plan.target),
        None => target,
    }
}

pub(super) unsafe fn after_request(
    boma: *mut BattleObjectModuleAccessor, source: Option<Snapshot>,
    target: i32, applied: i32, clear_buffer: bool, result: u64, plan: Option<Plan>,
) {
    let Some(source) = source else { return; };
    let after = StatusModule::status_kind(boma);
    let queue = StatusModule::status_kind_que_from_script(boma) as i32;
    if queue == applied && after == source.status
        && source.queue == *FIGHTER_STATUS_KIND_NONE && target != applied && plan.is_some()
    {
        if let (Some(request), Some(applied)) = (policy_request(source, target, clear_buffer), fall_kind(applied)) {
            let receipt = RewriteReceipt { source: request, applied,
                frame_bits: source.frame.to_bits(), tick: crate::slight::frame_context::match_ticks() };
            REWRITES.with(|entries| {
                entries.retain(|(owner, _)| owner.id != source.owner.id);
                if entries.len() >= 16 { entries.remove(0); }
                entries.push((source.owner, receipt));
            });
        }
    }
    if queue == applied || after == applied {
        if let Some(plan) = plan {
            if let Some(slot) = plan.reuse { arm_reuse(source, slot); }
            if let Some(frames) = plan.limit { arm_timer(source, frames); }
        }
    }
    if LINES.load(Ordering::Relaxed) >= MAX_LINES { return; }
    note(format!(
        "RECOVERY request {} target={target:#x} applied={applied:#x} clear_buffer={clear_buffer} result={result:#x} after={after:#x} queue_after={queue:#x}",
        source.describe()
    ));
}

struct ReuseLock {
    source: RecoveryScope,
    owner: Owner,
    slot: Special,
    reported: bool,
}

struct TimedFall {
    owner: Owner,
    source_status: i32,
    source_motion: u64,
    timer: Timer,
    last_tick: Option<u64>,
    after_cancel: bool,
}

static NATIVE_PENDING: Entries<NativeCandidate> = Entries::new();
static EARLY_PREVIOUS: Entries<Snapshot> = Entries::new();
static PREVIOUS: Entries<Snapshot> = Entries::new();
static REUSE_LOCKS: Entries<ReuseLock> = Entries::new();
static TIMERS: Entries<TimedFall> = Entries::new();
static REWRITES: Entries<(Owner, RewriteReceipt)> = Entries::new();

// Arm independent locks from the actual airborne animation, not from a
// guessed end status. Do not rearm or reset the diagnostic on each frame.
unsafe fn arm_configured_reuse(source: Snapshot) {
    if source.situation != *SITUATION_KIND_AIR || resets_reuse(source.status, source.situation)
        || crate::slight::frame_context::is_after_win()
        || !super::jab_cancel::reuse_source_allowed(source.owner.kind, source.status) {
        return;
    }
    let slots: Vec<_> = RULES.read().iter().filter(|wire| wire.requires_reuse()
        && wire.rule().owns(source.owner.kind, source.owner.costume)
        && wire.motions.contains(&source.motion)).filter_map(|wire| wire.reuse).collect();
    for slot in slots {
        let exists = REUSE_LOCKS.with(|state| state.iter()
            .any(|entry| entry.owner == source.owner && entry.slot == slot));
        if !exists { arm_reuse(source, slot); }
    }
}

pub(super) unsafe fn observe_special_reuse(boma: *mut BattleObjectModuleAccessor) {
    sync_session();
    if let Some(source) = Snapshot::read(boma) {
        arm_configured_reuse(source);
    }
}

fn arm_reuse(source: Snapshot, slot: Special) {
    REUSE_LOCKS.with(|locks| {
        locks.retain(|entry| entry.owner.id != source.owner.id
            || (entry.owner == source.owner && entry.slot != slot));
        if locks.len() >= 64 { locks.remove(0); }
        locks.push(ReuseLock { owner: source.owner, source: source.scope(), slot, reported: false });
    });
    note(format!("RECOVERY reuse armed id={} slot={slot:?} motion={:#x}", source.owner.id, source.motion));
}

unsafe fn resets_reuse(status: i32, situation: i32) -> bool {
    situation == *SITUATION_KIND_GROUND || situation == *SITUATION_KIND_CLIFF
        || [*FIGHTER_STATUS_KIND_ENTRY, *FIGHTER_STATUS_KIND_DEAD,
            *FIGHTER_STATUS_KIND_REBIRTH, *FIGHTER_STATUS_KIND_DAMAGE,
            *FIGHTER_STATUS_KIND_DAMAGE_AIR, *FIGHTER_STATUS_KIND_DAMAGE_FLY,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_ROLL, *FIGHTER_STATUS_KIND_DAMAGE_FLY_METEOR,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_LR, *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_U,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_D, *FIGHTER_STATUS_KIND_DAMAGE_FALL,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_JUMP_BOARD].contains(&status)
}

unsafe fn slot_for_term(term: i32) -> Option<Special> {
    if term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_N { Some(Special::Neutral) }
    else if term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_S { Some(Special::Side) }
    else if term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_HI { Some(Special::Up) }
    else if term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_LW { Some(Special::Down) }
    else { None }
}

unsafe fn refresh_reuse(boma: *mut BattleObjectModuleAccessor, check: Option<Special>) -> bool {
    if boma.is_null() || REUSE_LOCKS.with(|state| state.is_empty()) { return false; }
    let id = (*boma).battle_object_id;
    if !REUSE_LOCKS.with(|state| state.iter().any(|entry| entry.owner.id == id)) {
        return false;
    }
    let current = Snapshot::read(boma);
    let reset = current.is_none_or(|s| resets_reuse(s.status, s.situation));
    let removed = REUSE_LOCKS.with(|locks| {
        let before = locks.len();
        locks.retain(|entry| entry.owner.id != id || (!reset
            && current.is_some_and(|s| s.owner == entry.owner)));
        before != locks.len()
    });
    if removed {
        let (status, situation) = current.map_or((-1, -1), |s| (s.status, s.situation));
        note(format!("RECOVERY reuse reset id={id} status={status:#x} situation={situation}"));
    }

    let (Some(slot), Some(s)) = (check, current) else { return false; };
    if reset || s.situation != *SITUATION_KIND_AIR { return false; }
    let (blocked, first) = REUSE_LOCKS.with(|locks| {
        if let Some(entry) = locks.iter_mut().find(|entry| entry.owner == s.owner && entry.slot == slot) {
            let first = !entry.reported;
            entry.reported = true;
            (true, first)
        } else { (false, false) }
    });
    if first {
        note(format!("RECOVERY reuse blocked id={id} slot={slot:?} status={:#x}", s.status));
    }
    blocked
}

pub(super) unsafe fn reuse_blocked(boma: *mut BattleObjectModuleAccessor, term: i32) -> bool {
    sync_session();
    if REUSE_LOCKS.with(|state| state.is_empty()) { return false; }
    match slot_for_term(term) {
        Some(slot) => refresh_reuse(boma, Some(slot)),
        None => false,
    }
}

#[cfg(feature = "shared-runtime")]
pub(crate) fn measure_recovery(id: u32, address: usize) -> (bool, Option<u16>) {
    let same = |o: Owner| o.id == id && o.address == address;
    let locked = REUSE_LOCKS.with(|v| v.iter().any(|r| same(r.owner) && r.slot == Special::Up));
    let remaining = TIMERS.with(|v| v.iter().find(|t| same(t.owner)).and_then(|t| match t.timer {
        Timer::Running(n) => Some(n),
        Timer::Waiting(_) => None,
    }));
    (locked, remaining)
}

fn arm_timer(source: Snapshot, frames: u16) {
    arm_fall_timer(source, frames, false);
}

fn arm_fall_timer(source: Snapshot, frames: u16, after_cancel: bool) {
    TIMERS.with(|timers| {
        timers.retain(|entry| entry.owner.id != source.owner.id);
        if timers.len() >= 16 { timers.remove(0); }
        timers.push(TimedFall {
            owner: source.owner, source_status: source.status, source_motion: source.motion,
            timer: Timer::Waiting(frames), last_tick: None, after_cancel,
        });
    });
    note(format!("RECOVERY timer queued id={} frames={frames}", source.owner.id));
}

unsafe fn timer_observation(timer: &TimedFall, s: Snapshot) -> Observation {
    if s.owner != timer.owner || s.situation != *SITUATION_KIND_AIR {
        return Observation::Interrupted;
    }
    if s.status == *FIGHTER_STATUS_KIND_FALL_SPECIAL && s.queue == *FIGHTER_STATUS_KIND_NONE {
        if s.motion == FALL_SPECIAL_MOTION {
            return Observation::InFall { paused: s.stop || s.changing };
        }
        if s.changing && matches!(timer.timer, Timer::Waiting(_)) {
            return Observation::Awaiting;
        }
    }
    if s.status == timer.source_status && s.motion == timer.source_motion
        && s.queue == *FIGHTER_STATUS_KIND_FALL_SPECIAL {
        return Observation::Awaiting;
    }
    Observation::Interrupted
}

#[derive(PartialEq, Eq)]
enum TimerEvent { None, Started, Cancelled, Expired }

unsafe fn advance_timer(boma: *mut BattleObjectModuleAccessor, current: Option<Snapshot>, after_cancel: bool) {
    if boma.is_null() || TIMERS.with(|state| state.is_empty()) { return; }
    let id = (*boma).battle_object_id;
    let now = crate::slight::frame_context::match_ticks();
    let after_win = crate::slight::frame_context::is_after_win();
    let event = TIMERS.with(|timers| {
        let Some(i) = timers.iter().position(|entry| entry.owner.id == id && entry.after_cancel == after_cancel) else {
            return TimerEvent::None;
        };
        let timer = &mut timers[i];
        let observation = if after_win || timer.last_tick.is_some_and(|last| now < last) {
            Observation::Interrupted
        } else {
            current.map_or(Observation::Interrupted, |s| timer_observation(timer, s))
        };
        // One sample per match tick, not one per motion frame. Interruptions
        // still cancel immediately, even during a repeated callback.
        if observation != Observation::Interrupted && timer.last_tick == Some(now) {
            return TimerEvent::None;
        }
        match timer.timer.step(observation) {
            Step::Keep(next) => {
                let started = matches!(timer.timer, Timer::Waiting(_))
                    && matches!(next, Timer::Running(_));
                timer.timer = next;
                if matches!(observation, Observation::InFall { .. }) {
                    timer.last_tick = Some(now);
                }
                if started { TimerEvent::Started } else { TimerEvent::None }
            }
            Step::Cancel => {
                timers.remove(i);
                TimerEvent::Cancelled
            }
            Step::Expire => {
                timers.remove(i);
                TimerEvent::Expired
            }
        }
    });
    match event {
        TimerEvent::None => (),
        TimerEvent::Started => note(format!("RECOVERY timer started id={id} tick={now}")),
        TimerEvent::Cancelled => note(format!("RECOVERY timer cancelled id={id} tick={now}")),
        TimerEvent::Expired => {
            // No retries or forced status changes. Native queued exits win.
            if let Some(s) = Snapshot::read(boma) {
                if s.status == *FIGHTER_STATUS_KIND_FALL_SPECIAL && s.motion == FALL_SPECIAL_MOTION
                    && s.situation == *SITUATION_KIND_AIR && !s.stop && !s.changing
                    && s.queue == *FIGHTER_STATUS_KIND_NONE {
                    StatusModule::change_status_request_from_script(boma, *FIGHTER_STATUS_KIND_FALL, false);
                    note(format!("RECOVERY timer expired id={id} tick={now} motion_frame={:.2} queue={:#x}",
                        s.frame, StatusModule::status_kind_que_from_script(boma) as i32));
                }
            }
        }
    }
}

// Runs after the cancel callback. A queued or completed cancel wins.
// Keep this state independent of the diagnostic line budget.
pub(super) unsafe fn early_tick(boma: *mut BattleObjectModuleAccessor) {
    if boma.is_null() { return; }
    sync_session();
    let id = (*boma).battle_object_id;
    if !crate::slight::jab_cancel::recovery_can_request() {
        EARLY_PREVIOUS.with(|state| state.retain(|p| p.owner.id != id));
        return;
    }
    let current = Snapshot::read(boma);
    let current = if TIMERS.with(|state| state.iter().any(|entry| entry.owner.id == id && entry.after_cancel)) {
        advance_timer(boma, current, true);
        Snapshot::read(boma)
    } else { current };
    if manual_tick(boma, current) { return; }
    if descent_tick(boma, current) { return; }
    let current = current.filter(|s| {
        RULES.read().iter().map(RuleWire::rule).any(|rule| matches!(rule.trigger, Trigger::AtFrame(_))
            && rule.owns(s.owner.kind, s.owner.costume) && rule.status == s.status
            && rule.motions.contains(&s.motion))
    });
    let after_win = crate::slight::frame_context::is_after_win();
    let (Some(s), Some(previous)) = EARLY_PREVIOUS.with(|entries| {
        let old = entries.iter().position(|p| p.owner.id == id).map(|i| entries.remove(i));
        let Some(s) = current else { return (None, None); };
        if after_win || s.situation != *SITUATION_KIND_AIR
            || s.queue != *FIGHTER_STATUS_KIND_NONE || !s.frame.is_finite() {
            return (None, None);
        }
        let previous = old.filter(|p| p.owner == s.owner && p.status == s.status
            && p.motion == s.motion && p.frame <= s.frame);
        // Keep the last active sample during stop; never act on an interrupted move.
        let sample = if s.stop || s.changing { previous.unwrap_or(s) } else { s };
        if entries.len() >= 16 { entries.remove(0); }
        entries.push(sample);
        (Some(s), previous)
    }) else { return; };
    let request = Request {
        kind: s.owner.kind, costume: s.owner.costume, status: s.status, motion: s.motion,
        target: Fall::Normal, air: s.situation == *SITUATION_KIND_AIR,
        ended: s.end, stopped: s.stop, changing: s.changing,
        queued: s.queue != *FIGHTER_STATUS_KIND_NONE, clear_buffer: false,
    };
    let plan = policy::early_plan_iter(RULES.read().iter().map(RuleWire::rule), request, previous.frame, s.frame);
    let Some(plan) = plan else { return; };
    let target = fall_status(plan.target);
    // No re-tries or clearing of the queue. The natural ending is still a fallback.
    StatusModule::change_status_request_from_script(boma, target, false);
    let after = StatusModule::status_kind(boma);
    let queue = StatusModule::status_kind_que_from_script(boma) as i32;
    if queue == target || after == target {
        if let Some(slot) = plan.reuse { arm_reuse(s, slot); }
        if let Some(frames) = plan.limit { arm_timer(s, frames); }
    }
    note(format!("RECOVERY early id={id} kind={} costume={} status={:#x} motion={:#x} previous={:.2} frame={:.2} target={target:#x} after={after:#x} queue={queue:#x}",
        s.owner.kind, s.owner.costume, s.status, s.motion, previous.frame, s.frame));
}

struct ManualPhase {
    sample: Snapshot,
    tick: u64,
    clock: Option<policy::ManualClock>,
}

static MANUAL_PHASES: Entries<ManualPhase> = Entries::new();

// Match the selected motion to its live status. Only a witnessed phase entry
// arms the clock; frame zero in a loop or enabling a rule mid-move does not.
unsafe fn manual_tick(boma: *mut BattleObjectModuleAccessor, current: Option<Snapshot>) -> bool {
    let id = (*boma).battle_object_id;
    let scoped = current.filter(|s| RULES.read().iter().any(|r| r.requires_manual()
        && r.rule().owns(s.owner.kind, s.owner.costume)));
    let Some(s) = scoped.filter(|_| !crate::slight::frame_context::is_after_win()) else {
        MANUAL_PHASES.with(|state| state.retain(|p| p.sample.owner.id != id));
        return false;
    };
    let now = crate::slight::frame_context::match_ticks();
    let air = s.situation == *SITUATION_KIND_AIR;
    let queued = s.queue != *FIGHTER_STATUS_KIND_NONE;
    let selected = if air {
        policy::manual_plan(RULES.read().iter().map(RuleWire::rule),
            s.owner.kind, s.owner.costume, s.status, s.motion)
    } else { None };
    let (started, exit) = MANUAL_PHASES.with(|entries| {
        let old = entries.iter().position(|p| p.sample.owner.id == id).map(|i| entries.remove(i));
        let old = old.filter(|p| p.sample.owner == s.owner && now >= p.tick && now - p.tick <= 4);
        let same = old.as_ref().is_some_and(|p| p.sample.status == s.status
            && p.sample.motion == s.motion && p.sample.situation == s.situation);
        let witnessed = old.is_some() && !same || old.is_none() && s.changing && s.frame == 0.0;
        let mut clock = if same { old.and_then(|p| p.clock) } else { None };
        let mut started = false;
        let mut exit = false;
        if let Some((trigger, _)) = selected {
            if witnessed && !queued {
                clock = policy::ManualClock::new(trigger, now, s.frame);
                started = clock.is_some();
            } else if let Some(clock) = clock.as_mut() {
                exit = clock.step(now, s.frame, s.stop || s.changing, queued);
            }
        } else {
            clock = None;
        }
        if entries.len() >= 16 { entries.remove(0); }
        entries.push(ManualPhase { sample: s, tick: now, clock });
        (started, exit)
    });
    let Some((trigger, plan)) = selected else { return false; };
    if started {
        note(format!("RECOVERY manual started id={id} status={:#x} motion={:#x} trigger={trigger:?} tick={now} frame={:.2}",
            s.status, s.motion, s.frame));
    }
    if exit && Snapshot::read(boma).is_some_and(|p| p.owner == s.owner && p.status == s.status
        && p.motion == s.motion && p.situation == *SITUATION_KIND_AIR
        && p.queue == *FIGHTER_STATUS_KIND_NONE && !p.stop && !p.changing)
    {
        let target = fall_status(plan.target);
        StatusModule::change_status_request_from_script(boma, target, false);
        let after = StatusModule::status_kind(boma);
        let queue = StatusModule::status_kind_que_from_script(boma) as i32;
        if after == target || queue == target {
            if let Some(frames) = plan.limit { arm_fall_timer(s, frames, true); }
        }
        note(format!("RECOVERY manual exit id={id} status={:#x} motion={:#x} tick={now} frame={:.2} target={target:#x} after={after:#x} queue={queue:#x}",
            s.status, s.motion, s.frame));
    }
    true
}

struct ActiveDescent {
    source: RecoveryScope,
    owner: Owner,
    clock: policy::DescentClock,
}

static DESCENTS: Entries<ActiveDescent> = Entries::new();

// Called after the custom cancel callback. No new hooks, no direct flag writes.
// Arm only on a witnessed status entry, not on frame zero of a repeated loop.
unsafe fn descent_tick(boma: *mut BattleObjectModuleAccessor, current: Option<Snapshot>) -> bool {
    let id = (*boma).battle_object_id;
    let active = current.and_then(|s| {
        if s.situation != *SITUATION_KIND_AIR || !policy::is_forced_descent(s.owner.kind, s.status, s.motion)
            || crate::slight::frame_context::is_after_win() { return None; }
        let duration = policy::descent_duration(RULES.read().iter().map(RuleWire::rule),
            s.owner.kind, s.owner.costume, s.status, s.motion)?;
        Some((s, duration))
    });
    let Some((s, duration)) = active else {
        DESCENTS.with(|state| state.retain(|entry| entry.owner.id != id));
        return false;
    };
    let now = crate::slight::frame_context::match_ticks();
    let queued = s.queue != *FIGHTER_STATUS_KIND_NONE;
    let (started, exit) = DESCENTS.with(|entries| {
        entries.retain(|entry| entry.owner.id != id || entry.owner == s.owner);
        if let Some(entry) = entries.iter_mut().find(|entry| entry.owner == s.owner) {
            return (false, entry.clock.step(now, s.stop || s.changing, queued));
        }
        if !s.changing || s.frame != 0.0 || queued { return (false, false); }
        if entries.len() >= 16 { entries.remove(0); }
        entries.push(ActiveDescent { owner: s.owner, source: s.scope(), clock: policy::DescentClock::new(duration, now) });
        (true, false)
    });
    if started { note(format!("RECOVERY descent started id={id} duration={duration} tick={now}")); }
    if exit {
        // Re-read the scoped state after releasing all locks; never override another exit.
        if Snapshot::read(boma).is_some_and(|p| p.owner == s.owner && p.status == s.status
            && p.motion == s.motion && p.situation == *SITUATION_KIND_AIR
            && p.queue == *FIGHTER_STATUS_KIND_NONE && !p.stop && !p.changing)
        {
            StatusModule::change_status_request_from_script(boma, *FIGHTER_STATUS_KIND_FALL, false);
            note(format!("RECOVERY descent exit id={id} tick={now} after={:#x} queue={:#x}",
                StatusModule::status_kind(boma), StatusModule::status_kind_que_from_script(boma) as i32));
        }
    }
    true
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    sync_session();
    observe_native_entry(boma);
    refresh_reuse(boma, None);
    let current = Snapshot::read(boma);
    let now = crate::slight::frame_context::match_ticks();
    if !boma.is_null() {
        let id = (*boma).battle_object_id;
        REWRITES.with(|state| state.retain(|(owner, receipt)| {
            receipt.tick == now && (owner.id != id || current.is_some_and(|s|
                s.owner == *owner && s.status == receipt.source.status
                && s.motion == receipt.source.motion && s.frame.to_bits() == receipt.frame_bits
                && s.situation == *SITUATION_KIND_AIR && !s.stop && !s.changing && s.end
                && fall_kind(s.queue) == Some(receipt.applied)))
        }));
    }
    if let Some(source) = current { arm_configured_reuse(source); }
    advance_timer(boma, current, false);
    if LINES.load(Ordering::Relaxed) >= MAX_LINES { return; }
    let Some(current) = current else { return; };
    let previous = PREVIOUS.with(|entries| {
        if let Some(i) = entries.iter().position(|p| p.owner.id == current.owner.id) {
            let previous = std::mem::replace(&mut entries[i], current);
            (previous.owner == current.owner).then_some(previous)
        } else {
            if entries.len() >= 16 { entries.remove(0); }
            entries.push(current);
            None
        }
    });
    let changed = previous.map_or(true, |p| {
        p.status != current.status || p.motion != current.motion || p.situation != current.situation
    });
    if changed && (current.relevant() || previous.is_some_and(|p| p.relevant())) {
        let from = previous.map_or_else(|| "unobserved".to_owned(), Snapshot::describe);
        note(format!("RECOVERY observed from=[{from}] to=[{}]", current.describe()));
    }
}
