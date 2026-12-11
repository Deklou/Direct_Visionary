#![feature(proc_macro_hygiene)]

mod model;
mod persistent;

use model::{Mode, Progress, LAST_SAMPLE_FRAME};
use parking_lot::Mutex;
use smash::app::{self, lua_bind::*, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::lua2cpp::L2CFighterBase;
use smash::phx::{Hash40, Vector3f};
use smashline::{api, StatusLine};
use std::io::Write;

const LOG_DIR: &str = "sd:/movement_probe";
const LOG_PATH: &str = "sd:/movement_probe/movement_v6_1.csv";
const BOOT_PATH: &str = "sd:/movement_probe/boot.txt";
const BUILD: &str = "movement-probe-v6.1";

#[repr(C)]
struct DisplayVersion {
    name: [u8; 16],
}

extern "C" {
    #[link_name = "_ZN2nn2oe17GetDisplayVersionEPNS0_14DisplayVersionE"]
    fn get_display_version(out: *mut DisplayVersion);
}

#[derive(Default)]
struct State {
    next_id: u32,
    next_brake_case: u32,
    trial: Option<Trial>,
}

struct Trial {
    id: u32,
    boid: u32,
    accessor: usize,
    motion: u64,
    status: i32,
    fighter: i32,
    interrupt_requested: bool,
    diagnostic: bool,
    eligible: bool,
    change: Option<persistent::Change>,
    progress: Progress,
    last_sample: Option<u32>,
    lines: Vec<String>,
}

static STATE: Mutex<State> = Mutex::new(State { next_id: 0, next_brake_case: 0, trial: None });

#[skyline::main(name = "movement_probe")]
pub fn movement_probe_main() {
    let mut version = DisplayVersion { name: [0; 16] };
    unsafe { get_display_version(&mut version); }
    if !version.name.starts_with(b"13.0.5\0") {
        skyline::println!("[movement_probe] Unsupported game version; not installed");
        return;
    }
    if std::fs::create_dir_all(LOG_DIR).is_err()
        || std::fs::write(BOOT_PATH, format!("{BUILD}\n13.0.5\n")).is_err()
        || std::fs::write(LOG_PATH,
            "trial,mode,mask,phase,frame,status,kinetic,lr,pos_x,pos_y,main_x,main_y,all_x,all_y,gravity_enabled,gravity_x,gravity_y,control_enabled,control_x,control_y,result,motion,gravity_accel,gravity_stable,gravity_limit,control_accel_mul,control_accel_add,control_brake_x,control_suspended,stick_x,situation,next_status,motion_enabled,motion_x,motion_y,motion_mul,motion_angle,stop_enabled,stop_x,stop_y,fighter,stop_brake_x,ground_correct,motion_angle_whole,motion_angle_target,motion_angle_ticks,friction_setter_offset,ignore_ground_friction,down_friction\n").is_err()
    {
        skyline::println!("[movement_probe] Cannot initialize SD logs; not installed");
        return;
    }
    // Same per-category callback registration as the validated Smashline runtime.
    // No hooks on game functions, no ACMD replacement, no sockets.
    api::install_line_callback(
        Some(Hash40::new("fighter")),
        StatusLine::Main,
        movement_probe_fighter_line as *const (),
    );
    api::install_line_callback(
        Some(Hash40::new("fighter")),
        StatusLine::End,
        movement_probe_end_line as *const (),
    );
    let _ = append(BOOT_PATH, "callback_registered\nend_callback_registered\n");
    skyline::println!("[movement_probe] {} installed", BUILD);
}

fn append(path: &str, text: &str) -> std::io::Result<()> {
    std::fs::OpenOptions::new().append(true).open(path)?.write_all(text.as_bytes())
}

unsafe fn energy(boma: *mut BattleObjectModuleAccessor, id: i32) -> *mut app::KineticEnergy {
    KineticModule::get_energy(boma, id) as *mut app::KineticEnergy
}

unsafe fn enabled(energy: *mut app::KineticEnergy) -> bool {
    !energy.is_null() && KineticEnergy::is_enable(energy)
}

unsafe fn energy_sample(energy: *mut app::KineticEnergy) -> (i32, f32, f32) {
    if energy.is_null() {
        return (-1, f32::NAN, f32::NAN);
    }
    (i32::from(enabled(energy)), KineticEnergy::get_speed_x(energy), KineticEnergy::get_speed_y(energy))
}

unsafe fn buttons(boma: *mut BattleObjectModuleAccessor) -> u8 {
    u8::from(ControlModule::check_button_on(boma, *CONTROL_PAD_BUTTON_APPEAL_HI))
        | (u8::from(ControlModule::check_button_on(boma, *CONTROL_PAD_BUTTON_APPEAL_S_R)) << 1)
        | (u8::from(ControlModule::check_button_on(boma, *CONTROL_PAD_BUTTON_APPEAL_LW)) << 2)
        | (u8::from(ControlModule::check_button_on(boma, *CONTROL_PAD_BUTTON_APPEAL_S_L)) << 3)
}

// 13.0.5 wrapper main+0x202a330: module boma+0x58, vtable slot +0x6c0.
// V6 measured main+0x466140. Ghidra bytes decode to:
// and w8,w1,#1; strb w8,[x0,#0x11b]; ret.
unsafe fn friction_target(boma: *mut BattleObjectModuleAccessor) -> (*mut u8, usize) {
    let module = boma.cast::<u8>().add(0x58).cast::<*mut u8>().read_unaligned();
    if module.is_null() { return (std::ptr::null_mut(), 0); }
    let table = module.cast::<*const usize>().read_unaligned();
    if table.is_null() { return (std::ptr::null_mut(), 0); }
    let target = table.add(0x6c0 / std::mem::size_of::<usize>()).read();
    let base = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as usize;
    let rodata = skyline::hooks::getRegionAddress(skyline::hooks::Region::Rodata) as usize;
    if base != 0 && target >= base && target < rodata { (module, target - base) }
    else { (std::ptr::null_mut(), 0) }
}

unsafe fn verified_friction_module(boma: *mut BattleObjectModuleAccessor) -> *mut u8 {
    let (module, offset) = friction_target(boma);
    if offset != 0x466140 { return std::ptr::null_mut(); }
    let base = skyline::hooks::getRegionAddress(skyline::hooks::Region::Text) as *const u8;
    let code = base.add(offset);
    if std::slice::from_raw_parts(code, 12) !=
        &[0x28, 0x00, 0x00, 0x12, 0x08, 0x6c, 0x04, 0x39, 0xc0, 0x03, 0x5f, 0xd6]
    { return std::ptr::null_mut(); }
    module
}

unsafe fn friction_flag(module: *mut u8) -> f32 {
    if module.is_null() { return f32::NAN; }
    match module.add(0x11b).read() {
        0 => 0.0,
        1 => 1.0,
        _ => f32::NAN,
    }
}

unsafe fn snapshot(trial: &Trial, boma: *mut BattleObjectModuleAccessor, phase: &str, result: &str) -> String {
    let main = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN;
    let all = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL;
    let gravity = energy_sample(energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY));
    let control = energy_sample(energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL));
    let (pos_x, pos_y) = PostureModule::pos(boma).as_ref()
        .map(|p| (p.x, p.y)).unwrap_or((f32::NAN, f32::NAN));
    let params = persistent::parameters(boma);
    let motion_pointer = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_MOTION);
    let motion_energy = energy_sample(motion_pointer);
    let (whole, target_angle, angle_ticks) = persistent::whole_angle(motion_pointer);
    // Also observe the flag after leaving RUN_BRAKE to detect a leaked value.
    let brake_trial = trial.status == *FIGHTER_STATUS_KIND_RUN_BRAKE;
    let (friction_offset, ignore_friction, down_friction) = if brake_trial {
        let (_, offset) = friction_target(boma);
        let module = verified_friction_module(boma);
        let flag = friction_flag(module);
        let coefficient = if !module.is_null()
            && StatusModule::situation_kind(boma) == *SITUATION_KIND_GROUND
        { GroundModule::get_down_friction(boma) } else { f32::NAN };
        (offset, flag, coefficient)
    } else { (0, f32::NAN, f32::NAN) };
    let stop = energy_sample(energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP));
    format!("{},{:?},{},{},{:.3},{},{},{:.3},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{},{:.5},{:.5},{},{:.5},{:.5},{},{:#x},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{},{},{},{:.5},{:.5},{:.5},{:.5},{},{:.5},{:.5},{},{:.5},{},{:.5},{:.5},{},{:#x},{:.0},{:.5}\n",
        trial.id, trial.progress.mode.unwrap_or(Mode::Invalid), trial.progress.mask, phase,
        MotionModule::frame(boma), StatusModule::status_kind(boma), KineticModule::get_kinetic_type(boma),
        PostureModule::lr(boma), pos_x, pos_y,
        KineticModule::get_sum_speed_x(boma, main), KineticModule::get_sum_speed_y(boma, main),
        KineticModule::get_sum_speed_x(boma, all), KineticModule::get_sum_speed_y(boma, all),
        gravity.0, gravity.1, gravity.2, control.0, control.1, control.2, result,
        MotionModule::motion_kind(boma), params[0], params[1], params[2], params[3], params[4], params[5], params[6], ControlModule::get_stick_x(boma),
        StatusModule::situation_kind(boma), StatusModule::status_kind_next(boma),
        motion_energy.0, motion_energy.1, motion_energy.2, params[7], params[8], stop.0, stop.1, stop.2,
        trial.fighter, params[9], GroundModule::get_correct(boma),
        whole, target_angle, angle_ticks, friction_offset, ignore_friction, down_friction)
}

