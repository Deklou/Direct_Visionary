//! Opt-in per-motion cancels through the native transition helpers.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use serde::Deserialize;
use smash::app::lua_bind::{AttackModule, ControlModule, FighterControlModuleImpl, GroundModule, ItemModule, LinkModule, MotionModule, StatusModule, StopModule, WorkModule};
use smash::app::BattleObjectModuleAccessor;
use smash::lib::lua_const::*;
use smash::lua2cpp::{L2CFighterBase, L2CFighterCommon};

#[path = "../../../../src/cancel_targets.rs"]
mod targets;
pub use targets::CancelTarget;

#[path = "../../../../src/cancel_sources.rs"]
mod sources;

#[path = "../../../../src/cancel_whiff.rs"]
mod whiff;

impl CancelTarget {
    unsafe fn command_flag(self) -> u32 {
        (match self {
            Self::Grab => *FIGHTER_PAD_CMD_CAT1_FLAG_CATCH,
            Self::Jab => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_N,
            Self::TiltF => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_S3,
            Self::TiltU => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_HI3,
            Self::TiltD => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_LW3,
            Self::SmashF => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_S4,
            Self::SmashU => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_HI4,
            Self::SmashD => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_LW4,
            Self::AirN => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_N,
            Self::AirF => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_F,
            Self::AirB => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_B,
            Self::AirU => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_HI,
            Self::AirD => *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_LW,
            Self::SpecialN => *FIGHTER_PAD_CMD_CAT1_FLAG_SPECIAL_N,
            Self::SpecialS => *FIGHTER_PAD_CMD_CAT1_FLAG_SPECIAL_S,
            Self::SpecialHi => *FIGHTER_PAD_CMD_CAT1_FLAG_SPECIAL_HI,
            Self::SpecialLw => *FIGHTER_PAD_CMD_CAT1_FLAG_SPECIAL_LW,
            Self::Walk => *FIGHTER_PAD_CMD_CAT1_FLAG_WALK,
            Self::Crouch => *FIGHTER_PAD_CMD_CAT1_FLAG_SQUAT,
            Self::Turn => *FIGHTER_PAD_CMD_CAT1_FLAG_TURN,
            Self::SpotDodge => *FIGHTER_PAD_CMD_CAT1_FLAG_ESCAPE,
            Self::RollF => *FIGHTER_PAD_CMD_CAT1_FLAG_ESCAPE_F,
            Self::RollB => *FIGHTER_PAD_CMD_CAT1_FLAG_ESCAPE_B,
            Self::Jump => *FIGHTER_PAD_CMD_CAT1_FLAG_JUMP | *FIGHTER_PAD_CMD_CAT1_FLAG_JUMP_BUTTON,
            Self::Dash => *FIGHTER_PAD_CMD_CAT1_FLAG_DASH | *FIGHTER_PAD_CMD_CAT1_FLAG_TURN_DASH,
            Self::Shield | Self::AirDodge | Self::DashAttack | Self::DashGrab
            | Self::PivotGrab | Self::AirLasso | Self::PlatformDrop | Self::Input | Self::FastFall => 0,
        }) as u32
    }

    unsafe fn matches_term(self, term: i32, air: bool, commands: u32) -> bool {
        let cat = |flag: i32| commands & flag as u32 != 0;
        match self {
            Self::Jump if air => [
                *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_JUMP_AERIAL,
                *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_JUMP_AERIAL_BUTTON,
                *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_FLY,
                *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_FLY_BUTTON,
                *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_FLY_NEXT,
            ].contains(&term),
            Self::Jump => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_JUMP_SQUAT
                || term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_JUMP_SQUAT_BUTTON,
            Self::Dash => (term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_DASH
                && cat(*FIGHTER_PAD_CMD_CAT1_FLAG_DASH))
                || (term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_TURN_DASH
                && cat(*FIGHTER_PAD_CMD_CAT1_FLAG_TURN_DASH)),
            Self::AirN | Self::AirF | Self::AirB | Self::AirU | Self::AirD =>
                term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_AIR,
            Self::Grab => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_CATCH,
            Self::DashAttack => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_DASH,
            Self::DashGrab => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_CATCH_DASH,
            Self::PivotGrab => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_CATCH_TURN,
            Self::AirLasso => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_AIR_LASSO,
            Self::PlatformDrop => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_PASS,
            Self::Jab => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK,
            Self::TiltF => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_S3,
            Self::TiltU => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_HI3,
            Self::TiltD => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_LW3,
            Self::SmashF => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_S4_START,
            Self::SmashU => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_HI4_START,
            Self::SmashD => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_LW4_START,
            Self::SpecialN => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_N,
            Self::SpecialS => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_S,
            Self::SpecialHi => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_HI,
            Self::SpecialLw => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_LW,
            Self::Walk => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_WALK,
            Self::Crouch => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SQUAT,
            Self::Turn => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_TURN,
            Self::Shield => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_GUARD_ON,
            Self::SpotDodge => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ESCAPE,
            Self::RollF => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ESCAPE_F,
            Self::RollB => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ESCAPE_B,
            Self::AirDodge => term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ESCAPE_AIR,
            Self::Input | Self::FastFall => false,
        }
    }

