use super::VisionaryApp;
use crate::cancel_rules::CancelBinding;
use crate::game_link::{HitboxRuleWire, InjectRuleWire, LuaArgWire, CAT_MOVEMENT_TRIAL};

mod model {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/movement_trial_model.rs"));
}
pub(super) use model::Point;
use model::Operation;

pub(super) struct Trial {
    pub binding: CancelBinding,
    pub slot: [u8; 1],
    pub motion: u64,
    point: Point,
}

fn aerial_name(motion: u64) -> Option<&'static str> {
    ["attack_air_n", "attack_air_f", "attack_air_b", "attack_air_hi", "attack_air_lw"]
        .into_iter()
        .find(|name| hash40::hash40(name).0 == motion)
}

impl Trial {
    fn wire(&self) -> Option<HitboxRuleWire> {
        if !self.point.valid() || aerial_name(self.motion).is_none()
            || !self.binding.scope.slots.contains(&self.slot[0]) {
            return None;
        }
        let point = self.point;
        Some(HitboxRuleWire {
            motion: self.motion,
            category: CAT_MOVEMENT_TRIAL,
            hitbox_id: Some(1),
            suppress: false,
            frame_start: None,
            frame_end: None,
            overrides: None,
            inject: Some(InjectRuleWire {
                frame: crate::data::script_to_motion_frame(point.frame),
                args: vec![LuaArgWire::Int(point.operation.code()), LuaArgWire::Num(point.x), LuaArgWire::Num(point.y)],
                command: Some("MOVEMENT_TRIAL".into()),
            }),
            func: None,
        })
    }
}

impl VisionaryApp {
    pub(super) fn movement_trial_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let Some(trial) = &self.movement_trial else { return Vec::new(); };
        if !self.verified_acmd_binding(&trial.binding) {
            return Vec::new();
        }
        let Some(kind) = super::fighter_kind_id(&trial.binding.scope.fighter) else { return Vec::new(); };
        trial.wire().map(|rule| vec![(kind, trial.slot.as_slice(), rule)]).unwrap_or_default()
    }

    pub(super) fn draw_movement_trial(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Movement test (live only)", |ui| {
            ui.weak("Experimental: one aerial attack and one costume at a time. Not saved or exported. Replay the move after each change. Do not mix with other live velocity edits on this move.");
            if let Some(trial) = &self.movement_trial {
                ui.label(format!("Active: {} / c{:02} / {} / frame {} / {:?} ({}, {})",
                    trial.binding.scope.fighter, trial.slot[0], aerial_name(trial.motion).unwrap_or("?"),
                    trial.point.frame, trial.point.operation, trial.point.x, trial.point.y));
                if ui.button("Clear movement test").clicked() {
                    self.movement_trial = None;
                    self.send_live_hitbox_rules();
                }
            } else {
                ui.weak("No active test.");
            }
            let Some((binding, _, motion)) = self.self_damage_context() else {
                ui.weak("Select a verified character and move.");
                return;
            };
            let Some(name) = aerial_name(motion) else {
                ui.weak("Select a neutral, forward, back, up or down aerial.");
                return;
            };
            ui.label(format!("Selected: {} / c{:02} / {name}", binding.scope.fighter, self.selected_costume_slot));
            let point = &mut self.movement_trial_draft;
            ui.add(egui::DragValue::new(&mut point.frame).range(2..=10000).prefix("Frame "));
            let previous = point.operation;
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut point.operation, Operation::Add, "Add velocity");
                ui.radio_value(&mut point.operation, Operation::Multiply, "Multiply (MAIN)");
                ui.radio_value(&mut point.operation, Operation::Clear, "Clear all");
                ui.radio_value(&mut point.operation, Operation::ClearThenAdd, "Clear + add");
            });
            if previous != point.operation {
                (point.x, point.y) = match point.operation {
                    Operation::Multiply => (1.0, 0.0),
                    Operation::Clear => (0.0, 0.0),
                    _ => (0.0, 2.0),
                };
            }
            if point.operation != Operation::Clear {
                let limit = if point.operation == Operation::Multiply { 3.0 } else { 5.0 };
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut point.x).range(-limit..=limit).speed(0.1).prefix("X "));
                    ui.add(egui::DragValue::new(&mut point.y).range(-limit..=limit).speed(0.1).prefix("Y "));
                });
            }
            if ui.add_enabled(point.valid(), egui::Button::new("Apply movement test")).clicked() {
                self.movement_trial = Some(Trial { binding, slot: [self.selected_costume_slot], motion, point: *point });
                self.send_live_hitbox_rules();
                self.state.status = "Movement test armed — replay the move.".into();
            }
            ui.weak("Clear + add is a sequence of two native operations, not SET_SPEED_EX. Multiplication targets the MAIN reserve; the test measures its effect.");
        });
    }
}
