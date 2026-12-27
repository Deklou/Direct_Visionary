use super::{draw_modified_number, OriginalNumber, VisionaryApp};
use crate::game_link::{HitboxRuleWire, InjectRuleWire, LuaArgWire, CAT_MOVEMENT_TRIAL, CAT_MOVEMENT_NATIVE_PARAM};
use crate::movement_native::{self as native, ParamEdit, Route, Value};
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
        Operation::AddControlX => "Add CONTROL X",
        Operation::AddGravityY => "Add GRAVITY Y",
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
        Operation::AddControlX => format!("F{} · Add CONTROL X {:+.2} · {:?}", p.frame, p.x, p.direction),
        Operation::AddGravityY => format!("F{} · Add GRAVITY Y {:+.2}", p.frame, p.y),
        Operation::MultiplyEnergies => format!("F{} · ×({:.2}, {:.2})", p.frame, p.x, p.y),
        Operation::Add => format!("F{} · Add ({:+.2}, {:+.2}) · {:?}", p.frame, p.x, p.y, p.direction),
    };
    if !p.stall { return impulse; }
    let mut gravity = format!("F{}–{} · Gravity {}%", p.stall_start, p.stall_end, p.gravity_percent);
    if p.keep_initial_y { gravity.push_str(" · Keep Y"); }
    if let Some(cap) = p.fall_speed_cap { gravity.push_str(&format!(" · Cap {cap:.2}")); }
    if let Some(brake) = p.horizontal_brake { gravity.push_str(&format!(" · Brake X {brake:.3}")); }
    if impulse.is_empty() { gravity } else { format!("{gravity} / {impulse}") }
}

fn wire_value(value: Value) -> LuaArgWire {
    match value { Value::Float(v) => LuaArgWire::Num(v), Value::Int(v) => LuaArgWire::Int(i64::from(v)) }
}

impl MovementEdit {
    pub(super) fn wire(&self) -> Vec<HitboxRuleWire> {
        if !self.valid() { return Vec::new(); }
        let mut rules: Vec<_> = self.points.iter().enumerate().map(|(i, p)| HitboxRuleWire {
            motion: self.motion,
            category: CAT_MOVEMENT_TRIAL,
            hitbox_id: Some(i as u64 + 1),
            suppress: false,
            frame_start: None,
            frame_end: None,
            overrides: None,
            inject: Some(InjectRuleWire {
                frame: crate::data::script_to_motion_frame(p.frame),
                args: {
                    let mut args = vec![
                    LuaArgWire::Int(p.operation.code()), LuaArgWire::Num(p.x), LuaArgWire::Num(p.y),
                    LuaArgWire::Int(if p.direction == Direction::Facing { 1 } else { 0 }),
                    LuaArgWire::Int(if p.stall { i64::from(p.stall_start) } else { 0 }),
                    LuaArgWire::Int(if p.stall { i64::from(p.stall_end) } else { 0 }),
                    LuaArgWire::Int(i64::from(p.gravity_percent)),
                    LuaArgWire::Num(p.initial_y),
                    LuaArgWire::Int(if p.once_per_airtime { 1 } else { 0 }),
                    ];
                    if p.keep_initial_y || matches!(p.operation, Operation::AddControlX | Operation::AddGravityY) {
                        args.push(LuaArgWire::Num(p.fall_speed_cap.unwrap_or(0.0)));
                        args.push(LuaArgWire::Num(p.horizontal_brake.unwrap_or(-1.0)));
                        args.push(LuaArgWire::Int(i64::from(p.keep_initial_y)));
                    } else if let Some(brake) = p.horizontal_brake {
                        args.push(LuaArgWire::Num(p.fall_speed_cap.unwrap_or(0.0)));
                        args.push(LuaArgWire::Num(brake));
                    } else if let Some(cap) = p.fall_speed_cap { args.push(LuaArgWire::Num(cap)); }
                    args
                },
                command: Some(if p.keep_initial_y || matches!(p.operation, Operation::AddControlX | Operation::AddGravityY) { "MOVEMENT_TRIAL_V6" } else if p.horizontal_brake.is_some() { "MOVEMENT_TRIAL_V5" } else if p.fall_speed_cap.is_some() { "MOVEMENT_TRIAL_V4" } else { "MOVEMENT_TRIAL_V3" }.into()),
            }),
            func: None,
        }).collect();
        rules.extend(self.native.iter().enumerate().map(|(i, p)| HitboxRuleWire {
            motion: self.motion, category: CAT_MOVEMENT_NATIVE_PARAM, hitbox_id: Some(i as u64 + 1),
            suppress: false, frame_start: None, frame_end: None, overrides: None, func: None,
            inject: Some(InjectRuleWire {
                frame: 0.0, command: Some("MOVEMENT_NATIVE_PARAM_V1".into()),
                args: vec![LuaArgWire::Int(i64::from(p.route.status)), LuaArgWire::Hash(p.route.parent),
                    LuaArgWire::Hash(p.route.child), LuaArgWire::Int(if p.route.entry { 1 } else { 0 }),
                    wire_value(p.original), wire_value(p.value)],
            }),
        }));
        if let Some(timing) = self.cape_timing {
            rules.push(HitboxRuleWire {
                motion: self.motion, category: CAT_MOVEMENT_NATIVE_PARAM,
                hitbox_id: Some(native::MAX_NATIVE_EDITS as u64 + 1),
                suppress: false, frame_start: None, frame_end: None, overrides: None, func: None,
                inject: Some(InjectRuleWire {
                    frame: 0.0, command: Some("MOVEMENT_CAPE_TIMING_V1".into()),
                    args: vec![LuaArgWire::Int(i64::from(timing.start)), LuaArgWire::Int(i64::from(timing.end))],
                }),
            });
        }
        if let Some(tuning) = self.control_tuning {
            rules.push(HitboxRuleWire {
                motion: self.motion, category: CAT_MOVEMENT_NATIVE_PARAM,
                hitbox_id: Some(native::CONTROL_TUNING_ID),
                suppress: false, frame_start: None, frame_end: None, overrides: None, func: None,
                inject: Some(InjectRuleWire {
                    frame: 0.0, command: Some("MOVEMENT_CONTROL_TUNING_V1".into()),
                    args: vec![LuaArgWire::Num(tuning.speed_mul), LuaArgWire::Num(tuning.accel_mul)],
                }),
            });
        }
        rules
    }
}

