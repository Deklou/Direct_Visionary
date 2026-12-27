//! Live lifetime rules for ordinary ATTACK hitboxes.
use super::VisionaryApp;
use crate::data::Hitbox;
use crate::game_link::{HitboxRuleWire, InjectRuleWire, LuaArgWire, CAT_ATTACK_LIFETIME};
use std::collections::BTreeSet;

/// A new ordinary ATTACK must own its ID for the entire move, with a known
/// pristine baseline and a finite lifetime. Never treat a moved native ID as added.
pub(super) fn unique_added_attack_phase(
    current: &[Hitbox], pristine: &[Hitbox], id: u32, start: u32, end: u32,
) -> bool {
    let uses_id = |hb: &&Hitbox| {
        matches!(hb.category, 0 | crate::data::CAT_ATTACK_FP) && hb.id == id
    };
    if id >= 8 || start == 0 || start > end || end >= 9999
        || pristine.is_empty() || pristine.iter().any(|hb| uses_id(&hb))
    {
        return false;
    }
    let mut matching = current.iter().filter(uses_id);
    let Some(hb) = matching.next() else { return false; };
    matching.next().is_none() && hb.category == 0 && hb.part == 0 && hb.func == "ATTACK"
        && hb.active_start == start && hb.active_end == end
}


/// Duration rules for moved ATTACK spawns, indexed by edited hitbox.
/// Unsafe same-ID retimings are ignored instead of half-applied.
pub(super) struct RetimedAttackPlan {
    pub(super) rules_by_index: Vec<Vec<HitboxRuleWire>>,
    pub(super) skipped_ids: BTreeSet<u32>,
    pub(super) error: Option<&'static str>,
}

impl RetimedAttackPlan {
    /// Do not suppress a native ATTACK unless its retimed replacement can be built.
    /// Both callers consult skipped_ids before emitting either side of the edit.
    pub(super) fn block_missing_retimed_donors(
        &mut self,
        edited: &[Hitbox],
        mut can_inject: impl FnMut(&Hitbox) -> bool,
    ) -> bool {
        let mut missing = false;
        for (index, rules) in self.rules_by_index.iter().enumerate() {
            if !rules.is_empty() && !can_inject(&edited[index]) {
                self.skipped_ids.insert(edited[index].id);
                missing = true;
            }
        }
        if missing {
            for (index, rules) in self.rules_by_index.iter_mut().enumerate() {
                if self.skipped_ids.contains(&edited[index].id) {
                    rules.clear();
                }
            }
        }
        missing
    }
}

impl VisionaryApp {
    pub(super) fn attack_clear_id_rule(motion: u64, id: u32, end: u32, siblings: &[Hitbox]) -> HitboxRuleWire {
        let clear_frame = Self::script_to_motion_frame(end.saturating_add(1));
        // A final phase can be cleared on the first tick after its end even if
        // animation speed skips the half-frame bucket. Keep the existing guard
        // when a later phase could already occupy this ID.
        let has_later_phase = siblings.iter().any(|hit|
            hit.category == 0 && hit.id == id && hit.active_start > end);
        HitboxRuleWire {
            motion,
            category: CAT_ATTACK_LIFETIME,
            hitbox_id: Some(id as u64),
            suppress: false,
            frame_start: None,
            frame_end: has_later_phase.then_some(clear_frame + 0.5),
            overrides: None,
            inject: Some(InjectRuleWire {
                frame: clear_frame,
                args: vec![LuaArgWire::Int(id as i64)],
                command: Some("ATTACK_CLEAR_ID".into()),
            }),
            func: None,
        }
    }

