pub const EVENT_FRAME: f32 = 12.0;
pub const LAST_SAMPLE_FRAME: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Baseline,
    SetGravityY,
    AddXY,
    ClearAll,
    InvertControlGravity,
    SetControlX,
    HalfGravity,
    SlowFall,
    DoubleControlAccel,
    Stall,
    SuspendControl,
    LimitGravity,
    ControlBrake,
    DisableControl,
    AirStop,
    ResetGravity,
    MotionAir,
    FallKinetic,
    MotionSpeed,
    MotionAngle,
    MotionAngleWhole,
    GroundBrake,
    GroundBrakeBaseline,
    IgnoreGroundFriction,
    GroundCorrection,
    AddPosition,
    InterruptGravity,
    Invalid,
}

impl Mode {
    pub fn for_dash_attack(self) -> Self {
        match self {
            Self::SetGravityY => Self::MotionSpeed,
            Self::AddXY => Self::MotionAngle,
            Self::ClearAll => Self::GroundCorrection,
            Self::InvertControlGravity => Self::AddPosition,
            other => other,
        }
    }

    pub fn run_brake_case(index: u32) -> Self {
        match index % 3 {
            0 => Self::GroundBrakeBaseline,
            1 => Self::IgnoreGroundFriction,
            _ => Self::GroundBrake,
        }
    }

    pub fn for_down_air(self) -> Self {
        match self {
            Self::SetGravityY => Self::AirStop,
            Self::AddXY => Self::ResetGravity,
            Self::ClearAll => Self::MotionAir,
            Self::InvertControlGravity => Self::FallKinetic,
            other => other,
        }
    }

    pub fn for_motion_attack(self) -> Self {
        match self {
            Self::SetGravityY => Self::MotionSpeed,
            Self::AddXY => Self::MotionAngleWhole,
            Self::Baseline => Self::Baseline,
            _ => Self::Invalid,
        }
    }

    pub fn for_forward_air(self) -> Self {
        match self {
            Self::SetGravityY => Self::Stall,
            Self::AddXY => Self::SuspendControl,
            Self::ClearAll => Self::LimitGravity,
            Self::InvertControlGravity => Self::ControlBrake,
            other => other,
        }
    }

    pub fn for_back_air(self) -> Self {
        match self {
            Self::SetGravityY => Self::DisableControl,
            Self::AddXY => Self::InterruptGravity,
            Self::ClearAll => Self::SlowFall,
            Self::InvertControlGravity => Self::HalfGravity,
            other => other,
        }
    }

    pub fn persistent(self) -> bool {
        matches!(self, Self::HalfGravity | Self::SlowFall | Self::DoubleControlAccel
            | Self::Stall | Self::SuspendControl | Self::LimitGravity
            | Self::ControlBrake | Self::DisableControl | Self::MotionSpeed | Self::MotionAngle | Self::GroundBrake
            | Self::GroundCorrection | Self::InterruptGravity | Self::MotionAngleWhole | Self::IgnoreGroundFriction)
    }

    pub fn for_up_air(self) -> Self {
        match self {
            Self::SetGravityY => Self::HalfGravity,
            Self::AddXY => Self::DoubleControlAccel,
            Self::ClearAll => Self::SlowFall,
            Self::InvertControlGravity => Self::SetControlX,
            other => other,
        }
    }

    pub fn from_mask(mask: u8) -> Self {
        match mask {
            0 => Self::Baseline,
            1 => Self::SetGravityY,
            2 => Self::AddXY,
            4 => Self::ClearAll,
            8 => Self::InvertControlGravity,
            _ => Self::Invalid,
        }
    }
}

#[derive(Default)]
pub struct Progress {
    pub previous: Option<f32>,
    pub mask: u8,
    pub mode: Option<Mode>,
}

impl Progress {
    pub fn observe(&mut self, frame: f32, held: u8, stopped: bool) -> Option<Mode> {
        self.observe_at(frame, held, stopped, EVENT_FRAME)
    }

