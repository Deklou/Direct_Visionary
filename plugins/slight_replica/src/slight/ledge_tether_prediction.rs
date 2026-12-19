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

#[derive(Clone, Copy, Debug)]
pub(super) struct Phase {
    pub first: u8,
    pub last: u8,
    pub volume: Capsule,
}

const fn whip(first: u8, last: u8, y: f32, from: f32, to: f32, radius: f32) -> Phase {
    Phase { first, last, volume: Capsule { a: [0.0, y, from], b: [0.0, y, to], radius } }
}

// Motion frames, not game ticks. Source: SpecialAirS (vanilla ACMD reference).
// At 31-32 both finishers cover the central sphere of the held variant;
// later branch-dependent hitboxes are intentionally excluded from the prototype.
pub(super) const ZSS_PHASES: [Phase; 6] = [
    whip(22, 25, 8.0, 9.0, 9.0, 3.0),
    whip(22, 23, 8.0, 17.0, 19.0, 3.5),
    whip(24, 25, 8.0, 17.0, 25.0, 3.5),
    whip(26, 27, 8.0, 25.0, 28.0, 3.7),
    whip(28, 29, 8.0, 28.0, 30.0, 4.0),
    whip(31, 32, 8.0, 36.0, 36.0, 5.0),
];

#[derive(Clone, Copy, Debug)]
pub(super) struct Prediction {
    pub frame: u8,
    pub overlap: f32,
}

/// Positive only when both the stationary and extrapolated poses overlap with margin.
/// Holding the ledge is safer than betting on an uncertain future collision.
pub(super) fn predict(
    phases: &[Phase], hurtboxes: &[Capsule], motion_frame: f32, rate: f32,
    relative_speed: [f32; 3],
) -> Option<Prediction> {
    if !motion_frame.is_finite() || !(19.0..=21.5).contains(&motion_frame)
        || !rate.is_finite() || !(0.95..=1.05).contains(&rate)
        || !relative_speed.iter().all(|v| v.is_finite() && v.abs() <= 3.0) {
        return None;
    }
    let mut best: Option<Prediction> = None;
    for phase in phases.iter().filter(|p| p.volume.valid()) {
        for frame in phase.first..=phase.last {
            let ticks = (f32::from(frame) - motion_frame) / rate;
            if !(0.0..=12.0).contains(&ticks) { continue; }
            let future = phase.volume.translated(mul(relative_speed, ticks));
            // Experimental safety margin, increasing with time to contact.
            let margin = 0.75 + 0.15 * ticks;
            for hurt in hurtboxes.iter().filter(|h| h.valid()) {
                let radii = phase.volume.radius + hurt.radius;
                let overlap = radii - segment_distance(phase.volume, *hurt)
                    .max(segment_distance(future, *hurt)) - margin;
                if overlap > 0.0 && best.map_or(true, |p| overlap > p.overlap) {
                    best = Some(Prediction { frame, overlap });
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere(p: [f32; 3], radius: f32) -> Capsule {
        Capsule { a: p, b: p, radius }
    }

    fn hit(target: Capsule, velocity: [f32; 3]) -> Option<Prediction> {
        predict(&ZSS_PHASES, &[target], 20.0, 1.0, velocity)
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
    fn targets_in_range_and_outside() {
        assert_eq!(hit(sphere([0.0, 8.0, 18.0], 3.0), [0.0; 3]).unwrap().frame, 22);
        assert!(hit(sphere([0.0, 8.0, -18.0], 3.0), [0.0; 3]).is_none());
        assert!(hit(sphere([0.0, 8.0, 60.0], 3.0), [0.0; 3]).is_none());
        assert!(hit(sphere([0.0, 40.0, 18.0], 3.0), [0.0; 3]).is_none());
        assert!(hit(sphere([20.0, 8.0, 18.0], 3.0), [0.0; 3]).is_none());
    }

    #[test]
    fn finishers_common_volume_is_used_but_branch_only_range_is_not() {
        let p = hit(sphere([0.0, 8.0, 36.0], 1.0), [0.0; 3]).unwrap();
        assert_eq!(p.frame, 31);
        assert!(hit(sphere([0.0, 8.0, 44.0], 1.0), [0.0; 3]).is_none());
    }

    #[test]
    fn margin_and_movement_are_conservative() {
        assert!(hit(sphere([0.0, 8.0, 18.0], 1.0), [0.0, -3.0, 0.0]).is_none());
        assert!(hit(sphere([0.0, 13.0, 18.0], 1.0), [0.0; 3]).is_none());
        assert!(hit(sphere([0.0, 8.0, 18.0], 3.0), [f32::NAN, 0.0, 0.0]).is_none());
        assert!(predict(&ZSS_PHASES, &[], 20.0, 1.0, [0.0; 3]).is_none());
        assert!(predict(&ZSS_PHASES, &[sphere([0.0, 8.0, 18.0], 3.0)], 20.0, 2.0, [0.0; 3]).is_none());
    }

    #[test]
    fn reflected_world_geometry_has_the_same_result() {
        let reflect = |p: [f32; 3]| [p[0], p[1], -p[2]];
        let phases: Vec<_> = ZSS_PHASES.iter().map(|p| Phase {
            volume: Capsule { a: reflect(p.volume.a), b: reflect(p.volume.b), ..p.volume }, ..*p
        }).collect();
        let target = sphere([0.0, 8.0, -18.0], 3.0);
        assert_eq!(predict(&phases, &[target], 20.0, 1.0, [0.0; 3]).unwrap().frame, 22);
    }
}
