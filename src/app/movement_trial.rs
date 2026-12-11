use super::VisionaryApp;
use crate::game_link::{HitboxRuleWire, InjectRuleWire, LuaArgWire, CAT_MOVEMENT_TRIAL};
use crate::mod_project::MovementEdit;
use crate::movement_trial_model::{self as model, Direction, Operation, Point};

#[derive(Default)]
pub(super) struct Draft {
    points: Vec<Point>,
    selected: usize,
}

fn operation_name(op: Operation) -> &'static str {
    match op {
        Operation::Add => "Add velocity",
        Operation::SetControlX => "Set CONTROL X",
        Operation::SetGravityY => "Set GRAVITY Y",
        Operation::MultiplyEnergies => "Multiply CONTROL / GRAVITY",
        Operation::Clear => "Clear all speeds",
        Operation::None => "No impulse",
    }
}

fn summary(p: Point) -> String {
    let impulse = match p.operation {
        Operation::None => String::new(),
        Operation::Clear => format!("F{} · Clear speeds", p.frame),
        Operation::SetControlX => format!("F{} · CONTROL X {:+.2} · {:?}", p.frame, p.x, p.direction),
        Operation::SetGravityY => format!("F{} · GRAVITY Y {:+.2}", p.frame, p.y),
        Operation::MultiplyEnergies => format!("F{} · ×({:.2}, {:.2})", p.frame, p.x, p.y),
        Operation::Add => format!("F{} · Add ({:+.2}, {:+.2}) · {:?}", p.frame, p.x, p.y, p.direction),
    };
    if !p.stall { return impulse; }
    let gravity = format!("F{}–{} · Gravity {}%", p.stall_start, p.stall_end, p.gravity_percent);
    if impulse.is_empty() { gravity } else { format!("{gravity} / {impulse}") }
}

impl MovementEdit {
    fn wire(&self) -> Vec<HitboxRuleWire> {
        if !self.valid() { return Vec::new(); }
        self.points.iter().enumerate().map(|(i, p)| HitboxRuleWire {
            motion: self.motion,
            category: CAT_MOVEMENT_TRIAL,
            hitbox_id: Some(i as u64 + 1),
            suppress: false,
            frame_start: None,
            frame_end: None,
            overrides: None,
            inject: Some(InjectRuleWire {
                frame: crate::data::script_to_motion_frame(p.frame),
                args: vec![
                    LuaArgWire::Int(p.operation.code()), LuaArgWire::Num(p.x), LuaArgWire::Num(p.y),
                    LuaArgWire::Int(if p.direction == Direction::Facing { 1 } else { 0 }),
                    LuaArgWire::Int(if p.stall { i64::from(p.stall_start) } else { 0 }),
                    LuaArgWire::Int(if p.stall { i64::from(p.stall_end) } else { 0 }),
                    LuaArgWire::Int(i64::from(p.gravity_percent)),
                    LuaArgWire::Num(p.initial_y),
                    LuaArgWire::Int(if p.once_per_airtime { 1 } else { 0 }),
                ],
                command: Some("MOVEMENT_TRIAL_V3".into()),
            }),
            func: None,
        }).collect()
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
            out.extend(edit.wire().into_iter().map(|rule| (kind, edit.binding.scope.slots.as_slice(), rule)));
        }
        out
    }

    pub(super) fn draw_movement_trial(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("Movement", |ui| {
            let Some((binding, kind, motion)) = self.self_damage_context() else {
                ui.weak("Select a verified character and move.");
                return;
            };
            if !model::valid_motion(motion) { return; }
            let key = (binding.clone(), motion);
            let saved = self.movement_edits.iter().find(|e| e.binding == binding && e.motion == motion)
                .map(|e| e.points.clone()).unwrap_or_default();
            if self.movement_trial_draft_key.as_ref() != Some(&key) {
                self.movement_trial_draft = Draft { points: saved.clone(), selected: 0 };
                self.movement_trial_draft_key = Some(key);
            }
            let draft = &mut self.movement_trial_draft;
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("{} · {} costume(s)", binding.scope.key, binding.scope.slots.len()))
                    .on_hover_text(binding.scope.slots.iter().map(|s| format!("c{s:02}")).collect::<Vec<_>>().join(", "));
                ui.weak("Live / project").on_hover_text("Saved with the project after Apply. Standalone export is not supported. Ground and air impulses; gravity ranges only in air.");
            });
            ui.horizontal_wrapped(|ui| {
                let room = draft.points.len() < model::MAX_EVENTS;
                if ui.add_enabled(room, egui::Button::new("+ Impulse")).clicked() {
                    draft.points.push(Point::default());
                    draft.selected = draft.points.len() - 1;
                }
                if ui.add_enabled(room, egui::Button::new("+ Gravity")).clicked() {
                    draft.points.push(Point { operation: Operation::None, x: 0.0, y: 0.0, stall: true, ..Point::default() });
                    draft.selected = draft.points.len() - 1;
                }
                ui.weak(format!("{}/{}", draft.points.len(), model::MAX_EVENTS));
            });
            if draft.points.is_empty() {
                ui.weak("No movement events.");
            } else {
                draft.selected = draft.selected.min(draft.points.len() - 1);
                egui::ScrollArea::vertical().id_salt("movement_events").max_height(90.0).show(ui, |ui| {
                    for (i, p) in draft.points.iter().enumerate() {
                        ui.selectable_value(&mut draft.selected, i, summary(*p));
                    }
                });
                let selected = draft.selected;
                let mut remove = false;
                let mut move_to = selected;
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("Event {}", selected + 1));
                    if draft.points.len() > 1 {
                        if ui.add_enabled(selected > 0, egui::Button::new("↑").small()).on_hover_text("Move earlier in same-frame order").clicked() {
                            move_to = selected - 1;
                        }
                        if ui.add_enabled(selected + 1 < draft.points.len(), egui::Button::new("↓").small()).on_hover_text("Move later in same-frame order").clicked() {
                            move_to = selected + 1;
                        }
                    }
                    remove = ui.small_button("Remove").clicked();
                });
                if remove {
                    draft.points.remove(selected);
                    draft.selected = selected.saturating_sub(1);
                } else {
                    if move_to != selected {
                        draft.points.swap(selected, move_to);
                        draft.selected = move_to;
                    }
                    draw_point(ui, &mut draft.points[draft.selected]);
                }
            }

            let dirty = draft.points != saved;
            let valid = draft.points.is_empty() || model::valid_points(&draft.points);
            if !valid { ui.weak("Invalid values or overlapping gravity ranges."); }
            let mut apply = false;
            ui.horizontal(|ui| {
                apply = ui.add_enabled(dirty && valid, egui::Button::new("Apply")).on_hover_text("Save all events and send them to the game. Replay the move.").clicked();
                if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                    draft.points = saved.clone();
                    draft.selected = 0;
                }
                if ui.add_enabled(!draft.points.is_empty(), egui::Button::new("Clear")).on_hover_text("Remove all draft events; Apply to confirm.").clicked() {
                    draft.points.clear();
                    draft.selected = 0;
                }
                ui.weak(if dirty { "Unapplied" } else { "Saved" })
                    .on_hover_text("Apply before switching character or move; unapplied changes are not saved.");
            });
            if apply {
                let points = draft.points.clone();
                let conflict = self.movement_edits.iter().any(|other| other.binding != binding
                    && super::fighter_kind_id(&other.binding.scope.fighter) == Some(kind)
                    && other.motion == motion
                    && other.binding.scope.slots.iter().any(|s| binding.scope.slots.contains(s)));
                if conflict && !points.is_empty() {
                    self.state.status = "Movement not applied: overlapping character scope.".into();
                } else {
                    self.movement_edits.retain(|e| !(e.binding == binding && e.motion == motion));
                    if !points.is_empty() {
                        self.movement_edits.push(MovementEdit { binding: binding.clone(), motion, points });
                    }
                    self.send_live_hitbox_rules();
                    self.state.status = "Movement updated — replay the move.".into();
                }
            }
        });
    }
}