    unsafe fn command_active(self, boma: *mut BattleObjectModuleAccessor, commands: u32) -> bool {
        match self {
            Self::Shield | Self::AirDodge => ControlModule::check_button_on(boma, *CONTROL_PAD_BUTTON_GUARD),
            _ => commands & self.command_flag() != 0,
        }
    }

    unsafe fn movement_attack_requested(self, ctx: Context) -> bool {
        let grab = ctx.commands & *FIGHTER_PAD_CMD_CAT1_FLAG_CATCH as u32 != 0;
        let turn = ctx.commands & *FIGHTER_PAD_CMD_CAT1_FLAG_TURN_DASH as u32 != 0
            || [*FIGHTER_STATUS_KIND_TURN_DASH, *FIGHTER_STATUS_KIND_TURN_RUN,
                *FIGHTER_STATUS_KIND_TURN_RUN_BRAKE].contains(&ctx.status);
        let dash = ctx.commands & *FIGHTER_PAD_CMD_CAT1_FLAG_DASH as u32 != 0
            || [*FIGHTER_STATUS_KIND_DASH, *FIGHTER_STATUS_KIND_RUN].contains(&ctx.status);
        match self {
            Self::DashAttack => !grab && dash && !turn
                && (ctx.commands & *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_N as u32 != 0
                    || ControlModule::check_button_trigger(ctx.boma, *CONTROL_PAD_BUTTON_ATTACK)),
            Self::DashGrab => grab && dash && !turn,
            Self::PivotGrab => grab && turn,
            _ => false,
        }
    }

    // These actions have status-specific native checks (Dash/Run or Squat).
    // Do not execute those entire status loops on an unrelated source motion.
    // Instead request exactly the selected status, with an explicit input,
    // a grounded fighter and the native transition forbid still respected.
    unsafe fn request_ground_status(self, ctx: Context) -> bool {
        let (term, status) = match self {
            Self::DashAttack => (*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_DASH, *FIGHTER_STATUS_KIND_ATTACK_DASH),
            Self::DashGrab => (*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_CATCH_DASH, *FIGHTER_STATUS_KIND_CATCH_DASH),
            Self::PivotGrab => (*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_CATCH_TURN, *FIGHTER_STATUS_KIND_CATCH_TURN),
            Self::PlatformDrop => (*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_PASS, *FIGHTER_STATUS_KIND_PASS),
            _ => return false,
        };
        if ctx.air || !ctx.still_current() || status == ctx.status
            || !WorkModule::is_enable_transition_term(ctx.boma, term) {
            return false;
        }
        if self == Self::PlatformDrop && !GroundModule::is_passable_ground(ctx.boma) {
            return false;
        }
        StatusModule::change_status_request_from_script(ctx.boma, status, true);
        ctx.queued() == status || StatusModule::status_kind(ctx.boma) == status
    }

