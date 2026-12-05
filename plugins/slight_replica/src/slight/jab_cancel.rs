//! Opt-in per-motion cancels through the native transition helpers.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use serde::Deserialize;
use smash::app::lua_bind::{AttackModule, ControlModule, ItemModule, LinkModule, MotionModule, StatusModule, StopModule, WorkModule};
use smash::app::BattleObjectModuleAccessor;
use smash::lib::lua_const::*;
use smash::lua2cpp::{L2CFighterBase, L2CFighterCommon};

#[path = "../../../../src/cancel_targets.rs"]
mod targets;
pub use targets::CancelTarget;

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
            Self::Shield | Self::AirDodge => 0,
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
        }
    }

    unsafe fn command_active(self, boma: *mut BattleObjectModuleAccessor, commands: u32) -> bool {
        match self {
            Self::Shield | Self::AirDodge => ControlModule::check_button_on(boma, *CONTROL_PAD_BUTTON_GUARD),
            _ => commands & self.command_flag() != 0,
        }
    }

    // The native ATTACK_AIR init resolves direction from attack_air_kind; it
    // defaults to attack_air_n when no direction was stored. Do not require
    // the same directional CAT1 bit as well as that native direction.
    unsafe fn aerial_requested(self, ctx: Context) -> bool {
        let expected = match self {
            Self::AirN => *FIGHTER_COMMAND_ATTACK_AIR_KIND_N,
            Self::AirF => *FIGHTER_COMMAND_ATTACK_AIR_KIND_F,
            Self::AirB => *FIGHTER_COMMAND_ATTACK_AIR_KIND_B,
            Self::AirU => *FIGHTER_COMMAND_ATTACK_AIR_KIND_HI,
            Self::AirD => *FIGHTER_COMMAND_ATTACK_AIR_KIND_LW,
            _ => return false,
        };
        let directional = (*FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_F
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_B
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_HI
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_LW
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_S3
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_HI3
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_LW3
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_S4
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_HI4
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_LW4) as u32;
        let neutral = (*FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_N
            | *FIGHTER_PAD_CMD_CAT1_FLAG_ATTACK_AIR_N) as u32;
        let attack_trigger = ControlModule::check_button_trigger(ctx.boma, *CONTROL_PAD_BUTTON_ATTACK);
        if ctx.commands & (neutral | directional) == 0 && !attack_trigger {
            return false;
        }
        let kind = ControlModule::get_attack_air_kind(ctx.boma);
        let grab = ctx.commands & (*FIGHTER_PAD_CMD_CAT1_FLAG_CATCH as u32) != 0
            || ControlModule::check_button_on(ctx.boma, *CONTROL_PAD_BUTTON_CATCH);
        let matched = !grab && (kind == expected || (self == Self::AirN
            && kind == *FIGHTER_COMMAND_ATTACK_AIR_KIND_NONE
            && ctx.commands & directional == 0));
        if PROBE_AIR_INPUT.fetch_or(self.bit(), Ordering::Relaxed) & self.bit() == 0 {
            crate::slight::diag::note(format!(
                "CANCEL aerial_input target={self:?} kind={} motion={:#x} frame={:.2} cat1={:#x} air_kind={kind} trigger={attack_trigger} grab={grab} matched={matched}",
                ctx.kind, ctx.motion, MotionModule::frame(ctx.boma), ctx.commands));
        }
        matched
    }

    unsafe fn run_native(self, fighter: &mut L2CFighterCommon, air: bool) -> bool {
        match self {
            Self::Grab => fighter.sub_transition_group_check_ground_catch(),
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

    fn valid(&self) -> bool {
        self.enabled
            && !self.fighter.is_empty()
            && self.fighter.len() <= 40
            && self.fighter.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
            })
            && self.motion != 0
            && self.condition != CancelCondition::OnWhiff
            && self.start_frame >= 1
            && self.start_frame <= self.end_frame
    }
}

const MAX_RULES: usize = 512;
static RULES: parking_lot::RwLock<Vec<CancelRule>> = parking_lot::RwLock::new(Vec::new());
static HAS_RULES: AtomicBool = AtomicBool::new(false);
// Bounded prototype diagnostics: one result of each kind per action and rules snapshot.
static PROBE_SUCCESS: AtomicU32 = AtomicU32::new(0);
static PROBE_FAILURE: AtomicU32 = AtomicU32::new(0);
static PROBE_BLOCK: AtomicU32 = AtomicU32::new(0);
static PROBE_AIR_INPUT: AtomicU32 = AtomicU32::new(0);
static PROBE_RAPID_JAB: AtomicU32 = AtomicU32::new(0);

