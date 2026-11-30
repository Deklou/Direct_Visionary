//! Temporary opt-in write probe for the three independently validated recoil routes.
use std::sync::{OnceLock, atomic::{AtomicUsize, Ordering}};
use parking_lot::Mutex;
use serde::Deserialize;
use smash::app::{self, BattleObjectModuleAccessor, lua_bind::{DamageModule, MotionModule, StatusModule, StopModule, WorkModule}};
use smash::lib::lua_const::*;
use super::{diag, hitbox_viewer::{read_args_exact, rewrite_args, rule_target, LuaArg}, smash_utils};

const CONFIG_FILE: &str = "sd:/slight/debug/self_damage_write.json";
const SPECIAL_N: u64 = 0xf899192aa;
const MAX_DAMAGE: u64 = 0x1ba36e915b;
const MDL_DAMAGE: u64 = 0x1b1108ebc5;
const MAX_MOTION: u64 = 0x11e6de2cf4;
const MDL_MOTION: u64 = 0x1181730ccc;
const FAIR_MOTION: u64 = 0xc3495ada5;
const INJECT_FRAME: f32 = 12.0;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    pichu_fair: Option<f32>,
    roy_max: Option<f32>,
    ike_max: Option<f32>,
    ike_medium: Option<f32>,
    mario_up_smash: Option<f32>,
}

impl Config {
    fn valid(&self) -> bool {
        [self.pichu_fair, self.roy_max, self.ike_max, self.ike_medium, self.mario_up_smash]
            .into_iter().flatten().all(|v| v.is_finite() && (0.0..=50.0).contains(&v))
    }

    fn has_params(&self) -> bool {
        self.roy_max.is_some() || self.ike_max.is_some() || self.ike_medium.is_some()
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();
static LOGS: AtomicUsize = AtomicUsize::new(0);

fn note(line: impl FnOnce() -> String) {
    if LOGS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 512).then_some(n + 1)).is_ok() {
        diag::note(line());
    }
}

unsafe fn target(boma: *mut BattleObjectModuleAccessor, kind: i32) -> bool {
    if boma.is_null() || app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
        return false;
    }
    let boid = (*boma).battle_object_id;
    app::sv_battle_object::module_accessor(boid) == boma
        && rule_target(boma).is_some_and(|t| t.fighter_kind == kind && t.costume == 0)
}

#[skyline::hook(replace = app::sv_animcmd::FT_ADD_DAMAGE)]
unsafe fn hook_ft_add_damage(lua_state: u64) {
    if let Some(value) = CONFIG.get().and_then(|c| c.pichu_fair) {
        if lua_state != 0 {
            let boma = app::sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
            if target(boma, *FIGHTER_KIND_PICHU)
                && StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_ATTACK_AIR
                && MotionModule::motion_kind(boma) == FAIR_MOTION
            {
                let frame = MotionModule::frame(boma);
                let args = read_args_exact(lua_state, 1);
                let old = match args.first() {
                    Some(LuaArg::Num(n)) => Some(*n),
                    Some(LuaArg::Int(n)) => Some(*n as f32),
                    _ => None,
                };
                // The live probe saw frame 9; source ACMD places the command at 10.
                // Keep this trial deliberately narrow and require the pristine amount too.
                if (8.5..=10.5).contains(&frame) && old == Some(1.0) {
                    if value != 1.0 {
                        rewrite_args(lua_state, &[LuaArg::Num(value)]);
                    }
                    let boid = (*boma).battle_object_id;
                    note(|| format!("SELF_DAMAGE_WRITE acmd boid={boid:#x} kind=19 costume=0 frame={frame} old=1 new={value}"));
                }
            }
        }
    }
    // Even zero must execute the original so the engine cleans its Lua arguments.
    original!()(lua_state);
}

fn param_replacement(config: &Config, kind: i32, status: i32, motion: u64, parent: u64, child: u64, original: f32) -> Option<f32> {
    if parent != SPECIAL_N { return None; }
    match (kind, status, motion, child) {
        (26, 0x1e6, MAX_MOTION, MAX_DAMAGE) if original == 10.0 => config.roy_max,
        (35, 0x1e4, MAX_MOTION, MAX_DAMAGE) if original == 10.0 => config.ike_max,
        (35, 0x1e3, MDL_MOTION, MDL_DAMAGE) if original == 0.0 => config.ike_medium,
        _ => None,
    }
}