    unsafe fn run_native(self, fighter: &mut L2CFighterCommon, ctx: Context) -> bool {
        let air = ctx.air;
        match self {
            Self::Grab => fighter.sub_transition_group_check_ground_catch(),
            Self::AirLasso => fighter.sub_transition_group_check_air_lasso(),
            Self::DashAttack | Self::DashGrab | Self::PivotGrab | Self::PlatformDrop =>
                return self.request_ground_status(ctx),
            Self::Jab | Self::TiltF | Self::TiltU | Self::TiltD |
            Self::SmashF | Self::SmashU | Self::SmashD => fighter.sub_transition_group_check_ground_attack(),
            Self::AirN | Self::AirF | Self::AirB | Self::AirU | Self::AirD => fighter.sub_transition_group_check_air_attack(),
            Self::SpecialN | Self::SpecialS | Self::SpecialHi | Self::SpecialLw if air =>
                fighter.sub_transition_group_check_air_special(),
            Self::SpecialN | Self::SpecialS | Self::SpecialHi | Self::SpecialLw =>
                fighter.sub_transition_group_check_ground_special(),
            Self::Jump if air => fighter.sub_transition_group_check_air_jump_aerial(),
            Self::Jump => fighter.sub_transition_group_check_ground_jump(),
            Self::Walk | Self::Dash | Self::Crouch | Self::Turn =>
                fighter.sub_transition_group_check_ground(false.into()),
            Self::Shield => fighter.sub_transition_group_check_ground_guard(),
            Self::SpotDodge | Self::RollF | Self::RollB => fighter.sub_transition_group_check_ground_escape(),
            Self::AirDodge => fighter.sub_transition_group_check_air_escape(),
            Self::Input => return false,
            Self::FastFall => {
                if !ctx.air || !ctx.still_current()
                    || WorkModule::is_flag(ctx.boma, *FIGHTER_STATUS_WORK_ID_FLAG_RESERVE_DIVE) {
                    return false;
                }
                // Native checks own the input and kinetic restrictions. This is
                // only a dive reservation; the current kinetic may not use it.
                fighter.sub_air_check_dive();
                return WorkModule::is_flag(ctx.boma, *FIGHTER_STATUS_WORK_ID_FLAG_RESERVE_DIVE);
            },
        }.get_bool()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelCondition {
    #[default]
    Anytime,
    OnHit,
    OnShield,
    OnHitOrShield,
    OnWhiff,
}

/// Wire representation. The fighter is the game kind-name (e.g. mario); motion is Hash40.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct CancelRule {
    pub fighter: String,
    pub motion: u64,
    pub enabled: bool,
    pub target: CancelTarget,
    pub condition: CancelCondition,
    pub start_frame: u16,
    pub end_frame: u16,
    pub sync_combo: bool,
    /// None keeps legacy fighter-wide rules; Some restricts a rule to these costumes.
    /// An empty or unreadable costume scope never matches.
    pub costume_slots: Option<Vec<u8>>,
}

impl Default for CancelRule {
    fn default() -> Self {
        Self {
            fighter: String::new(),
            motion: 0,
            enabled: false,
            target: CancelTarget::Grab,
            condition: CancelCondition::Anytime,
            start_frame: 4,
            end_frame: 10,
            sync_combo: false,
            costume_slots: None,
        }
    }
}

impl CancelRule {
    fn matches_costume(&self, color: i32) -> bool {
        self.costume_slots.as_ref().is_none_or(|slots| {
            u8::try_from(color)
                .ok()
                .is_some_and(|color| slots.contains(&color))
        })
    }

    pub(crate) fn valid(&self) -> bool {
        self.enabled
            && !self.fighter.is_empty()
            && self.fighter.len() <= 40
            && self.fighter.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
            })
            && self.motion != 0
            && !(self.condition == CancelCondition::OnWhiff && self.sync_combo)
            && self.start_frame >= 1
            && self.start_frame <= self.end_frame
    }
}

pub(crate) const MAX_RULES: usize = 512;
static RULES: parking_lot::RwLock<Vec<CancelRule>> = parking_lot::RwLock::new(Vec::new());
static HAS_RULES: AtomicBool = AtomicBool::new(false);
static HAS_WHIFF_RULES: AtomicBool = AtomicBool::new(false);
// Bounded prototype diagnostics: one result of each kind per action and rules snapshot.
static PROBE_SUCCESS: AtomicU64 = AtomicU64::new(0);
static PROBE_FAILURE: AtomicU64 = AtomicU64::new(0);
static PROBE_BLOCK: AtomicU32 = AtomicU32::new(0);
static PROBE_AIR_INPUT: AtomicU32 = AtomicU32::new(0);
static PROBE_AIR_WINDOW: AtomicU32 = AtomicU32::new(0);
static PROBE_RAPID_JAB: AtomicU32 = AtomicU32::new(0);

/// Called by the existing TCP handler on the game thread, never in the hook.
pub fn set_rules(rules: Vec<CancelRule>) {
    let accepted: Vec<_> = rules.into_iter().filter(CancelRule::valid).take(MAX_RULES).collect();
    let count = accepted.len();
    {
        let mut current = RULES.write();
        HAS_WHIFF_RULES.store(accepted.iter().any(|rule| rule.condition == CancelCondition::OnWhiff), Ordering::Release);
        WHIFF_HISTORY.lock().retain(|entry| {
            let fighter = crate::slight::slight_consts::fighters::game_kind_name(entry.kind);
            accepted.iter().any(|r| r.condition == CancelCondition::OnWhiff
                && Some(r.fighter.as_str()) == fighter && r.motion == entry.motion
                && r.matches_costume(entry.costume))
        });
        *current = accepted;
    }
    PROBE_SUCCESS.store(0, Ordering::Relaxed);
    PROBE_FAILURE.store(0, Ordering::Relaxed);
    PROBE_BLOCK.store(0, Ordering::Relaxed);
    PROBE_AIR_INPUT.store(0, Ordering::Relaxed);
    PROBE_AIR_WINDOW.store(0, Ordering::Relaxed);
    PROBE_RAPID_JAB.store(0, Ordering::Relaxed);
    HAS_RULES.store(count != 0, Ordering::Release);
    crate::slight::diag::note(format!("cancel rules applied: {count}"));
}


