//! Opt-in readback on the training driver. No borrowed fighter or native
//! address is sent over TCP. Dropped samples leave visible sequence gaps.
use super::{
    tcp,
    window::{Sample, Watch},
};
use crate::slight::{agents, hitbox_viewer, hurtbox_geometry, jab_cancel, recovery_trace, ver};
use parking_lot::Mutex;
use serde_json::json;
use smash::app::{
    self,
    lua_bind::{
        AttackModule, ControlModule, HitModule, KineticModule, MotionModule, PostureModule,
        StatusModule, StopModule,
    },
    BattleObjectModuleAccessor,
};
use smash::lib::lua_const::*;
use std::cell::Cell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[derive(Default)]
struct Recorder {
    watch: Option<Arc<Watch>>,
    client: u64,
    generation: u64,
    seq: u64,
    identity: Option<(u32, usize, i32, i32)>,
    incarnation: u64,
}

static RECORD: Mutex<Option<Recorder>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);
thread_local! {
    // Only the call to live::tick on this same driver pass can use the sample.
    static CURRENT: Cell<Option<Sample>> = const { Cell::new(None) };
}

pub(super) fn set(client: u64, generation: u64, watch: Option<Watch>) {
    if watch.is_none() && !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let mut record = RECORD.lock();
    if let Some(watch) = watch {
        let r = record.get_or_insert_with(Recorder::default);
        r.client = client;
        r.generation = generation;
        r.watch = Some(Arc::new(watch));
    } else {
        *record = None;
    }
    ENABLED.store(record.is_some(), Ordering::Release);
}

pub(super) fn ready(watch: &Watch, client: u64, active: u64) -> Result<bool, &'static str> {
    if !ver::is_13_0_5() || !unsafe { app::smashball::is_training_mode() } {
        return Err("measurement requires training on 13.0.5");
    }
    watch.ready(client, active, CURRENT.with(Cell::take))
}

/// Called after the injection, geometry and movement passes, before the next
/// Live publication. A motion frame of zero corresponds to F1 in the editor.
pub(crate) unsafe fn observe(boma: *mut BattleObjectModuleAccessor) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    CURRENT.with(|slot| slot.set(None));
    if !tcp::has_client() || !app::smashball::is_training_mode() {
        return;
    }
    let Some(id) = agents::boid_from_module(boma) else {
        return;
    };
    let Some(target) = hitbox_viewer::rule_target(boma) else {
        return;
    };
    let (client, generation, seq, incarnation, watch) = {
        let Some(mut slot) = RECORD.try_lock() else {
            return;
        };
        let Some(r) = slot.as_mut() else {
            return;
        };
        if r.client != tcp::client_id() {
            return;
        }
        let identity = (id, boma as usize, target.fighter_kind, target.costume);
        if r.identity != Some(identity) {
            r.identity = Some(identity);
            r.incarnation += 1;
        }
        let Some(watch) = r.watch.clone() else {
            return;
        };
        r.seq += 1;
        (r.client, r.generation, r.seq, r.incarnation, watch)
    };
    let kind = target.fighter_kind;
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    let stopped = StopModule::is_stop(boma);
    let status = StatusModule::status_kind(boma);
    let watched = kind == watch.kind && motion == watch.motion;
    let mut attacks = 0u32;
    let mut parts = None;
    let mut whole = None;
    let mut stall = None;
    if watched {
        CURRENT.with(|slot| {
            slot.set(Some(Sample {
                client,
                generation,
                kind,
                motion,
                frame,
                stopped,
            }))
        });
        for i in 0..8 {
            if AttackModule::is_attack(boma, i, false) {
                attacks |= 1 << i;
            }
        }
        if !watch.bones.is_empty() {
            parts = hurtbox_geometry::measure_parts(boma, &watch.bones);
            whole = Some(HitModule::get_whole(boma, 0));
        }
        stall = hitbox_viewer::measure_stall(boma);
    }
    let contact = watched
        && (AttackModule::is_infliction_status(boma, *COLLISION_KIND_MASK_HIT)
            || AttackModule::is_infliction_status(boma, *COLLISION_KIND_MASK_SHIELD));
    let (locked, timer) = recovery_trace::measure_recovery(id, boma as usize);
    let whiff = jab_cancel::measure_whiff(id, boma as usize, motion, status);
    // A movement trace can be delivered after a project switch. Sample WALK on
    // the same tick as the generation, including transitions between walk speeds.
    let walk = if kind == watch.kind && status == *FIGHTER_STATUS_KIND_WALK {
        Some(json!({
            "ratios": crate::slight::fighter_traits::walk_ratios(boma),
            "stick": ControlModule::get_stick_x(boma),
            "speed": KineticModule::get_sum_speed_x(boma, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL),
            "pos": PostureModule::pos_x(boma),
        }))
    } else {
        None
    };
    let body = json!({
        "client":client,"generation":generation,"seq":seq,"object":id,"incarnation":incarnation,
        "kind":kind,"costume":target.costume,"motion":motion,"frame":frame,"status":status,
        "stopped":stopped,"air":StatusModule::situation_kind(boma)==*SITUATION_KIND_AIR,
        "attacks":attacks,"contact":contact,"whole":whole,"parts":parts,
        "stall":stall,"locked":locked,"timer":timer,"whiff":whiff,"walk":walk
    });
    tcp::queue(json!({"header":"TrainingFrame","body":body}).to_string());
}
