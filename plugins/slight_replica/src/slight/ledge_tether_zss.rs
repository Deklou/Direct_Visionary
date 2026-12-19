//! Training-only prototype for Plasma Whip. Never changes collision data or lasso timers.
use smash::app::lua_bind::{HitModule, KineticModule, ModelModule, MotionModule, PostureModule, StatusModule, StopModule};
use smash::app::BattleObjectModuleAccessor;
use smash::lib::lua_const::*;
use smash::phx::{Hash40, Vector3f};
use std::sync::atomic::{AtomicU32, Ordering};

#[path = "ledge_tether_prediction.rs"]
mod prediction;
use prediction::{Capsule, Phase, ZSS_PHASES};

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

pub(super) unsafe fn should_attack(
    boma: *mut BattleObjectModuleAccessor, owner: *mut BattleObjectModuleAccessor,
) -> bool {
    if !smash::app::smashball::is_training_mode()
        || StatusModule::situation_kind(boma) != *SITUATION_KIND_AIR
    {
        return false;
    }

    let frame = MotionModule::frame(boma);
    let rate = MotionModule::rate(boma);
    let id = (*boma).battle_object_id;
    let other = (*owner).battle_object_id;
    let motion = MotionModule::motion_kind(boma);
    let decision = (|| -> Result<(Option<prediction::Prediction>, usize, [f32; 3], [f32; 3]), &'static str> {
        // Only the vanilla move in a clean validation project. Unknown rules or
        // a moving/intangible ledge occupant keep the current recovery behavior.
        if motion != Hash40::new("special_air_s").hash { return Err("motion"); }
        if !(19.0..=21.5).contains(&frame) || !(0.95..=1.05).contains(&rate) { return Err("timing"); }
        if StatusModule::status_kind(owner) != *FIGHTER_STATUS_KIND_CLIFF_WAIT { return Err("owner_status"); }
        if StatusModule::is_changing(boma) || StatusModule::is_changing(owner)
            || StopModule::is_stop(boma) || StopModule::is_stop(owner) { return Err("transition"); }
        if crate::slight::hitbox_viewer::any_direct_rules(boma) { return Err("custom_rules"); }
        if HitModule::get_whole(owner, 0) != *HIT_STATUS_NORMAL { return Err("owner_intangible"); }
        let scale = PostureModule::scale(boma);
        let target_scale = PostureModule::scale(owner);
        if !(0.5..=2.0).contains(&scale) || !(0.5..=2.0).contains(&target_scale) {
            return Err("scale");
        }
        let top = Hash40::new("top").hash;
        let origin = point(boma, top, [0.0; 3]).ok_or("origin")?;
        let forward = point(boma, top, [0.0, 0.0, 10.0]).ok_or("forward")?;
        let lr = PostureModule::lr(boma);
        // Reject inconsistent transforms instead of guessing the world axes.
        if !lr.is_finite() || (forward[0] - origin[0]) * lr < 4.0 {
            return Err("axes");
        }

        let mut phases: [Phase; ZSS_PHASES.len()] = ZSS_PHASES;
        for phase in &mut phases {
            phase.volume = world_volume(boma, top, phase.volume, scale).ok_or("attack_geometry")?;
        }

        let count = HitModule::get_part_size(owner, 0) as i32;
        if !(1..=128).contains(&count) { return Err("hurtbox_count"); }
        let target_origin = point(owner, top, [0.0; 3]).ok_or("owner_origin")?;
        let mut hurtboxes = Vec::with_capacity(count as usize);
        for index in 0..count {
            if HitModule::get_status(owner, index, 0) != *HIT_STATUS_NORMAL {
                continue;
            }
            let Some((bone, a, b, radius)) = crate::slight::hurtbox_geometry::native_collision_volume(owner, index as u32) else {
                continue;
            };
            if let Some(volume) = world_volume(owner, bone, Capsule { a, b, radius }, target_scale) {
                if [volume.a, volume.b].iter().all(|p| p.iter().zip(target_origin.iter()).all(|(a, b)| (a - b).abs() <= 80.0)) {
                    hurtboxes.push(volume);
                }
            }
        }
        if hurtboxes.is_empty() { return Err("hurtbox_geometry"); }

        let own_speed = speed(boma);
        let target_speed = speed(owner);
        let relative = [own_speed[0] - target_speed[0], own_speed[1] - target_speed[1], 0.0];
        let delta = [target_origin[0] - origin[0], target_origin[1] - origin[1], target_origin[2] - origin[2]];
        let prediction = prediction::predict(&phases, &hurtboxes, frame, rate, relative);
        Ok((prediction, hurtboxes.len(), delta, relative))
    })();

    match decision {
        Ok((prediction, count, delta, relative)) => {
            report(|| format!(
                "TETHER_ZSS id={id} owner={other} frame={frame:.2} rate={rate:.2} delta={delta:?} speed={relative:?} hurtboxes={count} prediction={prediction:?} decision={}",
                if prediction.is_some() { "attack" } else { "wait" }
            ));
            prediction.is_some()
        }
        Err(reason) => {
            report(|| format!("TETHER_ZSS id={id} owner={other} motion={motion:#x} frame={frame:.2} rate={rate:.2} decision=wait reason={reason}"));
            false
        }
    }
}
