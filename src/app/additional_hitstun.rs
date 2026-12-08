use super::VisionaryApp;
use crate::cancel_rules::CancelBinding;
use crate::data::Hitbox;
use crate::game_link::HitboxRuleWire;
use crate::mod_project::AdditionalHitstunEdit;
use egui::Ui;

fn supported(hb: &Hitbox) -> bool {
    hb.category == 0 && hb.part == 0 && hb.id < 8 && hb.active_start <= hb.active_end
        && hb.func == "ATTACK"
}

fn signature(hb: &Hitbox) -> [f32; 5] {
    [hb.damage, hb.angle as f32, hb.kb_scaling as f32, hb.fkb as f32, hb.kb_base as f32]
}

fn same_phase(hb: &Hitbox, id: u32, start: u32, end: u32) -> bool {
    hb.category == 0 && hb.id == id && hb.active_start == start && hb.active_end == end
}

fn unique_phase(hitboxes: &[Hitbox], id: u32, start: u32, end: u32) -> Option<&Hitbox> {
    let mut matching = hitboxes.iter().filter(|hb|
        hb.category == 0 && hb.id == id && hb.active_start <= end && start <= hb.active_end);
    let hb = matching.next()?;
    (matching.next().is_none() && supported(hb) && same_phase(hb, id, start, end)).then_some(hb)
}

fn source_signature(pristine: &[Hitbox], id: u32, start: u32, end: u32) -> Option<[f32; 5]> {
    let source = unique_phase(pristine, id, start, end)?;
    let value = signature(source);
    if !value.iter().all(|v| v.is_finite()) { return None; }
    (pristine.iter().filter(|hb| hb.category == 0 && hb.id == id && hb.part == 0
        && hb.func == "ATTACK" && signature(hb) == value).count() == 1).then_some(value)
}

// Match the native spawn by ID and start, just like the live ATTACK editor.
fn native_phase(current: &[Hitbox], pristine: &[Hitbox], id: u32, start: u32) -> Option<(u32, [f32; 5])> {
    let mut edited = current.iter().filter(|hb|
        hb.category == 0 && hb.id == id && hb.active_start == start);
    let hit = edited.next()?;
    if edited.next().is_some() || unique_phase(current, id, start, hit.active_end).is_none() {
        return None;
    }
    let mut sources = pristine.iter().filter(|hb|
        hb.category == 0 && hb.id == id && hb.active_start == start);
    let source = sources.next()?;
    if sources.next().is_some() { return None; }
    let value = source_signature(pristine, id, start, source.active_end)?;
    if hit.active_end != source.active_end {
        VisionaryApp::attack_lifetime_rules(1, source, hit, current).ok()?;
        // Do not extend through another native spawn, even if it was edited away.
        if pristine.iter().any(|other| other.category == 0 && other.id == id
            && other.active_start > start && other.active_start <= hit.active_end) {
            return None;
        }
    }
    Some((source.active_end, value))
}

fn phase_matches(current: &[Hitbox], pristine: &[Hitbox], edit: &AdditionalHitstunEdit) -> bool {
    native_phase(current, pristine, edit.hitbox_id, edit.active_start)
        == Some((edit.active_end, edit.source_attack))
}

fn saved_phase_matches(
    records: &std::collections::HashMap<String, crate::data::EditRecord>,
    edit: &AdditionalHitstunEdit,
) -> bool {
    let mut matching = records.iter().filter(|(name, _)|
        VisionaryApp::motion_hash_from_name(name) == edit.motion);
    let Some((_, record)) = matching.next() else { return true; };
    matching.next().is_none() && phase_matches(&record.hitboxes, &record.hitboxes_pristine, edit)
}

impl VisionaryApp {
    fn saved_hitstun_phase_matches(&self, edit: &AdditionalHitstunEdit) -> bool {
        let binding = &edit.binding;
        let mut banks = self.scoped_acmd_banks.get(&binding.scope.fighter)
            .into_iter().flatten().filter(|bank| &bank.binding == binding);
        let parked = banks.next();
        if banks.next().is_some() { return false; }
        if self.active_acmd_binding.as_ref() == Some(binding) {
            if parked.is_some() { return false; }
            return self.state.edit_log.entries.get(&binding.scope.fighter)
                .is_none_or(|records| saved_phase_matches(records, edit));
        }
        parked.is_none_or(|bank| saved_phase_matches(&bank.edits.acmd, edit))
    }

