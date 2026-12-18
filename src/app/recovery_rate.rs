use egui::Ui;

use super::VisionaryApp;
use crate::mod_project::{AnimationSpeedEdit, AnimationSpeedRange as SpeedRange};
use crate::game_link::{
    HitboxRuleWire, InjectRuleWire, LuaArgWire, CAT_MOTION_MODULE_SET_RATE,
};

const MIN_SPEED: f32 = 0.1;
const MAX_SPEED: f32 = 10.0;

fn live_rate_rule(motion: u64, frame: u32, speed: f32) -> HitboxRuleWire {
    HitboxRuleWire {
        motion,
        category: CAT_MOTION_MODULE_SET_RATE,
        hitbox_id: None,
        suppress: false,
        frame_start: None,
        frame_end: None,
        overrides: None,
        inject: Some(InjectRuleWire {
            frame: frame as f32,
            args: vec![LuaArgWire::Num(speed)],
            command: Some("MotionModule::set_rate".into()),
        }),
        func: None,
    }
}

fn speed_range_rules(motion: u64, ranges: &[SpeedRange]) -> Vec<HitboxRuleWire> {
    let mut rules = Vec::with_capacity(ranges.len() * 2);
    for range in ranges {
        let mut start = live_rate_rule(motion, range.start, range.speed);
        // Do not reapply a modified start rate if this interval has already ended.
        start.frame_end = Some(range.end as f32);
        rules.push(start);
        // End is inclusive: the native playback rate returns to 1x on the next frame.
        rules.push(live_rate_rule(motion, range.end + 1, 1.0));
    }
    rules
}

impl VisionaryApp {
    pub(super) fn animation_speed_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let mut rules = Vec::new();
        for edit in &self.animation_speed_edits {
            let binding = &edit.binding;
            if !edit.valid() || !self.verified_acmd_binding(binding) {
                continue;
            }
            if self.animation_speed_edits.iter().filter(|other| {
                other.motion == edit.motion
                    && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                    && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot))
            }).count() != 1 {
                continue;
            }
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { continue; };
            rules.extend(speed_range_rules(edit.motion, &edit.ranges).into_iter()
                .map(|rule| (kind, binding.scope.slots.as_slice(), rule)));
        }
        rules
    }

    /// Saved timing ranges, applied through the live plugin only.
    pub(super) fn draw_recovery_rate_section(&mut self, ui: &mut Ui) {
        let Some((binding, _, motion)) = self.self_damage_context() else {
            ui.weak("Select a verified character and move to edit playback speed.");
            return;
        };
        if self.state.total_frames < 2 {
            return;
        }

        let mut ranges = self.animation_speed_edits.iter()
            .find(|edit| edit.binding == binding && edit.motion == motion)
            .map(|edit| edit.ranges.clone()).unwrap_or_default();
        let max_frame = (self.state.total_frames - 1)
            .max(ranges.last().map(|range| range.end).unwrap_or_default());
        let suggested = self
            .state
            .hitboxes
            .iter()
            .map(|hitbox| hitbox.active_end)
            .max()
            .unwrap_or(self.state.current_frame)
            .saturating_add(1)
            .clamp(1, max_frame);
        let mut enabled = !ranges.is_empty();

        ui.separator();
        ui.label("Animation speed (live)");
        ui.weak("Set playback speed for one or more frame ranges of this move.");
        let mut changed = ui.checkbox(&mut enabled, "Custom playback speed").changed();
        if enabled && ranges.is_empty() {
            ranges.push(SpeedRange {
                start: suggested,
                end: suggested.saturating_add(2).min(max_frame),
                speed: 2.0,
            });
            changed = true;
        }

        if enabled {
            let mut remove = None;
            let mut previous_end = 0;
            for idx in 0..ranges.len() {
                let next_start = ranges
                    .get(idx + 1)
                    .map(|range| range.start)
                    .unwrap_or(max_frame + 1);
                let range = &mut ranges[idx];
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Range {}", idx + 1));
                    ui.label("From");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut range.start)
                                .range((previous_end + 1)..=next_start.saturating_sub(1)),
                        )
                        .changed();
                    if range.start > range.end {
                        range.end = range.start;
                        changed = true;
                    }
                    ui.label("To");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut range.end)
                                .range(range.start..=next_start.saturating_sub(1)),
                        )
                        .changed();
                    ui.label("Speed");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut range.speed)
                                .speed(0.1)
                                .range(MIN_SPEED..=MAX_SPEED)
                                .suffix("x"),
                        )
                        .changed();
                    if ui.small_button("Remove").clicked() {
                        remove = Some(idx);
                    }
                });
                previous_end = range.end;
            }
            if let Some(idx) = remove {
                ranges.remove(idx);
                changed = true;
            }
            let next_frame = ranges
                .last()
                .map(|range| range.end.saturating_add(1))
                .unwrap_or(suggested);
            if ui
                .add_enabled(next_frame <= max_frame, egui::Button::new("+ Add range"))
                .clicked()
            {
                ranges.push(SpeedRange {
                    start: next_frame,
                    end: next_frame.saturating_add(2).min(max_frame),
                    speed: 2.0,
                });
                changed = true;
            }
            if next_frame > max_frame {
                ui.weak("Shorten the last range to add another.");
            }
        }
        ui.weak("End frame is included. Speed returns to 1x on the following frame.");
        ui.weak("Saved in the project; live preview only (not standalone export).");

        if !changed {
            return;
        }

        let edit = AnimationSpeedEdit { binding: binding.clone(), motion, ranges: ranges.clone() };
        if enabled && !ranges.is_empty() && !edit.valid() {
            self.state.status = "Invalid animation speed ranges.".into();
            return;
        }
        self.animation_speed_edits.retain(|other| !(other.binding == binding && other.motion == motion));
        if enabled && !ranges.is_empty() {
            self.animation_speed_edits.push(edit);
        }

        self.send_live_hitbox_rules();
        self.state.status = if enabled && !ranges.is_empty() {
            format!("{} animation speed range(s) sent for live preview", ranges.len())
        } else {
            "Live animation speed ranges removed".into()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_ranges_restore_normal_speed_between_them() {
        let ranges = [
            SpeedRange {
                start: 11,
                end: 13,
                speed: 0.1,
            },
            SpeedRange {
                start: 20,
                end: 25,
                speed: 10.0,
            },
        ];
        let rules = speed_range_rules(0x1234, &ranges);
        assert_eq!(rules.len(), 4);
        assert_eq!(rules[0].frame_end, Some(13.0));
        assert_eq!(rules[1].frame_end, None);
        assert_eq!(rules[2].frame_end, Some(25.0));
        let events: Vec<(u32, f32)> = rules.iter().map(|rule| {
            let injection = rule.inject.as_ref().unwrap();
            (injection.frame as u32, injection.args[0].as_f32().unwrap())
        }).collect();
        assert_eq!(events, vec![(11, 0.1), (14, 1.0), (20, 10.0), (26, 1.0)]);
    }
}
