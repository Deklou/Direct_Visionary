use super::VisionaryApp;
use crate::data::{AcmdScript, AcmdStmt, ExcuteStmt};

const MAX_TICKS: u32 = 100_000;
const MAX_FRAMES: u32 = 10_000;

pub(super) struct GameTicks {
    ticks: Vec<u32>,
}

impl GameTicks {
    /// Estimate the first simulation tick reaching each one-based ACMD frame.
    /// Apply rate changes only after crossing their target, not in mid-tick.
    fn estimate(script: &AcmdScript, total: u32) -> Option<Self> {
        if total == 0 || total > MAX_FRAMES || unsupported(&script.stmts, false) {
            return None;
        }
        // motion_rate_sites walks top-level frame/wait statements only. Do not
        // estimate a later rate point when a nested wait may have shifted its cursor.
        if let Some(last_rate) = script.stmts.iter().rposition(|stmt| matches!(stmt, AcmdStmt::MotionRate(_))) {
            if script.stmts[..last_rate].iter().any(|stmt| match stmt {
                AcmdStmt::Loop { body, .. } | AcmdStmt::RawBlock { body, .. } => has_wait(body),
                _ => false,
            }) {
                return None;
            }
        }
        let rates: Vec<_> = script.motion_rate_sites().into_iter()
            .map(|(_, frame, rate)| (frame.max(1.0) - 1.0, rate))
            .collect();
        if rates.iter().any(|(frame, rate)| !frame.is_finite() || !rate.is_finite() || *rate <= 0.0) {
            return None;
        }

        let mut ticks = vec![0; total as usize + 1];
        let (mut tick, mut motion, mut rate, mut next) = (1, 0.0f32, 1.0f32, 0);
        for frame in 1..=total {
            let target = crate::data::script_to_motion_frame(frame);
            while motion < target {
                while let Some(&(at, value)) = rates.get(next) {
                    if at > motion { break; }
                    rate = value;
                    next += 1;
                }
                if tick >= MAX_TICKS { return None; }
                let advanced = motion + 1.0 / rate;
                if !advanced.is_finite() || advanced <= motion { return None; }
                motion = advanced;
                tick += 1;
            }
            ticks[frame as usize] = tick;
        }
        Some(Self { ticks })
    }

    pub(super) fn tick(&self, frame: u32) -> Option<u32> {
        self.ticks.get(frame as usize).copied().filter(|tick| *tick != 0)
    }

    pub(super) fn label(&self, frame: u32) -> Option<String> {
        let tick = self.tick(frame)?;
        let first = self.ticks.partition_point(|&t| t < tick);
        let last = self.ticks.partition_point(|&t| t <= tick) - 1;
        Some(if first == last {
            format!("Game tick ~{tick}")
        } else {
            format!("Game tick ~{tick} (F{first}–F{last}: same tick)")
        })
    }

    pub(super) fn differs(&self) -> bool {
        self.ticks.iter().enumerate().any(|(frame, &tick)| frame as u32 != tick)
    }
}

fn raw_timing(line: &str) -> bool {
    ["FT_MOTION_RATE", "FT_START_ADJUST_MOTION_FRAME", "MotionModule::set_rate",
     "MotionModule::set_frame", "MotionModule::set_helper_calculation",
     "MotionModule::change_motion", "MotionModule::add_motion", "FT_MOTION_RATE_RANGE"]
        .iter().any(|name| line.contains(*name))
}

fn unsupported_command(stmt: &ExcuteStmt) -> bool {
    match stmt {
        ExcuteStmt::Raw(line) => raw_timing(line),
        ExcuteStmt::MotionModuleSetRate(_)
        | ExcuteStmt::MotionModuleSetHelperCalculation(_)
        | ExcuteStmt::MotionModuleSetRatePartial(_)
        | ExcuteStmt::MotionModuleSetFramePartial(_)
        | ExcuteStmt::FtStartAdjustMotionFrame(_) => true,
        _ => false,
    }
}

fn has_wait(stmts: &[AcmdStmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        AcmdStmt::Frame(_) | AcmdStmt::Wait(_) => true,
        AcmdStmt::Loop { body, .. } | AcmdStmt::RawBlock { body, .. } => has_wait(body),
        _ => false,
    })
}

fn unsupported(stmts: &[AcmdStmt], nested: bool) -> bool {
    stmts.iter().any(|stmt| match stmt {
        AcmdStmt::MotionRate(_) => nested,
        AcmdStmt::WaitLoopClear => true,
        AcmdStmt::Raw(line) => raw_timing(line),
        AcmdStmt::RawBlock { header, body } => raw_timing(header) || unsupported(body, true),
        AcmdStmt::Loop { body, .. } => unsupported(body, true),
        AcmdStmt::Excute(body) => body.iter().any(unsupported_command),
        AcmdStmt::Bare(stmt) => unsupported_command(stmt),
        _ => false,
    })
}

impl VisionaryApp {
    pub(super) fn timeline_game_ticks(&self, total: u32) -> Option<GameTicks> {
        // Live custom ranges use a different clock and override native rate calls.
        let motion = self.current_motion_hash();
        let fighter = self.state.selected_fighter.and_then(|i| self.state.fighters.get(i));
        if self.animation_speed_edits.iter().any(|edit| {
            Some(edit.motion) == motion
                && fighter.is_some_and(|f| f.name.eq_ignore_ascii_case(&edit.binding.scope.fighter))
                && edit.binding.scope.slots.contains(&self.selected_costume_slot)
        }) {
            return None;
        }
        GameTicks::estimate(&self.state.script, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(stmts: Vec<AcmdStmt>) -> AcmdScript {
        AcmdScript { stmts }
    }

    #[test]
    fn dr_mario_up_air_matches_live_probe() {
        let s = script(vec![AcmdStmt::MotionRate(0.75), AcmdStmt::Frame(5.0), AcmdStmt::MotionRate(1.0)]);
        let t = GameTicks::estimate(&s, 8).unwrap();
        assert_eq!(&t.ticks[1..], &[1, 2, 3, 4, 4, 5, 6, 7]);
        assert_eq!(t.label(4).as_deref(), Some("Game tick ~4 (F4–F5: same tick)"));
    }

    #[test]
    fn normal_and_slow_rates() {
        assert_eq!(&GameTicks::estimate(&script(vec![]), 4).unwrap().ticks[1..], &[1, 2, 3, 4]);
        let fast = script(vec![AcmdStmt::MotionRate(0.1)]);
        assert_eq!(GameTicks::estimate(&fast, 11).unwrap().tick(11), Some(2));
        let s = script(vec![AcmdStmt::MotionRate(1.5)]);
        assert_eq!(&GameTicks::estimate(&s, 5).unwrap().ticks[1..], &[1, 3, 4, 6, 7]);
    }

    #[test]
    fn rate_change_crossed_between_ticks_does_not_rewind_motion() {
        let s = script(vec![AcmdStmt::MotionRate(0.5), AcmdStmt::Frame(2.0), AcmdStmt::MotionRate(1.0)]);
        assert_eq!(&GameTicks::estimate(&s, 5).unwrap().ticks[1..], &[1, 2, 2, 3, 4]);
    }

    #[test]
    fn rejects_unmodelled_or_invalid_timing() {
        assert!(GameTicks::estimate(&script(vec![AcmdStmt::MotionRate(0.0)]), 10).is_none());
        assert!(GameTicks::estimate(&script(vec![AcmdStmt::Raw("MotionModule::set_rate(boma, 2.0)".into())]), 10).is_none());
        assert!(GameTicks::estimate(&script(vec![]), MAX_FRAMES + 1).is_none());
    }
}
