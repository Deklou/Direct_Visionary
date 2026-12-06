//! Temporary recovery experiment for Wolf Side B and Mario Up B.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use smash::app::lua_bind::{MotionModule, StatusModule, StopModule, WorkModule};
use smash::app::BattleObjectModuleAccessor;
use smash::lib::lua_const::*;

const MAX_LINES: u32 = 512;
static LINES: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    id: u32,
    address: usize,
    kind: i32,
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

impl Snapshot {
    unsafe fn read(boma: *mut BattleObjectModuleAccessor) -> Option<Self> {
        if boma.is_null()
            || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        {
            return None;
        }
        let kind = smash::app::utility::get_kind(&mut *boma);
        if kind != *FIGHTER_KIND_WOLF && kind != *FIGHTER_KIND_MARIO {
            return None;
        }
        Some(Self {
            id: (*boma).battle_object_id,
            address: boma as usize,
            kind,
            status: StatusModule::status_kind(boma),
            motion: MotionModule::motion_kind(boma),
            frame: MotionModule::frame(boma),
            situation: StatusModule::situation_kind(boma),
            queue: StatusModule::status_kind_que_from_script(boma) as i32,
            stop: StopModule::is_stop(boma),
            changing: StatusModule::is_changing(boma),
            end: MotionModule::is_end(boma),
            landing: WorkModule::get_float(boma, *FIGHTER_INSTANCE_WORK_ID_FLOAT_LANDING_FRAME),
        })
    }

    unsafe fn relevant(self) -> bool {
        if self.status == *FIGHTER_STATUS_KIND_FALL_SPECIAL
            || self.status == *FIGHTER_STATUS_KIND_LANDING_FALL_SPECIAL
        {
            return true;
        }
        if self.kind == *FIGHTER_KIND_WOLF {
            // special_s_start / special_air_s_start / special_s / special_air_s /
            // special_s_end / special_air_s_end
            matches!(self.motion, 0xf3c6351ed | 0x1337fadc39 | 0x976c3b29b |
                0xd2b3a620b | 0xdb8bd3614 | 0x1158d0953d)
        } else {
            // special_hi / special_air_hi (Mario+0x3860).
            matches!(self.motion, 0xa28f17495 | 0xed8a31e01)
        }
    }

    fn describe(self) -> String {
        format!(
            "id={} kind={} status={:#x} motion={:#x} frame={:.2} situation={} queue={:#x} stop={} changing={} end={} landing={:.2}",
            self.id, self.kind, self.status, self.motion, self.frame, self.situation,
            self.queue, self.stop, self.changing, self.end, self.landing
        )
    }
}

fn note(line: String) {
    if LINES.fetch_add(1, Ordering::Relaxed) < MAX_LINES {
        crate::slight::diag::note(line);
    }
}

pub(super) unsafe fn before_request(
    boma: *mut BattleObjectModuleAccessor, target: i32,
) -> Option<Snapshot> {
    let source = Snapshot::read(boma)?;
    (source.relevant() || target == *FIGHTER_STATUS_KIND_FALL_SPECIAL
        || target == *FIGHTER_STATUS_KIND_LANDING_FALL_SPECIAL
        || (source.kind == *FIGHTER_KIND_MARIO && target == *FIGHTER_STATUS_KIND_SPECIAL_HI)).then_some(source)
}

// Only the two natural airborne endings confirmed by the baseline trace.
pub(super) unsafe fn recovery_target(source: Option<Snapshot>, target: i32, clear_buffer: bool) -> i32 {
    if target != *FIGHTER_STATUS_KIND_FALL_SPECIAL || clear_buffer {
        return target;
    }
    let Some(s) = source else { return target; };
    if s.situation != *SITUATION_KIND_AIR || !s.end || s.stop || s.changing
        || s.queue != *FIGHTER_STATUS_KIND_NONE {
        return target;
    }
    let wolf = s.kind == *FIGHTER_KIND_WOLF && s.status == 0x1dd && s.motion == 0x1158d0953d;
    let mario = s.kind == *FIGHTER_KIND_MARIO && s.status == *FIGHTER_STATUS_KIND_SPECIAL_HI
        && matches!(s.motion, 0xa28f17495 | 0xed8a31e01);
    if wolf || mario { *FIGHTER_STATUS_KIND_FALL } else { target }
}