fn draw_point(ui: &mut egui::Ui, p: &mut Point) {
    let old = p.operation;
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("movement_operation").selected_text(operation_name(p.operation))
            .show_ui(ui, |ui| {
                for op in [Operation::Add, Operation::SetControlX, Operation::SetGravityY,
                    Operation::MultiplyEnergies, Operation::Clear, Operation::None] {
                    ui.selectable_value(&mut p.operation, op, operation_name(op));
                }
            });
        if p.operation != Operation::None {
            ui.add(egui::DragValue::new(&mut p.frame).range(2..=10000).prefix("F "));
        }
    });
    if old != p.operation {
        (p.x, p.y) = match p.operation {
            Operation::MultiplyEnergies => (1.0, 1.0),
            Operation::None | Operation::Clear => (0.0, 0.0),
            Operation::SetControlX => (1.0, 0.0),
            _ => (0.0, 2.0),
        };
        if p.operation == Operation::None { p.stall = true; }
    }
    if !matches!(p.operation, Operation::None | Operation::Clear) {
        let limit = if p.operation == Operation::MultiplyEnergies { 3.0 } else { 5.0 };
        ui.horizontal_wrapped(|ui| {
            if p.operation != Operation::SetGravityY {
                ui.add(egui::DragValue::new(&mut p.x).range(-limit..=limit).speed(0.1).prefix("X "));
            }
            if p.operation != Operation::SetControlX {
                ui.add(egui::DragValue::new(&mut p.y).range(-limit..=limit).speed(0.1).prefix("Y "));
            }
            if matches!(p.operation, Operation::Add | Operation::SetControlX) {
                egui::ComboBox::from_id_salt("movement_axis").selected_text(match p.direction {
                    Direction::Facing => "Facing", Direction::World => "World",
                }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut p.direction, Direction::Facing, "Facing (forward/back)");
                    ui.selectable_value(&mut p.direction, Direction::World, "World (right/left)");
                });
            }
        });
    }
    if p.operation == Operation::None {
        p.stall = true;
        ui.label("Gravity range").on_hover_text("Air only. Temporarily scale native gravity.");
    } else {
        ui.checkbox(&mut p.stall, "Gravity range").on_hover_text("Air only. Temporarily scale native gravity. New partial-gravity contexts require testing.");
    }
    if p.stall {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::DragValue::new(&mut p.stall_start).range(2..=9999).prefix("From "));
            ui.add(egui::DragValue::new(&mut p.stall_end).range(2..=9999).prefix("To "));
            ui.add(egui::DragValue::new(&mut p.gravity_percent).range(0..=100).suffix("%"))
                .on_hover_text("Gravity remaining: 0% = no gravity, 100% = original acceleration. Maximum range: 60 frames.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::DragValue::new(&mut p.initial_y).range(-5.0..=5.0).speed(0.1).prefix("Initial Y "))
                .on_hover_text("Vertical GRAVITY speed at the beginning of the range, independent of the impulse.");
            ui.checkbox(&mut p.once_per_airtime, "Once / air").on_hover_text("Only one successful gravity range for this move per airtime; reset on landing or ledge.");
        });
    }
}
