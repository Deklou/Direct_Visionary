use crate::{enabled, energy, Mode};
use smash::app::{self, lua_bind::*, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::phx::{Vector2f, Vector3f};

pub const RESTORE_FRAME: f32 = 22.0;
const WHOLE_ANGLE_DEGREES: f32 = 20.0;
// 13.0.5 setter at main+0x2120f70 multiplies by this native constant.
const DEG_TO_RAD: f32 = f32::from_bits(0x3c8efa35);

pub unsafe fn whole_angle(p: *mut app::KineticEnergy) -> (f32, f32, i32) {
    if p.is_null() { return (f32::NAN, f32::NAN, -1); }
    // Getter: s0 = [x0 + 0x90]. Setter: target +0x94, interpolation count +0x98.
    (
        FighterKineticEnergyMotion::get_angle_whole(p.cast()),
        p.cast::<u8>().add(0x94).cast::<f32>().read_unaligned(),
        p.cast::<u8>().add(0x98).cast::<i32>().read_unaligned(),
    )
}


// The pinned skyline-smash bindings declare these getters as u64.
// In 13.0.5 both return the float in s0, not x0.
extern "C" {
    #[link_name = "\u{1}_ZN3app8lua_bind52FighterKineticEnergyController__get_accel_x_mul_implEPNS_30FighterKineticEnergyControllerE"]
    fn get_control_accel_x_mul(p: *mut app::FighterKineticEnergyController) -> f32;
    #[link_name = "\u{1}_ZN3app8lua_bind52FighterKineticEnergyController__get_accel_x_add_implEPNS_30FighterKineticEnergyControllerE"]
    fn get_control_accel_x_add(p: *mut app::FighterKineticEnergyController) -> f32;
    // 13.0.5: returns x0 + 0x60 in x0, not a float in s0.
    #[link_name = "\u{1}_ZN3app8lua_bind35KineticEnergyNormal__get_brake_implEPNS_19KineticEnergyNormalE"]
    fn get_normal_brake(p: *mut app::KineticEnergyNormal) -> *const u32;
    // Native 13.0.5 returns s0; pinned binding incorrectly declares u64.
    #[link_name = "\u{1}_ZN3app8lua_bind46FighterKineticEnergyMotion__get_speed_mul_implEPNS_26FighterKineticEnergyMotionE"]
    fn get_motion_speed_mul(p: *mut app::FighterKineticEnergyMotion) -> f32;
}

#[repr(C, align(16))]
struct BrakeVector([u32; 4]);

unsafe fn brake_x(p: *mut app::KineticEnergy) -> f32 {
    if p.is_null() { return f32::NAN; }
    let brake = get_normal_brake(p.cast());
    if brake.is_null() { return f32::NAN; }
    f32::from_bits(brake.read_unaligned())
}

unsafe fn set_brake_x(p: *mut app::KineticEnergy, x: f32) {
    // Native setter copies 16 bytes. Preserve the other three words verbatim.
    let brake = get_normal_brake(p.cast());
    if brake.is_null() { return; }
    let mut value = BrakeVector(brake.cast::<[u32; 4]>().read_unaligned());
    value.0[0] = x.to_bits();
    KineticEnergyNormal::set_brake(p.cast(), value.0.as_ptr().cast::<Vector2f>());
}

#[derive(Clone, Copy)]
enum Field {
    GravityAccel,
    GravityStable,
    ControlMul,
    ControlAdd,
    GravityLimit,
    ControlBrake,
    ControlSuspended,
    ControlEnabled,
    MotionSpeed,
    MotionAngle,
    MotionAngleWhole,
    StopBrake,
    GroundCorrection,
    IgnoreGroundFriction,
}

impl Field {
    unsafe fn pointer(self, boma: *mut BattleObjectModuleAccessor) -> *mut app::KineticEnergy {
        let id = match self {
            Self::GravityAccel | Self::GravityStable | Self::GravityLimit => *FIGHTER_KINETIC_ENERGY_ID_GRAVITY,
            Self::MotionSpeed | Self::MotionAngle | Self::MotionAngleWhole => *FIGHTER_KINETIC_ENERGY_ID_MOTION,
            Self::StopBrake => *FIGHTER_KINETIC_ENERGY_ID_STOP,
            Self::GroundCorrection => return boma.cast(),
            Self::IgnoreGroundFriction => return crate::verified_friction_module(boma).cast(),
            _ => *FIGHTER_KINETIC_ENERGY_ID_CONTROL,
        };
        energy(boma, id)
    }

    unsafe fn read(self, boma: *mut BattleObjectModuleAccessor, p: *mut app::KineticEnergy) -> f32 {
        if p.is_null() { return f32::NAN; }
        match self {
            Self::GravityAccel => FighterKineticEnergyGravity::get_accel(p.cast()),
            Self::GravityStable => FighterKineticEnergyGravity::get_stable_speed(p.cast()),
            Self::ControlMul => get_control_accel_x_mul(p.cast()),
            Self::ControlAdd => get_control_accel_x_add(p.cast()),
            Self::GravityLimit => FighterKineticEnergyGravity::get_limit_speed(p.cast()),
            Self::ControlBrake => brake_x(p),
            Self::ControlSuspended => u8::from(KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL)) as f32,
            Self::ControlEnabled => u8::from(enabled(p)) as f32,
            Self::MotionSpeed => get_motion_speed_mul(p.cast()),
            Self::MotionAngle => FighterKineticEnergyMotion::get_angle(p.cast()),
            Self::MotionAngleWhole => {
                let (current, target, ticks) = whole_angle(p);
                // Only an immediate, settled angle may be safely restored by the setter.
                if ticks == 0 && current.to_bits() == target.to_bits() { current }
                else { f32::NAN }
            }
            Self::StopBrake => brake_x(p),
            Self::GroundCorrection => GroundModule::get_correct(boma) as f32,
            Self::IgnoreGroundFriction => crate::friction_flag(p.cast()),
        }
    }

    unsafe fn write(self, boma: *mut BattleObjectModuleAccessor, p: *mut app::KineticEnergy, v: f32) {
        match self {
            Self::GravityAccel => FighterKineticEnergyGravity::set_accel(p.cast(), v),
            Self::GravityStable => FighterKineticEnergyGravity::set_stable_speed(p.cast(), v),
            Self::ControlMul => FighterKineticEnergyController::set_accel_x_mul(p.cast(), v),
            Self::ControlAdd => FighterKineticEnergyController::set_accel_x_add(p.cast(), v),
            Self::GravityLimit => FighterKineticEnergyGravity::set_limit_speed(p.cast(), v),
            Self::ControlBrake => set_brake_x(p, v),
            Self::ControlSuspended => {
                if v == 0.0 { KineticModule::resume_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL); }
                else { KineticModule::suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL); }
            }
            Self::MotionSpeed => FighterKineticEnergyMotion::set_speed_mul(p.cast(), v),
            Self::MotionAngle => FighterKineticEnergyMotion::set_angle(p.cast(), v),
            Self::MotionAngleWhole => {
                // begin accepts only the native zero state. The setter takes degrees.
                let degrees = if v == 0.0 { 0.0 } else { WHOLE_ANGLE_DEGREES };
                FighterKineticEnergyMotion::set_angle_whole(p.cast(), degrees, 0);
            }
            Self::StopBrake => set_brake_x(p, v),
            Self::GroundCorrection => { GroundModule::correct(boma, app::GroundCorrectKind(v as i32)); }
            Self::IgnoreGroundFriction => GroundModule::set_ignore_friction(boma, v == 1.0),
            Self::ControlEnabled => {
                if v == 0.0 { KineticModule::unable_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL); }
                else { KineticModule::enable_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL); }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Edit {
    field: Field,
    address: usize,
    original: f32,
    applied: f32,
}