static INSTALLED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Context {
    boma: *mut BattleObjectModuleAccessor,
    kind: i32,
    status: i32,
    motion: u64,
    air: bool,
    commands: u32,
    commands2: u32,
}

impl Context {
    unsafe fn read(boma: *mut BattleObjectModuleAccessor) -> Option<Self> {
        if !INSTALLED.load(Ordering::Acquire) || !HAS_RULES.load(Ordering::Acquire)
            || boma.is_null()
            || smash::app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        {
            return None;
        }
        let status = StatusModule::status_kind(boma);
        let situation = StatusModule::situation_kind(boma);
        if situation != *SITUATION_KIND_GROUND && situation != *SITUATION_KIND_AIR {
            return None;
        }
        Some(Self {
            boma, kind: smash::app::utility::get_kind(&mut *boma),
            status, motion: MotionModule::motion_kind(boma),
            air: situation == *SITUATION_KIND_AIR,
            commands: ControlModule::get_command_flag_cat(boma, 0) as u32,
            commands2: ControlModule::get_command_flag_cat(boma, 1) as u32,
        })
    }

    // No native calls while the rules lock is held.
    unsafe fn eligible(self) -> u64 {
        let Some(fighter) = crate::slight::slight_consts::fighters::game_kind_name(self.kind) else {
            return 0;
        };
        let costume = WorkModule::get_int(self.boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR);
        let frame = MotionModule::frame(self.boma);
        let combo = self.status == *FIGHTER_STATUS_KIND_ATTACK
            && WorkModule::is_flag(self.boma, *FIGHTER_STATUS_ATTACK_FLAG_ENABLE_COMBO);
        let mut masks = [0u64; 5];
        let mut observe_whiff = false;
        {
            let Some(rules) = RULES.try_read() else { return 0; };
            for rule in rules.iter().filter(|r| r.motion == self.motion && r.fighter == fighter
                && r.matches_costume(costume)) {
                observe_whiff |= rule.condition == CancelCondition::OnWhiff;
                if !rule.target.supports_situation(self.air) { continue; }
                if !(if rule.sync_combo { combo } else {
                    frame >= f32::from(rule.start_frame) && frame <= f32::from(rule.end_frame)
                }) {
                    continue;
                }
                let index = match rule.condition {
                    CancelCondition::Anytime => 0, CancelCondition::OnHit => 1,
                    CancelCondition::OnShield => 2, CancelCondition::OnHitOrShield => 3,
                    CancelCondition::OnWhiff => 4,
                };
                masks[index] |= rule.target.action_mask(self.air);
            }
        }
        let mut result = masks[0];
        if observe_whiff {
            if observe_whiff_history(self, costume, frame) {
                result |= masks[4];
            }
        } else {
            forget_whiff(self);
        }
        if (masks[1] | masks[3]) != 0
            && AttackModule::is_infliction_status(self.boma, *COLLISION_KIND_MASK_HIT) {
            result |= masks[1] | masks[3];
        }
        if (masks[2] | masks[3]) != 0
            && AttackModule::is_infliction_status(self.boma, *COLLISION_KIND_MASK_SHIELD) {
            result |= masks[2] | masks[3];
        }
        result
    }

    unsafe fn aerial_configured(self) -> bool {
        if !self.air { return false; }
        let Some(fighter) = crate::slight::slight_consts::fighters::game_kind_name(self.kind) else {
            return false;
        };
        let costume = WorkModule::get_int(self.boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR);
        RULES.try_read().is_some_and(|rules| rules.iter().any(|rule| {
            rule.fighter == fighter && rule.motion == self.motion && rule.matches_costume(costume)
                && (rule.target == CancelTarget::Input || CancelTarget::AERIALS.contains(&rule.target))
        }))
    }

    unsafe fn blocked(self, permitted_queue: bool) -> Option<(&'static str, u32)> {
        if !sources::source_allowed(self.kind, self.status) {
            Some(("source_status", 1))
        } else if StopModule::is_stop(self.boma) {
            Some(("stop", 2))
        } else if StatusModule::is_changing(self.boma) {
            Some(("changing", 4))
        } else if !permitted_queue
            && StatusModule::status_kind_que_from_script(self.boma) as i32 != *FIGHTER_STATUS_KIND_NONE {
            Some(("queued", 8))
        } else if LinkModule::is_link(self.boma, *LINK_NO_CAPTURE)
            || LinkModule::is_linked(self.boma, *LINK_NO_CAPTURE) {
            Some(("capture", 16))
        } else if ItemModule::is_have_item(self.boma, 0) {
            Some(("item", 32))
        } else {
            None
        }
    }

