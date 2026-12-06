//! Live special-fall controls; source ownership is shared with the runtime.
use super::VisionaryApp;
use crate::recovery_policy::{Fall, Freefall, Source, Trigger};
use crate::recovery_rules::{self, RecoveryEdit};
use crate::roster::RosterKey;
use egui::Ui;

impl VisionaryApp {
    pub(super) fn publish_recovery_rules(&self) {
        let wires = recovery_rules::resolved_wires(&self.recovery_edits, |binding| {
            self.current_cancel_binding(&binding.scope.fighter, &binding.scope.key)
        });
        self.game_link.send_recovery_rules(&wires);
    }

    pub(super) fn draw_recovery_section(&mut self, ui: &mut Ui) {
        let fighter = self.state.selected_fighter
            .and_then(|index| self.state.fighters.get(index))
            .map(|entry| entry.name.clone());
        let motion = self.state.selected_move.as_ref().map(|entry| entry.name.clone());
        let (Some(fighter), Some(motion)) = (fighter, motion) else { return; };
        ui.label(egui::RichText::new("Special fall").strong());
        let Some(source) = Source::from_selection(&fighter.to_ascii_lowercase(), &motion.to_ascii_lowercase()) else {
            ui.weak("Available on verified recovery sources: Wolf Side B, Mario Up B and Mario Neutral B.");
            return;
        };
        let key = self.roster.cancel_edit_target().cloned()
            .unwrap_or_else(|| RosterKey::fighter(&fighter));
        let Some(binding) = self.current_cancel_binding(&fighter, &key) else {
            ui.weak("No verified character/costume target.");
            return;
        };
        if !binding.scope.matches(&fighter, Some(self.selected_costume_slot)) {
            ui.weak("Preview a costume owned by the selected Roster edit target.");
            return;
        }
        ui.label(format!("{} — {}", source.label(), binding.scope.slots.iter()
            .map(|slot| format!("c{slot:02}")).collect::<Vec<_>>().join(", ")));
        if !self.game_link.supports_recovery() {
            ui.weak("Requires a compatible live plugin. Settings can be saved offline.");
        }

        let same = |edit: &RecoveryEdit| edit.source == source && edit.binding == binding;
        let stale = |edit: &RecoveryEdit| edit.source == source
            && edit.binding.scope.key == binding.scope.key && edit.binding != binding;
        if self.recovery_edits.iter().any(stale) {
            ui.weak("Settings for a changed target are inactive.");
            if ui.button("Remove inactive recovery settings").clicked() {
                self.recovery_edits.retain(|edit| !stale(edit));
                self.publish_recovery_rules();
            }
        }
        let original = self.recovery_edits.iter().find(|edit| same(edit)).cloned();
        let mut edit = original.clone().unwrap_or_else(|| RecoveryEdit {
            binding: binding.clone(), source, freefall: Freefall::Native,
            trigger: Trigger::NaturalEnd, lock_reuse: source.reuse_slot().is_some(),
        });

        let mut mode = match edit.freefall {
            Freefall::Native => 0,
            Freefall::Remove => 1,
            Freefall::Limit(_) => 2,
            Freefall::Add => 3,
            Freefall::AddLimited(_) => 4,
        };
        let old_mode = mode;
        ui.horizontal(|ui| {
            ui.label("Mode");
            egui::ComboBox::from_id_salt(("recovery_mode", key.as_str(), source.label()))
                .selected_text(match mode {
                    1 => "Remove", 2 => "Limit", 3 => "Add", 4 => "Add with limit", _ => "Native",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut mode, 0, "Native");
                    if source.expected() == Fall::Special {
                        ui.selectable_value(&mut mode, 1, "Remove");
                        ui.selectable_value(&mut mode, 2, "Limit");
                    } else {
                        ui.selectable_value(&mut mode, 3, "Add");
                        ui.selectable_value(&mut mode, 4, "Add with limit");
                    }
                });
        });
        if mode != old_mode {
            edit.freefall = match mode {
                1 => Freefall::Remove,
                2 => Freefall::Limit(20),
                3 => Freefall::Add,
                4 => Freefall::AddLimited(20),
                _ => Freefall::Native,
            };
            if !matches!(edit.freefall, Freefall::Add | Freefall::AddLimited(_)) {
                edit.trigger = Trigger::NaturalEnd;
            }
        }
        if let Freefall::Limit(mut frames) | Freefall::AddLimited(mut frames) = edit.freefall {
            ui.horizontal(|ui| {
                ui.label("Active fall frames");
                ui.add(egui::DragValue::new(&mut frames).range(1..=u16::MAX));
            }).response.on_hover_text("Counts active game ticks after entering special fall; hitstop does not count.");
            edit.freefall = if mode == 2 { Freefall::Limit(frames) } else { Freefall::AddLimited(frames) };
        }
        if matches!(edit.freefall, Freefall::Add | Freefall::AddLimited(_)) {
            let mut custom = matches!(edit.trigger, Trigger::AtFrame(_));
            if ui.checkbox(&mut custom, "Trigger at custom animation frame").changed() {
                edit.trigger = if custom { Trigger::AtFrame(40) } else { Trigger::NaturalEnd };
            }
            if let Trigger::AtFrame(mut frame) = edit.trigger {
                ui.horizontal(|ui| {
                    ui.label("Trigger frame");
                    ui.add(egui::DragValue::new(&mut frame).range(1..=source.end_frame() - 1));
                });
                edit.trigger = Trigger::AtFrame(frame);
                ui.weak("An earlier exit cuts the animation short. Already queued transitions take priority.");
            }
        }
        if edit.freefall != Freefall::Native && source.reuse_slot().is_some() {
            ui.checkbox(&mut edit.lock_reuse, "Prevent repeated Up B in the air")
                .on_hover_text("Separate reuse lock until ground, ledge or damage. Also blocks custom Up B permission while active.");
        }
        ui.weak("Live only. Landing behavior remains native; replay the move after editing.");

        let replacement = (edit.freefall != Freefall::Native).then_some(edit);
        if replacement == original { return; }
        if replacement.as_ref().is_some_and(|edit| edit.wire().is_none()) {
            self.state.status = "Invalid recovery settings.".into();
            return;
        }
        self.recovery_edits.retain(|edit| !same(edit));
        if let Some(edit) = replacement { self.recovery_edits.push(edit); }
        self.publish_recovery_rules();
        self.state.status = "Special fall updated — replay the move to test.".into();
    }
}
