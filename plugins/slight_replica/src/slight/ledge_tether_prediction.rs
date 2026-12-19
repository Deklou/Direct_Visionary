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
}