fn number(value: Option<f32>) -> String {
    value.map(|v| format!("{v:.4}")).unwrap_or_else(|| "—".into())
}

fn frame_label(raw: f32) -> String {
    let frame = raw + 1.0;
    if frame.fract() == 0.0 { format!("{frame:.0}") } else { format!("{frame:.2}") }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GravityPhase {
    first: f32,
    last: f32,
    accel: Option<f32>,
    limit: Option<f32>,
    suspended: Option<bool>,
}

fn gravity_phases(samples: &[native::Sample]) -> Vec<GravityPhase> {
    let mut phases: Vec<GravityPhase> = Vec::new();
    let mut previous_observed = false;
    for sample in samples {
        if sample.gravity_accel.is_none() && sample.gravity_limit.is_none() {
            previous_observed = false;
            continue;
        }
        let suspended = sample.energies[1].map(|energy| energy.suspended);
        if let Some(last) = phases.last_mut() {
            if previous_observed && sample.frame > last.last && sample.frame - last.last <= 1.01
                && last.accel == sample.gravity_accel && last.limit == sample.gravity_limit
                && last.suspended == suspended {
                last.last = sample.frame;
                continue;
            }
        }
        phases.push(GravityPhase { first: sample.frame, last: sample.frame,
            accel: sample.gravity_accel, limit: sample.gravity_limit, suspended });
        previous_observed = true;
    }
    phases
}

#[cfg(test)]
mod timing_tests {
    use super::*;

    #[test]
    fn standalone_probe_movement_matches_live_wire() {
        let edit = MovementEdit {
            binding: crate::cancel_rules::CancelBinding {
                scope: crate::roster::edit_scope::EditScope {
                    key: crate::roster::RosterKey::fighter("mario"),
                    fighter: "mario".into(), slots: vec![0],
                }, authored_name_id: None,
            },
            motion: 0xdde67d935,
            points: vec![Point::default()], native: Vec::new(),
            cape_timing: None, control_tuning: None,
        };
        let rules = edit.wire();
        assert_eq!(rules.len(), 1);
        let mut wire = serde_json::to_value(&rules[0]).unwrap();
        wire["fighter_kind"] = serde_json::json!(0);
        wire["costume_slots"] = serde_json::json!([0]);
        let fixture: serde_json::Value = serde_json::from_str(
            include_str!("../../plugins/slight_replica/src/standalone_probe.json")
        ).unwrap();
        assert_eq!(wire, fixture["hitbox_rules_scoped"][1]);
    }

    #[test]
    fn optional_fall_cap_preserves_old_wire_and_round_trips() {
        let binding = crate::cancel_rules::CancelBinding {
            scope: crate::roster::edit_scope::EditScope {
                key: crate::roster::RosterKey::fighter("mario"),
                fighter: "mario".into(), slots: vec![0],
            }, authored_name_id: None,
        };
        let mut edit = MovementEdit {
            binding, motion: 0xdde67d935, native: Vec::new(), cape_timing: None, control_tuning: None,
            points: vec![Point { operation: Operation::None, x: 0.0, y: 0.0,
                stall: true, gravity_percent: 50, ..Point::default() }],
        };
        assert!(edit.valid());
        let rules = edit.wire();
        let injection = rules[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("MOVEMENT_TRIAL_V3"));
        assert_eq!(injection.args.len(), 9);
        edit.points[0].fall_speed_cap = Some(0.2);
        let restored: MovementEdit = serde_json::from_str(&serde_json::to_string(&edit).unwrap()).unwrap();
        assert_eq!(restored, edit);
        let rules = restored.wire();
        let injection = rules[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("MOVEMENT_TRIAL_V4"));
        assert_eq!(injection.args.len(), 10);
        assert!(matches!(injection.args.last(), Some(LuaArgWire::Num(v)) if *v == 0.2));
        edit.points[0].horizontal_brake = Some(0.1);
        let rules = edit.wire();
        let injection = rules[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("MOVEMENT_TRIAL_V5"));
        assert_eq!(injection.args.len(), 11);
        assert!(matches!(injection.args.last(), Some(LuaArgWire::Num(v)) if *v == 0.1));
        edit.points[0].fall_speed_cap = None;
        let rules = edit.wire();
        assert!(matches!(rules[0].inject.as_ref().unwrap().args.get(9), Some(LuaArgWire::Num(v)) if *v == 0.0));
        edit.points[0].keep_initial_y = true;
        let rules = edit.wire();
        let injection = rules[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("MOVEMENT_TRIAL_V6"));
        assert_eq!(injection.args.len(), 12);
        assert!(matches!(injection.args.last(), Some(LuaArgWire::Int(1))));
        edit.points[0].keep_initial_y = false;
        edit.points[0].horizontal_brake = None;
        edit.points[0].operation = Operation::AddGravityY;
        let rules = edit.wire();
        assert_eq!(rules[0].inject.as_ref().unwrap().command.as_deref(), Some("MOVEMENT_TRIAL_V6"));
        assert!(matches!(rules[0].inject.as_ref().unwrap().args.get(10), Some(LuaArgWire::Num(v)) if *v == -1.0));
        edit.points[0].horizontal_brake = Some(0.1);
        edit.motion = 0xd2b3a620b;
        assert!(!edit.valid());
        assert!(edit.wire().is_empty());
    }

    #[test]
    fn cape_timing_round_trips_and_has_separate_wire_command() {
        let binding = crate::cancel_rules::CancelBinding {
            scope: crate::roster::edit_scope::EditScope {
                key: crate::roster::RosterKey::fighter("mario"),
                fighter: "mario".into(), slots: vec![0],
            }, authored_name_id: None,
        };
        let mut edit = MovementEdit { binding, motion: native::MARIO_CAPE,
            points: vec![], native: vec![], cape_timing: Some(native::CapeTiming { start: 8, end: 26 }), control_tuning: None };
        assert!(edit.valid());
        let restored: MovementEdit = serde_json::from_str(&serde_json::to_string(&edit).unwrap()).unwrap();
        assert_eq!(restored, edit);
        let wire = edit.wire();
        assert_eq!(wire.len(), 1);
        let injection = wire[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("MOVEMENT_CAPE_TIMING_V1"));
        assert!(matches!(injection.args.as_slice(), [LuaArgWire::Int(8), LuaArgWire::Int(26)]));
        edit.points.push(Point::default());
        assert!(!edit.valid());
        assert!(edit.wire().is_empty());
    }
    #[test]
    fn cyclone_control_only_is_saved_and_wired() {
        let binding = crate::cancel_rules::CancelBinding {
            scope: crate::roster::edit_scope::EditScope {
                key: crate::roster::RosterKey::fighter("mariod"),
                fighter: "mariod".into(), slots: vec![0, 2],
            }, authored_name_id: None,
        };
        let mut edit = MovementEdit { binding, motion: native::MARIOD_CYCLONE, points: vec![],
            native: vec![], cape_timing: None,
            control_tuning: Some(native::ControlTuning { speed_mul: 1.5, accel_mul: 2.0 }) };
        assert!(edit.valid());
        let round: MovementEdit = serde_json::from_str(&serde_json::to_string(&edit).unwrap()).unwrap();
        assert_eq!(round, edit);
        let mut project = crate::mod_project::ModProjectFile::default();
        project.fighters.entry("mariod".into()).or_default().movement.push(edit.clone());
        crate::mod_export::validate_project(&project).unwrap();
        assert!(crate::mod_export::source_project(&project).is_err());
        let rules = edit.wire();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].hitbox_id, Some(native::CONTROL_TUNING_ID));
        let injection = rules[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("MOVEMENT_CONTROL_TUNING_V1"));
        assert!(matches!(injection.args.as_slice(), [LuaArgWire::Num(x), LuaArgWire::Num(y)] if *x == 1.5 && *y == 2.0));
        edit.motion = native::MARIO_CAPE;
        assert!(edit.wire().is_empty());
    }
    #[test]
    fn observed_calls_include_native_flag_transitions() {
        assert!(observed_command("WorkModule::on_flag"));
        assert!(observed_command("WorkModule::off_flag"));
        assert!(!observed_command("WorkModule::is_flag"));
    }

    #[test]
    fn gravity_phases_do_not_invent_frames_or_merge_separate_phases() {
        let sample = |frame, accel, limit| native::Sample { frame, situation: 2, kinetic: 53,
            lr: None, x: None, y: None, pos_x: None, pos_y: None, energies: [None; 4],
            gravity_accel: Some(accel), gravity_stable: None, gravity_limit: Some(limit), control: None };
        let samples = [sample(10.0, -0.087, 1.5), sample(11.0, -0.087, 1.5),
            sample(12.0, -0.031, 1.0), sample(13.0, -0.031, 1.0),
            sample(20.0, -0.031, 1.0), sample(21.0, -0.087, 1.5)];
        let phases = gravity_phases(&samples);
        assert_eq!(phases.iter().map(|p| (p.first, p.last)).collect::<Vec<_>>(),
            vec![(10.0, 11.0), (12.0, 13.0), (20.0, 20.0), (21.0, 21.0)]);
        assert_eq!(frame_label(12.0), "13");
    }
}

