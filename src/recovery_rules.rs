//! Saved recovery settings, tied to the same resolved Roster identity as cancels.
use crate::cancel_rules::CancelBinding;
use crate::recovery_policy::{self, Freefall, RuleWire, Source, Trigger};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryEdit {
    pub binding: CancelBinding,
    pub source: Source,
    pub freefall: Freefall,
    pub trigger: Trigger,
    pub lock_reuse: bool,
}

impl RecoveryEdit {
    pub fn wire(&self) -> Option<RuleWire> {
        if crate::app::fighter_kind_id(&self.binding.scope.fighter) != Some(self.source.owner().0)
            || (self.lock_reuse && self.source.reuse_slot().is_none()) {
            return None;
        }
        if let Source::Observed(observed) = self.source {
            if !observed.valid() || self.lock_reuse {
                return None;
            }
        }
        if matches!(self.source, Source::Reuse(_)) != (self.trigger == Trigger::ReuseOnAir) {
            return None;
        }
        let reuse = if self.lock_reuse { self.source.reuse_slot() } else { None };
        let wire = self.source.wire(self.binding.scope.slots.clone(), self.freefall, self.trigger, reuse);
        wire.valid().then_some(wire)
    }
}

/// Keep only settings whose exact saved logical owner still resolves. Never widen
/// a stale binding to the base fighter, and fail closed on overlapping claims.
pub fn resolved_wires(
    edits: &[RecoveryEdit],
    mut resolve: impl FnMut(&CancelBinding) -> Option<CancelBinding>,
) -> Vec<RuleWire> {
    let mut wires: Vec<_> = edits.iter().filter_map(|edit| {
        if resolve(&edit.binding).as_ref() != Some(&edit.binding) { return None; }
        edit.wire()
    }).collect();
    wires.sort_by(|a, b| (a.fighter_kind, a.status, &a.costume_slots)
        .cmp(&(b.fighter_kind, b.status, &b.costume_slots)));
    if !recovery_policy::valid_snapshot(&wires) { wires.clear(); }
    wires
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::{edit_scope::EditScope, RosterKey};

    fn edit() -> RecoveryEdit {
        RecoveryEdit {
            binding: CancelBinding {
                scope: EditScope { key: RosterKey::fighter("mario"), fighter: "mario".into(), slots: vec![0, 1] },
                authored_name_id: None,
            },
            source: Source::MarioNeutral, freefall: Freefall::AddLimited(20),
            trigger: Trigger::AtFrame(40), lock_reuse: false,
        }
    }

    #[test]
    fn discovered_settings_and_early_add_survive_reload() {
        use crate::recovery_policy::{Fall, ObservedSource};
        let mut edit = edit();
        edit.source = Source::Observed(ObservedSource {
            fighter_kind: 0, status: 0x36, motion: 0x123456789, expected: Fall::Normal,
        });
        edit.trigger = Trigger::NaturalEnd;
        assert!(edit.wire().is_some());
        let json = serde_json::to_string(&edit).unwrap();
        let restored: RecoveryEdit = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, edit);
        assert!(resolved_wires(&[restored], |binding| Some(binding.clone())).len() == 1);
        edit.trigger = Trigger::AtFrame(10);
        let wire = edit.wire().unwrap();
        assert!(wire.requires_observed_early());
        let json = serde_json::to_string(&edit).unwrap();
        assert_eq!(serde_json::from_str::<RecoveryEdit>(&json).unwrap().wire(), Some(wire));
        edit.lock_reuse = true;
        assert!(edit.wire().is_none());
        edit.lock_reuse = false;
        edit.trigger = Trigger::NaturalEnd;
        edit.binding.scope.fighter = "wolf".into();
        assert!(edit.wire().is_none());
    }

    #[test]
    fn manual_settings_survive_reload_without_a_guessed_status() {
        use crate::recovery_policy::ManualSource;
        let mut edit = edit();
        edit.source = Source::Manual(ManualSource { fighter_kind: 0, motion: 0xed8a31e01 });
        edit.freefall = Freefall::AddLimited(20);
        edit.trigger = Trigger::ManualTicks(4);
        let wire = edit.wire().unwrap();
        let json = serde_json::to_string(&edit).unwrap();
        assert_eq!(serde_json::from_str::<RecoveryEdit>(&json).unwrap().wire(), Some(wire));
        edit.lock_reuse = true;
        assert!(edit.wire().is_none());
    }

    #[test]
    fn forced_descent_settings_survive_reload_with_exact_owner() {
        let mut edit = edit();
        edit.binding.scope.key = RosterKey::fighter("kirby");
        edit.binding.scope.fighter = "kirby".into();
        edit.source = Source::KirbyUpDescent;
        edit.freefall = Freefall::Limit(20);
        edit.trigger = Trigger::ForcedDescent;
        let wire = edit.wire().unwrap();
        let json = serde_json::to_string(&edit).unwrap();
        assert_eq!(serde_json::from_str::<RecoveryEdit>(&json).unwrap().wire(), Some(wire));
        edit.binding.scope.fighter = "mario".into();
        assert!(edit.wire().is_none());
    }

    #[test]
    fn independent_reuse_survives_reload() {
        use crate::recovery_policy::{ReuseSource, Special};
        let mut edit = edit();
        edit.source = Source::Reuse(ReuseSource { fighter_kind: 0, motion: 0xed8a31e01, target: Special::Up });
        edit.freefall = Freefall::Native;
        edit.trigger = Trigger::ReuseOnAir;
        edit.lock_reuse = true;
        let wire = edit.wire().unwrap();
        let json = serde_json::to_string(&edit).unwrap();
        assert_eq!(serde_json::from_str::<RecoveryEdit>(&json).unwrap().wire(), Some(wire));
        assert!(resolved_wires(&[edit.clone()], |_| None).is_empty());
        edit.lock_reuse = false;
        assert!(edit.wire().is_none());
    }

    #[test]
    fn recovery_scope_and_persistence() {
        let edit = edit();
        let mut project = crate::mod_project::ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().recovery_rules.push(edit.clone());
        assert!(!project.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let restored: crate::mod_project::ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.fighters["mario"].recovery_rules, vec![edit.clone()]);
        assert!(serde_json::from_str::<crate::mod_project::FighterMod>("{}").unwrap().recovery_rules.is_empty());
        let rules = [edit.clone()];
        assert_eq!(resolved_wires(&rules, |binding| Some(binding.clone())).len(), 1);
        assert!(resolved_wires(&rules, |_| None).is_empty());
        assert!(resolved_wires(&rules, |binding| {
            let mut other = binding.clone(); other.scope.slots = vec![8]; Some(other)
        }).is_empty());
        assert!(resolved_wires(&[edit.clone(), edit], |binding| Some(binding.clone())).is_empty());
    }
}
