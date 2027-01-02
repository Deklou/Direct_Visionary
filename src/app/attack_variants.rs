//! Native ATTACK alternatives can share both the slot and the motion frame.
//! The selector must check the original arguments as well, even at normal speed.
use super::{Hitbox, VisionaryApp};
use crate::data::{AcmdScript, AcmdStmt, ExcuteStmt};
use crate::game_link::{HbOverridesWire, HitboxRuleWire};

const AMBIGUOUS: &str =
    "These native variants share the same ATTACK. Apply the same damage to every matching variant.";
const STRUCTURAL: &str =
    "Overlapping ATTACK variants support damage edits only. Keep the original calls and timing.";

fn same_slot(a: &Hitbox, b: &Hitbox) -> bool {
    a.category == 0 && b.category == 0 && a.id == b.id && a.active_start == b.active_start
}

pub(super) fn has_variants(hits: &[Hitbox]) -> bool {
    hits.iter()
        .enumerate()
        .any(|(i, a)| hits[..i].iter().any(|b| same_slot(a, b)))
}

// A change on an unrelated slot must still use its usual collision planner.
fn touches_variants(old: &[Hitbox], new: &[Hitbox]) -> bool {
    old.iter().enumerate().any(|(i, a)| {
        old[..i].iter().any(|b| same_slot(a, b)) && {
            let this_id = |h: &&Hitbox| h.category == 0 && h.id == a.id;
            !old.iter().filter(this_id).eq(new.iter().filter(this_id))
        }
    })
}

fn same_call(a: &Hitbox, b: &Hitbox) -> bool {
    same_slot(a, b)
        && a.func == b.func
        && VisionaryApp::attack_source_signature(a) == VisionaryApp::attack_source_signature(b)
}

fn damage_only(old: &[Hitbox], new: &[Hitbox]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(p, h)| {
            if p == h {
                return true;
            }
            let mut expected = p.clone();
            expected.damage = h.damage;
            p.func == "ATTACK"
                && p.category == 0
                && p.id < 8
                && p.active_start > 0
                && p.active_end >= p.active_start
                && !p.transition.explicit()
                && h.damage.is_finite()
                && h.damage >= 0.
                && expected == *h
        })
}

pub(super) fn group_ui(ui: &mut egui::Ui, old: &[Hitbox], current: &mut [Hitbox], index: usize) {
    let Some(p) = old.get(index) else { return };
    if old.len() != current.len() || p.category != 0 || p.func != "ATTACK" {
        return;
    }
    let count = old.iter().filter(|h| same_call(p, h)).count();
    if count < 2 {
        return;
    }
    ui.label(format!(
        "{count} variants share this native ATTACK. Damage must match."
    ));
    let Some(hit) = current.get(index) else {
        return;
    };
    let damage = hit.damage;
    if damage_only(old, current) && ui.button("Apply damage to matching variants").clicked() {
        for (src, dst) in old.iter().zip(current.iter_mut()) {
            if same_call(src, p) {
                dst.damage = damage;
            }
        }
    }
}

pub(super) fn plan(
    motion: u64,
    old: &[Hitbox],
    new: &[Hitbox],
) -> Option<Result<Vec<HitboxRuleWire>, &'static str>> {
    if old == new || !touches_variants(old, new) {
        return None;
    }
    if !damage_only(old, new) {
        return Some(Err(STRUCTURAL));
    }
    let mut rules = Vec::new();
    for (i, (p, h)) in old.iter().zip(new).enumerate() {
        if p == h {
            continue;
        }
        let signature = VisionaryApp::attack_source_signature(p);
        if !signature.iter().all(|v| v.is_finite())
            || old
                .iter()
                .zip(new)
                .any(|(a, b)| same_call(a, p) && b.damage != h.damage)
        {
            return Some(Err(AMBIGUOUS));
        }
        if old[..i].iter().any(|a| same_call(a, p)) {
            continue;
        }
        let (frame_start, frame_end) = VisionaryApp::rule_frame_window(p.active_start);
        rules.push(HitboxRuleWire {
            motion,
            category: 0,
            hitbox_id: Some(p.id.into()),
            frame_start,
            frame_end,
            suppress: false,
            inject: None,
            func: Some("ATTACK_VARIANT".into()),
            overrides: Some(HbOverridesWire {
                source_attack: Some(signature),
                damage: Some(h.damage),
                ..Default::default()
            }),
        });
    }
    Some(Ok(rules))
}

