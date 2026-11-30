use super::VisionaryApp;
use crate::game_link::HitboxRuleWire;
use crate::mod_project::AttackerHitlagEdit;
use egui::Ui;

impl VisionaryApp {
    pub(super) fn attacker_hitlag_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let mut rules = Vec::new();
        let current = self.self_damage_context();
        for edit in &self.attacker_hitlag_edits {
            let binding = &edit.binding;
            if !self.verified_acmd_binding(binding) {
                continue;
            }
            if self.attacker_hitlag_edits.iter().filter(|other| {
                other.motion == edit.motion && other.hitbox_id == edit.hitbox_id
                    && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                    && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot))
            }).count() != 1 {
                continue;
            }
            // If the current move was structurally edited, do not publish a stale
            // collision window or a rule for a now-ambiguous ID.
            if current.as_ref().is_some_and(|(owner, _, motion)| owner == binding && *motion == edit.motion) {
                let mut boxes = self.state.hitboxes.iter().filter(|hb| hb.category == 0 && hb.id == edit.hitbox_id);
                let Some(hb) = boxes.next() else { continue; };
                if boxes.next().is_some() || hb.part != 0
                    || !matches!(hb.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
                    || hb.active_start != edit.active_start || hb.active_end != edit.active_end
                { continue; }
            }
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { continue; };
            if let Some(rule) = edit.wire() {
                rules.push((kind, binding.scope.slots.as_slice(), rule));
            }
        }
        rules
    }

    pub(super) fn draw_attacker_hitlag(&mut self, ui: &mut Ui) {
        let Some(index) = self.selected_hitbox else { return; };
        let Some(hb) = self.state.hitboxes.get(index).filter(|hb| hb.category == 0) else { return; };
        let (id, part, start, end) = (hb.id, hb.part, hb.active_start, hb.active_end);
        let supported = part == 0 && id < 8
            && matches!(hb.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
            && self.state.hitboxes.iter().filter(|h| h.category == 0 && h.id == id).count() == 1
            && self.state.hitboxes_pristine.iter().filter(|h| h.category == 0 && h.id == id).count() == 1;
        let context = self.self_damage_context();
        let original = context.as_ref().and_then(|(binding, _, motion)| {
            self.attacker_hitlag_edits.iter().find(|edit| {
                &edit.binding == binding && edit.motion == *motion && edit.hitbox_id == id
            }).cloned()
        });
        let mut enabled = original.is_some();
        let mut multiplier = original.as_ref().map(|edit| edit.multiplier)
            .unwrap_or(hb.hitlag_mult.clamp(0.0, 5.0));

        ui.separator();
        ui.heading(format!("Hitlag — hitbox {id}"));
        super::wide_slider_f32(ui, &mut self.state.hitboxes[index].hitlag_mult,
            0.0..=5.0, "Hitlag Mult (Victim / shared)");
        let mut changed = ui.add_enabled(
            (context.is_some() && supported) || enabled,
            egui::Checkbox::new(&mut enabled, "Independent attacker hitlag"),
        ).changed();
        changed |= ui.add_enabled(enabled && supported && context.is_some(),
            egui::DragValue::new(&mut multiplier).range(0.0..=5.0)
                .speed(0.05).max_decimals(3).prefix("Hitlag Mult (Attacker): "),
        ).changed();
        ui.weak("When linked, the native value applies to both. When independent, the attacker uses its own absolute multiplier on direct fighter hits. The victim/shared value still controls native shield behavior. Live only.");
        if original.as_ref().is_some_and(|edit| edit.active_start != start || edit.active_end != end) {
            ui.weak("Hitbox timing changed. Disable and re-enable the override to update its collision window.");
        }
        if !supported {
            ui.weak("Independent attacker hitlag requires a unique existing attack ID (0–7), part 0.");
        }
        if context.is_none() {
            ui.weak("Select a verified character and move to enable independent hitlag.");
        }
        if !changed { return; }
        let Some((binding, _, motion)) = context else { return; };
        let edit = AttackerHitlagEdit {
            binding: binding.clone(), motion, hitbox_id: id,
            active_start: start, active_end: end, multiplier,
        };
        if enabled && (!supported || edit.wire().is_none()) {
            self.state.status = "Invalid or ambiguous attacker hitlag target.".into();
            return;
        }
        self.attacker_hitlag_edits.retain(|other| {
            !(other.binding == binding && other.motion == motion && other.hitbox_id == id)
        });
        if enabled { self.attacker_hitlag_edits.push(edit); }
        self.send_live_hitbox_rules();
        self.state.status = "Attacker hitlag rule updated — replay the move to test.".into();
    }
}
