//! Conditional priority for aerial special tethers at occupied ledges.
use smash::app::lua_bind::{GroundModule, ControlModule, HitModule, KineticModule, ModelModule, MotionModule, PostureModule, StatusModule, StopModule, TeamModule, WorkModule};
use smash::app::{sv_battle_object, BattleObjectModuleAccessor};
use smash::lib::lua_const::*;
use smash::phx::{Hash40, Vector2f, Vector3f};
use std::sync::Mutex;

#[path = "ledge_tether_prediction.rs"]
mod prediction;
use prediction::{Capsule, Move};

// Exported by 13.0.5, absent from the pinned skyline-smash bindings.
extern "C" {
    #[link_name = "\u{1}_ZN3app16global_parameter14is_team_battleEv"]
    fn is_team_battle() -> bool;
    #[link_name = "\u{1}_ZN3app16global_parameter30is_team_battle_and_team_attackEv"]
    fn is_team_battle_and_team_attack() -> bool;
}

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

// Keep a successful prediction stable across repeated native checks, independently
// for each player. Herbizarre is reevaluated on each check.
#[derive(Clone, Copy)]
struct Commitment {
    kind: Move,
    attacker: u32,
    owner: u32,
    start_frame: f32,
}

static COMMITMENTS: Mutex<[Option<Commitment>; 8]> = Mutex::new([None; 8]);

fn entry(id: u32) -> Option<usize> {
    let entry = unsafe { sv_battle_object::entry_id(id) };
    (0..8).contains(&entry).then_some(entry as usize)
}

pub(super) fn clear_commitments() {
    if let Ok(mut slots) = COMMITMENTS.try_lock() {
        *slots = [None; 8];
    }
}

pub(super) unsafe fn supported(boma: *mut BattleObjectModuleAccessor) -> bool {
    fighter_move(boma).is_some()
}

unsafe fn fighter_move(boma: *mut BattleObjectModuleAccessor) -> Option<Move> {
    let kind = smash::app::utility::get_kind(&mut *boma);
    if kind == *FIGHTER_KIND_PFUSHIGISOU { Some(Move::Vine) }
    else if kind == *FIGHTER_KIND_JACK { Some(Move::Hook) }
    else if kind == *FIGHTER_KIND_TANTAN { Some(Move::Arm) }
    else { None }
}

unsafe fn active_move(boma: *mut BattleObjectModuleAccessor, kind: Move) -> bool {
    let status = StatusModule::status_kind(boma);
    let motion = MotionModule::motion_kind(boma);
    let matching = match kind {
        Move::Vine | Move::Hook => status == *FIGHTER_STATUS_KIND_SPECIAL_HI
            && motion == Hash40::new("special_air_hi").hash
            && (kind != Move::Hook || !WorkModule::is_flag(boma, *FIGHTER_JACK_INSTANCE_WORK_ID_FLAG_DOYLE_EXIST)),
        Move::Arm => status == *FIGHTER_TANTAN_STATUS_KIND_SPECIAL_HI_AIR
            && motion == Hash40::new("special_air_hi_start").hash,
    };
    if !matching || StatusModule::situation_kind(boma) != *SITUATION_KIND_AIR
        || StatusModule::is_changing(boma) || StopModule::is_stop(boma) {
        return false;
    }
    // Min Min checks the ledge during startup, before the next motion begins.
    let motions = [motion, Hash40::new("special_air_hi").hash];
    let phases = if kind == Move::Arm { 2 } else { 1 };
    !crate::slight::hitbox_viewer::tether_conflict(boma, &motions[..phases])
}

unsafe fn root(boma: *mut BattleObjectModuleAccessor, lr: f32) -> Option<[f32; 3]> {
    let top = Hash40::new("top").hash;
    let origin = point(boma, top, [0.0; 3])?;
    let forward = point(boma, top, [0.0, 0.0, 10.0])?;
    ((forward[0] - origin[0]) * lr >= 4.0).then_some(origin)
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    let id = (*boma).battle_object_id;
    let Some(index) = entry(id) else { return; };
    let Ok(mut slots) = COMMITMENTS.try_lock() else { return; };
    let Some(commitment) = slots[index] else { return; };
    let frame = MotionModule::frame(boma);
    let status = StatusModule::status_kind(boma);
    let motion = MotionModule::motion_kind(boma);
    let same_move = match commitment.kind {
        Move::Vine | Move::Hook => status == *FIGHTER_STATUS_KIND_SPECIAL_HI
            && motion == Hash40::new("special_air_hi").hash,
        Move::Arm => status == *FIGHTER_TANTAN_STATUS_KIND_SPECIAL_HI_AIR
            && motion == Hash40::new("special_air_hi_start").hash,
    };
    if commitment.attacker != id || !same_move
        || !(0.0..=3.0).contains(&(frame - commitment.start_frame))
        || sv_battle_object::is_null(commitment.owner)
        || !sv_battle_object::is_active(commitment.owner) {
        slots[index] = None;
    }
}

