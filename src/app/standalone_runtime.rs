//! Standalone ARCropolis export and immutable runtime snapshot.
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

// Check that every modified row is a modeled ordinary ATTACK, with a known source.
// Other collision families may coexist but must remain unchanged in this stage.
fn ordinary_attack(hit: &crate::data::Hitbox) -> bool {
    hit.category == 0 && matches!(hit.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW") && hit.id < 8
        && hit.wind.is_none() && hit.catch.is_none() && hit.abs.is_none()
        && hit.search.is_none() && hit.fp.is_none()
}

fn validate_attack_fields(hit: &crate::data::Hitbox) -> Result<()> {
    if !ordinary_attack(hit) || hit.active_start == 0 || hit.active_start > hit.active_end
        || ![hit.damage, hit.size, hit.offset_x, hit.offset_y, hit.offset_z,
            hit.hitlag_mult, hit.sdi_mult, hit.hitbox_attr].iter().all(|v| v.is_finite())
        || hit.capsule_end.is_some_and(|p| p.iter().any(|v| !v.is_finite()))
        || hit.damage < 0.0 || hit.size < 0.0
    {
        bail!("unsupported ATTACK fields or timing");
    }
    Ok(())
}

// The live sparse encoder deliberately leaves unknown constants untouched. That is
// correct for unchanged fields, but a newly authored unknown value must block export.
fn validate_sparse_edit(original: &crate::data::Hitbox, edited: &crate::data::Hitbox) -> Result<()> {
    let overrides = VisionaryApp::hitbox_overrides(edited, original);
    for (changed, encoded) in [
        (original.setoff_kind != edited.setoff_kind, overrides.setoff.is_some()),
        (original.lr_check != edited.lr_check, overrides.lr_check.is_some()),
        (original.situation_mask != edited.situation_mask, overrides.situation_mask.is_some()),
        (original.category_mask != edited.category_mask, overrides.category_mask.is_some()),
        (original.part_mask != edited.part_mask, overrides.part_mask.is_some()),
        (original.collision_attr != edited.collision_attr, overrides.collision_attr.is_some()),
        (original.sound_level != edited.sound_level, overrides.sound_level.is_some()),
        (original.sound_attr != edited.sound_attr, overrides.sound_attr.is_some()),
        (original.attack_region != edited.attack_region, overrides.attack_region.is_some()),
        (original.bone_name != edited.bone_name, !edited.bone_name.trim().is_empty()),
    ] {
        if changed && !encoded { bail!("unresolved edited ATTACK constant"); }
    }
    if original.hitbox_type != edited.hitbox_type || original.func != edited.func {
        bail!("unsupported hitbox type change");
    }
    Ok(())
}

// Stage 5a: native, fixed-lifetime collisions only. The shared planner already
// emits sparse overrides; never authorize fields the receiving hook ignores.
fn specialized_native(hit: &crate::data::Hitbox) -> bool {
    use crate::data::{CAT_ABS, CAT_SEARCH, CAT_ATTACK_FP};
    matches!(hit.category, 1 | 2 | CAT_ABS | CAT_SEARCH | CAT_ATTACK_FP)
}

fn validate_specialized_edit(p: &crate::data::Hitbox, h: &crate::data::Hitbox) -> Result<()> {
    use crate::data::{CAT_ABS, CAT_SEARCH, CAT_ATTACK_FP, ATTACK_FP_ARGC};
    let mut expected = p.clone();
    if p.category != h.category || p.id != h.id || p.id >= 8
        || p.active_start != h.active_start || p.active_end != h.active_end
    {
        bail!("specialized collision identity or lifetime change");
    }
    macro_rules! copy_fields {
        ($($field:ident),* $(,)?) => { $(expected.$field = h.$field.clone();)* };
    }
    match p.category {
        1 | CAT_SEARCH => {
            if h.bone_name.trim().is_empty() || h.size < 0.0
                || ![h.size, h.offset_x, h.offset_y, h.offset_z].iter().all(|v| v.is_finite())
                || h.capsule_end.is_some_and(|v| v.iter().any(|x| !x.is_finite()))
                || (h.category == 1 && p.catch.is_none())
                || (h.category == CAT_SEARCH && (p.search.is_none()
                    || p.capsule_end.is_some() != h.capsule_end.is_some()))
            {
                bail!("unsupported CATCH/SEARCH geometry or source");
            }
            copy_fields!(bone_name, size, offset_x, offset_y, offset_z, capsule_end);
        }
        2 => {
            let (Some(before), Some(after)) = (&p.wind, &h.wind) else {
                bail!("missing WIND payload");
            };
            if !before.is_valid() || !after.is_valid() || before.command != after.command
                || before.args[0] != p.id as f32 || after.args[0] != h.id as f32
                || !after.args.iter().all(|v| v.is_finite())
                || (before.has_lifetime() && before.args.last() != after.args.last())
            {
                bail!("unsupported WIND command, ID or lifetime change");
            }
            let derived = after.to_hitbox(h.active_start);
            if h.size != derived.size || h.offset_x != derived.offset_x || h.offset_y != derived.offset_y {
                bail!("WIND geometry differs from payload");
            }
            copy_fields!(wind, size, offset_x, offset_y);
        }
        CAT_ABS => {
            if p.func != "ATTACK_ABS" || p.id != 0
                || VisionaryApp::absolute_rule_key(p).is_none()
                || ![h.damage, h.hitlag_mult].iter().all(|v| v.is_finite())
                || h.damage < 0.0
            {
                bail!("unsupported ATTACK_ABS kind or payload");
            }
            copy_fields!(damage, angle, kb_scaling, fkb, kb_base, hitlag_mult,
                lr_check, collision_attr, sound_level, sound_attr, attack_region);
            validate_sparse_edit(p, h)?;
        }
        CAT_ATTACK_FP => {
            if p.func != "ATTACK_FP" || p.fp.as_ref().is_none_or(|fp| fp.args.len() != ATTACK_FP_ARGC)
                || ![h.damage, h.hitlag_mult, h.sdi_mult].iter().all(|v| v.is_finite())
                || h.damage < 0.0
            {
                bail!("unsupported ATTACK_FP payload");
            }
            copy_fields!(part, damage, angle, kb_scaling, fkb, kb_base, hitlag_mult,
                sdi_mult, is_clang, ground_or_air, is_reflectable, is_absorbable,
                collision_attr, sound_level, sound_attr, attack_region, lr_check);
            let ov = VisionaryApp::hitbox_overrides(h, p);
            for (changed, encoded) in [
                (p.collision_attr != h.collision_attr, ov.collision_attr.is_some()),
                (p.sound_level != h.sound_level, ov.sound_level.is_some()),
                (p.sound_attr != h.sound_attr, ov.sound_attr.is_some()),
                (p.attack_region != h.attack_region, ov.attack_region.is_some()),
                (p.lr_check != h.lr_check, ov.lr_check.is_some()),
            ] {
                if changed && !encoded { bail!("unresolved ATTACK_FP constant"); }
            }
        }
        _ => bail!("unsupported collision family"),
    }
    if expected != *h { bail!("specialized collision field not supported by live hook"); }
    Ok(())
}

fn validate_specialized_edits(pristine: &[crate::data::Hitbox], current: &[crate::data::Hitbox]) -> Result<(usize, usize)> {
    let unsupported = |h: &&crate::data::Hitbox| !ordinary_attack(h) && !specialized_native(h);
    if !pristine.iter().filter(unsupported).eq(current.iter().filter(unsupported)) {
        bail!("unsupported collision family change");
    }
    let mut old: Vec<_> = pristine.iter().filter(|h| specialized_native(h)).collect();
    let mut new: Vec<_> = current.iter().filter(|h| specialized_native(h)).collect();
    let identity = |h: &crate::data::Hitbox| (h.category, h.id, h.abs.as_ref().map(|a| a.kind.clone()));
    let key = |h: &&crate::data::Hitbox| (identity(h), h.active_start);
    old.sort_by_key(key);
    new.sort_by_key(key);
    if old.len() != new.len() { bail!("specialized collision addition/removal not supported"); }
    let mut count = 0;
    let mut wind_count = 0;
    for (&p, &h) in old.iter().zip(&new) {
        if key(&p) != key(&h) { bail!("specialized collision retiming or ID change"); }
        if p == h { continue; }
        if old.iter().filter(|other| identity(other) == identity(p)).count() != 1
            || new.iter().filter(|other| identity(other) == identity(p)).count() != 1
        {
            bail!("specialized collision requires a unique native ID");
        }
        validate_specialized_edit(p, h)?;
        if p.category == 2 {
            wind_count += if h.active_end < 9999 { 3 } else { 2 };
        } else {
            count += 1;
        }
    }
    Ok((count, wind_count))
}

// Only native, straight-line status and damage-reaction value edits in this lot.
fn native_hurtbox_changes(
    base: &crate::data::AcmdScript,
    edited: &crate::data::AcmdScript,
) -> Result<usize> {
    use crate::data::{AcmdStmt, ExcuteStmt, HurtTarget, HurtboxCondition};
    let mut expected = base.clone();
    let mut count = 0;
    for (before, after) in expected.stmts.iter_mut().zip(&edited.stmts) {
        if let (AcmdStmt::Excute(old), AcmdStmt::Excute(new)) = (before, after) {
            for (p, h) in old.iter_mut().zip(new) {
                if serde_json::to_value(&*p)? == serde_json::to_value(h)? { continue; }
                match (&*p, h) {
                    (ExcuteStmt::HitStatus { target: a, status: old },
                     ExcuteStmt::HitStatus { target: b, status: new }) if a == b => {
                        let key_valid = match a {
                            HurtTarget::Bone(bone) => !bone.trim().is_empty(),
                            HurtTarget::Group(index) => (0..128).contains(index),
                            HurtTarget::Whole => true,
                        };
                        if !key_valid || [old, new].iter().any(|status|
                            crate::param_labels::encode_const(crate::param_labels::HIT_STATUS, status)
                                .is_none_or(|v| !(0..=3).contains(&v)))
                        {
                            bail!("unknown native hurtbox target or status");
                        }
                    }
                    (ExcuteStmt::DamageNoReaction(a), ExcuteStmt::DamageNoReaction(b))
                        if a.command == b.command
                            && !matches!(a.condition(), HurtboxCondition::Unknown { .. })
                            && !matches!(b.condition(), HurtboxCondition::Unknown { .. }) => {}
                    _ => continue,
                }
                *p = h.clone();
                count += 1;
            }
        }
    }
    if serde_json::to_value(&expected)? != serde_json::to_value(edited)? {
        bail!("non-hitbox script changes, retiming or mismatched source");
    }
    if count > 0 && base.stmts.iter().any(|stmt|
        matches!(stmt, AcmdStmt::Loop { .. } | AcmdStmt::RawBlock { .. } | AcmdStmt::WaitLoopClear))
    {
        bail!("conditional or repeated native hurtbox edits are not supported");
    }
    Ok(count)
}

fn native_hurtbox_rules(
    original: &crate::data::AcmdScript,
    edited: &crate::data::AcmdScript,
    motion: u64,
    count: usize,
) -> Result<Vec<HitboxRuleWire>> {
    use crate::data::{HurtboxStatus, HurtboxCondition};
    if count == 0 { return Ok(Vec::new()); }
    let (old, old_pris) = original.to_hurtboxes();
    let (new, new_pris) = edited.to_hurtboxes();
    let old_conditions = original.to_hurtbox_conditions();
    let new_conditions = edited.to_hurtbox_conditions();
    if old.len() != new.len() || old_conditions.len() != new_conditions.len() || old_pris != new_pris {
        bail!("native hurtbox schedule differs from source");
    }
    for (a, b) in old.iter().zip(&new) {
        if a.target != b.target || a.active_start != b.active_start || a.active_end != b.active_end {
            bail!("native hurtbox timing or target changed");
        }
        if a.status == b.status { continue; }
        if old.iter().filter(|s| s.target == a.target && s.active_start == a.active_start).count() != 1
            || (HurtboxStatus::from_acmd_value(&b.status) != HurtboxStatus::Normal
                && (a.active_end >= 9999 || HurtboxStatus::from_acmd_value(&a.status) == HurtboxStatus::Normal))
        {
            bail!("ambiguous or unbounded native hurtbox state");
        }
    }
    for (a,b) in old_conditions.iter().zip(&new_conditions) {
        if a.active_start != b.active_start {
            bail!("native armor timing changed");
        }
        if a.condition == b.condition { continue; }
        if old_conditions.iter().filter(|s| s.active_start == a.active_start).count() != 1
            || (!matches!(b.condition, HurtboxCondition::Normal)
                && (a.active_end >= 9999 || matches!(a.condition, HurtboxCondition::Normal)))
        {
            bail!("ambiguous or unbounded native armor state");
        }
    }
    let (rules, warning) = VisionaryApp::hurtbox_rules_for(
        motion, old, old_pris, old_conditions, new, new_pris, new_conditions,
    );
    if warning.is_some() || rules.len() != count || rules.iter().any(|r|
        r.category != crate::game_link::CAT_HURT || r.suppress || r.inject.is_some()
            || r.overrides.is_none() || r.hitbox_id.is_none() || r.frame_start.is_none()
            || !matches!(r.func.as_deref(), Some("HIT_NODE" | "HIT_NO" | "WHOLE_HIT" | "DAMAGE_NO_REACTION")))
    {
        bail!("native hurtbox planner omitted or changed a command");
    }
    Ok(rules)
}

fn non_status_timeline(
    script: &crate::data::AcmdScript,
    native: bool,
) -> Result<Vec<(u32, Value)>> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    let mut at = 0.0_f32;
    let mut out = Vec::new();
    let raw_ok = |line: &str| {
        let compact: String = line.split_whitespace().collect();
        if compact.contains("HitModule::") || compact.contains("HIT_NODE")
            || compact.contains("HIT_NO") || compact.contains("WHOLE_HIT")
            || compact.contains("HIT_RESET_ALL")
        {
            native && compact == "HitModule::set_status_all(agent.module_accessor,HitStatus(*HIT_STATUS_NORMAL),0);"
        } else { true }
    };
    for stmt in &script.stmts {
        match stmt {
            AcmdStmt::Frame(frame) if frame.is_finite() && *frame >= at
                && frame.fract() == 0.0 && *frame < 9999.0 => at = *frame,
            AcmdStmt::Wait(wait) if wait.is_finite() && *wait > 0.0
                && wait.fract() == 0.0 && at + *wait < 9999.0 => at += *wait,
            AcmdStmt::Excute(calls) => {
                for call in calls {
                    match call {
                        ExcuteStmt::HitStatus { .. } => continue,
                        ExcuteStmt::HitResetAll if !native => bail!("native reset overlaps new range"),
                        ExcuteStmt::Raw(line) if !raw_ok(line) => bail!("unknown native hurtbox command"),
                        _ => out.push((at as u32, json!(["execute", call]))),
                    }
                }
            }
            AcmdStmt::Raw(line) if raw_ok(line) && !line.contains("HitModule::") =>
                out.push((at as u32, serde_json::to_value(stmt)?)),
            AcmdStmt::MotionRate(_) => out.push((at as u32, serde_json::to_value(stmt)?)),
            _ => bail!("unsupported conditional, bare or fractional range script"),
        }
    }
    Ok(out)
}

fn structural_hurtbox_rules(
    base: &crate::data::AcmdScript,
    edited: &crate::data::AcmdScript,
    motion: u64,
    fighter: &str,
) -> Result<Vec<HitboxRuleWire>> {
    use crate::data::{HurtTarget, HurtboxStatus};
    use crate::game_link::LuaArgWire as A;
    let (old, old_pris) = base.to_hurtboxes();
    let (new, new_pris) = edited.to_hurtboxes();
    let old_conditions = base.to_hurtbox_conditions();
    let new_conditions = edited.to_hurtbox_conditions();
    if new.is_empty() || old_pris != new_pris || old_conditions != new_conditions {
        bail!("unsupported structural hurtbox or armor edit");
    }
    if old.iter().any(|s| s.target != old[0].target) {
        if fighter == "kirby" {
            bail!("HIT_NODE ranges unavailable for kirby");
        }
        if non_status_timeline(base, false)? != non_status_timeline(edited, false)? {
            bail!("HIT_NODE ranges change unrelated ACMD timing");
        }
        return super::node_ranges::plan(motion, &old, &new);
    }
    let target_owned = new[0].target.clone();
    let target = &target_owned;
    if old.iter().chain(&new).any(|s| &s.target != target
        || s.active_start == 0 || s.active_start >= 9999
        || s.active_end < s.active_start
        || HurtboxStatus::from_acmd_value(&s.status).source_token().is_none())
    {
        bail!("structural range requires one known target");
    }
    match target {
        HurtTarget::Group(index) if (0..128).contains(index) => {}
        HurtTarget::Bone(bone) if !old.is_empty() && fighter != "kirby"
            && !bone.trim().is_empty() => {}
        _ => bail!("unsupported structural hurtbox target"),
    }
    let mut spans: Vec<_> = new.iter().filter(|s|
        HurtboxStatus::from_acmd_value(&s.status) != HurtboxStatus::Normal).collect();
    spans.sort_by_key(|s| s.active_start);
    let Some(first) = spans.first() else { bail!("no non-normal range"); };
    let status = HurtboxStatus::from_acmd_value(&first.status);
    let start = first.active_start;
    let mut end = first.active_end;
    for s in spans.iter().skip(1) {
        if s.active_start != end.saturating_add(1)
            || HurtboxStatus::from_acmd_value(&s.status) != status {
            bail!("overlapping or disjoint structural ranges");
        }
        end = s.active_end;
    }
    if end >= 9999 || non_status_timeline(base, !old.is_empty())?
        != non_status_timeline(edited, !old.is_empty())?
    {
        bail!("unbounded range or unrelated ACMD timing changed");
    }
    let mut expected = base.clone();
    if old.is_empty() {
        if new.len() != 2 || spans.len() != 1
            || !new.iter().any(|s| s.active_start == end + 1
                && HurtboxStatus::from_acmd_value(&s.status) == HurtboxStatus::Normal)
        {
            bail!("new range requires an explicit normal reset");
        }
        expected.replace_hurtbox_range(&old, target.clone(), start, end,
            status.source_token().unwrap().into(), "HIT_STATUS_NORMAL".into());
    } else {
        expected.replace_native_hurtbox_range_matching(&old, start, end, status,
            |candidate| candidate == target || *candidate == HurtTarget::Whole)
            .map_err(anyhow::Error::msg)?;
    }
    // Saving a project rebuilds collisions into their own execute blocks. An
    // inserted status at a native ATTACK frame can therefore move out of the
    // shared block without changing the hurtbox schedule or any collision.
    // Accept only the exact editor operation or its existing save normalization.
    let saved = serde_json::to_value(edited)?;
    if serde_json::to_value(&expected)? != saved {
        let normalized = rebuild_script_from_hitboxes(&expected, &base.to_hitboxes());
        if serde_json::to_value(&normalized)? != saved {
            bail!("structural hurtbox edit differs from the native editor operation");
        }
    }
    let was_new = old.is_empty();
    let native: Vec<_> = old.iter().filter(|s|
        HurtboxStatus::from_acmd_value(&s.status) != HurtboxStatus::Normal).collect();
    // Live retains its older endpoint-only path when the start is unchanged.
    // The autonomous validator already supports the atomic native range
    // plan, which also handles an unchanged start and a changed end.
    // Reuse it only after the exact range-editor reconstruction above.
    let (rules, warning) = if matches!(native.as_slice(), [before]
        if before.active_start == start && before.active_end != end)
    {
        let original: Vec<_> = old.iter().collect();
        let edited: Vec<_> = new.iter().collect();
        let plan = VisionaryApp::native_hurtbox_range_rule(motion, &original, &edited)
            .map_err(|_| anyhow::anyhow!("ambiguous native hurtbox end edit"))?;
        (vec![plan], None)
    } else {
        VisionaryApp::hurtbox_rules_for(
            motion, old, old_pris, old_conditions, new, new_pris, new_conditions,
        )
    };
    let status_value = crate::param_labels::encode_const(crate::param_labels::HIT_STATUS,
        status.source_token().unwrap()).context("unknown status")?;
    if warning.is_some() || rules.iter().any(|r| r.category != crate::game_link::CAT_HURT
        || r.suppress || r.overrides.is_some() || r.frame_start.is_some()
        || r.frame_end.is_some() || r.inject.is_none())
    {
        bail!("unsupported structural hurtbox plan");
    }
    if was_new {
        let HurtTarget::Group(index) = target else { bail!("new range requires a group"); };
        if rules.len() != 2 || rules.iter().zip([(start - 1, status_value), (end, 0)]).any(|(r,(f,v))| {
            let inj = r.inject.as_ref().unwrap();
            r.func.as_deref() != Some("HIT_NO") || r.hitbox_id != Some(*index as u64)
                || inj.command.as_deref() != Some("HIT_NO") || inj.frame != f as f32
                || inj.args != vec![A::Int(*index), A::Int(v)]
        }) {
            bail!("new range planner omitted or reordered endpoints");
        }
    } else if rules.len() != 1 || rules[0].inject.as_ref().unwrap().command.as_deref() != Some("HURT_RANGE_NATIVE") {
        bail!("native range requires the shared atomic plan");
    }
    Ok(rules)
}

// Retune only existing calls with unambiguous (macro, id, frame) keys.
fn native_attack_mod_rules(
    original: &crate::data::AcmdScript,
    base: &crate::data::AcmdScript,
    edited: &crate::data::AcmdScript,
    motion: u64,
    hitboxes: &[crate::data::Hitbox],
) -> Result<Vec<HitboxRuleWire>> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    // A rebuild can flatten a loop: inspect the original before comparing.
    for script in [original, base, edited] {
        if script.stmts.iter().any(|s| matches!(s,
            AcmdStmt::Loop { .. } | AcmdStmt::RawBlock { .. } | AcmdStmt::WaitLoopClear
            | AcmdStmt::Bare(_))) {
            bail!("conditional or repeated attack modifiers are unsupported");
        }
    }
    let old = original.to_attack_mods();
    let new = edited.to_attack_mods();
    if old.len() != new.len() || old.is_empty() {
        bail!("attack modifier calls must already exist");
    }
    let mut expected = base.clone();
    let mut count = 0;
    for (before, after) in expected.stmts.iter_mut().zip(&edited.stmts) {
        if let (AcmdStmt::Excute(old), AcmdStmt::Excute(new)) = (before, after) {
            for (p, h) in old.iter_mut().zip(new) {
                if let (ExcuteStmt::AttackMod { kind: a, id: x, value: v },
                        ExcuteStmt::AttackMod { kind: b, id: y, value: w }) = (&*p, h) {
                    if a == b && x == y && v != w {
                        *p = h.clone();
                        count += 1;
                    }
                }
            }
        }
    }
    if count == 0 || serde_json::to_value(&expected)? != serde_json::to_value(edited)? {
        bail!("not a native attack modifier value edit");
    }
    let mut changes = 0;
    for (a, b) in old.iter().zip(&new) {
        if a.kind != b.kind || a.site != b.site || a.id != b.id || a.frame != b.frame {
            bail!("attack modifier target or timing changed");
        }
        if a.value == b.value { continue; }
        if !(0..8).contains(&a.id) || a.frame == 0 || a.frame >= 9999
            || !a.value.is_finite() || !b.value.is_finite() || b.value < 0.0
            || old.iter().filter(|s| s.kind == a.kind && s.id == a.id && s.frame == a.frame).count() != 1
            || hitboxes.iter().filter(|h| ordinary_attack(h) && h.id as i64 == a.id
                && h.active_start <= a.frame && a.frame <= h.active_end).count() != 1
        {
            bail!("invalid or ambiguous native attack modifier");
        }
        changes += 1;
    }
    let rules = VisionaryApp::attack_mod_rules_for(motion, &old, &new);
    if changes != count || rules.len() != changes {
        bail!("attack modifier planner omitted a change");
    }
    Ok(rules)
}

// Compare the complete flat script with only the supported numeric/boolean
// fields masked. Timing, execution context, part/reserve identity and raw
// source commands must all remain unchanged.
fn native_point_layout(script: &crate::data::AcmdScript, expression: bool) -> Result<Value> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    fn mask(call: &mut ExcuteStmt, expression: bool) {
        match call {
            ExcuteStmt::SetSpeed(call) if !expression => { call.speed_x = 0.0; call.speed_y = 0.0; }
            ExcuteStmt::SetSpeedEx(call) if !expression => { call.speed_x = 0.0; call.speed_y = 0.0; }
            ExcuteStmt::AddSpeedNoLimit(call) if !expression => { call.speed_x = 0.0; call.speed_y = 0.0; }
            ExcuteStmt::KineticAddSpeed(call) if !expression => { call.speed_x = 0.0; call.speed_y = 0.0; }
            ExcuteStmt::FtCatchStop(call) if !expression => { call.arg1 = 0.0; call.arg2 = 0.0; }
            ExcuteStmt::FtStartAdjustMotionFrame(call) if !expression => { call.value = 0.0; }
            ExcuteStmt::MotionModuleSetRate(call) if !expression => { call.rate = 1.0; }
            ExcuteStmt::MotionModuleSetHelperCalculation(call) if !expression => { call.enabled = false; }
            ExcuteStmt::MotionModuleSetRatePartial(call) => { call.rate = 1.0; }
            ExcuteStmt::MotionModuleSetFramePartial(call) => { call.frame = 0.0; call.sync = None; }
            ExcuteStmt::Correct(call) if !expression => call.kind.clear(),
            ExcuteStmt::ClrSpeed(call) if !expression => call.kinetic_kind.clear(),
            ExcuteStmt::ChangeKinetic(call) if !expression => call.kinetic_type.clear(),
            ExcuteStmt::KineticEnergy(call) if !expression => call.kinetic_energy_id.clear(),
            ExcuteStmt::WorkFlag(call) if !expression => call.flag.clear(),
            ExcuteStmt::WorkTransitionTerm(call) if !expression => call.transition_term.clear(),
            ExcuteStmt::WorkModuleIncInt(call) if !expression => call.slot.clear(),
            ExcuteStmt::WorkModuleSet(call) if !expression => { call.value.clear(); call.slot.clear(); }
            _ => {}
        }
    }
    let mut script = script.clone();
    let mut frame = 0.0f32;
    for stmt in &mut script.stmts {
        match stmt {
            AcmdStmt::Frame(f) if f.is_finite() && *f >= frame
                && *f <= 100000.0 && f.fract() == 0.0 => frame = *f,
            AcmdStmt::Wait(f) if f.is_finite() && *f >= 0.0
                && frame + *f <= 100000.0 && f.fract() == 0.0 => frame += *f,
            AcmdStmt::Excute(calls) => {
                for call in calls { mask(call, expression); }
            }
            AcmdStmt::Bare(call) => mask(call, expression),
            AcmdStmt::Raw(_) | AcmdStmt::MotionRate(_) => {}
            _ => bail!("conditional, repeated or fractional native point script"),
        }
    }
    Ok(serde_json::to_value(script)?)
}