unsafe fn apply(boma: *mut BattleObjectModuleAccessor, mode: Mode) -> &'static str {
    match mode {
        Mode::SetControlX => return persistent::set_control_x(boma),
        Mode::HalfGravity | Mode::SlowFall | Mode::DoubleControlAccel | Mode::Stall
        | Mode::SuspendControl | Mode::LimitGravity | Mode::ControlBrake
        | Mode::DisableControl | Mode::MotionSpeed | Mode::MotionAngle | Mode::GroundBrake
        | Mode::GroundCorrection | Mode::InterruptGravity | Mode::MotionAngleWhole
        | Mode::IgnoreGroundFriction => return "not_one_shot",
        Mode::GroundBrakeBaseline => return "seeded_reference",
        Mode::AddPosition => return persistent::add_position(boma),
        Mode::AirStop | Mode::ResetGravity | Mode::MotionAir | Mode::FallKinetic => return persistent::reinitialize(boma, mode),
        Mode::Baseline => return "no_write",
        Mode::Invalid => return "multiple_directions_no_write",
        Mode::SetGravityY => {
            let gravity = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
            if !enabled(gravity) { return "gravity_disabled_or_missing"; }
            // sv_kinetic_energy::set_speed uses its gravity-specific path for energy ID 1.
            FighterKineticEnergyGravity::set_speed(gravity.cast::<app::FighterKineticEnergyGravity>(), 2.0);
        }
        Mode::AddXY => {
            KineticModule::add_speed(boma, &Vector3f { x: 1.0, y: 2.0, z: 0.0 });
        }
        Mode::ClearAll => {
            KineticModule::clear_speed_all(boma);
        }
        Mode::InvertControlGravity => {
            let control = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL);
            let gravity = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
            if !enabled(control) || !enabled(gravity) || control == gravity {
                return "energy_disabled_or_missing";
            }
            // Multiply individual energies using their virtual native method.
            // These energy IDs are not reserve-attribute masks.
            KineticEnergy::mul_speed(control, &Vector3f { x: -1.0, y: 1.0, z: 1.0 });
            KineticEnergy::mul_speed(gravity, &Vector3f { x: 1.0, y: -1.0, z: 1.0 });
        }
    }
    "called"
}