pub struct Change {
    kinetic: i32,
    edits: Vec<Edit>,
}

pub unsafe fn parameters(boma: *mut BattleObjectModuleAccessor) -> [f32; 10] {
    let g = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
    let c = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL);
    let motion = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_MOTION);
    [
        Field::GravityAccel.read(boma, g),
        Field::GravityStable.read(boma, g),
        Field::GravityLimit.read(boma, g),
        Field::ControlMul.read(boma, c),
        Field::ControlAdd.read(boma, c),
        Field::ControlBrake.read(boma, c),
        Field::ControlSuspended.read(boma, c),
        Field::MotionSpeed.read(boma, motion),
        Field::MotionAngle.read(boma, motion),
        Field::StopBrake.read(boma, energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)),
    ]
}

impl Change {
    pub unsafe fn begin(boma: *mut BattleObjectModuleAccessor, mode: Mode) -> Result<Self, &'static str> {
        let fields: &[Field] = match mode {
            Mode::HalfGravity | Mode::Stall | Mode::InterruptGravity => &[Field::GravityAccel],
            Mode::LimitGravity => &[Field::GravityLimit],
            Mode::ControlBrake => &[Field::ControlBrake],
            Mode::SuspendControl => &[Field::ControlSuspended],
            Mode::DisableControl => &[Field::ControlEnabled],
            Mode::SlowFall => &[Field::GravityStable],
            Mode::DoubleControlAccel => &[Field::ControlMul, Field::ControlAdd],
            Mode::MotionSpeed => &[Field::MotionSpeed],
            Mode::MotionAngle => &[Field::MotionAngle],
            Mode::MotionAngleWhole => &[Field::MotionAngleWhole],
            Mode::GroundBrake => &[Field::StopBrake],
            Mode::GroundCorrection => &[Field::GroundCorrection],
            Mode::IgnoreGroundFriction => &[Field::IgnoreGroundFriction],
            _ => return Err("not_persistent"),
        };
        let mut edits = Vec::new();
        // Validate every field before the first write.
        for &field in fields {
            let p = field.pointer(boma);
            if matches!(field, Field::GroundCorrection | Field::IgnoreGroundFriction) {
                if p.is_null() { return Err("ground_module_unverified"); }
                if StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND {
                    return Err("not_grounded");
                }
                if matches!(field, Field::IgnoreGroundFriction)
                    && (StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_RUN_BRAKE
                        || !enabled(energy(boma, *FIGHTER_KINETIC_ENERGY_ID_STOP)))
                { return Err("unexpected_friction_context"); }
            } else if !enabled(p) { return Err("energy_disabled_or_missing"); }
            if matches!(field, Field::ControlSuspended | Field::ControlEnabled)
                && KineticModule::is_suspend_energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL)
            { return Err("already_suspended"); }
            let original = field.read(boma, p);
            if !original.is_finite() { return Err("invalid_original"); }
            let applied = match field {
                Field::GravityAccel if mode == Mode::Stall => 0.0,
                Field::GravityAccel => original * 0.5,
                Field::GravityLimit if original > 0.5 => 0.5,
                Field::GravityLimit => return Err("unexpected_gravity_limit"),
                Field::ControlBrake if original >= 0.0 && original < 0.2 => 0.2,
                Field::ControlBrake => return Err("unexpected_control_brake"),
                Field::ControlSuspended => 1.0,
                Field::ControlEnabled => 0.0,
                Field::MotionSpeed if original.abs() > 0.01 && original.abs() <= 2.0 => original * 2.0,
                Field::MotionSpeed => return Err("unexpected_motion_multiplier"),
                Field::MotionAngle if original.abs() < 3.0 => original + 0.35,
                Field::MotionAngle => return Err("unexpected_motion_angle"),
                Field::MotionAngleWhole if original.to_bits() == 0 =>
                    WHOLE_ANGLE_DEGREES * DEG_TO_RAD,
                Field::MotionAngleWhole => return Err("whole_angle_not_zero"),
                Field::StopBrake if original >= 0.0 && original < 0.5 => 0.5,
                Field::StopBrake => return Err("unexpected_stop_brake"),
                Field::GroundCorrection if original == *GROUND_CORRECT_KIND_GROUND as f32 =>
                    *GROUND_CORRECT_KIND_GROUND_CLIFF_STOP as f32,
                Field::GroundCorrection if original == *GROUND_CORRECT_KIND_GROUND_CLIFF_STOP as f32
                    || original == *GROUND_CORRECT_KIND_GROUND_CLIFF_STOP_ATTACK as f32 =>
                    *GROUND_CORRECT_KIND_GROUND as f32,
                Field::GroundCorrection => return Err("unexpected_ground_correction"),
                Field::IgnoreGroundFriction if original == 0.0 => 1.0,
                Field::IgnoreGroundFriction => return Err("friction_already_ignored"),
                // Preserve the sign convention of the actual vanilla value.
                Field::GravityStable if original.abs() > 0.4 => 0.4_f32.copysign(original),
                Field::GravityStable => return Err("unexpected_stable_speed"),
                Field::ControlMul | Field::ControlAdd => original * 2.0,
            };
            if !applied.is_finite() || applied.abs() > 10.0 { return Err("invalid_applied"); }
            edits.push(Edit { field, address: p as usize, original, applied });
        }
        let kinetic = KineticModule::get_kinetic_type(boma);
        for edit in &edits {
            edit.field.write(boma, edit.field.pointer(boma), edit.applied);
        }
        Ok(Self { kinetic, edits })
    }

    // A windowed angle edit follows the last native value, not the previously applied angle.
    // Called at most once per active Main callback, never in another status or motion.
    pub unsafe fn refresh_angle(&mut self, boma: *mut BattleObjectModuleAccessor) -> &'static str {
        if KineticModule::get_kinetic_type(boma) != self.kinetic {
            return "kinetic_changed_no_refresh";
        }
        let Some(edit) = self.edits.iter_mut().find(|e| matches!(e.field, Field::MotionAngle | Field::MotionAngleWhole)) else {
            return "not_angle";
        };
        let p = edit.field.pointer(boma);
        if p as usize != edit.address || !enabled(p) {
            return "energy_changed_no_refresh";
        }
        let current = edit.field.read(boma, p);
        if current.to_bits() == edit.applied.to_bits() { return "angle_retained"; }
        if matches!(edit.field, Field::MotionAngleWhole) {
            // Do not overwrite native nonzero angles or interpolation.
            if current.to_bits() != 0 { return "whole_angle_engine_changed_no_refresh"; }
            edit.field.write(boma, p, edit.applied);
            return if edit.field.read(boma, p).to_bits() == edit.applied.to_bits() {
                "whole_angle_reapplied"
            } else { "whole_angle_write_unconfirmed" };
        }
        if !current.is_finite() || current.abs() >= 3.0 { return "invalid_native_angle"; }
        edit.original = current;
        edit.applied = current + 0.35;
        edit.field.write(boma, p, edit.applied);
        if edit.field.read(boma, p).to_bits() == edit.applied.to_bits() {
            "angle_reapplied"
        } else { "angle_write_unconfirmed" }
    }

    // Only called while the original status/motion and accessor are still active.
    // Never use a saved pointer or overwrite a field that the engine has changed.
    pub unsafe fn restore(self, boma: *mut BattleObjectModuleAccessor) -> &'static str {
        if KineticModule::get_kinetic_type(boma) != self.kinetic {
            return "kinetic_changed_no_restore";
        }
        let mut restored = 0;
        for edit in &self.edits {
            let p = edit.field.pointer(boma);
            let flag = matches!(edit.field, Field::ControlEnabled | Field::ControlSuspended);
            let can_write = if matches!(edit.field, Field::IgnoreGroundFriction) {
                // A verified module flag, not a kinetic energy. Never dereference a cached address.
                !p.is_null()
            } else if matches!(edit.field, Field::GroundCorrection) {
                StatusModule::situation_kind(boma) == *SITUATION_KIND_GROUND
            } else { flag || enabled(p) };
            if p as usize == edit.address && !p.is_null() && can_write
                && edit.field.read(boma, p).to_bits() == edit.applied.to_bits()
            {
                edit.field.write(boma, p, edit.original);
                if edit.field.read(boma, p).to_bits() == edit.original.to_bits() {
                    restored += 1;
                }
            }
        }
        if restored == self.edits.len() { "restored" }
        else if restored == 0 { "engine_changed_no_restore" }
        else { "partial_restore" }
    }
}

