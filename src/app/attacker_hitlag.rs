use super::VisionaryApp;
use crate::game_link::HitboxRuleWire;
use crate::mod_project::AttackerHitlagEdit;
use egui::Ui;
use crate::data::Hitbox;
use crate::cancel_rules::CancelBinding;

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

    pub(super) fn attacker_hitlag_controls(&self, index: usize) -> Option<AttackerHitlagControls> {
        let hb = self.state.hitboxes.get(index).filter(|hb| hb.category == 0)?;
        let (id, start, end) = (hb.id, hb.active_start, hb.active_end);
        let unique_current = self.state.hitboxes.iter().filter(|h| overlaps(h, id, start, end)).count() == 1;
        let unique_source = self.state.hitboxes_pristine.iter().filter(|h| overlaps(h, id, start, end)).count() == 1;
        let context = self.self_damage_context().map(|(binding, _, motion)| (binding, motion));
        let original = context.as_ref().and_then(|(binding, motion)| {
            self.attacker_hitlag_edits.iter().find(|edit| {
                &edit.binding == binding && edit.motion == *motion && edit.hitbox_id == id
                    && edit.active_start == start && edit.active_end == end
            })
        });
        let enabled = original.is_some();
        let multiplier = original.map(|edit| edit.multiplier)
            .unwrap_or(hb.hitlag_mult.clamp(0.0, 5.0));
        Some(AttackerHitlagControls {
            context, id, start, end, unique_current, unique_source, enabled, multiplier, changed: false,
        })
    }

    pub(super) fn apply_attacker_hitlag(&mut self, index: usize, controls: AttackerHitlagControls) {
        if !controls.changed { return; }
        let AttackerHitlagControls {
            context, id, start, end, enabled, multiplier, unique_current, unique_source, ..
        } = controls;
        let Some((binding, motion)) = context else { return; };
        let Some(hb) = self.state.hitboxes.get(index) else { return; };
        if (hb.id, hb.active_start, hb.active_end) != (id, start, end) { return; }
        let edit = AttackerHitlagEdit {
            binding: binding.clone(), motion, hitbox_id: id,
            active_start: start, active_end: end, multiplier,
        };
        if enabled && (!supported_phase(hb) || !unique_current || !unique_source
            || edit.wire().is_none() || self.attacker_hitlag_edits.iter().any(|other| {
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

pub(super) struct AttackerHitlagControls {
    context: Option<(CancelBinding, u64)>,
    id: u32,
    start: u32,
    end: u32,
    unique_current: bool,
    unique_source: bool,
    enabled: bool,
    multiplier: f32,
    changed: bool,
}

impl AttackerHitlagControls {
    pub(super) fn draw(&mut self, ui: &mut Ui, hb: &mut Hitbox) {
        let supported = supported_phase(hb) && self.unique_current && self.unique_source;
        super::wide_slider_f32(ui, &mut hb.hitlag_mult, 0.0..=5.0, "Hitlag Mult (Victim / shared)")
            .on_hover_text("Native hitlag for the victim and shield behavior. Also applies to the attacker when linked.");
        self.changed |= ui.add_enabled(
            (self.context.is_some() && supported) || self.enabled,
            egui::Checkbox::new(&mut self.enabled, "Independent attacker hitlag"),
        ).on_hover_text("Use a separate absolute hitlag multiplier for the attacker on direct fighter hits. Live only.").changed();
        if self.enabled {
            self.changed |= ui.add_enabled(supported && self.context.is_some(),
                egui::DragValue::new(&mut self.multiplier).range(0.0..=5.0)
                    .speed(0.05).max_decimals(3).prefix("Hitlag Mult (Attacker): "),
            ).changed();
        }
        if !supported_phase(hb) {
            ui.weak("Independent attacker hitlag requires ATTACK, ID 0–7, part 0.");
        } else if !self.unique_current {
            ui.weak("Independent attacker hitlag unavailable: overlapping active phases for this ID.");
        } else if !self.unique_source {
            ui.weak("Independent attacker hitlag unavailable: no unique source phase for this ID and timing.");
        }
        if self.context.is_none() {
            ui.weak("Select a verified character and move to enable independent hitlag.");
        }
    }
}
