use super::VisionaryApp;
use super::hitbox_lifetime::unique_added_attack_phase;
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

fn phase_matches(hitboxes: &[Hitbox], pristine: &[Hitbox], edit: &AttackerHitlagEdit) -> bool {
    if edit.injected {
        return unique_added_attack_phase(hitboxes, pristine, edit.hitbox_id, edit.active_start, edit.active_end);
    }
    let mut boxes = hitboxes.iter().filter(|hb|
        overlaps(hb, edit.hitbox_id, edit.active_start, edit.active_end));
    let Some(hb) = boxes.next() else { return false; };
    boxes.next().is_none() && supported_phase(hb)
        && hb.active_start == edit.active_start && hb.active_end == edit.active_end
}

fn saved_phase_matches(
    records: &std::collections::HashMap<String, crate::data::EditRecord>,
    edit: &AttackerHitlagEdit,
) -> bool {
    let mut matching = records.iter().filter(|(name, _)|
        VisionaryApp::motion_hash_from_name(name) == edit.motion);
    // Standalone hitlag edits need not have an ACMD edit record. Preserve their
    // existing behavior; an explicit record (including empty hitboxes) is authoritative.
    let Some((_, record)) = matching.next() else { return !edit.injected; };
    matching.next().is_none() && phase_matches(&record.hitboxes, &record.hitboxes_pristine, edit)
}

impl VisionaryApp {
    fn saved_attacker_phase_matches(&self, edit: &AttackerHitlagEdit) -> bool {
        let binding = &edit.binding;
        let mut banks = self.scoped_acmd_banks.get(&binding.scope.fighter)
            .into_iter().flatten().filter(|bank| &bank.binding == binding);
        let parked = banks.next();
        if banks.next().is_some() { return false; }

        if self.active_acmd_binding.as_ref() == Some(binding) {
            if parked.is_some() { return false; }
            return self.state.edit_log.entries.get(&binding.scope.fighter)
                .map_or(!edit.injected, |records| saved_phase_matches(records, edit));
        }
        parked.map_or(!edit.injected, |bank| saved_phase_matches(&bank.edits.acmd, edit))
    }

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
            // The currently edited phase takes precedence over its last committed record.
            // Other moves use their own verified ACMD bank, never the legacy workspace.
            let phase_valid = if current.as_ref().is_some_and(|(owner, _, motion)|
                owner == binding && *motion == edit.motion)
            {
                phase_matches(&self.state.hitboxes, &self.state.hitboxes_pristine, edit)
            } else {
                self.saved_attacker_phase_matches(edit)
            };
            if !phase_valid { continue; }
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
        let injected = unique_added_attack_phase(&self.state.hitboxes, &self.state.hitboxes_pristine, id, start, end);
        let unique_source = injected || self.state.hitboxes_pristine.iter().filter(|h| overlaps(h, id, start, end)).count() == 1;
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
            context, id, start, end, unique_current, unique_source, injected, enabled, multiplier, changed: false,
        })
    }

    pub(super) fn apply_attacker_hitlag(&mut self, index: usize, controls: AttackerHitlagControls) {
        if !controls.changed { return; }
        let AttackerHitlagControls {
            context, id, start, end, enabled, multiplier, unique_current, unique_source, injected, ..
        } = controls;
        let Some((binding, motion)) = context else { return; };
        let Some(hb) = self.state.hitboxes.get(index) else { return; };
        if (hb.id, hb.active_start, hb.active_end) != (id, start, end) { return; }
        let edit = AttackerHitlagEdit {
            injected,
            binding: binding.clone(), motion, hitbox_id: id,
            active_start: start, active_end: end, multiplier,
        };
        if enabled && (!supported_phase(hb) || !unique_current || !unique_source
            || (edit.injected && !phase_matches(&self.state.hitboxes, &self.state.hitboxes_pristine, &edit))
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
    injected: bool,
    enabled: bool,
    multiplier: f32,
    changed: bool,
}

impl AttackerHitlagControls {
    pub(super) fn draw(&mut self, ui: &mut Ui, hb: &mut Hitbox, original: super::OriginalNumber<f32>) {
        let supported = supported_phase(hb) && self.unique_current && self.unique_source;
        super::wide_slider_f32(ui, &mut hb.hitlag_mult, 0.0..=5.0, "Hitlag Mult (Victim / shared)", original)
            .on_hover_text("Native hitlag for the victim and shield behavior. Also applies to the attacker when linked.");
        self.changed |= ui.add_enabled(
            (self.context.is_some() && supported) || self.enabled,
            egui::Checkbox::new(&mut self.enabled, "Independent attacker hitlag"),
        ).on_hover_text("Set a separate absolute hitlag multiplier for the attacker on direct fighter hits. Export mod… includes this setting for verified attack phases.").changed();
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
            ui.weak("Independent attacker hitlag requires a unique source phase or an added ATTACK with a new, unique ID and finite duration.");
        }
        if self.context.is_none() {
            ui.weak("Select a verified character and move to enable independent hitlag.");
        }
    }
}
