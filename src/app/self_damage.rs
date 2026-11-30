use super::{VisionaryApp, TimelineRow, TimelineCategory};
use crate::{self_damage::{Edit,Source,valid_schedule}, self_damage_catalog::PARAMS};
use crate::game_link::HitboxRuleWire;
use egui::{Color32, Ui};

impl VisionaryApp {
    pub(super) fn self_damage_context(&self)->Option<(crate::cancel_rules::CancelBinding,i32,u64)> {
        let binding=self.active_acmd_binding.as_ref()?;
        let kind=self.current_fighter_kind()?;
        let motion=self.current_motion_hash()?;
        if !self.verified_acmd_binding(binding) || !binding.scope.slots.contains(&self.selected_costume_slot) {return None;}
        Some((binding.clone(),kind,motion))
    }

    pub(super) fn self_damage_rows(&self)->Vec<(Source,f32)> {
        let Some((binding,kind,motion))=self.self_damage_context() else{return Vec::new();};
        let mut rows=Vec::new();
        // Captured original calls are the runtime donor, never values from another costume.
        for line in self.captures_for_selected_fighter(motion) {
            if line.func!="FT_ADD_DAMAGE" || line.args.len()!=1 {continue;}
            let Some(original)=line.args[0].as_f32().filter(|v|v.is_finite()) else{continue;};
            let source=Source::Acmd{frame:Self::motion_to_script_frame(line.frame),original};
            if !rows.iter().any(|(s,_)|s==&source) {rows.push((source,original));}
        }
        if rows.is_empty() {
            for (frame, original) in self.state.script.self_damage_source_points() {
                let source=Source::Acmd{frame,original};
                if !rows.iter().any(|(s,_)|s==&source){rows.push((source,original));}
            }
        }
        for p in PARAMS.iter().filter(|p|p.kind==kind && p.motion==motion) {
            rows.push((Source::Native{status:p.status,parent:p.parent,child:p.child,integer:p.integer},p.vanilla));
        }
        for edit in self.self_damage_edits.iter().filter(|e|e.binding==binding && e.motion==motion) {
            if let Some((_,value))=rows.iter_mut().find(|(s,_)|s==&edit.source){*value=edit.amount;}
            else if edit.wire(kind).is_some(){rows.push((edit.source.clone(),edit.amount));}
        }
        rows.sort_by_key(|(source,_)|match source{Source::Acmd{frame,..}|Source::Added{frame,..}=>*frame,Source::Native{..}=>u32::MAX});
        rows
    }

    pub(super) fn self_damage_timeline_rows(&self, rows:&mut Vec<TimelineRow>) {
        for (site,(source,amount)) in self.self_damage_rows().into_iter().enumerate() {
            let color=Color32::from_rgb(196,125,225);
            match source {
                Source::Acmd{frame,..}=>Self::command_row(rows,"self_damage",site,frame,format!("Self Damage {amount:.2}%"),TimelineCategory::SelfDamage,color),
                Source::Added{frame,interval,count,..}=>for n in 0..count.min(32) {
                    Self::command_row(rows,"self_damage",site,frame.saturating_add(n*interval),format!("Self Damage +{amount:.2}%"),TimelineCategory::SelfDamage,color);
                },
                Source::Native{..}=>{}, // Status-driven parameters do not have a fixed timeline point.
            }
        }
    }

    pub(super) fn self_damage_extent(&self)->u32 {
        self.self_damage_rows().iter().map(|(s,_)|match s {
            Source::Acmd{frame,..}=>*frame,
            Source::Added{frame,interval,count,..}=>frame.saturating_add(interval.saturating_mul(count.saturating_sub(1))),
            Source::Native{..}=>0,
        }).max().unwrap_or(0)
    }

    fn set_self_damage(&mut self,old:&Source,new:Option<(Source,f32)>) {
        let Some((binding,kind,motion))=self.self_damage_context() else{return;};
        let edit=new.map(|(source,amount)|Edit{binding:binding.clone(),motion,source,amount});
        if edit.as_ref().is_some_and(|e|e.wire(kind).is_none()){
            self.state.status="Invalid self damage value or schedule.".into();return;
        }
        self.self_damage_edits.retain(|e|!(e.binding==binding && e.motion==motion && &e.source==old));
        if let Some(edit)=edit{self.self_damage_edits.push(edit);}
        self.send_live_hitbox_rules();
        self.state.status="Self Damage live rules updated — replay the move to test.".into();
    }

