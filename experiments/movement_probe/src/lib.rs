#![feature(proc_macro_hygiene)]

mod model;

use model::{Mode, Progress, LAST_SAMPLE_FRAME};
use parking_lot::Mutex;
use smash::app::{self, lua_bind::*, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::lua2cpp::L2CFighterBase;
use smash::phx::{Hash40, Vector3f};
use smashline::{api, StatusLine};
use std::io::Write;

const LOG_DIR: &str = "sd:/movement_probe";
const LOG_PATH: &str = "sd:/movement_probe/velocity.csv";
const BOOT_PATH: &str = "sd:/movement_probe/boot.txt";
const BUILD: &str = "velocity-probe-v1";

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
    trial: Option<Trial>,
}

struct Trial {
    id: u32,
    boid: u32,
    accessor: usize,
    progress: Progress,
    last_sample: Option<u32>,
    lines: Vec<String>,
}

static STATE: Mutex<State> = Mutex::new(State { next_id: 0, trial: None });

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
            "trial,mode,mask,phase,frame,status,kinetic,lr,pos_x,pos_y,main_x,main_y,all_x,all_y,gravity_enabled,gravity_x,gravity_y,control_enabled,control_x,control_y,result\n").is_err()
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
    let _ = append(BOOT_PATH, "callback_registered\n");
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

unsafe fn snapshot(trial: &Trial, boma: *mut BattleObjectModuleAccessor, phase: &str, result: &str) -> String {
    let main = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN;
    let all = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_ALL;
    let gravity = energy_sample(energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY));
    let control = energy_sample(energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL));
    let (pos_x, pos_y) = PostureModule::pos(boma).as_ref()
        .map(|p| (p.x, p.y)).unwrap_or((f32::NAN, f32::NAN));
    format!("{},{:?},{},{},{:.3},{},{},{:.3},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{},{:.5},{:.5},{},{:.5},{:.5},{}\n",
        trial.id, trial.progress.mode.unwrap_or(Mode::Invalid), trial.progress.mask, phase,
        MotionModule::frame(boma), StatusModule::status_kind(boma), KineticModule::get_kinetic_type(boma),
        PostureModule::lr(boma), pos_x, pos_y,
        KineticModule::get_sum_speed_x(boma, main), KineticModule::get_sum_speed_y(boma, main),
        KineticModule::get_sum_speed_x(boma, all), KineticModule::get_sum_speed_y(boma, all),
        gravity.0, gravity.1, gravity.2, control.0, control.1, control.2, result)
}

unsafe fn apply(boma: *mut BattleObjectModuleAccessor, mode: Mode) -> &'static str {
    match mode {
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

unsafe extern "C" fn movement_probe_fighter_line(agent: &mut L2CFighterBase) {
    let lua_state = agent.agent.lua_state_agent;
    if lua_state == 0 { return; }
    let boma = app::sv_system::battle_object_module_accessor(lua_state) as *mut BattleObjectModuleAccessor;
    if boma.is_null()
        || app::utility::get_category(&mut *boma) != *BATTLE_OBJECT_CATEGORY_FIGHTER
        || app::utility::get_kind(&mut *boma) != *FIGHTER_KIND_MARIO
        || WorkModule::get_int(boma, *FIGHTER_INSTANCE_WORK_ID_INT_ENTRY_ID) != 0
    { return; }

    let boid = (*boma).battle_object_id;
    if app::sv_battle_object::module_accessor(boid) != boma { return; }

    let status = StatusModule::status_kind(boma);
    let motion = MotionModule::motion_kind(boma);
    let frame = MotionModule::frame(boma);
    let active = app::smashball::is_training_mode()
        && status == *FIGHTER_STATUS_KIND_ATTACK_AIR
        && StatusModule::situation_kind(boma) == *SITUATION_KIND_AIR
        && motion == Hash40::new("attack_air_n").hash;
    let stopped = StopModule::is_stop(boma) || StatusModule::is_changing(boma);

    let completed = {
        let Some(mut state) = STATE.try_lock() else { return; };
        let stale = state.trial.as_ref().is_some_and(|t|
            !active || t.boid != boid || t.accessor != boma as usize
            || (!stopped && frame.is_finite() && frame <= 4.0
                && t.progress.previous.is_some_and(|p| p > frame + 1.0)));
        let completed = if stale { state.trial.take().map(|t| t.lines) } else { None };

        if active && !stopped && frame.is_finite() && frame >= 0.0 {
            if state.trial.is_none() && frame <= 4.0 {
                state.next_id = state.next_id.saturating_add(1);
                state.trial = Some(Trial {
                    id: state.next_id,
                    boid,
                    accessor: boma as usize,
                    progress: Progress::default(),
                    last_sample: None,
                    lines: Vec::new(),
                });
            }
            if let Some(trial) = state.trial.as_mut() {
                let mode = trial.progress.observe(frame, buttons(boma), false);
                if let Some(mode) = mode {
                    let before = snapshot(trial, boma, "before", "");
                    trial.lines.push(before);
                    let result = apply(boma, mode);
                    let after = snapshot(trial, boma, "after", result);
                    trial.lines.push(after);
                    trial.last_sample = Some(frame.floor() as u32);
                } else if trial.progress.mode.is_some() && frame <= LAST_SAMPLE_FRAME {
                    let whole = frame.floor() as u32;
                    if trial.last_sample.is_some_and(|last| whole > last) {
                        let sample = snapshot(trial, boma, "sample", "");
                        trial.lines.push(sample);
                        trial.last_sample = Some(whole);
                    }
                }
            }
        }
        completed
    };

    // No filesystem access on each frame; append a completed move outside the state lock.
    if let Some(lines) = completed {
        if !lines.is_empty() {
            let _ = append(LOG_PATH, &lines.concat());
        }
    }
}
