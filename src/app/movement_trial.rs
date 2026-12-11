use super::VisionaryApp;
use crate::game_link::{HitboxRuleWire, InjectRuleWire, LuaArgWire, CAT_MOVEMENT_TRIAL};

use crate::movement_trial_model as model;
use crate::mod_project::MovementEdit;
pub(super) use model::Point;
use model::{Direction, Operation};

impl MovementEdit {
    fn wire(&self) -> Option<HitboxRuleWire> {
        if !self.valid() { return None; }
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
                args: vec![
                    LuaArgWire::Int(point.operation.code()), LuaArgWire::Num(point.x), LuaArgWire::Num(point.y),
                    LuaArgWire::Int(if point.direction == Direction::Facing { 1 } else { 0 }),
                    LuaArgWire::Int(if point.stall { i64::from(point.stall_start) } else { 0 }),
                    LuaArgWire::Int(if point.stall { i64::from(point.stall_end) } else { 0 }),
                ],
                command: Some("MOVEMENT_TRIAL_V2".into()),
            }),
            func: None,
        })
    }
}

impl VisionaryApp {
    pub(super) fn movement_trial_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let mut out = Vec::new();
        for edit in &self.movement_edits {
            if !self.verified_acmd_binding(&edit.binding) { continue; }
            let Some(kind) = super::fighter_kind_id(&edit.binding.scope.fighter) else { continue; };
            if self.movement_edits.iter().filter(|other| other.motion == edit.motion
                && super::fighter_kind_id(&other.binding.scope.fighter) == Some(kind)
                && other.binding.scope.slots.iter().any(|s| edit.binding.scope.slots.contains(s))).count() != 1 {
                continue;
            }
            if let Some(rule) = edit.wire() { out.push((kind, edit.binding.scope.slots.as_slice(), rule)); }
        }
        out
    }

    pub(super) fn draw_movement_trial(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Movement (saved / live)", |ui| {
            ui.weak("Live edits for the selected character and move, across its assigned costumes. Impulses on ground or in air; stall in air only. Experimental outside tested moves. Saved in the project, not standalone export.");
            let Some((binding, _, motion)) = self.self_damage_context() else {
                ui.weak("Select a verified character and move.");
                return;
            };
            if !model::valid_motion(motion) { return; }
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { return; };
            ui.label(format!("Target: {} — {}", binding.scope.key,
                binding.scope.slots.iter().map(|s| format!("c{s:02}")).collect::<Vec<_>>().join(", ")));
            let key = (binding.clone(), motion);
            let saved = self.movement_edits.iter().find(|edit|
                edit.binding == binding && edit.motion == motion).map(|edit| edit.point);
            if self.movement_trial_draft_key.as_ref() != Some(&key) {
                self.movement_trial_draft = saved.unwrap_or_default();
                self.movement_trial_draft_key = Some(key);
            }
            if let Some(saved) = saved {
                ui.label(format!("Applied: frame {} / {:?} ({}, {}) / {:?}", saved.frame, saved.operation, saved.x, saved.y, saved.direction));
                if saved.stall { ui.label(format!("Air stall: {}–{}", saved.stall_start, saved.stall_end)); }
                if ui.button("Clear movement for this character").clicked() {
                    self.movement_edits.retain(|edit| !(edit.binding == binding && edit.motion == motion));
                    self.movement_trial_draft = Default::default();
                    self.send_live_hitbox_rules();
                    self.state.status = "Movement removed for this character and move.".into();
                }
            } else {
                ui.weak("No applied movement edit for this character and move.");
            }
            let point = &mut self.movement_trial_draft;
            ui.checkbox(&mut point.stall, "Air stall (temporary gravity stop)");
            if point.stall {
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut point.stall_start).range(2..=9999).prefix("Start "));
                    ui.add(egui::DragValue::new(&mut point.stall_end).range(2..=9999).prefix("End "));
                });
                ui.weak("Inclusive frames, maximum 60. Dr. Mario cape: GRAVITY suspension. Other moves: temporarily zeroes acceleration if active; native changes may interrupt the stall. Old vertical speed is not restored.");
                if !matches!(point.operation, Operation::None | Operation::Add | Operation::SetControlX) {
                    point.operation = Operation::None;
                    point.x = 0.0;
                }
                point.y = 0.0;
            } else if point.operation == Operation::None {
                point.operation = Operation::Add;
            }
            ui.add(egui::DragValue::new(&mut point.frame).range(2..=10000).prefix("Impulse frame "));
            let previous = point.operation;
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut point.operation, Operation::Add, "Add velocity");
                ui.radio_value(&mut point.operation, Operation::SetControlX, "Set CONTROL X");
                if point.stall {
                    ui.radio_value(&mut point.operation, Operation::None, "No impulse");
                } else {
                    ui.radio_value(&mut point.operation, Operation::SetGravityY, "Set GRAVITY Y");
                    ui.radio_value(&mut point.operation, Operation::MultiplyEnergies, "Multiply CONTROL X / GRAVITY Y");
                    ui.radio_value(&mut point.operation, Operation::Clear, "Clear all");
                }
            });
            if previous != point.operation {
                (point.x, point.y) = match point.operation {
                    Operation::MultiplyEnergies => (1.0, 1.0),
                    Operation::Clear | Operation::None => (0.0, 0.0),
                    Operation::SetControlX => (1.2, 0.0),
                    _ => (0.0, 2.0),
                };
            }
            if point.stall { point.y = 0.0; }
            if matches!(point.operation, Operation::Add | Operation::SetControlX) {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut point.direction, Direction::World, "World X");
                    ui.radio_value(&mut point.direction, Direction::Facing, "Facing X");
                });
            }
            if !matches!(point.operation, Operation::Clear | Operation::None) {
                let limit = if point.operation == Operation::MultiplyEnergies { 3.0 } else { 5.0 };
                ui.horizontal(|ui| {
                    if point.operation != Operation::SetGravityY {
                        ui.add(egui::DragValue::new(&mut point.x).range(-limit..=limit).speed(0.1).prefix("X "));
                    }
                    if point.operation != Operation::SetControlX && !point.stall {
                        ui.add(egui::DragValue::new(&mut point.y).range(-limit..=limit).speed(0.1).prefix("Y "));
                    }
                });
            }
            if ui.add_enabled(point.valid(), egui::Button::new("Apply movement")).clicked() {
                let edit = MovementEdit { binding: binding.clone(), motion, point: *point };
                let conflict = self.movement_edits.iter().any(|other| other.binding != binding
                    && super::fighter_kind_id(&other.binding.scope.fighter) == Some(kind)
                    && other.motion == motion
                    && other.binding.scope.slots.iter().any(|s| binding.scope.slots.contains(s)));
                if conflict {
                    self.state.status = "Movement not applied: another character owner claims this costume and move.".into();
                } else {
                    self.movement_edits.retain(|other| !(other.binding == binding && other.motion == motion));
                    self.movement_edits.push(edit);
                    self.send_live_hitbox_rules();
                    self.state.status = "Movement applied — replay the move. Saved with the project.".into();
                }
            }
            ui.weak("Apply before switching character or move; unapplied draft changes are not saved.");
            ui.weak("Facing X: positive forward, negative backward. Multipliers always act on existing components. Required energies must be active. Stall is experimental on the cape; do not combine with other live kinetic edits.");
        });
    }
}
