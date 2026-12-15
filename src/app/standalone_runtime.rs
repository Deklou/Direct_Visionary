//! Experimental immutable runtime snapshot from the current project.
use super::{fighter_kind_id, rebuild_script_from_hitboxes, VisionaryApp};
use crate::cancel_rules::{self, CancelBinding};
use crate::data::EditRecord;
use crate::game_link::{HitboxRuleWire, ScopedHitboxRuleWire};
use crate::mod_project::{ModProjectFile, MoveSourceSnapshot};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashSet;

fn verify_owner(
    fighter: &str, binding: &CancelBinding, verify: &impl Fn(&CancelBinding) -> bool,
) -> Result<i32> {
    if binding.scope.fighter != fighter || binding.scope.slots.is_empty()
        || !binding.scope.slots.windows(2).all(|slots| slots[0] < slots[1])
        || !verify(binding)
    {
        bail!("{fighter}: saved costume owner cannot be verified");
    }
    fighter_kind_id(fighter).with_context(|| format!("{fighter}: unknown fighter kind"))
}

fn scoped_wire(kind: i32, slots: &[u8], rule: &HitboxRuleWire) -> Result<Value> {
    Ok(serde_json::to_value(ScopedHitboxRuleWire {
        fighter_kind: kind, costume_slots: slots, rule,
    })?)
}

/// Accept only unambiguous damage overrides. Prove that the rest of the saved script
/// matches the ordinary editor reconstruction from the original source.
fn damage_rules(record: &EditRecord, source: &MoveSourceSnapshot, motion: u64) -> Result<Vec<HitboxRuleWire>> {
    if source.body.is_empty() || record.hitboxes_pristine.is_empty() {
        bail!("missing original source or hitbox baseline");
    }
    let original = crate::acmd::parse_acmd_script(&source.body);
    let parsed = original.to_hitboxes();
    let pristine = &record.hitboxes_pristine;
    let current = &record.hitboxes;
    if parsed.len() != pristine.len() || pristine.len() != current.len() {
        bail!("added, removed or unverified hitboxes");
    }
    for (parsed, saved) in parsed.iter().zip(pristine) {
        // The editor may normalize bone labels for the viewport; damage rules never write bones.
        let mut normalized = parsed.clone();
        normalized.bone_name = saved.bone_name.clone();
        if normalized != *saved {
            bail!("saved hitbox baseline differs from source");
        }
    }
    if serde_json::to_value(rebuild_script_from_hitboxes(&original, current))?
        != serde_json::to_value(&record.script)?
    {
        bail!("non-hitbox script changes or a mismatched source");
    }
    let mut out = Vec::new();
    for (edited, original) in current.iter().zip(pristine) {
        if edited == original { continue; }
        let mut damage_only = original.clone();
        damage_only.damage = edited.damage;
        if damage_only != *edited || edited.category != 0 || edited.func != "ATTACK"
            || !edited.damage.is_finite() || edited.damage < 0.0
            || pristine.iter().filter(|hit| hit.category == 0 && hit.id == edited.id).count() != 1
            || current.iter().filter(|hit| hit.category == 0 && hit.id == edited.id).count() != 1
        {
            bail!("only damage changes on unique native ATTACK ids are supported");
        }
        // Same sparse override builder and unique-ID matching as the live editor.
        let overrides = VisionaryApp::scoped_attack_overrides(edited, original, pristine, current);
        out.push(HitboxRuleWire {
            motion, category: 0, hitbox_id: Some(edited.id as u64), suppress: false,
            frame_start: None, frame_end: None, overrides: Some(overrides),
            inject: None, func: None,
        });
    }
    Ok(out)
}