    pub(super) fn self_damage_wire_rules(&self)->Vec<(i32,&[u8],HitboxRuleWire)> {
        let mut out=Vec::new();
        for edit in &self.self_damage_edits {
            let binding=&edit.binding;
            if !self.verified_acmd_binding(binding) || binding.scope.slots.is_empty(){continue;}
            if self.self_damage_edits.iter().any(|other| other.binding!=*binding
                && other.binding.scope.fighter.eq_ignore_ascii_case(&binding.scope.fighter)
                && other.binding.scope.slots.iter().any(|s|binding.scope.slots.contains(s))){continue;}
            if self.self_damage_edits.iter().filter(|other|other.binding==*binding && other.motion==edit.motion
                && match (&other.source,&edit.source) {
                    (Source::Added{id:a,..},Source::Added{id:b,..})=>a==b,
                    (a,b)=>a==b,
                }).count()!=1{continue;}
            let Some(kind)=super::fighter_kind_id(&binding.scope.fighter) else{continue;};
            if let Some(rule)=edit.wire(kind){out.push((kind,binding.scope.slots.as_slice(),rule));}
        }
        out
    }

    pub(super) fn draw_self_damage(&mut self,ui:&mut Ui) {
        let Some((binding,kind,motion))=self.self_damage_context() else{ui.weak("Select a verified character and move.");return;};
        ui.heading("Self Damage");
        ui.label(format!("Target: {} — {}",binding.scope.key,binding.scope.slots.iter().map(|s|format!("c{s:02}")).collect::<Vec<_>>().join(", ")));
        ui.weak("Live editing. ACMD points come from the source or a live capture; replay the move to verify. Identical calls on one frame share one rule. Native values are vanilla references; reset restores the actual game value.");
        let rows=self.self_damage_rows();
        let mut change=None;
        for (site,(source,amount)) in rows.into_iter().enumerate() {
            ui.push_id(site,|ui|{
                ui.group(|ui|{
                    let mut value=amount;
                    let mut next=source.clone();
                    let mut changed=false;
                    match &mut next {
                        Source::Acmd{frame,original}=>{
                            ui.label(format!("ACMD · frame {frame} · original {original}%"));
                            changed|=ui.add(egui::DragValue::new(&mut value).range(0.0..=50.0).speed(0.1).suffix("%")).changed();
                            ui.horizontal(|ui|{
                                if ui.button("Disable").clicked(){value=0.;changed=true;}
                                if ui.button("Reset").clicked(){change=Some((source.clone(),None));}
                            });
                        }
                        Source::Native{status,parent,child,integer}=>{
                            let Some(p)=PARAMS.iter().find(|p|p.kind==kind && p.motion==motion && p.status==*status && p.parent==*parent && p.child==*child && p.integer==*integer) else{return;};
                            ui.label(format!("Native · {}",p.label));
                            ui.weak(format!("Vanilla reference: {} · native trigger",p.vanilla));
                            changed|=ui.add(egui::DragValue::new(&mut value).range(p.min..=p.max).speed(if p.integer{1.}else{0.1}).max_decimals(if p.integer{0}else{2})).changed();
                            if p.integer {value=value.round();}
                            if ui.button("Reset").clicked(){change=Some((source.clone(),None));}
                        }
                        Source::Added{frame,interval,count,..}=>{
                            ui.label("Added · on execution (effective damage)");
                            changed|=ui.add(egui::DragValue::new(&mut value).range(0.0..=50.0).speed(0.1).suffix("%")).changed();
                            ui.horizontal_wrapped(|ui|{
                                changed|=ui.add(egui::DragValue::new(frame).range(2..=10000).prefix("Frame ")).changed();
                                changed|=ui.add(egui::DragValue::new(count).range(1..=32).prefix("Count ")).changed();
                                changed|=ui.add(egui::DragValue::new(interval).range(1..=600).prefix("Interval ")).changed();
                            });
                            if ui.button("Delete").clicked(){change=Some((source.clone(),None));}
                            if !valid_schedule(*frame,*interval,*count){changed=false;ui.weak("Schedule exceeds frame 10000.");}
                        }
                    }
                    if changed{change=Some((source.clone(),Some((next,value))));}
                });
            });
        }
        if let Some((old,new))=change{self.set_self_damage(&old,new);}
        ui.separator();
        if ui.button("+ Add Self Damage at current frame").clicked() {
            let id=self.self_damage_edits.iter().filter(|e|e.binding==binding&&e.motion==motion).filter_map(|e|match e.source{Source::Added{id,..}=>Some(id),_=>None}).max().unwrap_or(0).saturating_add(1);
            let source=Source::Added{id,frame:self.state.current_frame.clamp(2,10000),interval:1,count:1};
            self.set_self_damage(&source,Some((source.clone(),1.)));
        }
        if ui.button("Reset all Self Damage for this move").clicked() {
            self.self_damage_edits.retain(|e| !(e.binding==binding && e.motion==motion));
            self.send_live_hitbox_rules();
        }
        ui.weak("Native triggers keep the game's conditions. Added events use effective damage; their first supported frame is 2. Contact/shield triggers and standalone export are not supported yet.");
    }
}