    pub(super) fn additional_hitstun_wire_rules(&self) -> Vec<(i32, &[u8], HitboxRuleWire)> {
        let mut rules = Vec::new();
        let current = self.self_damage_context();
        for edit in &self.additional_hitstun_edits {
            let binding = &edit.binding;
            if !self.verified_acmd_binding(binding) { continue; }
            if self.additional_hitstun_edits.iter().filter(|other| edit.overlaps(other)
                && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot)))
                .count() != 1 { continue; }
            let valid = if current.as_ref().is_some_and(|(owner, _, motion)|
                owner == binding && *motion == edit.motion) {
                phase_matches(&self.state.hitboxes, &self.state.hitboxes_pristine, edit)
            } else {
                self.saved_hitstun_phase_matches(edit)
            };
            if !valid { continue; }
            let Some(kind) = super::fighter_kind_id(&binding.scope.fighter) else { continue; };
            if let Some(rule) = edit.wire() { rules.push((kind, binding.scope.slots.as_slice(), rule)); }
        }
        rules
    }

    pub(super) fn additional_hitstun_controls(&self, index: usize) -> Option<AdditionalHitstunControls> {
        let hb = self.state.hitboxes.get(index).filter(|hb| hb.category == 0)?;
        let (id, start, end) = (hb.id, hb.active_start, hb.active_end);
        let source = native_phase(&self.state.hitboxes, &self.state.hitboxes_pristine, id, start);
        let unique_current = unique_phase(&self.state.hitboxes, id, start, end).is_some();
        let context = self.self_damage_context().map(|(binding, _, motion)| (binding, motion));
        let original = context.as_ref().and_then(|(binding, motion)| {
            self.additional_hitstun_edits.iter().find(|edit| &edit.binding == binding
                && edit.motion == *motion && edit.hitbox_id == id
                && edit.active_start == start)
        });
        Some(AdditionalHitstunControls {
            context, id, start, end, source, unique_current,
            enabled: original.is_some(), frames: original.map_or(0.0, |edit| edit.frames),
            changed: false,
        })
    }

    pub(super) fn apply_additional_hitstun(&mut self, index: usize, controls: AdditionalHitstunControls) {
        if !controls.changed { return; }
        let AdditionalHitstunControls { context, id, start, end, source, enabled, frames, .. } = controls;
        let Some((binding, motion)) = context else { return; };
        let Some(hb) = self.state.hitboxes.get(index) else { return; };
        if !same_phase(hb, id, start, end) { return; }
        let same = |other: &AdditionalHitstunEdit| other.binding == binding
            && other.motion == motion && other.hitbox_id == id
            && other.active_start == start;
        if enabled {
            let Some((native_end, source_attack)) = source else { return; };
            let edit = AdditionalHitstunEdit {
                binding: binding.clone(), motion, hitbox_id: id, active_start: start, active_end: native_end,
                source_attack, frames: (frames * 2.0).round() / 2.0,
            };
            if !phase_matches(&self.state.hitboxes, &self.state.hitboxes_pristine, &edit)
                || edit.wire().is_none() || self.additional_hitstun_edits.iter().any(|other|
                    other.overlaps(&edit) && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                    && other.binding.scope.slots.iter().any(|slot| binding.scope.slots.contains(slot))
                    && !same(other))
            {
                self.state.status = "Invalid or ambiguous additional hitstun target.".into();
                return;
            }
            self.additional_hitstun_edits.retain(|other| !same(other));
            self.additional_hitstun_edits.push(edit);
        } else {
            self.additional_hitstun_edits.retain(|other| !same(other));
        }
        self.send_live_hitbox_rules();
        self.state.status = "Additional hitstun updated — replay the move to test.".into();
    }
}

pub(super) struct AdditionalHitstunControls {
    context: Option<(CancelBinding, u64)>,
    id: u32,
    start: u32,
    end: u32,
    source: Option<(u32, [f32; 5])>,
    unique_current: bool,
    enabled: bool,
    frames: f32,
    changed: bool,
}

impl AdditionalHitstunControls {
    pub(super) fn draw(&mut self, ui: &mut Ui, hb: &Hitbox) {
        let available = supported(hb) && self.unique_current && self.source.is_some() && self.context.is_some();
        self.changed |= ui.add_enabled(available || self.enabled,
            egui::Checkbox::new(&mut self.enabled, "Override additional hitstun"),
        ).on_hover_text("Set native additional reaction frames at ATTACK creation. Unchecked preserves the game's behavior. Later native reaction commands can override this value. Live only.").changed();
        if self.enabled {
            self.changed |= ui.add_enabled(available,
                egui::Slider::new(&mut self.frames, -40.0..=60.0).step_by(0.5).text("Additional Hitstun"),
            ).on_hover_text("Added native reaction frames, not guaranteed extra actionable frames. Can alter launch speed, animation and knockdown.").changed();
        }
        if !available {
            ui.weak("Additional hitstun requires a verified fighter and a native ATTACK spawn (ID 0–7, part 0) with an unchanged start, valid duration and unique source signature.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_signature_rejects_identical_reused_ids_and_structural_edits() {
        let original = Hitbox { id: 2, active_start: 8, active_end: 11, ..Default::default() };
        let mut later = original.clone();
        later.active_start = 16;
        later.active_end = 19;
        assert!(source_signature(&[original.clone(), later.clone()], 2, 8, 11).is_none());
        later.damage += 1.0;
        assert_eq!(source_signature(&[original.clone(), later], 2, 8, 11), Some(signature(&original)));
        let mut moved = original.clone();
        moved.active_start = 9;
        assert!(unique_phase(&[moved], 2, 8, 11).is_none());
    }

    #[test]
    fn native_spawn_accepts_duration_changes_but_not_ambiguous_or_moved_phases() {
        let original = Hitbox { id: 2, active_start: 8, active_end: 11, ..Default::default() };
        let expected = Some((11, signature(&original)));
        let mut edited = original.clone();
        edited.active_end = 14;
        edited.damage += 2.0;
        assert_eq!(native_phase(&[edited.clone()], &[original.clone()], 2, 8), expected);
        edited.active_end = 9;
        assert_eq!(native_phase(&[edited.clone()], &[original.clone()], 2, 8), expected);
        edited.active_end = 9999;
        assert!(native_phase(&[edited.clone()], &[original.clone()], 2, 8).is_none());
        edited.active_end = 14;
        let mut later = original.clone();
        later.active_start = 13;
        later.active_end = 16;
        later.damage += 1.0;
        assert!(native_phase(&[edited.clone(), later.clone()], &[original.clone(), later.clone()], 2, 8).is_none());
        assert!(native_phase(&[edited.clone()], &[original.clone(), later], 2, 8).is_none());
        edited.active_start = 9;
        assert!(native_phase(&[edited.clone()], &[original.clone()], 2, 9).is_none());
        assert!(native_phase(&[edited], &[], 2, 9).is_none());
    }
}