    unsafe fn same_source(self) -> bool {
        StatusModule::status_kind(self.boma) == self.status
            && MotionModule::motion_kind(self.boma) == self.motion
            && !StatusModule::is_changing(self.boma)
    }

    unsafe fn queued(self) -> i32 {
        StatusModule::status_kind_que_from_script(self.boma) as i32
    }

    unsafe fn still_current(self) -> bool {
        self.same_source() && self.queued() == *FIGHTER_STATUS_KIND_NONE
    }
}

// Store only observations, never a borrowed native object. Reset on rule
// removal, object identity, status, motion or animation restart.
struct WhiffEntry {
    id: u32,
    address: usize,
    kind: i32,
    costume: i32,
    status: i32,
    motion: u64,
    history: whiff::WhiffHistory,
}

static WHIFF_HISTORY: parking_lot::Mutex<Vec<WhiffEntry>> = parking_lot::Mutex::new(Vec::new());

#[cfg(feature = "shared-runtime")]
pub(crate) fn measure_whiff(id: u32, address: usize, motion: u64, status: i32) -> Option<(bool, bool, bool)> {
    WHIFF_HISTORY.try_lock()?.iter().find(|e| e.id == id && e.address == address
        && e.motion == motion && e.status == status).map(|e| e.history.observations())
}

unsafe fn forget_whiff(ctx: Context) {
    if !HAS_WHIFF_RULES.load(Ordering::Acquire) { return; }
    let id = (*ctx.boma).battle_object_id;
    WHIFF_HISTORY.lock().retain(|entry| entry.id != id);
}

unsafe fn observe_whiff_history(ctx: Context, costume: i32, frame: f32) -> bool {
    let id = (*ctx.boma).battle_object_id;
    let address = ctx.boma as usize;
    // Same direct-hitbox ID range as the existing live hitbox viewer.
    let active = (0..8).any(|id| AttackModule::is_attack(ctx.boma, id, false));
    let contact = AttackModule::is_infliction_status(ctx.boma, *COLLISION_KIND_MASK_HIT)
        || AttackModule::is_infliction_status(ctx.boma, *COLLISION_KIND_MASK_SHIELD);
    {
        let mut entries = WHIFF_HISTORY.lock();
        entries.retain(|entry| entry.id != id || (entry.address == address
            && entry.kind == ctx.kind && entry.costume == costume
            && entry.status == ctx.status && entry.motion == ctx.motion));
        if let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) {
            return entry.history.observe(frame, active, contact);
        }
        if entries.len() >= 32 { entries.remove(0); }
        let mut history = whiff::WhiffHistory::new(frame);
        let result = history.observe(frame, active, contact);
        entries.push(WhiffEntry { id, address, kind: ctx.kind, costume, status: ctx.status,
            motion: ctx.motion, history });
        result
    }
}

#[derive(Clone, Copy)]
struct TransitionScope {
    context: Context,
    target: CancelTarget,
    saw_term: bool,
    granted_term: bool,
}

// Observe the exact native ATTACK -> ATTACK_100 request. Do not suppress it
// before we know that the chosen action can actually be attempted.
#[derive(Clone, Copy)]
struct RapidRequest {
    id: u32,
    address: usize,
    kind: i32,
    costume: i32,
    motion: u64,
    tick: u64,
    frame_bits: u32,
    clear_buffer: bool,
}

impl RapidRequest {
    unsafe fn matches(self, ctx: Context) -> bool {
        self.id == (*ctx.boma).battle_object_id && self.address == ctx.boma as usize
            && self.kind == ctx.kind && self.motion == ctx.motion
            && self.costume == WorkModule::get_int(ctx.boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR)
            && ctx.status == *FIGHTER_STATUS_KIND_ATTACK && !ctx.air && ctx.same_source()
            && self.frame_bits == MotionModule::frame(ctx.boma).to_bits()
            && ctx.queued() == *FIGHTER_STATUS_KIND_ATTACK_100
    }
}

thread_local! {
    static ACTIVE: Cell<Option<TransitionScope>> = const { Cell::new(None) };
}

static RAPID_REQUESTS: parking_lot::Mutex<Vec<RapidRequest>> = parking_lot::Mutex::new(Vec::new());

fn take_rapid(id: u32) -> Option<RapidRequest> {
    let mut pending = RAPID_REQUESTS.lock();
    let i = pending.iter().position(|p| p.id == id)?;
    Some(pending.swap_remove(i))
}

struct ScopeGuard;
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.set(None));
    }
}