// The native key can come from an unscoped module observation. Check the
// source-owned scalar values as well as command and frame before using it.
fn native_point_capture_matches(func: &str, call: &Value, args: &[crate::game_link::LuaArgWire]) -> bool {
    use crate::game_link::LuaArgWire as A;
    let number = |index: usize, field: &str| {
        let expected = call[field].as_f64().map(|value| value as f32);
        expected.is_some_and(|value| value.is_finite() && args.get(index)
            .and_then(A::as_f32).is_some_and(|actual| actual.to_bits() == value.to_bits()))
    };
    let integer = |index: usize| matches!(args.get(index), Some(A::Int(_)))
        || matches!(args.get(index), Some(A::Num(v)) if v.is_finite() && v.fract() == 0.0);
    match func {
        "SET_SPEED" | "ADD_SPEED_NO_LIMIT" => args.len() == 2 && number(0,"speed_x") && number(1,"speed_y"),
        "SET_SPEED_EX" => args.len() == 3 && number(0,"speed_x") && number(1,"speed_y") && integer(2),
        "KineticModule::add_speed" => args.len() == 3 && number(0,"speed_x") && number(1,"speed_y")
            && args.get(2).and_then(A::as_f32) == Some(0.0),
        "FT_CATCH_STOP" => args.len() == 2 && number(0,"arg1") && number(1,"arg2"),
        "FT_START_ADJUST_MOTION_FRAME_arg1" => args.len() == 1 && number(0,"value"),
        "MotionModule::set_rate" => args.len() == 1 && number(0,"rate"),
        "MotionModule::set_helper_calculation" => matches!(args, [A::Bool(v)] if call["enabled"].as_bool() == Some(*v)),
        "MotionModule::set_rate_partial" => args.len() == 2 && integer(0) && number(1,"rate"),
        "MotionModule::set_frame_partial" => args.len() == 3 && integer(0) && number(1,"frame")
            && matches!(args.get(2), Some(A::Bool(v)) if *v == call["sync"].as_bool().unwrap_or(true)),
        _ => false,
    }
}

// A saved donor is already scoped to a verified fighter, costume, move and
// capture run. The caller also proves a unique flat source call at this frame.
fn native_integer_token_matches(token: &str, arg: &crate::game_link::LuaArgWire, wide: bool) -> bool {
    use crate::game_link::LuaArgWire as A;
    let actual = match arg {
        A::Int(value) => *value,
        A::Num(value) if !wide && value.is_finite() && value.fract() == 0.0
            && (*value as f64) >= i32::MIN as f64 && (*value as f64) <= i32::MAX as f64 => *value as i64,
        _ => return false,
    };
    if !wide && i32::try_from(actual).is_err() { return false; }
    let token = token.trim();
    if let Ok(value) = token.parse::<i64>() { return value == actual; }
    if let Some(hex) = token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok().is_some_and(|value| value as i64 == actual);
    }
    if wide {
        if let Some(name) = token.strip_prefix("hash40(\"").and_then(|v| v.strip_suffix("\") as i64")) {
            return hash40::hash40(name).0 as i64 == actual;
        }
    }
    // Symbolic lua constants are identified by their uniquely captured site,
    // just as in the live planner. Arbitrary expressions are not accepted.
    token.strip_prefix('*').is_some_and(|name| !name.is_empty()
        && name.as_bytes()[0].is_ascii_uppercase()
        && name.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'))
}

fn native_token_capture_matches(func: &str, call: &Value, args: &[crate::game_link::LuaArgWire]) -> bool {
    let token = |field: &str, index: usize, wide: bool| call[field].as_str()
        .zip(args.get(index)).is_some_and(|(source,arg)| native_integer_token_matches(source,arg,wide));
    match func {
        "CORRECT" => args.len() == 1 && token("kind",0,false),
        "CLR_SPEED" => args.len() == 1 && token("kinetic_kind",0,false),
        "KineticModule::change_kinetic" => args.len() == 1 && token("kinetic_type",0,false),
        "KineticModule::suspend_energy" | "KineticModule::resume_energy"
        | "KineticModule::enable_energy" | "KineticModule::unable_energy" =>
            args.len() == 1 && token("kinetic_energy_id",0,false),
        "WorkModule::on_flag" | "WorkModule::off_flag" => args.len() == 1 && token("flag",0,false),
        "WorkModule::enable_transition_term" | "WorkModule::unable_transition_term"
        | "WorkModule::enable_transition_term_group" | "WorkModule::unable_transition_term_group_ex" =>
            args.len() == 1 && token("transition_term",0,false),
        "WorkModule::inc_int" => args.len() == 1 && token("slot",0,false),
        "WorkModule::set_int" => args.len() == 2 && token("value",0,false) && token("slot",1,false),
        "WorkModule::set_int64" => args.len() == 2 && token("value",0,true) && token("slot",1,false),
        "WorkModule::set_float" => args.len() == 2 && token("slot",1,false)
            && call["value"].as_str().and_then(|v| v.trim().parse::<f32>().ok())
                .zip(args[0].as_f32()).is_some_and(|(a,b)| a.is_finite() && a.to_bits() == b.to_bits()),
        _ => false,
    }
}

fn native_point_rules(
    original: &crate::data::AcmdScript,
    edited: &crate::data::AcmdScript,
    opposite: &crate::data::AcmdScript,
    motion: u64,
    captures: &[crate::game_link::CaptureLine],
    expression: bool,
) -> Result<Vec<HitboxRuleWire>> {
    let mut rules = Vec::new();
    let captures: Vec<_> = captures.iter().filter(|line| !line.common).cloned().collect();
    macro_rules! collect {
        ($method:ident, $func:literal, $planner:path $(, $opposite:expr)?) => {{
            let old = original.$method();
            let mut new = edited.$method();
            if old.len() != new.len() { bail!("native point count changed"); }
            let mut changes = 0;
            for (was, now) in old.iter().zip(&mut new) {
                if was.frame != now.frame { bail!("native point timing changed"); }
                // Site indices may change when the editor normalizes collision blocks.
                now.site = was.site;
                if was == &*now { continue; }
                if was.frame == 0 || was.frame > 100000
                    || old.iter().filter(|event| event.frame == was.frame).count() != 1 {
                    bail!("invalid native point frame");
                }
                // The native hooks do not distinguish different ACMD categories.
                // Do not select by occurrence when there is more than one candidate.
                let mut donors = captures.iter().filter(|line| !line.common
                    && line.func == $func
                    && VisionaryApp::motion_to_script_frame(line.frame) == was.frame);
                let donor = donors.next().context(concat!("missing native capture for ", $func))?;
                if donors.next().is_some() || !native_point_capture_matches($func,
                    &serde_json::to_value(&was.call)?, &donor.args) {
                    bail!("ambiguous or mismatched native capture for {}", $func);
                }
                changes += 1;
            }
            if changes > 0 {
                $(let opposite_events = &$opposite; let _ = native_point_layout(opposite, !expression)?; let _ = opposite_events;)?
                let (planned, missing) = $planner(motion, &captures, &old, &new $(, &$opposite)?);
                if missing != 0 || planned.len() != changes {
                    bail!("{}: {missing} unsupported point(s), check the captured argument types and values", $func);
                }
                rules.extend(planned);
            }
        }};
    }
    macro_rules! collect_token {
        ($method:ident, $func:expr, $planner:path) => {{
            let old = original.$method();
            let mut new = edited.$method();
            if old.len() != new.len() { bail!("native token count changed"); }
            let mut changes = 0;
            for (was, now) in old.iter().zip(&mut new) {
                let func = $func(&was.call);
                if was.frame != now.frame || func != $func(&now.call) {
                    bail!("native token timing or command changed");
                }
                now.site = was.site;
                if was == &*now { continue; }
                if !(1..=100000).contains(&was.frame)
                    || old.iter().filter(|event| event.frame == was.frame && $func(&event.call) == func).count() != 1
                { bail!("ambiguous native token source"); }
                let mut donors = captures.iter().filter(|line| line.func == func
                    && VisionaryApp::motion_to_script_frame(line.frame) == was.frame);
                let donor = donors.next().with_context(|| format!("missing native capture for {func}"))?;
                if donors.next().is_some() || !native_token_capture_matches(func,
                    &serde_json::to_value(&was.call)?, &donor.args)
                { bail!("ambiguous or mismatched native capture for {func}"); }
                changes += 1;
            }
            if changes > 0 {
                let (planned, missing) = $planner(motion, &captures, &old, &new);
                if missing != 0 || planned.len() != changes {
                    bail!("native token planner omitted a change");
                }
                rules.extend(planned);
            }
        }};
    }
    if !expression {
        use crate::data::*;
        collect_token!(to_correct_events, (|_: &CorrectCall| CorrectCall::FUNC), VisionaryApp::correct_rules_for);
        collect_token!(to_clr_speed_events, (|_: &ClrSpeedCall| ClrSpeedCall::FUNC), VisionaryApp::clr_speed_rules_for);
        collect_token!(to_change_kinetic_events, (|_: &ChangeKineticCall| ChangeKineticCall::FUNC), VisionaryApp::change_kinetic_rules_for);
        collect_token!(to_kinetic_energy_events, (|call: &KineticEnergyCall| call.func()), VisionaryApp::kinetic_energy_rules_for);
        collect_token!(to_work_flag_events, (|call: &WorkFlagCall| call.func()), VisionaryApp::work_flag_rules_for);
        collect_token!(to_work_transition_term_events, (|call: &WorkTransitionTermCall| call.func()), VisionaryApp::work_transition_term_rules_for);
        collect_token!(to_work_module_inc_int_events, (|call: &WorkModuleIncIntCall| call.func()), VisionaryApp::work_module_inc_int_rules_for);
        collect_token!(to_work_module_set_events, (|call: &WorkModuleSetCall| call.func()), VisionaryApp::work_module_set_rules_for);
    }
    if !expression { collect!(to_speed_events, "SET_SPEED", VisionaryApp::speed_rules_for); }
    if !expression { collect!(to_speed_ex_events, "SET_SPEED_EX", VisionaryApp::speed_ex_rules_for); }
    if !expression { collect!(to_add_speed_no_limit_events, "ADD_SPEED_NO_LIMIT", VisionaryApp::add_speed_no_limit_rules_for); }
    if !expression { collect!(to_kinetic_add_speed_events, "KineticModule::add_speed", VisionaryApp::kinetic_add_speed_rules_for); }
    if !expression { collect!(to_ft_catch_stop_events, "FT_CATCH_STOP", VisionaryApp::ft_catch_stop_rules_for); }
    if !expression { collect!(to_ft_start_adjust_motion_frame_events, "FT_START_ADJUST_MOTION_FRAME_arg1", VisionaryApp::ft_start_adjust_motion_frame_rules_for); }
    if !expression { collect!(to_motion_module_set_rate_events, "MotionModule::set_rate", VisionaryApp::motion_module_set_rate_rules_for); }
    if !expression { collect!(to_motion_module_set_helper_calculation_events, "MotionModule::set_helper_calculation", VisionaryApp::motion_module_set_helper_calculation_rules_for); }
    collect!(to_motion_module_set_rate_partial_events, "MotionModule::set_rate_partial", VisionaryApp::motion_module_set_rate_partial_rules_for_category, opposite.to_motion_module_set_rate_partial_events());
    collect!(to_motion_module_set_frame_partial_events, "MotionModule::set_frame_partial", VisionaryApp::motion_module_set_frame_partial_rules_for_category, opposite.to_motion_module_set_frame_partial_events());
    // Reject empty/suppression/structural payloads from a live planner.
    for rule in &rules {
        if rule.suppress || rule.inject.is_some() || rule.overrides.is_none()
            || rule.func.is_none() || rule.frame_start.is_none() || rule.frame_end.is_none() {
            bail!("unsupported native point rule");
        }
        let raw = serde_json::to_value(rule)?;
        let fields = raw["overrides"].as_object().context("missing native point payload")?;
        if fields.is_empty() || fields.iter().any(|(field,v)| !match field.as_str() {
            "correct_kind" | "clr_speed_kinetic_kind" | "change_kinetic_type" | "kinetic_energy_id"
            | "work_flag" | "work_transition_term" | "work_module_set_slot"
            | "work_module_set_int_value" | "work_module_inc_int_slot" =>
                v.as_i64().is_some_and(|value| i32::try_from(value).is_ok()),
            "work_module_set_int64_value" => v.as_i64().is_some(),
            "work_module_set_float_value" => v.as_f64().is_some_and(|x| (x as f32).is_finite()),
            _ => v.is_boolean() || v.as_f64().is_some_and(|x| x.is_finite() && x.abs() <= 100000.0),
        }) {
            bail!("invalid native point value");
        }
    }
    Ok(rules)
}

// Loading a live capture can replace source labels with their numeric values.
// For native point-only edits, accept equivalent ATTACK_ABS labels without
// treating a real collision change as a point-only export.
fn native_point_collisions_unchanged(
    pristine: &[crate::data::Hitbox], current: &[crate::data::Hitbox],
) -> bool {
    if pristine.len() != current.len() { return false; }
    let abs_kind = |token: &str| match token.trim().trim_start_matches('*') {
        "FIGHTER_ATTACK_ABSOLUTE_KIND_THROW" | "0" => Some(0),
        "FIGHTER_ATTACK_ABSOLUTE_KIND_CATCH" | "1" => Some(1),
        _ => None,
    };
    pristine.iter().zip(current).all(|(p, h)| {
        if p == h { return true; }
        if p.category != crate::data::CAT_ABS || h.category != p.category {
            return false;
        }
        let (Some(a), Some(b)) = (&p.abs, &h.abs) else { return false; };
        let kind = abs_kind(&a.kind);
        let attr = crate::param_labels::encode_collision_attr(&p.collision_attr);
        if kind.is_none() || kind != abs_kind(&b.kind)
            || attr.is_none() || attr != crate::param_labels::encode_collision_attr(&h.collision_attr)
        { return false; }
        let mut normalized = h.clone();
        normalized.abs.as_mut().unwrap().kind = a.kind.clone();
        normalized.collision_attr = p.collision_attr.clone();
        normalized == *p
    })
}

// FT_MOTION_RATE is already hooked in both modes. Keep the original value
// in the validation copy so it composes with independently verified edits.
fn motion_rate_edits(
    original: &crate::data::AcmdScript,
    edited: &mut crate::data::AcmdScript,
    motion: u64,
) -> Result<Vec<HitboxRuleWire>> {
    let changes = super::motion_rate::changes(&original.motion_rate_events(), edited, motion, None)?;
    let mut rules = Vec::with_capacity(changes.len());
    for change in changes {
        *edited.motion_rate_mut(change.site).context("missing edited rate site")? = change.original;
        rules.push(change.rule);
    }
    Ok(rules)
}

// Preserve every other command and its absolute frame while allowing the
// structural live point families to be added, removed or moved.
fn structural_point_layout(script: &crate::data::AcmdScript) -> Result<Vec<(u32, Value)>> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    let point = |call: &ExcuteStmt| matches!(call,
        ExcuteStmt::ReverseLr | ExcuteStmt::SetAir | ExcuteStmt::KineticClearSpeedAll
        | ExcuteStmt::KineticSetConsiderGroundFriction(_));
    let mut at = 0.0_f32;
    let mut out = Vec::new();
    for stmt in &script.stmts {
        match stmt {
            AcmdStmt::Frame(frame) if frame.is_finite() && *frame >= at
                && frame.fract() == 0.0 && *frame <= 100000.0 => at = *frame,
            AcmdStmt::Wait(wait) if wait.is_finite() && *wait >= 0.0
                && wait.fract() == 0.0 && at + *wait <= 100000.0 => at += *wait,
            AcmdStmt::Excute(calls) => {
                for call in calls.iter().filter(|call| !point(call)) {
                    out.push((at as u32, json!(["execute", call])));
                }
            }
            AcmdStmt::Bare(call) if point(call) => bail!("bare structural point command"),
            AcmdStmt::Bare(_) | AcmdStmt::MotionRate(_) | AcmdStmt::Raw(_) =>
                out.push((at as u32, serde_json::to_value(stmt)?)),
            _ => bail!("conditional or unsupported structural point timing"),
        }
    }
    Ok(out)
}

fn structural_point_edits(
    original: &crate::data::AcmdScript,
    rebuilt: &crate::data::AcmdScript,
    edited: &crate::data::AcmdScript,
    motion: u64,
    unchanged_collisions: bool,
    captures: &[crate::game_link::CaptureLine],
) -> Result<(Vec<HitboxRuleWire>, bool)> {
    let mut rules = Vec::new();
    let mut changed = false;
    macro_rules! plan {
        ($events:ident, $planner:path) => {{
            let old = original.$events();
            let new = edited.$events();
            let old_frames: Vec<_> = old.iter().map(|event| event.frame).collect();
            let new_frames: Vec<_> = new.iter().map(|event| event.frame).collect();
            if old_frames != new_frames {
                changed = true;
                for frames in [&old_frames, &new_frames] {
                    if frames.iter().any(|frame| !(1..=100000).contains(frame))
                        || !frames.windows(2).all(|pair| pair[0] < pair[1])
                    {
                        bail!("ambiguous or invalid structural point frames");
                    }
                }
                let expected = old_frames.iter().filter(|frame| !new_frames.contains(frame)).count()
                    + new_frames.iter().filter(|frame| !old_frames.contains(frame)).count();
                let planned = $planner(motion, &old, &new);
                if planned.len() != expected { bail!("incomplete structural point plan"); }
                rules.extend(planned);
            }
        }};
    }
    plan!(to_reverse_lr_events, VisionaryApp::reverse_lr_rules_for);
    plan!(to_set_air_events, VisionaryApp::set_air_rules_for);
    plan!(to_kinetic_clear_speed_all_events, VisionaryApp::kinetic_clear_speed_all_rules_for);
    let old = original.to_kinetic_set_consider_ground_friction_events();
    let mut new = edited.to_kinetic_set_consider_ground_friction_events();
    for event in &mut new {
        if let Some(before) = old.iter().find(|before| before.frame == event.frame) {
            event.site = before.site;
        }
    }
    if old != new {
        use crate::game_link::LuaArgWire as A;
        let func = crate::data::KineticSetConsiderGroundFrictionCall::FUNC;
        changed = true;
        for events in [&old, &new] {
            if events.iter().any(|e| !(1..=100000).contains(&e.frame))
                || !events.windows(2).all(|pair| pair[0].frame < pair[1].frame)
            { bail!("ambiguous ground friction frames"); }
        }
        let mut expected = 0;
        for before in &old {
            if new.iter().any(|after| after == before) { continue; }
            let mut donors = captures.iter().filter(|line| !line.common && line.func == func
                && VisionaryApp::motion_to_script_frame(line.frame) == before.frame);
            let donor = donors.next().context("missing ground friction capture")?;
            if donors.next().is_some() || donor.args.len() != 2
                || donor.args[0] != A::Bool(before.call.consider_ground_friction)
                || !native_integer_token_matches(&before.call.kinetic_energy_attribute, &donor.args[1], false)
            { bail!("ambiguous or mismatched ground friction capture"); }
            expected += 1;
        }
        for after in &new {
            if old.iter().any(|before| before == after) { continue; }
            if after.call.kinetic_energy_attribute.trim().parse::<i32>().is_err() {
                bail!("ground friction requires a numeric replacement attribute");
            }
            if !old.iter().any(|before| before.frame == after.frame) { expected += 1; }
        }
        let captures: Vec<_> = captures.iter().filter(|line| !line.common).cloned().collect();
        let (planned, missing) = VisionaryApp::kinetic_set_consider_ground_friction_rules_for(motion, &captures, &old, &new);
        if missing != 0 || planned.len() != expected { bail!("incomplete ground friction plan"); }
        for rule in planned {
            // A captured symbolic token rewritten to its same numeric value is a no-op.
            if rule.overrides.as_ref().is_some_and(|o|
                o.kinetic_ground_friction.is_none() && o.kinetic_ground_friction_energy.is_none())
            { continue; }
            rules.push(rule);
        }
    }
    if changed {
        let baseline = structural_point_layout(original)?;
        let current = structural_point_layout(edited)?;
        if !(unchanged_collisions && baseline == current)
            && structural_point_layout(rebuilt)? != current
        {
            bail!("structural point changes combined with unsupported script edits");
        }
    }
    Ok((rules, changed))
}

#[derive(Debug)]
struct AmbiguousAttack(u32);

impl std::fmt::Display for AmbiguousAttack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ATTACK id {}: ambiguous structural change or overlapping phases", self.0)
    }
}

impl std::error::Error for AmbiguousAttack {}

fn can_replace_attack_script(error: &anyhow::Error, hits: &[crate::data::Hitbox]) -> bool {
    error.is::<AmbiguousAttack>() && !hits.iter().any(|h| h.transition.explicit())
}

// A tick can cross both starts. Only a signed suppression skips the injected
// ATTACK in the hook, regardless of the distance between the two frames.
fn verify_moved_attack(
    rules: &[HitboxRuleWire], from: &crate::data::Hitbox, to: &crate::data::Hitbox,
    protect_spawn: bool,
) -> Result<()> {
    use crate::game_link::{LuaArgWire, CAT_ATTACK_LIFETIME};
    let id = from.id;
    let slot = Some(u64::from(id));
    let window = VisionaryApp::rule_frame_window(from.active_start);
    let mut native = rules.iter().filter(|r| r.category == 0 && r.hitbox_id == slot);
    let signed = native.next().is_some_and(|r| r.suppress && r.func.as_deref() == Some("ATTACK")
        && (r.frame_start, r.frame_end) == window
        && r.overrides.as_ref().and_then(|o| o.source_attack)
            == Some(VisionaryApp::attack_source_signature(from)));
    let mut spawns = rules.iter().filter(|r| r.category == 0).filter_map(|r| r.inject.as_ref())
        .filter(|inj| inj.args.first() == Some(&LuaArgWire::Int(i64::from(id))));
    let spawned = spawns.next().is_some_and(|inj| inj.command.as_deref() == Some("ATTACK")
        && inj.frame == VisionaryApp::script_to_motion_frame(to.active_start) && inj.args.len() == 36);
    let lifetime = rules.iter().filter(|r| r.category == CAT_ATTACK_LIFETIME && r.hitbox_id == slot);
    let mut guards = lifetime.clone().filter(|r| r.inject.is_none());
    let protected = if let Some(first) = VisionaryApp::attack_protection_start(from, to, protect_spawn) {
        guards.next().is_some_and(|r| {
            r.frame_start == Some((VisionaryApp::script_to_motion_frame(first) - 0.5).max(0.0))
                && r.frame_end == Some(VisionaryApp::script_to_motion_frame(to.active_end) + 0.5)
        })
    } else { true };
    let mut clears = lifetime.filter_map(|r| r.inject.as_ref());
    let cleared = clears.next().is_some_and(|inj| inj.command.as_deref() == Some("ATTACK_CLEAR_ID")
        && inj.frame == VisionaryApp::script_to_motion_frame(to.active_end + 1)
        && inj.args == [LuaArgWire::Int(i64::from(id))]);
    if !signed || native.next().is_some() || !spawned || spawns.next().is_some()
        || !protected || guards.next().is_some() || !cleared || clears.next().is_some()
    {
        bail!("ATTACK id {id}: incomplete or ambiguous retiming F{} to F{}", from.active_start, to.active_start);
    }
    Ok(())
}