    /// Removing a native replacement must also end the retained previous phase.
    /// Restrict this to deletion-only timelines; retiming and duration edits have
    /// their own lifetime planning and must not receive an extra clear.
    pub(super) fn deleted_attack_phase_clear_rule(
        motion: u64,
        removed: &Hitbox,
        pristine: &[Hitbox],
        current: &[Hitbox],
    ) -> Option<HitboxRuleWire> {
        if removed.category != 0 || removed.func != "ATTACK" || removed.id > 7
            || removed.active_start <= 1
        {
            return None;
        }
        let same_id = |h: &Hitbox| h.category == 0 && h.id == removed.id;
        let native: Vec<_> = pristine.iter().filter(|h| same_id(h)).collect();
        let retained: Vec<_> = current.iter().filter(|h| same_id(h)).collect();
        if retained.iter().any(|h| h.func != "ATTACK" || !native.iter().any(|p|
            p.func == h.func && p.active_start == h.active_start && p.active_end == h.active_end))
            || retained.iter().any(|h| h.active_start <= removed.active_start
                && h.active_end >= removed.active_start)
            || pristine.iter().chain(current).any(|h|
                h.category == crate::data::CAT_ATTACK_FP && h.id == removed.id)
        {
            return None;
        }
        let mut previous = retained.iter().filter(|h|
            h.active_end.checked_add(1) == Some(removed.active_start));
        let phase = previous.next()?;
        if previous.next().is_some() { return None; }
        Some(Self::attack_clear_id_rule(motion, removed.id, phase.active_end, current))
    }