fn aerial_mask() -> u64 {
    CancelTarget::AERIALS.into_iter().fold(0, |mask, target| mask | target.bit())
}

// Native direction resolution is normally restricted to particular statuses.
// Refresh only on a real attack input inside an eligible aerial window; never
// fabricate command flags or force the destination motion.
unsafe fn resolve_aerial(ctx: Context, fighter: &L2CFighterCommon, allowed: u64) -> Option<CancelTarget> {
    if !ctx.air || allowed & aerial_mask() == 0 { return None; }
    let native_commands = fighter.fighter_base.globals()[32].get_int() as u32;
    let commands = ctx.commands | native_commands;
    let attack_flags = (*FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_N
        | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_S3 | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_HI3
        | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_LW3 | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_S4
        | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_HI4 | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_LW4
        | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_N | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_F
        | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_B | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_HI
        | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_LW) as u32;
    let fresh = ControlModule::check_button_trigger(ctx.boma, *CONTROL_PAD_BUTTON_ATTACK)
        || ControlModule::check_button_trigger(ctx.boma, *CONTROL_PAD_BUTTON_CSTICK_ON);
    let grab = commands & *FIGHTER_PAD_CMD_CAT1_FLAG_CATCH as u32 != 0
        || ControlModule::check_button_on(ctx.boma, *CONTROL_PAD_BUTTON_CATCH);
    if grab || (commands & attack_flags == 0 && !fresh) { return None; }
    let before = ControlModule::get_attack_air_kind(ctx.boma);
    if fresh || before == *FIGHTER_COMMAND_ATTACK_AIR_KIND_NONE {
        FighterControlModuleImpl::update_attack_air_kind(ctx.boma, true);
    }
    let after = ControlModule::get_attack_air_kind(ctx.boma);
    let target = if after == *FIGHTER_COMMAND_ATTACK_AIR_KIND_N {
        Some(CancelTarget::AirN)
    } else if after == *FIGHTER_COMMAND_ATTACK_AIR_KIND_F {
        Some(CancelTarget::AirF)
    } else if after == *FIGHTER_COMMAND_ATTACK_AIR_KIND_B {
        Some(CancelTarget::AirB)
    } else if after == *FIGHTER_COMMAND_ATTACK_AIR_KIND_HI {
        Some(CancelTarget::AirU)
    } else if after == *FIGHTER_COMMAND_ATTACK_AIR_KIND_LW {
        Some(CancelTarget::AirD)
    } else {
        None
    };
    let matched = target.filter(|target| allowed & target.bit() != 0);
    let bit = if matched.is_some() { 1 } else { 2 };
    if PROBE_AIR_INPUT.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        crate::slight::diag::note(format!(
            "CANCEL aerial_input kind={} motion={:#x} frame={:.2} cat1={:#x} native_cat1={native_commands:#x} direction={before}->{after} fresh={fresh} allowed={allowed:#x} matched={matched:?}",
            ctx.kind, ctx.motion, MotionModule::frame(ctx.boma), ctx.commands));
    }
    matched
}

// Use the active fighter callback, not the global frame dispatcher. The native
// helper owns status initialization, input consumption and resource checks.
pub(super) fn recovery_can_request() -> bool {
    INSTALLED.load(Ordering::Acquire) && ACTIVE.with(|active| active.get().is_none())
}

pub(super) fn reuse_source_allowed(kind: i32, status: i32) -> bool {
    sources::source_allowed(kind, status)
}