#[skyline::hook(replace = WorkModule::get_param_float)]
unsafe fn hook_param_float(boma: *mut BattleObjectModuleAccessor, parent: u64, child: u64) -> f32 {
    let old = original!()(boma, parent, child);
    if parent != SPECIAL_N || (child != MAX_DAMAGE && child != MDL_DAMAGE) {
        return old;
    }
    let Some(config) = CONFIG.get() else { return old; };
    if boma.is_null() || app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
        return old;
    }
    let kind = app::utility::get_kind(&mut *boma);
    if (kind != 26 && kind != 35) || !target(boma, kind) { return old; }
    let status = StatusModule::status_kind(boma);
    let motion = MotionModule::motion_kind(boma);
    let Some(value) = param_replacement(config, kind, status, motion, parent, child, old) else { return old; };
    let frame = MotionModule::frame(boma);
    let boid = (*boma).battle_object_id;
    note(|| format!("SELF_DAMAGE_WRITE param boid={boid:#x} kind={kind} costume=0 status={status:#x} motion={motion:#x} frame={frame} parent={parent:#x} child={child:#x} old={old} new={value}"));
    // Return the base value; vanilla retains its own trigger, flags and ratio policy.
    value
}

#[derive(Default)]
struct SmashVisit {
    // A charge (start/hold/attack) is one logical execution, not a series of motion visits.
    fired: bool,
    previous_attack_frame: Option<f32>,
}

impl SmashVisit {
    fn observe(&mut self, in_family: bool, active_frame: Option<f32>, stopped: bool) -> bool {
        if !in_family {
            *self = Self::default();
            return false;
        }
        let Some(frame) = active_frame.filter(|f| f.is_finite() && *f >= 0.0) else {
            self.previous_attack_frame = None;
            return false;
        };
        if stopped || self.fired { return false; }
        let previous = self.previous_attack_frame.replace(frame);
        // No late-entry catchup, no equal-frame repeat and no restart on rewind.
        if previous.is_some_and(|p| p < INJECT_FRAME && frame >= INJECT_FRAME) {
            self.fired = true;
            return true;
        }
        false
    }
}

struct Entry {
    boid: u32,
    accessor: usize,
    visit: SmashVisit,
}

static VISITS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

struct Watch {
    boid: u32,
    accessor: usize,
    kind: i32,
    costume: i32,
    damage: f32,
}

static WATCHES: Mutex<Vec<Watch>> = Mutex::new(Vec::new());

unsafe fn watch(config: &Config, boma: *mut BattleObjectModuleAccessor) {
    if LOGS.load(Ordering::Relaxed) >= 512 || boma.is_null() { return; }
    let Some(t) = rule_target(boma) else { return; };
    let selected = match t.fighter_kind {
        19 => config.pichu_fair.is_some(),
        26 => config.roy_max.is_some(),
        35 => config.ike_max.is_some() || config.ike_medium.is_some(),
        0 => config.mario_up_smash.is_some(),
        _ => false,
    };
    if !selected { return; }
    let boid = (*boma).battle_object_id;
    if app::sv_battle_object::module_accessor(boid) != boma { return; }
    let current = DamageModule::damage(boma, 0);
    if !current.is_finite() { return; }
    let before = {
        let Some(mut watches) = WATCHES.try_lock() else { return; };
        if let Some(w) = watches.iter_mut().find(|w| w.boid == boid && w.accessor == boma as usize
            && w.kind == t.fighter_kind && w.costume == t.costume) {
            let before = w.damage;
            w.damage = current;
            before
        } else {
            watches.retain(|w| w.boid != boid);
            if watches.len() >= 16 { return; }
            watches.push(Watch { boid, accessor: boma as usize, kind: t.fighter_kind, costume: t.costume, damage: current });
            return;
        }
    };
    if before != current {
        let status = StatusModule::status_kind(boma);
        let motion = MotionModule::motion_kind(boma);
        let frame = MotionModule::frame(boma);
        note(|| format!("SELF_DAMAGE_WRITE watch_unclassified boid={boid:#x} kind={} costume={} status={status:#x} motion={motion:#x} frame={frame} before={before} after={current} delta={}", t.fighter_kind, t.costume, current - before));
    }
}

