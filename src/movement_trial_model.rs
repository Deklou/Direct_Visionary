// Shared validation and frame-crossing logic for the live velocity trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Operation {
    Add,
    MultiplyEnergies,
    Clear,
    SetGravityY,
    SetControlX,
    AddControlX,
    AddGravityY,
    None,
}

impl Operation {
    pub fn code(self) -> i64 {
        match self {
            Self::Add => 0,
            Self::MultiplyEnergies => 6,
            Self::Clear => 2,
            Self::SetGravityY => 4,
            Self::SetControlX => 5,
            Self::AddControlX => 9,
            Self::AddGravityY => 10,
            Self::None => 8,
        }
    }

    pub fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Add),
            6 => Some(Self::MultiplyEnergies),
            2 => Some(Self::Clear),
            4 => Some(Self::SetGravityY),
            5 => Some(Self::SetControlX),
            9 => Some(Self::AddControlX),
            10 => Some(Self::AddGravityY),
            8 => Some(Self::None),
            _ => None,
        }
    }

    pub fn valid_values(self, x: f32, y: f32) -> bool {
        let limit = if self == Self::MultiplyEnergies { 3.0 } else { 5.0 };
        if !x.is_finite() || !y.is_finite() || x.abs() > limit || y.abs() > limit {
            return false;
        }
        match self {
            Self::SetControlX | Self::AddControlX => y == 0.0,
            Self::SetGravityY | Self::AddGravityY => x == 0.0,
            Self::Clear | Self::None => x == 0.0 && y == 0.0,
            _ => true,
        }
    }
}