fn collision_rules(
    record: &EditRecord, source: &MoveSourceSnapshot, motion: u64,
    captures: &[crate::game_link::CaptureLine],
) -> Result<Vec<HitboxRuleWire>> {
    if source.body.is_empty() {
        bail!("missing original source or hitbox baseline");
    }
    let original = crate::acmd::parse_acmd_script(&source.body);
    let parsed = original.editor_hitboxes();
    let pristine = &record.hitboxes_pristine;
    let current = &record.hitboxes;
    if parsed.len() != pristine.len() {
        bail!("unverified hitbox baseline");
    }
    for (parsed, saved) in parsed.iter().zip(pristine) {
        let mut normalized = parsed.clone();
        normalized.bone_name = saved.bone_name.clone();
        if saved.transition == crate::data::HitTransition::Legacy {
            normalized.transition = saved.transition;
        }
        if normalized != *saved {
            bail!("saved hitbox baseline differs from source");
        }
    }
    let mut script = record.script.clone();
    // Older projects kept comment-only lines as commands. Ignore those when
    // comparing the saved game script, without discarding any executable text.
    fn trim_comments(stmts: &mut Vec<crate::data::AcmdStmt>) {
        use crate::data::{AcmdStmt, ExcuteStmt};
        let comment = |s: &str| {
            let line = s.trim();
            (line.starts_with("//") || (line.starts_with("/*") && line.ends_with("*/")))
                && crate::acmd_src::without_comments(line).trim().is_empty()
        };
        stmts.retain_mut(|stmt| match stmt {
            AcmdStmt::Raw(s) => !comment(s),
            AcmdStmt::Excute(block) => {
                let size = block.len();
                block.retain(|call| !matches!(call, ExcuteStmt::Raw(s) if comment(s)));
                size == 0 || !block.is_empty()
            }
            AcmdStmt::Loop { body, .. } | AcmdStmt::RawBlock { body, .. } => {
                trim_comments(body);
                true
            }
            _ => true,
        });
    }
    trim_comments(&mut script.stmts);
    super::order_catch_modifiers(&mut script);
    let rate_rules = motion_rate_edits(&original, &mut script, motion)?;
    let rebuilt = rebuild_script_from_hitboxes(&original, current);
    let (structural_rules, structural_changed) =
        structural_point_edits(&original, &rebuilt, &script, motion, current == pristine, captures)?;
    if structural_changed {
        // The entire non-point timeline has been verified above. Continue
        // through the existing collision checks, rather than skipping them.
        script = rebuilt.clone();
    }
    let mut point_rules = Vec::new();
    if let Ok(edited_shape) = native_point_layout(&script, false) {
        if let Ok(original_shape) = native_point_layout(&original, false) {
            let unchanged = native_point_collisions_unchanged(pristine, current);
            let matches_original = unchanged && edited_shape == original_shape;
            let matches_rebuilt = native_point_layout(&rebuilt, false).is_ok_and(|shape| shape == edited_shape);
            if matches_original || matches_rebuilt {
                let expression = crate::acmd::parse_expression_script(&source.body);
                point_rules = native_point_rules(&original, &script, &expression, motion, captures, false)?;
                if !point_rules.is_empty() {
                    if unchanged {
                        point_rules.extend(rate_rules);
                        point_rules.extend(structural_rules);
                        return Ok(point_rules);
                    }
                    // Every other statement matches the verified collision rebuild.
                    // Keep the collision planner active and append the point rules.
                    script = rebuilt.clone();
                }
            }
        }
    }
    let native_count = if current == pristine {
        native_hurtbox_changes(&original, &script)
            .or_else(|_| native_hurtbox_changes(&rebuilt, &script))
    } else {
        native_hurtbox_changes(&rebuilt, &script)
    };
    let hurt_rules = match native_count {
        Ok(count) => native_hurtbox_rules(&original, &script, motion, count)?,
        Err(native_error) if current == pristine => {
            let parsed = script.to_hitboxes();
            if parsed.len() != current.len() || parsed.iter().zip(current).any(|(p, h)| {
                let mut p = p.clone();
                p.bone_name = h.bone_name.clone();
                p.transition = h.transition;
                p != *h
            }) {
                bail!("structural range changes collision timeline");
            }
            // Do not let the collision rebuild hide a source loop or branch
            // that the structural range planner cannot safely model.
            non_status_timeline(&original, !original.to_hurtboxes().0.is_empty())?;
            if original.to_attack_mods() != script.to_attack_mods() {
                native_attack_mod_rules(&original, &original, &script, motion, current)
                    .or_else(|_| native_attack_mod_rules(&original, &rebuilt, &script, motion, current))
                    .context("unsupported native attack modifier edit")?
            } else {
                structural_hurtbox_rules(&original, &script, motion, &record.fighter)
                    .or_else(|_| structural_hurtbox_rules(&rebuilt, &script, motion, &record.fighter))
                    .with_context(|| format!("unsupported hurtbox change ({native_error})"))?
            }
        }
        Err(native_error) => {
            // Collision lifetime edits and the native hurtbox range editor can be
            // combined. Verify the range against the collision-only rebuild,
            // without treating the rebuilt script as an unverified new source.
            let (old, old_pris) = original.to_hurtboxes();
            non_status_timeline(&original, !old.is_empty())?;
            if rebuilt.to_hurtboxes() != (old, old_pris)
                || rebuilt.to_hurtbox_conditions() != original.to_hurtbox_conditions()
            {
                return Err(native_error);
            }
            structural_hurtbox_rules(&rebuilt, &script, motion, &record.fighter)
                .with_context(|| format!("unsupported combined collision and hurtbox change ({native_error})"))?
        }
    };
    let (specialized_count, wind_count) = validate_specialized_edits(pristine, current)?;
    let phases = super::hitbox_transitions::phase_ids(current).map_err(anyhow::Error::msg)?;
    let mut moved = Vec::new();
    for id in 0..8 {
        let mut old: Vec<_> = pristine.iter().filter(|h| ordinary_attack(h) && h.id == id).collect();
        let mut new: Vec<_> = current.iter().filter(|h| ordinary_attack(h) && h.id == id).collect();
        old.sort_by_key(|h| h.active_start);
        new.sort_by_key(|h| h.active_start);
        if old == new { continue; }
        if old.iter().chain(&new).any(|h| h.func == "ATTACK_IGNORE_THROW")
            && (old.len() != 1 || new.len() != 1
                || old[0].func != new[0].func
                || old[0].active_start != new[0].active_start
                || old[0].active_end != new[0].active_end)
        {
            bail!("ATTACK_IGNORE_THROW requires one unchanged native phase");
        }
        if pristine.iter().chain(current).any(|h| !ordinary_attack(h)
            && matches!(h.category, 0 | crate::data::CAT_ATTACK_FP) && h.id == id)
        {
            bail!("ATTACK id {id} is shared with another collision family");
        }
        if phases.contains(&id) {
            for hit in &new {
                validate_attack_fields(hit)?;
                if let Some(native) = old.iter().find(|p| p.active_start == hit.active_start) {
                    validate_sparse_edit(native, hit)?;
                }
            }
            continue; // the shared phase planner checks the entire slot below
        }
        let same_starts = old.len() == new.len()
            && old.iter().zip(&new).all(|(p,h)| p.active_start == h.active_start);
        // Removing a distinguishable native phase does not require re-injecting
        // or changing the remaining phases. Keep other structural changes guarded.
        let deletion_only = new.len() < old.len()
            && new.iter().all(|h| old.contains(h))
            && old.iter().filter(|h| !new.contains(h)).all(|h| {
                let signature = VisionaryApp::attack_source_signature(h);
                signature.iter().all(|v| v.is_finite())
                    && old.iter().filter(|other| VisionaryApp::attack_source_signature(other) == signature).count() == 1
            });
        // ATTACK on the same ID replaces that slot, not a second simultaneous hitbox.
        // One new final phase may take over an unchanged native phase and inherit its
        // existing clear. Other overlapping or structurally ambiguous edits still fail.
        let final_replacement = old.len() == 1 && new.len() == 2
            && old[0] == new[0] && old[0].func == "ATTACK" && new[1].func == "ATTACK"
            && old[0].active_start < new[1].active_start
            && new[1].active_start <= old[0].active_end
            && new[1].active_end == old[0].active_end;
        if (!same_starts && !deletion_only && !final_replacement && (old.len() > 1 || new.len() > 1))
            || old.windows(2).any(|p| p[0].active_end >= p[1].active_start)
            || (!final_replacement && new.windows(2).any(|p| p[0].active_end >= p[1].active_start))
        {
            bail!(AmbiguousAttack(id));
        }
        for h in &new {
            if old.iter().any(|p| p == h) { continue; }
            validate_attack_fields(h)?;
            if let Some(p) = old.iter().find(|p| p.active_start == h.active_start) {
                validate_sparse_edit(p, h)?;
            } else {
                if h.active_end >= 9999 || VisionaryApp::attack_args_from_hitbox(h).is_none() {
                    bail!("ATTACK id {id}: injected hitbox needs a finite lifetime and all known arguments");
                }
                if old.len() == 1 && old[0].hitbox_type != h.hitbox_type {
                    bail!("ATTACK id {id}: unsupported hitbox type change");
                }
            }
        }
        // A suppression also needs an identifiable native source.
        for p in &old {
            if !new.iter().any(|h| h.active_start == p.active_start) {
                validate_attack_fields(p)?;
            }
        }
        if old.len() == 1 && new.len() == 1 && !same_starts {
            moved.push((old[0], new[0]));
        }
    }
    // A verified full script replacement rebuilds its clears. Runtime rules
    // operate on the original timeline and must respect its individual clears.
    let protect = super::hitbox_transitions::check_source(current, &original).map_err(anyhow::Error::msg)?;
    let (rules, missing, lifetime, refused) =
        VisionaryApp::collision_rules_with_clears(motion, pristine, current, captures, &protect);
    if missing || refused || lifetime.is_some() {
        bail!("collision planner refused a change: {}", lifetime.unwrap_or("missing or unsupported donor"));
    }
    for (from, to) in moved {
        verify_moved_attack(&rules, from, to, protect.contains(&(to.id, to.active_start)))?;
    }
    // Each supported native specialized edit must have exactly one sparse override.
    let specialized = |category| matches!(category, 1 | crate::game_link::CAT_ABS | crate::game_link::CAT_SEARCH | crate::game_link::CAT_ATTACK_FP);
    if rules.iter().filter(|r| specialized(r.category)).count() != specialized_count
        || rules.iter().filter(|r| r.category == 2).count() != wind_count
        || rules.iter().any(|r| if r.category == 2 {
            r.overrides.is_some() || r.func.is_some()
                || (r.suppress == r.inject.is_some())
        } else if specialized(r.category) {
            r.suppress || r.inject.is_some() || r.overrides.is_none() || r.hitbox_id.is_none()
        } else {
            !matches!(r.category, 0 | crate::game_link::CAT_ATTACK_LIFETIME)
                || r.inject.as_ref().is_some_and(|inj| r.category == 0 && inj.args.len() != 36)
        })
    {
        bail!("unsupported or incomplete collision rule");
    }
    let mut rules = rules;
    rules.extend(hurt_rules);
    rules.extend(rate_rules);
    rules.extend(structural_rules);
    rules.extend(point_rules);
    Ok(rules)
}

// Native transform edits use the same hash, frame bucket and sparse spawn wire as live.
 // Only simple, uniquely identifiable source spawns are accepted in this stage.
fn effect_transform_rules(
    acmd: &crate::mod_project::AcmdEdits, name: &str, kind: i32, slots: &[u8],
) -> Result<Vec<Value>> {
    use crate::data::{EffectCall, EffectCallOp, EffectMacro, EffectStmt};
    let source = acmd.move_sources.get(name).context("missing saved effect source")?;
    if acmd.capture_branch_warnings.contains_key(name)
        || acmd.effect_dropped_lines.get(name).is_some_and(|lines| !lines.is_empty())
    {
        bail!("ambiguous or incomplete effect source");
    }
    let script = crate::acmd::parse_effect_script(&source.body);
    for stmt in &script.stmts {
        match stmt {
            EffectStmt::Frame(f) | EffectStmt::Wait(f)
                if f.is_finite() && *f >= 0.0 && *f <= 100000.0 && f.fract() == 0.0 => {}
            EffectStmt::Excute(macros) if macros.iter().all(|m| matches!(m,
                EffectMacro::Effect { .. } | EffectMacro::EffectOffKind { .. }
                | EffectMacro::LastEffectSetRate { .. } | EffectMacro::LastEffectSetColor { .. }
                | EffectMacro::LastEffectSetAlpha { .. }
                | EffectMacro::LastEffectSetOffsetToCameraFlat { .. }
                | EffectMacro::LastParticleSetColor { .. } | EffectMacro::LastEffectSetScaleW { .. })) => {}
            _ => bail!("conditional, repeated or unmodeled effect script"),
        }
    }
    let (original, residue) = script.to_effect_calls_and_residue();
    if acmd.effect_frame_residue.get(name).is_some_and(|saved| saved != &residue)
        || !residue.is_empty()
    {
        bail!("unmodeled effect frame residue");
    }
    let original: Vec<_> = original.into_iter().map(EffectCall::normalized_timing).collect();
    let edited: Vec<_> = acmd.effect_calls_full.get(name).context("missing full effect list")?
        .iter().cloned().map(EffectCall::normalized_timing).collect();
    if original.len() != edited.len() {
        bail!("added or removed effect calls are not supported");
    }
    if let Some(edits) = acmd.effect_calls.get(name) {
        for edit in edits {
            let before = original.get(edit.index).context("invalid effect edit index")?;
            let after = edited.get(edit.index).context("invalid full effect index")?;
            let consistent = match &edit.op {
                EffectCallOp::Modify(call) => after == &call.clone().normalized_timing(),
                EffectCallOp::Remove => {
                    let mut disabled = before.clone();
                    disabled.disabled = true;
                    after == &disabled
                }
                _ => false,
            };
            if !consistent || edit.pristine.as_ref().is_some_and(|p|
                before != &p.clone().normalized_timing())
            {
                bail!("effect edit disagrees with saved full list or source");
            }
        }
    }
    let motion = VisionaryApp::motion_hash_from_name(name);
    if !crate::movement_trial_model::valid_motion(motion) { bail!("invalid effect motion"); }
    let mut rules = Vec::new();
    for (before, after) in original.iter().zip(&edited) {
        if before == after { continue; }
        let mut expected = before.clone();
        let suppressed = !before.disabled && after.disabled;
        if suppressed {
            // Skipping a spawn leaves the engine's last handle unchanged.
            // Refuse scripts where modifiers or stops could target another effect.
            if script.stmts.iter().any(|stmt| match stmt {
                EffectStmt::Excute(macros) => macros.iter().any(|m| !matches!(m,
                    EffectMacro::Effect { spawn_func, .. } if matches!(spawn_func.as_str(),
                        "EFFECT" | "FOOT_EFFECT" | "LANDING_EFFECT" | "EFFECT_FOLLOW" | "EFFECT_FOLLOW_FLIP"))),
                _ => false,
            }) {
                bail!("effect suppression requires a spawn-only source");
            }
            expected.disabled = true;
            if &expected != after {
                bail!("suppression combined with another effect edit");
            }
        }
        expected.offset = after.offset;
        expected.rotation = after.rotation;
        expected.scale = after.scale;
        expected.rate = after.rate;
        expected.tint = after.tint;
        expected.alpha = after.alpha;
        expected.particle_tint = after.particle_tint;
        expected.camera_offset = after.camera_offset;
        expected.scale_w = after.scale_w.clone();
        let particle_retinted = before.particle_tint != after.particle_tint;
        let camera_changed = before.camera_offset != after.camera_offset;
        let scale_w_changed = before.scale_w != after.scale_w;
        let moved = before.offset != after.offset || before.rotation != after.rotation
            || before.scale != after.scale;
        let retuned = before.rate != after.rate;
        let retinted = before.tint != after.tint;
        let refaded = before.alpha != after.alpha;
        // The reduced Ryujinx hook set applies modifiers at spawn time only.
        // Authored LAST_* commands can overwrite them; do not export such edits yet.
        if (retuned && (after.rate.is_none() || original.iter().any(|c| c.rate.is_some())))
            || (retinted && (after.tint.is_none() || original.iter().any(|c| c.tint.is_some())))
            || (refaded && (after.alpha.is_none() || original.iter().any(|c| c.alpha.is_some())))
            || (particle_retinted && (after.particle_tint.is_none() || original.iter().any(|c| c.particle_tint.is_some())))
            || (camera_changed && (after.camera_offset.is_none() || original.iter().any(|c| c.camera_offset.is_some())))
            || (scale_w_changed && (after.scale_w.is_none() || original.iter().any(|c| c.scale_w.is_some())))
        {
            bail!("native modifier replacement/removal requires the LAST_EFFECT hooks");
        }
        if after.rate.is_some_and(|v| !v.is_finite() || v <= 0.0)
            || after.tint.is_some_and(|v| v.iter().any(|x| !x.is_finite() || *x < 0.0))
            || after.alpha.is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
        {
            bail!("invalid effect rate, tint or opacity");
        }
        if after.particle_tint.is_some_and(|v| v.iter().any(|x| !x.is_finite() || *x < 0.0))
            || after.camera_offset.is_some_and(|v| !v.is_finite())
            || after.scale_w.as_ref().is_some_and(|v| !(1..=3).contains(&v.len()) || v.iter().any(|x| !x.is_finite()))
        {
            bail!("invalid particle tint, camera offset or scale W");
        }
        if &expected != after || (after.disabled && !suppressed) || after.guard.is_some()
            || after.raw_line.is_some() || after.control.is_some() || after.color.is_some()
            || after.extra_args.is_none() || !after.leading.is_empty() || !after.trailing.is_empty()
            || !matches!(after.spawn_func.as_str(),
                "EFFECT" | "FOOT_EFFECT" | "LANDING_EFFECT" | "EFFECT_FOLLOW" | "EFFECT_FOLLOW_FLIP")
            || after.active_start == 0 || after.active_start > 100000
            || !after.offset.iter().chain(after.rotation.iter()).all(|v| v.is_finite())
            || !after.scale.is_finite() || after.scale <= 0.0
        {
            bail!("only native effect transforms and supported spawn modifiers are supported");
        }
        let hash = super::effect_name_hash(&before.effect_name);
        if !crate::movement_trial_model::valid_motion(hash) || before.effect_name == "null"
            || before.effect_name_alt.as_ref().is_some_and(|alt| super::effect_name_hash(alt) != hash)
            || original.iter().filter(|other| other.active_start == before.active_start
                && (super::effect_name_hash(&other.effect_name) == hash
                    || other.effect_name_alt.as_ref().is_some_and(|alt| super::effect_name_hash(alt) == hash))).count() != 1
        {
            bail!("ambiguous native effect spawn");
        }
        let (start, end) = VisionaryApp::rule_frame_window(before.active_start);
        let wire = crate::game_link::SpawnRuleWire {
            eff_hash: hash, suppress: suppressed, stop_func: None, motion: Some(motion),
            frame_start: start, frame_end: end, pos: moved.then_some(after.offset),
            rot: moved.then_some(after.rotation), scale: moved.then_some(after.scale),
            rate: retuned.then_some(after.rate).flatten(),
            camera_offset: camera_changed.then_some(after.camera_offset).flatten(),
            tint: retinted.then_some(after.tint).flatten(),
            particle_tint: particle_retinted.then_some(after.particle_tint).flatten(),
            alpha: refaded.then_some(after.alpha).flatten(),
            scale_w: scale_w_changed.then(|| after.scale_w.clone()).flatten(),
            color: None, transition: None, inject: None, color_inject: None,
        };
        let mut value = serde_json::to_value(wire)?;
        value["fighter_kind"] = json!(kind);
        value["costume_slots"] = json!(slots);
        rules.push(value);
    }
    Ok(rules)
}

// Reuse the live sound planner, but refuse source shapes whose flattened events
// cannot prove complete replay or whose key could match more than one native call.
// A looped or bare sound can be renamed in live mode without replacing
// its control flow. Accept that same operation only when the entire source
// tree is unchanged apart from the hash arguments.
fn sound_rename_shape(script: &crate::data::AcmdScript) -> Result<Value> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    fn mask(call: &mut ExcuteStmt) -> Result<()> {
        let ExcuteStmt::Sound(call) = call else { bail!("non-sound command"); };
        for sound in &mut call.sounds { sound.clear(); }
        Ok(())
    }
    fn walk(stmts: &mut [AcmdStmt], multiplier: usize, depth: usize, budget: &mut usize) -> Result<()> {
        if depth > 8 { bail!("nested sound loop limit exceeded"); }
        for stmt in stmts {
            *budget = budget.checked_sub(multiplier).context("expanded sound script limit exceeded")?;
            match stmt {
                AcmdStmt::Frame(f) | AcmdStmt::Wait(f)
                    if f.is_finite() && *f >= 0.0 && *f <= 100000.0 && f.fract() == 0.0 => {}
                AcmdStmt::Excute(calls) => {
                    let cost = calls.len().checked_mul(multiplier).context("sound script size overflow")?;
                    *budget = budget.checked_sub(cost).context("expanded sound script limit exceeded")?;
                    for call in calls { mask(call)?; }
                }
                AcmdStmt::Bare(call) => mask(call)?,
                AcmdStmt::Loop { count, body } if (1..=512).contains(count) => {
                    let expanded = multiplier.checked_mul(*count).context("sound loop size overflow")?;
                    if expanded > 4096 { bail!("expanded sound loop limit exceeded"); }
                    walk(body, expanded, depth + 1, budget)?;
                }
                _ => bail!("conditional or unsupported sound script"),
            }
        }
        Ok(())
    }
    let mut masked = script.clone();
    walk(&mut masked.stmts, 1, 0, &mut 4096)?;
    Ok(serde_json::to_value(masked)?)
}

fn sound_runtime_rules(acmd: &crate::mod_project::AcmdEdits, name: &str,
    edited: &crate::data::AcmdScript) -> Result<Vec<HitboxRuleWire>>
{
    use crate::data::{AcmdScript, AcmdStmt, ExcuteStmt};
    fn flat(script: &AcmdScript) -> bool {
        script.stmts.iter().all(|stmt| match stmt {
            AcmdStmt::Frame(f) | AcmdStmt::Wait(f) =>
                f.is_finite() && *f >= 0.0 && *f <= 100000.0 && f.fract() == 0.0,
            AcmdStmt::Excute(calls) => calls.iter().all(|c| matches!(c, ExcuteStmt::Sound(_))),
            _ => false,
        })
    }
    let source = acmd.move_sources.get(name).context("missing saved sound source")?;
    if acmd.capture_branch_warnings.contains_key(name)
        || crate::acmd::extract_function(&source.body, "sound_").is_none() {
        bail!("missing or ambiguous sound source");
    }
    let original = crate::acmd::parse_sound_script(&source.body);
    let flat_edit = flat(&original) && flat(edited);
    if !flat_edit && sound_rename_shape(&original)? != sound_rename_shape(edited)? {
        bail!("looped or bare sound edits must preserve the source timeline");
    }
    let before = original.to_sound_events();
    let after = edited.to_sound_events();
    for events in [&before, &after] {
        let mut keys = HashSet::new();
        if events.len() > 512 { bail!("sound event limit exceeded"); }
        for event in events {
            let call = &event.call;
            let (_, count, tail) = crate::acmd::SOUND_FUNCS.iter()
                .find(|(func, _, _)| *func == call.func.as_str()).context("unknown sound macro")?;
            if event.frame == 0 || event.frame > 100000
                || call.sounds.len() != *count || call.tail.is_some() != *tail
                || call.sounds.iter().any(|name| name.is_empty()
                    || !crate::movement_trial_model::valid_motion(super::effect_name_hash(name)))
                || !keys.insert((event.frame, call.func.as_str(), super::effect_name_hash(&call.sounds[0])))
            { bail!("invalid or ambiguous sound event"); }
        }
    }
    let structural = VisionaryApp::sound_structure_changed(&before, &after);
    if !flat_edit && structural {
        bail!("looped or bare sound structure changed");
    }
    if structural {
        // A swing sound and a voice sequence commonly share a frame (e.g. Mario
        // jab 3). They are independent play commands with distinct native keys.
        // Keep rejecting other simultaneous groups until their ordering is proven.
        for events in [&before, &after] {
            let mut frames: std::collections::BTreeMap<u32, Vec<&str>> = Default::default();
            for event in events {
                frames.entry(event.frame).or_default().push(event.call.func.as_str());
            }
            if frames.values().any(|calls| calls.len() > 1
                && !(calls.len() == 2 && calls.contains(&"PLAY_SE") && calls.contains(&"PLAY_SEQUENCE")))
            {
                bail!("ambiguous simultaneous sound commands");
            }
        }
        // Inhibition tails are not replayed until the exact numeric domain is verified.
        if before.iter().chain(&after).any(|event| event.call.tail.is_some()) {
            bail!("structural sound inhibition edits are not supported");
        }
    } else if before.iter().zip(&after).any(|(a,b)| a.call.tail != b.call.tail) {
        bail!("sound inhibition tail edits are not supported");
    }
    let motion = VisionaryApp::motion_hash_from_name(name);
    if !crate::movement_trial_model::valid_motion(motion) { bail!("invalid sound motion"); }
    let rules = if structural {
        VisionaryApp::sound_structural_rules_for(motion, &before, &after)
            .context("unresolved structural sound edit")?
    } else {
        // The live planner covers a loop site with a single wide interval.
        // Narrow it to its individual executions in the exported snapshot so
        // unrelated calls between two iterations cannot be replaced.
        before.iter().zip(&after).flat_map(|(was, now)|
            VisionaryApp::sound_rules_for(motion, std::slice::from_ref(was), std::slice::from_ref(now)))
            .collect()
    };
    if rules.is_empty() && (before.len() != after.len()
        || before.iter().zip(&after).any(|(a,b)| a.frame != b.frame || a.call != b.call))
    { bail!("sound changes produced no runtime rule"); }
    Ok(rules)
}