fn build_snapshot(
    project: &ModProjectFile,
    verify: impl Fn(&CancelBinding) -> bool,
    combat_rules: Vec<Value>,
) -> Result<Value> {
    if !project.roster.is_empty() {
        bail!("Roster, file edits and gameplay mechanics are not supported in this test");
    }
    let mut hitboxes = Vec::new();
    let mut cancels = Vec::new();
    let mut attack_owners = HashSet::new();
    let mut movement_owners = HashSet::new();
    let mut fighters: Vec<_> = project.fighters.iter().collect();
    fighters.sort_by(|a, b| a.0.cmp(b.0));
    for (fighter, edits) in fighters {
        if !edits.acmd.is_empty() || edits.effect_calls.values().any(|v| !v.is_empty())
            || !edits.effect_calls_full.is_empty() || !edits.sound_scripts.is_empty()
            || !edits.expression_scripts.is_empty() || !edits.live_tweaks.is_empty()
            || edits.eff.as_ref().is_some_and(|eff| !eff.is_empty()) || !edits.params.is_empty()
            || !edits.recovery_rules.is_empty() || !edits.hurtbox_geometry.is_empty()
        {
            bail!("{fighter}: project contains edits not supported by this runtime test");
        }
        let mut banks: Vec<_> = edits.scoped_acmd.iter().filter(|bank| bank.edits.has_edits()).collect();
        banks.sort_by(|a,b| a.binding.scope.slots.cmp(&b.binding.scope.slots));
        let mut bank_slots = HashSet::new();
        for bank in banks {
            let kind = verify_owner(fighter, &bank.binding, &verify)?;
            let slots = &bank.binding.scope.slots;
            if slots.iter().any(|slot| !bank_slots.insert(*slot)) {
                bail!("{fighter}: overlapping ACMD owners");
            }
            let acmd = &bank.edits;
            if acmd.effect_calls.values().any(|v| !v.is_empty()) || !acmd.effect_calls_full.is_empty()
                || !acmd.sound_scripts.is_empty() || !acmd.expression_scripts.is_empty()
            {
                bail!("{fighter}: effect, sound and expression edits are not supported in this test");
            }
            let mut moves: Vec<_> = acmd.acmd.iter().collect();
            moves.sort_by(|a,b| a.0.cmp(b.0));
            for (name, record) in moves {
                if record.fighter != *fighter || record.move_name != *name
                    || record.effective_scopes() != *slots || acmd.capture_branch_warnings.contains_key(name)
                {
                    bail!("{fighter}/{name}: ambiguous saved move owner or source");
                }
                let source = acmd.move_sources.get(name)
                    .with_context(|| format!("{fighter}/{name}: missing saved source"))?;
                let motion = VisionaryApp::motion_hash_from_name(name);
                if !crate::movement_trial_model::valid_motion(motion) {
                    bail!("{fighter}/{name}: invalid motion");
                }
                let rules = damage_rules(record, source, motion)
                    .with_context(|| format!("{fighter}/{name}"))?;
                for rule in &rules {
                    for &slot in slots {
                        if !attack_owners.insert((kind, slot, motion, rule.hitbox_id)) {
                            bail!("{fighter}/{name}: overlapping damage rules");
                        }
                    }
                    hitboxes.push(scoped_wire(kind, slots, rule)?);
                }
            }
        }
        for edit in &edits.movement {
            let kind = verify_owner(fighter, &edit.binding, &verify)?;
            let slots = &edit.binding.scope.slots;
            if !edit.valid()
                || slots.iter().any(|slot| !movement_owners.insert((kind, *slot, edit.motion)))
            {
                bail!("{fighter}: invalid or overlapping movement edit");
            }
            let wires = edit.wire();
            let expected = edit.points.len() + edit.native.len()
                + usize::from(edit.cape_timing.is_some()) + usize::from(edit.control_tuning.is_some());
            if wires.len() != expected {
                bail!("{fighter}: incomplete movement rules");
            }
            for rule in wires {
                hitboxes.push(scoped_wire(kind, slots, &rule)?);
            }
        }
        let mut moves: Vec<_> = edits.cancel_rules.iter().collect();
        moves.sort_by(|a,b| a.0.cmp(b.0));
        for (motion, rules) in moves {
            for rule in rules.iter().filter(|rule| rule.enabled) {
                let binding = rule.binding.as_ref()
                    .with_context(|| format!("{fighter}/{motion}: cancel has no saved owner"))?;
                verify_owner(fighter, binding, &verify)?;
                if !rule.valid() || motion.is_empty() {
                    bail!("{fighter}/{motion}: invalid cancel");
                }
                let wires = cancel_rules::scoped_wires(fighter, motion, std::slice::from_ref(rule), &binding.scope)
                    .map_err(anyhow::Error::msg)?;
                if wires.is_empty() || wires.iter().any(|wire| !crate::movement_trial_model::valid_motion(wire.motion)) {
                    bail!("{fighter}/{motion}: invalid cancel wire");
                }
                cancels.extend(wires);
            }
        }
    }
    cancels.sort_by(|a,b| (&a.fighter, a.motion, &a.costume_slots).cmp(&(&b.fighter, b.motion, &b.costume_slots)));
    if cancels.len() > 512 {
        bail!("cancel limit exceeded (512)");
    }
    hitboxes.extend(combat_rules);
    if hitboxes.is_empty() && cancels.is_empty() {
        bail!("no supported gameplay rules to export");
    }
    Ok(json!({
        "format_version": 1,
        "game_version": "13.0.5",
        "hitbox_rules_scoped": hitboxes,
        "cancel_rules_scoped": cancels,
    }))
}