pub(super) unsafe fn should_attack(
    boma: *mut BattleObjectModuleAccessor, owner: *mut BattleObjectModuleAccessor,
) -> bool {
    let Some(kind) = fighter_move(boma) else { return false; };
    if !active_move(boma, kind) { return false; }
    let teams = is_team_battle();
    if teams && prediction::protected_ally(teams, is_team_battle_and_team_attack(),
        TeamModule::team_no(boma) as i32, TeamModule::team_no(owner) as i32) {
        return false;
    }
    let fighter = match kind {
        Move::Vine => "pfushigisou",
        Move::Hook => "jack",
        Move::Arm => "tantan",
    };
    let Some(air) = crate::slight::fighter_traits::applied_air_motion(fighter) else { return false; };
    // Only Joker supports custom air parameters in this prediction.
    if kind != Move::Hook && air != Default::default() { return false; }
    let frame = MotionModule::frame(boma);
    let id = (*boma).battle_object_id;
    let other = (*owner).battle_object_id;
    let lr = PostureModule::lr(boma);
    let stick = ControlModule::get_stick_x(boma) * lr;
    let scale = PostureModule::scale(boma);
    let decision = (|| -> Option<f32> {
        if lr.abs() != 1.0 { return None; }
        if !scale.is_finite() || ((scale - 1.0).abs() > 0.03
            && (kind != Move::Vine || (scale - 1.14).abs() > 0.03)) { return None; }
        let angle = if kind == Move::Vine {
            let aim = prediction::forward_angle(stick)?;
            let native_angle = WorkModule::get_float(boma, *FIGHTER_PFUSHIGISOU_STATUS_SPECIAL_HI_FLOAT_ANGLE);
            if !native_angle.is_finite() || native_angle.abs() > 1.0 { return None; }
            aim
        } else { 0.0 };
        if StatusModule::status_kind(owner) != *FIGHTER_STATUS_KIND_CLIFF_WAIT
            || StatusModule::is_changing(owner) || StopModule::is_stop(owner)
            || HitModule::get_whole(owner, 0) != *HIT_STATUS_NORMAL { return None; }
        let origin = root(boma, lr)?;
        let target_scale = PostureModule::scale(owner);
        if !(0.5..=2.0).contains(&target_scale) { return None; }
        let count = HitModule::get_part_size(owner, 0) as i32;
        if !(1..=128).contains(&count) { return None; }
        let target_origin = point(owner, Hash40::new("top").hash, [0.0; 3])?;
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
        if hurtboxes.is_empty() { return None; }
        let own = speed(boma);
        let target = speed(owner);
        let relative = [own[0] - target[0], own[1] - target[1], 0.0];
        let rate = MotionModule::rate(boma);
        let (_, score) = if kind == Move::Vine {
            prediction::ivy_score(origin, lr, scale, angle, frame, rate, relative, &hurtboxes)
        } else {
            let dragon = kind == Move::Arm && WorkModule::is_flag(boma, *FIGHTER_TANTAN_INSTANCE_WORK_ID_FLAG_DRAGONIZE_L);
            if kind == Move::Arm {
                let from = Vector2f { x: origin[0], y: origin[1] };
                let ray = Vector2f { x: lr * 7.5, y: 20.0 };
                if GroundModule::ray_check(boma, &from, &ray, false) & 1 != 0 { return None; }
            }
            let base = prediction::VANILLA_HOOK;
            let physics = prediction::AirPhysics {
                gravity: air.gravity.unwrap_or(base.gravity),
                fall_speed: air.fall_speed.unwrap_or(base.fall_speed),
                brake: air.brake.unwrap_or(base.brake),
            };
            prediction::fixed_score(kind, origin, lr, frame, rate, relative, &hurtboxes, dragon, physics)
        }?;
        Some(score)
    })();
    let Some(score) = decision else { return false; };
    if kind == Move::Vine { return score > 0.0; }
    let Some(index) = entry(id) else { return false; };
    let Ok(mut slots) = COMMITMENTS.try_lock() else { return false; };
    if let Some(t) = slots[index] {
        if t.attacker == id && t.owner == other && t.kind == kind
            && (0.0..=3.0).contains(&(frame - t.start_frame)) { return true; }
    }
    if !(score > 0.0) { return false; }
    slots[index] = Some(Commitment { kind, attacker: id, owner: other, start_frame: frame });
    true
}
