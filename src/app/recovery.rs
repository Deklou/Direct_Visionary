//! Live special-fall controls; source ownership is shared with the runtime.
use super::VisionaryApp;
use crate::cancel_rules::CancelBinding;
use crate::recovery_policy::{Fall, Freefall, ManualSource, ReuseSource, Source, Special, Trigger};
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
        if let Some(error) = self.game_link.recovery_catalog_error() {
            ui.weak(error);
        }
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
        let Some(kind) = super::fighter_kind_id(&fighter) else { return; };
        let Some(motion_hash) = self.current_motion_hash() else { return; };
        let mut sources = Vec::new();
        if let Some(source) = Source::from_selection(&fighter.to_ascii_lowercase(), &motion.to_ascii_lowercase()) {
            sources.push(source);
        }
        // Project edits and locally discovered sources remain available offline.
        // Discovery itself still requires a native in-game observation.
        for edit in &self.recovery_edits {
            if let Source::Observed(observed) = edit.source {
                if observed.fighter_kind == kind && observed.motion == motion_hash
                    && edit.binding.scope.key == binding.scope.key && !sources.contains(&edit.source) {
                    sources.push(edit.source);
                }
            }
        }
        for observed in self.game_link.recovery_sources(kind, self.selected_costume_slot, motion_hash) {
            if let Some(audited) = Source::from_status(kind, observed.status) {
                if audited.motions().contains(&observed.motion) {
                    if !sources.contains(&audited) { sources.push(audited); }
                    continue;
                }
            }
            let source = Source::Observed(observed);
            if !sources.contains(&source) { sources.push(source); }
        }
        if sources.is_empty() {
            if self.game_link.supports_observed_recovery() {
                ui.weak("Automatic: no natural air exit observed yet. Play the animation in game with this costume, or use Manual air exit below.");
                ui.weak("For multi-phase moves select the animation that actually ends in fall. Forced or conditional paths may not be detected.");
            } else {
                ui.weak("Automatic: no known source for this animation and costume. Connect a compatible plugin to discover one.");
            }
        }
        if !self.game_link.supports_recovery() {
            ui.weak("Requires a compatible live plugin. Settings can be saved offline.");
        }
        let manual = ManualSource { fighter_kind: kind, motion: motion_hash };
        if manual.valid() {
            sources.push(Source::Manual(manual));
        }
        for source in sources {
            let (kind, status) = source.owner();
            ui.push_id((kind, status, source.motions().first().copied(), source.expected() == Fall::Special), |ui| {
                self.draw_recovery_source(ui, &binding, source);
            });
        }
        if manual.valid() {
            ui.separator();
            self.draw_special_reuse(ui, &binding, kind, motion_hash);
        }
    }

    fn draw_special_reuse(&mut self, ui: &mut Ui, binding: &CancelBinding, kind: i32, motion: u64) {
        ui.label(egui::RichText::new("Special reuse").strong())
            .on_hover_text("Locks selected specials when this animation is played in the air, including after a custom cancel.");
        ui.weak("Reset: ground / ledge / hitstun");
        if !self.game_link.supports_special_reuse() {
            ui.weak("Requires the updated live plugin.");
        }
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (slot, label) in [(Special::Up, "Up B"), (Special::Side, "Side B"),
                (Special::Neutral, "Neutral B"), (Special::Down, "Down B")] {
                let source = Source::Reuse(ReuseSource { fighter_kind: kind, motion, target: slot });
                let same = |edit: &RecoveryEdit| edit.source == source && &edit.binding == binding;
                let mut enabled = self.recovery_edits.iter().any(same);
                if ui.checkbox(&mut enabled, label).changed() {
                    self.recovery_edits.retain(|edit| !same(edit));
                    if enabled {
                        self.recovery_edits.push(RecoveryEdit {
                            binding: binding.clone(), source, freefall: Freefall::Native,
                            trigger: Trigger::ReuseOnAir, lock_reuse: true,
                        });
                    }
                    changed = true;
                }
            }
        });
        if changed {
            self.publish_recovery_rules();
            self.remember_last_edited_move();
            self.state.status = "Special reuse updated — replay the move to test.".into();
        }
    }

    fn draw_recovery_source(&mut self, ui: &mut Ui, binding: &CancelBinding, source: Source) {
        let key = &binding.scope.key;
        ui.label(format!("{} — {}", source.label(), binding.scope.slots.iter()
            .map(|slot| format!("c{slot:02}")).collect::<Vec<_>>().join(", ")));
        let forced = source.is_forced_descent();
        let manual = source.is_manual();
        if manual {
            ui.weak("Experimental · native cleanup not guaranteed").on_hover_text(
                "Uses the live aerial status of this animation. May interrupt native phases or leave move-specific resources. Queued exits win."
            );
            if !self.game_link.supports_manual_recovery() {
                ui.weak("Requires the updated plugin. Rule inactive with older builds.");
            }
        }
        let discovered = matches!(source, Source::Observed(_));
        if forced {
            ui.weak("Forced descent (not FALL_SPECIAL). Experimental native exit to FALL from special_hi3 only.");
            if !self.game_link.supports_forced_descent() {
                ui.weak("Requires the updated plugin. Rule inactive with older builds.");
            }
        }
        if discovered {
            ui.label(format!("Status {:#x} → {}", source.owner().1,
                if source.expected() == Fall::Special { "FALL_SPECIAL" } else { "FALL" }));
            ui.weak("Observed path · reuse not audited").on_hover_text(
                "Previously observed native path. Special reuse and native resource restrictions are not audited."
            );
            if !self.game_link.supports_observed_recovery() {
                ui.weak("This source requires the discovery-capable plugin.");
            }
        }

        let same = |edit: &RecoveryEdit| edit.source == source && &edit.binding == binding;
        let stale = |edit: &RecoveryEdit| edit.source == source
            && edit.binding.scope.key == binding.scope.key && &edit.binding != binding;
        if self.recovery_edits.iter().any(stale) {
            ui.weak("Settings for a changed target are inactive.");
            if ui.button("Remove inactive recovery settings").clicked() {
                self.recovery_edits.retain(|edit| !stale(edit));
                self.publish_recovery_rules();
                self.remember_last_edited_move();
            }
        }
        let original = self.recovery_edits.iter().find(|edit| same(edit)).cloned();
        let mut edit = original.clone().unwrap_or_else(|| RecoveryEdit {
            binding: binding.clone(), source, freefall: Freefall::Native,
            trigger: if manual { Trigger::ManualFrame(1) } else if forced { Trigger::ForcedDescent } else { Trigger::NaturalEnd },
            lock_reuse: source.reuse_slot().is_some(),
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
                    1 if manual => "Force FALL", 3 if manual => "Force FALL_SPECIAL",
                    4 if manual => "Force FALL_SPECIAL with limit",
                    1 => "Remove", 2 => "Limit", 3 => "Add", 4 => "Add with limit", _ => "Native",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut mode, 0, "Native");
                    if manual {
                        ui.selectable_value(&mut mode, 1, "Force FALL");
                        ui.selectable_value(&mut mode, 3, "Force FALL_SPECIAL");
                        ui.selectable_value(&mut mode, 4, "Force FALL_SPECIAL with limit");
                    } else if source.expected() == Fall::Special {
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
            if !manual && !matches!(edit.freefall, Freefall::Add | Freefall::AddLimited(_)) {
                edit.trigger = if forced { Trigger::ForcedDescent } else { Trigger::NaturalEnd };
            }
        }
        if let Freefall::Limit(mut frames) | Freefall::AddLimited(mut frames) = edit.freefall {
            ui.horizontal(|ui| {
                ui.label(if forced { "Active descent ticks" } else { "Active fall frames" });
                ui.add(egui::DragValue::new(&mut frames).range(1..=u16::MAX));
            }).response.on_hover_text(if forced {
                "Counts active game ticks from entry to the forced descent, independently of animation loops."
            } else { "Counts active game ticks after entering special fall; hitstop does not count." });
            edit.freefall = if mode == 2 { Freefall::Limit(frames) } else { Freefall::AddLimited(frames) };
        }
        if manual && edit.freefall != Freefall::Native {
            let (mut by_ticks, mut threshold) = match edit.trigger {
                Trigger::ManualTicks(n) => (true, n),
                Trigger::ManualFrame(n) => (false, n),
                _ => (false, 1),
            };
            let old_by_ticks = by_ticks;
            ui.horizontal(|ui| {
                ui.label("Trigger");
                ui.selectable_value(&mut by_ticks, false, "Animation frame");
                ui.selectable_value(&mut by_ticks, true, "Active ticks");
            });
            let max_frame = self.state.selected_move.as_ref().map(|m| m.frame_count)
                .filter(|&count| count > 1)
                .map(|count| count.saturating_sub(1).min(u32::from(u16::MAX)) as u16)
                .unwrap_or(u16::MAX);
            if by_ticks != old_by_ticks && !by_ticks { threshold = threshold.min(max_frame); }
            ui.horizontal(|ui| {
                ui.label(if by_ticks { "Ticks after air entry" } else { "Trigger frame" });
                let upper = if by_ticks { u16::MAX } else { max_frame.max(threshold) };
                if ui.add(egui::DragValue::new(&mut threshold).range(1..=upper)).changed() && !by_ticks {
                    threshold = threshold.min(max_frame);
                }
            });
            edit.trigger = if by_ticks { Trigger::ManualTicks(threshold) } else { Trigger::ManualFrame(threshold) };
            ui.weak("Queued transitions take priority").on_hover_text(
                "One request per observed air phase. Ticks ignore animation loops and hitstop. No retry if a competing transition interrupts the phase. Remove conflicting automatic settings first."
            );
        }
        if !manual && matches!(edit.freefall, Freefall::Add | Freefall::AddLimited(_)) {
            let max_frame = if discovered {
                // Animation frame_count includes frame zero; the last index
                // is not an early exit. Timeline extent may include ACMD edits.
                self.state.selected_move.as_ref().map(|m| m.frame_count)
                    .filter(|&count| count > 2)
                    .map(|count| count.saturating_sub(2).min(u32::from(u16::MAX)) as u16)
            } else {
                Some(source.end_frame().saturating_sub(1).max(1))
            };
            let mut custom = matches!(edit.trigger, Trigger::AtFrame(_));
            if ui.add_enabled(max_frame.is_some() || custom,
                egui::Checkbox::new(&mut custom, "Trigger at custom animation frame")).changed() {
                edit.trigger = if custom {
                    Trigger::AtFrame(40.min(max_frame.unwrap_or(40)))
                } else { Trigger::NaturalEnd };
            }
            if let Trigger::AtFrame(mut frame) = edit.trigger {
                ui.horizontal(|ui| {
                    ui.label("Trigger frame");
                    // Preserve existing values if the asset changed; do not
                    // silently alter a saved rule just by opening the move.
                    let upper = max_frame.unwrap_or(u16::MAX).max(frame);
                    if ui.add(egui::DragValue::new(&mut frame).range(1..=upper)).changed() {
                        frame = frame.min(max_frame.unwrap_or(u16::MAX));
                        edit.trigger = Trigger::AtFrame(frame);
                    }
                });
                ui.weak("An earlier exit cuts the animation short. Already queued transitions take priority; if the crossing is missed, Add applies at the natural end.");
                if discovered {
                    ui.weak("Experimental early exit: test native cleanup, landing and resource behavior.");
                    if !self.game_link.supports_observed_early_recovery() {
                        ui.weak("Custom frame requires the updated plugin. Rule inactive with older builds.");
                    }
                }
            } else if max_frame.is_none() {
                ui.weak("Animation length unavailable; custom frame cannot be set.");
            }
        }
        if edit.freefall != Freefall::Native && source.reuse_slot().is_some() {
            ui.checkbox(&mut edit.lock_reuse, "Prevent repeated Up B in the air")
                .on_hover_text("Separate reuse lock until ground, ledge or damage. Also blocks custom Up B permission while active.");
        }
        if forced { ui.weak("Remove exits on the first active tick. Limit exits after the selected ticks. Landing, ledge and queued transitions take priority."); }
        ui.weak("Special fall · Live and Export mod…").on_hover_text("Landing behavior stays native. Replay the move to try your changes in Live.");

        let replacement = (edit.freefall != Freefall::Native).then_some(edit);
        if replacement == original { return; }
        if replacement.as_ref().is_some_and(|edit| edit.wire().is_none()) {
            self.state.status = "Invalid recovery settings.".into();
            return;
        }
        if let Some(wire) = replacement.as_ref().and_then(RecoveryEdit::wire) {
            let conflict = self.recovery_edits.iter().filter(|other| !same(other))
                .filter(|other| self.current_cancel_binding(&other.binding.scope.fighter, &other.binding.scope.key)
                    .as_ref() == Some(&other.binding))
                .filter_map(RecoveryEdit::wire)
                .any(|other| !crate::recovery_policy::valid_snapshot(&[wire.clone(), other]));
            if conflict {
                self.state.status = "Conflicting recovery settings: remove the other rule first.".into();
                return;
            }
        }
        self.recovery_edits.retain(|edit| !same(edit));
        if let Some(edit) = replacement { self.recovery_edits.push(edit); }
        self.publish_recovery_rules();
        self.remember_last_edited_move();
        self.state.status = "Special fall updated — replay the move to test.".into();
    }
}
