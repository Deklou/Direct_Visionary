//! Training-only prototype: conditional priority for the aerial Vine Whip.
use smash::app::lua_bind::{AttackModule, ControlModule, DamageModule, HitModule, KineticModule, ModelModule, MotionModule, PostureModule, StatusModule, StopModule, WorkModule};
use smash::app::{sv_battle_object, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::phx::{Hash40, Vector3f};
use std::sync::{Mutex, atomic::{AtomicU32, Ordering}};

#[path = "ledge_tether_prediction.rs"]
mod prediction;
use prediction::Capsule;

#[repr(C, align(16))]
struct PaddedVector {
    vector: Vector3f,
    padding: f32,
}

impl PaddedVector {
    fn new(v: [f32; 3]) -> Self {
        Self { vector: Vector3f { x: v[0], y: v[1], z: v[2] }, padding: 0.0 }
    }
}

unsafe fn point(boma: *mut BattleObjectModuleAccessor, bone: u64, offset: [f32; 3])
    -> Option<[f32; 3]>
{
    let input = PaddedVector::new(offset);
    let mut out = PaddedVector::new([f32::NAN; 3]);
    ModelModule::joint_global_position_with_offset(
        boma, Hash40::new_raw(bone), &input.vector, &mut out.vector, true,
    );
    let v = [out.vector.x, out.vector.y, out.vector.z];
    v.iter().all(|x| x.is_finite() && x.abs() < 10_000.0).then_some(v)
}

unsafe fn world_volume(boma: *mut BattleObjectModuleAccessor, bone: u64, local: Capsule, scale: f32)
    -> Option<Capsule>
{
    let a = point(boma, bone, local.a)?;
    let b = if local.a == local.b { a } else { point(boma, bone, local.b)? };
    let volume = Capsule { a, b, radius: local.radius * scale };
    volume.valid().then_some(volume)
}

unsafe fn speed(boma: *mut BattleObjectModuleAccessor) -> [f32; 3] {
    let attr = *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN;
    [KineticModule::get_sum_speed_x(boma, attr), KineticModule::get_sum_speed_y(boma, attr), 0.0]
}

const MAX_LOGS: u32 = 160;
static LOGS: AtomicU32 = AtomicU32::new(0);

fn report(line: impl FnOnce() -> String) {
    if LOGS.load(Ordering::Relaxed) < MAX_LOGS
        && LOGS.fetch_add(1, Ordering::Relaxed) < MAX_LOGS {
        crate::slight::diag::note(line());
    }
}

#[derive(Clone, Copy)]
struct Trial {
    attacker: u32,
    owner: u32,
    start_frame: f32,
    damage_before: f32,
    max_damage: f32,
    active: bool,
    last_pose_frame: f32,
    hit: bool,
}

static TRIAL: Mutex<Option<Trial>> = Mutex::new(None);

// Observe actual active joints only for attempts where we deny tether search.
const VINE: [(&str, f32, f32); 5] = [
    ("viner2", 1.0, 5.0), ("viner3", 1.0, 4.5),
    ("viner4", 1.0, 4.0), ("viner5", 1.0, 3.5), ("viner5", 8.8, 5.5),
];

unsafe fn active_move(boma: *mut BattleObjectModuleAccessor) -> bool {
    smash::app::smashball::is_training_mode()
        && StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_SPECIAL_HI
        && StatusModule::situation_kind(boma) == *SITUATION_KIND_AIR
        && MotionModule::motion_kind(boma) == Hash40::new("special_air_hi").hash
        && !StatusModule::is_changing(boma) && !StopModule::is_stop(boma)
        && !crate::slight::hitbox_viewer::any_direct_rules(boma)
}

unsafe fn root(boma: *mut BattleObjectModuleAccessor, lr: f32) -> Option<[f32; 3]> {
    let top = Hash40::new("top").hash;
    let origin = point(boma, top, [0.0; 3])?;
    let forward = point(boma, top, [0.0, 0.0, 10.0])?;
    ((forward[0] - origin[0]) * lr >= 4.0).then_some(origin)
}

unsafe fn target_delta(boma: *mut BattleObjectModuleAccessor, owner: *mut BattleObjectModuleAccessor) -> Option<[f32; 3]> {
    let top = Hash40::new("top").hash;
    let a = point(boma, top, [0.0; 3])?;
    let b = point(owner, top, [0.0; 3])?;
    Some([b[0] - a[0], b[1] - a[1], b[2] - a[2]])
}

unsafe fn trial_tick(slot: &mut Option<Trial>, boma: *mut BattleObjectModuleAccessor) {
    let Some(mut trial) = *slot else { return; };
    if trial.attacker != (*boma).battle_object_id { return; }
    let id = trial.attacker;
    let other = trial.owner;
    if sv_battle_object::is_null(other) || !sv_battle_object::is_active(other)
        || sv_battle_object::category(other) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
        report(|| format!("TETHER_IVY probe_end id={id} owner={other} reason=owner_missing"));
        *slot = None;
        return;
    }
    let owner = sv_battle_object::module_accessor(other);
    if owner.is_null() || (*owner).battle_object_id != other {
        *slot = None;
        return;
    }
    let frame = MotionModule::frame(boma);
    let same_move = StatusModule::status_kind(boma) == *FIGHTER_STATUS_KIND_SPECIAL_HI
        && MotionModule::motion_kind(boma) == Hash40::new("special_air_hi").hash;
    let damage = DamageModule::damage(owner, 0);
    if damage.is_finite() && trial.max_damage.is_finite() { trial.max_damage = trial.max_damage.max(damage); }
    if same_move && (14.0..=18.0).contains(&frame) {
        let active = (0..5).any(|n| AttackModule::is_attack(boma, n, false));
        if active { trial.active = true; }
        if active && trial.last_pose_frame != frame.floor() {
            trial.last_pose_frame = frame.floor();
            let delta = target_delta(boma, owner);
            let origin = point(boma, Hash40::new("top").hash, [0.0; 3]);
            let centers: Vec<_> = VINE.iter().map(|(bone, offset, _)| point(boma, Hash40::new(bone).hash, [*offset, 0.0, 0.0])).collect();
            report(|| format!("TETHER_IVY actual_pose id={id} owner={other} frame={frame:.2} delta={delta:?} origin={origin:?} centers={centers:?} owner_damage={damage:.2}"));
        }
    }
    if trial.active && same_move {
        trial.hit |= AttackModule::is_infliction_status(boma, *COLLISION_KIND_MASK_HIT);
    }
    if !same_move || !frame.is_finite() || frame < trial.start_frame || frame > 20.0 {
        let change = trial.max_damage - trial.damage_before;
        report(|| format!("TETHER_IVY probe_end id={id} owner={other} active={} hit_flag={} damage_delta={change:.2} end_frame={frame:.2}", trial.active, trial.hit));
        *slot = None;
    } else {
        *slot = Some(trial);
    }
}


pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    if let Ok(mut slot) = TRIAL.try_lock() { trial_tick(&mut slot, boma); }
}

pub(super) unsafe fn should_attack(
    boma: *mut BattleObjectModuleAccessor, owner: *mut BattleObjectModuleAccessor,
) -> bool {
    if !active_move(boma) { return false; }
    let frame = MotionModule::frame(boma);
    let id = (*boma).battle_object_id;
    let other = (*owner).battle_object_id;
    let lr = PostureModule::lr(boma);
    let stick = ControlModule::get_stick_x(boma) * lr;
    let scale = PostureModule::scale(boma);
    let delta = target_delta(boma, owner);
    let decision = (|| -> Result<(u8, f32, f32, [f32; 3]), &'static str> {
        if !(11.0..=14.0).contains(&frame) || lr.abs() != 1.0 { return Err("timing_or_facing"); }
        // Diagnostic pose is for an unmodified, standard-size Ivysaur. Do not
        // extrapolate to size-changing rules/items. The vanilla param scale is 1.14;
        // the accessor may expose that base scale or a 1.0 runtime multiplier.
        if !scale.is_finite() || ((scale - 1.0).abs() > 0.03 && (scale - 1.14).abs() > 0.03) { return Err("scale"); }
        let angle = prediction::forward_angle(stick).ok_or("backward_or_invalid_aim")?;
        let native_angle = WorkModule::get_float(boma, *FIGHTER_PFUSHIGISOU_STATUS_SPECIAL_HI_FLOAT_ANGLE);
        if !native_angle.is_finite() || native_angle.abs() > 1.0 { return Err("angle_already_set"); }
        if StatusModule::status_kind(owner) != *FIGHTER_STATUS_KIND_CLIFF_WAIT
            || StatusModule::is_changing(owner) || StopModule::is_stop(owner)
            || HitModule::get_whole(owner, 0) != *HIT_STATUS_NORMAL { return Err("owner_status"); }
        let origin = root(boma, lr).ok_or("origin")?;
        let target_scale = PostureModule::scale(owner);
        if !(0.5..=2.0).contains(&target_scale) { return Err("scale"); }
        let count = HitModule::get_part_size(owner, 0) as i32;
        if !(1..=128).contains(&count) { return Err("hurtbox_count"); }
        let target_origin = point(owner, Hash40::new("top").hash, [0.0; 3]).ok_or("owner_origin")?;
        let mut hurtboxes = Vec::with_capacity(count as usize);
        for index in 0..count {
            if HitModule::get_status(owner, index, 0) != *HIT_STATUS_NORMAL { continue; }
            let Some((bone, a, b, radius)) = crate::slight::hurtbox_geometry::native_collision_volume(owner, index as u32) else { continue; };
            if let Some(volume) = world_volume(owner, bone, Capsule { a, b, radius }, target_scale) {
                if [volume.a, volume.b].iter().all(|p| p.iter().zip(target_origin.iter()).all(|(a, b)| (a - b).abs() <= 80.0)) {
                    hurtboxes.push(volume);
                }
            }
        }
        if hurtboxes.is_empty() { return Err("hurtbox_geometry"); }
        let own = speed(boma);
        let target = speed(owner);
        let relative = [own[0] - target[0], own[1] - target[1], 0.0];
        // Measured positions already include vanilla model scale. Do not apply it twice.
        let (active_frame, score) = prediction::ivy_score(origin, lr, scale, angle, frame,
            MotionModule::rate(boma), relative, &hurtboxes).ok_or("prediction")?;
        Ok((active_frame, score, angle, relative))
    })();
    match decision {
        Ok((active_frame, score, angle, relative)) => {
            let attack = score > 0.0;
            report(|| format!("TETHER_IVY decision={} id={id} owner={other} frame={frame:.2} delta={delta:?} stick={stick:.3} angle={angle:.2} scale={scale:.3} active_frame={active_frame} score={score:.3} speed={relative:?}",
                if attack { "attack" } else { "wait" }));
            if !attack { return false; }
            let Ok(mut slot) = TRIAL.try_lock() else { return false; };
            if (*slot).map_or(false, |t| t.attacker == id && t.owner == other && (t.start_frame - frame).abs() <= 2.0) {
                return true;
            }
            let damage = DamageModule::damage(owner, 0);
            *slot = Some(Trial { attacker: id, owner: other, start_frame: frame, damage_before: damage, max_damage: damage, active: false, last_pose_frame: f32::NAN, hit: false });
            true
        }
        Err(reason) => {
            report(|| format!("TETHER_IVY decision=wait id={id} owner={other} frame={frame:.2} delta={delta:?} stick={stick:.3} scale={scale:.3} reason={reason}"));
            false
        }
    }
}