// Each live builder may deliberately omit stale, overlapping or invalid edits.
// The offline export must refuse the entire snapshot if even one edit was omitted.
fn append_complete_family(
    out: &mut Vec<Value>,
    family: &str,
    expected: usize,
    rules: Vec<(i32, &[u8], HitboxRuleWire)>,
) -> Result<()> {
    if rules.len() != expected {
        bail!("{family}: {} of {expected} rules could be resolved; check saved owners, phases and values", rules.len());
    }
    for (kind, slots, rule) in rules {
        if kind < 0 || slots.is_empty() || !slots.windows(2).all(|pair| pair[0] < pair[1]) {
            bail!("{family}: invalid runtime owner");
        }
        out.push(scoped_wire(kind, slots, &rule)?);
    }
    Ok(())
}

impl VisionaryApp {
    pub(super) fn checked_runtime_combat_rules(&self, project: &ModProjectFile) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let fighters = || project.fighters.values();
        append_complete_family(&mut out, "Self Damage", fighters().map(|f| f.self_damage.len()).sum(),
            self.self_damage_wire_rules())?;
        append_complete_family(&mut out, "Shieldstun", fighters().map(|f| f.shieldstun.len()).sum(),
            self.shieldstun_wire_rules())?;
        append_complete_family(&mut out, "Shield Pushback", fighters().map(|f| f.shield_pushback.len()).sum(),
            self.shield_pushback_wire_rules())?;
        if fighters().flat_map(|f| &f.attacker_hitlag).any(|edit| edit.injected)
            || fighters().flat_map(|f| &f.additional_hitstun).any(|edit| edit.injected)
        {
            bail!("Hitlag and hitstun on added hitboxes are not supported in this test");
        }
        append_complete_family(&mut out, "Attacker Hitlag", fighters().map(|f| f.attacker_hitlag.len()).sum(),
            self.attacker_hitlag_wire_rules())?;
        append_complete_family(&mut out, "Additional Hitstun", fighters().map(|f| f.additional_hitstun.len()).sum(),
            self.additional_hitstun_wire_rules())?;
        if fighters().flat_map(|f| &f.animation_speed).any(|edit| !edit.valid()) {
            bail!("Animation Speed: invalid saved range");
        }
        append_complete_family(&mut out, "Animation Speed",
            fighters().flat_map(|f| &f.animation_speed).map(|edit| edit.ranges.len() * 2).sum(),
            self.animation_speed_wire_rules())?;
        Ok(out)
    }

    pub(super) fn export_runtime_rules(&mut self) {
        if self.workspace_copy_rx.is_some() || self.pending_project_move_selection.is_some()
            || self.source_mismatch_prompt.is_some()
        {
            self.state.status = "Finish loading the project before exporting runtime rules.".into();
            return;
        }
        if self.project_path.as_ref().and_then(|path| path.parent())
            .is_some_and(crate::project_hub::workspace_romfs_has_files)
        {
            self.state.status = "Runtime test does not export workspace file overlays.".into();
            return;
        }
        let project = self.build_project();
        let snapshot = match self.checked_runtime_combat_rules(&project)
            .and_then(|rules| build_snapshot(&project, |binding| self.verified_acmd_binding(binding), rules))
        {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.state.status = format!("Runtime export refused: {error:#}");
                return;
            }
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export runtime rules (test)")
            .set_file_name("runtime_rules.json")
            .add_filter("Runtime rules", &["json"])
            .save_file()
        else { return; };
        let result = serde_json::to_string_pretty(&snapshot)
            .map_err(anyhow::Error::from)
            .and_then(|text| std::fs::write(&path, text).map_err(anyhow::Error::from));
        self.state.status = match result {
            Ok(()) => format!("Runtime rules exported: {}", path.display()),
            Err(error) => format!("Runtime export failed: {error}"),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mod_project::MovementEdit;
    use crate::movement_trial_model::Point;
    use crate::roster::{edit_scope::EditScope, RosterKey};

    fn binding() -> CancelBinding {
        CancelBinding {
            scope: EditScope { key: RosterKey::fighter("mario"), fighter: "mario".into(), slots: vec![0] },
            authored_name_id: None,
        }
    }

    #[test]
    fn project_movement_and_cancel_use_the_live_wire() {
        let mut project = ModProjectFile::default();
        let edits = project.fighters.entry("mario".into()).or_default();
        edits.movement.push(MovementEdit {
            binding: binding(), motion: 0xdde67d935, points: vec![Point::default()],
            native: Vec::new(), cape_timing: None, control_tuning: None,
        });
        edits.cancel_rules.insert("attack_air_n".into(), vec![cancel_rules::CancelRule {
            enabled: true, targets: vec![cancel_rules::CancelTarget::Jump],
            start_frame: 10, end_frame: 20, binding: Some(binding()), ..Default::default()
        }]);
        let fixture: Value = serde_json::from_str(include_str!("../../plugins/slight_replica/src/standalone_probe.json")).unwrap();
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        assert_eq!(snapshot["hitbox_rules_scoped"][0], fixture["hitbox_rules_scoped"][1]);
        assert_eq!(snapshot["cancel_rules_scoped"], fixture["cancel_rules_scoped"]);
        assert!(build_snapshot(&project, |_| false, Vec::new()).is_err());
        project.fighters.get_mut("mario").unwrap().effect_calls_full.insert("attack_air_n".into(), Vec::new());
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
    }

    #[test]
    fn native_movement_export_matches_live_wire() {
        let mut project = ModProjectFile::default();
        let edit = MovementEdit {
            binding: binding(), motion: crate::movement_native::MARIO_CAPE,
            points: Vec::new(), native: Vec::new(),
            cape_timing: Some(crate::movement_native::CapeTiming { start: 8, end: 26 }),
            control_tuning: None,
        };
        let expected = scoped_wire(0, &[0], &edit.wire()[0]).unwrap();
        project.fighters.entry("mario".into()).or_default().movement.push(edit.clone());
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        assert_eq!(snapshot["hitbox_rules_scoped"], json!([expected]));
        project.fighters.get_mut("mario").unwrap().movement.push(edit);
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
    }

    #[test]
    fn incomplete_live_family_is_never_exported() {
        assert!(append_complete_family(&mut Vec::new(), "Shieldstun", 1, Vec::new()).is_err());
    }

    #[test]
    fn damage_export_matches_live_sparse_override_and_refuses_other_changes() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    macros::ATTACK(agent, 0, 0, Hash40::new("top"), 2.0, 361, 100, 0, 30, 4.0, 0.0, 8.0, 0.0, None, None, None, 1.0, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_M, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);
}
frame(agent.lua_state_agent, 5.0);
if macros::is_excute(agent) {
    AttackModule::clear_all(agent.module_accessor);
}
}
"#.into(), captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        assert_eq!(pristine.len(), 1);
        let mut current = pristine.clone();
        current[0].damage = 20.0;
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "attack_11".into(),
            script: rebuild_script_from_hitboxes(&original, &current),
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = damage_rules(&record, &source, 0x99c52257e).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(serde_json::to_value(&rules[0]).unwrap()["overrides"], json!({"damage":20.0}));
        record.hitboxes[0].angle = 45;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        assert!(damage_rules(&record, &source, 0x99c52257e).is_err());
    }
}
