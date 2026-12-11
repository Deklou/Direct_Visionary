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
    model::AERIALS.into_iter()
        .find(|name| hash40::hash40(name).0 == motion)
}

impl Trial {
    fn wire(&self) -> Option<HitboxRuleWire> {
        let name = aerial_name(self.motion)?;
        let kind = super::fighter_kind_id(&self.binding.scope.fighter)?;
        if !self.point.valid() || !model::supports_aerial(kind, name)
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
            ui.weak("Training / P1 only. Mario aerials; Luigi and Fox Nair/Uair. One move and costume at a time. Not saved or exported. Replay the move after each change. Do not mix with other live kinetic edits.");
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
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { return; };
            if !model::supports_aerial(kind, name) {
                ui.weak("This fighter/move is outside the validated probe scope.");
                return;
            }
            ui.label(format!("Selected: {} / c{:02} / {name}", binding.scope.fighter, self.selected_costume_slot));
            let point = &mut self.movement_trial_draft;
            ui.add(egui::DragValue::new(&mut point.frame).range(2..=10000).prefix("Frame "));
            let previous = point.operation;
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut point.operation, Operation::Add, "Add velocity");
                ui.radio_value(&mut point.operation, Operation::SetControlX, "Set CONTROL X");
                ui.radio_value(&mut point.operation, Operation::SetGravityY, "Set GRAVITY Y");
                ui.radio_value(&mut point.operation, Operation::MultiplyEnergies, "Multiply CONTROL X / GRAVITY Y");
                ui.radio_value(&mut point.operation, Operation::Clear, "Clear all");
            });
            if previous != point.operation {
                (point.x, point.y) = match point.operation {
                    Operation::MultiplyEnergies => (1.0, 1.0),
                    Operation::Clear => (0.0, 0.0),
                    Operation::SetControlX => (1.2, 0.0),
                    _ => (0.0, 2.0),
                };
            }
            if point.operation != Operation::Clear {
                let limit = if point.operation == Operation::MultiplyEnergies { 3.0 } else { 5.0 };
                ui.horizontal(|ui| {
                    if point.operation != Operation::SetGravityY {
                        ui.add(egui::DragValue::new(&mut point.x).range(-limit..=limit).speed(0.1).prefix("X "));
                    }
                    if point.operation != Operation::SetControlX {
                        ui.add(egui::DragValue::new(&mut point.y).range(-limit..=limit).speed(0.1).prefix("Y "));
                    }
                });
            }
            if ui.add_enabled(point.valid(), egui::Button::new("Apply movement test")).clicked() {
                self.movement_trial = Some(Trial { binding, slot: [self.selected_costume_slot], motion, point: *point });
                self.send_live_hitbox_rules();
                self.state.status = "Movement test armed — replay the move.".into();
            }
            ui.weak("X/Y setters and multipliers affect individual energies, not total velocity. X is in world coordinates. Required energies must be active.");
        });
    }
}