pub unsafe fn set_control_x(boma: *mut BattleObjectModuleAccessor) -> &'static str {
    set_energy_x(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL, 1.2)
}

pub unsafe fn set_energy_x(boma: *mut BattleObjectModuleAccessor, id: i32, x: f32) -> &'static str {
    let p = energy(boma, id);
    if !enabled(p) { return "energy_disabled_or_missing"; }
    let y = KineticEnergy::get_speed_y(p);
    if !y.is_finite() { return "invalid_control_speed"; }
    // The native setter loads 16 bytes, even though its declared argument is Vector2f.
    #[repr(C, align(16))]
    struct PaddedSpeed {
        value: Vector2f,
        padding: [f32; 2],
    }
    let speed = PaddedSpeed { value: Vector2f { x, y }, padding: [0.0; 2] };
    KineticEnergyNormal::set_speed(p.cast(), &speed.value);
    "called"
}

// These operations intentionally let the engine reinitialize energies.
// Do not treat switching back to the original kinetic type as a restoration.
pub unsafe fn reinitialize(boma: *mut BattleObjectModuleAccessor, mode: Mode) -> &'static str {
    if StatusModule::status_kind(boma) != *FIGHTER_STATUS_KIND_ATTACK_AIR
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_AIR
        || KineticModule::get_kinetic_type(boma) != *FIGHTER_KINETIC_TYPE_MOTION_FALL
    { return "unexpected_source_kinetic"; }
    match mode {
        Mode::ResetGravity => {
            let g = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
            if !enabled(g) { return "gravity_disabled_or_missing"; }
            // sv_kinetic_energy::reset_energy uses padded 16-byte vectors.
            #[repr(C, align(16))]
            struct Speed(Vector2f, [f32; 2]);
            #[repr(C, align(16))]
            struct Extra(Vector3f, f32);
            let speed = Speed(Vector2f { x: 0.0, y: 1.0 }, [0.0; 2]);
            let extra = Extra(Vector3f { x: 0.0, y: 0.0, z: 0.0 }, 0.0);
            KineticEnergy::reset_energy(g, *ENERGY_GRAVITY_RESET_TYPE_GRAVITY,
                &speed.0, &extra.0, boma);
            "reset_called"
        }
        Mode::AirStop | Mode::MotionAir | Mode::FallKinetic => {
            let target = match mode {
                Mode::AirStop => *FIGHTER_KINETIC_TYPE_AIR_STOP,
                Mode::MotionAir => *FIGHTER_KINETIC_TYPE_MOTION_AIR,
                _ => *FIGHTER_KINETIC_TYPE_FALL,
            };
            KineticModule::change_kinetic(boma, target);
            if KineticModule::get_kinetic_type(boma) == target { "kinetic_changed" }
            else { "kinetic_not_confirmed" }
        }
        _ => "invalid_reinitialize_mode",
    }
}

pub unsafe fn add_position(boma: *mut BattleObjectModuleAccessor) -> &'static str {
    if StatusModule::situation_kind(boma) != *SITUATION_KIND_GROUND {
        return "not_grounded";
    }
    let Some(pos) = PostureModule::pos(boma).as_ref() else { return "missing_position"; };
    // Stage world origins vary. Do not equate x=0 with the stage centre.
    // Test only on a flat stage, away from edges; require actual ground contact.
    if !pos.x.is_finite() || !pos.y.is_finite() || !pos.z.is_finite() {
        return "invalid_position";
    }
    if !GroundModule::is_touch(boma, *GROUND_TOUCH_FLAG_DOWN as u32) {
        return "no_ground_contact";
    }
    #[repr(C, align(16))]
    struct PaddedPosition(Vector3f, f32);
    let delta = PaddedPosition(Vector3f { x: 3.0, y: 0.0, z: 0.0 }, 0.0);
    PostureModule::add_pos(boma, &delta.0);
    "called"
}
