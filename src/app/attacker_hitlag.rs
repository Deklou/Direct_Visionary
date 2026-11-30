use super::VisionaryApp;
use crate::game_link::HitboxRuleWire;
use crate::mod_project::AttackerHitlagEdit;
use egui::Ui;
use crate::data::Hitbox;

fn overlaps(hb: &Hitbox, id: u32, start: u32, end: u32) -> bool {
    hb.category == 0 && hb.id == id && hb.active_start <= end && start <= hb.active_end
}

fn supported_phase(hb: &Hitbox) -> bool {
    hb.category == 0 && hb.part == 0 && hb.id < 8 && hb.active_start <= hb.active_end
        && matches!(hb.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
}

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
                edit.overlaps(other)
                    && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                    && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot))
            }).count() != 1 {
                continue;
            }
            // If the current move was structurally edited, do not publish a stale
            // collision window or a rule for a now-ambiguous ID.
            if current.as_ref().is_some_and(|(owner, _, motion)| owner == binding && *motion == edit.motion) {
                let mut boxes = self.state.hitboxes.iter().filter(|hb| {
                    overlaps(hb, edit.hitbox_id, edit.active_start, edit.active_end)
                });
                let Some(hb) = boxes.next() else { continue; };
                if boxes.next().is_some() || !supported_phase(hb)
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
        let (id, start, end) = (hb.id, hb.active_start, hb.active_end);
        let unique_current = self.state.hitboxes.iter().filter(|h| overlaps(h, id, start, end)).count() == 1;
        let unique_source = self.state.hitboxes_pristine.iter().filter(|h| overlaps(h, id, start, end)).count() == 1;
        let supported = supported_phase(hb) && unique_current && unique_source;
        let context = self.self_damage_context();
        let original = context.as_ref().and_then(|(binding, _, motion)| {
            self.attacker_hitlag_edits.iter().find(|edit| {
                &edit.binding == binding && edit.motion == *motion && edit.hitbox_id == id
                    && edit.active_start == start && edit.active_end == end
            }).cloned()
        });
        let mut enabled = original.is_some();
        let mut multiplier = original.as_ref().map(|edit| edit.multiplier)
            .unwrap_or(hb.hitlag_mult.clamp(0.0, 5.0));

        ui.separator();
        ui.heading(format!("Hitlag — hitbox {id} (frames {start}–{end})"));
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
        if !supported_phase(&self.state.hitboxes[index]) {
            ui.weak("Independent attacker hitlag requires ATTACK, ID 0–7, part 0.");
        } else if !unique_current {
            ui.weak("Independent attacker hitlag unavailable: overlapping active phases for this ID.");
        } else if !unique_source {
            ui.weak("Independent attacker hitlag unavailable: no unique source phase for this ID and timing.");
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
        if enabled && (!supported || edit.wire().is_none() || self.attacker_hitlag_edits.iter().any(|other| {
            other.binding == binding && other.overlaps(&edit)
                && (other.active_start != start || other.active_end != end)
        })) {
            self.state.status = "Invalid or ambiguous attacker hitlag target.".into();
            return;
        }
        self.attacker_hitlag_edits.retain(|other| {
            !(other.binding == binding && other.motion == motion && other.hitbox_id == id
                && other.active_start == start && other.active_end == end)
        });
        if enabled { self.attacker_hitlag_edits.push(edit); }
        self.send_live_hitbox_rules();
        self.state.status = "Attacker hitlag rule updated — replay the move to test.".into();
    }
}