pub(super) unsafe fn after_request(
    boma: *mut BattleObjectModuleAccessor,
    source: Option<Snapshot>,
    target: i32,
    applied: i32,
    clear_buffer: bool,
    result: u64,
) {
    let Some(source) = source else { return; };
    let after = StatusModule::status_kind(boma);
    let queue = StatusModule::status_kind_que_from_script(boma) as i32;
    if source.kind == *FIGHTER_KIND_MARIO && target == *FIGHTER_STATUS_KIND_FALL_SPECIAL
        && applied == *FIGHTER_STATUS_KIND_FALL
        && (queue == applied || after == applied) {
        arm_reuse(source);
    }
    if LINES.load(Ordering::Relaxed) >= MAX_LINES { return; }
    note(format!(
        "RECOVERY request {} target={target:#x} applied={applied:#x} clear_buffer={clear_buffer} result={result:#x} after={after:#x} queue_after={queue:#x}",
        source.describe()
    ));
}

struct ReuseLock {
    id: u32,
    address: usize,
    reported: bool,
}

thread_local! {
    static PREVIOUS: RefCell<Vec<Snapshot>> = const { RefCell::new(Vec::new()) };
    static REUSE_LOCKS: RefCell<Vec<ReuseLock>> = const { RefCell::new(Vec::new()) };
}

fn arm_reuse(source: Snapshot) {
    REUSE_LOCKS.with(|state| {
        let mut locks = state.borrow_mut();
        locks.retain(|entry| entry.id != source.id);
        if locks.len() >= 16 { locks.remove(0); }
        locks.push(ReuseLock { id: source.id, address: source.address, reported: false });
    });
    note(format!("RECOVERY reuse armed id={} motion={:#x}", source.id, source.motion));
}

// Experimental policy, separate from freefall: one Mario Up B per airtime,
// renewed by ground, cliff, damage or stock reset. No native flags are written.
unsafe fn refresh_reuse(boma: *mut BattleObjectModuleAccessor, check: bool) -> bool {
    if boma.is_null() || REUSE_LOCKS.with(|state| state.borrow().is_empty()) {
        return false;
    }
    let id = (*boma).battle_object_id;
    let address = boma as usize;
    let tracked = REUSE_LOCKS.with(|state| {
        let mut locks = state.borrow_mut();
        locks.retain(|entry| entry.id != id || entry.address == address);
        locks.iter().any(|entry| entry.id == id && entry.address == address)
    });
    if !tracked { return false; }

    let mario = smash::app::utility::get_category(&mut *boma) == *BATTLE_OBJECT_CATEGORY_FIGHTER
        && smash::app::utility::get_kind(&mut *boma) == *FIGHTER_KIND_MARIO;
    let (status, situation) = if mario {
        (StatusModule::status_kind(boma), StatusModule::situation_kind(boma))
    } else {
        (-1, -1)
    };
    let reset = !mario || situation == *SITUATION_KIND_GROUND
        || situation == *SITUATION_KIND_CLIFF
        || [*FIGHTER_STATUS_KIND_ENTRY, *FIGHTER_STATUS_KIND_DEAD,
            *FIGHTER_STATUS_KIND_REBIRTH, *FIGHTER_STATUS_KIND_DAMAGE,
            *FIGHTER_STATUS_KIND_DAMAGE_AIR, *FIGHTER_STATUS_KIND_DAMAGE_FLY,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_ROLL, *FIGHTER_STATUS_KIND_DAMAGE_FLY_METEOR,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_LR, *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_U,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_D, *FIGHTER_STATUS_KIND_DAMAGE_FALL,
            *FIGHTER_STATUS_KIND_DAMAGE_FLY_REFLECT_JUMP_BOARD].contains(&status);
    if reset {
        REUSE_LOCKS.with(|state| state.borrow_mut().retain(|entry| entry.id != id));
        note(format!("RECOVERY reuse reset id={id} status={status:#x} situation={situation}"));
        return false;
    }

    if check && situation == *SITUATION_KIND_AIR {
        let first = REUSE_LOCKS.with(|state| {
            let mut locks = state.borrow_mut();
            if let Some(entry) = locks.iter_mut().find(|entry| entry.id == id && entry.address == address) {
                let first = !entry.reported;
                entry.reported = true;
                first
            } else {
                false
            }
        });
        if first {
            note(format!("RECOVERY reuse blocked id={id} status={status:#x}"));
        }
        return true;
    }
    false
}

pub(super) unsafe fn reuse_blocked(boma: *mut BattleObjectModuleAccessor) -> bool {
    refresh_reuse(boma, true)
}

// The previous callback is an observation, not an exact transition timestamp.
pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    refresh_reuse(boma, false);
    if LINES.load(Ordering::Relaxed) >= MAX_LINES { return; }
    let Some(current) = Snapshot::read(boma) else { return; };
    let previous = PREVIOUS.with(|state| {
        let mut entries = state.borrow_mut();
        let old = entries.iter().position(|p| p.id == current.id);
        if let Some(i) = old {
            let previous = std::mem::replace(&mut entries[i], current);
            (previous.address == current.address && previous.kind == current.kind)
                .then_some(previous)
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