pub unsafe fn tick(agent: &mut L2CFighterBase, boma: *mut BattleObjectModuleAccessor) {
    if ACTIVE.with(|active| active.get().is_some()) {
        return;
    }
    // Arm before invoking a custom transition helper, even on the first frame.
    crate::slight::recovery_trace::observe_special_reuse(boma);
    if boma.is_null() { return; }
    let rapid = take_rapid((*boma).battle_object_id);
    let Some(ctx) = Context::read(boma) else { return; };
    let rapid = rapid.filter(|request| {
        let now = crate::slight::frame_context::match_ticks();
        now >= request.tick && now - request.tick <= 1 && request.matches(ctx)
    });
    let allowed = ctx.eligible();
    if ctx.air && PROBE_AIR_WINDOW.load(Ordering::Relaxed) != 3 && ctx.aerial_configured() {
        let bit = if allowed & aerial_mask() != 0 { 1 } else { 2 };
        if PROBE_AIR_WINDOW.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            crate::slight::diag::note(format!(
                "CANCEL aerial_window kind={} status={} motion={:#x} frame={:.2} allowed={allowed:#x} cat1={:#x} queue={}",
                ctx.kind, ctx.status, ctx.motion, MotionModule::frame(boma), ctx.commands, ctx.queued()));
        }
    }
    if allowed == 0 { return; }

    // A held item can change the meaning of an attack/guard command. Leave such
    // cases to vanilla until exact item transitions have been verified.
    if let Some((reason, bit)) = ctx.blocked(rapid.is_some()) {
        if PROBE_BLOCK.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            crate::slight::diag::note(format!(
                "CANCEL blocked={reason} kind={} status={} motion={:#x} frame={:.2} queue={} cat1={:#x} allowed={allowed:#x}",
                ctx.kind, ctx.status, ctx.motion, MotionModule::frame(boma),
                StatusModule::status_kind_que_from_script(boma) as i32, ctx.commands));
        }
        return;
    }
    // L2CFighterCommon embeds L2CFighterBase as its first member. The installed
    // callback is restricted to fighters and Context::read verifies the category.
    let fighter = &mut *(agent as *mut L2CFighterBase as *mut L2CFighterCommon);
    let mut aerial = None;
    let mut aerial_checked = false;
    for target in CancelTarget::PRIORITY {
        if allowed & target.bit() == 0 { continue; }
        let requested = match target {
            CancelTarget::Crouch => fighter.sub_check_command_squat().get_bool(),
            CancelTarget::Walk => fighter.sub_check_command_walk().get_bool(),
            CancelTarget::AirN | CancelTarget::AirF | CancelTarget::AirB
            | CancelTarget::AirU | CancelTarget::AirD => {
                if !aerial_checked {
                    aerial = resolve_aerial(ctx, fighter, allowed);
                    aerial_checked = true;
                }
                aerial == Some(target)
            }
            CancelTarget::AirLasso => ctx.commands2 & *FIGHTER_PAD_CMD_CAT2_FLAG_AIR_LASSO as u32 != 0,
            CancelTarget::FastFall => fighter.sub_is_dive().get_bool(),
            CancelTarget::DashAttack | CancelTarget::DashGrab | CancelTarget::PivotGrab =>
                target.movement_attack_requested(ctx),
            CancelTarget::PlatformDrop => ctx.commands2 & *FIGHTER_PAD_CMD_CAT2_FLAG_FALL_JUMP as u32 != 0
                && GroundModule::is_passable_ground(boma),
            _ => target.command_active(boma, ctx.commands),
        };
        if !requested { continue; }
        if !ctx.same_source() { return; }
        // Native helper queries also pass through custom_transition. Explicitly
        // reject a locked custom special before running fighter-specific callbacks.
        let special_term = match target {
            CancelTarget::SpecialN => Some(*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_N),
            CancelTarget::SpecialS => Some(*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_S),
            CancelTarget::SpecialHi => Some(*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_HI),
            CancelTarget::SpecialLw => Some(*FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_SPECIAL_LW),
            _ => None,
        };
        if ctx.air && special_term.is_some_and(|term|
            crate::slight::recovery_trace::reuse_blocked(boma, term)) { return; }
        if ctx.air && target == CancelTarget::Jump
            && WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_JUMP_COUNT)
                >= WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_JUMP_COUNT_MAX)
        {
            return;
        }

        let frame = MotionModule::frame(boma);
        // Only a recorded rapid-jab request for this fighter and motion frame
        // is replaceable. A competing landing, hitstun or other queue is untouched.
        let rapid = if let Some(request) = rapid {
            if target == CancelTarget::Jab || !request.matches(ctx) {
                return;
            }
            StatusModule::delete_status_request_from_script(boma);
            if !ctx.still_current() {
                if PROBE_RAPID_JAB.fetch_or(4, Ordering::Relaxed) & 4 == 0 {
                    crate::slight::diag::note(format!(
                        "CANCEL rapid_arbitration delete_failed kind={} frame={frame:.2} queue={}",
                        ctx.kind, ctx.queued()));
                }
                return;
            }
            Some(request)
        } else {
            if !ctx.still_current() { return; }
            None
        };
        ACTIVE.with(|active| active.set(Some(TransitionScope {
            context: ctx, target, saw_term: false, granted_term: false,
        })));
        let scope_guard = ScopeGuard;
        // Do not try another action after a helper: it can run fighter-specific
        // callbacks and may have queued a transition even if its return is false.
        let result = target.run_native(fighter, ctx);
        let scope = ACTIVE.with(|active| active.get());
        drop(scope_guard);
        if let Some(request) = rapid {
            // If the native helper did not queue/change a status, restore the
            // original request with its original buffer argument.
            let restored = ctx.still_current();
            if restored {
                StatusModule::change_status_request_from_script(
                    boma, *FIGHTER_STATUS_KIND_ATTACK_100, request.clear_buffer);
                take_rapid((*boma).battle_object_id);
            }
            let bit = if restored { 2 } else { 1 };
            if PROBE_RAPID_JAB.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                crate::slight::diag::note(format!(
                    "CANCEL rapid_arbitration kind={} target={target:?} frame={frame:.2} native={result} restored={restored} clear_buffer={} queue={}",
                    ctx.kind, request.clear_buffer, ctx.queued()));
            }
        }
        let probe = if result { &PROBE_SUCCESS } else { &PROBE_FAILURE };
        if probe.fetch_or(target.bit(), Ordering::Relaxed) & target.bit() == 0 {
            crate::slight::diag::note(format!(
                "CANCEL target={target:?} kind={} status={} motion={:#x} frame={frame:.2} air={} native={result} term={} granted={} after={} queue={}",
                ctx.kind, ctx.status, ctx.motion, ctx.air,
                scope.is_some_and(|s| s.saw_term), scope.is_some_and(|s| s.granted_term),
                StatusModule::status_kind(boma),
                StatusModule::status_kind_que_from_script(boma) as i32));
        }
        return;
    }
}