unsafe fn supported_fighter(boma: *mut BattleObjectModuleAccessor) -> bool {
    let kind = app::utility::get_kind(&mut *boma);
    kind == *FIGHTER_KIND_MARIO || kind == *FIGHTER_KIND_LUIGI || kind == *FIGHTER_KIND_FOX
}

unsafe extern "C" fn movement_probe_fighter_line(agent: &mut L2CFighterBase) {
    let lua_state = agent.agent.lua_state_agent;
    if lua_state == 0 { return; }
    let boma = app::sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    if boma.is_null()
        || app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        || !supported_fighter(boma)
        || WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_ENTRY_ID) != 0
    { return; }

    let boid = (*boma).battle_object_id;
    if app::sv_battle_object::module_accessor(boid) != boma { return; }

    let fighter = app::utility::get_kind(&mut *boma);
    let mario = fighter == *FIGHTER_KIND_MARIO;
    let status = StatusModule::status_kind(boma);
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    let training = app::smashball::is_training_mode();
    let up_air = motion == Hash40::new("attack_air_hi").hash;
    let forward_air = motion == Hash40::new("attack_air_f").hash;
    let back_air = motion == Hash40::new("attack_air_b").hash;
    let down_air = motion == Hash40::new("attack_air_lw").hash;
    let situation = StatusModule::situation_kind(boma);
    let dash_attack = mario && status == *FIGHTER_STATUS_KIND_ATTACK_DASH
        && motion == Hash40::new("attack_dash").hash
        && situation == *SITUATION_KIND_GROUND;
    let up_special = mario && status == *FIGHTER_STATUS_KIND_SPECIAL_HI
        && (motion == Hash40::new("special_hi").hash || motion == Hash40::new("special_air_hi").hash);
    let run_brake = mario && status == *FIGHTER_STATUS_KIND_RUN_BRAKE
        && situation == *SITUATION_KIND_GROUND;
    let aerial = status == *FIGHTER_STATUS_KIND_ATTACK_AIR && situation == *SITUATION_KIND_AIR;
    let nair = motion == Hash40::new("attack_air_n").hash;
    let eligible = dash_attack || up_special || run_brake
        || (aerial && (nair || up_air || (mario && (forward_air || back_air || down_air))));
    // Observe other aerial motions for Luigi/Fox without applying any edits.
    let diagnostic = !mario || run_brake;
    let active = training && (eligible || (!mario && aerial));
    let trigger = if run_brake { 3.0 } else if !mario { 6.0 } else { model::EVENT_FRAME };
    let restore_frame = if run_brake { 9.0 } else if !mario { 16.0 } else { persistent::RESTORE_FRAME };
    let stopped = StopModule::is_stop(boma) || StatusModule::is_changing(boma);

    let mut request_fall = false;
    let completed = {
        let Some(mut state) = STATE.try_lock() else { return; };
        let same_identity = state.trial.as_ref().is_some_and(|t|
            t.boid == boid && t.accessor == boma as usize && t.fighter == fighter);
        // Wait for a stable destination status before observing an interrupted move.
        if stopped && same_identity && training { return; }
        let stale = state.trial.as_ref().is_some_and(|t|
            !active || !same_identity || t.status != status || t.motion != motion
            || (frame.is_finite() && frame <= 4.0
                && t.progress.previous.is_some_and(|p| p > frame + 1.0)));
        let completed = if stale {
            state.trial.take().map(|mut t| {
                if same_identity && training && !stopped && (t.progress.mode.is_some() || t.diagnostic) {
                    // V3 trial 79 landed while status/motion/kinetic were unchanged.
                    // Restore before discarding the trial, only in that original context.
                    if t.status == status && t.motion == motion
                        && t.progress.previous.is_some_and(|prev| frame.is_finite() && frame >= prev)
                    {
                        if let Some(change) = t.change.take() {
                            t.lines.push(snapshot(&t, boma, "before_exit_restore", ""));
                            let result = change.restore(boma);
                            t.lines.push(snapshot(&t, boma, "after_exit_restore", result));
                        }
                    }
                    let result = if t.change.is_some() {
                        "interrupted_no_cross_status_restore"
                    } else if !t.eligible {
                        "unsupported_motion_no_write"
                    } else if t.progress.mode.is_none() {
                        "left_before_trigger"
                    } else { "exit_observed" };
                    let exit = snapshot(&t, boma, "exit", result);
                    t.lines.push(exit);
                }
                // Do not write to energies in a new status or with a recycled identity.
                t.lines
            })
        } else { None };

        if active && !stopped && frame.is_finite() && frame >= 0.0 {
            if state.trial.is_none() && (diagnostic || (frame <= 4.0 && frame < trigger)) {
                state.next_id = state.next_id.saturating_add(1);
                let mut trial = Trial {
                    id: state.next_id,
                    boid,
                    accessor: boma as usize,
                    motion,
                    status,
                    fighter,
                    interrupt_requested: false,
                    diagnostic,
                    eligible,
                    change: None,
                    progress: Progress::default(),
                    last_sample: None,
                    lines: Vec::new(),
                };
                if diagnostic {
                    let result = if !eligible { "unsupported_motion_no_write" }
                        else if frame >= trigger { "late_entry_no_write" }
                        else { "tracking_started" };
                    trial.lines.push(snapshot(&trial, boma, "entry", result));
                    // A late visit cannot replay the operation. Record it until exit.
                    if !eligible || frame >= trigger {
                        trial.progress.mode = Some(Mode::Invalid);
                    }
                }
                state.trial = Some(trial);
            }
            let brake_case = state.next_brake_case;
            let mut brake_seeded = false;
            if let Some(trial) = state.trial.as_mut() {
                let held = if run_brake { 0 } else { buttons(boma) };
                let mode = trial.progress.observe_at(frame, held, false, trigger);
                if let Some(mode) = mode {
                    let mode = if up_air { mode.for_up_air() }
                        else if forward_air { mode.for_forward_air() }
                        else if back_air { mode.for_back_air() }
                        else if down_air { mode.for_down_air() }
                        else if dash_attack { mode.for_dash_attack() }
                        else if up_special { mode.for_motion_attack() }
                        else if run_brake { Mode::run_brake_case(brake_case) } else { mode };
                    trial.progress.mode = Some(mode);
                    // Seed only the two previously inconclusive Nair cases. The native
                    // add_speed call was already measured successfully in v1.
                    if matches!(mode, Mode::ClearAll | Mode::InvertControlGravity) {
                        let seed = snapshot(trial, boma, "pre_seed", "");
                        trial.lines.push(seed);
                        let c = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL);
                        if enabled(c) && KineticEnergy::get_speed_x(c).abs() < 0.5 {
                            KineticModule::add_speed(boma, &Vector3f { x: 1.0, y: 0.0, z: 0.0 });
                        }
                    }
                    // Start the slow-fall test with downward velocity so saturation is observable.
                    if matches!(mode, Mode::SlowFall | Mode::Stall | Mode::LimitGravity) {
                        let seed = snapshot(trial, boma, "pre_seed", "");
                        trial.lines.push(seed);
                        let g = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
                        if enabled(g) {
                            let y = match mode { Mode::Stall => 0.0, Mode::LimitGravity => -1.2, _ => -0.3 };
                            FighterKineticEnergyGravity::set_speed(g.cast(), y);
                        }
                    }
                    if matches!(mode, Mode::ControlBrake | Mode::SuspendControl | Mode::DisableControl) {
                        let seed = snapshot(trial, boma, "pre_seed", "");
                        trial.lines.push(seed);
                        let _ = persistent::set_control_x(boma);
                    }
                    let mut seed_ok = true;
                    if matches!(mode, Mode::GroundBrake | Mode::GroundBrakeBaseline | Mode::IgnoreGroundFriction) {
                        let seed = snapshot(trial, boma, "pre_seed", "");
                        trial.lines.push(seed);
                        let direction = PostureModule::lr(boma);
                        let original_flag = friction_flag(verified_friction_module(boma));
                        let result = if original_flag != 0.0 {
                            "friction_state_not_verified_normal"
                        } else if direction.abs() == 1.0 {
                            persistent::set_energy_x(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP, direction * 1.2)
                        } else { "invalid_facing" };
                        seed_ok = result == "called";
                        brake_seeded = seed_ok;
                        let seeded = snapshot(trial, boma, "seed", result);
                        trial.lines.push(seeded);
                    }
                    let before = snapshot(trial, boma, "before", "");
                    trial.lines.push(before);
                    let result = if !seed_ok {
                        "seed_failed_no_write"
                    } else if mode.persistent() {
                        match persistent::Change::begin(boma, mode) {
                            Ok(change) => { trial.change = Some(change); "called" }
                            Err(reason) => reason,
                        }
                    } else { apply(boma, mode) };
                    let after = snapshot(trial, boma, "after", result);
                    trial.lines.push(after);
                    trial.last_sample = Some(frame.floor() as u32);
                } else if trial.change.is_some() && frame >= restore_frame {
                    let before = snapshot(trial, boma, "before_restore", "");
                    trial.lines.push(before);
                    let result = trial.change.take().unwrap().restore(boma);
                    let after = snapshot(trial, boma, "after_restore", result);
                    trial.lines.push(after);
                    trial.last_sample = Some(frame.floor() as u32);
                } else if trial.change.is_some() && trial.progress.mode == Some(Mode::InterruptGravity)
                    && frame >= 16.0 && !trial.interrupt_requested
                {
                    trial.interrupt_requested = true;
                    request_fall = true;
                    let line = snapshot(trial, boma, "interrupt_request", "request_fall");
                    trial.lines.push(line);
                } else if trial.change.is_some() && matches!(trial.progress.mode, Some(Mode::MotionAngle | Mode::MotionAngleWhole))
                    && frame < restore_frame
                {
                    let before = snapshot(trial, boma, "before_refresh", "");
                    trial.lines.push(before);
                    let result = trial.change.as_mut().unwrap().refresh_angle(boma);
                    let after = snapshot(trial, boma, "after_refresh", result);
                    trial.lines.push(after);
                    trial.last_sample = Some(frame.floor() as u32);
                } else if trial.progress.mode.is_some() && frame <= LAST_SAMPLE_FRAME && trial.eligible {
                    let whole = frame.floor() as u32;
                    if trial.last_sample.is_some_and(|last| whole > last) {
                        let sample = snapshot(trial, boma, "sample", "");
                        trial.lines.push(sample);
                        trial.last_sample = Some(whole);
                    }
                }
            }
            if brake_seeded { state.next_brake_case = state.next_brake_case.wrapping_add(1); }
        }
        completed
    };

    // Request outside the lock: a native status change can invoke the End callback.
    if request_fall {
        StatusModule::change_status_request_from_script(boma, *FIGHTER_STATUS_KIND_FALL, false);
    }

    // No filesystem access on each frame; append a completed move outside the state lock.
    if let Some(lines) = completed {
        if !lines.is_empty() {
            let _ = append(LOG_PATH, &lines.concat());
        }
    }
}

