//! FT_MOTION_RATE sites are identified by their source position and motion-frame
//! bucket. A source retained for replay is not itself an edit.
use super::VisionaryApp;
use crate::data::AcmdScript;
use crate::game_link::{HbOverridesWire, HitboxRuleWire, CAT_MOTION_RATE};
use anyhow::{bail, Result};

pub(super) struct Change {
    pub site: usize,
    pub original: f32,
    pub rule: HitboxRuleWire,
}

pub(super) fn changes(
    original: &[(f32, f32)],
    script: &AcmdScript,
    motion: u64,
    restoring: Option<&[(usize, f32, f32)]>,
) -> Result<Vec<Change>> {
    let sites = script.motion_rate_sites();
    if original.len() != sites.len() {
        bail!("motion rate calls must already exist");
    }
    let mut result = Vec::new();
    for (index, (&(frame, before), &(site, at, rate))) in original.iter().zip(&sites).enumerate() {
        if at != frame {
            bail!("motion rate timing changed");
        }
        // An explicit Restore can preview the original value over an installed
        // mod, but only for the sites actually reset. Undo and reload inherit.
        let reset = restoring
            .and_then(|rows| rows.get(index))
            .is_some_and(|&(_, old_at, old_rate)| old_at == at && old_rate != rate);
        if rate == before && !reset {
            continue;
        }
        let bucket = VisionaryApp::script_to_motion_frame(frame as u32);
        if !frame.is_finite()
            || !(0.0..=100000.0).contains(&frame)
            || frame.fract() != 0.
            || original
                .iter()
                .filter(|(at, _)| VisionaryApp::script_to_motion_frame(*at as u32) == bucket)
                .count()
                != 1
            || !rate.is_finite()
            || rate <= 0.
            || rate > 100000.
        {
            bail!("invalid or ambiguous motion rate");
        }
        let (frame_start, frame_end) = VisionaryApp::rule_frame_window(frame as u32);
        result.push(Change {
            site,
            original: before,
            rule: HitboxRuleWire {
                motion,
                category: CAT_MOTION_RATE,
                hitbox_id: None,
                suppress: false,
                frame_start,
                frame_end,
                overrides: Some(HbOverridesWire {
                    motion_rate: Some(rate),
                    ..Default::default()
                }),
                inject: None,
                func: None,
            },
        });
    }
    Ok(result)
}

impl VisionaryApp {
    pub(super) fn push_motion_rate_rules(&mut self) -> bool {
        self.publish_rates(None)
    }

    pub(super) fn publish_rates(&mut self, restoring: Option<&[(usize, f32, f32)]>) -> bool {
        let (Some(key), Some(motion)) = (self.current_move_key(), self.current_motion_hash())
        else {
            self.state.status =
                "Rate edit not sent live: no move with a motion name selected".into();
            return false;
        };
        let key = format!("{key}#rate");
        let changes = changes(
            &self.state.motion_rate_pristine,
            &self.state.script,
            motion,
            restoring,
        );
        let sent = match changes {
            Ok(rows) if !rows.is_empty() => {
                let count = rows.len();
                self.hitbox_rules_store
                    .insert(key, rows.into_iter().map(|c| c.rule).collect());
                count
            }
            Ok(_) => {
                self.hitbox_rules_store.remove(&key);
                0
            }
            Err(error) => {
                self.hitbox_rules_store.remove(&key);
                self.send_live_hitbox_rules();
                self.state.status = format!("Rate edit not sent live: {error}");
                return false;
            }
        };
        self.send_live_hitbox_rules();
        self.state.status = if self.game_link.status() == crate::game_link::LinkStatus::Connected {
            format!("Queued {sent} playback-rate rule(s)")
        } else {
            format!("{sent} playback-rate rule(s) ready — not connected to the game yet")
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::AcmdStmt::{Frame, MotionRate};

    #[test]
    fn reset_is_local_to_the_edited_site_and_does_not_change_the_source() {
        let mut source = AcmdScript::default();
        source.stmts = vec![Frame(2.), MotionRate(0.75), Frame(6.), MotionRate(1.)];
        let original = source.motion_rate_events();
        let mut edit = source.clone();
        *edit.motion_rate_mut(3).unwrap() = 0.5;
        let delta = changes(&original, &edit, 123, None).unwrap();
        assert_eq!(delta.len(), 1);
        assert_eq!(delta[0].site, 3);
        let reset = changes(&original, &source, 123, Some(&edit.motion_rate_sites())).unwrap();
        assert_eq!(reset.len(), 1);
        assert_eq!(reset[0].rule.frame_start, Some(4.5));
        assert_eq!(
            reset[0].rule.overrides.as_ref().unwrap().motion_rate,
            Some(1.)
        );
        assert!(changes(&original, &source, 123, None).unwrap().is_empty());
    }

    #[test]
    fn ambiguous_and_retimed_sites_never_leave_a_partial_delta() {
        let mut script = AcmdScript::default();
        script.stmts = vec![MotionRate(0.75), Frame(1.), MotionRate(0.5)];
        // Script frames zero and one both map to motion frame zero.
        assert!(changes(&[(0., 0.75), (1., 1.)], &script, 123, None).is_err());
        assert!(changes(&[], &script, 123, None).is_err());
        script.stmts = vec![MotionRate(0.75), Frame(4.), MotionRate(0.5)];
        assert!(changes(&[(0., 1.), (3., 1.)], &script, 123, None).is_err());
    }
}