// Compare the non-expression commands at their original frames, including
// source-owned raw calls. Do not flatten branches or loops for runtime replay.
fn expression_residue(script: &crate::data::AcmdScript, mask_partial: bool) -> Result<Vec<(u32, bool, Value)>> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    let mut frame = 0.0f32;
    let mut residue = Vec::new();
    for stmt in &script.stmts {
        match stmt {
            AcmdStmt::Frame(f) if f.is_finite() && *f >= frame
                && *f <= 100000.0 && f.fract() == 0.0 => frame = *f,
            AcmdStmt::Wait(f) if f.is_finite() && *f >= 0.0
                && frame + *f <= 100000.0 && f.fract() == 0.0 => frame += *f,
            AcmdStmt::Excute(calls) => {
                for call in calls {
                    if !matches!(call, ExcuteStmt::Expression(_)) {
                        let mut call = call.clone();
                        if mask_partial {
                            match &mut call {
                                ExcuteStmt::MotionModuleSetRatePartial(call) => call.rate = 1.0,
                                ExcuteStmt::MotionModuleSetFramePartial(call) => {
                                    call.frame = 0.0;
                                    call.sync = None;
                                }
                                _ => {}
                            }
                        }
                        residue.push((frame as u32, true, serde_json::to_value(call)?));
                    }
                }
            }
            AcmdStmt::Raw(_) => residue.push((frame as u32, false, serde_json::to_value(stmt)?)),
            _ => bail!("conditional, repeated, bare or fractional expression script"),
        }
    }
    Ok(residue)
}

fn valid_expression_payload(func: &str, args: &[crate::game_link::LuaArgWire]) -> bool {
    use crate::game_link::LuaArgWire::{Bool, Hash, Int};
    let hash_ok = |h: u64| (1..=0xff_ffff_ffff).contains(&h);
    let int_ok = |n: i64| (0..=i32::MAX as i64).contains(&n);
    match (func, args) {
        ("QUAKE", [Int(kind)]) => (0..=14).contains(kind),
        ("FT_ATTACK_ABS_CAMERA_QUAKE", [Int(kind), Int(quake)]) =>
            (0..=2).contains(kind) && (0..=14).contains(quake),
        ("RUMBLE_HIT", [Hash(kind), Int(value)]) => hash_ok(*kind) && int_ok(*value),
        ("ControlModule::set_rumble", [Hash(kind), Int(duration), Bool(_), Int(target)]) =>
            hash_ok(*kind) && int_ok(*duration) && matches!(*target, 0x50000000 | 0xffffffff),
        _ => false,
    }
}

fn expression_runtime_rules(acmd: &crate::mod_project::AcmdEdits, name: &str,
    edited: &crate::data::AcmdScript, kind: i32, slots: &[u8]) -> Result<Vec<HitboxRuleWire>>
{
    let source = acmd.move_sources.get(name).context("missing saved expression source")?;
    if acmd.capture_branch_warnings.contains_key(name)
        || crate::acmd::extract_function(&source.body, "expression_").is_none() {
        bail!("missing or ambiguous expression source");
    }
    let original = crate::acmd::parse_expression_script(&source.body);
    let motion = VisionaryApp::motion_hash_from_name(name);
    if !crate::movement_trial_model::valid_motion(motion) { bail!("invalid expression motion"); }
    let captures = crate::game_link::verified_saved_captures(&source.captures, kind, motion, slots);
    let same_residue = expression_residue(&original, false)? == expression_residue(edited, false)?;
    let mut partial_rules = Vec::new();
    if !same_residue {
        // Partial animation edits use category-free native keys. Compare every
        // other source-owned command at its original frame before combining
        // their plan with the independent camera and rumble rules.
        if expression_residue(&original, true)? != expression_residue(edited, true)? {
            bail!("expression edits also change source-owned commands");
        }
        let game = crate::acmd::parse_acmd_script(&source.body);
        partial_rules = native_point_rules(&original, edited, &game, motion, &captures, true)?;
        if partial_rules.is_empty() { bail!("no supported partial animation change"); }
    }
    let before = original.to_expression_events();
    let after = edited.to_expression_events();
    for events in [&before, &after] {
        let mut keys = HashSet::new();
        if events.len() > 512 { bail!("expression event limit exceeded"); }
        for event in events {
            if event.frame == 0 || event.frame > 100000
                || !keys.insert((event.frame, event.call.func()))
            { bail!("ambiguous expression timing"); }
            if let crate::data::ExpressionCall::ControlModuleSetRumble { receiver, .. } = &event.call {
                if !matches!(receiver.as_str(), "agent.module_accessor" | "boma") {
                    bail!("unsupported rumble receiver");
                }
            }
        }
    }
    let (mut rules, missing) = VisionaryApp::expression_rules_for(motion, &captures, &before, &after);
    if missing != 0 || (rules.is_empty() && before != after) {
        bail!("expression edits require verified native captures or typed arguments");
    }
    for rule in &rules {
        let func = rule.func.as_deref().context("missing expression command")?;
        if let Some(inj) = &rule.inject {
            if !valid_expression_payload(func, &inj.args) {
                bail!("unsupported expression injection payload");
            }
        } else if !rule.suppress && !rule.overrides.as_ref()
            .and_then(|o| o.expression_args.as_ref())
            .is_some_and(|args| valid_expression_payload(func, args)) {
            bail!("unsupported native expression payload");
        }
    }
    rules.extend(partial_rules);
    Ok(rules)
}

// Split only file-backed edits. Every other edit stays subject to the existing
// strict runtime validation; do not silently fall back to generated ACMD.
// A resource-only package needs neither Skyline compilation nor an empty
// runtime snapshot. Keep the explicit runtime-rules export strict.
fn snapshot_has_runtime_rules(snapshot: &Value) -> bool {
    ["hitbox_rules_scoped", "cancel_rules_scoped", "recovery_rules_scoped", "spawn_rules_scoped"]
        .iter().any(|key| snapshot[*key].as_array().is_some_and(|rules| !rules.is_empty()))
        || snapshot.get("mechanics").is_some_and(|value| !value.is_null())
}

fn package_has_resources(path: &std::path::Path) -> Result<bool> {
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if package_has_resources(&entry.path())? { return Ok(true); }
        } else if kind.is_file() {
            let name = entry.file_name();
            if name != "info.toml" && name != "README.md" { return Ok(true); }
        }
    }
    Ok(false)
}

fn split_package_project(project: &ModProjectFile) -> (ModProjectFile, ModProjectFile) {
    let mut runtime = project.clone();
    let mut resources = ModProjectFile {
        version: project.version,
        name: project.name.clone(),
        fighters: Default::default(),
        roster: project.roster.clone(),
    };
    resources.roster.mechanics = Default::default();
    runtime.roster = crate::mod_project::RosterMod {
        mechanics: project.roster.mechanics.clone(),
        ..Default::default()
    };
    for (fighter, edits) in &mut runtime.fighters {
        if !edits.params.is_empty() || edits.eff.as_ref().is_some_and(|eff| !eff.is_empty()) {
            resources.fighters.insert(fighter.clone(), crate::mod_project::FighterMod {
                display: edits.display.clone(),
                costume_slots: edits.costume_slots.clone(),
                params: std::mem::take(&mut edits.params),
                eff: edits.eff.take(),
                ..Default::default()
            });
        }
    }
    (runtime, resources)
}

// Keep historical unassigned entries in the saved project. The explicit export
// confirmation below applies only to this temporary copy, matching current live ownership.
fn exclude_inactive_legacy(project: &mut ModProjectFile) -> Vec<String> {
    let mut notes = Vec::new();
    for (fighter, edits) in &mut project.fighters {
        // The live loader parks these ownerless global overrides when global
        // effects are disabled. They must not block an export of active edits.
        if !crate::game_link::LEGACY_GLOBAL_EFFECTS_ENABLED {
            for tweak in std::mem::take(&mut edits.live_tweaks) {
                notes.push(format!("{fighter}/{}: inactive legacy global effect tweak", tweak.effect_name));
            }
        }
        for (motion, rules) in &mut edits.cancel_rules {
            for (index, rule) in rules.iter().enumerate() {
                if rule.enabled && rule.binding.is_none() {
                    notes.push(format!("{fighter}/{motion}: unassigned cancel {}", index + 1));
                }
            }
            rules.retain(|rule| rule.binding.is_some());
        }
        let legacy = crate::mod_project::AcmdEdits::take_from_fighter(edits);
        let moves: std::collections::BTreeSet<_> = legacy.acmd.keys()
            .chain(legacy.effect_calls.iter().filter(|(_, calls)| !calls.is_empty()).map(|(name, _)| name))
            .chain(legacy.effect_calls_full.keys())
            .chain(legacy.sound_scripts.keys())
            .chain(legacy.expression_scripts.keys()).collect();
        for motion in moves {
            notes.push(format!("{fighter}/{motion}: unassigned legacy ACMD edits"));
        }
    }
    notes.sort();
    notes
}

// A fighter-wide capsule geometry edit can be shipped as its actual parameter
// file, without the training-only live writer or its TCP reference catalog.
fn patched_hurtbox_param(
    path: &std::path::Path,
    rules: &[crate::game_link::HurtboxGeometryWire],
) -> Result<prc::ParamStruct> {
    use prc::ParamKind;
    let volumes = crate::data::load_live_hurtbox_volumes(path).volumes;
    let mut root = prc::open(path).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let hit_data = root.0.iter_mut().find(|(key, _)| key.0 == hash40::hash40("hit_data").0)
        .context("missing hit_data list")?;
    let ParamKind::List(list) = &mut hit_data.1 else { bail!("invalid hit_data list"); };
    let mut seen = HashSet::new();
    for rule in rules {
        if rule.disabled || !rule.apply_geometry || rule.status != 0
            || !seen.insert(rule.index)
            || !rule.radius.is_finite() || !(0.0..=50.0).contains(&rule.radius) || rule.radius == 0.0
            || rule.endpoint1.iter().chain(&rule.endpoint2).any(|v| !v.is_finite() || v.abs() > 200.0)
            || !volumes.iter().any(|v| v.index == rule.index as usize && v.bone_hash == rule.bone
                && matches!(v.shape, crate::data::HurtboxShape::Capsule)
                && v.default_status == crate::data::HurtboxStatus::Normal)
        { bail!("hurtbox {}: invalid, shared or unsupported geometry/status", rule.index); }
        let Some(ParamKind::Struct(entry)) = list.0.get_mut(rule.index as usize) else {
            bail!("hurtbox {}: missing native entry", rule.index);
        };
        for (name, value) in [
            ("offset1_x", rule.endpoint1[0]), ("offset1_y", rule.endpoint1[1]),
            ("offset1_z", rule.endpoint1[2]), ("offset2_x", rule.endpoint2[0]),
            ("offset2_y", rule.endpoint2[1]), ("offset2_z", rule.endpoint2[2]),
            ("size", rule.radius),
        ] {
            let hash = hash40::hash40(name).0;
            let mut fields = entry.0.iter_mut().filter(|(key, _)| key.0 == hash);
            let (_, field) = fields.next().with_context(|| format!("missing {name}"))?;
            if fields.next().is_some() { bail!("duplicate {name}"); }
            let ParamKind::Float(previous) = field else { bail!("non-float {name}"); };
            *previous = value;
        }
    }
    Ok(root)
}

// Clearing the same ID twice in one uninterrupted run of clears is redundant.
fn normalize_clear_runs(script: &mut crate::data::AcmdScript) -> Result<()> {
    use crate::data::{AcmdStmt, ExcuteStmt};
    fn visit(stmts: &mut [AcmdStmt]) {
        for stmt in stmts {
            match stmt {
                AcmdStmt::Excute(body) => {
                    let mut cleared = HashSet::new();
                    body.retain(|stmt| match stmt {
                        ExcuteStmt::Clear(id) => cleared.insert(*id),
                        _ => { cleared.clear(); true }
                    });
                }
                AcmdStmt::Loop { body, .. } | AcmdStmt::RawBlock { body, .. } => visit(body),
                _ => {}
            }
        }
    }
    let before = script.to_hitboxes();
    visit(&mut script.stmts);
    if before != script.to_hitboxes() {
        bail!("deduplicating redundant clears changed collision timing");
    }
    Ok(())
}

// The pinned smash-script wrapper omits the six random ranges. The native
// EFFECT_FOLLOW_RND (main+0x229e280, 13.0.5) reads all sixteen stack arguments.
// Keep the original calls verbatim, but shadow that one wrapper locally.
const RANDOM_EFFECT_HELPER: &str = r#"
mod macros {
    pub use smash_script::macros::*;
    use smash::{lua2cpp::L2CAgentBase, phx::Hash40};
    #[allow(non_snake_case)]
    pub unsafe fn EFFECT_FOLLOW_RND(
        agent: &mut L2CAgentBase, effect: Hash40, bone: Hash40,
        x: impl ToF32, y: impl ToF32, z: impl ToF32,
        rx: impl ToF32, ry: impl ToF32, rz: impl ToF32, size: impl ToF32,
        dx: impl ToF32, dy: impl ToF32, dz: impl ToF32,
        drx: impl ToF32, dry: impl ToF32, drz: impl ToF32, follow: bool,
    ) {
        agent.clear_lua_stack();
        smash_script::lua_args!(agent, effect, bone, x.to_f32(), y.to_f32(), z.to_f32(),
            rx.to_f32(), ry.to_f32(), rz.to_f32(), size.to_f32(),
            dx.to_f32(), dy.to_f32(), dz.to_f32(), drx.to_f32(), dry.to_f32(), drz.to_f32(), follow);
        smash::app::sv_animcmd::EFFECT_FOLLOW_RND(agent.lua_state_agent);
        agent.clear_lua_stack();
    }
}
"#;

// Approve only unchanged, literal native calls carried with the same frame and
// guard as the saved baseline. Other raw effects and warnings stay blocked.
fn preserved_random_effect_lines(
    edits: &crate::mod_project::AcmdEdits, name: &str,
) -> Result<HashSet<String>> {
    use crate::data::EffectCall;
    const CALL: &str = "macros::EFFECT_FOLLOW_RND(";
    fn groups(calls: &[EffectCall]) -> Vec<(u32, Option<String>, bool, Vec<String>)> {
        let mut result = Vec::new();
        for call in calls.iter().filter(|call| !call.disabled) {
            for (trailing, lines) in [(false, &call.leading), (true, &call.trailing)] {
                if lines.iter().any(|line| line.contains(CALL)) {
                    result.push((call.active_start, call.guard.clone(), trailing,
                        lines.iter().map(|line| line.trim().to_owned()).collect()));
                }
            }
        }
        result.sort();
        result
    }
    fn literal_number(expr: &syn::Expr) -> bool {
        match expr {
            syn::Expr::Lit(lit) => match &lit.lit {
                syn::Lit::Float(n) => n.base10_parse::<f32>().is_ok_and(f32::is_finite),
                syn::Lit::Int(n) => n.base10_parse::<f32>().is_ok_and(f32::is_finite),
                _ => false,
            },
            syn::Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) =>
                literal_number(&unary.expr),
            _ => false,
        }
    }
    fn literal_hash(expr: &syn::Expr) -> bool {
        let syn::Expr::Call(call) = expr else { return false; };
        let syn::Expr::Path(path) = &*call.func else { return false; };
        let names = path.path.segments.iter().map(|s| s.ident.to_string()).collect::<Vec<_>>();
        names == ["Hash40", "new"] && call.args.len() == 1
            && matches!(&call.args[0], syn::Expr::Lit(lit) if matches!(&lit.lit, syn::Lit::Str(_)))
    }

    let current = edits.effect_calls_full.get(name).context("missing edited effect list")?;
    let edited = groups(current);
    if edited.is_empty() { return Ok(HashSet::new()); }
    let source = edits.move_sources.get(name).context("missing original effect source")?;
    let (original, residue) = crate::acmd::parse_effect_script(&source.body).to_effect_calls_and_residue();
    if groups(&original) != edited || residue.values().flatten().any(|line| line.contains(CALL))
        || edits.effect_frame_residue.get(name).is_some_and(|r| r.values().flatten().any(|line| line.contains(CALL)))
    {
        bail!("random effect call was changed, moved, removed or has unverified timing");
    }
    let mut verified = HashSet::new();
    for (_, _, _, lines) in edited {
        for line in lines.into_iter().filter(|line| line.contains(CALL)) {
            let code = line.strip_suffix(';').context("missing random effect terminator")?;
            let call: syn::ExprCall = syn::parse_str(code).context("invalid random effect call")?;
            let syn::Expr::Path(path) = &*call.func else { bail!("invalid random effect function"); };
            let names = path.path.segments.iter().map(|s| s.ident.to_string()).collect::<Vec<_>>();
            if names != ["macros", "EFFECT_FOLLOW_RND"] || call.args.len() != 17
                || !matches!(&call.args[0], syn::Expr::Path(p) if p.path.is_ident("agent"))
                || !literal_hash(&call.args[1]) || !literal_hash(&call.args[2])
                || !call.args.iter().skip(3).take(13).all(literal_number)
                || !matches!(&call.args[16], syn::Expr::Lit(lit) if matches!(&lit.lit, syn::Lit::Bool(_)))
            {
                bail!("unsupported random effect arguments");
            }
            verified.insert(line);
        }
    }
    Ok(verified)
}

// Older scoped saves may contain only the effect deltas. Reconstruct the
// complete list from the saved source, as live replay does, but refuse stale
// indices or provenance rather than guessing which effect an edit belongs to.
fn materialize_scoped_effect_lists(
    project: &mut ModProjectFile,
    verify: &impl Fn(&CancelBinding) -> bool,
) -> Result<()> {
    use crate::data::{EffectCall, EffectCallOp};
    for (fighter, data) in &mut project.fighters {
        for bank in &mut data.scoped_acmd {
            let names: Vec<_> = bank.edits.effect_calls.iter()
                .filter(|(name, deltas)| !deltas.is_empty() && !bank.edits.effect_calls_full.contains_key(*name))
                .map(|(name, _)| name.clone()).collect();
            if names.is_empty() { continue; }
            verify_owner(fighter, &bank.binding, verify)?;
            for name in names {
                let e = &mut bank.edits;
                let source = e.move_sources.get(&name)
                    .with_context(|| format!("{fighter}/{name}: missing saved effect source"))?;
                if e.capture_branch_warnings.contains_key(&name)
                    || crate::acmd::extract_function(&source.body, "effect_").is_none()
                { bail!("{fighter}/{name}: unverified effect source"); }
                let script = crate::acmd::parse_effect_script(&source.body);
                let (original, residue) = script.to_effect_calls_and_residue();
                let dropped = crate::acmd::unexportable_effect_lines(&script);
                if e.effect_frame_residue.get(&name).is_some_and(|saved| saved != &residue)
                    || e.effect_dropped_lines.get(&name).is_some_and(|saved| saved != &dropped)
                { bail!("{fighter}/{name}: saved effect source metadata changed"); }
                let original: Vec<_> = original.into_iter().map(EffectCall::normalized_timing).collect();
                let deltas = &e.effect_calls[&name];
                let mut claimed = HashSet::new();
                let mut length = original.len();
                for delta in deltas {
                    match &delta.op {
                        EffectCallOp::Modify(_) | EffectCallOp::Remove => {
                            let before = original.get(delta.index)
                                .with_context(|| format!("{fighter}/{name}: stale effect edit index"))?;
                            if !claimed.insert(delta.index) || delta.pristine.as_ref()
                                .is_none_or(|saved| before != &saved.clone().normalized_timing())
                            { bail!("{fighter}/{name}: effect edit has no unique verified baseline"); }
                        }
                        EffectCallOp::Add(_) => {
                            if delta.index != length || delta.pristine.is_some() {
                                bail!("{fighter}/{name}: ambiguous added effect index");
                            }
                            length += 1;
                        }
                    }
                }
                let full = super::materialize_effect_calls(&original, Some(deltas));
                e.effect_calls_full.insert(name.clone(), full);
                e.effect_frame_residue.insert(name.clone(), residue);
                e.effect_dropped_lines.insert(name, dropped);
            }
        }
    }
    Ok(())
}

// Structural ACMD that cannot be represented by the deliberately limited
// runtime planners uses the existing verified Smashline source exporter.
struct HybridSource {
    text: String,
    groups: Vec<crate::mod_export::shared_scripts::ScriptGroup>,
}

// Each category has exactly one route. Combat modifiers, cancels and movement
// remain in the immutable runtime snapshot.
fn hybrid_acmd_source(
    runtime: &mut ModProjectFile,
    roster: &crate::mod_project::RosterMod,
    verify: &impl Fn(&CancelBinding) -> bool,
) -> Result<Option<HybridSource>> {
    let mut source_project = ModProjectFile {
        version: runtime.version, name: runtime.name.clone(),
        roster: crate::mod_project::RosterMod { authored: roster.authored.clone(), ..Default::default() },
        ..Default::default()
    };
    let mut selected = Vec::new();
    let mut verified_warnings = HashSet::new();
    for (fighter, data) in &runtime.fighters {
        let mut claimed = HashSet::new();
        for (index, bank) in data.scoped_acmd.iter().enumerate() {
            if !bank.edits.has_edits() { continue; }
            let kind = verify_owner(fighter, &bank.binding, verify)?;
            if bank.binding.scope.slots.iter().any(|slot| !claimed.insert(*slot)) {
                bail!("{fighter}: overlapping ACMD owners");
            }
            let e = &bank.edits;
            let slots = &bank.binding.scope.slots;
            let moves: std::collections::BTreeSet<_> = e.effect_calls_full.keys().chain(e.acmd.keys()).collect();
            let mut edits = crate::mod_project::AcmdEdits::default();
            for name in moves {
                let use_effect = e.effect_calls_full.contains_key(name)
                    && effect_transform_rules(e, name, kind, slots).is_err();
                let mut use_game = false;
                if let Some(record) = e.acmd.get(name) {
                    if record.fighter == *fighter && record.move_name == *name
                        && record.effective_scopes() == *slots && !e.capture_branch_warnings.contains_key(name)
                    {
                        if let Some(source) = e.move_sources.get(name) {
                            let motion = VisionaryApp::motion_hash_from_name(name);
                            let captures = crate::game_link::verified_saved_captures(&source.captures, kind, motion, slots);
                            // The structural planner may not express an authored multi-phase
                            // ATTACK timeline. A complete source replacement can preserve it.
                            if let Err(error) = collision_rules(record, source, motion, &captures) {
                                use_game = can_replace_attack_script(&error, &record.hitboxes);
                            }
                            if use_game && data.animation_speed.iter().any(|edit| edit.motion == motion
                                && edit.binding.scope.slots.iter().any(|slot| slots.contains(slot))) {
                                let original = crate::acmd::parse_acmd_script(&source.body);
                                if original.to_motion_module_set_rate_events() != record.script.to_motion_module_set_rate_events()
                                    || original.motion_rate_events() != record.script.motion_rate_events() {
                                    bail!("{fighter}/{name}: source rate conflicts with Animation Speed");
                                }
                            }
                        }
                    }
                }
                if !use_game && !use_effect { continue; }
                macro_rules! copy_field {
                    ($($field:ident),+) => {
                        $(if let Some(value) = e.$field.get(name) {
                            edits.$field.insert(name.clone(), value.clone());
                        })+
                    };
                }
                copy_field!(capture_branch_warnings, move_sources);
                if use_effect {
                    copy_field!(effect_calls, effect_calls_full, effect_dropped_lines, effect_frame_residue);
                    let slot_list = slots.iter().map(u8::to_string).collect::<Vec<_>>().join(", ");
                    for line in preserved_random_effect_lines(e, name)
                        .with_context(|| format!("{fighter}/{name}"))? {
                        verified_warnings.insert(format!("{fighter} [{slot_list}]: {fighter} / {name}: the generated script copies this line through as written — editing the move will not update it, and it must be valid Rust on its own: {line}"));
                    }
                }
                // Classic game generation also derives automatic rumble. Move any explicit
                // expression override with the game category, never install it twice.
                if use_game {
                    copy_field!(acmd, expression_scripts);
                    if let Some(record) = edits.acmd.get_mut(name) {
                        normalize_clear_runs(&mut record.script)?;
                    }
                }
                selected.push((fighter.clone(), index, name.clone(), use_game, use_effect));
            }
            if edits.has_edits() {
                source_project.fighters.entry(fighter.clone()).or_default().scoped_acmd
                    .push(crate::mod_project::ScopedAcmdEdits { binding: bank.binding.clone(), edits });
            }
        }
    }
    if selected.is_empty() { return Ok(None); }
    let generated = crate::mod_export::source_project(&source_project)?
        .context("structural ACMD generated no source")?;
    let unverified: Vec<_> = generated.warnings.iter()
        .filter(|warning| !verified_warnings.contains(*warning)).cloned().collect();
    if !unverified.is_empty() {
        bail!("structural ACMD source is incomplete: {}", unverified.join("; "));
    }
    // The scoped generator's costume guard also calls a helper from its lib.rs.
    // Carry that exact optional original lookup into the hybrid module.
    let lib = generated.project.files.iter().find(|file| file.rel_path == "src/lib.rs")
        .context("missing generated ACMD entry point")?;
    let (_, original) = lib.contents.split_once("\nunsafe fn visionary_original_acmd(")
        .context("missing original ACMD fallback")?;
    let original = format!("unsafe fn visionary_original_acmd({original}");
    syn::parse_str::<syn::ItemFn>(&original).context("invalid original ACMD fallback")?;
    let mut modules = Vec::new();
    let mut text = original;
    for file in &generated.project.files {
        let Some(module) = file.rel_path.strip_prefix("src/").and_then(|path| path.strip_suffix("/mod.rs")) else { continue; };
        if !module.strip_prefix("visionary_scope_").is_some_and(|suffix|
            !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
            || modules.iter().any(|name| name == module)
        { bail!("unexpected generated effect module {module}"); }
        let acmd = generated.project.files.iter().find(|candidate|
            candidate.rel_path == format!("src/{module}/acmd.rs"))
            .context("missing generated effect ACMD")?;
        let body = file.contents.strip_prefix("mod acmd;").context("unexpected generated module header")?;
        let acmd = acmd.contents.replace("crate::visionary_original_acmd(", "super::super::visionary_original_acmd(");
        let helper = if acmd.contains("macros::EFFECT_FOLLOW_RND(") { RANDOM_EFFECT_HELPER } else { "" };
        text.push_str(&format!("#[allow(unused_imports)]\nmod {module} {{\nmod acmd {{\n{helper}\n{acmd}\n}}\n{body}\n}}\n"));
        modules.push(module.to_string());
    }
    if modules.is_empty() { bail!("no scoped effect modules"); }
    text.push_str("pub fn install() {\n");
    for module in modules { text.push_str(&format!("    {module}::install();\n")); }
    text.push_str("}\n");
    syn::parse_file(&text).context("invalid generated hybrid effect source")?;
    // Only strip a runtime category after its full, verified replacement exists.
    for (fighter, index, motion, game, effect) in selected {
        let bank = &mut runtime.fighters.get_mut(&fighter).expect("existing fighter").scoped_acmd[index].edits;
        if game {
            bank.acmd.remove(&motion);
            bank.expression_scripts.remove(&motion);
        }
        if effect {
            bank.effect_calls.remove(&motion);
            bank.effect_calls_full.remove(&motion);
            bank.effect_dropped_lines.remove(&motion);
            bank.effect_frame_residue.remove(&motion);
        }
    }
    Ok(Some(HybridSource { text, groups: generated.script_groups }))
}

#[cfg(windows)]
fn wsl_path(path: &std::path::Path) -> Result<String> {
    let path = path.to_str().context("non-Unicode build path")?;
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        bail!("Standalone export requires a Windows drive path: {path}");
    }
    Ok(format!("/mnt/{}/{}", (bytes[0] as char).to_ascii_lowercase(), path[3..].replace('\\', "/")))
}