fn observed_command(func: &str) -> bool {
    matches!(func, "SET_SPEED" | "SET_SPEED_EX" | "ADD_SPEED_NO_LIMIT" | "CLR_SPEED"
        | "CORRECT" | "SET_AIR" | "KineticModule::change_kinetic" | "KineticModule::add_speed"
        | "KineticModule::clear_speed_all" | "KineticModule::suspend_energy"
        | "KineticModule::resume_energy" | "KineticModule::enable_energy"
        | "KineticModule::unable_energy" | "KineticModule::set_consider_ground_friction"
        | "WorkModule::on_flag" | "WorkModule::off_flag")
}

impl VisionaryApp {
    pub(super) fn draw_native_movement(&mut self, ui: &mut egui::Ui) {
        let Some((binding, kind, motion)) = self.self_damage_context() else {
            ui.weak("Select a verified character and move.");
            return;
        };
        let slot = self.selected_costume_slot;
        ui.weak(format!("{} · {} costume(s)", binding.scope.key, binding.scope.slots.len()))
            .on_hover_text(binding.scope.slots.iter().map(|s| format!("c{s:02}")).collect::<Vec<_>>().join(", "));
        let (trace, mut rows) = self.game_link.movement_native_snapshot(kind, slot, motion);
        let saved = self.movement_edits.iter().find(|e| e.binding == binding && e.motion == motion)
            .map(|e| e.native.clone()).unwrap_or_default();
        let observed = rows.clone();
        // Saved overrides remain visible after reconnect, even without a new capture.
        for edit in &saved {
            if !rows.iter().any(|(route, _)| *route == edit.route) { rows.push((edit.route, edit.original)); }
        }
        ui.strong("Native movement");
        if rows.is_empty() {
            ui.weak(if trace.is_none() { "Play the move once to reveal its native settings." }
                else { "No editable native settings identified. Add a custom event if needed." });
        } else {
            let mut change: Option<(Route, Option<ParamEdit>)> = None;
            ui.vertical(|ui| {
                for (route, original) in rows {
                    let Some(spec) = route.spec(kind, motion) else { continue; };
                    let edit = saved.iter().find(|e| e.route == route).copied();
                    let baseline = edit.map(|e| e.original).unwrap_or(original);
                    let mut value = edit.map(|e| e.value).unwrap_or(original);
                    let changed = ui.push_id((route.status, route.parent, route.child, route.entry), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(spec.label).on_hover_text(format!("Original: {} · {}", original.display(),
                                if route.entry { "status entry" } else { "native getter" }));
                            let different = baseline != original || trace.as_ref().is_some_and(|t|
                                t.reads.iter().any(|r| Route::from_read(r) == route && r.value != baseline));
                            let changed = match (&mut value, baseline) {
                                (Value::Float(v), Value::Float(original)) =>
                                    draw_modified_number(ui, v, OriginalNumber::Value(original), |ui, v|
                                        ui.add_enabled(!different, egui::DragValue::new(v)
                                            .range(spec.min..=spec.max).speed(spec.step).max_decimals(4))).changed(),
                                (Value::Int(v), Value::Int(original)) =>
                                    draw_modified_number(ui, v, OriginalNumber::Value(original), |ui, v|
                                        ui.add_enabled(!different, egui::DragValue::new(v)
                                            .range(spec.min as i32..=spec.max as i32).speed(1.0))).changed(),
                                _ => false,
                            };
                            if ui.add_enabled(edit.is_some(), egui::Button::new("Reset").small())
                                .on_hover_text(if different { "Original differs from saved value; reset before editing again." }
                                    else { "Restore native value" }).clicked() {
                                change = Some((route, None));
                            }
                            changed
                        }).inner
                    }).inner;
                    let timing = if let Some(read) = trace.as_ref().and_then(|t| t.reads.iter()
                        .find(|r| Route::from_read(r) == route && r.value == original)) {
                        if route.entry { "On status entry".to_owned() }
                        else { format!("First read F{} · {} read(s)", frame_label(read.frame), read.count) }
                    } else if observed.iter().any(|(r, _)| *r == route) {
                        if route.entry { "On status entry · previously observed".to_owned() }
                        else { "Previously observed · replay for timing".to_owned() }
                    } else { "Saved override · replay to observe".to_owned() };
                    ui.weak(timing);
                    if changed {
                        change = Some((route, (value != baseline).then_some(ParamEdit { route, original: baseline, value })));
                    }
                }
            });
            if let Some((route, edit)) = change {
                let mut next = saved.clone();
                next.retain(|e| e.route != route);
                if let Some(edit) = edit { next.push(edit); }
                self.set_native_movement(&binding, kind, motion, next);
            }
            ui.weak("Replay the move to test changes. Parameter overrides keep native triggers.");
        }
        if !saved.is_empty() && ui.small_button("Reset native settings").clicked() {
            self.set_native_movement(&binding, kind, motion, Vec::new());
        }
        if kind == 18 && motion == native::MARIOD_CYCLONE {
            let saved = self.movement_edits.iter().find(|e| e.binding == binding && e.motion == motion)
                .and_then(|e| e.control_tuning);
            let mut tuning = saved.unwrap_or(native::ControlTuning::STOCK);
            ui.separator();
            ui.strong("Horizontal CONTROL (experimental)");
            let changed = ui.horizontal_wrapped(|ui| {
                ui.label("Speed multiplier");
                let speed = draw_modified_number(ui, &mut tuning.speed_mul,
                    OriginalNumber::Value(native::ControlTuning::STOCK.speed_mul), |ui, v|
                        ui.add(egui::DragValue::new(v).range(native::ControlTuning::MIN_MULTIPLIER..=native::ControlTuning::MAX_MULTIPLIER)
                            .speed(0.05))).changed();
                ui.label("Acceleration multiplier");
                let accel = draw_modified_number(ui, &mut tuning.accel_mul,
                    OriginalNumber::Value(native::ControlTuning::STOCK.accel_mul), |ui, v|
                        ui.add(egui::DragValue::new(v).range(native::ControlTuning::MIN_MULTIPLIER..=native::ControlTuning::MAX_MULTIPLIER)
                            .speed(0.05))).changed();
                speed || accel
            }).inner;
            if changed { self.set_control_tuning(&binding, motion, tuning); }
            if ui.add_enabled(saved.is_some(), egui::Button::new("Reset CONTROL").small()).clicked() {
                self.set_control_tuning(&binding, motion, native::ControlTuning::STOCK);
            }
            ui.weak("1.0 = native. Scales stick-controlled acceleration and speed, not impulses. End speed limit/decay remain separate.");
        }
        if kind == 0 && motion == native::MARIO_CAPE {
            let edit = self.movement_edits.iter().find(|e| e.binding == binding && e.motion == motion);
            let saved_timing = edit.and_then(|e| e.cape_timing);
            let has_custom = edit.is_some_and(|e| !e.points.is_empty());
            let mut timing = saved_timing.unwrap_or(native::CapeTiming::STOCK);
            ui.separator();
            ui.strong("Native stall timing (experimental)");
            let changed = ui.horizontal_wrapped(|ui| {
                ui.label("Start");
                let start_changed = ui.add_enabled(!has_custom, egui::DragValue::new(&mut timing.start)
                    .range(2..=timing.end - 1).prefix("F")).changed();
                ui.label("End (exclusive)");
                let end_changed = ui.add_enabled(!has_custom, egui::DragValue::new(&mut timing.end)
                    .range(timing.start + 1..=35).prefix("F")).changed();
                start_changed || end_changed
            }).inner;
            if changed { self.set_cape_timing(&binding, motion, timing); }
            if ui.add_enabled(saved_timing.is_some(), egui::Button::new("Reset timing").small()).clicked() {
                self.set_cape_timing(&binding, motion, native::CapeTiming::STOCK);
            }
            ui.weak(if has_custom { "Remove custom events on this move before changing native timing." }
                else { "Stock F12–F21 (9 frames). Replay to test. Native flag reads only; ACMD calls are unchanged." });
        }
        if let Some(trace) = trace.as_ref() {
            let phases = gravity_phases(&trace.samples);
            if !phases.is_empty() {
                egui::CollapsingHeader::new("Observed gravity phases").default_open(true).show(ui, |ui| {
                    ui.weak(if trace.rules_active {
                        "Latest capture with movement edits active."
                    } else { "Latest capture in the installed game." });
                    if trace.truncated || !trace.complete { ui.weak("Capture incomplete."); }
                    for phase in phases {
                        let frames = if phase.first == phase.last { format!("F{}", frame_label(phase.first)) }
                            else { format!("F{}–{}", frame_label(phase.first), frame_label(phase.last)) };
                        ui.label(format!("{frames} · Gravity accel {} · Fall limit {}{}", number(phase.accel), number(phase.limit),
                            if phase.suspended == Some(true) { " · suspended" } else { "" }));
                    }
                    ui.weak("Measured animation frames, not editable trigger timings.");
                });
            }
        }
        ui.collapsing("Advanced / Diagnostics", |ui| {
        if let Some(trace) = trace.as_ref() {
            if ui.small_button("Copy native capture").on_hover_text("Copy the observed parameters and physics samples as JSON.").clicked() {
                if let Ok(json) = serde_json::to_string_pretty(trace) {
                    ui.ctx().copy_text(json);
                }
            }
        }
        egui::CollapsingHeader::new("Native parameters (observed reads)").default_open(false).show(ui, |ui| {
            let Some(trace) = trace.as_ref() else {
                ui.weak("Perform this move in the connected game, then let it finish.");
                return;
            };
            ui.weak("Original getter values in the installed game. Unidentified or ambiguous parameters remain read-only.");
            if trace.reads.is_empty() {
                ui.weak("No matching parameter getter observed on this visit.");
                return;
            }
            egui::ScrollArea::vertical().id_salt("native_param_reads").max_height(155.0).show(ui, |ui| {
                egui::Grid::new("native_param_grid").num_columns(3).striped(true).show(ui, |ui| {
                    ui.strong("Parameter"); ui.strong("Value"); ui.strong("Frame"); ui.end_row();
                    let name = |hash: u64| crate::movement_native::known_name(hash).map(str::to_owned)
                        .or_else(|| self.state.labels.get(&hash).cloned()).unwrap_or_else(|| format!("{hash:#x}"));
                    for read in &trace.reads {
                        let label = if read.child == 0 { name(read.parent) }
                            else { format!("{} / {}", name(read.parent), name(read.child)) };
                        ui.label(label).on_hover_text(format!("status {:#x} · motion {:#x} · {} read(s){}",
                            read.status, read.motion, read.count, if read.changing { " · during status change" } else { "" }));
                        ui.label(match read.value {
                            crate::movement_native::Value::Float(v) => format!("{v:.6}"),
                            crate::movement_native::Value::Int(v) => v.to_string(),
                        });
                        ui.label(if read.motion == motion { format!("{:.1}", read.frame + 1.0) } else { "Entry".into() });
                        ui.end_row();
                    }
                });
            });
        });
        ui.collapsing("Physics during the move", |ui| {
            let Some(trace) = trace.as_ref() else { ui.weak("No observation yet."); return; };
            ui.weak(format!("{} samples · status {:#x}{}{}", trace.samples.len(), trace.status,
                if trace.complete { "" } else { " · partial visit" },
                if trace.truncated { " · capture limit reached" } else { "" }));
            if trace.rules_active {
                ui.weak("Movement rules active during this visit. Not a vanilla reference.");
            } else {
                ui.weak("Observed in the installed game. Other mods may affect this trace.");
            }
            let frame = crate::data::script_to_motion_frame(self.state.current_frame);
            let Some(sample) = trace.sample_at(frame) else { ui.weak("No energy sample."); return; };
            ui.weak(format!("Nearest observed frame {:.1} · kinetic {} · situation {}",
                sample.frame + 1.0, sample.kinetic, sample.situation));
            ui.label(format!("Total velocity: X {}  Y {}", number(sample.x), number(sample.y)));
            ui.label(format!("Position: X {}  Y {}", number(sample.pos_x), number(sample.pos_y)));
            egui::Grid::new("native_energy_grid").num_columns(4).striped(true).show(ui, |ui| {
                ui.strong("Energy"); ui.strong("State"); ui.strong("X"); ui.strong("Y"); ui.end_row();
                for (name, energy) in ["MOTION", "GRAVITY", "CONTROL", "STOP"].into_iter().zip(&sample.energies) {
                    ui.label(name);
                    if let Some(e) = energy {
                        ui.label(if e.suspended { "Suspended" } else if e.enabled { "Active" } else { "Disabled" });
                        ui.label(number(e.x)); ui.label(number(e.y));
                    } else { ui.weak("Unavailable"); ui.label("—"); ui.label("—"); }
                    ui.end_row();
                }
            });
            ui.label(format!("Gravity: accel {} · stable {} · limit {}",
                number(sample.gravity_accel), number(sample.gravity_stable), number(sample.gravity_limit)));
            if let Some(c) = sample.control {
                ui.label(format!("Native CONTROL: stable X {:.4} · limit X {:.4} · accel mul {:.4} · add {:.4}",
                    c.stable_x, c.limit_x, c.accel_mul, c.accel_add));
            }
            ui.weak("Move the playhead to inspect another sampled frame. These are measured states, not editable source values.");
        });
        ui.collapsing("Captured movement calls", |ui| {
            let lines = self.captures_for_selected_fighter(motion);
            let rows: Vec<_> = lines.iter().filter(|l| !l.common && observed_command(&l.func)).collect();
            if rows.is_empty() { ui.weak("No native movement call captured. Status code can bypass these wrappers."); }
            if !rows.is_empty() && ui.small_button("Copy movement calls").on_hover_text(
                "Copy observed module calls with raw animation frames and numeric arguments.").clicked() {
                let report = rows.iter().map(|line| format!(
                    "raw {:.4} / F{:.4} · {} · {:?}",
                    line.frame, line.frame + 1.0, line.func, line.args
                )).collect::<Vec<_>>().join("\n");
                ui.ctx().copy_text(report);
            }
            egui::ScrollArea::vertical().id_salt("native_movement_calls").max_height(125.0).show(ui, |ui| {
                for line in rows {
                    let args = line.args.iter().map(|arg| arg.to_source_arg().unwrap_or_else(|| format!("{arg:?}"))).collect::<Vec<_>>().join(", ");
                    ui.label(format!("F{:.1} · {}({args})", line.frame + 1.0, line.func));
                }
            });
            ui.weak("Captured Module calls may originate in status code. Only source-backed commands below are directly editable.");
        });
        });
    }

    fn set_control_tuning(&mut self, binding: &crate::cancel_rules::CancelBinding, motion: u64, tuning: native::ControlTuning) {
        let kind = super::fighter_kind_id(&binding.scope.fighter).unwrap_or(-1);
        let conflict = self.movement_edits.iter().any(|e| e.binding != *binding
            && e.motion == motion && super::fighter_kind_id(&e.binding.scope.fighter) == Some(kind)
            && e.binding.scope.slots.iter().any(|s| binding.scope.slots.contains(s)));
        if !tuning.valid(kind, motion) || (conflict && tuning != native::ControlTuning::STOCK) {
            self.state.status = "CONTROL tuning not applied: invalid or overlapping scope.".into();
            return;
        }
        let mut edit = self.movement_edits.iter().find(|e| e.binding == *binding && e.motion == motion)
            .cloned().unwrap_or_else(|| MovementEdit { binding: binding.clone(), motion,
                points: Vec::new(), native: Vec::new(), cape_timing: None, control_tuning: None });
        edit.control_tuning = (tuning != native::ControlTuning::STOCK).then_some(tuning);
        let empty = edit.points.is_empty() && edit.native.is_empty() && edit.cape_timing.is_none()
            && edit.control_tuning.is_none();
        if !empty && !edit.valid() {
            self.state.status = "CONTROL tuning not applied: invalid movement edit.".into();
            return;
        }
        self.movement_edits.retain(|e| !(e.binding == *binding && e.motion == motion));
        if !empty { self.movement_edits.push(edit); }
        self.send_live_hitbox_rules();
        self.state.status = "CONTROL tuning updated — replay the move.".into();
    }

    fn set_cape_timing(&mut self, binding: &crate::cancel_rules::CancelBinding, motion: u64, timing: native::CapeTiming) {
        let conflict = self.movement_edits.iter().any(|e| e.binding != *binding
            && e.motion == motion && super::fighter_kind_id(&e.binding.scope.fighter) == Some(0)
            && e.binding.scope.slots.iter().any(|s| binding.scope.slots.contains(s)));
        let old = self.movement_edits.iter().find(|e| e.binding == *binding && e.motion == motion);
        let points = old.map(|e| e.points.clone()).unwrap_or_default();
        let native_edits = old.map(|e| e.native.clone()).unwrap_or_default();
        let cape_timing = (timing != native::CapeTiming::STOCK).then_some(timing);
        if !timing.valid(super::fighter_kind_id(&binding.scope.fighter).unwrap_or(-1), motion)
            || (cape_timing.is_some() && (conflict || !points.is_empty())) {
            self.state.status = "Native timing not applied: invalid or conflicting scope/events.".into();
            return;
        }
        self.movement_edits.retain(|e| !(e.binding == *binding && e.motion == motion));
        if cape_timing.is_some() || !points.is_empty() || !native_edits.is_empty() {
            self.movement_edits.push(MovementEdit { binding: binding.clone(), motion, points, native: native_edits, cape_timing, control_tuning: None });
        }
        self.send_live_hitbox_rules();
        self.state.status = "Native stall timing updated — replay the move.".into();
    }

    fn set_native_movement(&mut self, binding: &crate::cancel_rules::CancelBinding, kind: i32, motion: u64, native: Vec<ParamEdit>) {
        let conflict = self.movement_edits.iter().any(|other| other.binding != *binding
            && super::fighter_kind_id(&other.binding.scope.fighter) == Some(kind) && other.motion == motion
            && other.binding.scope.slots.iter().any(|s| binding.scope.slots.contains(s)));
        if !native::valid_edits(kind, motion, &native) || (conflict && !native.is_empty()) {
            self.state.status = "Native movement not applied: invalid or overlapping scope.".into();
            return;
        }
        let old = self.movement_edits.iter().find(|e| e.binding == *binding && e.motion == motion);
        let points = old.map(|e| e.points.clone()).unwrap_or_default();
        let cape_timing = old.and_then(|e| e.cape_timing);
        let control_tuning = old.and_then(|e| e.control_tuning);
        self.movement_edits.retain(|e| !(e.binding == *binding && e.motion == motion));
        if !native.is_empty() || !points.is_empty() || cape_timing.is_some() || control_tuning.is_some() {
            self.movement_edits.push(MovementEdit { binding: binding.clone(), motion, points, native, cape_timing, control_tuning });
        }
        self.send_live_hitbox_rules();
        self.state.status = "Native movement updated — replay the move.".into();
    }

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
        ui.collapsing("Custom events", |ui| {
            let Some((binding, kind, motion)) = self.self_damage_context() else {
                ui.weak("Select a verified character and move.");
                return;
            };
            if !model::valid_motion(motion) { return; }
            let key = (binding.clone(), motion);
            let old = self.movement_edits.iter().find(|e| e.binding == binding && e.motion == motion);
            let saved = old.map(|e| e.points.clone()).unwrap_or_default();
            let cape_timing = old.and_then(|e| e.cape_timing);
            let control_tuning = old.and_then(|e| e.control_tuning);
            if self.movement_trial_draft_key.as_ref() != Some(&key) {
                self.movement_trial_draft = Draft { points: saved.clone(), selected: 0 };
                self.movement_trial_draft_key = Some(key);
            }
            let draft = &mut self.movement_trial_draft;
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("{} · {} costume(s)", binding.scope.key, binding.scope.slots.len()))
                    .on_hover_text(binding.scope.slots.iter().map(|s| format!("c{s:02}")).collect::<Vec<_>>().join(", "));
                ui.weak("Live and Export mod…").on_hover_text("Choose Apply to save these events for export. Impulses work on the ground and in the air. Gravity ranges apply only in the air.");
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
                    draw_point(ui, &mut draft.points[draft.selected], model::fall_cap_supported(kind, motion), model::horizontal_brake_supported(motion));
                }
            }

            let dirty = draft.points != saved;
            let valid = draft.points.is_empty() || (model::valid_points(&draft.points)
                && (model::fall_cap_supported(kind, motion) || draft.points.iter().all(|p| p.fall_speed_cap.is_none()))
                && (model::horizontal_brake_supported(motion) || draft.points.iter().all(|p| p.horizontal_brake.is_none())));
            if !valid { ui.weak("Invalid values or overlapping gravity ranges."); }
            let valid = valid && (cape_timing.is_none() || draft.points.is_empty());
            if cape_timing.is_some() && !draft.points.is_empty() {
                ui.weak("Reset native stall timing before adding custom events to this move.");
            }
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
                    let native = self.movement_edits.iter().find(|e| e.binding == binding && e.motion == motion)
                        .map(|e| e.native.clone()).unwrap_or_default();
                    self.movement_edits.retain(|e| !(e.binding == binding && e.motion == motion));
                    if !points.is_empty() || !native.is_empty() || cape_timing.is_some() || control_tuning.is_some() {
                        self.movement_edits.push(MovementEdit { binding: binding.clone(), motion, points, native, cape_timing, control_tuning });
                    }
                    self.send_live_hitbox_rules();
                    self.state.status = "Movement updated — replay the move.".into();
                }
            }
        });
    }
}

