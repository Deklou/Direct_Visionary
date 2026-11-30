use super::VisionaryApp;
use crate::game_link::HitboxRuleWire;
use crate::mod_project::{ShieldstunEdit, ShieldPushbackEdit};
use egui::Ui;

impl VisionaryApp {
    pub(super) fn shieldstun_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let mut rules = Vec::new();
        for edit in &self.shieldstun_edits {
            let binding = &edit.binding;
            if !self.verified_acmd_binding(binding) {
                continue;
            }
            // Never choose between overlapping saved owners for the same motion and costume.
            if self.shieldstun_edits.iter().filter(|other| {
                other.motion == edit.motion
                    && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                    && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot))
            }).count() != 1 {
                continue;
            }
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { continue; };
            if let Some(rule) = edit.wire() {
                rules.push((kind, binding.scope.slots.as_slice(), rule));
            }
        }
        rules
    }

    pub(super) fn shield_pushback_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let mut rules = Vec::new();
        for edit in &self.shield_pushback_edits {
            let binding = &edit.binding;
            if !self.verified_acmd_binding(binding) {
                continue;
            }
            // Never choose between overlapping saved owners for the same motion and costume.
            if self.shield_pushback_edits.iter().filter(|other| {
                other.motion == edit.motion
                    && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                    && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot))
            }).count() != 1 {
                continue;
            }
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { continue; };
            if let Some(rule) = edit.wire() {
                rules.push((kind, binding.scope.slots.as_slice(), rule));
            }
        }
        rules
    }

    pub(super) fn draw_shield_behavior(&mut self, ui: &mut Ui) {
        let has_attack = self.state.hitboxes.iter().any(|hitbox| hitbox.category == 0);
        let has_override = self.self_damage_context().is_some_and(|(binding, _, motion)| {
            self.shieldstun_edits.iter().any(|edit| edit.binding == binding && edit.motion == motion)
                || self.shield_pushback_edits.iter().any(|edit| edit.binding == binding && edit.motion == motion)
        });
        if !has_attack && !has_override {
            return;
        }

        ui.separator();
        super::editor_collapsing(
            ui,
            "Shield behavior",
            "Shieldstun and shield pushback for the move, and additional shield damage for the selected hitbox.",
            |ui| {
                self.draw_shieldstun(ui);
                self.draw_shield_pushback(ui);

                if has_attack {
                    if let Some(hitbox) = self.selected_hitbox
                        .and_then(|index| self.state.hitboxes.get_mut(index))
                        .filter(|hitbox| hitbox.category == 0)
                    {
                        ui.weak(format!("Selected hitbox {} (frame {})", hitbox.id, hitbox.active_start));
                        ui.add(
                            egui::DragValue::new(&mut hitbox.is_add_attack)
                                .prefix("Additional shield damage: "),
                        ).on_hover_text("Additional shield HP damage for this hitbox only.");
                    } else {
                        ui.weak("Select an attack hitbox to edit its additional shield damage.");
                    }
                }
            },
        );
    }

    fn draw_shieldstun(&mut self, ui: &mut Ui) {
        let Some((binding, _, motion)) = self.self_damage_context() else {
            if self.state.hitboxes.iter().any(|hitbox| hitbox.category == 0) {
                ui.weak("Shieldstun unavailable: select a verified character and move.");
            }
            return;
        };
        let original = self.shieldstun_edits.iter()
            .find(|edit| edit.binding == binding && edit.motion == motion)
            .map(|edit| edit.multiplier);
        let has_attack = self.state.hitboxes.iter().any(|hitbox| {
            hitbox.category == 0 && matches!(hitbox.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
        });
        if !has_attack && original.is_none() {
            return;
        }

        ui.weak("All supported hitboxes of this move");
        let mut enabled = original.is_some();
        let mut multiplier = original.unwrap_or(1.0);
        let mut changed = ui.add_enabled(
            has_attack || enabled,
            egui::Checkbox::new(&mut enabled, "Override shieldstun multiplier"),
        ).changed();
        changed |= ui.add_enabled(
            enabled,
            egui::DragValue::new(&mut multiplier)
                .range(0.1..=100.0).speed(0.05).max_decimals(3).suffix("×"),
        ).changed();
        ui.weak("Absolute multiplier for all supported attack phases; overrides native shield setoff calls. Disable to use the game's values on the next playback. Live only.");
        if !changed {
            return;
        }
        let edit = ShieldstunEdit { binding: binding.clone(), motion, multiplier };
        if enabled && edit.wire().is_none() {
            self.state.status = "Invalid shieldstun multiplier or target.".into();
            return;
        }
        self.shieldstun_edits.retain(|other| !(other.binding == binding && other.motion == motion));
        if enabled {
            self.shieldstun_edits.push(edit);
        }
        self.send_live_hitbox_rules();
        self.state.status = "Shieldstun rule updated — replay the move to test.".into();
    }

    fn draw_shield_pushback(&mut self, ui: &mut Ui) {
        let Some((binding, _, motion)) = self.self_damage_context() else {
            if self.state.hitboxes.iter().any(|hitbox| hitbox.category == 0) {
                ui.weak("Shield pushback unavailable: select a verified character and move.");
            }
            return;
        };
        let original = self.shield_pushback_edits.iter()
            .find(|edit| edit.binding == binding && edit.motion == motion)
            .map(|edit| edit.multiplier);
        let has_attack = self.state.hitboxes.iter().any(|hitbox| {
            hitbox.category == 0 && matches!(hitbox.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
        });
        if !has_attack && original.is_none() {
            return;
        }

        let mut enabled = original.is_some();
        let mut multiplier = original.unwrap_or(1.0);
        let mut changed = ui.add_enabled(
            has_attack || enabled,
            egui::Checkbox::new(&mut enabled, "Override shield pushback multiplier"),
        ).changed();
        changed |= ui.add_enabled(
            enabled,
            egui::DragValue::new(&mut multiplier)
                .range(0.0..=100.0).speed(0.05).max_decimals(3).suffix("×"),
        ).changed();
        ui.weak("Scales the defender's native horizontal recoil after shieldstun is calculated. 0 removes the initial recoil; 1 preserves it. Direct fighter hits only. Live only.");
        if !changed {
            return;
        }
        let edit = ShieldPushbackEdit { binding: binding.clone(), motion, multiplier };
        if enabled && edit.wire().is_none() {
            self.state.status = "Invalid shield pushback multiplier or target.".into();
            return;
        }
        self.shield_pushback_edits.retain(|other| !(other.binding == binding && other.motion == motion));
        if enabled {
            self.shield_pushback_edits.push(edit);
        }
        self.send_live_hitbox_rules();
        self.state.status = "Shield pushback rule updated — block the move to test.".into();
    }
}