#[skyline::hook(replace = smash::app::lua_bind::WorkModule::is_enable_transition_term)]
unsafe fn custom_transition(boma: *mut BattleObjectModuleAccessor, term: i32) -> bool {
    let vanilla = original!()(boma, term);
    if crate::slight::recovery_trace::reuse_blocked(boma, term)
        || crate::slight::wavedash_edge::movement_blocked(boma, term) {
        return false;
    }
    if !HAS_RULES.load(Ordering::Acquire) {
        return vanilla;
    }
    if let Some(mut scope) = ACTIVE.with(|active| active.get()) {
        if scope.context.boma == boma && scope.context.still_current() {
            // Only the chosen action receives a temporary permission. Explicit
            // native forbids remain authoritative. No WorkModule flags are mutated.
            if !scope.target.matches_term(term, scope.context.air, scope.context.commands) {
                return false;
            }
            let granted = vanilla || !WorkModule::is_enable_transition_term_forbid(boma, term);
            scope.saw_term = true;
            scope.granted_term |= granted;
            ACTIVE.with(|active| active.set(Some(scope)));
            return granted;
        }
        // Never leak the scoped override into another fighter or status init.
        return vanilla;
    }
    vanilla
}

#[skyline::hook(replace = smash::app::lua_bind::StatusModule::change_status_request_from_script)]
unsafe fn visionary_cancel_observe_status_request(boma: *mut BattleObjectModuleAccessor, status: i32, clear_buffer: bool) -> u64 {
    use crate::slight::ledge_hogging::{tether_request, TetherRequest};
    match tether_request(boma, status) {
        TetherRequest::Hold => return 0,
        TetherRequest::Fall => return original!()(boma, *FIGHTER_STATUS_KIND_FALL, false),
        TetherRequest::Native => {}
    }
    let candidate = if status == *FIGHTER_STATUS_KIND_ATTACK_100
        && ACTIVE.with(|active| active.get().is_none()) {
        Context::read(boma).filter(|ctx| !ctx.air && ctx.status == *FIGHTER_STATUS_KIND_ATTACK
            && ctx.still_current()).map(|ctx| (ctx, RapidRequest {
                id: (*boma).battle_object_id, address: boma as usize,
                kind: ctx.kind, motion: ctx.motion, tick: crate::slight::frame_context::match_ticks(),
                costume: WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR),
                frame_bits: MotionModule::frame(boma).to_bits(), clear_buffer,
            }))
    } else {
        None
    };
    let native_observation = crate::slight::recovery_trace::before_native_observation(
        boma, status, clear_buffer, ACTIVE.with(|active| active.get().is_some()));
    let recovery = crate::slight::recovery_trace::before_request(boma, status);
    let plan = crate::slight::recovery_trace::request_plan(
        boma, recovery, status, clear_buffer, ACTIVE.with(|active| active.get().is_some()));
    let applied = crate::slight::recovery_trace::applied_target(status, plan);
    let result = original!()(boma, applied, clear_buffer);
    crate::slight::recovery_trace::after_request(boma, recovery, status, applied, clear_buffer, result, plan);
    if plan.is_none() {
        crate::slight::recovery_trace::after_native_observation(boma, native_observation);
    }
    if let Some((ctx, request)) = candidate {
        if request.matches(ctx) {
            let mut pending = RAPID_REQUESTS.lock();
            pending.retain(|p| p.id != request.id && p.tick <= request.tick && request.tick - p.tick <= 1);
            pending.push(request);
        }
    }
    result
}

pub fn install() {
    if crate::slight::ver::is_13_0_5() {
        skyline::install_hooks!(custom_transition, visionary_cancel_observe_status_request);
        INSTALLED.store(true, Ordering::Release);
    }
}