// Smashline End hook at common+0x689c runs before the native status-end call.
// Restore only if the original status, motion and object are still observable.
// The normal Main callback logs the destination status without cross-status writes.
unsafe extern "C" fn movement_probe_end_line(agent: &mut L2CFighterBase) {
    let lua_state = agent.agent.lua_state_agent;
    if lua_state == 0 { return; }
    let boma = app::sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    if boma.is_null()
        || app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        || !supported_fighter(boma)
        || WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_ENTRY_ID) != 0
        || !app::smashball::is_training_mode()
    { return; }
    let boid = (*boma).battle_object_id;
    if app::sv_battle_object::module_accessor(boid) != boma { return; }
    let Some(mut state) = STATE.try_lock() else { return; };
    let Some(trial) = state.trial.as_mut() else { return; };
    if trial.boid != boid || trial.accessor != boma as usize
        || trial.fighter != app::utility::get_kind(&mut *boma) || trial.change.is_none()
    { return; }
    if trial.status != StatusModule::status_kind(boma) || trial.motion != MotionModule::motion_kind(boma) {
        let line = snapshot(trial, boma, "end_context_changed", "no_write");
        trial.lines.push(line);
        return;
    }
    let before = snapshot(trial, boma, "before_end_restore", "");
    trial.lines.push(before);
    let result = trial.change.take().unwrap().restore(boma);
    let after = snapshot(trial, boma, "after_end_restore", result);
    trial.lines.push(after);
}