#[cfg(windows)]
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

mod shared_export;
mod installation;
pub(super) use installation::show_inventory;
pub(super) use shared_export::save_copy;

fn build_package_nro(plugin_root: &std::path::Path, rules: &std::path::Path, dest: &std::path::Path,
    effect_source: Option<&std::path::Path>) -> Result<()> {
    let mut features = "shared-runtime,effect-transform-test".to_owned();
    if effect_source.is_some() { features.push_str(",standalone-source-effects"); }
    let expected = std::fs::read(rules)
        .with_context(|| format!("reading staged runtime rules {}", rules.display()))?;
    #[cfg(windows)]
    let mut command = {
        let root = shell_quote(&wsl_path(plugin_root)?);
        let rules = shell_quote(&wsl_path(rules)?);
        let extra = effect_source.map(|path| -> Result<_> {
            Ok(format!("VISIONARY_STANDALONE_SOURCE={} ", shell_quote(&wsl_path(path)?)))
        }).transpose()?.unwrap_or_default();
        let script = format!("cd {root} && {extra}CARGO_TERM_COLOR=never VISIONARY_RUNTIME_RULES={rules} CARGO_TARGET_DIR=target-runtime-sound RUSTFLAGS='-C link-arg=-Wl,--gc-sections' cargo skyline build --release --features {features}");
        let mut cmd = std::process::Command::new("wsl.exe");
        cmd.args(["--", "bash", "-lc", &script]);
        cmd
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut cmd = std::process::Command::new("cargo");
        if let Some(path) = effect_source { cmd.env("VISIONARY_STANDALONE_SOURCE", path); }
        cmd.current_dir(plugin_root)
            .env("VISIONARY_RUNTIME_RULES", rules)
            .env("CARGO_TERM_COLOR", "never")
            .env("CARGO_TARGET_DIR", "target-runtime-sound")
            .env("RUSTFLAGS", "-C link-arg=-Wl,--gc-sections")
            .args(["skyline", "build", "--release", "--features", &features]);
        cmd
    };
    let output = command.stdin(std::process::Stdio::null()).output().context("starting Skyline build")?;
    if !output.status.success() {
        let log = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        let log_path = crate::scratch_dirs::app_storage_root().join("standalone_build.log");
        let saved = log_path.parent().map(std::fs::create_dir_all).transpose()
            .and_then(|_| std::fs::write(&log_path, &log));
        if saved.is_err() {
            bail!("Skyline build failed:\n{log}");
        }
        let lines: Vec<_> = log.lines().collect();
        let mut errors = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if line.trim_start().starts_with("error") {
                errors.push(lines[index..(index + 10).min(lines.len())].join("\n"));
            }
        }
        if errors.is_empty() {
            errors.push(lines[lines.len().saturating_sub(35)..].join("\n"));
        }
        bail!("Skyline build failed (full log: {}):\n{}", log_path.display(), errors.join("\n"));
    }
    let built = plugin_root.join("target-runtime-sound/aarch64-skyline-switch/release/lib_effect_viewer.nro");
    let bytes = std::fs::read(&built)
        .with_context(|| format!("reading compiled NRO {}", built.display()))?;
    if bytes.get(16..20) != Some(b"NRO0".as_slice())
        || expected.is_empty() || !bytes.windows(expected.len()).any(|window| window == expected.as_slice())
    {
        bail!("compiled NRO does not contain the exported rules");
    }
    shared_export::verify_endpoint(&bytes)?;
    if dest.exists() {
        bail!("resource export already contains plugin.nro");
    }
    std::fs::write(dest, bytes)
        .with_context(|| format!("writing staged NRO {}", dest.display()))?;
    Ok(())
}

fn verify_native_writes(hitboxes: &[Value]) -> Result<()> {
    // A custom animation speed range takes priority over direct native rate setters.
    for rule in hitboxes.iter().filter(|r| r["category"].as_u64() == Some(crate::game_link::CAT_MOTION_MODULE_SET_RATE as u64) && r.get("overrides").is_some_and(|v| !v.is_null())) {
        if hitboxes.iter().any(|other| other["category"] == rule["category"]
            && other.get("inject").is_some_and(|v| !v.is_null())
            && other["fighter_kind"] == rule["fighter_kind"] && other["motion"] == rule["motion"]
            && rule["costume_slots"].as_array().is_some_and(|slots|
                other["costume_slots"].as_array().is_some_and(|scope| slots.iter().any(|slot| scope.contains(slot)))))
        {
            bail!("native playback rate conflicts with Animation Speed: fighter {} motion {} costumes {}",
                rule["fighter_kind"], rule["motion"], rule["costume_slots"]);
        }
    }
    // Shieldstun takes priority over the two-argument setoff macro in the live hook.
    for rule in hitboxes.iter().filter(|r| r["category"].as_u64() == Some(crate::game_link::CAT_ATK_SETOFF_MUL as u64)) {
        if hitboxes.iter().any(|other| other["category"].as_u64() == Some(crate::game_link::CAT_SHIELDSTUN as u64)
            && other["fighter_kind"] == rule["fighter_kind"] && other["motion"] == rule["motion"]
            && rule["costume_slots"].as_array().is_some_and(|slots|
                other["costume_slots"].as_array().is_some_and(|scope| slots.iter().any(|slot| scope.contains(slot)))))
        {
            bail!("native shield setoff conflicts with Shieldstun: fighter {} motion {} costumes {}",
                rule["fighter_kind"], rule["motion"], rule["costume_slots"]);
        }
    }
    Ok(())
}

fn build_snapshot(
    project: &ModProjectFile,
    verify: impl Fn(&CancelBinding) -> bool,
    combat_rules: Vec<Value>,
) -> Result<Value> {
    build_snapshot_inner(project, verify, combat_rules, true)
}

fn build_snapshot_inner(
    project: &ModProjectFile,
    verify: impl Fn(&CancelBinding) -> bool,
    combat_rules: Vec<Value>,
    require_rules: bool,
) -> Result<Value> {
    if !project.roster.file_edits_empty() {
        bail!("Roster and file edits require a resource export");
    }
    let mechanics = if project.roster.mechanics.is_empty() {
        None
    } else {
        let config = &project.roster.mechanics;
        let wire = config.wire();
        if wire.fighters.len() != config.fighters.len() || !wire.valid() {
            bail!("invalid or unresolved gameplay mechanics settings");
        }
        if !wire.active() && !wire.ledge_hogging {
            bail!("gameplay mechanics settings have no active option");
        }
        Some(wire)
    };
    let mut hitboxes = Vec::new();
    let mut spawns = Vec::new();
    let mut cancels = Vec::new();
    let mut recovery_edits = Vec::new();
    let mut attack_owners = HashSet::new();
    let mut movement_owners = HashSet::new();
    let mut fighters: Vec<_> = project.fighters.iter().collect();
    fighters.sort_by(|a, b| a.0.cmp(b.0));
    for (fighter, edits) in fighters {
        if !edits.acmd.is_empty() || edits.effect_calls.values().any(|v| !v.is_empty())
            || !edits.effect_calls_full.is_empty() || !edits.sound_scripts.is_empty()
            || !edits.expression_scripts.is_empty() || !edits.live_tweaks.is_empty()
            || edits.eff.as_ref().is_some_and(|eff| !eff.is_empty()) || !edits.params.is_empty()
            || !edits.hurtbox_geometry.is_empty()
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
            let mut expression_moves: Vec<_> = acmd.expression_scripts.iter().collect();
            expression_moves.sort_by(|a,b| a.0.cmp(b.0));
            for (name, script) in expression_moves {
                for rule in expression_runtime_rules(acmd, name, script, kind, slots)
                    .with_context(|| format!("{fighter}/{name}: expression"))? {
                    hitboxes.push(scoped_wire(kind, slots, &rule)?);
                }
            }
            let mut sound_moves: Vec<_> = acmd.sound_scripts.iter().collect();
            sound_moves.sort_by(|a,b| a.0.cmp(b.0));
            for (name, script) in sound_moves {
                for rule in sound_runtime_rules(acmd, name, script)
                    .with_context(|| format!("{fighter}/{name}: sound"))? {
                    hitboxes.push(scoped_wire(kind, slots, &rule)?);
                }
            }
            if acmd.effect_calls.iter().any(|(name, edits)| !edits.is_empty() && !acmd.effect_calls_full.contains_key(name)) {
                bail!("{fighter}: legacy effect edits require a saved full list");
            }
            let mut effect_moves: Vec<_> = acmd.effect_calls_full.keys().collect();
            effect_moves.sort();
            for name in effect_moves {
                spawns.extend(effect_transform_rules(acmd, name, kind, slots)
                    .with_context(|| format!("{fighter}/{name}"))?);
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
                for &slot in slots {
                    if !attack_owners.insert((kind, slot, motion)) {
                        bail!("{fighter}/{name}: overlapping move rules");
                    }
                }
                let captures = crate::game_link::verified_saved_captures(&source.captures, kind, motion, slots);
                let rules = collision_rules(record, source, motion, &captures)
                    .with_context(|| format!("{fighter}/{name}"))?;
                for rule in &rules {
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
        for edit in &edits.recovery_rules {
            verify_owner(fighter, &edit.binding, &verify)?;
            recovery_edits.push(edit.clone());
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
    let recovery = crate::recovery_rules::resolved_wires(&recovery_edits, |binding| {
        verify(binding).then(|| binding.clone())
    });
    if recovery.len() != recovery_edits.len() {
        bail!("Recovery: invalid rule or overlapping saved owners");
    }
    hitboxes.extend(combat_rules);
    crate::rule_identity::order_hits(&mut hitboxes);
    validate_injected_combat_pairs(&hitboxes)?;
    verify_native_writes(&hitboxes)?;
    if spawns.len() > 4096 { bail!("effect rule limit exceeded (4096)"); }
    if require_rules && hitboxes.is_empty() && cancels.is_empty() && recovery.is_empty() && spawns.is_empty()
        && mechanics.is_none() {
        bail!("no supported gameplay rules to export");
    }
    let mut snapshot = json!({
        "format_version": 1,
        "game_version": "13.0.5",
        "hitbox_rules_scoped": hitboxes,
        "cancel_rules_scoped": cancels,
        "recovery_rules_scoped": recovery,
        "spawn_rules_scoped": spawns,
    });
    if let Some(mechanics) = mechanics {
        snapshot["mechanics"] = serde_json::to_value(mechanics)?;
    }
    Ok(snapshot)
}

// On a refusal, diagnose independent edits with the same strict runtime planner.
// These isolated snapshots are never published; the full snapshot still decides
// whether an export is allowed, including cross-move conflicts and global limits.
fn runtime_preflight_issues(
    project: &ModProjectFile,
    verify: &impl Fn(&CancelBinding) -> bool,
) -> Vec<String> {
    use crate::mod_project::FighterMod;
    use std::collections::BTreeSet;

    let mut issues = Vec::new();
    let mut fighters: Vec<_> = project.fighters.iter().collect();
    fighters.sort_by(|a, b| a.0.cmp(b.0));
    for (fighter, edits) in fighters {
        let legacy: BTreeSet<_> = edits.acmd.keys()
            .chain(edits.effect_calls.iter().filter(|(_, calls)| !calls.is_empty()).map(|(name, _)| name))
            .chain(edits.effect_calls_full.keys())
            .chain(edits.sound_scripts.keys())
            .chain(edits.expression_scripts.keys())
            .map(String::as_str).collect();
        if !legacy.is_empty() {
            issues.push(format!("{fighter}: unassigned legacy ACMD edits ({})",
                legacy.into_iter().collect::<Vec<_>>().join(", ")));
        }
        if !edits.live_tweaks.is_empty() {
            issues.push(format!("{fighter}: legacy live effect tweaks"));
        }
        if !edits.hurtbox_geometry.is_empty() {
            issues.push(format!("{fighter}: hurtbox geometry is not supported by standalone runtime ({} edit(s))",
                edits.hurtbox_geometry.len()));
        }
        let mut audit = |label: String, part: FighterMod| {
            let mut isolated = ModProjectFile::default();
            isolated.fighters.insert(fighter.clone(), part);
            if let Err(error) = build_snapshot_inner(&isolated, verify, Vec::new(), false) {
                issues.push(format!("{label}: {error:#}"));
            }
        };
        for bank in edits.scoped_acmd.iter().filter(|bank| bank.edits.has_edits()) {
            let e = &bank.edits;
            let moves: BTreeSet<_> = e.acmd.keys()
                .chain(e.effect_calls.iter().filter(|(_, calls)| !calls.is_empty()).map(|(name, _)| name))
                .chain(e.effect_calls_full.keys())
                .chain(e.sound_scripts.keys())
                .chain(e.expression_scripts.keys()).collect();
            for name in moves {
                let mut part = bank.clone();
                macro_rules! retain_move {
                    ($($field:ident),+) => {
                        $(part.edits.$field.retain(|key, _| key == name);)+
                    };
                }
                retain_move!(acmd, effect_calls, effect_calls_full, effect_dropped_lines,
                    effect_frame_residue, sound_scripts, expression_scripts,
                    capture_branch_warnings, move_sources);
                audit(format!("{fighter}/{name} (scoped ACMD)"), FighterMod {
                    scoped_acmd: vec![part], ..Default::default()
                });
            }
        }
        if !edits.movement.is_empty() {
            audit(format!("{fighter} (movement)"), FighterMod {
                movement: edits.movement.clone(), ..Default::default()
            });
        }
        if !edits.recovery_rules.is_empty() {
            audit(format!("{fighter} (recovery)"), FighterMod {
                recovery_rules: edits.recovery_rules.clone(), ..Default::default()
            });
        }
        let mut moves: Vec<_> = edits.cancel_rules.iter().collect();
        moves.sort_by(|a, b| a.0.cmp(b.0));
        for (name, rules) in moves {
            for (index, rule) in rules.iter().enumerate().filter(|(_, rule)| rule.enabled) {
                audit(format!("{fighter}/{name} (cancel {})", index + 1), FighterMod {
                    cancel_rules: std::collections::HashMap::from([(name.clone(), vec![rule.clone()])]),
                    ..Default::default()
                });
            }
        }
    }
    let mut mechanics = ModProjectFile::default();
    mechanics.roster.mechanics = project.roster.mechanics.clone();
    if let Err(error) = build_snapshot_inner(&mechanics, verify, Vec::new(), false) {
        issues.push(format!("Mechanics: {error:#}"));
    }
    issues
}

// Each live builder may deliberately omit stale, overlapping or invalid edits.
// The offline export must refuse the entire snapshot if even one edit was omitted.
fn validate_injected_combat_pairs(rules: &[Value]) -> Result<()> {
    for rule in rules.iter().filter(|rule| rule["func"] == "ATTACK_INJECTED") {
        let kind = &rule["fighter_kind"];
        let motion = &rule["motion"];
        let id = &rule["hitbox_id"];
        let start = &rule["frame_start"];
        let end = &rule["frame_end"];
        let slots = rule["costume_slots"].as_array().context("missing injected combat owner")?;
        for slot in slots {
            let same_scope = |other: &&Value| other["fighter_kind"] == *kind
                && other["motion"] == *motion
                && other["costume_slots"].as_array().is_some_and(|scope| scope.contains(slot));
            let mut spawns = rules.iter().filter(same_scope).filter(|other|
                other["category"].as_u64().unwrap_or(0) == 0
                    && matches!(other["inject"]["command"].as_str(), Some("ATTACK" | "ATTACK_PHASE" | "ATTACK_NEW"))
                    && other["inject"]["args"][0]["v"] == *id);
            let spawn = spawns.next().context("added hitbox combat modifier has no runtime ATTACK")?;
            if spawns.next().is_some() || spawn["inject"]["frame"] != *start
                || spawn["inject"]["args"][1]["v"].as_i64() != Some(0)
            {
                bail!("added hitbox combat modifier has an ambiguous runtime ATTACK");
            }
            let clears = rules.iter().filter(same_scope).filter(|other|
                other["category"].as_u64() == Some(crate::game_link::CAT_ATTACK_LIFETIME as u64)
                    && other["hitbox_id"] == *id && other["inject"]["command"] == "ATTACK_CLEAR_ID"
                    && other["inject"]["frame"] == *end).count();
            if clears != 1 {
                bail!("added hitbox combat modifier has no unique runtime clear");
            }
        }
    }
    Ok(())
}

fn append_complete_family(
    out: &mut Vec<Value>,
    family: &str,
    expected: usize,
    mut rules: Vec<(i32, &[u8], HitboxRuleWire)>,
) -> Result<()> {
    if rules.len() != expected {
        bail!("{family}: {} of {expected} rules could be resolved; check saved owners, phases and values", rules.len());
    }
    // Loading a project flattens a HashMap of fighters. Keep each fighter's
    // authored sequence intact, including paired speed changes and restorations.
    rules.sort_by_key(|(kind, _, _)| *kind);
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
        let mut errors = Vec::new();
        let fighters = || project.fighters.values();
        macro_rules! check_family {
            ($name:expr, $count:expr, $rules:expr) => {
                if let Err(error) = append_complete_family(&mut out, $name, $count, $rules) {
                    errors.push(format!("{error:#}"));
                }
            };
        }
        check_family!("Self Damage", fighters().map(|f| f.self_damage.len()).sum(),
            self.self_damage_wire_rules());
        check_family!("Shieldstun", fighters().map(|f| f.shieldstun.len()).sum(),
            self.shieldstun_wire_rules());
        check_family!("Shield Pushback", fighters().map(|f| f.shield_pushback.len()).sum(),
            self.shield_pushback_wire_rules());
        check_family!("Attacker Hitlag", fighters().map(|f| f.attacker_hitlag.len()).sum(),
            self.attacker_hitlag_wire_rules());
        check_family!("Additional Hitstun", fighters().map(|f| f.additional_hitstun.len()).sum(),
            self.additional_hitstun_wire_rules());
        if fighters().flat_map(|f| &f.animation_speed).any(|edit| !edit.valid()) {
            errors.push("Animation Speed: invalid saved range".into());
        }
        check_family!("Animation Speed",
            fighters().flat_map(|f| &f.animation_speed).map(|edit| edit.ranges.len() * 2).sum(),
            self.animation_speed_wire_rules());
        if !errors.is_empty() {
            bail!("{}", errors.join("\n"));
        }
        Ok(out)
    }

    pub(super) fn export_standalone_package(&mut self) {
        let result = self.stage_standalone_package();
        if let Err(error) = result {
            let report = crate::scratch_dirs::app_storage_root().join("standalone_export_report.txt");
            let message = format!("Standalone export refused: {error:#}\n");
            let written = report.parent().map(std::fs::create_dir_all).transpose()
                .and_then(|_| std::fs::write(&report, &message));
            self.state.status = match written {
                Ok(()) => format!("Standalone export refused — report: {}", report.display()),
                Err(_) => message,
            };
        }
    }

    fn stage_standalone_package(&mut self) -> Result<()> {
        if self.export_build.is_some() || self.workspace_copy_rx.is_some()
            || self.pending_project_move_selection.is_some() || self.source_mismatch_prompt.is_some()
        {
            bail!("Finish loading or exporting the project first");
        }
        let project = self.build_project();
        // The classic source exporter rejects runtime-only combat edits.
        // checked_runtime_combat_rules and build_snapshot validate owners and
        // supported edits for this runtime package instead.
        let mut issues = Vec::new();
        for (fighter, edits) in &project.fighters {
            if edits.params.field_count() != crate::roster::traits::edits_for(&edits.params).len() {
                issues.push(format!("{fighter}: unsupported parameter file"));
            }
            if (!edits.params.is_empty() || edits.eff.as_ref().is_some_and(|eff| !eff.is_empty()))
                && self.exclusive_fighter_slots(fighter).is_none()
            {
                issues.push(format!("{fighter}: shared or unverified fighter-wide edits"));
            }
        }
        let (mut runtime, resources) = split_package_project(&project);
        let inactive = exclude_inactive_legacy(&mut runtime);
        let mut hurtbox_files = Vec::new();
        for (fighter, edits) in &mut runtime.fighters {
            if edits.hurtbox_geometry.is_empty() { continue; }
            let patch = (|| -> Result<_> {
                let slots = self.exclusive_fighter_slots(fighter).context("shared fighter parameter file")?;
                let entry = self.state.fighters.iter().find(|entry| entry.name == *fighter
                    && entry.source == crate::data::FighterSource::DataRoot)
                    .context("missing original fighter parameter file")?;
                let path = &entry.param_path;
                let file = path.file_name().and_then(|file| file.to_str()).context("invalid parameter path")?;
                if !matches!(file, "vl.prc" | "fighter_param.prc")
                    || path != &entry.fighter_dir.join("param").join(file)
                { bail!("unexpected fighter parameter path"); }
                let mut rules = Vec::new();
                for (binding, rule) in &edits.hurtbox_geometry {
                    if !self.verified_acmd_binding(binding) || binding.scope.fighter != *fighter
                        || binding.scope.slots != slots || binding.authored_name_id.is_some()
                        || fighter_kind_id(fighter) != Some(rule.fighter_kind)
                        || rule.costume_slots != slots
                    { bail!("unverified hurtbox geometry owner"); }
                    rules.push(rule.clone());
                }
                let relative = std::path::PathBuf::from("fighter").join(fighter).join("param").join(file);
                Ok((relative, patched_hurtbox_param(path, &rules)?, rules))
            })();
            match patch {
                Ok(patch) => { hurtbox_files.push(patch); edits.hurtbox_geometry.clear(); }
                Err(error) => issues.push(format!("{fighter}: hurtbox resource: {error:#}")),
            }
        }
        let verify = |binding: &CancelBinding| self.verified_acmd_binding(binding);
        if let Err(error) = materialize_scoped_effect_lists(&mut runtime, &verify) {
            issues.push(format!("Saved effect edits: {error:#}"));
        }
        let effect_source = match hybrid_acmd_source(&mut runtime, &project.roster, &verify) {
            Ok(source) => source,
            Err(error) => { issues.push(format!("Structural ACMD: {error:#}")); None }
        };
        let combat = match self.checked_runtime_combat_rules(&project) {
            Ok(rules) => rules,
            Err(error) => {
                issues.push(format!("{error:#}"));
                Vec::new()
            }
        };
        let snapshot = match build_snapshot_inner(&runtime, &verify, combat, false) {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                issues.push(format!("Full runtime: {error:#}"));
                issues.extend(runtime_preflight_issues(&runtime, &verify));
                None
            }
        };
        if !issues.is_empty() {
            issues.sort();
            issues.dedup();
            let inactive_note = if inactive.is_empty() { String::new() } else {
                format!("\nInactive historical entries (not applied in live mode):\n{}", inactive.join("\n"))
            };
            bail!("preflight failed:\n{}{inactive_note}", issues.join("\n"));
        }
        let mut snapshot = snapshot.context("missing validated runtime snapshot")?;
        let needs_plugin = snapshot_has_runtime_rules(&snapshot) || effect_source.is_some()
            || shared_export::can_embed_traits(&resources);
        if !inactive.is_empty() && rfd::MessageDialog::new()
            .set_title("Inactive historical edits")
            .set_description(format!("These saved entries have no confirmed owner and are inactive in live mode. Export active edits only? The original project will be preserved.\n\n{}", inactive.join("\n")))
            .set_buttons(rfd::MessageButtons::YesNo).show() != rfd::MessageDialogResult::Yes
        {
            return Ok(());
        }
        let plugin_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins/slight_replica");
        if needs_plugin && !plugin_root.join("Cargo.toml").is_file() {
            bail!("Building plugin.nro requires the matching Visionary source checkout");
        }
        if needs_plugin && self.project_path.is_none() && !self.save_project_silent() {
            return Ok(());
        }
        let Some(parent) = rfd::FileDialog::new()
            .set_title("Export mod folder")
            .pick_folder() else { return Ok(()); };
        let slug = crate::mod_export::slugify(&project.name);
        let dest = super::unused_export_root(&parent, &slug);
        // Keep incomplete output in an owned temporary directory on the same volume.
        // On refusal or failed compilation it is removed, not published as a mod.
        let stage = tempfile::Builder::new().prefix(".visionary-export-").tempdir_in(&parent)?;
        let mod_dir = stage.path().join("mod");
        let inputs = super::ExportInputs {
            dest: mod_dir.clone(),
            developer: false,
            project_name: project.name.clone(),
            slug: slug.clone(),
            eff_sources: resources.fighters.iter().filter_map(|(fighter, edits)| {
                edits.eff.as_ref().map(|eff| (fighter.clone(), self.resolve_eff_source(&eff.source_rel)))
            }).collect(),
            eff_export_root: self.eff_editor.export_root().to_path_buf(),
            source_root: stage.path().join("unused-source"),
        };
        let outcome = super::run_export(&resources, &inputs).map_err(anyhow::Error::msg)?;
        if outcome.has_source || !outcome.errors.is_empty() || !outcome.warnings.is_empty() {
            bail!("resource export incomplete: {}", outcome.errors.iter().chain(&outcome.warnings).cloned().collect::<Vec<_>>().join("; "));
        }
        let roster = self.roster.export_into(&mod_dir, &resources.roster, &self.state.fighters, self.state.data_root.as_ref())?;
        if !roster.warnings.is_empty() {
            bail!("resource export incomplete: {}", roster.warnings.join("; "));
        }
        if needs_plugin {
            shared_export::embed_traits(&mod_dir, &resources, &mut snapshot)?;
        }
        for (relative, param, rules) in hurtbox_files {
            let path = mod_dir.join(&relative);
            if path.exists() { bail!("resource conflicts with {}", relative.display()); }
            std::fs::create_dir_all(path.parent().context("missing hurtbox resource parent")?)?;
            prc::save(&path, &param).map_err(|error| anyhow::anyhow!("{error:?}"))?;
            let volumes = crate::data::load_live_hurtbox_volumes(&path).volumes;
            for rule in rules {
                if !volumes.iter().any(|v| v.index == rule.index as usize && v.bone_hash == rule.bone
                    && v.endpoint1 == rule.endpoint1 && v.endpoint2 == rule.endpoint2 && v.radius == rule.radius)
                { bail!("hurtbox resource readback mismatch: {}", relative.display()); }
            }
        }
        if let Some(workspace) = self.project_path.as_ref().and_then(|path| path.parent()) {
            let overlay = crate::project_hub::workspace_romfs(workspace);
            if overlay.is_dir() {
                let (_, skipped) = crate::project_hub::merge_romfs_overlay(&overlay, &mod_dir)?;
                if !skipped.is_empty() {
                    bail!("workspace overlay conflicts: {}", skipped.join("; "));
                }
            }
        }
        for reserved in ["plugin.nro", "runtime_rules.json"] {
            if mod_dir.join(reserved).exists() {
                bail!("workspace conflicts with generated {reserved}");
            }
        }
        if !needs_plugin && !package_has_resources(&mod_dir)? {
            bail!("no active gameplay rules or resource files to export");
        }
        let rules = mod_dir.join("runtime_rules.json");
        if snapshot.get("trait_rules").is_some() && mod_dir.join(crate::roster::traits::FIGHTER_PARAM_PATH).exists() {
            bail!("The workspace contains a second fighter_param.prc. Separate it from the project traits.");
        }
        let (snapshot, effect_source) = if needs_plugin {
            let path = self.project_path.as_deref().context("save the project before shared export")?;
            shared_export::package(path, &mod_dir, snapshot, effect_source, &project)?
        } else { (snapshot, None) };
        if !installation::confirm_export(&mod_dir, &snapshot)? {
            self.state.status = "Export cancelled. Installed mods unchanged.".into();
            return Ok(());
        }
        if needs_plugin {
            std::fs::write(&rules, serde_json::to_string_pretty(&snapshot)?)?;
        }
        let name = serde_json::to_string(&project.name)?;
        if !mod_dir.join("info.toml").exists() {
            std::fs::write(mod_dir.join("info.toml"), format!("display_name = {name}\nauthors = \"Visionary\"\nversion = \"1.0.0\"\ndescription = \"Exported by Visionary\"\ncategory = \"Misc\"\n"))?;
        }
        let description = if needs_plugin {
            format!("Works alone or with compatible Visionary mods and Live. Replace the previous folder when updating. Disable legacy Visionary plugins first. Check installed mods in Visionary or read sd:/slight/diag.txt.\n\nMod ID {}  \nRevision {}  \nRequires {}\n\nRules are embedded in plugin.nro. Editing runtime_rules.json will not update the mod. Live overlays affect runtime rules only. Files and compiled scripts require a new export and restart.",
                snapshot["id"].as_str().unwrap_or_default(), snapshot["revision"].as_str().unwrap_or_default(),
                snapshot["requires"])
        } else {
            "Contains project resources only. No Visionary runtime plugin is required.".to_owned()
        };
        std::fs::write(mod_dir.join("README.md"), format!("# {}\n\nSmash 13.0.5\n\n{description}\n", project.name))?;
        let effect_path = if let Some(source) = effect_source {
            let path = stage.path().join("standalone_effects.rs");
            std::fs::write(&path, source)?;
            Some(path)
        } else { None };
        if effect_path.is_some() {
            let mut readme = std::fs::read_to_string(mod_dir.join("README.md"))?;
            readme.push_str("\nStructural ACMD edits are installed as verified costume-scoped Smashline scripts in the same NRO.\n");
            std::fs::write(mod_dir.join("README.md"), readme)?;
        }
        if !inactive.is_empty() {
            let mut readme = std::fs::read_to_string(mod_dir.join("README.md"))?;
            readme.push_str("\nInactive historical entries excluded with confirmation (original project unchanged):\n");
            for note in inactive { readme.push_str(&format!("- {note}\n")); }
            std::fs::write(mod_dir.join("README.md"), readme)?;
        }
        if !needs_plugin {
            if dest.exists() { bail!("export destination appeared during staging"); }
            std::fs::rename(&mod_dir, &dest)
                .with_context(|| format!("publishing resource mod from {} to {}", mod_dir.display(), dest.display()))?;
            self.state.status = format!("Standalone mod folder ready → {}", dest.display());
            let report = crate::scratch_dirs::app_storage_root().join("standalone_export_report.txt");
            if let Some(parent) = report.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&report, &self.state.status);
            return Ok(());
        }
        let state = std::sync::Arc::new(std::sync::Mutex::new(super::ExportBuildState {
            done: false,
            message: "Building standalone plugin…".into(),
        }));
        self.export_build = Some(state.clone());
        self.state.status = "Building standalone plugin…".into();
        let report_path = crate::scratch_dirs::app_storage_root().join("standalone_export_report.txt");
        std::thread::spawn(move || {
            let result = build_package_nro(&plugin_root, &rules, &mod_dir.join("plugin.nro"), effect_path.as_deref()).and_then(|_| {
                if dest.exists() {
                    bail!("export destination appeared during compilation");
                }
                std::fs::rename(&mod_dir, &dest)
                    .with_context(|| format!("publishing standalone mod from {} to {}", mod_dir.display(), dest.display()))?;
                Ok(())
            });
            drop(stage);
            let message = match result {
                Ok(()) => format!("Standalone mod folder ready → {}", dest.display()),
                Err(error) => format!("Standalone export failed: {error:#}"),
            };
            if let Some(parent) = report_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&report_path, &message);
            if let Ok(mut state) = state.lock() {
                state.done = true;
                state.message = message;
            }
        });
        Ok(())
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
            .set_title("Export runtime rules for inspection")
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
mod attack_timing_tests;

#[cfg(test)]
mod nro3;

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
    fn catch_stop_accepts_equivalent_captured_absolute_labels() {
        use crate::game_link::{CaptureLine, LuaArgWire as A};
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_throwf(agent: &mut L2CAgentBase) {
    if macros::is_excute(agent) {
        macros::ATTACK_ABS(agent, *FIGHTER_ATTACK_ABSOLUTE_KIND_THROW, 0, 4.0, 50, 50, 0, 100, 0.0, 1.0, *ATTACK_LR_CHECK_F, 0.0, true, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_NONE, *ATTACK_REGION_THROW);
        macros::ATTACK_ABS(agent, *FIGHTER_ATTACK_ABSOLUTE_KIND_CATCH, 0, 3.0, 361, 100, 0, 40, 0.0, 1.0, *ATTACK_LR_CHECK_F, 0.0, true, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_NONE, *ATTACK_REGION_THROW);
    }
    frame(agent.lua_state_agent, 14.0);
    if macros::is_excute(agent) {
        macros::FT_CATCH_STOP(agent, 4, 1);
        macros::CHECK_FINISH_CAMERA(agent, 15, 2);
    }
}"#.into(),
            captures: vec![CaptureLine {
                kind: 21, costume: Some(0), motion: 31305697704, frame: 13.0,
                func: "FT_CATCH_STOP".into(), args: vec![A::Int(4), A::Int(1)],
                run: 1, common: false,
            }],
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        assert_eq!(pristine.len(), 2);
        let mut current = pristine.clone();
        for (i, h) in current.iter_mut().enumerate() {
            h.abs.as_mut().unwrap().kind = i.to_string();
            h.collision_attr = "0x15a2c502b3".into();
        }
        let edited = crate::acmd::parse_acmd_script(&source.body.replace("FT_CATCH_STOP(agent, 4, 1)", "FT_CATCH_STOP(agent, 12, 1)"));
        let mut record = EditRecord {
            fighter: "marth".into(), fighter_display: "Marth".into(), move_name: "throw_f".into(),
            script: rebuild_script_from_hitboxes(&edited, &current),
            hitboxes_pristine: pristine, hitboxes: current,
            slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = collision_rules(&record, &source, 31305697704, &source.captures).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].func.as_deref(), Some("FT_CATCH_STOP"));
        record.hitboxes[0].damage += 1.0;
        record.script = rebuild_script_from_hitboxes(&edited, &record.hitboxes);
        assert!(!native_point_collisions_unchanged(&record.hitboxes_pristine, &record.hitboxes));
        assert!(collision_rules(&record, &source, 31305697704, &source.captures).is_err());
    }

    #[test]
    fn native_numeric_points_reuse_live_planners_and_preserve_source() {
        use crate::game_link::{CaptureLine, LuaArgWire as A};
        let source = r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 5.0);
    if macros::is_excute(agent) {
        macros::SET_SPEED_EX(agent, 1.0, 0.0, *KINETIC_ENERGY_RESERVE_ATTRIBUTE_MAIN);
        MotionModule::set_rate(agent.module_accessor, 1.0);
    }
}"#;
        let old = crate::acmd::parse_acmd_script(source);
        let new = crate::acmd::parse_acmd_script(&source.replace("1.0, 0.0", "2.0, 1.0").replace("accessor, 1.0", "accessor, 2.0"));
        let motion = VisionaryApp::motion_hash_from_name("attack_11");
        let capture = |func: &str, args: Vec<A>| CaptureLine {
            kind: 0, costume: Some(0), motion, frame: 4.0, run: 1,
            common: false, func: func.into(), args,
        };
        let captures = vec![capture("SET_SPEED_EX", vec![A::Num(1.0), A::Num(0.0), A::Int(1)]),
            capture("MotionModule::set_rate", vec![A::Num(1.0)])];
        assert_eq!(native_point_layout(&old, false).unwrap(), native_point_layout(&new, false).unwrap());
        let rules = native_point_rules(&old, &new, &Default::default(), motion, &captures, false).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(native_point_rules(&old, &new, &Default::default(), motion, &[], false).is_err());
        let mut wrong_capture = captures.clone();
        wrong_capture[0].args[0] = A::Num(9.0);
        assert!(native_point_rules(&old, &new, &Default::default(), motion, &wrong_capture, false).is_err());
        let mut duplicate = captures.clone();
        duplicate.push(captures[0].clone());
        assert!(native_point_rules(&old, &new, &Default::default(), motion, &duplicate, false).is_err());
        let wrong = crate::acmd::parse_acmd_script(&source.replace("ATTRIBUTE_MAIN", "ATTRIBUTE_DAMAGE"));
        assert_ne!(native_point_layout(&old, false).unwrap(), native_point_layout(&wrong, false).unwrap());
    }

    #[test]
    fn native_point_and_attack_edits_are_both_preserved() {
        use crate::game_link::{CaptureLine, LuaArgWire as A};
        let source = r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 2.0);
