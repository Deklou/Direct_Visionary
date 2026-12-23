use super::VisionaryApp;
use crate::data::{HurtTarget, HurtboxState, HurtboxStatus};
use crate::game_link::HitboxRuleWire;
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::collections::HashSet;

// Saving can reorder simultaneous HIT_NODE calls. Compare schedules per bone,
// never the ordinal in the script. Every edited node needs its native anchors
// and its own explicit reset. A global reset cannot prove independence.
pub(super) fn plan(
    motion: u64,
    old: &[HurtboxState],
    new: &[HurtboxState],
) -> Result<Vec<HitboxRuleWire>> {
    let mut groups = BTreeMap::new();
    let mut order = Vec::new();
    for (side, states) in [old, new].into_iter().enumerate() {
        for state in states {
            let HurtTarget::Bone(name) = &state.target else {
                bail!("HIT_NODE mixed with {:?}", state.target);
            };
            let pair = groups.entry(name).or_insert_with(|| {
                order.push(name);
                [Vec::new(), Vec::new()]
            });
            pair[side].push(state);
        }
    }
    let mut rules = Vec::new();
    let mut keys = HashSet::new();
    let status = |s: &HurtboxState| HurtboxStatus::from_acmd_value(&s.status);
    for bone in order {
        let [before, after] = &groups[bone];
        let [native, reset] = before.as_slice() else {
            bail!("HIT_NODE {bone}: expected one native range and reset");
        };
        let key = VisionaryApp::hurtbox_target_key(&native.target);
        if bone.trim().is_empty()
            || key == 0
            || !keys.insert(key)
            || status(native) == HurtboxStatus::Normal
            || status(reset) != HurtboxStatus::Normal
            || reset.active_start != native.active_end.saturating_add(1)
            || reset.active_start >= 9999
        {
            bail!("HIT_NODE {bone}: ambiguous target or native reset");
        }
        let rule = VisionaryApp::native_hurtbox_range_rule(motion, before, after)
            .map_err(|_| anyhow::anyhow!("HIT_NODE {bone}: invalid or disjoint range"))?;
        let mut active = after.iter().filter(|s| status(s) != HurtboxStatus::Normal);
        let Some(first) = active.next() else {
            bail!("HIT_NODE {bone}: missing active range");
        };
        let end = active.last().unwrap_or(first).active_end;
        let start = first.active_start;
        let mut frames = vec![native.active_start, reset.active_start, start, end + 1];
        frames.sort_unstable();
        frames.dedup();
        if frames.len() != after.len()
            || frames.iter().zip(after).any(|(&frame, s)| {
                let expected = if (start..=end).contains(&frame) {
                    status(first)
                } else {
                    HurtboxStatus::Normal
                };
                s.active_start != frame || status(s) != expected
            })
        {
            bail!("HIT_NODE {bone}: missing anchor, duplicate call or invalid reset");
        }
        if start != native.active_start || end != native.active_end {
            rules.push(rule);
        } else if status(first) != status(native) {
            bail!("HIT_NODE {bone}: separate the status edit from the range edit");
        }
    }
    Ok(rules)
}