    // A genuinely new ID has no native lifetime to inherit. Keep it through
    // native clear_all calls inside its window and clear only its own slot at end+1.
    pub(super) fn added_attack_lifetime_rules(
        motion: u64,
        hit: &Hitbox,
        pristine: &[Hitbox],
        current: &[Hitbox],
    ) -> Vec<HitboxRuleWire> {
        if hit.category != 0
            || !matches!(hit.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
            || hit.id > 7 || hit.active_end < hit.active_start || hit.active_end >= 9999
            || pristine.iter().any(|other| other.category == 0 && other.id == hit.id)
            || current.iter().filter(|other| other.category == 0 && other.id == hit.id).count() != 1
        {
            return Vec::new();
        }
        vec![
            HitboxRuleWire {
                motion,
                category: CAT_ATTACK_LIFETIME,
                hitbox_id: Some(hit.id as u64),
                suppress: false,
                frame_start: Some(Self::script_to_motion_frame(hit.active_start) - 0.5),
                frame_end: Some(Self::script_to_motion_frame(hit.active_end) + 0.5),
                overrides: None,
                inject: None,
                func: None,
            },
            Self::attack_clear_id_rule(motion, hit.id, hit.active_end, current),
        ]
    }

    /// A rigid translation of a contiguous same-ID group is unambiguous when
    /// it is disjoint from its source and separated from untouched phases.
    /// Adjacent phases replace the same slot; only the last needs an ID clear.
    fn plan_retimed_attack_group(
        motion: u64, sources: &[&Hitbox], destinations: &[usize],
        pristine: &[Hitbox], current: &[Hitbox],
    ) -> Option<Vec<(usize, Vec<HitboxRuleWire>)>> {
        if sources.len() < 2 || sources.len() != destinations.len() {
            return None;
        }
        let first = sources[0];
        let last = *sources.last()?;
        let new_first = &current[destinations[0]];
        let new_last = &current[*destinations.last()?];
        let delta = i64::from(new_first.active_start) - i64::from(first.active_start);
        if delta == 0 || first.id > 7
            || !(new_last.active_end < first.active_start || new_first.active_start > last.active_end)
            || !sources.windows(2).all(|pair| pair[0].active_end.checked_add(1) == Some(pair[1].active_start))
            || !destinations.windows(2).all(|pair|
                current[pair[0]].active_end.checked_add(1) == Some(current[pair[1]].active_start))
        {
            return None;
        }
        for (&source, &index) in sources.iter().zip(destinations) {
            let edited = &current[index];
            if !matches!(source.func.as_str(), "ATTACK" | "ATTACK_IGNORE_THROW")
                || source.func != edited.func
                || source.active_end < source.active_start || source.active_end >= 9999
                || edited.active_end < edited.active_start || edited.active_end >= 9999
                || i64::from(edited.active_start) - i64::from(source.active_start) != delta
                || i64::from(edited.active_end) - i64::from(source.active_end) != delta
            {
                return None;
            }
        }
        let touches = |hit: &Hitbox, start: u32, end: u32| {
            hit.category == 0 && hit.id == first.id
                && hit.active_start <= end.saturating_add(1)
                && hit.active_end.saturating_add(1) >= start
        };
        if pristine.iter().any(|hit| {
            !sources.iter().any(|source| std::ptr::eq(*source, hit))
                && touches(hit, first.active_start, last.active_end)
        }) || current.iter().enumerate().any(|(index, hit)| {
            !destinations.contains(&index)
                && touches(hit, new_first.active_start, new_last.active_end)
        }) {
            return None;
        }
        Some(destinations.iter().enumerate().map(|(position, &index)| {
            let hit = &current[index];
            let mut rules = vec![HitboxRuleWire {
                motion,
                category: CAT_ATTACK_LIFETIME,
                hitbox_id: Some(hit.id as u64),
                suppress: false,
                frame_start: Some(Self::script_to_motion_frame(hit.active_start) - 0.5),
                frame_end: Some(Self::script_to_motion_frame(hit.active_end) + 0.5),
                overrides: None,
                inject: None,
                func: None,
            }];
            if position + 1 == destinations.len() {
                rules.push(Self::attack_clear_id_rule(motion, hit.id, hit.active_end, current));
            }
            (index, rules)
        }).collect())
    }

    /// When the start frame changes, the original spawn is suppressed and the
    /// edited hitbox injected. Allow a unique pair or a disjoint rigid group.
    pub(super) fn plan_retimed_attack_lifetimes(
        motion: u64,
        pristine: &[Hitbox],
        pristine_used: &[bool],
        current: &[Hitbox],
        current_used: &[bool],
        protect: &BTreeSet<(u32, u32)>,
    ) -> RetimedAttackPlan {
        let mut plan = RetimedAttackPlan {
            rules_by_index: vec![Vec::new(); current.len()],
            skipped_ids: BTreeSet::new(),
            error: None,
        };
        for (ci, edited) in current.iter().enumerate() {
            if current_used[ci] || edited.category != 0 {
                continue;
            }
            let sources: Vec<&Hitbox> = pristine
                .iter()
                .enumerate()
                .filter(|(i, original)| {
                    !pristine_used[*i] && original.category == 0 && original.id == edited.id
                })
                .map(|(_, original)| original)
                .collect();
            if sources.is_empty() {
                // A newly added hitbox has no original clear to preserve.
                continue;
            }
            let destinations: Vec<usize> = current
                .iter()
                .enumerate()
                .filter(|(i, other)| {
                    !current_used[*i] && other.category == 0 && other.id == edited.id
                })
                .map(|(i, _)| i)
                .collect();
            if sources.len() != 1 || destinations.len() != 1 {
                if destinations.first() != Some(&ci) {
                    continue; // the group is planned atomically at its first row
                }
                if let Some(group) = Self::plan_retimed_attack_group(
                    motion, &sources, &destinations, pristine, current,
                ) {
                    for (index, rules) in group {
                        plan.rules_by_index[index] = rules;
                    }
                } else {
                    plan.skipped_ids.insert(edited.id);
                    plan.error = Some("Cannot retime ATTACK: multiple unmatched hitboxes share this ID.");
                }
                continue;
            }
            // An ID clear on end+1 must not erase a neighbouring same-ID phase.
            // Nor may an earlier phase's clear erase the retimed spawn.
            let overlap = current.iter().any(|other| {
                !std::ptr::eq(other, edited)
                    && other.category == 0
                    && other.id == edited.id
                    && other.active_start <= edited.active_end.saturating_add(1)
                    && other.active_end.saturating_add(1) >= edited.active_start
            });
            let lifetime = if overlap {
                Err("Cannot retime ATTACK: overlaps another phase with the same ID.")
            } else if edited.id > 7
                || edited.active_end < edited.active_start
                || edited.active_end >= 9999
            {
                Err("Live ATTACK retiming requires ID 0-7 and a finite end frame.")
            } else {
                Self::attack_lifetime_with_clears(motion, sources[0], edited, current,
                    protect.contains(&(edited.id, edited.active_start)))
            };
            match lifetime {
                Ok(mut rules) => {
                    // A moved spawn needs its own clear even if its end is unchanged.
                    if rules.is_empty() {
                        rules.push(Self::attack_clear_id_rule(motion, edited.id, edited.active_end, current));
                    }
                    plan.rules_by_index[ci] = rules;
                }
                Err(error) => {
                    plan.skipped_ids.insert(edited.id);
                    plan.error = Some(error);
                }
            }
        }
        plan
    }

    // An earlier injection can cross a clear_all before the original even spawned.
    // Never protect a previous occupant of the slot before the new attack starts.
    pub(super) fn attack_protection_start(original: &Hitbox, edited: &Hitbox, protect_spawn: bool) -> Option<u32> {
        if protect_spawn {
            Some(edited.active_start)
        } else if edited.active_end > original.active_end {
            Some(edited.active_start.max(original.active_end.saturating_add(1)))
        } else {
            None
        }
    }

    /// Keep a box through its original clear_all, or clear it earlier, by ID.
    /// Reused IDs cannot overlap the scheduled clear: the game has only one slot per ID.
    pub(super) fn attack_lifetime_rules(
        motion: u64,
        original: &Hitbox,
        edited: &Hitbox,
        siblings: &[Hitbox],
    ) -> Result<Vec<HitboxRuleWire>, &'static str> {
        Self::attack_lifetime_with_clears(motion, original, edited, siblings, false)
    }

