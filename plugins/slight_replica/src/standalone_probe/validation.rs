//! Optional training evidence for both runtime owners. Separate from the Live
//! connection so a disconnect or a standalone run can still be observed.
mod ledger;
#[cfg(feature="shared-live")]
mod inbox;

use crate::slight::{agents, diag, hitbox_viewer, hurtbox_geometry, jab_cancel, recovery_trace, smash_utils, ver};
use ledger::{Config, Ledger};
use parking_lot::Mutex;
use serde_json::{json, Value};
use smash::app::{self, lua_bind::*, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static LOST: AtomicU64 = AtomicU64::new(0);
static SESSION: Mutex<Option<Capture>> = Mutex::new(None);
const MAX_EVENTS: usize = 16384;
#[cfg(feature="shared-live")]
static WORKER: std::sync::OnceLock<inbox::Inbox> = std::sync::OnceLock::new();

struct Capture {
    config: Config,
    log: Ledger,
    samples: u64,
    cost: u64,
    #[cfg(feature="shared-live")]
    cursor: usize,
}

fn clock() -> u64 { unsafe { skyline::nn::os::GetSystemTick() } }

impl Capture {
    fn emit(&mut self, event: &str, data: Value) {
        self.log.seq += 1;
        diag::note(format!("V75 {}", json!({
            "run": self.config.run, "seq": self.log.seq, "tick": self.log.tick,
            "client": self.log.client, "generation": self.log.generation,
            "time": clock(), "event": event, "data": data
        })));
    }
}

pub(super) fn start() {
    use std::io::Read;
    let Ok(file) = std::fs::File::open("sd:/slight/validation-v1.json") else { return };
    let mut raw = Vec::new();
    if file.take(2049).read_to_end(&mut raw).is_err() || raw.len() > 2048 { return; }
    let Ok(config) = serde_json::from_slice::<Config>(&raw) else { return };
    if !config.valid(env!("VISIONARY_REVISION")) || !ver::is_13_0_5() {
        diag::note("Validation disabled: check build, game and measurement bounds");
        return;
    }
    #[cfg(feature="shared-live")]
    if WORKER.set(inbox::Inbox::new(MAX_EVENTS)).is_err() { return; }
    let mut c = Capture {
        config, log: Ledger::default(), samples: 0, cost: 0,
        #[cfg(feature="shared-live")]
        cursor: 0,
    };
    c.emit("start", json!({"config":c.config, "live":cfg!(feature="shared-live"),
        "worker_clock":cfg!(feature="shared-live"), "game":"13.0.5","disabled":smash_utils::disabled_subsystems()}));
    *SESSION.lock() = Some(c);
    ACTIVE.store(true, Ordering::Release);
}

fn record(f: impl FnOnce(&mut Capture)) {
    if !ACTIVE.load(Ordering::Acquire) { return; }
    let Some(mut slot) = SESSION.try_lock() else {
        LOST.fetch_add(1, Ordering::Relaxed);
        return;
    };
    if let Some(c) = slot.as_mut().filter(|c| c.log.tick < c.config.ticks) {
        let start = clock();
        #[cfg(feature="shared-live")]
        drain(c, false);
        f(c);
        c.cost += clock().wrapping_sub(start);
    }
}

fn event(c: &mut Capture, name: &str, data: Value) {
    if c.log.events >= MAX_EVENTS {
        LOST.fetch_add(1, Ordering::Relaxed);
        return;
    }
    c.log.events += 1;
    c.emit(name, data);
}

// Do not take SESSION on the socket thread. In particular, a slow first
// publication must not make fighter(), tick() and the next fighter all fail.
#[cfg(feature="shared-live")]
pub(super) fn worker(name: &'static str, client: u64, generation: u64) {
    if !ACTIVE.load(Ordering::Acquire) { return; }
    if let Some(inbox) = WORKER.get() {
        inbox.push(inbox::Notice { name, client, generation, time: clock() });
    }
}

#[cfg(feature="shared-live")]
fn drain(c: &mut Capture, close: bool) {
    let Some(inbox) = WORKER.get() else { return };
    let mut cursor = c.cursor;
    let lost = inbox.drain(&mut cursor, close, |n| {
        event(c, n.name, json!({"client":n.client, "generation":n.generation,
            "partial":false, "worker_time":n.time}));
    });
    c.cursor = cursor;
    if lost != 0 { LOST.fetch_add(lost as u64, Ordering::Relaxed); }
}

#[cfg(feature="shared-live")]
pub(super) fn update(name: &str, client: u64, generation: u64, partial: bool) {
    record(|c| {
        if matches!(name, "installed" | "restored") {
            c.log.client = client;
            c.log.generation = generation;
        }
        event(c, name, json!({"client":client,"generation":generation,"partial":partial}));
    });
}

// A completed dispatch is not a hit. Keep the two signals separate.
pub(crate) fn dispatch(id: u32, kind: i32, costume: i32, motion: u64, frame: f32,
    category: u8, command: Option<&str>, fingerprint: u64) {
    if !ACTIVE.load(Ordering::Acquire) || !unsafe { app::smashball::is_training_mode() } { return; }
    record(|c| {
        if c.config.kind == kind && c.config.motion == motion && c.config.stride == 1 {
            event(c, "dispatch", json!({"object":id, "kind":kind, "costume":costume,
                "motion":motion, "frame":frame, "category":category,
                "command":command.map(|s| s.chars().take(64).collect::<String>()), "site":fingerprint}));
        }
    });
}

/// Called on each fighter's own callback, never by dereferencing a cached pointer.
pub(crate) unsafe fn fighter(boma: *mut BattleObjectModuleAccessor) {
    if !ACTIVE.load(Ordering::Acquire) || !app::smashball::is_training_mode() { return; }
    record(|c| {
        let (Some(id), Some(target)) = (agents::boid_from_module(boma), hitbox_viewer::rule_target(boma)) else {
            LOST.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let status = StatusModule::status_kind(boma);
        let kind = target.fighter_kind;
        let costume = target.costume;
        let Some(serial) = c.log.observe(id, (boma as usize,kind,costume), status == *FIGHTER_STATUS_KIND_REBIRTH) else {
            LOST.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if c.log.tick % c.config.stride != 0 { return; }
        let motion = MotionModule::motion_kind(boma);
        let frame = MotionModule::frame(boma);
        let damage = DamageModule::damage(boma,0);
        let mut attacks = 0u32;
        for i in 0..8 {
            if AttackModule::is_attack(boma,i,false) { attacks |= 1 << i; }
        }
        let parts = if kind == c.config.kind && motion == c.config.motion && !c.config.bones.is_empty() {
            hurtbox_geometry::measure_parts(boma,&c.config.bones)
        } else { None };
        let (locked,timer) = recovery_trace::measure_recovery(id,boma as usize);
        c.samples += 1;
        c.emit("fighter", json!({
            "object":id,"serial":serial,"kind":kind,"costume":costume,"status":status,
            "motion":motion,"frame":frame,"attacks":attacks,"damage":damage,"parts":parts,
            "locked":locked,"timer":timer,"stopped":StopModule::is_stop(boma),
            "air":StatusModule::situation_kind(boma)==*SITUATION_KIND_AIR,
            "rate":MotionModule::rate(boma),"whole":HitModule::get_whole(boma,0),
            "stall":hitbox_viewer::measure_stall(boma),
            "whiff":jab_cancel::measure_whiff(id,boma as usize,motion,status),
            "hit":AttackModule::is_infliction_status(boma,*COLLISION_KIND_MASK_HIT),
            "shield":AttackModule::is_infliction_status(boma,*COLLISION_KIND_MASK_SHIELD),
            "x":PostureModule::pos_x(boma),
            "speed":KineticModule::get_sum_speed_x(boma,*KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL)
        }));
    });
}

pub(crate) fn tick() {
    if !ACTIVE.load(Ordering::Acquire) || !unsafe { app::smashball::is_training_mode() } { return; }
    record(|c| {
        #[cfg(feature="shared-live")]
        if c.log.tick + 1 == c.config.ticks { drain(c, true); }
        c.log.tick += 1;
        let end = c.log.tick == c.config.ticks;
        if end || c.log.tick % 600 == 0 {
            c.emit(if end { "end" } else { "checkpoint" }, json!({
                "lost":LOST.load(Ordering::Relaxed), "samples":c.samples, "cost_ticks":c.cost
            }));
        }
        if end { ACTIVE.store(false,Ordering::Release); }
    });
}