if macros::is_excute(agent) {
    WorkModule::on_flag(agent.module_accessor, 123);
}
frame(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    macros::ATTACK(agent, 0, 0, Hash40::new("top"), 2.2, 361, 30, 0, 20, 1.2, 0.0, 6.3, 6.0, None, None, None, 1.8, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);
}
frame(agent.lua_state_agent, 5.0);
if macros::is_excute(agent) {
    AttackModule::clear_all(agent.module_accessor);
}
}"#;
        let old = crate::acmd::parse_acmd_script(source);
        let pristine = old.to_hitboxes();
        let mut current = pristine.clone();
        current[0].damage = 15.0;
        let edited = crate::acmd::parse_acmd_script(&source.replace("123", "124"));
        let record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(),
            move_name: "attack_11".into(), script: rebuild_script_from_hitboxes(&edited, &current),
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: vec![],
        };
        let motion = VisionaryApp::motion_hash_from_name("attack_11");
        let captures = vec![CaptureLine { kind: 0, costume: Some(0), motion, frame: 1.0,
            func: "WorkModule::on_flag".into(), args: vec![A::Int(123)], run: 1, common: false }];
        let source = MoveSourceSnapshot { body: source.into(), captures: captures.clone() };
        let rules = collision_rules(&record, &source, motion, &captures).unwrap();
        assert!(rules.iter().any(|r| r.category == 0 && r.overrides.as_ref().is_some_and(|o| o.damage == Some(15.0))));
        assert!(rules.iter().any(|r| r.category == crate::game_link::CAT_WORK_FLAG
            && r.overrides.as_ref().is_some_and(|o| o.work_flag == Some(124))));
        assert!(collision_rules(&record, &source, motion, &[]).is_err());
    }

    #[test]
    fn native_token_edits_reuse_live_planners_with_verified_source_sites() {
        use crate::game_link::{CaptureLine, LuaArgWire as A};
        let source = r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 5.0);
    if macros::is_excute(agent) {
        WorkModule::on_flag(agent.module_accessor, 123);
        WorkModule::inc_int(agent.module_accessor, 456);
        KineticModule::change_kinetic(agent.module_accessor, 2);
    }
}"#;
        let old = crate::acmd::parse_acmd_script(source);
        let new = crate::acmd::parse_acmd_script(&source.replace("123", "124").replace("456", "457").replace("accessor, 2", "accessor, 3"));
        let motion = VisionaryApp::motion_hash_from_name("attack_11");
        let capture = |func: &str, value| CaptureLine {
            kind: 0, costume: Some(0), motion, frame: 4.0, run: 1,
            common: false, func: func.into(), args: vec![A::Int(value)],
        };
        let captures = vec![capture("WorkModule::on_flag", 123), capture("WorkModule::inc_int", 456),
            capture("KineticModule::change_kinetic", 2)];
        assert_eq!(native_point_layout(&old, false).unwrap(), native_point_layout(&new, false).unwrap());
        let rules = native_point_rules(&old, &new, &Default::default(), motion, &captures, false).unwrap();
        assert_eq!(rules.len(), 3);
        assert!(rules.iter().any(|r| r.overrides.as_ref().unwrap().work_flag == Some(124)));
        let mut wrong = captures.clone();
        wrong[0].args[0] = A::Int(321);
        assert!(native_point_rules(&old, &new, &Default::default(), motion, &wrong, false).is_err());
        assert!(!native_integer_token_matches("123", &A::Num(123.5), false));
        assert!(native_integer_token_matches("*FIGHTER_STATUS_ATTACK_FLAG_ENABLE_COMBO", &A::Int(123), false));
        assert!(!native_integer_token_matches("arbitrary()", &A::Int(123), false));
    }

    #[test]
    fn expression_runtime_reuses_measured_native_identity_and_retiming() {
        use crate::game_link::{CaptureLine, LuaArgWire};
        let source = r#"unsafe extern "C" fn expression_attacks3(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 5.0);
    if macros::is_excute(agent) {
        macros::QUAKE(agent, *CAMERA_QUAKE_KIND_M);
    }
}"#;
        let motion = VisionaryApp::motion_hash_from_name("attack_s3_s");
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert("attack_s3_s".into(), MoveSourceSnapshot {
            body: source.into(),
            captures: vec![CaptureLine {
                kind: 0, costume: Some(0), motion, frame: 4.0, run: 1,
                common: false, func: "QUAKE".into(), args: vec![LuaArgWire::Int(5)],
            }],
        });
        let changed = crate::acmd::parse_expression_script(&source.replace("KIND_M", "KIND_L"));
        let rules = expression_runtime_rules(&edits, "attack_s3_s", &changed, 0, &[0]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].category, crate::game_link::CAT_EXPRESSION);
        assert_eq!(rules[0].overrides.as_ref().unwrap().expression_args, Some(vec![LuaArgWire::Int(7)]));
        let moved = crate::acmd::parse_expression_script(&source.replace("5.0", "9.0"));
        let rules = expression_runtime_rules(&edits, "attack_s3_s", &moved, 0, &[0]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules[0].suppress);
        assert_eq!(rules[1].inject.as_ref().unwrap().frame, 8.0);
        assert!(expression_runtime_rules(&edits, "attack_s3_s", &moved, 0, &[1]).is_err());
        let shared_frame = crate::acmd::parse_expression_script(&source.replace(
            "macros::QUAKE(agent, *CAMERA_QUAKE_KIND_M);",
            "macros::QUAKE(agent, *CAMERA_QUAKE_KIND_M);\n        macros::RUMBLE_HIT(agent, Hash40::new(\"rbkind_attackm\"), 0);"));
        let events = shared_frame.to_expression_events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].frame, events[1].frame);
        assert_eq!(events[0].call.func(), "QUAKE");
        assert_eq!(events[1].call.func(), "RUMBLE_HIT");
        let rules = expression_runtime_rules(&edits, "attack_s3_s", &shared_frame, 0, &[0]).unwrap();
        assert_eq!(rules.len(), 1);
        assert!(!rules[0].suppress);
        assert!(rules[0].inject.as_ref().is_some_and(|inj|
            inj.frame == 4.0 && inj.command.as_deref() == Some("RUMBLE_HIT")));
        let mut unrelated = changed.clone();
        unrelated.stmts.push(crate::data::AcmdStmt::Raw("unrelated_change();".into()));
        assert!(expression_runtime_rules(&edits, "attack_s3_s", &unrelated, 0, &[0]).is_err());
    }

    #[test]
    fn expression_partial_animation_and_camera_edits_are_combined() {
        use crate::game_link::{CaptureLine, LuaArgWire as A, CAT_EXPRESSION, CAT_MOTION_MODULE_SET_RATE_PARTIAL};
        let source = r#"unsafe extern "C" fn expression_attacks3(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 5.0);
    if macros::is_excute(agent) {
        macros::QUAKE(agent, *CAMERA_QUAKE_KIND_M);
        MotionModule::set_rate_partial(agent.module_accessor, 1, 0.5);
    }
}"#;
        let motion = VisionaryApp::motion_hash_from_name("attack_s3_s");
        let capture = |func: &str, args| CaptureLine {
            kind: 0, costume: Some(0), motion, frame: 4.0, run: 1,
            common: false, func: func.into(), args,
        };
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert("attack_s3_s".into(), MoveSourceSnapshot {
            body: source.into(),
            captures: vec![capture("QUAKE", vec![A::Int(5)]),
                capture("MotionModule::set_rate_partial", vec![A::Int(1), A::Num(0.5)])],
        });
        let changed = crate::acmd::parse_expression_script(&source.replace("KIND_M", "KIND_L")
            .replace("1, 0.5", "1, 0.75"));
        let rules = expression_runtime_rules(&edits, "attack_s3_s", &changed, 0, &[0]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|r| r.category == CAT_EXPRESSION &&
            r.overrides.as_ref().unwrap().expression_args == Some(vec![A::Int(7)])));
        assert!(rules.iter().any(|r| r.category == CAT_MOTION_MODULE_SET_RATE_PARTIAL &&
            r.overrides.as_ref().unwrap().motion_module_rate_partial == Some(0.75)));
        let wrong_part = crate::acmd::parse_expression_script(&source.replace("1, 0.5", "2, 0.75"));
        assert!(expression_runtime_rules(&edits, "attack_s3_s", &wrong_part, 0, &[0]).is_err());
        let mut unrelated = changed.clone();
        unrelated.stmts.push(crate::data::AcmdStmt::Raw("unrelated_change();".into()));
        assert!(expression_runtime_rules(&edits, "attack_s3_s", &unrelated, 0, &[0]).is_err());
        edits.move_sources.get_mut("attack_s3_s").unwrap().captures.pop();
        assert!(expression_runtime_rules(&edits, "attack_s3_s", &changed, 0, &[0]).is_err());
    }

    #[test]
    fn sound_runtime_export_reuses_live_rules() {
        let source = r#"unsafe extern "C" fn sound_attacks3(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 5.0);
    if macros::is_excute(agent) {
        macros::PLAY_SE(agent, Hash40::new("se_common_punch_kick_swing_m"));
    }
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert("attack_s3_s".into(), MoveSourceSnapshot {
            body: source.into(), captures: Vec::new(),
        });
        let renamed = crate::acmd::parse_sound_script(&source.replace("se_common_punch_kick_swing_m", "se_common_punch_kick_swing_l"));
        let rules = sound_runtime_rules(&edits, "attack_s3_s", &renamed).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].category, crate::game_link::CAT_SOUND);
        assert_eq!(rules[0].hitbox_id, Some(super::super::effect_name_hash("se_common_punch_kick_swing_m")));
        let retimed = crate::acmd::parse_sound_script(&source.replace("5.0", "9.0"));
        let rules = sound_runtime_rules(&edits, "attack_s3_s", &retimed).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules[0].suppress && rules[1].inject.is_some());
    }

    #[test]
    fn sound_rename_preserves_loop_and_bare_source_calls() {
        let source = r#"unsafe extern "C" fn sound_attack13(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 3.0);
    for _ in 0..3 {
        if macros::is_excute(agent) {
            macros::PLAY_SE(agent, Hash40::new("se_common_punch_kick_swing_l"));
        }
        wait(agent.lua_state_agent, 4.0);
    }
    macros::PLAY_SE(agent, Hash40::new("se_common_punch_kick_swing_l"));
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert("attack_13".into(), MoveSourceSnapshot {
            body: source.into(), captures: Vec::new(),
        });
        let renamed = crate::acmd::parse_sound_script(&source.replace("swing_l", "swing_m"));
        assert_eq!(renamed.to_sound_events().len(), 4);
        let rules = sound_runtime_rules(&edits, "attack_13", &renamed).unwrap();
        assert_eq!(rules.len(), 4);
        assert!(rules.iter().all(|rule| !rule.suppress && rule.inject.is_none()
            && rule.frame_start.zip(rule.frame_end).is_some_and(|(a,b)| b-a <= 1.0)));
        let frames: Vec<_> = rules.iter().map(|rule| rule.frame_start).collect();
        assert_eq!(frames, vec![Some(1.5), Some(5.5), Some(9.5), Some(13.5)]);
        let moved = crate::acmd::parse_sound_script(&source.replace("4.0", "5.0"));
        assert!(sound_runtime_rules(&edits, "attack_13", &moved).is_err());
    }

    #[test]
    fn sound_runtime_supports_swing_and_voice_at_same_frame() {
        let source = r#"unsafe extern "C" fn sound_attack13(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 3.0);
    if macros::is_excute(agent) {
        macros::PLAY_SE(agent, Hash40::new("se_common_punch_kick_swing_l"));
        macros::PLAY_SEQUENCE(agent, Hash40::new("seq_mario_rnd_attack"));
    }
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert("attack_13".into(), MoveSourceSnapshot {
            body: source.into(), captures: Vec::new(),
        });
        let retimed = crate::acmd::parse_sound_script(&source.replace("3.0", "10.0"));
        let rules = sound_runtime_rules(&edits, "attack_13", &retimed).unwrap();
        assert_eq!(rules.len(), 4);
        assert!(rules[..2].iter().all(|r| r.suppress));
        assert!(rules[2..].iter().all(|r| r.inject.as_ref().is_some_and(|i| i.frame == 9.0)));
        assert_eq!(rules[2].func.as_deref(), Some("PLAY_SE"));
        assert_eq!(rules[3].func.as_deref(), Some("PLAY_SEQUENCE"));
        let ambiguous = source.replace("PLAY_SEQUENCE", "STOP_SE");
        edits.move_sources.get_mut("attack_13").unwrap().body = ambiguous.clone();
        let retimed = crate::acmd::parse_sound_script(&ambiguous.replace("3.0", "10.0"));
        assert!(sound_runtime_rules(&edits, "attack_13", &retimed).is_err());
    }

    #[test]
    fn resource_only_packages_do_not_need_runtime_rules() {
        let project = ModProjectFile::default();
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
        let snapshot = build_snapshot_inner(&project, |_| true, Vec::new(), false).unwrap();
        assert!(!snapshot_has_runtime_rules(&snapshot));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("README.md"), "test").unwrap();
        std::fs::write(dir.path().join("info.toml"), "test").unwrap();
        std::fs::create_dir(dir.path().join("fighter")).unwrap();
        assert!(!package_has_resources(dir.path()).unwrap());
        std::fs::write(dir.path().join("fighter/fighter_param.prc"), [0u8]).unwrap();
        assert!(package_has_resources(dir.path()).unwrap());
        let mut project = project;
        project.roster.mechanics.ledge_hogging = true;
        assert!(snapshot_has_runtime_rules(&build_snapshot(&project, |_| true, Vec::new()).unwrap()));
    }

    #[test]
    fn standalone_package_splits_file_edits_without_relaxing_runtime_checks() {
        let mut project = ModProjectFile::default();
        project.roster.mechanics.ledge_hogging = true;
        project.fighters.entry("mario".into()).or_default().params.files
            .entry(crate::roster::traits::FIGHTER_PARAM_PATH.into()).or_default()
            .insert("scale".into(), crate::mod_project::ParamValue::Float(1.5));
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
        let (runtime, resources) = split_package_project(&project);
        assert!(runtime.fighters["mario"].params.is_empty());
        assert_eq!(resources.fighters["mario"].params, project.fighters["mario"].params);
        assert!(resources.roster.mechanics.is_empty());
        assert_eq!(build_snapshot(&runtime, |_| true, Vec::new()).unwrap()["mechanics"], json!(project.roster.mechanics.wire()));
        project.fighters.get_mut("mario").unwrap().effect_calls_full.insert("attack_11".into(), Vec::new());
        let (runtime, _) = split_package_project(&project);
        assert!(build_snapshot(&runtime, |_| true, Vec::new()).is_err());
    }

    #[test]
    fn mechanics_export_matches_live_and_rejects_invalid_settings() {
        let mut project = ModProjectFile::default();
        project.roster.mechanics.ledge_hogging = true;
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        assert_eq!(snapshot["mechanics"], json!(project.roster.mechanics.wire()));
        project.roster.mechanics.global.early_cancel = true;
        project.roster.mechanics.global.cancel_frames = 2;
        project.roster.mechanics.fighters.insert("luigi".into(),
            crate::mod_project::wavedash_config::Settings {
                traction_percent: 25, ..Default::default()
            });
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        assert_eq!(snapshot["mechanics"], json!(project.roster.mechanics.wire()));
        assert_eq!(snapshot["mechanics"]["fighters"]["9"]["traction_percent"], json!(25));
        project.roster.mechanics.global.cancel_frames = 21;
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
        project.roster.mechanics.global.cancel_frames = 2;
        project.roster.mechanics.fighters.insert("unknown_fighter".into(), Default::default());
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
        project.roster.mechanics.fighters.remove("unknown_fighter");
        project.roster.names.insert(RosterKey::fighter("mario"), "Test".into());
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
    }

    #[test]
    fn native_effect_suppression_requires_spawn_only_source() {
        let source = r#"unsafe extern "C" fn effect_attackairlw(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 13.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sys_attack_line_b"), Hash40::new("top"), 0, 13, -2.5, 78, 0, 0, 1.1, true);
    }
    frame(agent.lua_state_agent, 14.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sheik_atk_lw"), Hash40::new("top"), 0, -10, 2, -105, 0, 0, 0.8, true);
    }
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        let name = "attack_air_lw";
        let mut calls = crate::acmd::parse_effect_script(source).to_effect_calls();
        calls[1].disabled = true;
        edits.move_sources.insert(name.into(), MoveSourceSnapshot { body: source.into(), captures: Vec::new() });
        edits.effect_calls_full.insert(name.into(), calls.clone());
        let rules = effect_transform_rules(&edits, name, 16, &[0]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["suppress"], json!(true));
        assert_eq!(rules[0]["eff_hash"], json!(super::super::effect_name_hash("sheik_atk_lw")));
        assert!(rules[0].get("scale").is_none());
        calls[1].scale = 2.0;
        edits.effect_calls_full.insert(name.into(), calls);
        assert!(effect_transform_rules(&edits, name, 16, &[0]).is_err());
        let modified_source = source.replace("0.8, true);", "0.8, true);\n        macros::LAST_EFFECT_SET_RATE(agent, 1.2);");
        let mut calls = crate::acmd::parse_effect_script(&modified_source).to_effect_calls();
        calls[1].disabled = true;
        edits.move_sources.get_mut(name).unwrap().body = modified_source;
        edits.effect_calls_full.insert(name.into(), calls);
        assert!(effect_transform_rules(&edits, name, 16, &[0]).is_err());
    }

    #[test]
    fn duplicate_clear_is_removed_only_until_another_command() {
        use crate::data::{AcmdScript, AcmdStmt, ExcuteStmt};
        let mut script = AcmdScript { stmts: vec![AcmdStmt::Frame(17.0),
            AcmdStmt::Excute(vec![ExcuteStmt::Clear(0), ExcuteStmt::Clear(1),
                ExcuteStmt::Clear(0), ExcuteStmt::Raw("noop();".into()), ExcuteStmt::Clear(0)])] };
        normalize_clear_runs(&mut script).unwrap();
        let AcmdStmt::Excute(body) = &script.stmts[1] else { panic!("missing block") };
        assert_eq!(body.len(), 4);
        assert!(matches!(body[3], ExcuteStmt::Clear(0)));
    }

    #[test]
    fn hybrid_random_effect_keeps_native_ranges_and_timing() {
        let name = "attack_s3_s";
        let source = r#"unsafe extern "C" fn effect_attacks3(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 8.0);
    for _ in 0..2 {
        if macros::is_excute(agent) {
            macros::EFFECT_FOLLOW_RND(agent, Hash40::new("sys_smash_flash"), Hash40::new("top"), 2, 0, 0, 0, 0, 0, 0.8, 2, 2, 2, 0, 0, 0, true);
            macros::FOOT_EFFECT(agent, Hash40::new("sys_turn_smoke"), Hash40::new("top"), 35, 0, 0, 0, 0, 0, 1.6, 20, 0, 20, 0, 0, 0, false);
        }
        wait(agent.lua_state_agent, 3.0);
    }
    frame(agent.lua_state_agent, 20.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sys_attack_arc"), Hash40::new("top"), 1, 5, 2, 10, -39, 154, 0.95, true);
    }
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert(name.into(), MoveSourceSnapshot { body: source.into(), captures: Vec::new() });
        let mut calls = crate::acmd::parse_effect_script(source).to_effect_calls();
        assert_eq!(calls.len(), 3);
        calls[2].active_start = 25;
        calls[2].active_end = 25;
        edits.effect_calls_full.insert(name.into(), calls.clone());
        assert_eq!(preserved_random_effect_lines(&edits, name).unwrap().len(), 1);
        let mut changed = edits.clone();
        changed.effect_calls_full.get_mut(name).unwrap()[0].active_start += 1;
        assert!(preserved_random_effect_lines(&changed, name).is_err());
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().scoped_acmd.push(
            crate::mod_project::ScopedAcmdEdits { binding: binding(), edits });
        let roster = project.roster.clone();
        let generated = hybrid_acmd_source(&mut project, &roster, &|_| true).unwrap().unwrap().text;
        assert!(generated.contains("unsafe fn EFFECT_FOLLOW_RND("));
        assert!(generated.contains("drz.to_f32(), follow"));
        assert!(generated.contains("super::super::visionary_original_acmd("));
        assert!(generated.contains("unsafe fn visionary_original_acmd("));
        assert!(!generated.contains("crate::visionary_original_acmd("));
    }

    #[test]
    fn scoped_effect_deltas_rebuild_only_from_matching_saved_baselines() {
        use crate::data::{EffectCallEdit, EffectCallOp};
        let name = "attack_s3_s";
        let source = r#"unsafe extern "C" fn effect_attacks3(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 3.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sys_attack_arc"), Hash40::new("top"), 1, 5, 2, 10, -39, 154, 0.95, true);
    }
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert(name.into(), MoveSourceSnapshot { body: source.into(), captures: Vec::new() });
        let original = crate::acmd::parse_effect_script(source).to_effect_calls()[0].clone();
        let mut modified = original.clone();
        modified.scale = 2.0;
        edits.effect_calls.insert(name.into(), vec![EffectCallEdit {
            index: 0, op: EffectCallOp::Modify(modified), pristine: Some(original.clone()),
        }]);
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().scoped_acmd.push(
            crate::mod_project::ScopedAcmdEdits { binding: binding(), edits });
        let mut stale = project.clone();
        stale.fighters.get_mut("mario").unwrap().scoped_acmd[0].edits
            .effect_calls.get_mut(name).unwrap()[0].pristine = None;
        assert!(materialize_scoped_effect_lists(&mut stale, &|_| true).is_err());
        assert!(materialize_scoped_effect_lists(&mut project.clone(), &|_| false).is_err());
        materialize_scoped_effect_lists(&mut project, &|_| true).unwrap();
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        assert_eq!(snapshot["spawn_rules_scoped"][0]["scale"], json!(2.0));
    }

    #[test]
    fn native_effect_transform_export_is_scoped_and_rejects_retime() {
        let source = r#"unsafe extern "C" fn effect_attacks3(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 3.0);
    if macros::is_excute(agent) {
        macros::EFFECT_FOLLOW(agent, Hash40::new("sys_attack_arc"), Hash40::new("top"), 1, 5, 2, 10, -39, 154, 0.95, true);
    }
}"#;
        let mut edits = crate::mod_project::AcmdEdits::default();
        edits.move_sources.insert("attack_s3_s".into(), MoveSourceSnapshot {
            body: source.into(), captures: Vec::new(),
        });
        let mut calls = crate::acmd::parse_effect_script(source).to_effect_calls();
        assert_eq!(calls.len(), 1);
        calls[0].scale = 3.0;
        edits.effect_calls_full.insert("attack_s3_s".into(), calls.clone());
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().scoped_acmd.push(
            crate::mod_project::ScopedAcmdEdits { binding: binding(), edits });
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        let rule = &snapshot["spawn_rules_scoped"][0];
        assert_eq!(rule["scale"], json!(3.0));
        assert_eq!(rule["fighter_kind"], json!(0));
        assert_eq!(rule["costume_slots"], json!([0]));
        assert_eq!(rule["eff_hash"], json!(super::super::effect_name_hash("sys_attack_arc")));
        let edits = &mut project.fighters.get_mut("mario").unwrap().scoped_acmd[0].edits;
        calls[0].scale = 0.95;
        calls[0].rate = Some(0.25);
        calls[0].tint = Some([1.0, 0.0, 0.0]);
        calls[0].alpha = Some(0.5);
        edits.effect_calls_full.insert("attack_s3_s".into(), calls.clone());
        let rules = effect_transform_rules(edits, "attack_s3_s", 0, &[0]).unwrap();
        assert_eq!(rules.len(), 1);
        assert!(rules[0].get("scale").is_none());
        assert_eq!(rules[0]["rate"], json!(0.25));
        assert_eq!(rules[0]["tint"], json!([1.0, 0.0, 0.0]));
        assert_eq!(rules[0]["alpha"], json!(0.5));
        calls[0].alpha = Some(1.5);
        edits.effect_calls_full.insert("attack_s3_s".into(), calls.clone());
        assert!(effect_transform_rules(edits, "attack_s3_s", 0, &[0]).is_err());
        calls[0].alpha = Some(0.5);
        calls[0].rate = None;
        calls[0].tint = None;
        calls[0].alpha = None;
        calls[0].particle_tint = Some([0.0, 1.0, 0.0]);
        calls[0].camera_offset = Some(2.0);
        calls[0].scale_w = Some(vec![2.0, 3.0, 4.0]);
        edits.effect_calls_full.insert("attack_s3_s".into(), calls.clone());
        let rules = effect_transform_rules(edits, "attack_s3_s", 0, &[0]).unwrap();
        assert_eq!(rules[0]["particle_tint"], json!([0.0, 1.0, 0.0]));
        assert_eq!(rules[0]["camera_offset"], json!(2.0));
        assert_eq!(rules[0]["scale_w"], json!([2.0, 3.0, 4.0]));
        assert!(rules[0].get("tint").is_none());
        calls[0].scale_w = Some(vec![]);
        edits.effect_calls_full.insert("attack_s3_s".into(), calls.clone());
        assert!(effect_transform_rules(edits, "attack_s3_s", 0, &[0]).is_err());
        calls[0].scale_w = Some(vec![2.0]);
        calls[0].active_start += 1;
        edits.effect_calls_full.insert("attack_s3_s".into(), calls);
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
        let roster = project.roster.clone();
        let source = hybrid_acmd_source(&mut project, &roster, &|_| true).unwrap().unwrap();
        assert!(source.text.contains("set_costume(vec![0])"));
        assert!(source.text.contains("effect_attacks3"));
        let dir = tempfile::tempdir().unwrap();
        let (package, guarded) = shared_export::package(&dir.path().join("modproject.json"),
            dir.path(), json!({}), Some(source), &project).unwrap();
        assert_eq!(package["script_groups"], json!([{
            "agent": hash40::hash40("mario").0, "slots": [0],
            "scripts": [hash40::hash40("effect_attacks3").0]
        }]));
        assert!(guarded.unwrap().contains("shared::enabled()"));
        assert!(project.fighters["mario"].scoped_acmd[0].edits.effect_calls_full.is_empty());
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
    fn inactive_history_is_excluded_only_from_the_export_copy() {
        let mut project = ModProjectFile::default();
        let data = project.fighters.entry("mario".into()).or_default();
        let rule = cancel_rules::CancelRule { enabled: true, binding: None,
            targets: vec![cancel_rules::CancelTarget::Grab], ..Default::default() };
        data.cancel_rules.insert("attack_11".into(), vec![rule.clone(),
            cancel_rules::CancelRule { binding: Some(binding()), ..rule }]);
        let mut runtime = project.clone();
        let notes = exclude_inactive_legacy(&mut runtime);
        assert_eq!(notes.len(), 1);
        assert_eq!(project.fighters["mario"].cancel_rules["attack_11"].len(), 2);
        assert_eq!(runtime.fighters["mario"].cancel_rules["attack_11"].len(), 1);
        assert!(runtime.fighters["mario"].cancel_rules["attack_11"][0].binding.is_some());
    }

    #[test]
    fn parked_global_effect_tweaks_are_not_reactivated_by_export() {
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().live_tweaks.push(
            crate::mod_project::LiveTweak {
                effect_name: "sys_smash_flash".into(), color: Some([1.0, 0.5, 0.5, 1.0]),
                speed: Some(2.0),
            });
        let mut runtime = project.clone();
        let notes = exclude_inactive_legacy(&mut runtime);
        assert!(notes.iter().any(|note| note.contains("sys_smash_flash")));
        assert!(runtime.fighters["mario"].live_tweaks.is_empty());
        assert_eq!(project.fighters["mario"].live_tweaks.len(), 1);
    }

    #[test]
    fn preflight_reports_independent_refusals_without_accepting_partial_export() {
        let mut project = ModProjectFile::default();
        for fighter in ["mario", "captain"] {
            project.fighters.entry(fighter.into()).or_default().cancel_rules.insert(
                "attack_12".into(), vec![cancel_rules::CancelRule {
                    enabled: true, binding: None, targets: vec![cancel_rules::CancelTarget::Grab],
                    ..Default::default()
                }]);
        }
        let issues = runtime_preflight_issues(&project, &|_| true);
        assert_eq!(issues.len(), 2);
        assert!(issues.iter().any(|issue| issue.contains("captain/attack_12")));
        assert!(issues.iter().any(|issue| issue.contains("mario/attack_12")));
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
    }

    #[test]
    fn combat_exports_are_stable_across_fighter_load_orders() {
        let export = |order: [i32; 3]| {
            let rules = order.into_iter().map(|kind| {
                let edit = MovementEdit {
                    binding: binding(), motion: 0xdde67d935, points: vec![Point::default()],
                    native: Vec::new(), cape_timing: None, control_tuning: None,
                };
                (kind, &[0u8][..], edit.wire().into_iter().next().unwrap())
            }).collect();
            let mut rows = Vec::new();
            append_complete_family(&mut rows, "test", 3, rules).unwrap();
            rows
        };
        assert_eq!(export([1, 0, 1]), export([0, 1, 1]));
    }

    #[test]
    fn incomplete_live_family_is_never_exported() {
        assert!(append_complete_family(&mut Vec::new(), "Shieldstun", 1, Vec::new()).is_err());
    }

    #[test]
    fn validation_project_keeps_two_added_phases_on_one_slot() {
        let mut project: ModProjectFile = serde_json::from_str(include_str!(
            "../../tests/validation_projects/hitbox-phases/modproject.json"
        )).unwrap();
        project.migrate().unwrap();
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        let rows = snapshot["hitbox_rules_scoped"].as_array().unwrap();
        let events: Vec<_> = rows.iter().filter_map(|r| r.get("inject"))
            .filter(|inj| !inj.is_null()).collect();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["command"], "ATTACK_NEW");
        assert_eq!(events[0]["args"][3]["v"], 8.0);
        assert_eq!(events[1]["command"], "ATTACK_PHASE");
        assert_eq!(events[1]["args"][3]["v"], 3.0);
        assert_eq!(events[2]["command"], "ATTACK_CLEAR_ID");
        assert_eq!(events[2]["frame"], 18.0);
        let record = &project.fighters["mario"].scoped_acmd[0].edits.acmd["appeal_hi_r"];
        assert_eq!(record.script.editor_hitboxes()[1].transition, crate::data::HitTransition::Automatic);
        assert_eq!(record.hitboxes[1].transition, crate::data::HitTransition::Continue);
    }

    #[test]
    fn collision_export_matches_live_planner() {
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
        let rules = collision_rules(&record, &source, 0x99c52257e, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(serde_json::to_value(&rules[0]).unwrap()["overrides"], json!({"damage":20.0}));
        // The native clear on frame 5 falls inside the new late phase.
        for mode in [crate::data::HitTransition::Continue, crate::data::HitTransition::NewHit] {
            let mut phases = record.clone();
            let mut next = phases.hitboxes[0].clone();
            next.active_start = 5;
            next.active_end = 7;
            next.damage = 6.0;
            next.transition = mode;
            phases.hitboxes.push(next);
            phases.script = rebuild_script_from_hitboxes(&original, &phases.hitboxes);
            let exported = collision_rules(&phases, &source, 123, &[]).unwrap();
            let (live, missing, error, refused) = VisionaryApp::collision_rules_for(
                123, &phases.hitboxes_pristine, &phases.hitboxes, &[]);
            assert!(!missing && !refused && error.is_none());
            assert_eq!(serde_json::to_value(&exported).unwrap(), serde_json::to_value(&live).unwrap());
            let commands: Vec<_> = live.iter().filter_map(|r| r.inject.as_ref())
                .map(|inj| (inj.frame, inj.command.as_deref().unwrap())).collect();
            if mode == crate::data::HitTransition::Continue {
                assert_eq!(commands, [(4.0, "ATTACK_PHASE"), (7.0, "ATTACK_CLEAR_ID")]);
            } else {
                assert_eq!(commands, [(4.0, "ATTACK_CLEAR_ID"), (4.0, "ATTACK_NEW"), (7.0, "ATTACK_CLEAR_ID")]);
            }
            assert!(live.iter().any(|r| r.category == crate::game_link::CAT_ATTACK_LIFETIME
                && r.frame_start.is_some_and(|f| f <= 4.0) && r.frame_end.is_some_and(|f| f >= 5.0)));
        }
        let mut replacement = record.clone();
        replacement.hitboxes = replacement.hitboxes_pristine.clone();
        let mut late = replacement.hitboxes[0].clone();
        late.active_start += 1;
        late.damage = 10.0;
        replacement.hitboxes.push(late);
        replacement.script = rebuild_script_from_hitboxes(&original, &replacement.hitboxes);
        let late_rules = collision_rules(&replacement, &source, 0x99c52257e, &[]).unwrap();
        assert_eq!(late_rules.len(), 1);
        assert!(late_rules[0].inject.is_some());
        record.hitboxes[0].angle = 45;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0x99c52257e, &[]).unwrap();
        assert_eq!(serde_json::to_value(&rules[0]).unwrap()["overrides"], json!({"damage":20.0,"angle":45}));
        let saved = record.hitboxes[0].clone();
        record.hitboxes[0].setoff_kind = "UNKNOWN_SETOFF_CONSTANT".into();
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        assert!(collision_rules(&record, &source, 0x99c52257e, &[]).is_err());
        record.hitboxes[0] = saved;
        let mut added = record.hitboxes[0].clone();
        added.id = 1;
        added.active_start = 6;
        added.active_end = 8;
        record.hitboxes.push(added);
        record.hitboxes[0].active_end = 6;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0x99c52257e, &[]).unwrap();
        let (live, missing, lifetime, refused) = VisionaryApp::collision_rules_for(
            0x99c52257e, &record.hitboxes_pristine, &record.hitboxes, &[]);
        assert!(!missing && lifetime.is_none() && !refused);
        assert_eq!(serde_json::to_value(&rules).unwrap(), serde_json::to_value(&live).unwrap());
        assert!(rules.iter().any(|rule| rule.category == 0 && rule.inject.is_some()));
        assert!(rules.iter().any(|rule| rule.category == crate::game_link::CAT_ATTACK_LIFETIME));
        record.hitboxes.clear();
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0x99c52257e, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert!(rules[0].suppress);
        let mut moved = record.hitboxes_pristine[0].clone();
        moved.active_start += 4;
        moved.active_end += 4;
        record.hitboxes.push(moved);
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0x99c52257e, &[]).unwrap();
        assert!(rules.iter().any(|rule| rule.suppress));
        assert!(rules.iter().any(|rule| rule.category == 0 && rule.inject.is_some()));
        record.hitboxes[0].func = "ATTACK_FP".into();
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        assert!(collision_rules(&record, &source, 0x99c52257e, &[]).is_err());
    }

    #[test]
    fn repeated_attack_phases_can_be_reordered_or_individually_removed() {
        let attack = |damage: f32| format!(
            "macros::ATTACK(agent, 1, 0, Hash40::new(\"top\"), {damage:.1}, 361, 100, 0, 30, 4.0, 0.0, 8.0, 0.0, None, None, None, 1.0, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new(\"collision_attr_normal\"), *ATTACK_SOUND_LEVEL_M, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);"
        );
        let source = MoveSourceSnapshot {
            body: format!("unsafe extern \"C\" fn game_attackairn(agent: &mut L2CAgentBase) {{\nframe(agent.lua_state_agent, 3.0);\nif macros::is_excute(agent) {{\n{}\n}}\nframe(agent.lua_state_agent, 6.0);\nif macros::is_excute(agent) {{\n{}\n}}\nframe(agent.lua_state_agent, 12.0);\nif macros::is_excute(agent) {{\nAttackModule::clear_all(agent.module_accessor);\n}}\n}}\n", attack(8.0), attack(5.0)),
            captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        assert_eq!(pristine.len(), 2);
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "attack_air_n".into(),
            script: rebuild_script_from_hitboxes(&original, &pristine),
            hitboxes_pristine: pristine.clone(), hitboxes: pristine.clone(),
            slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        record.hitboxes.swap(0, 1);
        record.hitboxes[0].size = 7.0;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0xc3a4e2597, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].overrides.as_ref().unwrap().size, Some(7.0));
        record.hitboxes = vec![pristine[0].clone()];
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0xc3a4e2597, &[]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules[0].suppress);
        assert_eq!(rules[0].hitbox_id, Some(1));
        assert_eq!(rules[0].overrides.as_ref().unwrap().source_attack, Some([5.0, 361.0, 100.0, 0.0, 30.0]));
        let clear = &rules[1];
        assert_eq!(clear.category, crate::game_link::CAT_ATTACK_LIFETIME);
        assert_eq!(clear.hitbox_id, Some(1));
        assert_eq!(clear.inject.as_ref().unwrap().command.as_deref(), Some("ATTACK_CLEAR_ID"));
        assert_eq!(clear.inject.as_ref().unwrap().frame, 5.0);

        // Deleting the first phase must not clear the remaining late phase.
        record.hitboxes = vec![pristine[1].clone()];
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 0xc3a4e2597, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert!(rules[0].suppress);

        record.hitboxes = vec![pristine[0].clone()];
        record.hitboxes[0].active_end = 10;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        assert!(collision_rules(&record, &source, 0xc3a4e2597, &[]).is_err());
    }

    #[test]
    fn native_specialized_collision_export() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_catch(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 6.0);