    pub(super) fn attack_lifetime_with_clears(
        motion: u64, original: &Hitbox, edited: &Hitbox, siblings: &[Hitbox], protect_spawn: bool,
    ) -> Result<Vec<HitboxRuleWire>, &'static str> {
        let protect_from = Self::attack_protection_start(original, edited, protect_spawn);
        if original.category != 0 || edited.category != 0
            || (protect_from.is_none() && original.active_end == edited.active_end)
        {
            return Ok(Vec::new());
        }
        if edited.id > 7 || edited.active_end < edited.active_start || edited.active_end >= 9999 {
            return Err("Live ATTACK duration requires ID 0–7 and a finite, valid end frame.");
        }
        if siblings.iter().any(|other| {
            other.category == 0
                && other.id == edited.id
                && other.active_start > edited.active_start
                && other.active_start <= edited.active_end.saturating_add(1)
        }) {
            return Err("Live ATTACK duration overlaps the next hitbox with the same ID.");
        }

        let mut rules = Vec::new();
        if let Some(first) = protect_from {
            let begin = (Self::script_to_motion_frame(first) - 0.5).max(0.0);
            let end = Self::script_to_motion_frame(edited.active_end) + 0.5;
            rules.push(HitboxRuleWire {
                motion,
                category: CAT_ATTACK_LIFETIME,
                hitbox_id: Some(edited.id as u64),
                suppress: false,
                frame_start: Some(begin),
                frame_end: Some(end),
                overrides: None,
                inject: None,
                func: None,
            });
        }
        // Even for an extension: an independent ID-scoped clear ends it at the requested frame.
        rules.push(Self::attack_clear_id_rule(motion, edited.id, edited.active_end, siblings));
        Ok(rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_at(id: u32, start: u32, end: u32) -> Hitbox {
        Hitbox {
            category: 0,
            id,
            active_start: start,
            active_end: end,
            ..Default::default()
        }
    }

    #[test]
    fn shortening_injects_only_an_id_scoped_clear() {
        let original = box_at(0, 3, 9);
        let edited = box_at(0, 3, 5);
        let rules = VisionaryApp::attack_lifetime_rules(123, &original, &edited, &[edited.clone()])
            .unwrap();
        assert_eq!(rules.len(), 1);
        let injection = rules[0].inject.as_ref().unwrap();
        assert_eq!(injection.command.as_deref(), Some("ATTACK_CLEAR_ID"));
        assert_eq!(injection.frame, VisionaryApp::script_to_motion_frame(6));
        assert_eq!(rules[0].hitbox_id, Some(0));
    }

    #[test]
    fn extension_preserves_id_through_original_clear_then_ends_it() {
        let original = box_at(0, 3, 5);
        let edited = box_at(0, 3, 12);
        let rules = VisionaryApp::attack_lifetime_rules(123, &original, &edited, &[edited.clone()])
            .unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules[0].inject.is_none());
        assert_eq!(rules[0].hitbox_id, Some(0));
        assert!(rules[0].frame_start.unwrap() <= VisionaryApp::script_to_motion_frame(6));
        assert!(rules[0].frame_end.unwrap() >= VisionaryApp::script_to_motion_frame(12));
        assert_eq!(rules[1].inject.as_ref().unwrap().frame,
            VisionaryApp::script_to_motion_frame(13));
    }

    #[test]
    fn reused_id_cannot_be_cleared_during_its_next_hit() {
        let original = box_at(0, 3, 5);
        let edited = box_at(0, 3, 12);
        let next = box_at(0, 10, 15);
        assert!(VisionaryApp::attack_lifetime_rules(123, &original, &edited, &[edited.clone(), next]).is_err());
    }

