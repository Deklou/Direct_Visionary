//! Self-damage edits are live rules, not synthetic vanilla ACMD source.
use serde::{Deserialize, Serialize};
use crate::{cancel_rules::CancelBinding, game_link::*};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Acmd { frame: u32, original: f32 },
    Native { status: i32, parent: u64, child: u64, integer: bool },
    Added { id: u64, frame: u32, interval: u32, count: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub binding: CancelBinding,
    pub motion: u64,
    pub source: Source,
    pub amount: f32,
}

impl Edit {
    pub fn wire(&self, kind: i32) -> Option<HitboxRuleWire> {
        if self.motion == 0 || self.motion > 0xffffffffff || self.binding.scope.slots.is_empty() {return None;}
        let mut rule = HitboxRuleWire {
            motion: self.motion, category: CAT_SELF_DAMAGE_ACMD, hitbox_id: None,
            suppress:false, frame_start:None,frame_end:None,overrides:None,inject:None,func:None,
        };
        match self.source {
            Source::Acmd {frame,original} => {
                if !valid_amount(self.amount) || !original.is_finite() || !(1..=10000).contains(&frame) {return None;}
                let f=crate::data::script_to_motion_frame(frame);
                rule.frame_start=Some(f-0.5); rule.frame_end=Some(f+0.4999);
                rule.hitbox_id=Some(numeric_point_key("FT_ADD_DAMAGE",&[original]));
                rule.overrides=Some(HbOverridesWire{damage:Some(self.amount),..Default::default()});
            }
            Source::Native{status,parent,child,integer} => {
                let spec=crate::self_damage_catalog::PARAMS.iter().find(|p| p.kind==kind && p.status==status && p.motion==self.motion && p.parent==parent && p.child==child && p.integer==integer)?;
                if !spec.valid(self.amount) {return None;}
                rule.category=CAT_SELF_DAMAGE_PARAM;
                rule.hitbox_id=Some(integer_point_key("SELF_DAMAGE_PARAM",&[status as i64,parent as i64,child as i64,integer as i64]));
                rule.overrides=Some(HbOverridesWire{damage:Some(self.amount),..Default::default()});
            }
            Source::Added{id,frame,interval,count} => {
                if id==0 || !valid_amount(self.amount) || !valid_schedule(frame,interval,count) {return None;}
                rule.category=CAT_SELF_DAMAGE_ADD;
                rule.hitbox_id=Some(id);
                rule.inject=Some(InjectRuleWire{
                    frame:crate::data::script_to_motion_frame(frame),
                    args:vec![LuaArgWire::Num(self.amount),LuaArgWire::Int(interval as i64),LuaArgWire::Int(count as i64)],
                    command:Some("SELF_DAMAGE_ADD".into()),
                });
            }
        }
        Some(rule)
    }
}
pub fn valid_amount(value:f32)->bool {value.is_finite() && (0.0..=50.0).contains(&value)}
pub fn valid_schedule(frame:u32,interval:u32,count:u32)->bool {
    (2..=10000).contains(&frame) && (1..=600).contains(&interval) && (1..=32).contains(&count)
        && frame.saturating_add(interval.saturating_mul(count-1)) <= 10000
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn schedule_is_bounded() {
        assert!(valid_schedule(13,1,1));
        assert!(valid_schedule(13,30,3));
        assert!(!valid_schedule(1,1,1));
        assert!(!valid_schedule(13,0,3));
        assert!(!valid_schedule(9999,30,3));
    }
    #[test] fn native_catalog_has_unique_typed_keys() {
        let mut keys=std::collections::HashSet::new();
        for p in crate::self_damage_catalog::PARAMS {
            assert!(keys.insert((p.kind,p.motion,p.status,p.parent,p.child,p.integer)));
            assert!(p.valid(p.vanilla));
        }
    }
}
