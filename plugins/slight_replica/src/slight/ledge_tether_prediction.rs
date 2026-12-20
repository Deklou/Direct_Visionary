//! Conservative overlap prediction, shared with the host tests.
#[derive(Clone, Copy, Debug)]
pub(super) struct Capsule {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

impl Capsule {
    pub fn valid(self) -> bool {
        self.radius.is_finite() && self.radius > 0.0
            && self.a.iter().chain(self.b.iter()).all(|v| v.is_finite())
    }

    fn translated(self, delta: [f32; 3]) -> Self {
        Self { a: add(self.a, delta), b: add(self.b, delta), ..self }
    }
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mul(v: [f32; 3], k: f32) -> [f32; 3] {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// Closest points on two finite segments, including zero-length (sphere) segments.
fn segment_distance(a: Capsule, b: Capsule) -> f32 {
    let d1 = sub(a.b, a.a);
    let d2 = sub(b.b, b.a);
    let r = sub(a.a, b.a);
    let aa = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    const EPS: f32 = 1.0e-6;
    let (mut s, t);
    if aa <= EPS && e <= EPS {
        return dot(r, r).sqrt();
    } else if aa <= EPS {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = dot(d1, r);
        if e <= EPS {
            t = 0.0;
            s = (-c / aa).clamp(0.0, 1.0);
        } else {
            let b = dot(d1, d2);
            let denom = aa * e - b * b;
            s = if denom > EPS * aa * e {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else { 0.0 };
            let candidate = (b * s + f) / e;
            if candidate < 0.0 {
                t = 0.0;
                s = (-c / aa).clamp(0.0, 1.0);
            } else if candidate > 1.0 {
                t = 1.0;
                s = ((b - c) / aa).clamp(0.0, 1.0);
            } else {
                t = candidate;
            }
        }
    }
    let delta = sub(add(a.a, mul(d1, s)), add(b.a, mul(d2, t)));
    dot(delta, delta).sqrt()
}

// Vanilla 13.0.5 aerial Up B, measured in the user's diagnostic sessions.
// Motion frames 14-16 correspond to active native attack IDs 0-4 in the runtime.
// Coordinates are measured world offsets for the standard-size fighter facing left;
// x is stored positive forward. The pivot per frame is fitted to angled poses.
const CENTERS: [[[f32; 3]; 5]; 3] = [
    [[5.730, 16.210, -0.289], [7.924, 22.260, 0.167], [9.830, 28.353, 0.877],
     [10.806, 35.482, 2.248], [11.322, 50.898, 6.792]],
    [[5.944, 16.217, -0.699], [8.113, 22.289, -0.521], [10.026, 28.403, 0.071],
     [12.032, 35.351, 1.341], [15.473, 50.598, 5.116]],
    [[6.023, 16.165, -0.803], [8.364, 22.177, -0.828], [10.550, 28.220, -0.833],
     [13.631, 34.846, -0.050], [20.605, 49.133, 2.365]],
];
const PIVOTS: [[f32; 2]; 3] = [[2.495, 9.855], [2.810, 10.036], [2.981, 10.046]];
const RADII: [f32; 5] = [5.0, 4.5, 4.0, 3.5, 5.5];

// Vanilla param_special_hi[0]: valid_stick_x=0.25, angle_max_z_f=35.
// The linear remapping matches the measured forward-aim poses; backward aim has
// not been validated. Avoid guessing if the stick is out of the known direction.
pub(super) fn forward_angle(stick: f32) -> Option<f32> {
    if !stick.is_finite() || !(-0.25..=1.05).contains(&stick) { return None; }
    Some(((stick - 0.25) / 0.75).clamp(0.0, 1.0) * 35.0)
}

fn pose(phase: usize, angle: f32, origin: [f32; 3], lr: f32, radius_scale: f32) -> [Capsule; 5] {
    let (sin, cos) = angle.to_radians().sin_cos();
    let pivot = PIVOTS[phase];
    let mut result = [Capsule { a: [0.0; 3], b: [0.0; 3], radius: 0.0 }; 5];
    for (i, center) in CENTERS[phase].iter().enumerate() {
        let x = center[0] - pivot[0];
        let y = center[1] - pivot[1];
        let p = [
            origin[0] + (pivot[0] + x * cos + y * sin) * lr,
            origin[1] + pivot[1] - x * sin + y * cos,
            origin[2] - center[2] * lr,
        ];
        result[i] = Capsule { a: p, b: p, radius: RADII[i] * radius_scale };
    }
    result
}

/// For a given active frame, require contact at the predicted input and at
/// both ends of a small angle uncertainty interval. No calibration at runtime.
pub(super) fn ivy_score(
    origin: [f32; 3], lr: f32, radius_scale: f32, angle: f32,
    frame: f32, rate: f32, relative: [f32; 3], hurtboxes: &[Capsule],
) -> Option<(u8, f32)> {
    if !origin.iter().all(|v| v.is_finite()) || lr.abs() != 1.0
        || !radius_scale.is_finite() || radius_scale <= 0.0
        || !angle.is_finite() || !(0.0..=35.0).contains(&angle)
        || !frame.is_finite() || !(11.0..=14.0).contains(&frame)
        || !rate.is_finite() || !(0.95..=1.05).contains(&rate) { return None; }
    let mut best: Option<(u8, f32)> = None;
    for phase in 0..CENTERS.len() {
        let active_frame = 14 + phase as u8;
        let ticks = (f32::from(active_frame) - frame) / rate;
        if !(0.0..=6.0).contains(&ticks) { continue; }
        let mut robust = f32::INFINITY;
        for aimed in [(angle - 4.0).max(0.0), angle, (angle + 4.0).min(35.0)] {
            let attacks = pose(phase, aimed, origin, lr, radius_scale);
            robust = robust.min(score(&attacks, hurtboxes, ticks, relative)?);
        }
        if best.map_or(true, |(_, previous)| robust > previous) { best = Some((active_frame, robust)); }
    }
    best
}

/// Signed overlap after the conservative margin. Positive only if both the
/// measured local pose and its extrapolation overlap a vulnerable hurtbox.
pub(super) fn score(
    attacks: &[Capsule], hurtboxes: &[Capsule], ticks: f32, relative_speed: [f32; 3],
) -> Option<f32> {
    if !ticks.is_finite() || !(0.0..=6.0).contains(&ticks)
        || !relative_speed.iter().all(|v| v.is_finite() && v.abs() <= 3.0) {
        return None;
    }
    let margin = 1.25 + 0.20 * ticks;
    let mut best: Option<f32> = None;
    for attack in attacks.iter().filter(|a| a.valid()) {
        let future = attack.translated(mul(relative_speed, ticks));
        for hurt in hurtboxes.iter().filter(|h| h.valid()) {
            let overlap = attack.radius + hurt.radius
                - segment_distance(*attack, *hurt).max(segment_distance(future, *hurt))
                - margin;
            if overlap.is_finite() && best.map_or(true, |v| overlap > v) {
                best = Some(overlap);
            }
        }
    }
    best
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Move {
    Vine,
    Hook,
    Arm,
}

// PL1_Have in the supplied c00 special_air_hi animation. The alternate
// animation is about 2.87 units lower. Use the center of the fist only.
const ARM: [(f32, f32); 9] = [
    (3.30, 19.15), (4.87, 25.03), (6.37, 31.27),
    (7.87, 37.50), (9.38, 43.74), (10.88, 49.97),
    (11.80, 54.33), (12.31, 56.34), (12.48, 56.81),
];

#[derive(Clone, Copy)]
pub(super) struct AirPhysics {
    pub gravity: f32,
    pub fall_speed: f32,
    pub brake: f32,
}

pub(super) const VANILLA_HOOK: AirPhysics = AirPhysics {
    gravity: 0.127, fall_speed: 1.63, brake: 0.01,
};

pub(super) fn protected_ally(team_battle: bool, team_attack: bool, attacker: i32, owner: i32) -> bool {
    team_battle && !team_attack && (attacker < 0 || owner < 0 || attacker == owner)
}

// Air-stop parameters for the standard aerial startup. The later control
// phase can change horizontal drift, so check both drift estimates below.
const VANILLA_ARM: AirPhysics = AirPhysics {
    gravity: 0.11, fall_speed: 1.52, brake: 0.015,
};

fn air_displacement(mut speed: [f32; 3], ticks: f32, physics: AirPhysics) -> [f32; 3] {
    let mut displacement = [0.0; 3];
    let mut remaining = ticks;
    while remaining > 0.0 {
        let dt = remaining.min(1.0);
        speed[0] = speed[0].signum() * (speed[0].abs() - physics.brake * dt).max(0.0);
        // Keep a faster initial fall from being artificially slowed.
        let fall_limit = (-physics.fall_speed).min(speed[1]);
        speed[1] = (speed[1] - physics.gravity * dt).max(fall_limit);
        displacement = add(displacement, mul(speed, dt));
        remaining -= dt;
    }
    displacement
}

// Two possible positions of the same attack on one frame. A single
// convex hurtbox covering both also covers every position between them.
// Different hurtboxes can cover the interval if their spare depths add
// up to more than the separation: translating by d costs at most d depth.
fn contact_depth(attack: Capsule, alternate: Option<Capsule>, hurtboxes: &[Capsule]) -> f32 {
    let mut same = f32::NEG_INFINITY;
    let mut left = f32::NEG_INFINITY;
    let mut right = f32::NEG_INFINITY;
    for &hurt in hurtboxes.iter().filter(|h| h.valid()) {
        let reach = attack.radius + hurt.radius;
        let a = reach - segment_distance(attack, hurt);
        let b = alternate.map_or(a, |other| reach - segment_distance(other, hurt));
        if !a.is_finite() || !b.is_finite() { continue; }
        same = same.max(a.min(b));
        left = left.max(a);
        right = right.max(b);
    }
    let Some(other) = alternate else { return same; };
    let delta = sub(other.a, attack.a);
    let shared = (left + right - dot(delta, delta).sqrt()) * 0.5;
    same.max(shared.min(left).min(right))
}

fn hook_score(
    origin: [f32; 3], lr: f32, frame: f32, rate: f32,
    relative: [f32; 3], hurtboxes: &[Capsule], physics: AirPhysics,
) -> Option<(u8, f32)> {
    if !(10.0..=15.0).contains(&frame)
        || ![physics.gravity, physics.fall_speed, physics.brake].iter().all(|v| v.is_finite() && *v >= 0.0)
    { return None; }
    let pos = |x: f32, y: f32, z: f32| add(origin, [x * lr, y, z * lr]);
    let mut best: Option<(u8, f32)> = None;
    let mut check = |when: u8, attack: Capsule, alternate: Option<Capsule>| {
        let ticks = (f32::from(when) - frame) / rate;
        if !(0.0..=13.0).contains(&ticks) { return; }
        let displacement = air_displacement(relative, ticks, physics);
        let future = attack.translated(displacement);
        let other = alternate.map(|a| a.translated(displacement));
        // Fewer samples and more variation near full extension.
        let margin = if when <= 20 { 0.20 + 0.05 * ticks } else { 0.45 + 0.07 * ticks };
        let value = contact_depth(future, other, hurtboxes) - margin;
        if value.is_finite() && best.map_or(true, |(_, v)| value > v) {
            best = Some((when, value));
        }
    };
    // Only the initial frame has a shaft. Later samples are discrete spheres.
    check(19, Capsule { a: pos(3.2, 22.0, 0.0), b: pos(10.6, 38.0, 0.0), radius: 2.7 }, None);
    let tip = |x, y, z| {
        let p = pos(x, y, z);
        Capsule { a: p, b: p, radius: 2.7 }
    };
    check(19, tip(10.715, 38.317, 0.141), None);
    check(20, tip(16.834, 51.738, -0.128), None);
    // Cover both observed F21 positions without connecting different frames.
    check(21, tip(24.890, 68.960, -0.166), Some(tip(26.713, 72.846, -0.167)));
    check(22, tip(26.737, 72.969, -0.147), None);
    best
}

pub(super) fn fixed_score(
    kind: Move, origin: [f32; 3], lr: f32, frame: f32, rate: f32,
    relative: [f32; 3], hurtboxes: &[Capsule], dragon: bool, physics: AirPhysics,
) -> Option<(u8, f32)> {
    if !origin.iter().all(|v| v.is_finite()) || lr.abs() != 1.0
        || !(0.95..=1.05).contains(&rate)
        || !relative.iter().all(|v| v.is_finite() && v.abs() <= 3.0)
    { return None; }
    if kind == Move::Hook {
        return hook_score(origin, lr, frame, rate, relative, hurtboxes, physics);
    }
    if kind != Move::Arm || !(3.0..=10.0).contains(&frame) { return None; }
    let radius = if dragon { 5.5 } else { 4.5 };
    let mut best: Option<(u8, f32)> = None;
    for (i, &(x, y)) in ARM.iter().enumerate() {
        let when = 12 + i as u8;
        let ticks = (f32::from(when) - frame) / rate;
        if !(0.0..=17.0).contains(&ticks) { continue; }
        let delta = air_displacement(relative, ticks, VANILLA_ARM);
        let p = add(add(origin, [x * lr, y, 0.0]), delta);
        let fist = Capsule { a: p, b: p, radius };
        // Require contact with braking and with continued horizontal drift.
        // Both predict the vertical arc from the fighter's current velocity.
        let drift = fist.translated([relative[0] * ticks - delta[0], 0.0, 0.0]);
        let margin = 0.50 + 0.045 * ticks;
        let value = contact_depth(fist, Some(drift), hurtboxes) - margin;
        if value.is_finite() && best.map_or(true, |(_, v)| value > v) {
            best = Some((when, value));
        }
    }
    best
}

#[cfg(test)]
fn predict(attacks: &[Capsule], hurtboxes: &[Capsule], ticks: f32, relative_speed: [f32; 3]) -> Option<f32> {
    score(attacks, hurtboxes, ticks, relative_speed).filter(|v| *v > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere(p: [f32; 3], radius: f32) -> Capsule {
        Capsule { a: p, b: p, radius }
    }

    #[test]
    fn segment_intersections_and_spheres() {
        let horizontal = Capsule { a: [-4.0, 0.0, 0.0], b: [4.0, 0.0, 0.0], radius: 1.0 };
        let vertical = Capsule { a: [0.0, -4.0, 0.0], b: [0.0, 4.0, 0.0], radius: 1.0 };
        assert_eq!(segment_distance(horizontal, vertical), 0.0);
        assert_eq!(segment_distance(horizontal, sphere([0.0, 3.0, 0.0], 1.0)), 3.0);
        assert_eq!(segment_distance(horizontal, horizontal.translated([0.0, 2.0, 0.0])), 2.0);
        assert_eq!(segment_distance(sphere([0.0; 3], 1.0), sphere([0.0, 0.0, 4.0], 1.0)), 4.0);
    }

    #[test]
    fn forward_angle_matches_observed_aim() {
        assert_eq!(forward_angle(0.0), Some(0.0));
        assert_eq!(forward_angle(0.25), Some(0.0));
        assert!((forward_angle(2.0 / 3.0).unwrap() - 19.4444).abs() < 0.01);
        assert_eq!(forward_angle(1.0), Some(35.0));
        assert_eq!(forward_angle(-0.5), None);
        let neutral = pose(0, 0.0, [0.0; 3], -1.0, 1.0);
        let angled = pose(0, forward_angle(2.0 / 3.0).unwrap(), [0.0; 3], -1.0, 1.0);
        assert!((neutral[0].a[0] + 5.73).abs() < 0.01);
        // Observed first sphere in diag(5), forward stick 0.667.
        assert!((angled[0].a[0] + 7.748).abs() < 0.3);
        assert!((angled[0].a[1] - 14.676).abs() < 0.3);
        let mirror = pose(0, 0.0, [0.0; 3], 1.0, 1.0);
        assert_eq!(mirror[0].a, [-neutral[0].a[0], neutral[0].a[1], -neutral[0].a[2]]);
    }

    #[test]
    fn ivy_measured_pose_and_far_ledge() {
        let hit = sphere([-6.0, 16.0, 0.0], 3.0);
        let far = sphere([-46.0, 16.0, 0.0], 3.0);
        assert!(ivy_score([0.0; 3], -1.0, 1.0, 0.0, 12.0, 1.0, [0.0; 3], &[hit]).unwrap().1 > 0.0);
        assert!(ivy_score([0.0; 3], -1.0, 1.0, 0.0, 12.0, 1.0, [0.0; 3], &[far]).unwrap().1 < 0.0);
        assert!(ivy_score([0.0; 3], -1.0, 1.0, 0.0, 12.0, 2.0, [0.0; 3], &[hit]).is_none());
    }

    #[test]
    fn measured_pose_in_range_and_outside() {
        let attack = sphere([20.0, 30.0, 0.0], 5.0);
        assert!(predict(&[attack], &[sphere([20.0, 30.0, 0.0], 2.0)], 2.0, [0.0; 3]).is_some());
        let far = sphere([-20.0, 30.0, 0.0], 2.0);
        assert!(predict(&[attack], &[far], 2.0, [0.0; 3]).is_none());
        assert!(score(&[attack], &[far], 2.0, [0.0; 3]).unwrap() < 0.0);
        assert!(predict(&[attack], &[sphere([20.0, 45.0, 0.0], 2.0)], 2.0, [0.0; 3]).is_none());
        assert!(predict(&[attack], &[sphere([20.0, 30.0, 15.0], 2.0)], 2.0, [0.0; 3]).is_none());
    }

    #[test]
    fn fall_and_grazing_contact_keep_lasso() {
        let attack = sphere([20.0, 30.0, 0.0], 5.0);
        let target = sphere([20.0, 30.0, 0.0], 2.0);
        assert!(predict(&[attack], &[target], 2.0, [0.0, -3.0, 0.0]).is_none());
        assert!(predict(&[attack], &[sphere([26.0, 30.0, 0.0], 2.0)], 2.0, [0.0; 3]).is_none());
        assert!(predict(&[attack], &[target], 7.0, [0.0; 3]).is_none());
        assert!(predict(&[attack], &[target], 2.0, [f32::NAN, 0.0, 0.0]).is_none());
        assert!(predict(&[], &[target], 2.0, [0.0; 3]).is_none());
    }

    #[test]
    fn fixed_tethers_check_both_facings_and_reject_far_targets() {
        for (kind, frame, x, y) in [(Move::Hook, 11.0, 6.9, 30.0), (Move::Arm, 6.0, 9.38, 43.74)] {
            for lr in [-1.0, 1.0] {
                let run = |x, v| fixed_score(kind, [5.0, -4.0, 0.0], lr, frame, 1.0, v,
                    &[sphere([5.0 + lr * x, y - 4.0, 0.0], 3.0)], false, VANILLA_HOOK).unwrap().1;
                assert!(run(x, [0.0; 3]) > 0.0);
                assert!(run(44.0, [0.0; 3]) < 0.0);
                assert!(run(-x, [0.0; 3]) < 0.0);
                assert!(run(x, [2.0, 0.0, 0.0]) < 0.0);
            }
        }
    }

    #[test]
    fn fixed_tethers_guard_timing_and_motion() {
        let test = |kind, frame, rate, speed| fixed_score(kind, [0.0; 3], 1.0, frame,
            rate, [speed, 0.0, 0.0], &[sphere([16.834, 51.738 - 4.572, 0.0], 3.0)], false, VANILLA_HOOK);
        assert!(test(Move::Hook, 12.0, 1.0, 0.0).unwrap().1 > 0.0);
        assert!(test(Move::Hook, 18.0, 1.0, 0.0).is_none());
        assert!(test(Move::Arm, 6.0, 2.0, 0.0).is_none());
        assert!(test(Move::Arm, 6.0, 1.0, f32::NAN).is_none());
        assert!(test(Move::Vine, 12.0, 1.0, 0.0).is_none());
    }

    #[test]
    fn adjacent_hurtboxes_can_cover_both_positions() {
        let a = sphere([0.0; 3], 1.0);
        let b = sphere([4.0, 0.0, 0.0], 1.0);
        let first = sphere(a.a, 1.5);
        let second = sphere(b.a, 1.5);
        assert!(contact_depth(a, Some(b), &[first]) < 0.0);
        assert!(contact_depth(a, Some(b), &[second]) < 0.0);
        assert_eq!(contact_depth(a, Some(b), &[first, second]), 0.5);
        assert_eq!(contact_depth(b, Some(a), &[second, first]), 0.5);
        let shaft = Capsule { a: a.a, b: b.a, radius: 1.5 };
        assert_eq!(contact_depth(a, Some(b), &[shaft]), 2.5);
    }

    #[test]
    fn a_gap_or_only_one_contact_keeps_the_lasso() {
        let a = sphere([0.0; 3], 1.0);
        let b = sphere([4.0, 0.0, 0.0], 1.0);
        let first = sphere(a.a, 0.75);
        let second = sphere(b.a, 0.75);
        assert!(contact_depth(a, Some(b), &[first, second]) < 0.0);
        assert_eq!(contact_depth(a, Some(b), &[a, b]), 0.0);
        assert!(contact_depth(a, Some(b), &[sphere(a.a, 2.9)]) < 0.0);
        assert!(contact_depth(a, Some(b), &[]) < 0.0);
    }

    #[test]
    fn arm_rejects_an_uncovered_drift_even_with_a_second_hurtbox() {
        // F12 at startup frame 6: the two predictions are 0.315 apart.
        let run = |targets: &[Capsule]| fixed_score(Move::Arm, [0.0; 3], 1.0, 6.0, 1.0,
            [0.8, 0.74, 0.0], targets, false, VANILLA_HOOK).unwrap().1;
        let left = sphere([3.285, 21.28, 0.0], 1.0);
        let right = sphere([12.60, 21.28, 0.0], 1.0);
        assert!(run(&[left]) < 0.0);
        assert!(run(&[right]) < 0.0);
        assert!(run(&[left, right]) > 0.0);
        assert!(run(&[sphere([3.105, 21.28, 0.0], 1.0), right]) < 0.0);
    }

    #[test]
    fn arm_tracks_motion_in_both_directions() {
        for lr in [-1.0, 1.0] {
            let target = sphere([15.555 * lr, 45.09, 0.0], 1.0);
            let run = |vx, vy| fixed_score(Move::Arm, [0.0; 3], lr, 6.0, 1.0,
                [vx, vy, 0.0], &[target], false, VANILLA_HOOK).unwrap();
            let hit = run(0.7 * lr, 0.74);
            assert_eq!(hit.0, 16);
            assert!(hit.1 > 0.0);
            assert!(run(-0.7 * lr, 0.74).1 < 0.0);
            assert!(run(0.7 * lr, -1.52).1 < 0.0);
        }
    }

    #[test]
    fn arm_requires_contact_even_with_braking() {
        let run = |x| fixed_score(Move::Arm, [0.0; 3], 1.0, 6.0, 1.0,
            [0.8, 0.74, 0.0], &[sphere([x, 55.62, 0.0], 1.0)], false, VANILLA_HOOK).unwrap().1;
        assert!(run(23.68) > 0.0);
        assert!(run(26.0) > 0.0);
        assert!(run(26.5) < 0.0);
    }

    #[test]
    fn joker_early_contact_still_rejects_grazes() {
        let run = |gap: f32| fixed_score(Move::Hook, [0.0; 3], 1.0, 11.0, 1.0,
            [0.0; 3], &[sphere([3.2, 17.428 - gap, 0.0], 2.0)], false, VANILLA_HOOK).unwrap().1;
        assert!(run(3.6) > 0.0);
        assert!(run(3.8) > 0.0);
        assert!(run(4.2) < 0.0);
    }

    #[test]
    fn joker_late_extension_checks_discrete_tips_on_both_sides() {
        for lr in [-1.0, 1.0] {
            let run = |x, y, radius| fixed_score(Move::Hook, [0.0; 3], lr, 11.0, 1.0,
                [0.0, 1.4, 0.0], &[sphere([lr * x, y, -0.16 * lr], radius)], false, VANILLA_HOOK).unwrap();
            let both = run(25.8, 77.918, 2.0);
            assert_eq!(both.0, 21);
            assert!(both.1 > 0.0);
            let extended = run(26.737, 79.987, 1.0);
            assert_eq!(extended.0, 22);
            assert!(extended.1 > 0.0);
            assert!(run(24.89, 75.975, 1.0).1 < 0.0);
            assert!(run(21.0, 67.0, 1.0).1 < 0.0);
        }
    }

    #[test]
    fn dragon_changes_radius_only() {
        let arm = |dragon| fixed_score(Move::Arm, [0.0; 3], 1.0, 6.0, 1.0,
            [0.0; 3], &[sphere([9.38, 43.74, 0.0], 3.0)], dragon, VANILLA_HOOK).unwrap();
        assert_eq!(arm(false).0, arm(true).0);
        assert!((arm(true).1 - arm(false).1 - 1.0).abs() < 0.001);
    }

    #[test]
    fn joker_motion_matches_measured_air_stop() {
        let initial = [-0.7808336, 0.903, 0.0];
        let d8 = air_displacement(initial, 8.0, VANILLA_HOOK);
        let d9 = air_displacement(initial, 9.0, VANILLA_HOOK);
        // Observed root change between runtime frames 19 and 20.
        assert!(((d9[0] - d8[0]) + 0.69091).abs() < 0.001);
        assert!(((d9[1] - d8[1]) + 0.24003).abs() < 0.001);
        assert!((d8[1] - 2.652).abs() < 0.001);
        let falling = air_displacement([0.0, -1.63, 0.0], 8.0, VANILLA_HOOK);
        assert!((falling[1] + 13.04).abs() < 0.001);
    }

    #[test]
    fn joker_can_hit_only_after_moving() {
        for lr in [-1.0, 1.0] {
            let speed = [0.9 * lr, 0.903, 0.0];
            let d = air_displacement(speed, 9.0, VANILLA_HOOK);
            let p = [16.834 * lr + d[0], 51.738 + d[1], -0.128 * lr];
            let hurt = sphere(p, 2.0);
            let score = fixed_score(Move::Hook, [0.0; 3], lr, 11.0, 1.0, speed, &[hurt], false, VANILLA_HOOK).unwrap();
            assert_eq!(score.0, 20);
            assert!(score.1 > 0.0);
            assert!(fixed_score(Move::Hook, [0.0; 3], lr, 11.0, 1.0, [-0.9 * lr, 0.903, 0.0], &[hurt], false, VANILLA_HOOK).unwrap().1 < 0.0);
        }
    }

    #[test]
    fn modified_air_traits_change_only_the_projected_motion() {
        let custom = AirPhysics { gravity: 0.25, fall_speed: 0.5, brake: 0.125 };
        assert_eq!(air_displacement([0.25, 0.0, 0.0], 3.0, custom), [0.125, -1.25, 0.0]);
        let invalid = AirPhysics { gravity: f32::NAN, ..custom };
        assert!(fixed_score(Move::Hook, [0.0; 3], 1.0, 11.0, 1.0, [0.0; 3],
            &[sphere([6.9, 30.0, 0.0], 3.0)], false, invalid).is_none());
    }

    #[test]
    fn only_protected_allies_or_unknown_teams_keep_the_lasso() {
        assert!(!protected_ally(false, false, 0, 0));
        assert!(!protected_ally(true, false, 0, 1));
        assert!(protected_ally(true, false, 1, 1));
        assert!(!protected_ally(true, true, 1, 1));
        assert!(protected_ally(true, false, -1, 0));
    }
}