    #[test]
    fn unchanged_duration_adds_no_rules() {
        let hitbox = box_at(0, 3, 5);
        assert!(VisionaryApp::attack_lifetime_rules(123, &hitbox, &hitbox, &[hitbox.clone()])
            .unwrap().is_empty());
    }
    #[test]
    fn retimed_start_and_extended_end_keep_the_lifetime_rules() {
        let original = box_at(0, 10, 12);
        let edited = box_at(0, 14, 18);
        let plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &[original], &[false], &[edited], &[false], &BTreeSet::new(),
        );
        assert!(plan.skipped_ids.is_empty());
        assert!(plan.error.is_none());
        assert_eq!(plan.rules_by_index[0].len(), 2);
        assert!(plan.rules_by_index[0][0].inject.is_none());
        assert_eq!(
            plan.rules_by_index[0][1].inject.as_ref().unwrap().frame,
            VisionaryApp::script_to_motion_frame(19)
        );
    }

    #[test]
    fn retimed_start_with_same_end_gets_a_clear_rule() {
        let original = box_at(0, 10, 18);
        let edited = box_at(0, 13, 18);
        let plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &[original], &[false], &[edited], &[false], &BTreeSet::new(),
        );
        assert!(plan.skipped_ids.is_empty());
        assert_eq!(plan.rules_by_index[0].len(), 1);
        assert_eq!(
            plan.rules_by_index[0][0].inject.as_ref().unwrap().command.as_deref(),
            Some("ATTACK_CLEAR_ID")
        );
    }

    #[test]
    fn ambiguous_retimed_id_is_blocked_without_partial_rules() {
        let pristine = [box_at(0, 4, 6), box_at(0, 11, 13)];
        let edited = [box_at(0, 5, 7), box_at(0, 12, 14)];
        let plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &pristine, &[false, false], &edited, &[false, false], &BTreeSet::new(),
        );
        assert!(plan.skipped_ids.contains(&0));
        assert!(plan.rules_by_index.iter().all(Vec::is_empty));
        assert!(plan.error.is_some());
    }

    #[test]
    fn adjacent_same_id_group_retimes_without_an_intermediate_clear() {
        let pristine = [box_at(3, 6, 52), box_at(3, 60, 61), box_at(3, 62, 63)];
        let edited = [box_at(3, 6, 52), box_at(3, 65, 66), box_at(3, 67, 68)];
        let mut plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &pristine, &[true, false, false], &edited, &[true, false, false], &BTreeSet::new(),
        );
        assert!(plan.error.is_none());
        assert!(plan.skipped_ids.is_empty());
        assert!(plan.rules_by_index[0].is_empty());
        assert_eq!(plan.rules_by_index[1].len(), 1);
        assert!(plan.rules_by_index[1][0].inject.is_none());
        assert_eq!(plan.rules_by_index[2].len(), 2);
        let clear = &plan.rules_by_index[2][1];
        assert_eq!(clear.inject.as_ref().unwrap().frame, VisionaryApp::script_to_motion_frame(69));
        assert_eq!(clear.frame_end, None, "final clear must survive a skipped frame");
        assert!(plan.block_missing_retimed_donors(&edited, |hit| hit.active_start != 67));
        assert!(plan.skipped_ids.contains(&3));
        assert!(plan.rules_by_index.iter().all(Vec::is_empty));
    }

    #[test]
    fn non_rigid_adjacent_group_is_still_refused() {
        let pristine = [box_at(3, 60, 61), box_at(3, 62, 63)];
        let edited = [box_at(3, 65, 67), box_at(3, 68, 69)];
        let plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &pristine, &[false, false], &edited, &[false, false], &BTreeSet::new(),
        );
        assert!(plan.skipped_ids.contains(&3));
        assert!(plan.rules_by_index.iter().all(Vec::is_empty));
    }

    #[test]
    fn an_earlier_clear_keeps_its_expiration_when_id_is_reused() {
        let original = box_at(0, 3, 5);
        let edited = box_at(0, 3, 4);
        let next = box_at(0, 9, 12);
        let final_rules = VisionaryApp::attack_lifetime_rules(123, &original, &edited, &[edited.clone()]).unwrap();
        assert_eq!(final_rules[0].frame_end, None);
        let earlier_rules = VisionaryApp::attack_lifetime_rules(123, &original, &edited, &[edited.clone(), next]).unwrap();
        assert_eq!(earlier_rules[0].frame_end, Some(VisionaryApp::script_to_motion_frame(5) + 0.5));
    }

    #[test]
    fn retiming_into_next_same_id_phase_is_blocked() {
        let pristine = [box_at(0, 4, 6), box_at(0, 10, 12)];
        let edited = [box_at(0, 5, 10), box_at(0, 10, 12)];
        let plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &pristine, &[false, true], &edited, &[false, true], &BTreeSet::new(),
        );
        assert!(plan.skipped_ids.contains(&0));
        assert!(plan.rules_by_index.iter().all(Vec::is_empty));
    }


    #[test]
    fn missing_capture_keeps_original_attack_and_skips_its_injection() {
        let original = box_at(0, 7, 10);
        let edited = box_at(0, 5, 13);
        let mut plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &[original], &[false], &[edited.clone()], &[false], &BTreeSet::new(),
        );
        assert!(!plan.rules_by_index[0].is_empty());
        assert!(plan.block_missing_retimed_donors(&[edited], |_| false));
        assert!(plan.skipped_ids.contains(&0));
        assert!(plan.rules_by_index[0].is_empty());
    }

    #[test]
    fn available_capture_allows_both_sides_of_retime() {
        let original = box_at(0, 7, 10);
        let edited = box_at(0, 5, 13);
        let mut plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &[original], &[false], &[edited.clone()], &[false], &BTreeSet::new(),
        );
        assert!(!plan.block_missing_retimed_donors(&[edited], |_| true));
        assert!(!plan.skipped_ids.contains(&0));
        assert_eq!(plan.rules_by_index[0].len(), 2);
    }

    #[test]
    fn missing_capture_on_added_attack_does_not_block_deletions() {
        let added = box_at(1, 5, 13);
        let mut plan = VisionaryApp::plan_retimed_attack_lifetimes(
            123, &[], &[], &[added.clone()], &[false], &BTreeSet::new(),
        );
        assert!(!plan.block_missing_retimed_donors(&[added], |_| false));
        assert!(plan.skipped_ids.is_empty());
    }

    #[test]
    fn a_moved_attack_can_be_injected_without_live_capture() {
        let hitbox = box_at(0, 8, 12);
        let args = VisionaryApp::retimed_attack_args(&hitbox, &[])
            .expect("a normal ATTACK can supply its own modeled arguments");
        assert_eq!(args.len(), 36);
        assert_eq!(args[0], LuaArgWire::Int(0));
        assert!(matches!(args[2], LuaArgWire::Hash(_)));
        assert_eq!(args[3], LuaArgWire::Num(hitbox.damage));
        assert_eq!(args[21], LuaArgWire::Num(hitbox.hitbox_attr));
        assert!(matches!(args[32], LuaArgWire::Hash(_)));
    }

    #[test]
    fn unknown_attack_constants_are_not_guessed() {
        let mut hitbox = box_at(0, 8, 12);
        hitbox.situation_mask = "UNKNOWN_SITUATION_MASK".into();
        assert!(VisionaryApp::retimed_attack_args(&hitbox, &[]).is_none());
    }

    #[test]
    fn an_unhandled_attack_function_is_not_injected() {
        let mut hitbox = box_at(0, 8, 12);
        hitbox.func = "ATTACK_ABS".into();
        assert!(VisionaryApp::retimed_attack_args(&hitbox, &[]).is_none());
    }

    #[test]
    fn timeline_hitboxes_keep_their_rows_when_start_changes() {
        use super::super::{timeline_row_sort_key, TimelineCategory, TimelineRow, TimelineSelection};
        let row = |index, start| TimelineRow {
            category: TimelineCategory::Collisions,
            selection: TimelineSelection::Hitbox(index),
            label: format!("Attack #{index}"),
            start,
            end: start + 1,
            seek_frame: start,
            color: egui::Color32::WHITE,
        };
        let mut rows = vec![row(0, 20), row(1, 10)];
        rows.sort_by_key(timeline_row_sort_key);
        assert_eq!(rows[0].selection, TimelineSelection::Hitbox(0));
        rows[0].start = 2;
        rows[1].start = 30;
        rows.sort_by_key(timeline_row_sort_key);
        assert_eq!(rows[0].selection, TimelineSelection::Hitbox(0));
        assert_eq!(rows[1].selection, TimelineSelection::Hitbox(1));
    }

}