    pub fn observe_at(&mut self, frame: f32, held: u8, stopped: bool, event: f32) -> Option<Mode> {
        if stopped || !frame.is_finite() || frame < 0.0 {
            return None;
        }
        let previous = self.previous.replace(frame);
        if self.mode.is_some() {
            return None;
        }
        self.mask |= held;
        if previous.is_some_and(|p| p < event && frame >= event) {
            let mode = Mode::from_mask(self.mask);
            self.mode = Some(mode);
            return Some(mode);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_operation_per_visit() {
        let mut p = Progress::default();
        assert_eq!(p.observe(0.0, 0, false), None);
        assert_eq!(p.observe(7.0, 2, false), None);
        assert_eq!(p.observe(12.5, 0, false), Some(Mode::AddXY));
        assert_eq!(p.observe(14.0, 4, false), None);
        assert_eq!(p.observe(1.0, 8, false), None);
        assert_eq!(p.observe(12.0, 8, false), None);
    }

    #[test]
    fn stop_does_not_consume_crossing_or_buttons() {
        let mut p = Progress::default();
        p.observe(10.0, 1, false);
        assert_eq!(p.observe(12.0, 4, true), None);
        assert_eq!(p.observe(12.0, 0, false), Some(Mode::SetGravityY));
    }

    #[test]
    fn baseline_and_invalid_combinations_are_non_mutating_modes() {
        let mut baseline = Progress::default();
        baseline.observe(0.0, 0, false);
        assert_eq!(baseline.observe(12.0, 0, false), Some(Mode::Baseline));
        let mut invalid = Progress::default();
        invalid.observe(1.0, 1, false);
        invalid.observe(8.0, 2, false);
        assert_eq!(invalid.observe(12.0, 0, false), Some(Mode::Invalid));
    }

    #[test]
    fn missed_threshold_is_not_replayed() {
        let mut p = Progress::default();
        assert_eq!(p.observe(13.0, 2, false), None);
        assert_eq!(p.observe(14.0, 2, false), None);
    }

    #[test]
    fn up_air_selects_the_second_bank() {
        assert_eq!(Mode::from_mask(1).for_up_air(), Mode::HalfGravity);
        assert_eq!(Mode::from_mask(2).for_up_air(), Mode::DoubleControlAccel);
        assert_eq!(Mode::from_mask(4).for_up_air(), Mode::SlowFall);
        assert_eq!(Mode::from_mask(8).for_up_air(), Mode::SetControlX);
        assert_eq!(Mode::Baseline.for_up_air(), Mode::Baseline);
        assert_eq!(Mode::Invalid.for_up_air(), Mode::Invalid);
    }

    #[test]
    fn v3_banks_and_persistent_modes() {
        assert_eq!(Mode::from_mask(1).for_forward_air(), Mode::Stall);
        assert_eq!(Mode::from_mask(2).for_forward_air(), Mode::SuspendControl);
        assert_eq!(Mode::from_mask(4).for_forward_air(), Mode::LimitGravity);
        assert_eq!(Mode::from_mask(8).for_forward_air(), Mode::ControlBrake);
        assert_eq!(Mode::from_mask(1).for_back_air(), Mode::DisableControl);
        assert_eq!(Mode::from_mask(2).for_back_air(), Mode::InterruptGravity);
        assert_eq!(Mode::from_mask(4).for_back_air(), Mode::SlowFall);
        assert_eq!(Mode::from_mask(8).for_back_air(), Mode::HalfGravity);
        for mode in [Mode::Stall, Mode::SuspendControl, Mode::LimitGravity,
                     Mode::ControlBrake, Mode::DisableControl] {
            assert!(mode.persistent());
        }
        assert!(!Mode::Baseline.persistent());
        assert!(!Mode::SetControlX.persistent());
    }

    #[test]
    fn v4_banks_distinguish_resets_and_persistent_edits() {
        assert_eq!(Mode::from_mask(1).for_down_air(), Mode::AirStop);
        assert_eq!(Mode::from_mask(2).for_down_air(), Mode::ResetGravity);
        assert_eq!(Mode::from_mask(4).for_down_air(), Mode::MotionAir);
        assert_eq!(Mode::from_mask(8).for_down_air(), Mode::FallKinetic);
        assert_eq!(Mode::from_mask(1).for_motion_attack(), Mode::MotionSpeed);
        assert_eq!(Mode::from_mask(2).for_motion_attack(), Mode::MotionAngleWhole);
        assert_eq!(Mode::from_mask(4).for_motion_attack(), Mode::Invalid);
        assert!(Mode::MotionSpeed.persistent());
        assert!(Mode::MotionAngle.persistent());
        assert!(!Mode::AirStop.persistent());
        assert!(!Mode::ResetGravity.persistent());
    }

    #[test]
    fn v5_selection_and_early_landing_event() {
        assert_eq!(Mode::from_mask(4).for_dash_attack(), Mode::GroundCorrection);
        assert_eq!(Mode::from_mask(8).for_dash_attack(), Mode::AddPosition);
        assert_eq!(Mode::run_brake_case(0), Mode::GroundBrakeBaseline);
        assert_eq!(Mode::run_brake_case(1), Mode::IgnoreGroundFriction);
        assert_eq!(Mode::run_brake_case(2), Mode::GroundBrake);
        assert_eq!(Mode::run_brake_case(3), Mode::GroundBrakeBaseline);
        assert!(Mode::IgnoreGroundFriction.persistent());
        assert!(Mode::MotionAngleWhole.persistent());
        assert!(Mode::InterruptGravity.persistent());
        assert!(!Mode::GroundBrakeBaseline.persistent());
        let mut p = Progress::default();
        assert_eq!(p.observe_at(1.0, 0, false, 4.0), None);
        assert_eq!(p.observe_at(3.0, 1, false, 4.0), None);
        assert_eq!(p.observe_at(4.0, 1, false, 4.0), Some(Mode::SetGravityY));
    }

    #[test]
    fn v51_early_aerial_event_is_not_replayed() {
        let mut p = Progress::default();
        p.observe_at(1.0, 0, false, 6.0);
        p.observe_at(4.0, 1, false, 6.0);
        assert_eq!(p.observe_at(6.0, 1, false, 6.0), Some(Mode::SetGravityY));
        assert_eq!(p.observe_at(7.0, 1, false, 6.0), None);
        let mut late = Progress::default();
        assert_eq!(late.observe_at(7.0, 1, false, 6.0), None);
        assert_eq!(late.observe_at(8.0, 1, false, 6.0), None);
    }

    #[test]
    fn directions_have_distinct_operations() {
        assert_eq!(Mode::from_mask(1), Mode::SetGravityY);
        assert_eq!(Mode::from_mask(2), Mode::AddXY);
        assert_eq!(Mode::from_mask(4), Mode::ClearAll);
        assert_eq!(Mode::from_mask(8), Mode::InvertControlGravity);
    }
}