// Keep the branches and clear commands where they were authored. Loops are not
// one-to-one with rows, so never guess which iteration owns the edited value.
pub(super) fn patch(original: &AcmdScript, new: &[Hitbox]) -> Option<AcmdScript> {
    fn visit(stmts: &mut [AcmdStmt], rows: &mut dyn Iterator<Item = &Hitbox>) -> Option<()> {
        for stmt in stmts {
            match stmt {
                AcmdStmt::RawBlock { body, .. } => visit(body, rows)?,
                AcmdStmt::Loop { count, body } => {
                    // One source call is shared by every iteration. Accept only
                    // a single consistent rewrite of the entire loop body.
                    for turn in 0..*count {
                        if turn == 0 {
                            visit(body, rows)?;
                        } else {
                            let mut check = body.clone();
                            visit(&mut check, rows)?;
                            if serde_json::to_value(&check).ok()? != serde_json::to_value(&*body).ok()? {
                                return None;
                            }
                        }
                    }
                }
                AcmdStmt::Excute(block) => {
                    for call in block {
                        if let ExcuteStmt::Attack(attack) = call {
                            let row = rows.next()?;
                            if row.id != attack.id || row.func != attack.func {
                                return None;
                            }
                            attack.damage = row.damage;
                        }
                    }
                }
                _ => {}
            }
        }
        Some(())
    }
    if !has_variants(new) {
        return None;
    }
    let mut old = original.editor_hitboxes();
    // Models may resolve a script bone to an equivalent skeleton name. The
    // planner has its own pristine copy for checking actual changes of bone.
    for (p, h) in old.iter_mut().zip(new) {
        p.bone_name.clone_from(&h.bone_name);
    }
    if old.iter().any(|h| !matches!(h.category, 0 | crate::data::CAT_ABS))
        || !damage_only(&old, new)
    {
        return None;
    }
    let mut out = original.clone();
    let mut rows = new.iter().filter(|h| h.category == 0);
    visit(&mut out.stmts, &mut rows)?;
    rows.next().is_none().then_some(out)
}

// Recover only records matching the previous evaluator and its generated
// script. A user-authored timing change must never be treated as a migration.
pub(crate) fn restore_variant_timing(
    records: &mut std::collections::HashMap<String, crate::data::EditRecord>,
    sources: &std::collections::HashMap<String, crate::mod_project::MoveSourceSnapshot>,
) {
    'record: for (name, record) in records {
        let saved = &record.hitboxes_pristine;
        if saved.len() != record.hitboxes.len()
            || !(has_variants(saved) || saved.iter().any(|h| h.category == crate::data::CAT_ABS && h.active_end < 9999))
        { continue; }
        let Some(source) = sources.get(name) else { continue };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let mut native = original.editor_hitboxes();
        if native.len() != saved.len() { continue; }
        for (row, old) in native.iter_mut().zip(saved) {
            row.bone_name.clone_from(&old.bone_name);
        }
        if native == *saved { continue; }
        let mut legacy = original.legacy_attack_rows();
        for (row, old) in legacy.iter_mut().zip(saved) {
            row.bone_name.clone_from(&old.bone_name);
        }
        if legacy != *saved { continue; }
        if !has_variants(&native) {
            // A throw's nominal end is metadata, not a command. Keep the saved
            // script intact, including camera calls and pre-existing catch order.
            let mut rows = record.hitboxes.clone();
            for ((before, after), edit) in saved.iter().zip(&native).zip(&mut rows) {
                if before == after { continue; }
                let mut expected = before.clone();
                expected.active_end = after.active_end;
                if expected != *after || before.category != crate::data::CAT_ABS
                    || edit.category != before.category || edit.func != before.func
                    || edit.id != before.id || edit.active_start != before.active_start
                    || edit.active_end != before.active_end
                {
                    continue 'record;
                }
                edit.active_end = after.active_end;
            }
            record.hitboxes_pristine = native;
            record.hitboxes = rows;
            continue;
        }
        if !damage_only(saved, &record.hitboxes) { continue; }
        let flat = super::rebuild_script_from_hitboxes(&original, &record.hitboxes);
        if serde_json::to_value(&flat).ok() != serde_json::to_value(&record.script).ok() { continue; }
        let mut current = native.clone();
        for (row, edit) in current.iter_mut().zip(&record.hitboxes) {
            row.damage = edit.damage;
        }
        let Some(script) = patch(&original, &current) else { continue };
        record.script = script;
        record.hitboxes_pristine = native;
        record.hitboxes = current;
    }
}