if macros::is_excute(agent) {
    macros::CATCH(agent, 0, Hash40::new("top"), 3.0, 0.0, 6.0, 5.0, Some(0.0), Some(6.0), Some(10.0), *FIGHTER_STATUS_KIND_CAPTURE_PULLED, *COLLISION_SITUATION_MASK_GA);
}
frame(agent.lua_state_agent, 8.0);
if macros::is_excute(agent) {
    GrabModule::clear_all(agent.module_accessor);
}
}
"#.into(), captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        assert_eq!(pristine.len(), 1);
        assert_eq!(pristine[0].category, 1);
        let mut current = pristine.clone();
        current[0].size = 8.0;
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "catch".into(),
            script: rebuild_script_from_hitboxes(&original, &current),
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].category, 1);
        assert_eq!(rules[0].overrides.as_ref().unwrap().size, Some(8.0));
        record.hitboxes[0].active_end += 1;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        assert!(collision_rules(&record, &source, 123, &[]).is_err());
    }

    #[test]
    fn native_absolute_damage_targets_kind_not_id() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_throwf(agent: &mut L2CAgentBase) {
if macros::is_excute(agent) {
    macros::ATTACK_ABS(agent, *FIGHTER_ATTACK_ABSOLUTE_KIND_THROW, 0, 7.0, 45, 80, 0, 40, 0.0, 1.0, *ATTACK_LR_CHECK_F, 0.0, true, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_NONE, *ATTACK_REGION_THROW);
    macros::ATTACK_ABS(agent, *FIGHTER_ATTACK_ABSOLUTE_KIND_CATCH, 0, 3.0, 361, 100, 0, 0, 0.0, 1.0, *ATTACK_LR_CHECK_F, 0.0, true, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_NONE, *ATTACK_REGION_THROW);
}
}
"#.into(), captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        assert_eq!(pristine.len(), 2);
        let mut current = pristine.clone();
        let catch = current.iter_mut().find(|h| VisionaryApp::absolute_rule_key(h) == Some(1)).unwrap();
        catch.damage = 12.0;
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "throw_f".into(),
            script: rebuild_script_from_hitboxes(&original, &current),
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].category, crate::game_link::CAT_ABS);
        assert_eq!(rules[0].hitbox_id, Some(1));
        assert_eq!(rules[0].overrides.as_ref().unwrap().damage, Some(12.0));
        record.hitboxes.iter_mut().find(|h| VisionaryApp::absolute_rule_key(h) == Some(0)).unwrap().damage = 20.0;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|r| r.hitbox_id == Some(0) && r.overrides.as_ref().unwrap().damage == Some(20.0)));
    }

    #[test]
    fn native_wind_replacement_and_fixed_lifetime() {
        let wind = crate::data::WindboxData {
            command: "AREA_WIND_2ND_RAD_arg9".into(),
            args: vec![0.0, 1.0, 80.0, 300.0, 0.8, 4.0, 12.0, 24.0, 50.0],
        };
        let original = wind.to_hitbox(10);
        let mut edited = original.clone();
        edited.wind.as_mut().unwrap().args[1] = 2.5;
        assert_eq!(validate_specialized_edits(&[original.clone()], &[edited.clone()]).unwrap(), (0, 3));
        let (rules, missing, lifetime, refused) = VisionaryApp::collision_rules_for(123, &[original.clone()], &[edited.clone()], &[]);
        assert!(!missing && lifetime.is_none() && !refused);
        assert_eq!(rules.len(), 3);
        assert!(rules[0].suppress);
        assert_eq!(rules[1].inject.as_ref().unwrap().command.as_deref(), Some("AREA_WIND_2ND_RAD_arg9"));
        edited.wind.as_mut().unwrap().args[8] = 60.0;
        assert!(validate_specialized_edits(&[original], &[edited]).is_err());
    }

    #[test]
    fn native_ignore_throw_preserves_macro_and_rejects_retiming() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    macros::ATTACK_IGNORE_THROW(agent, 0, 0, Hash40::new("top"), 2.0, 361, 100, 0, 30, 4.0, 0.0, 8.0, 0.0, None, None, None, 1.0, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_M, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);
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
        assert_eq!(pristine[0].func, "ATTACK_IGNORE_THROW");
        let mut current = pristine.clone();
        current[0].damage = 30.0;
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "attack_11".into(),
            script: rebuild_script_from_hitboxes(&original, &current),
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].func.as_deref(), Some("ATTACK_IGNORE_THROW"));
        assert_eq!(rules[0].overrides.as_ref().unwrap().damage, Some(30.0));
        record.hitboxes[0].active_end += 1;
        record.script = rebuild_script_from_hitboxes(&original, &record.hitboxes);
        assert!(collision_rules(&record, &source, 123, &[]).is_err());
    }

    #[test]
    fn recovery_export_matches_resolved_live_rules() {
        use crate::recovery_policy::{Freefall, Source, Trigger};
        use crate::recovery_rules::{self, RecoveryEdit};
        let edit = RecoveryEdit {
            binding: binding(), source: Source::MarioNeutral,
            freefall: Freefall::AddLimited(20), trigger: Trigger::NaturalEnd,
            lock_reuse: false,
        };
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().recovery_rules.push(edit.clone());
        let snapshot = build_snapshot(&project, |_| true, Vec::new()).unwrap();
        let live = recovery_rules::resolved_wires(&[edit.clone()], |binding| Some(binding.clone()));
        assert_eq!(live.len(), 1);
        assert_eq!(snapshot["recovery_rules_scoped"], json!(live));
        assert_eq!(snapshot["hitbox_rules_scoped"], json!([]));
        assert!(build_snapshot(&project, |_| false, Vec::new()).is_err());
        project.fighters.get_mut("mario").unwrap().recovery_rules.push(edit);
        assert!(build_snapshot(&project, |_| true, Vec::new()).is_err());
    }

    #[test]
    fn native_hurtbox_status_and_armor_use_live_planner() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_attackhi4(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 5.0);
