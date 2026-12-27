//! ATTACK rows describe inclusive windows. Only the boundary tells us whether
//! the native Part should stay alive when the next window begins.
use super::VisionaryApp;
use crate::data::{HitTransition, Hitbox};
use crate::game_link::{HitboxRuleWire, InjectRuleWire, CAT_ATTACK_LIFETIME};
use std::collections::BTreeSet;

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
            if end_event(h, rows) == End::AfterSpawn && rows.iter().any(|other|
                attack(other) && other.id == id && other.active_start == h.active_end + 1)
            {
                return Err("A continuing Part cannot release and reuse the same slot for another Part.");
            }
            end = h.active_end;
        }
    }
    Ok(ids)
}

/// Only clear_all is hooked. Return the ordinary phases that need protection
/// from their start, including a spawn followed by clear_all in the same tick.
pub(super) fn check_source(
    rows: &[Hitbox], source: &crate::data::AcmdScript,
) -> Result<BTreeSet<(u32, u32)>, String> {
    use crate::data::ClearTarget;
    let ids = phase_ids(rows)?;
    let (native, clears) = source.attack_clear_timeline();
    let mut protect = BTreeSet::new();
    for clear in clears {
        let frame = clear.frame;
        for h in rows.iter().filter(|h| attack(h) && h.active_start <= frame) {
            let id = h.id;
            if matches!(clear.target, ClearTarget::Slot(slot) if slot != id) { continue; }
            let linked = ids.contains(&id);
            let handoff = linked && h.active_end.checked_add(1) == Some(frame)
                && end_event(h, rows) != End::Clear;
            if frame > h.active_end && !handoff { continue; }
            let retained = native.iter().enumerate().find(|(_, p)|
                attack(p) && p.id == id && p.active_start == h.active_start);
            if !linked && retained.is_some_and(|(index, p)| {
                let end = if p.active_end == u32::MAX { 9999 } else { p.active_end };
                end == h.active_end || (frame == h.active_start && index >= clear.before)
            }) {
                continue;
            }
            match clear.target {
                ClearTarget::All => {
                    if linked { continue; }
                    // Extensions already protect from native end + 1. Starting
                    // earlier without a clear could link unrelated slots in the NRO.
                    let original = retained.map(|(_, p)| p).or_else(|| {
                        let mut same = native.iter().filter(|p| attack(p) && p.id == id);
                        let only = same.next()?;
                        same.next().is_none().then_some(only)
                    });
                    if !original.is_some_and(|p| p.active_end < frame) {
                        protect.insert((id, h.active_start));
                    }
                }
                ClearTarget::Slot(_) => return Err(format!("ATTACK id {id}: native clear({id}) at F{frame} interrupts the edited phase.")),
                ClearTarget::UnknownSlot => return Err(format!("ATTACK id {id}: cannot identify the target of native clear at F{frame}.")),
            }
        }
    }
    Ok(protect)
}

impl VisionaryApp {
    pub(super) fn live_clear_protections(
        rows: &[Hitbox], body: &str,
    ) -> Result<BTreeSet<(u32, u32)>, String> {
        if !rows.iter().any(|h| h.transition.explicit()) && !(body.contains("AttackModule") && body.contains("clear")) {
            return Ok(BTreeSet::new());
        }
        check_source(rows, &crate::acmd::parse_acmd_script(body))
    }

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

pub(super) fn free_attack_id(rows: &[Hitbox]) -> Option<u32> {
    let used = |id| rows.iter().any(|h| matches!(h.category, 0 | crate::data::CAT_ATTACK_FP) && h.id == id);
    let next = rows.iter().filter(|h| matches!(h.category, 0 | crate::data::CAT_ATTACK_FP))
        .map(|h| h.id).max().map_or(0, |id| id.saturating_add(1));
    if next < 8 { Some(next) } else { (0..8).find(|&id| !used(id)) }
}

/// Duplicate the whole selected window, keeping each zone's geometry and ID.
/// Editing a copy lets us reject an overlap without leaving a partial split.
fn add_phase(rows: &mut Vec<Hitbox>, index: usize, frame: u32) -> Result<usize, &'static str> {
    let source = &rows[index];
    if !attack(source) || source.active_end >= 9999 || source.active_end < source.active_start {
        return Err("Set a finite ATTACK window before adding a phase.");
    }
    let split = frame > source.active_start && frame <= source.active_end;
    let start = if split { frame } else { source.active_end + 1 };
    let end = if split { source.active_end } else { start + source.active_end - source.active_start };
    let mut result = rows.clone();
    let mut selected = index;
    for (i, h) in rows.iter().enumerate() {
        if attack(h) && (h.part, h.active_start, h.active_end)
            == (source.part, source.active_start, source.active_end)
        {
            if i == index { selected = result.len(); }
            result[i].active_end = start - 1;
            result.push(Hitbox {
                active_start: start, active_end: end, transition: HitTransition::Continue,
                ..h.clone()
            });
        }
    }
    phase_ids(&result)?;
    *rows = result;
    Ok(selected)
}