fn draw_point(ui: &mut egui::Ui, p: &mut Point, cap_supported: bool, brake_supported: bool) {
    let old = p.operation;
    ui.horizontal_wrapped(|ui| {
        egui::ComboBox::from_id_salt("movement_operation").selected_text(operation_name(p.operation))
            .show_ui(ui, |ui| {
                for op in [Operation::Add, Operation::SetControlX, Operation::SetGravityY,
                    Operation::AddControlX, Operation::AddGravityY, Operation::MultiplyEnergies, Operation::Clear, Operation::None] {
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
            Operation::SetControlX | Operation::AddControlX => (1.0, 0.0),
            _ => (0.0, 2.0),
        };
        if p.operation == Operation::None { p.stall = true; }
    }
    if !matches!(p.operation, Operation::None | Operation::Clear) {
        let limit = if p.operation == Operation::MultiplyEnergies { 3.0 } else { 5.0 };
        ui.horizontal_wrapped(|ui| {
            if !matches!(p.operation, Operation::SetGravityY | Operation::AddGravityY) {
                ui.add(egui::DragValue::new(&mut p.x).range(-limit..=limit).speed(0.1).prefix("X "));
            }
            if !matches!(p.operation, Operation::SetControlX | Operation::AddControlX) {
                ui.add(egui::DragValue::new(&mut p.y).range(-limit..=limit).speed(0.1).prefix("Y "));
            }
            if matches!(p.operation, Operation::Add | Operation::SetControlX | Operation::AddControlX) {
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
            ui.checkbox(&mut p.keep_initial_y, "Keep current Y").on_hover_text("Do not reset GRAVITY speed when the range starts.");
            ui.add_enabled(!p.keep_initial_y, egui::DragValue::new(&mut p.initial_y).range(-5.0..=5.0).speed(0.1).prefix("Initial Y "))
                .on_hover_text("Vertical GRAVITY speed at the beginning of the range, independent of the impulse.");
            ui.checkbox(&mut p.once_per_airtime, "Once / air").on_hover_text("Only one successful gravity range for this move per airtime; reset on landing or ledge.");
        });
        if cap_supported || p.fall_speed_cap.is_some() {
            ui.horizontal_wrapped(|ui| {
                let mut enabled = p.fall_speed_cap.is_some();
                if ui.checkbox(&mut enabled, "Fall speed cap").on_hover_text("Temporarily lower the GRAVITY energy stable and limit speeds. Also caps fast fall in common aerial attack contexts; fast fall remains active. Does not limit other energies.").changed() {
                    p.fall_speed_cap = enabled.then_some(0.5);
                }
                if let Some(cap) = &mut p.fall_speed_cap {
                    ui.add(egui::DragValue::new(cap).range(0.05..=5.0).speed(0.05).max_decimals(3));
                }
            });
        }
        if !cap_supported { ui.weak("Custom fall cap unavailable on this cape status."); }
        if brake_supported || p.horizontal_brake.is_some() {
            ui.horizontal_wrapped(|ui| {
                let mut enabled = p.horizontal_brake.is_some();
                if ui.checkbox(&mut enabled, "Horizontal brake").on_hover_text("Native CONTROL X brake during this air range; release the stick to test. Only common aerial attack contexts are supported.").changed() {
                    p.horizontal_brake = enabled.then_some(0.1);
                }
                if let Some(brake) = &mut p.horizontal_brake {
                    ui.add(egui::DragValue::new(brake).range(0.0..=1.0).speed(0.0025).max_decimals(4));
                }
            });
        }
    } else {
        p.fall_speed_cap = None;
        p.horizontal_brake = None;
        p.keep_initial_y = false;
    }
}