/// Called by the existing TCP handler on the game thread, never in the hook.
pub fn set_rules(rules: Vec<CancelRule>) {
    let accepted: Vec<_> = rules.into_iter().filter(CancelRule::valid).take(MAX_RULES).collect();
    let count = accepted.len();
    *RULES.write() = accepted;
    PROBE_SUCCESS.store(0, Ordering::Relaxed);
    PROBE_FAILURE.store(0, Ordering::Relaxed);
    PROBE_BLOCK.store(0, Ordering::Relaxed);
    PROBE_AIR_INPUT.store(0, Ordering::Relaxed);
    PROBE_RAPID_JAB.store(0, Ordering::Relaxed);
    HAS_RULES.store(count != 0, Ordering::Release);
    crate::slight::diag::note(format!("cancel rules applied: {count}"));
}


static INSTALLED: AtomicBool = AtomicBool::new(false);

// Common attack/special statuses plus individually identified safe candidate
// phases. Fighter-specific status numbers are not globally interchangeable.
unsafe fn source_allowed(kind: i32, status: i32) -> bool {
    if kind == *FIGHTER_KIND_GANON && status == *FIGHTER_GANON_STATUS_KIND_SPECIAL_LW_END {
        return true;
    }
    [
        *FIGHTER_STATUS_KIND_ATTACK, *FIGHTER_STATUS_KIND_ATTACK_100,
        *FIGHTER_STATUS_KIND_ATTACK_DASH, *FIGHTER_STATUS_KIND_ATTACK_S3,
        *FIGHTER_STATUS_KIND_ATTACK_HI3, *FIGHTER_STATUS_KIND_ATTACK_LW3,
        *FIGHTER_STATUS_KIND_ATTACK_S4_START, *FIGHTER_STATUS_KIND_ATTACK_S4_HOLD,
        *FIGHTER_STATUS_KIND_ATTACK_S4, *FIGHTER_STATUS_KIND_ATTACK_HI4_START,
        *FIGHTER_STATUS_KIND_ATTACK_HI4_HOLD, *FIGHTER_STATUS_KIND_ATTACK_HI4,
        *FIGHTER_STATUS_KIND_ATTACK_LW4_START, *FIGHTER_STATUS_KIND_ATTACK_LW4_HOLD,
        *FIGHTER_STATUS_KIND_ATTACK_LW4, *FIGHTER_STATUS_KIND_ATTACK_AIR,
        *FIGHTER_STATUS_KIND_SPECIAL_N, *FIGHTER_STATUS_KIND_SPECIAL_S,
        *FIGHTER_STATUS_KIND_SPECIAL_HI, *FIGHTER_STATUS_KIND_SPECIAL_LW,
    ].contains(&status)
}

#[derive(Clone, Copy)]
struct Context {
    boma: *mut BattleObjectModuleAccessor,
    kind: i32,
    status: i32,
    motion: u64,
    air: bool,
    commands: u32,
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
        })
    }

    // No native calls while the rules lock is held.
    unsafe fn eligible(self) -> u32 {
        let Some(fighter) = crate::slight::slight_consts::fighters::game_kind_name(self.kind) else {
            return 0;
        };
        let costume = WorkModule::get_int(self.boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR);
        let frame = MotionModule::frame(self.boma);
        let combo = self.status == *FIGHTER_STATUS_KIND_ATTACK
            && WorkModule::is_flag(self.boma, *FIGHTER_STATUS_ATTACK_FLAG_ENABLE_COMBO);
        let mut masks = [0u32; 4];
        {
            let Some(rules) = RULES.try_read() else { return 0; };
            for rule in rules.iter().filter(|r| r.motion == self.motion && r.fighter == fighter
                && r.matches_costume(costume) && r.target.supports_situation(self.air)) {
                if !(if rule.sync_combo { combo } else {
                    frame >= f32::from(rule.start_frame) && frame <= f32::from(rule.end_frame)
                }) {
                    continue;
                }
                let index = match rule.condition {
                    CancelCondition::Anytime => 0, CancelCondition::OnHit => 1,
                    CancelCondition::OnShield => 2, CancelCondition::OnHitOrShield => 3,
                    CancelCondition::OnWhiff => continue,
                };
                masks[index] |= rule.target.bit();
            }
        }
        let mut result = masks[0];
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

    unsafe fn blocked(self) -> Option<(&'static str, u32)> {
        if !source_allowed(self.kind, self.status) {
            Some(("source_status", 1))
        } else if StopModule::is_stop(self.boma) {
            Some(("stop", 2))
        } else if StatusModule::is_changing(self.boma) {
            Some(("changing", 4))
        } else if StatusModule::status_kind_que_from_script(self.boma) as i32 != *FIGHTER_STATUS_KIND_NONE {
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

    unsafe fn has_motion_rule(self) -> bool {
        let Some(fighter) = crate::slight::slight_consts::fighters::game_kind_name(self.kind) else {
            return false;
        };
        let costume = WorkModule::get_int(self.boma, *FIGHTER_INSTANCE_WORK_ID_INT_COLOR);
        RULES.try_read().is_some_and(|rules| rules.iter().any(|r| {
            r.motion == self.motion && r.fighter == fighter && r.matches_costume(costume)
        }))
    }

    unsafe fn still_current(self) -> bool {
        StatusModule::status_kind(self.boma) == self.status
            && MotionModule::motion_kind(self.boma) == self.motion
            && !StatusModule::is_changing(self.boma)
            && StatusModule::status_kind_que_from_script(self.boma) as i32 == *FIGHTER_STATUS_KIND_NONE
    }
}

#[derive(Clone, Copy)]
struct TransitionScope {
    context: Context,
    target: CancelTarget,
    saw_term: bool,
    granted_term: bool,
}

thread_local! {
    static ACTIVE: Cell<Option<TransitionScope>> = const { Cell::new(None) };
}

struct ScopeGuard;
impl Drop for ScopeGuard {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.set(None));
    }
}

