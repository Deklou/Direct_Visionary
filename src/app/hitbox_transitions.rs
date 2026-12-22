//! ATTACK rows describe inclusive windows. Only the boundary tells us whether
//! the native Part should stay alive when the next window begins.
use crate::data::{HitTransition, Hitbox};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum End {
    Clear,
    Replace,
    AfterSpawn,
}

fn attack(h: &Hitbox) -> bool {
    h.category == 0 && h.func == "ATTACK"
}

pub(super) fn end_event(old: &Hitbox, rows: &[Hitbox]) -> End {
    if !attack(old) {
        return End::Clear;
    }
    let mut end = End::Clear;
    for next in rows.iter().filter(|h| attack(h) && h.part == old.part
        && old.active_end.checked_add(1) == Some(h.active_start))
    {
        if matches!(next.transition, HitTransition::Continue | HitTransition::Automatic) {
            if next.id == old.id {
                return End::Replace;
            }
            end = End::AfterSpawn;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{AcmdScript, AcmdStmt, ExcuteStmt};
    use crate::app::rebuild_script_from_hitboxes;

    fn row(id: u32, start: u32, end: u32, transition: HitTransition) -> Hitbox {
        Hitbox { id, active_start: start, active_end: end, transition, ..Default::default() }
    }

    fn events(rows: &[Hitbox]) -> Vec<String> {
        let script = rebuild_script_from_hitboxes(&AcmdScript::default(), rows);
        script.stmts.iter().flat_map(|stmt| match stmt {
            AcmdStmt::Excute(body) => body.iter().map(|event| match event {
                ExcuteStmt::Clear(id) => format!("clear{id}"),
                ExcuteStmt::Attack(hit) => format!("hit{}", hit.id),
                _ => panic!("unexpected command"),
            }).collect::<Vec<_>>(),
            _ => Vec::new(),
        }).collect()
    }

    #[test]
    fn contiguous_windows_can_describe_two_different_strikes() {
        use HitTransition::*;
        let mut rows = [row(0, 3, 5, Legacy), row(1, 3, 5, Legacy),
                        row(0, 6, 8, Continue), row(1, 6, 8, Continue)];
        let continuous = ["hit0","hit1","hit0","hit1","clear0","clear1"];
        let independent = ["hit0","hit1","clear0","clear1","hit0","hit1","clear0","clear1"];
        assert_eq!(events(&rows), continuous);
        let source = rebuild_script_from_hitboxes(&AcmdScript::default(), &rows);
        assert_eq!(events(&source.editor_hitboxes()), continuous);
        for mode in [NewHit, Legacy] {
            rows[2].transition = mode;
            rows[3].transition = mode;
            assert_eq!(events(&rows), independent);
            let source = rebuild_script_from_hitboxes(&AcmdScript::default(), &rows);
            assert_eq!(events(&source.editor_hitboxes()), independent);
        }
    }

    #[test]
    fn changing_ids_keeps_the_part_alive_only_across_an_adjacent_boundary() {
        use HitTransition::*;
        let mut rows = [row(3, 5, 6, Legacy), row(1, 7, 9, Continue)];
        assert_eq!(events(&rows), ["hit3","hit1","clear3","clear1"]);
        rows[1].part = 1;
        assert_eq!(end_event(&rows[0], &rows), End::Clear);
        rows[1].part = 0;
        rows[1].active_start = 8;
        assert_eq!(end_event(&rows[0], &rows), End::Clear);
    }

    #[test]
    fn legacy_rows_and_explicit_choices_round_trip() {
        for mode in [HitTransition::Legacy, HitTransition::Automatic, HitTransition::Continue, HitTransition::NewHit] {
            let hit = row(0, 6, 8, mode);
            let json = serde_json::to_value(&hit).unwrap();
            assert_eq!(json.get("transition").is_none(), mode == HitTransition::Legacy);
            assert_eq!(serde_json::from_value::<Hitbox>(json).unwrap(), hit);
        }
    }
}

use super::VisionaryApp;
use crate::game_link::{HitboxRuleWire, CAT_ATTACK_LIFETIME, InjectRuleWire};
use std::collections::BTreeSet;

pub(super) fn phase_ids(rows: &[Hitbox]) -> Result<BTreeSet<u32>, &'static str> {
    let mut ids = BTreeSet::new();
    for hit in rows.iter().filter(|h| h.transition.explicit()) {
        if !attack(hit) {
            return Err("Phase choices require ordinary ATTACK hitboxes.");
        }
        let start = hit.active_start;
        let mut previous = false;
        for other in rows.iter().filter(|h| h.category == 0 && h.part == hit.part) {
            if other.active_start == start && other.transition != hit.transition {
                return Err("Choose one collision behavior for all zones starting in this Part.");
            }
            if other.active_start < start && other.active_end >= start
                && hit.transition == HitTransition::NewHit
            {
                return Err("New hit requires every previous zone in this Part to end first.");
            }
            if other.active_end.checked_add(1) == Some(start) {
                ids.insert(other.id);
                previous = true;
            }
        }
        if !previous && hit.transition == HitTransition::Continue {
            return Err("Continue previous hit requires adjacent phases in the same Part.");
        }
        ids.insert(hit.id);
    }
    for &id in &ids {
        let mut end = 0;
        let mut group: Vec<_> = rows.iter().filter(|h| h.id == id &&
            matches!(h.category, 0 | crate::data::CAT_ATTACK_FP)).collect();
        group.sort_by_key(|h| h.active_start);
        for h in group {
            if !attack(h) || id > 7 || h.active_start <= end || h.active_start > h.active_end
                || h.active_end >= 9999 || h.ground_or_air < 0
            {
                return Err("Phases need a free ATTACK slot (0–7), finite non-overlapping frames and a non-negative Rehit.");
            }
            end = h.active_end;
        }
    }
    Ok(ids)
}

impl VisionaryApp {
    /// Claim linked slots together before the ordinary retiming planner processes the rest.
    /// Keep native spawns where possible, including their original unmodeled arguments.
    pub(super) fn plan_attack_phases(
        motion: u64, pristine: &[Hitbox], current: &[Hitbox],
        pri_used: &mut [bool], cur_used: &mut [bool],
    ) -> Result<Vec<HitboxRuleWire>, &'static str> {
        let ids = phase_ids(current)?;
        if ids.is_empty() { return Ok(Vec::new()); }
        let mut rules = Vec::new();
        let mut events = Vec::new();
        let claimed = |h: &Hitbox| ids.contains(&h.id)
            && matches!(h.category, 0 | crate::data::CAT_ATTACK_FP);
        for (i,p) in pristine.iter().enumerate().filter(|(_,p)| claimed(p)) {
            if !attack(p) || pristine.iter().filter(|h| claimed(h) && h.id == p.id
                && h.active_start == p.active_start).count() != 1
            {
                return Err("The native ATTACK slot cannot be identified uniquely.");
            }
            pri_used[i] = true;
            let retained = current.iter().enumerate().find(|(_,h)| claimed(h) && h.id == p.id
                && h.active_start == p.active_start && h.transition != HitTransition::NewHit);
            if let Some((j,h)) = retained {
                cur_used[j] = true;
                let overrides = Self::scoped_attack_overrides(h,p,pristine,current);
                let mut original = p.clone();
                original.active_end = h.active_end;
                original.transition = h.transition;
                if original != *h {
                    let (frame_start,frame_end) = Self::rule_frame_window(p.active_start);
                    rules.push(HitboxRuleWire {
                        motion, category: 0, hitbox_id: Some(h.id.into()), suppress: false,
                        frame_start, frame_end, overrides: Some(overrides), inject: None,
                        func: Some("ATTACK".into()),
                    });
                }
            } else {
                rules.push(Self::collision_suppression_rule(motion, p, pristine));
            }
        }
        for (j,h) in current.iter().enumerate().filter(|(_,h)| claimed(h)) {
            let frame = Self::script_to_motion_frame(h.active_start);
            if !cur_used[j] {
                let args = Self::attack_args_from_hitbox(h)
                    .ok_or("Cannot encode every argument of this ATTACK phase.")?;
                let linked = matches!(h.transition, HitTransition::Continue | HitTransition::Automatic);
                let command = if linked { "ATTACK_PHASE" } else { "ATTACK_NEW" };
                events.push((h.active_start, if linked { 1 } else { 3 }, HitboxRuleWire {
                    motion, category: 0, hitbox_id: None, suppress: false,
                    frame_start: None, frame_end: None, overrides: None, func: None,
                    inject: Some(InjectRuleWire { frame, args, command: Some(command.into()) }),
                }));
            }
            cur_used[j] = true;
            let end = end_event(h, current);
            // The vanilla clear_all can coincide with a handoff, even before inject_tick.
            let protect_until = h.active_end + u32::from(end != End::Clear);
            rules.push(HitboxRuleWire {
                motion, category: CAT_ATTACK_LIFETIME, hitbox_id: Some(h.id.into()),
                suppress: false, frame_start: Some((frame - 0.5).max(0.0)),
                frame_end: Some(Self::script_to_motion_frame(protect_until) + 0.5),
                overrides: None, inject: None, func: None,
            });
            if end != End::Replace {
                let mut clear = Self::attack_clear_id_rule(motion, h.id, h.active_end, current);
                // All events for these IDs are replayed in order even when a tick skips a frame.
                clear.frame_end = None;
                events.push((h.active_end + 1, 2, clear));
            }
        }
        events.sort_by_key(|(frame, order, _)| (*frame, *order));
        rules.extend(events.into_iter().map(|(_,_,rule)| rule));
        Ok(rules)
    }
}
