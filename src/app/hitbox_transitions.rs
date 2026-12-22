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