// Use the active fighter callback, not the global frame dispatcher. The native
// helper owns status initialization, input consumption and resource checks.
pub unsafe fn tick(agent: &mut L2CFighterBase, boma: *mut BattleObjectModuleAccessor) {
    if ACTIVE.with(|active| active.get().is_some()) {
        return;
    }
    let Some(ctx) = Context::read(boma) else { return; };
    let allowed = ctx.eligible();
    if allowed == 0 { return; }

    // A held item can change the meaning of an attack/guard command. Leave such
    // cases to vanilla until exact item transitions have been verified.
    if let Some((reason, bit)) = ctx.blocked() {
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
    for target in CancelTarget::PRIORITY {
        if allowed & target.bit() == 0 { continue; }
        let requested = match target {
            CancelTarget::Crouch => fighter.sub_check_command_squat().get_bool(),
            CancelTarget::Walk => fighter.sub_check_command_walk().get_bool(),
            CancelTarget::AirN | CancelTarget::AirF | CancelTarget::AirB
            | CancelTarget::AirU | CancelTarget::AirD => target.aerial_requested(ctx),
            _ => target.command_active(boma, ctx.commands),
        };
        if !requested { continue; }
        if !ctx.still_current() { return; }
        if ctx.air && target == CancelTarget::Jump
            && WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_JUMP_COUNT)
                >= WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_JUMP_COUNT_MAX)
        {
            return;
        }

        let frame = MotionModule::frame(boma);
        ACTIVE.with(|active| active.set(Some(TransitionScope {
            context: ctx, target, saw_term: false, granted_term: false,
        })));
        let scope_guard = ScopeGuard;
        // Do not try another action after a helper: it can run fighter-specific
        // callbacks and may have queued a transition even if its return is false.
        let result = target.run_native(fighter, ctx.air);
        let scope = ACTIVE.with(|active| active.get());
        drop(scope_guard);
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
    // Retain the existing rapid-jab priority fix. Ordinary native transition
    // checks are otherwise untouched; there is no global CancelModule override.
    if vanilla && term == *FIGHTER_STATUS_TRANSITION_TERM_ID_CONT_ATTACK_100
        && !boma.is_null() && StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_ATTACK
    {
        if let Some(ctx) = Context::read(boma) {
            let allowed = ctx.eligible();
            let blocked = if allowed != 0 { ctx.blocked() } else { None };
            let suppress = allowed != 0 && blocked.is_none() && CancelTarget::PRIORITY.into_iter().any(|target| {
                target != CancelTarget::Jab && allowed & target.bit() != 0
                    && target.command_active(boma, ctx.commands)
            });
            let probe = if suppress { 1 } else { 2 };
            if PROBE_RAPID_JAB.load(Ordering::Relaxed) & probe == 0 && ctx.has_motion_rule()
                && PROBE_RAPID_JAB.fetch_or(probe, Ordering::Relaxed) & probe == 0 {
                crate::slight::diag::note(format!(
                    "CANCEL rapid_jab kind={} motion={:#x} frame={:.2} cat1={:#x} allowed={allowed:#x} blocked={:?} suppressed={suppress}",
                    ctx.kind, ctx.motion, MotionModule::frame(boma), ctx.commands, blocked.map(|b| b.0)));
            }
            if suppress {
                return false;
            }
        }
    }
    vanilla
}

pub fn install() {
    if crate::slight::ver::is_13_0_5() {
        skyline::install_hooks!(custom_transition);
        INSTALLED.store(true, Ordering::Release);
    }
}
