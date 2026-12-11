// Shared validation and frame-crossing logic for the live velocity trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Add,
    MultiplyEnergies,
    Clear,
    SetGravityY,
    SetControlX,
}

impl Operation {
    pub fn code(self) -> i64 {
        match self {
            Self::Add => 0,
            Self::MultiplyEnergies => 6,
            Self::Clear => 2,
            Self::SetGravityY => 4,
            Self::SetControlX => 5,
        }
    }

    pub fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Add),
            6 => Some(Self::MultiplyEnergies),
            2 => Some(Self::Clear),
            4 => Some(Self::SetGravityY),
            5 => Some(Self::SetControlX),
            _ => None,
        }
    }

    pub fn valid_values(self, x: f32, y: f32) -> bool {
        let limit = if self == Self::MultiplyEnergies { 3.0 } else { 5.0 };
        if !x.is_finite() || !y.is_finite() || x.abs() > limit || y.abs() > limit {
            return false;
        }
        match self {
            Self::SetControlX => y == 0.0,
            Self::SetGravityY => x == 0.0,
            Self::Clear => x == 0.0 && y == 0.0,
            _ => true,
        }
    }
}

// The first integrated test is limited to the fighter/motion families exercised by the probe.
pub const AERIALS: [&str; 5] = ["attack_air_n", "attack_air_f", "attack_air_b", "attack_air_hi", "attack_air_lw"];

pub fn supports_aerial(kind: i32, motion: &str) -> bool {
    match kind {
        0 => AERIALS.contains(&motion), // Mario
        7 | 9 => matches!(motion, "attack_air_n" | "attack_air_hi"), // Fox, Luigi
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub frame: u32,
    pub operation: Operation,
    pub x: f32,
    pub y: f32,
}

impl Default for Point {
    fn default() -> Self {
        Self { frame: 10, operation: Operation::Add, x: 0.0, y: 2.0 }
    }
}

impl Point {
    pub fn valid(self) -> bool {
        (2..=10000).contains(&self.frame) && self.operation.valid_values(self.x, self.y)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(supports_aerial(0, "attack_air_lw"));
        assert!(supports_aerial(7, "attack_air_hi"));
        assert!(supports_aerial(9, "attack_air_n"));
        assert!(!supports_aerial(7, "attack_air_lw"));
        assert!(!supports_aerial(1, "attack_air_n"));
        assert!(Point::default().valid());
        assert!(!Point { frame: 1, ..Point::default() }.valid());
        assert!(!Point { x: f32::NAN, ..Point::default() }.valid());
        assert!(!Point { operation: Operation::MultiplyEnergies, x: 4.0, ..Point::default() }.valid());
    }
}
