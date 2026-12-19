//! Training-only prototype for Vine Whip. Learn its animated pose from an actual unlatched Up B.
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


#[derive(Clone, Copy, Debug)]
struct Input {
    id: u32,
    frame: f32,
    angle: f32,
    stick: [f32; 2],
    lr: f32,
    scale: f32,
}

impl Input {
    fn matches(self, other: Self) -> bool {
        self.id == other.id && (self.scale - other.scale).abs() <= 0.02
            && (self.angle - other.angle).abs() <= 1.0
            && self.stick.iter().zip(other.stick.iter()).all(|(a, b)| (a - b).abs() <= 0.20)
    }
}

#[derive(Clone, Copy)]
struct Sample {
    before: Input,
    hit_frame: f32,
    centers: [[f32; 3]; 5],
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

struct State {
    before: Option<Input>,
    sample: Option<Sample>,
    trial: Option<Trial>,
}
static STATE: Mutex<State> = Mutex::new(State { before: None, sample: None, trial: None });

// Reference game_specialairhi only. Check active IDs before measuring bones;
// never assume the frame-13 vine pose is already the frame-15 attack pose.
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

unsafe fn input(boma: *mut BattleObjectModuleAccessor) -> Option<Input> {
    let v = Input {
        id: (*boma).battle_object_id,
        frame: MotionModule::frame(boma),
        angle: WorkModule::get_float(boma, *FIGHTER_PFUSHIGISOU_STATUS_SPECIAL_HI_FLOAT_ANGLE),
        stick: [ControlModule::get_stick_x(boma), ControlModule::get_stick_y(boma)],
        lr: PostureModule::lr(boma),
        scale: PostureModule::scale(boma),
    };
    // First pass: neutral horizontal stick, matching input at calibration and search.
    (v.frame.is_finite() && v.angle.is_finite() && v.stick[0].abs() <= 0.15
        && v.stick[1].is_finite() && v.stick[1].abs() <= 1.1
        && v.lr.abs() == 1.0 && (0.5..=2.0).contains(&v.scale)
        && (0.95..=1.05).contains(&MotionModule::rate(boma))).then_some(v)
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

// Deliberate diagnostic only: suppress the occupied ledge search, irrespective
// of the prediction. Record what the native attack actually does instead.
pub(super) unsafe fn probe_occupied(boma: *mut BattleObjectModuleAccessor, owner: *mut BattleObjectModuleAccessor) -> bool {
    if !active_move(boma) { return false; }
    let frame = MotionModule::frame(boma);
    if !(11.0..=14.0).contains(&frame) { return false; }
    let id = (*boma).battle_object_id;
    let other = (*owner).battle_object_id;
    let damage = DamageModule::damage(owner, 0);
    {
        let Ok(mut state) = STATE.try_lock() else { return false; };
        if state.trial.map_or(false, |t| t.attacker == id && t.owner == other && (t.start_frame - frame).abs() <= 2.0) {
            return true;
        }
        state.trial = Some(Trial { attacker: id, owner: other, start_frame: frame, damage_before: damage, max_damage: damage, active: false, last_pose_frame: f32::NAN, hit: false });
    }
    let delta = target_delta(boma, owner);
    let lr = PostureModule::lr(boma);
    let status = StatusModule::status_kind(owner);
    let whole = HitModule::get_whole(owner, 0);
    let angle = WorkModule::get_float(boma, *FIGHTER_PFUSHIGISOU_STATUS_SPECIAL_HI_FLOAT_ANGLE);
    let stick = [ControlModule::get_stick_x(boma), ControlModule::get_stick_y(boma)];
    report(|| format!("TETHER_IVY probe id={id} owner={other} frame={frame:.2} delta={delta:?} lr={lr} angle={angle:.2} stick={stick:?} owner_status={status} owner_hit_status={whole} damage_before={damage:.2} forced_attack=true"));
    let _ = should_attack(boma, owner);
    true
}

unsafe fn trial_tick(state: &mut State, boma: *mut BattleObjectModuleAccessor) {
    let Some(mut trial) = state.trial else { return; };
    if trial.attacker != (*boma).battle_object_id { return; }
    let id = trial.attacker;
    let other = trial.owner;
    if sv_battle_object::is_null(other) || !sv_battle_object::is_active(other)
        || sv_battle_object::category(other) != *BATTLE_OBJECT_CATEGORY_FIGHTER {
        report(|| format!("TETHER_IVY probe_end id={id} owner={other} reason=owner_missing"));
        state.trial = None;
        return;
    }
    let owner = sv_battle_object::module_accessor(other);
    if owner.is_null() || (*owner).battle_object_id != other {
        state.trial = None;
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
        if active && trial.last_pose_frame != frame {
            trial.last_pose_frame = frame;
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
        state.trial = None;
    } else {
        state.trial = Some(trial);
    }
}

pub(super) unsafe fn tick(boma: *mut BattleObjectModuleAccessor) {
    let Ok(mut state) = STATE.try_lock() else { return; };
    trial_tick(&mut state, boma);
    if !active_move(boma) {
        state.before = None;
        return;
    }
    let frame = MotionModule::frame(boma);
    let active = (14.0..=18.0).contains(&frame)
        && (0..5).all(|id| AttackModule::is_attack(boma, id, false));
    let Some(now) = input(boma) else {
        if active && state.sample.is_none() {
            report(|| format!("TETHER_IVY calibration_skip frame={frame:.2} reason=input"));
        }
        state.before = None;
        return;
    };
    if !active {
        if (11.0..=13.5).contains(&now.frame) {
            state.before = Some(now);
        } else if now.frame > 18.0 || now.frame < 11.0 {
            state.before = None;
        }
        return;
    }
    let Some(before) = state.before.take() else {
        if state.sample.is_none() { report(|| format!("TETHER_IVY calibration_skip frame={frame:.2} reason=no_pre_pose")); }
        return;
    };
    if before.id != now.id || before.lr != now.lr || (before.scale - now.scale).abs() > 0.02
        || !(0.0..=5.0).contains(&(now.frame - before.frame))
        || (before.stick[1] - now.stick[1]).abs() > 0.20 {
        report(|| format!("TETHER_IVY calibration_skip frame={frame:.2} reason=changed_input"));
        return;
    }
    let Some(origin) = root(boma, now.lr) else {
        report(|| format!("TETHER_IVY calibration_skip frame={frame:.2} reason=axes"));
        return;
    };
    let mut centers = [[0.0; 3]; 5];
    for (i, (bone, offset, _)) in VINE.iter().enumerate() {
        let Some(center) = point(boma, Hash40::new(bone).hash, [*offset, 0.0, 0.0]) else {
            report(|| format!("TETHER_IVY calibration_skip frame={frame:.2} reason=bone bone={bone}"));
            return;
        };
        centers[i] = [(center[0] - origin[0]) * now.lr, center[1] - origin[1], center[2] - origin[2]];
        if !centers[i].iter().all(|v| v.is_finite() && v.abs() <= 80.0) { return; }
    }
    // Reject a missing/stale transform or an apparently unextended vine.
    let tip = centers[4];
    let span = (tip[0] - centers[0][0]).hypot(tip[1] - centers[0][1]);
    if tip[1] < 8.0 || span < 8.0 {
        report(|| format!("TETHER_IVY calibration_skip frame={frame:.2} reason=unextended centers={centers:?}"));
        return;
    }
    state.sample = Some(Sample { before, hit_frame: now.frame, centers });
    report(|| format!("TETHER_IVY calibrated id={} pre_frame={:.2} hit_frame={:.2} pre_angle={:.2} hit_angle={:.2} stick={:?} centers={centers:?}",
        now.id, before.frame, now.frame, before.angle, now.angle, before.stick));
}

pub(super) unsafe fn should_attack(
    boma: *mut BattleObjectModuleAccessor, owner: *mut BattleObjectModuleAccessor,
) -> bool {
    let frame = MotionModule::frame(boma);
    let id = (*boma).battle_object_id;
    let other = (*owner).battle_object_id;
    let decision = (|| -> Result<(Option<f32>, usize, f32, [f32; 3]), &'static str> {
        if !active_move(boma) { return Err("move"); }
        let now = input(boma).ok_or("input")?;
        if !(11.0..=14.0).contains(&now.frame) { return Err("timing"); }
        if StatusModule::status_kind(owner) != *FIGHTER_STATUS_KIND_CLIFF_WAIT
            || StatusModule::is_changing(owner) || StopModule::is_stop(owner)
            || HitModule::get_whole(owner, 0) != *HIT_STATUS_NORMAL { return Err("owner_status"); }

        let sample = STATE.try_lock().map_err(|_| "busy")?.sample.ok_or("calibrate")?;
        if !sample.before.matches(now) { return Err("different_input"); }
        let ticks = (sample.hit_frame - now.frame) / MotionModule::rate(boma);
        if !(0.0..=6.0).contains(&ticks) { return Err("horizon"); }

        let origin = root(boma, now.lr).ok_or("origin")?;
        let mut attacks = Vec::with_capacity(5);
        for (i, (_, _, radius)) in VINE.iter().enumerate() {
            let c = sample.centers[i];
            let factor = now.scale / sample.before.scale;
            let center = [origin[0] + c[0] * now.lr * factor, origin[1] + c[1] * factor, origin[2] + c[2] * factor];
            attacks.push(Capsule { a: center, b: center, radius: *radius * now.scale });
        }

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
        let result = prediction::score(&attacks, &hurtboxes, ticks, relative);
        Ok((result, hurtboxes.len(), ticks, relative))
    })();
    match decision {
        Ok((overlap, count, ticks, relative)) => {
            let would_attack = overlap.map_or(false, |score| score > 0.0);
            report(|| format!("TETHER_IVY prediction id={id} owner={other} frame={frame:.2} ticks={ticks:.2} speed={relative:?} hurtboxes={count} score={overlap:?} would_attack={would_attack}"));
            would_attack
        }
        Err(reason) => {
            report(|| format!("TETHER_IVY prediction id={id} owner={other} frame={frame:.2} would_attack=false reason={reason}"));
            false
        }
    }
}