impl VisionaryApp {
    pub(super) fn draw_hit_transitions(&mut self, ui: &mut egui::Ui) {
        use HitTransition::*;
        let Some(index) = self.selected_hitbox else { return };
        let Some(hit) = self.state.hitboxes.get(index).filter(|h| attack(h)) else { return };
        let (part, start) = (hit.part, hit.active_start);
        let adjacent = self.state.hitboxes.iter().any(|h| attack(h) && h.part == part
            && h.active_end.checked_add(1) == Some(start));
        let automatic = match hit.transition {
            Legacy if adjacent => "Project default",
            Automatic if adjacent => "Automatic (continuous)",
            _ => "Automatic",
        };
        let mut choice = hit.transition;
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Collision");
            egui::ComboBox::from_id_salt("attack_transition")
                .selected_text(match choice {
                    Continue => "Continue previous hit",
                    NewHit => "New hit",
                    _ => automatic,
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut choice, Legacy, "Automatic")
                        .on_hover_text("Use the original move or the project's default behavior.");
                    ui.selectable_value(&mut choice, Continue, "Continue previous hit")
                        .on_hover_text("Keep the previous phase active until replacement. Set Rehit to 0 for one hit per target.");
                    ui.selectable_value(&mut choice, NewHit, "New hit")
                        .on_hover_text("End the previous strike first so it can hit the same target again.");
                });
            add = ui.button("Add Phase")
                .on_hover_text("Split at the playhead inside this window, or append a copy. Includes all zones with the same Part and frames.")
                .clicked();
        });
        if choice != hit.transition {
            for row in self.state.hitboxes.iter_mut().filter(|h| attack(h)
                && h.part == part && h.active_start == start)
            {
                row.transition = if choice == Legacy {
                    self.state.hitboxes_pristine.iter().find(|p| attack(p)
                        && p.id == row.id && p.part == part && p.active_start == start)
                        .map_or(Legacy, |p| p.transition)
                } else { choice };
            }
        }
        if add {
            match add_phase(&mut self.state.hitboxes, index, self.state.current_frame) {
                Ok(new) => self.selected_hitbox = Some(new),
                Err(message) => self.state.status = message.into(),
            }
        }
        if let Err(message) = phase_ids(&self.state.hitboxes) {
            ui.colored_label(ui.visuals().error_fg_color, message);
        } else if adjacent && choice == Legacy {
            ui.small("Adjacent windows can hit twice. Choose Continue previous hit for one strike.");
        } else if choice == Continue && self.state.hitboxes.iter().any(|h| attack(h)
            && h.part == part && h.ground_or_air != 0)
        {
            ui.small("Rehit is enabled in this Part. The same target may be hit again.");
        }
    }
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
    fn split_all_zones_and_reject_a_partial_or_overlapping_transition() {
        use HitTransition::*;
        let mut rows = vec![row(0, 3, 7, Legacy), row(1, 3, 7, Legacy)];
        rows[1].angle = 270;
        assert_eq!(add_phase(&mut rows, 1, 6), Ok(3));
        assert_eq!(rows[0].active_end, 5);
        assert_eq!(rows[3].active_start, 6);
        assert_eq!(rows[3].angle, 270);
        assert_eq!(rows[2].transition, Continue);
        let before = rows.clone();
        assert!(add_phase(&mut rows, 0, 1).is_err());
        assert_eq!(rows, before);
        rows[3].transition = NewHit;
        assert!(phase_ids(&rows).is_err());
        rows[2].transition = NewHit;
        assert!(phase_ids(&rows).is_ok());
        rows.push(row(2, 4, 8, Legacy));
        assert!(phase_ids(&rows).is_err());
    }

    #[test]
    fn slot_allocator_reuses_a_gap_and_never_issues_id_eight() {
        let mut rows: Vec<_> = (0..8).map(|id| row(id, 3, 5, HitTransition::Legacy)).collect();
        rows[7].category = crate::data::CAT_ATTACK_FP;
        assert_eq!(free_attack_id(&rows), None);
        rows.remove(2);
        assert_eq!(free_attack_id(&rows), Some(2));
    }

    #[test]
    fn two_zones_keep_their_slot_across_the_original_clear() {
        use HitTransition::*;
        let native = [row(0, 4, 7, Legacy), row(1, 4, 7, Legacy)];
        let mut rows = vec![row(0, 4, 6, Legacy), row(1, 4, 6, Legacy),
                            row(0, 7, 8, Continue), row(1, 7, 8, Continue)];
        rows[2].ground_or_air = 4;
        let (rules, missing, err, refused) = VisionaryApp::collision_rules_for(123, &native, &rows, &[]);
        assert!(!missing && !refused && err.is_none());
        let injections: Vec<_> = rules.iter().filter_map(|r| r.inject.as_ref()).collect();
        assert_eq!(injections.len(), 4);
        for id in 0..2 {
            let spawn = injections[id];
            assert_eq!(spawn.frame, 6.0);
            assert_eq!(spawn.command.as_deref(), Some("ATTACK_PHASE"));
            assert_eq!(spawn.args[0], crate::game_link::LuaArgWire::Int(id as i64));
            assert_eq!(spawn.args[22], crate::game_link::LuaArgWire::Int(if id == 0 { 4 } else { 0 }));
            assert!(rules.iter().any(|r| r.hitbox_id == Some(id as u64)
                && r.category == CAT_ATTACK_LIFETIME && r.frame_start.is_some_and(|s| s <= 7.0)
                && r.frame_end.is_some_and(|e| e >= 7.0)));
            assert_eq!(injections[2 + id].frame, 8.0);
        }
        rows[2].active_start += 1;
        let (rules, _, err, _) = VisionaryApp::collision_rules_for(123, &native, &rows, &[]);
        assert!(rules.is_empty() && err.is_some());
    }

    #[test]
    fn unhooked_individual_clear_cannot_silently_break_a_continuation() {
        use HitTransition::*;
        let rows = [row(0, 3, 5, Legacy), row(0, 6, 8, Continue)];
        let source = |event| AcmdScript { stmts: vec![
            AcmdStmt::Frame(6.0), AcmdStmt::Excute(vec![event]),
        ] };
        assert!(check_source(&rows, &source(ExcuteStmt::Clear(0))).is_err());
        assert!(check_source(&rows, &source(ExcuteStmt::Clear(1))).is_ok());
        assert!(check_source(&rows, &source(ExcuteStmt::ClearAll)).is_ok());
    }

    #[test]
    fn old_projects_ignore_inferred_metadata_until_the_user_chooses_a_transition() {
        use HitTransition::*;
        let native = [row(0, 3, 5, Legacy), row(0, 6, 8, Automatic)];
        let mut saved = native.clone();
        saved[1].transition = Legacy;
        let (rules, missing, err, refused) = VisionaryApp::collision_rules_for(123, &native, &saved, &[]);
        assert!(rules.is_empty() && !missing && !refused && err.is_none());
        saved[1].transition = NewHit;
        let (rules, _, err, _) = VisionaryApp::collision_rules_for(123, &native, &saved, &[]);
        assert!(err.is_none());
        assert!(rules.iter().any(|r| r.suppress && r.hitbox_id == Some(0)));
        assert_eq!(crate::game_link::test_attack_rule(&rules, 123, 0, 5.0, &[], "ATTACK", true, 0, 0), None);
        let commands: Vec<_> = rules.iter().filter_map(|r| r.inject.as_ref())
            .map(|inj| inj.command.as_deref().unwrap()).collect();
        assert_eq!(commands, ["ATTACK_CLEAR_ID", "ATTACK_NEW", "ATTACK_CLEAR_ID"]);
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