if macros::is_excute(agent) {
    macros::HIT_NODE(agent, Hash40::new("head"), *HIT_STATUS_XLU);
    damage!(agent, *MA_MSC_DAMAGE_DAMAGE_NO_REACTION, *DAMAGE_NO_REACTION_MODE_ALWAYS, 0);
}
frame(agent.lua_state_agent, 10.0);
if macros::is_excute(agent) {
    macros::HIT_NODE(agent, Hash40::new("head"), *HIT_STATUS_NORMAL);
    damage!(agent, *MA_MSC_DAMAGE_DAMAGE_NO_REACTION, *DAMAGE_NO_REACTION_MODE_NORMAL, 0);
}
}
"#.into(), captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        assert_eq!(original.to_hurtboxes().0.len(), 2);
        assert_eq!(original.to_hurtbox_conditions().len(), 2);
        let edited = crate::acmd::parse_acmd_script(&source.body
            .replace("HIT_STATUS_XLU", "HIT_STATUS_NORMAL")
            .replace("DAMAGE_NO_REACTION_MODE_ALWAYS, 0", "DAMAGE_NO_REACTION_MODE_DAMAGE_POWER, 15.0"));
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "attack_hi4".into(),
            script: edited, hitboxes_pristine: Vec::new(), hitboxes: Vec::new(),
            slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|r| r.func.as_deref() == Some("HIT_NODE")
            && r.overrides.as_ref().unwrap().hit_status == Some(0)));
        assert!(rules.iter().any(|r| r.func.as_deref() == Some("DAMAGE_NO_REACTION")
            && r.overrides.as_ref().unwrap().hurt_condition_value == Some(15.0)));
        record.script = crate::acmd::parse_acmd_script(&source.body
            .replace("HIT_STATUS_XLU", "HIT_STATUS_NORMAL")
            .replace("5.0);", "6.0);"));
        assert!(collision_rules(&record, &source, 123, &[]).is_err());
    }

    #[test]
    fn combined_attack_lifetime_and_native_hurtbox_range() {
        use crate::data::{HurtTarget, HurtboxStatus};
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_attackhi4(agent: &mut L2CAgentBase) {
    frame(agent.lua_state_agent, 7.0);
    execute(agent.lua_state_agent, 7.0);
    if macros::is_excute(agent) {
        WorkModule::on_flag(agent.module_accessor, *FIGHTER_STATUS_ATTACK_FLAG_START_SMASH_HOLD);
        JostleModule::set_status(agent.module_accessor, false);
    }
    frame(agent.lua_state_agent, 9.0);
    if macros::is_excute(agent) {
        macros::ATTACK(agent, 0, 0, Hash40::new("head"), 14.0, 120, 117, 0, 0, 5.0, 2.5, 1.1, 0.0, None, None, None, 1.0, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_POS, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_L, *COLLISION_SOUND_ATTR_KICK, *ATTACK_REGION_HEAD);
        macros::ATTACK(agent, 1, 0, Hash40::new("bust"), 14.0, 120, 117, 0, 0, 4.0, 1.0, 0.0, 0.0, None, None, None, 1.0, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_POS, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_L, *COLLISION_SOUND_ATTR_KICK, *ATTACK_REGION_HEAD);
        macros::HIT_NODE(agent, Hash40::new("head"), *HIT_STATUS_XLU);
    }
    wait(agent.lua_state_agent, 5.0);
    if macros::is_excute(agent) {
        AttackModule::clear_all(agent.module_accessor);
        HitModule::set_status_all(agent.module_accessor, HitStatus(*HIT_STATUS_NORMAL), 0);
    }
    frame(agent.lua_state_agent, 20.0);
    if macros::is_excute(agent) {
        JostleModule::set_status(agent.module_accessor, true);
    }
}"#.into(),
            captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        assert_eq!(pristine.len(), 2);
        let mut current = pristine.clone();
        for hit in &mut current { hit.active_end = 14; }
        let baseline = original.to_hurtboxes().0;
        let mut edited = rebuild_script_from_hitboxes(&original, &pristine);
        let target = HurtTarget::Bone("head".into());
        edited.replace_native_hurtbox_range_matching(&baseline, 9, 14, HurtboxStatus::Xlu,
            |candidate| candidate == &target).unwrap();
        let mut record = EditRecord {
            fighter: "mariod".into(), fighter_display: "Dr. Mario".into(),
            move_name: "attack_hi4".into(), script: rebuild_script_from_hitboxes(&edited, &current),
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: vec![],
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.iter().filter(|r| r.category == crate::game_link::CAT_ATTACK_LIFETIME).count(), 4);
        use crate::game_link::LuaArgWire as A;
        let hurt = rules.iter().find(|r| r.category == crate::game_link::CAT_HURT).unwrap();
        let inj = hurt.inject.as_ref().unwrap();
        assert_eq!(inj.command.as_deref(), Some("HURT_RANGE_NATIVE"));
        assert_eq!(inj.frame, 8.0);
        assert!(matches!(inj.args.as_slice(),
            [A::Hash(_), A::Int(2), A::Num(end), A::Num(first), A::Num(last)]
                if (*end, *first, *last) == (14.0, 8.0, 14.0)));
        record.script.stmts.push(crate::data::AcmdStmt::Raw("unrelated_change();".into()));
        assert!(collision_rules(&record, &source, 123, &[]).is_err());
    }

    #[test]
    fn structural_points_reuse_live_plans_without_discarding_other_edits() {
        use crate::data::{AcmdScript, AcmdStmt as S, ExcuteStmt as E};
        let base = AcmdScript { stmts: vec![
            S::Frame(4.0), S::Excute(vec![E::ReverseLr]),
            S::Frame(7.0), S::Excute(vec![E::SetAir]),
            S::Frame(10.0), S::Excute(vec![E::KineticClearSpeedAll, E::Raw("unchanged();".into())]),
        ] };
        let mut edited = AcmdScript { stmts: vec![
            S::Frame(5.0), S::Excute(vec![E::ReverseLr]),
            S::Frame(8.0), S::Excute(vec![E::KineticClearSpeedAll]),
            S::Frame(10.0), S::Excute(vec![E::Raw("unchanged();".into())]),
        ] };
        let (rules, changed) = structural_point_edits(&base, &base, &edited, 123, true, &[]).unwrap();
        assert!(changed);
        let mut expected = VisionaryApp::reverse_lr_rules_for(123, &base.to_reverse_lr_events(), &edited.to_reverse_lr_events());
        expected.extend(VisionaryApp::set_air_rules_for(123, &base.to_set_air_events(), &edited.to_set_air_events()));
        expected.extend(VisionaryApp::kinetic_clear_speed_all_rules_for(123, &base.to_kinetic_clear_speed_all_events(), &edited.to_kinetic_clear_speed_all_events()));
        assert_eq!(rules.len(), 5);
        assert_eq!(json!(rules), json!(expected));
        edited.stmts.push(S::Excute(vec![E::Raw("unrelated_change();".into())]));
        assert!(structural_point_edits(&base, &base, &edited, 123, true, &[]).is_err());
        edited.stmts.pop();
        edited.stmts.insert(2, S::Excute(vec![E::ReverseLr]));
        assert!(structural_point_edits(&base, &base, &edited, 123, true, &[]).is_err());
    }

    #[test]
    fn ground_friction_changes_require_verified_donors() {
        use crate::data::{AcmdScript, AcmdStmt as S, ExcuteStmt as E, KineticSetConsiderGroundFrictionCall as F};
        use crate::game_link::{CaptureLine, LuaArgWire as A};
        let call = |consider, attribute: &str| E::KineticSetConsiderGroundFriction(F {
            consider_ground_friction: consider, kinetic_energy_attribute: attribute.into(),
        });
        let base = AcmdScript { stmts: vec![S::Frame(4.0), S::Excute(vec![call(true, "1")])] };
        let edited = AcmdScript { stmts: vec![S::Frame(4.0), S::Excute(vec![call(false, "2")]),
            S::Frame(7.0), S::Excute(vec![call(true, "1")])] };
        let captures = vec![CaptureLine { kind: 0, costume: Some(0), motion: 123, frame: 3.0,
            func: F::FUNC.into(), args: vec![A::Bool(true), A::Int(1)], run: 1, common: false }];
        let (rules, changed) = structural_point_edits(&base, &base, &edited, 123, true, &captures).unwrap();
        assert!(changed);
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].overrides.as_ref().unwrap().kinetic_ground_friction, Some(false));
        assert_eq!(rules[1].inject.as_ref().unwrap().frame, 6.0);
        assert!(structural_point_edits(&base, &base, &edited, 123, true, &[]).is_err());
    }

    #[test]
    fn native_motion_rate_combines_with_collision_lifetime() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 1.0);
macros::FT_MOTION_RATE(agent, 0.75);
frame(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    macros::ATTACK(agent, 0, 0, Hash40::new("top"), 2.2, 361, 30, 0, 20, 1.2, 0.0, 6.3, 6.0, None, None, None, 1.8, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_PUNCH);
}
frame(agent.lua_state_agent, 5.0);
macros::FT_MOTION_RATE(agent, 1.0);
if macros::is_excute(agent) {
    AttackModule::clear_all(agent.module_accessor);
}
}"#.into(), captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let pristine = original.to_hitboxes();
        let mut current = pristine.clone();
        current[0].active_end += 1;
        let mut script = rebuild_script_from_hitboxes(&original, &current);
        let site = script.motion_rate_sites()[0].0;
        *script.motion_rate_mut(site).unwrap() = 0.5;
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(),
            move_name: "attack_11".into(), script,
            hitboxes_pristine: pristine, hitboxes: current, slot_scope: Some(0), slot_scopes: vec![],
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.iter().filter(|r| r.category == crate::game_link::CAT_ATTACK_LIFETIME).count(), 2);
        let rate = rules.iter().find(|r| r.category == crate::game_link::CAT_MOTION_RATE).unwrap();
        assert_eq!(rate.overrides.as_ref().unwrap().motion_rate, Some(0.5));
        assert_eq!((rate.frame_start, rate.frame_end), VisionaryApp::rule_frame_window(1));
        *record.script.motion_rate_mut(site).unwrap() = -1.0;
        assert!(collision_rules(&record, &source, 123, &[]).is_err());
    }

    #[test]
    fn injected_combat_requires_matching_spawn_and_clear() {
        let hitlag = json!({"fighter_kind":24,"costume_slots":[0],"motion":123,
            "category":crate::game_link::CAT_ATTACKER_HITLAG,"hitbox_id":2,
            "func":"ATTACK_INJECTED","frame_start":13.0,"frame_end":17.0,
            "overrides":{"atk_mod_value":1.0},"suppress":false});
        let spawn = json!({"fighter_kind":24,"costume_slots":[0],"motion":123,
            "inject":{"command":"ATTACK","frame":13.0,"args":[{"t":"i","v":2},{"t":"i","v":0}]}});
        let clear = json!({"fighter_kind":24,"costume_slots":[0],"motion":123,
            "category":crate::game_link::CAT_ATTACK_LIFETIME,"hitbox_id":2,
            "inject":{"command":"ATTACK_CLEAR_ID","frame":17.0,"args":[{"t":"i","v":2}]}});
        let mut hitstun = hitlag.clone();
        hitstun["category"] = json!(crate::game_link::CAT_ADDITIONAL_HITSTUN);
        assert!(validate_injected_combat_pairs(&[hitlag.clone(), spawn.clone()]).is_err());
        assert!(validate_injected_combat_pairs(&[hitlag.clone(), clear.clone()]).is_err());
        assert!(validate_injected_combat_pairs(&[hitlag.clone(), hitstun, spawn.clone(), clear.clone()]).is_ok());
        let mut wrong = spawn.clone();
        wrong["costume_slots"] = json!([1]);
        assert!(validate_injected_combat_pairs(&[hitlag.clone(), wrong, clear.clone()]).is_err());
        assert!(validate_injected_combat_pairs(&[hitlag, spawn.clone(), spawn, clear]).is_err());
    }

    #[test]
    fn bounded_structural_hurtbox_ranges_use_existing_planner() {
        use crate::data::{HurtTarget, HurtboxStatus};
        let native = crate::acmd::parse_acmd_script(r#"unsafe extern "C" fn game_attackhi4(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 9.0);
if macros::is_excute(agent) {
    macros::HIT_NODE(agent, Hash40::new("head"), *HIT_STATUS_XLU);
}
wait(agent.lua_state_agent, 4.0);
if macros::is_excute(agent) {
    HitModule::set_status_all(agent.module_accessor, HitStatus(*HIT_STATUS_NORMAL), 0);
}
}"#);
        let baseline = native.to_hurtboxes().0;
        let mut edited = native.clone();
        let target = HurtTarget::Bone("head".into());
        edited.replace_native_hurtbox_range_matching(&baseline, 5, 12, HurtboxStatus::Xlu,
            |candidate| candidate == &target).unwrap();
        let rules = structural_hurtbox_rules(&native, &edited, 123, "mario").unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].inject.as_ref().unwrap().command.as_deref(), Some("HURT_RANGE_NATIVE"));
        assert!(structural_hurtbox_rules(&native, &edited, 123, "kirby").is_err());
        // The same atomic wire covers end-only edits without changing live
        // planning. Verify both shorter and longer ranges and their union.
        for end in [10, 14] {
            use crate::game_link::LuaArgWire as A;
            let mut end_only = native.clone();
            end_only.replace_native_hurtbox_range_matching(&baseline, 9, end, HurtboxStatus::Xlu,
                |candidate| candidate == &target).unwrap();
            let rules = structural_hurtbox_rules(&native, &end_only, 123, "mario").unwrap();
            assert_eq!(rules.len(), 1);
            let inj = rules[0].inject.as_ref().unwrap();
            assert_eq!(inj.command.as_deref(), Some("HURT_RANGE_NATIVE"));
            assert_eq!(inj.frame, 8.0);
            assert!(matches!(inj.args.as_slice(),
                [A::Hash(_), A::Int(2), A::Num(stop), A::Num(first), A::Num(last)]
                    if (*stop, *first, *last) == (end as f32, 8.0, end.max(12) as f32)));
        }

        let base = crate::acmd::parse_acmd_script(r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    AttackModule::clear_all(agent.module_accessor);
}
}"#);
        let mut edited = base.clone();
        edited.replace_hurtbox_range(&[], HurtTarget::Group(1), 2, 5,
            "HIT_STATUS_XLU".into(), "HIT_STATUS_NORMAL".into());
        let rules = structural_hurtbox_rules(&base, &edited, 123, "mario").unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].inject.as_ref().unwrap().frame, 1.0);
        assert_eq!(rules[1].inject.as_ref().unwrap().frame, 5.0);
        edited.remove_hurtbox(1);
        assert!(structural_hurtbox_rules(&base, &edited, 123, "mario").is_err());
    }

    #[test]
    fn saved_structural_ranges_at_native_attack_frames() {
        use crate::data::{HurtTarget, HurtboxStatus};
        let attack = r#"macros::ATTACK(agent, 0, 0, Hash40::new("top"), 2.2, 361, 30, 0, 20, 1.2, 0.0, 6.3, 6.0, None, None, None, 1.8, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);"#;
        for native in [false, true] {
            let (start, end, frame, extra, reset, target, move_name) = if native {
                (5, 12, 9, r#"macros::HIT_NODE(agent, Hash40::new("head"), *HIT_STATUS_XLU);"#,
                    "HitModule::set_status_all(agent.module_accessor, HitStatus(*HIT_STATUS_NORMAL), 0);",
                    HurtTarget::Bone("head".into()), "attack_hi4")
            } else {
                (2, 5, 2, "", "", HurtTarget::Group(1), "attack_11")
            };
            let duration = if native { 4 } else { 2 };
            let source = MoveSourceSnapshot {
                body: format!(r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {{
frame(agent.lua_state_agent, {frame}.0);
if macros::is_excute(agent) {{
    {attack}
    {extra}
}}
wait(agent.lua_state_agent, {duration}.0);
if macros::is_excute(agent) {{
    AttackModule::clear_all(agent.module_accessor);
    {reset}
    WorkModule::on_flag(agent.module_accessor, *FIGHTER_STATUS_ATTACK_FLAG_ENABLE_COMBO);
}}
frame(agent.lua_state_agent, 20.0);
if macros::is_excute(agent) {{
    WorkModule::on_flag(agent.module_accessor, *FIGHTER_STATUS_ATTACK_FLAG_ENABLE_RESTART);
}}
}}"#), captures: Vec::new(),
            };
            let original = crate::acmd::parse_acmd_script(&source.body);
            let hitboxes = original.to_hitboxes();
            assert_eq!(hitboxes.len(), 1);
            let baseline = original.to_hurtboxes().0;
            let mut edited = rebuild_script_from_hitboxes(&original, &hitboxes);
            if native {
                edited.replace_native_hurtbox_range_matching(&baseline, start, end, HurtboxStatus::Xlu,
                    |candidate| candidate == &target).unwrap();
            } else {
                edited.replace_hurtbox_range(&baseline, target, start, end,
                    "HIT_STATUS_XLU".into(), "HIT_STATUS_NORMAL".into());
            }
            let saved = rebuild_script_from_hitboxes(&edited, &hitboxes);
            let mut record = EditRecord {
                fighter: "mario".into(), fighter_display: "Mario".into(),
                move_name: move_name.into(), script: saved,
                hitboxes_pristine: hitboxes.clone(), hitboxes, slot_scope: Some(0), slot_scopes: Vec::new(),
            };
            let rules = collision_rules(&record, &source, 123, &[]).unwrap();
            assert_eq!(rules.len(), if native { 1 } else { 2 });
            record.script.stmts.push(crate::data::AcmdStmt::Raw("unrelated_change();".into()));
            assert!(collision_rules(&record, &source, 123, &[]).is_err());
        }
    }

    #[test]
    fn native_attack_mod_values_use_live_planner() {
        let source = MoveSourceSnapshot {
            body: r#"unsafe extern "C" fn game_attack11(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 2.0);
if macros::is_excute(agent) {
    macros::ATTACK(agent, 0, 0, Hash40::new("top"), 2.2, 361, 30, 0, 20, 1.2, 0.0, 6.3, 6.0, None, None, None, 1.8, 1.0, *ATTACK_SETOFF_KIND_ON, *ATTACK_LR_CHECK_F, false, 0, 0.0, 0, false, false, false, false, true, *COLLISION_SITUATION_MASK_GA, *COLLISION_CATEGORY_MASK_ALL, *COLLISION_PART_MASK_ALL, false, Hash40::new("collision_attr_normal"), *ATTACK_SOUND_LEVEL_S, *COLLISION_SOUND_ATTR_PUNCH, *ATTACK_REGION_PUNCH);
}
frame(agent.lua_state_agent, 3.0);
if macros::is_excute(agent) {
    macros::ATK_POWER(agent, 0, 4.0);
    macros::ATK_SET_SHIELD_SETOFF_MUL(agent, 0, 1.5);
}
frame(agent.lua_state_agent, 5.0);
if macros::is_excute(agent) {
    AttackModule::clear_all(agent.module_accessor);
}
}"#.into(), captures: Vec::new(),
        };
        let original = crate::acmd::parse_acmd_script(&source.body);
        let hitboxes = original.to_hitboxes();
        assert_eq!(original.to_attack_mods().len(), 2);
        let changed = crate::acmd::parse_acmd_script(&source.body
            .replace("ATK_POWER(agent, 0, 4.0)", "ATK_POWER(agent, 0, 20.0)")
            .replace("ATK_SET_SHIELD_SETOFF_MUL(agent, 0, 1.5)", "ATK_SET_SHIELD_SETOFF_MUL(agent, 0, 3.0)"));
        let mut record = EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: "attack_11".into(),
            script: rebuild_script_from_hitboxes(&changed, &hitboxes),
            hitboxes_pristine: hitboxes.clone(), hitboxes, slot_scope: Some(0), slot_scopes: Vec::new(),
        };
        let rules = collision_rules(&record, &source, 123, &[]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().any(|r| r.category == crate::game_link::CAT_ATK_POWER
            && r.overrides.as_ref().unwrap().atk_mod_value == Some(20.0)));
        assert!(rules.iter().any(|r| r.category == crate::game_link::CAT_ATK_SETOFF_MUL
            && r.overrides.as_ref().unwrap().atk_mod_value == Some(3.0)));
        record.script = crate::acmd::parse_acmd_script(&source.body
            .replace("ATK_POWER(agent, 0, 4.0)", "ATK_POWER(agent, 1, 20.0)"));
        assert!(collision_rules(&record, &source, 123, &[]).is_err());
    }

    #[test]
    fn native_attack_mod_only_edit_is_committed() {
        let mut state = crate::data::AppState::default();
        state.set_script(crate::acmd::parse_acmd_script(r#"unsafe extern "C" fn game_attacklw4(agent: &mut L2CAgentBase) {
frame(agent.lua_state_agent, 15.0);
if macros::is_excute(agent) {
    macros::ATK_POWER(agent, 0, 10);
}
}"#));
        assert_eq!(state.attack_mods_pristine.len(), 1);
        assert!(!VisionaryApp::should_commit_game_edits(&state, false));
        *state.script.attack_mod_stmt_mut(0).unwrap() = crate::data::ExcuteStmt::AttackMod {
            kind: crate::data::AttackModKind::Power, id: 0, value: 40.0,
        };
        assert_eq!(state.hitboxes, state.hitboxes_pristine);
        assert!(VisionaryApp::should_commit_game_edits(&state, false));
        let saved = rebuild_script_from_hitboxes(&state.script, &state.hitboxes);
        assert_eq!(saved.to_attack_mods()[0].value, 40.0);
        let rules = VisionaryApp::attack_mod_rules_for(123, &state.attack_mods_pristine,
            &saved.to_attack_mods());
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].overrides.as_ref().unwrap().atk_mod_value, Some(40.0));
    }
}