pub unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    let Some(config) = CONFIG.get() else { return; };
    watch(config, boma);
    let Some(amount) = config.mario_up_smash else { return; };
    if !target(boma, *FIGHTER_KIND_MARIO) { return; }
    let boid = (*boma).battle_object_id;
    let status = StatusModule::status_kind(boma);
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    let active = status == *FIGHTER_STATUS_KIND_ATTACK_HI4 && motion == smash::hash40("attack_hi4");
    let in_family = status == *FIGHTER_STATUS_KIND_ATTACK_HI4
        || status == *FIGHTER_STATUS_KIND_ATTACK_HI4_START
        || status == *FIGHTER_STATUS_KIND_ATTACK_HI4_HOLD;
    let stopped = StopModule::is_stop(boma) || StatusModule::is_changing(boma);
    let due = {
        let Some(mut visits) = VISITS.try_lock() else { return; };
        let index = if let Some(i) = visits.iter().position(|v| v.boid == boid && v.accessor == boma as usize) {
            i
        } else {
            // Recycled BOIDs with a different accessor must not inherit a visit.
            visits.retain(|v| v.boid != boid);
            if visits.len() >= 16 { return; }
            visits.push(Entry { boid, accessor: boma as usize, visit: SmashVisit::default() });
            visits.len() - 1
        };
        visits[index].visit.observe(in_family, active.then_some(frame), stopped)
    };
    if due {
        let before = DamageModule::damage(boma, 0);
        // Status-line callbacks are not ACMD coroutines. Use the native API directly,
        // with an explicit effective amount (no additional duel multiplier).
        if amount > 0.0 {
            DamageModule::add_damage(boma, amount, 0);
        }
        note(|| format!("SELF_DAMAGE_WRITE inject boid={boid:#x} kind=0 costume=0 status={status:#x} motion={motion:#x} frame={frame} amount={amount} before={before}"));
    }
}

pub fn install() {
    if smash_utils::subsystem_disabled("selfdamage") || !super::ver::is_13_0_5() { return; }
    let Ok(raw) = std::fs::read_to_string(CONFIG_FILE) else { return; };
    let Ok(config) = serde_json::from_str::<Config>(raw.trim_start_matches('\u{feff}')) else {
        diag::note("SELF_DAMAGE_WRITE invalid config");
        return;
    };
    if !config.valid() {
        diag::note("SELF_DAMAGE_WRITE config rejected: amounts must be finite and between 0 and 50");
        return;
    }
    let acmd = config.pichu_fair.is_some();
    let params = config.has_params();
    let inject = config.mario_up_smash.is_some();
    if CONFIG.set(config).is_err() { return; }
    if acmd { skyline::install_hook!(hook_ft_add_damage); }
    if params { skyline::install_hook!(hook_param_float); }
    diag::note(format!("SELF_DAMAGE_WRITE enabled acmd={acmd} params={params} inject={inject} costume=0"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_parameters_are_fighter_status_and_motion_scoped() {
        let config = Config { roy_max: Some(3.0), ike_medium: Some(4.0), ..Default::default() };
        assert_eq!(param_replacement(&config, 26, 0x1e6, MAX_MOTION, SPECIAL_N, MAX_DAMAGE, 10.0), Some(3.0));
        assert_eq!(param_replacement(&config, 27, 0x1e6, MAX_MOTION, SPECIAL_N, MAX_DAMAGE, 10.0), None);
        assert_eq!(param_replacement(&config, 35, 0x1e3, MDL_MOTION, SPECIAL_N, MDL_DAMAGE, 0.0), Some(4.0));
        assert_eq!(param_replacement(&config, 35, 0x1e3, MAX_MOTION, SPECIAL_N, MDL_DAMAGE, 0.0), None);
    }
    #[test]
    fn charge_resume_and_rewind_do_not_duplicate_an_event() {
        let mut v = SmashVisit::default();
        assert!(!v.observe(true, Some(4.0), false));
        assert!(!v.observe(true, None, false));
        assert!(!v.observe(true, Some(9.0), false));
        assert!(!v.observe(true, Some(12.0), true));
        assert!(v.observe(true, Some(13.0), false));
        assert!(!v.observe(true, Some(13.0), false));
        assert!(!v.observe(true, None, false));
        assert!(!v.observe(true, Some(9.0), false));
        assert!(!v.observe(true, Some(13.0), false));
        assert!(!v.observe(false, None, false));
        assert!(!v.observe(true, Some(9.0), false));
        assert!(v.observe(true, Some(13.0), false));
    }
    #[test]
    fn late_entry_and_interruption_do_not_trigger() {
        let mut v = SmashVisit::default();
        assert!(!v.observe(true, Some(15.0), false));
        assert!(!v.observe(true, Some(16.0), false));
        assert!(!v.observe(false, None, false));
        assert!(!v.observe(true, Some(8.0), false));
        assert!(!v.observe(false, None, false));
    }
    #[test]
    fn configuration_is_bounded() {
        assert!(serde_json::from_str::<Config>(r#"{"pichu_fair":0,"ike_medium":4}"#).unwrap().valid());
        assert!(!serde_json::from_str::<Config>(r#"{"pichu_fair":51}"#).unwrap().valid());
        assert!(serde_json::from_str::<Config>(r#"{"unknown":5}"#).is_err());
    }
}
