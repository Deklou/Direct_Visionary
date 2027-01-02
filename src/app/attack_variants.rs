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
                AcmdStmt::Loop { .. } => return None,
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