// The verified owner and selected motion hash determine the live target.
pub fn valid_motion(motion: u64) -> bool {
    motion != 0 && motion <= 0xff_ffff_ffff
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Direction { World, Facing }

pub fn effective_x(operation: Operation, direction: Direction, x: f32, lr: f32) -> Option<f32> {
    if direction == Direction::Facing && matches!(operation, Operation::Add | Operation::SetControlX | Operation::AddControlX) {
        if lr != 1.0 && lr != -1.0 { return None; }
        Some(x * lr)
    } else { Some(x) }
}

// KineticModule::add_speed consumes a facing-relative X in the observed
// fighter paths. Direct CONTROL setters consume world-space X.
pub fn native_add_x(direction: Direction, x: f32, lr: f32) -> Option<f32> {
    if lr != 1.0 && lr != -1.0 { return None; }
    Some(if direction == Direction::World { x * lr } else { x })
}

pub const MAX_EVENTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Point {
    pub frame: u32,
    pub operation: Operation,
    pub x: f32,
    pub y: f32,
    pub direction: Direction,
    pub stall: bool,
    pub stall_start: u32,
    pub stall_end: u32,
    #[serde(default)]
    pub gravity_percent: u32,
    #[serde(default)]
    pub initial_y: f32,
    #[serde(default)]
    pub once_per_airtime: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall_speed_cap: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizontal_brake: Option<f32>,
    #[serde(default)]
    pub keep_initial_y: bool,
}

impl Default for Point {
    fn default() -> Self {
        Self { frame: 10, operation: Operation::Add, x: 0.0, y: 2.0, direction: Direction::World, stall: false, stall_start: 5, stall_end: 14,
            gravity_percent: 0, initial_y: 0.0, once_per_airtime: false, fall_speed_cap: None, horizontal_brake: None, keep_initial_y: false }
    }
}

impl Point {
    pub fn valid(self) -> bool {
        (2..=10000).contains(&self.frame) && self.operation.valid_values(self.x, self.y)
            && self.gravity_percent <= 100
            && self.initial_y.is_finite() && self.initial_y.abs() <= 5.0
            && self.fall_speed_cap.is_none_or(|cap| self.stall && valid_fall_cap(cap))
            && self.horizontal_brake.is_none_or(|brake| self.stall && valid_horizontal_brake(brake))
            && (!self.keep_initial_y || self.stall)
            && if self.stall {
                (2..=9999).contains(&self.stall_start)
                    && self.stall_end >= self.stall_start && self.stall_end <= 9999
                    && self.stall_end - self.stall_start < 60
            } else { self.operation != Operation::None }
    }
}

pub fn valid_points(points: &[Point]) -> bool {
    !points.is_empty() && points.len() <= MAX_EVENTS
        && points.iter().all(|p| p.valid())
        && points.iter().enumerate().all(|(i, a)| !a.stall ||
            !points[i + 1..].iter().any(|b| b.stall
                && a.stall_start <= b.stall_end && b.stall_start <= a.stall_end))
}

impl Point {
    pub fn affects_vertical(self) -> bool {
        matches!(self.operation, Operation::SetGravityY | Operation::AddGravityY | Operation::MultiplyEnergies | Operation::Clear)
            || self.operation == Operation::Add && self.y != 0.0
    }

    pub fn same_stall(self, other: Self) -> bool {
        self.stall && other.stall && self.stall_start == other.stall_start
            && self.stall_end == other.stall_end && self.gravity_percent == other.gravity_percent
            && self.initial_y == other.initial_y && self.keep_initial_y == other.keep_initial_y
            && self.once_per_airtime == other.once_per_airtime && self.fall_speed_cap == other.fall_speed_cap
            && self.horizontal_brake == other.horizontal_brake
    }

    pub fn can_suspend(self, points: &[Point]) -> bool {
        self.stall && self.gravity_percent == 0 && self.initial_y == 0.0 && !self.keep_initial_y && self.fall_speed_cap.is_none()
            && !points.iter().any(|p| p.affects_vertical()
                && (self.stall_start..=self.stall_end).contains(&p.frame))
    }
}

pub fn valid_horizontal_brake(brake: f32) -> bool {
    brake.is_finite() && (0.0..=1.0).contains(&brake)
}

// First supported context: common aerial attacks with active CONTROL.
pub fn horizontal_brake_supported(motion: u64) -> bool {
    matches!(motion, 0xc3a4e2597 | 0xc3495ada5 | 0xc33f869bc | 0xdde67d935 | 0xd40042152)
}

pub fn valid_fall_cap(cap: f32) -> bool {
    cap.is_finite() && (0.05..=5.0).contains(&cap)
}

// Cape statuses rewrite gravity settings; their custom cap needs a verified getter route.
pub fn fall_cap_supported(kind: i32, motion: u64) -> bool {
    !(matches!(kind, 0 | 18) && motion == 0xd2b3a620b)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallSpeeds {
    pub stable: f32,
    pub limit: f32,
}

impl FallSpeeds {
    pub fn capped(self, cap: f32) -> Option<Self> {
        (valid_fall_cap(cap) && self.stable.is_finite() && self.limit.is_finite()
            && self.stable > 0.0 && self.limit > 0.0).then_some(Self {
            stable: self.stable.min(cap), limit: self.limit.min(cap),
        })
    }

    pub fn matches(self, other: Self) -> bool {
        self.stable.to_bits() == other.stable.to_bits() && self.limit.to_bits() == other.limit.to_bits()
    }
}

// Clamp only the downward result of an active, explicitly capped fast fall.
pub fn fast_fall_cap_value(speed: f32, limit: f32, frame: f32,
    start: f32, end: u32) -> Option<f32> {
    (speed.is_finite() && limit.is_finite() && limit > 0.0
        && frame.is_finite() && frame >= start && frame <= end as f32
        && speed < -limit).then_some(-limit)
}

// The cape reads its positive gravity parameter again before integration.
// An active event may only replace the baseline it owns, through its last tick.
pub fn gravity_getter_value(base: f32, original: f32, applied: f32, frame: f32,
    start: f32, end: u32) -> Option<f32> {
    (original.is_finite() && original < 0.0 && applied.is_finite()
        && applied >= original && applied <= 0.0
        && frame.is_finite() && frame >= start && frame <= end as f32
        && base.to_bits() == (-original).to_bits()).then_some(-applied)
}

#[derive(Default)]
pub struct Crossing {
    previous: Option<f32>,
    fired: bool,
}

impl Crossing {
    pub fn observe(&mut self, frame: f32, threshold: Option<f32>, stopped: bool) -> bool {
        if stopped || !frame.is_finite() || frame < 0.0 {
            return false;
        }
        let previous = self.previous.replace(frame);
        if self.fired {
            return false;
        }
        if let (Some(previous), Some(threshold)) = (previous, threshold) {
            if previous < threshold && frame >= threshold {
                self.fired = true;
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action { Gravity, Impulse }

pub struct Schedule {
    crossings: Vec<(Crossing, Crossing)>,
}

impl Schedule {
    pub fn new(len: usize) -> Self {
        Self { crossings: (0..len).map(|_| (Crossing::default(), Crossing::default())).collect() }
    }

    // Carry only existing actions into a running motion. A changed or newly
    // inserted impulse must wait for the next visit. Match duplicates once.
    pub fn reconcile(&mut self, old: &[Point], new: &[Point]) {
        let mut used = vec![false; old.len()];
        let muted = || Crossing { previous: None, fired: true };
        let mut next = Vec::with_capacity(new.len());
        for point in new {
            let impulse = old.iter().enumerate().position(|(i, p)| !used[i]
                && p.frame == point.frame && p.operation == point.operation
                && p.x == point.x && p.y == point.y && p.direction == point.direction);
            let gravity = old.iter().position(|p| p.same_stall(*point));
            let x = impulse.map(|i| {
                used[i] = true;
                std::mem::take(&mut self.crossings[i].0)
            }).unwrap_or_else(muted);
            let y = gravity.map(|i| std::mem::take(&mut self.crossings[i].1)).unwrap_or_else(muted);
            next.push((x, y));
        }
        self.crossings = next;
    }

    pub fn observe(&mut self, points: &[Point], frame: f32, airborne: bool) -> Vec<(u32, Action, usize)> {
        let mut due = Vec::new();
        for (i, (point, (impulse, gravity))) in points.iter().zip(self.crossings.iter_mut()).enumerate() {
            if point.stall && gravity.observe(frame, Some((point.stall_start - 1) as f32), false)
                && airborne && frame < point.stall_end as f32 {
                due.push((point.stall_start, Action::Gravity, i));
            }
            if impulse.observe(frame, Some((point.frame - 1) as f32), false)
                && point.operation != Operation::None {
                due.push((point.frame, Action::Impulse, i));
            }
        }
        // When retiming crosses several thresholds, use chronological order,
        // starting gravity before same-frame impulses and preserving list order.
        due.sort_unstable();
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_fall_cap_is_downward_and_scoped() {
        assert_eq!(fast_fall_cap_value(-2.4, 0.2, 4.0, 4.0, 14), Some(-0.2));
        assert_eq!(fast_fall_cap_value(-2.4, 0.2, 14.0, 4.0, 14), Some(-0.2));
        assert_eq!(fast_fall_cap_value(-2.4, 0.2, 3.9, 4.0, 14), None);
        assert_eq!(fast_fall_cap_value(-2.4, 0.2, 14.1, 4.0, 14), None);
        for y in [-0.2, -0.1, 0.0, 2.0, f32::NAN] {
            assert_eq!(fast_fall_cap_value(y, 0.2, 8.0, 4.0, 14), None);
        }
        assert_eq!(fast_fall_cap_value(-2.4, 2.0, 8.0, 4.0, 14), Some(-2.0));
        assert_eq!(fast_fall_cap_value(-2.4, 0.0, 8.0, 4.0, 14), None);
        assert_eq!(fast_fall_cap_value(-2.4, f32::NAN, 8.0, 4.0, 14), None);
    }

    #[test]
    fn targeted_impulses_and_keep_y() {
        for op in [Operation::AddControlX, Operation::AddGravityY] {
            assert_eq!(Operation::from_code(op.code()), Some(op));
        }
        assert!(Operation::AddControlX.valid_values(1.0, 0.0));
        assert!(!Operation::AddControlX.valid_values(1.0, 1.0));
        assert!(Operation::AddGravityY.valid_values(0.0, 1.0));
        assert!(!Operation::AddGravityY.valid_values(1.0, 1.0));
        assert_eq!(effective_x(Operation::AddControlX, Direction::Facing, 1.0, -1.0), Some(-1.0));
        let p = Point { stall: true, keep_initial_y: true, ..Point::default() };
        assert!(p.valid());
        assert!(!p.can_suspend(&[p]));
        assert!(!Point { stall: false, ..p }.valid());
        let mut old = serde_json::to_value(Point::default()).unwrap();
        old.as_object_mut().unwrap().remove("keep_initial_y");
        assert!(!serde_json::from_value::<Point>(old).unwrap().keep_initial_y);
        assert!(Point { operation: Operation::AddGravityY, ..Point::default() }.affects_vertical());
    }

    #[test]
    fn horizontal_brake_is_optional_and_bounded() {
        let p = Point { stall: true, horizontal_brake: Some(0.1), ..Point::default() };
        assert!(p.valid());
        assert!(!Point { stall: false, ..p }.valid());
        assert!(Point { horizontal_brake: Some(0.0), ..p }.valid());
        assert!(!Point { horizontal_brake: Some(-0.1), ..p }.valid());
        assert!(!Point { horizontal_brake: Some(f32::NAN), ..p }.valid());
        assert!(!Point { horizontal_brake: Some(1.1), ..p }.valid());
        assert!(horizontal_brake_supported(0xdde67d935));
        assert!(!horizontal_brake_supported(0xd2b3a620b));
        let old = serde_json::to_value(Point::default()).unwrap();
        assert_eq!(serde_json::from_value::<Point>(old).unwrap().horizontal_brake, None);
    }

    #[test]
    fn fall_cap_only_lowers_valid_native_speeds() {
        let original = FallSpeeds { stable: 1.5, limit: 10.0 };
        assert_eq!(original.capped(0.2), Some(FallSpeeds { stable: 0.2, limit: 0.2 }));
        assert_eq!(original.capped(2.0), Some(FallSpeeds { stable: 1.5, limit: 2.0 }));
        assert!(original.capped(f32::NAN).is_none());
        assert!(original.capped(0.0).is_none());
        assert!(FallSpeeds { stable: -1.0, limit: 10.0 }.capped(0.2).is_none());
        let point = Point { stall: true, fall_speed_cap: Some(0.2), ..Point::default() };
        assert!(point.valid());
        assert!(!Point { stall: false, ..point }.valid());
        assert!(!point.can_suspend(&[point]));
        assert!(!fall_cap_supported(18, 0xd2b3a620b));
        assert!(!fall_cap_supported(0, 0xd2b3a620b));
        assert!(fall_cap_supported(0, 0xdde67d935));
        let mut legacy = serde_json::to_value(Point::default()).unwrap();
        assert!(legacy.get("fall_speed_cap").is_none());
        assert_eq!(serde_json::from_value::<Point>(legacy.take()).unwrap().fall_speed_cap, None);
    }

    #[test]
    fn cape_gravity_getter_uses_only_the_owned_baseline_and_active_range() {
        let scale = |base, frame| gravity_getter_value(base, -0.087, -0.0435, frame, 4.0, 14);
        assert_eq!(scale(0.087, 4.0), Some(0.0435));
        assert_eq!(scale(0.087, 14.0), Some(0.0435));
        assert_eq!(scale(0.087, 3.99), None);
        assert_eq!(scale(0.087, 14.01), None);
        assert_eq!(scale(0.031, 8.0), None);
        assert_eq!(scale(0.087, f32::NAN), None);
        assert_eq!(gravity_getter_value(0.087, -0.087, 0.0, 5.0, 4.0, 14), Some(0.0));
    }

    #[test]
    fn nro3_t05_other_impulse_does_not_restart_or_cancel_gravity() {
        let point = Point { stall: true, y: 0., x: 1., ..Point::default() };
        let changed = Point { x: 2., ..point };
        let later = Point { frame: 15, ..Point::default() };
        let mut a = Schedule::new(2);
        let mut b = Schedule::new(2);
        let old = [point, later];
        let new = [later, changed];
        for s in [&mut a, &mut b] {
            assert!(s.observe(&old, 1., true).is_empty());
            assert_eq!(s.observe(&old, 4., true), vec![(5, Action::Gravity, 0)]);
        }
        a.reconcile(&old, &new);
        assert!(a.observe(&new, 10., true).is_empty());
        assert_eq!(b.observe(&old, 10., true), vec![(10, Action::Impulse, 0)]);
        a.reconcile(&new, &old);
        assert_eq!(a.observe(&old, 14., true), vec![(15, Action::Impulse, 1)]);
        assert!(!point.same_stall(Point { gravity_percent: 50, ..point }));
    }

    #[test]
    fn multiple_events_follow_frames_then_list_order() {
        let gravity = Point { stall: true, operation: Operation::None, x: 0.0, y: 0.0,
            stall_start: 7, stall_end: 12, ..Point::default() };
        let points = [Point { frame: 9, ..Point::default() }, gravity,
            Point { frame: 7, ..Point::default() }, Point { frame: 7, ..Point::default() }];
        let mut a = Schedule::new(points.len());
        let mut b = Schedule::new(points.len());
        assert!(a.observe(&points, 1.0, true).is_empty());
        assert!(b.observe(&points, 1.0, true).is_empty());
        assert_eq!(a.observe(&points, 8.0, true), vec![
            (7, Action::Gravity, 1), (7, Action::Impulse, 2), (7, Action::Impulse, 3),
            (9, Action::Impulse, 0)]);
        assert!(a.observe(&points, 10.0, true).is_empty());
        assert_eq!(b.observe(&points, 6.0, true), vec![
            (7, Action::Gravity, 1), (7, Action::Impulse, 2), (7, Action::Impulse, 3)]);
        assert_eq!(b.observe(&points, 8.0, true), vec![(9, Action::Impulse, 0)]);
        let mut missed = Schedule::new(points.len());
        missed.observe(&points, 1.0, true);
        assert!(missed.observe(&points, 13.0, true).iter().all(|(_, action, _)| *action != Action::Gravity));
    }

    #[test]
    fn only_fires_once_even_after_rule_changes_or_rewind() {
        let mut crossing = Crossing::default();
        assert!(!crossing.observe(7.0, Some(9.0), false));
        assert!(crossing.observe(10.0, Some(9.0), false));
        assert!(!crossing.observe(10.0, None, false));
        assert!(!crossing.observe(3.0, Some(5.0), false));
        assert!(!crossing.observe(5.0, Some(5.0), false));
        assert!(!crossing.observe(12.0, Some(11.0), false));
    }

    #[test]
    fn two_visits_fire_independently() {
        let (mut a, mut b) = (Crossing::default(), Crossing::default());
        assert!(!a.observe(2.0, Some(5.0), false));
        assert!(!b.observe(3.0, Some(5.0), false));
        assert!(a.observe(5.0, Some(5.0), false));
        assert!(b.observe(6.0, Some(5.0), false));
        assert!(!a.observe(7.0, Some(5.0), false));
        assert!(!b.observe(8.0, Some(5.0), false));
    }

    #[test]
    fn skips_stop_and_does_not_apply_missed_events() {
        let mut crossing = Crossing::default();
        assert!(!crossing.observe(8.0, Some(9.0), false));
        assert!(!crossing.observe(9.0, Some(9.0), true));
        assert!(crossing.observe(9.0, Some(9.0), false));
        let mut late = Crossing::default();
        assert!(!late.observe(10.0, Some(9.0), false));
        assert!(!late.observe(11.0, Some(9.0), false));
        let mut unarmed = Crossing::default();
        assert!(!unarmed.observe(8.0, None, false));
        assert!(!unarmed.observe(10.0, None, false));
        assert!(!unarmed.observe(11.0, Some(9.0), false));
    }

    #[test]
    fn facing_and_stall_validation() {
        assert_eq!(effective_x(Operation::Add, Direction::Facing, 0.5, -1.0), Some(-0.5));
        assert_eq!(effective_x(Operation::Add, Direction::World, 0.5, -1.0), Some(0.5));
        assert_eq!(effective_x(Operation::MultiplyEnergies, Direction::Facing, -1.0, -1.0), Some(-1.0));
        assert_eq!(effective_x(Operation::SetControlX, Direction::Facing, 0.5, 0.0), None);
        let point = Point { stall: true, x: 0.5, y: 0.0, ..Point::default() };
        assert!(point.valid());
        assert!(!Point { stall_end: 65, ..point }.valid());
        assert!(Point { y: 1.0, ..point }.valid());
        assert!(point.can_suspend(&[point]));
        assert!(!point.can_suspend(&[Point { y: 1.0, ..point }]));
        assert!(!point.can_suspend(&[Point { frame: 6, ..Point::default() }]));
        assert!(!Point { initial_y: 6.0, ..point }.valid());
        assert!(!Point { gravity_percent: 101, ..point }.valid());
        assert!(!valid_points(&[point, point]));
        assert!(valid_points(&[point, Point::default()]));
        assert!(valid_points(&[point, Point { stall_start: 15, stall_end: 20, ..point }]));
        assert!(!valid_points(&[point, Point { stall_start: 14, stall_end: 20, ..point }]));
        assert!(!valid_points(&vec![Point::default(); MAX_EVENTS + 1]));
        assert_eq!(native_add_x(Direction::Facing, 1.0, -1.0), Some(1.0));
        assert_eq!(native_add_x(Direction::World, 1.0, -1.0), Some(-1.0));
        assert_eq!(native_add_x(Direction::World, 1.0, 1.0), Some(1.0));
        assert_eq!(native_add_x(Direction::Facing, -1.0, -1.0), Some(-1.0));
        assert!(Point { operation: Operation::None, x: 0.0, ..point }.valid());
        assert!(valid_motion(0xd2b3a620b));
        assert!(!valid_motion(0));
        assert!(!valid_motion(0x100_0000_0000));
    }

    #[test]
    fn bounds_and_operation_codes() {
        for operation in [Operation::Add, Operation::MultiplyEnergies, Operation::Clear, Operation::SetGravityY, Operation::SetControlX] {
            assert_eq!(Operation::from_code(operation.code()), Some(operation));
        }
        assert_eq!(Operation::from_code(1), None);
        assert_eq!(Operation::from_code(3), None);
        assert_eq!(Operation::from_code(7), None);
        assert!(Operation::SetControlX.valid_values(1.2, 0.0));
        assert!(!Operation::SetControlX.valid_values(1.2, 1.0));
        assert!(Operation::SetGravityY.valid_values(0.0, 2.0));
        assert!(!Operation::SetGravityY.valid_values(1.0, 2.0));
        assert!(!Operation::Clear.valid_values(1.0, 0.0));
        assert!(valid_motion(0xabc123456));
        assert!(Point::default().valid());
        assert!(!Point { frame: 1, ..Point::default() }.valid());
        assert!(!Point { x: f32::NAN, ..Point::default() }.valid());
        assert!(!Point { operation: Operation::MultiplyEnergies, x: 4.0, ..Point::default() }.valid());
    }
}
