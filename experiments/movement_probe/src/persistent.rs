use crate::{enabled, energy, Mode};
use smash::app::{self, lua_bind::*, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::phx::Vector2f;

pub const RESTORE_FRAME: f32 = 22.0;

// The pinned skyline-smash bindings declare these getters as u64.
// In 13.0.5 both return the float in s0, not x0.
extern "C" {
    #[link_name = "\u{1}_ZN3app8lua_bind52FighterKineticEnergyController__get_accel_x_mul_implEPNS_30FighterKineticEnergyControllerE"]
    fn get_control_accel_x_mul(p: *mut app::FighterKineticEnergyController) -> f32;
    #[link_name = "\u{1}_ZN3app8lua_bind52FighterKineticEnergyController__get_accel_x_add_implEPNS_30FighterKineticEnergyControllerE"]
    fn get_control_accel_x_add(p: *mut app::FighterKineticEnergyController) -> f32;
}

#[derive(Clone, Copy)]
enum Field {
    GravityAccel,
    GravityStable,
    ControlMul,
    ControlAdd,
}

impl Field {
    unsafe fn pointer(self, boma: *mut BattleObjectModuleAccessor) -> *mut app::KineticEnergy {
        let id = match self {
            Self::GravityAccel | Self::GravityStable => *FIGHTER_KINETIC_ENERGY_ID_GRAVITY,
            Self::ControlMul | Self::ControlAdd => *FIGHTER_KINETIC_ENERGY_ID_CONTROL,
        };
        energy(boma, id)
    }

    unsafe fn read(self, p: *mut app::KineticEnergy) -> f32 {
        if p.is_null() { return f32::NAN; }
        match self {
            Self::GravityAccel => FighterKineticEnergyGravity::get_accel(p.cast()),
            Self::GravityStable => FighterKineticEnergyGravity::get_stable_speed(p.cast()),
            Self::ControlMul => get_control_accel_x_mul(p.cast()),
            Self::ControlAdd => get_control_accel_x_add(p.cast()),
        }
    }

    unsafe fn write(self, p: *mut app::KineticEnergy, v: f32) {
        match self {
            Self::GravityAccel => FighterKineticEnergyGravity::set_accel(p.cast(), v),
            Self::GravityStable => FighterKineticEnergyGravity::set_stable_speed(p.cast(), v),
            Self::ControlMul => FighterKineticEnergyController::set_accel_x_mul(p.cast(), v),
            Self::ControlAdd => FighterKineticEnergyController::set_accel_x_add(p.cast(), v),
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

pub unsafe fn parameters(boma: *mut BattleObjectModuleAccessor) -> [f32; 5] {
    let g = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_GRAVITY);
    let c = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL);
    [
        Field::GravityAccel.read(g),
        Field::GravityStable.read(g),
        if g.is_null() { f32::NAN } else { FighterKineticEnergyGravity::get_limit_speed(g.cast()) },
        Field::ControlMul.read(c),
        Field::ControlAdd.read(c),
    ]
}

impl Change {
    pub unsafe fn begin(boma: *mut BattleObjectModuleAccessor, mode: Mode) -> Result<Self, &'static str> {
        let fields: &[Field] = match mode {
            Mode::HalfGravity => &[Field::GravityAccel],
            Mode::SlowFall => &[Field::GravityStable],
            Mode::DoubleControlAccel => &[Field::ControlMul, Field::ControlAdd],
            _ => return Err("not_persistent"),
        };
        let mut edits = Vec::new();
        // Validate every field before the first write.
        for &field in fields {
            let p = field.pointer(boma);
            if !enabled(p) { return Err("energy_disabled_or_missing"); }
            let original = field.read(p);
            if !original.is_finite() { return Err("invalid_original"); }
            let applied = match field {
                Field::GravityAccel => original * 0.5,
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
            edit.field.write(edit.field.pointer(boma), edit.applied);
        }
        Ok(Self { kinetic, edits })
    }

    // Only called while the original aerial status/motion and accessor are still active.
    // Never use a saved pointer or overwrite a field that the engine has changed.
    pub unsafe fn restore(self, boma: *mut BattleObjectModuleAccessor) -> &'static str {
        if KineticModule::get_kinetic_type(boma) != self.kinetic {
            return "kinetic_changed_no_restore";
        }
        let mut restored = 0;
        for edit in &self.edits {
            let p = edit.field.pointer(boma);
            if p as usize == edit.address && enabled(p)
                && edit.field.read(p).to_bits() == edit.applied.to_bits()
            {
                edit.field.write(p, edit.original);
                restored += 1;
            }
        }
        if restored == self.edits.len() { "restored" }
        else if restored == 0 { "engine_changed_no_restore" }
        else { "partial_restore" }
    }
}

pub unsafe fn set_control_x(boma: *mut BattleObjectModuleAccessor) -> &'static str {
    let p = energy(boma, *FIGHTER_KINETIC_ENERGY_ID_CONTROL);
    if !enabled(p) { return "control_disabled_or_missing"; }
    let y = KineticEnergy::get_speed_y(p);
    if !y.is_finite() { return "invalid_control_speed"; }
    // The native setter loads 16 bytes, even though its declared argument is Vector2f.
    #[repr(C, align(16))]
    struct PaddedSpeed {
        value: Vector2f,
        padding: [f32; 2],
    }
    let speed = PaddedSpeed { value: Vector2f { x: 1.2, y }, padding: [0.0; 2] };
    KineticEnergyNormal::set_speed(p.cast(), &speed.value);
    "called"
}
