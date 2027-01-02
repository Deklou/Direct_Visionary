//! An Ice Climber's name and costume alone do not identify the active script.
use super::{Hitbox, VisionaryApp};
use crate::game_link::CaptureLine;
use std::sync::mpsc::{self, Receiver};

pub(super) struct Comparison {
    fighter: String,
    motion: String,
    slot: u8,
    result: Receiver<Result<String, String>>,
    body: Option<Result<String, String>>,
}

fn matches_attack(hit: &Hitbox, observed: &CaptureLine) -> bool {
    let (Some(first), Some(last)) = VisionaryApp::rule_frame_window(hit.active_start) else {
        return false;
    };
    hit.category == 0
        && (first..=last).contains(&observed.frame)
        && hit.func == "ATTACK"
        && observed.func == "ATTACK"
        && observed.args.len() == 36
        && observed.args[0].as_f32() == Some(hit.id as f32)
        && observed.args[1].as_f32() == Some(hit.part as f32)
        && observed.args[2].as_hash() == Some(hash40::hash40(&hit.bone_name.to_lowercase()).0)
        && observed.args[3..8]
            .iter()
            .zip(VisionaryApp::attack_source_signature(hit))
            .all(|(arg, value)| arg.as_f32() == Some(value))
        && observed.args[8..12]
            .iter()
            .zip([hit.size, hit.offset_x, hit.offset_y, hit.offset_z])
            .all(|(arg, value)| arg.as_f32() == Some(value))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attacks {
    Standard,
    Partner,
}

fn observed_attacks(
    standard: &[Hitbox],
    partner: &[Hitbox],
    captures: &[CaptureLine],
    kind: i32,
    slot: u8,
    motion: u64,
    completed: impl FnOnce(u32) -> bool,
) -> Option<Attacks> {
    let verified = crate::game_link::verified_saved_captures(captures, kind, motion, &[slot]);
    if standard.is_empty() || partner.is_empty() || !completed(verified.first()?.run) {
        return None;
    }
    let calls: Vec<_> = verified
        .iter()
        .filter(|c| !c.common && c.func == "ATTACK")
        .collect();
    let matches = |hits: &[Hitbox]| {
        hits.len() == calls.len() && hits.iter().zip(&calls).all(|(h, c)| matches_attack(h, c))
    };
    match (matches(standard), matches(partner)) {
        (true, false) => Some(Attacks::Standard),
        (false, true) => Some(Attacks::Partner),
        _ => None,
    }
}

pub(super) fn partner_body(fighter: &str, motion: &str, body: &str) -> bool {
    matches!(fighter, "popo" | "nana") && crate::acmd::move_script_aliases(motion).iter()
        .any(|alias| crate::acmd::matches_climber_variant(body, alias))
}

// A single ID in the loaded script can still have a second version in the other role.
pub(super) fn scope_attacks(fighter: &str, native: &[Hitbox], rules: &mut [crate::game_link::HitboxRuleWire]) {
    if !matches!(fighter, "popo" | "nana") { return; }
    for rule in rules.iter_mut().filter(|r| r.category == 0 && r.inject.is_none()
        && !r.suppress && r.func.as_deref().is_none_or(|f| f == "ATTACK"))
    {
        let Some(fields) = rule.overrides.as_mut() else { continue };
        let mut candidates = native.iter().filter(|h| h.category == 0 && h.func == "ATTACK"
            && rule.hitbox_id == Some(h.id.into()) && (rule.frame_start.is_none()
                || VisionaryApp::rule_frame_window(h.active_start) == (rule.frame_start, rule.frame_end)));
        let Some(hit) = candidates.next() else { continue };
        if candidates.next().is_some() { continue; }
        fields.source_attack = Some(VisionaryApp::attack_source_signature(hit));
        rule.func = Some("ATTACK".into());
        (rule.frame_start, rule.frame_end) = VisionaryApp::rule_frame_window(hit.active_start);
    }
}

impl VisionaryApp {
    pub(super) fn loaded_partner(&self) -> bool {
        self.current_move_key().is_some_and(|key| key.split_once('/').is_some_and(|(fighter, name)|
            partner_body(fighter, name, &self.state.loaded_body)))
    }

    pub(super) fn climber_script_menu(&mut self, ui: &mut egui::Ui) {
        let Some(fighter) = self
            .state
            .selected_fighter
            .and_then(|i| self.state.fighters.get(i))
        else {
            return;
        };
        if !matches!(fighter.name.as_str(), "popo" | "nana")
            || !matches!(fighter.source, crate::data::FighterSource::DataRoot)
            || self.acmd_src.is_some()
            || self.fetching_acmd
        {
            return;
        }
        let Some(entry) = self.state.selected_move.as_ref() else {
            return;
        };
        let Some((kind, slot)) = self.scoped_capture_target() else {
            return;
        };
        let motion = Self::live_motion_hash(entry);
        let name = &entry.name;
        if self
            .climber_script
            .as_ref()
            .is_some_and(|c| c.fighter != fighter.name || c.motion != *name || c.slot != slot)
        {
            self.climber_script = None;
        }
        let Some(comparison) = self.climber_script.as_mut() else {
            if ui.button("Compare partner script").clicked() {
                let (tx, result) = mpsc::channel();
                self.climber_script = Some(Comparison {
                    fighter: fighter.name.clone(),
                    motion: name.clone(),
                    slot,
                    result,
                    body: None,
                });
                let (who, action, ctx) = (fighter.name.clone(), name.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    let result = crate::acmd::fetch_climber_variant(&who, &action)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(result);
                    ctx.request_repaint();
                });
            }
            return;
        };
        if comparison.body.is_none() {
            comparison.body = match comparison.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Partner lookup interrupted".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
        }
        let Some(body) = &comparison.body else {
            ui.label("Checking partner script…");
            return;
        };
        let body = match body {
            Ok(body) => body,
            Err(error) => {
                ui.label(error);
                if ui.button("Retry comparison").clicked() {
                    self.climber_script = None;
                }
                return;
            }
        };
        let Some(standard_body) = crate::acmd::cached_script_body(&fighter.name, name) else {
            ui.label("Standard script unavailable");
            return;
        };
        let Some(partner_body) = crate::acmd::climber_attack_body(&standard_body, body, name)
        else {
            ui.label("Cannot verify both script names");
            return;
        };
        let partner = crate::acmd::parse_acmd_script(&partner_body).editor_hitboxes();
        let base = crate::acmd::parse_acmd_script(&standard_body).editor_hitboxes();
        let summary = |hits: &[Hitbox]| match hits.first() {
            Some(h) => format!(
                "{} hits, first damage {}, KBG {}",
                hits.len(),
                h.damage,
                h.native_kbg.unwrap_or(h.kb_scaling as f32)
            ),
            None => "No readable attack".to_owned(),
        };
        ui.label(format!("{} • c{slot:02} • {name}", fighter.name));
        ui.label(format!("Standard • {}", summary(&base)));
        ui.label(format!("Partner (_Nana) • {}", summary(&partner)));
        let observed = self.selected_scoped_live_captures(motion);
        let matched = observed_attacks(&base, &partner, &observed, kind, slot, motion, |run| {
            self.game_link.capture_run_complete(Some(kind), motion, run)
        });
        ui.label(match matched {
            Some(Attacks::Partner) => "Capture matches partner attacks",
            Some(Attacks::Standard) => "Capture matches standard attacks",
            None => "Role unverified. Comparing scripts does not switch the active source.",
        });
        if let Some(variant) = matched {
            if self.current_move_has_edits() || self.has_undo() || self.has_redo() {
                ui.label("Source unchanged. This move has edits or undo history.");
            } else if self.state.loaded_body != standard_body
                && self.state.loaded_body != partner_body
            {
                ui.label("Source unchanged. The loaded script differs from both cached versions.");
            } else if ui.button("Use observed attacks").clicked() {
                let (body, label) = match variant {
                    Attacks::Partner => (partner_body, "Partner (_Nana)"),
                    Attacks::Standard => (standard_body, "GitHub"),
                };
                // Keep the parsed baseline, the saved body and the verified donor together.
                let snapshot = crate::mod_project::MoveSourceSnapshot {
                    body,
                    captures: observed,
                };
                self.activate_move(entry.clone(), Some(snapshot), label);
                ui.close();
            }
        }
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_link::LuaArgWire as Arg;

    #[test]
    fn climber_partner_requires_a_distinguishable_scoped_performance() {
        let motion = hash40::hash40("attack_air_hi").0;
        let hits = |damage, kb_scaling, native_kbg, offset_x| {
            [(0, 4.6, 7.), (1, 3.2, 2.2)].map(|(id, size, offset_y)| Hitbox {
                id,
                size,
                damage,
                kb_scaling,
                native_kbg,
                offset_x,
                offset_y,
                active_start: 7,
                angle: 70,
                kb_base: 20,
                fkb: 0,
                func: "ATTACK".into(),
                bone_name: "havel".into(),
                ..Default::default()
            })
        };
        let standard = hits(9., 129, None, 0.);
        let partner = hits(6.75, 0, Some(154.8), 3.);
        // Only the observed fields are populated. Never infer the variant from the costume.
        let pair = |kind, slot, run, damage, kbg: Arg, x| {
            [(0, 4.6, 7.), (1, 3.2, 2.2)].map(|(id, size, y)| {
                let mut args = vec![Arg::Nil; 36];
                args[..12].clone_from_slice(&[
                    Arg::Int(id),
                    Arg::Int(0),
                    Arg::Hash(0x5e008fd84),
                    Arg::Num(damage),
                    Arg::Int(70),
                    kbg.clone(),
                    Arg::Int(0),
                    Arg::Int(20),
                    Arg::Num(size),
                    Arg::Num(x),
                    Arg::Num(y),
                    Arg::Num(0.),
                ]);
                CaptureLine {
                    kind,
                    costume: Some(slot),
                    motion,
                    run,
                    frame: 6.,
                    func: "ATTACK".into(),
                    common: false,
                    args,
                }
            })
        };
        for (slot, first, second) in [(0, 25, 26), (4, 41, 42)] {
            let lead = pair(0x4b, slot, first, 9., Arg::Int(129), 0.);
            let other = pair(0x4c, slot, second, 6.75, Arg::Num(154.8), 3.);
            let check = |rows: &[CaptureLine], kind, completed| {
                observed_attacks(&standard, &partner, rows, kind, slot, motion, |r| {
                    Some(r) == completed
                })
            };
            assert_eq!(check(&lead, 0x4b, Some(first)), Some(Attacks::Standard));
            assert_eq!(check(&other, 0x4c, Some(second)), Some(Attacks::Partner));
            assert_eq!(check(&other, 0x4c, None), None);
            assert_eq!(check(&other, 0x4c, Some(second + 1)), None);
            assert_eq!(check(&other[..1], 0x4c, Some(second)), None);
            assert_eq!(
                observed_attacks(&partner, &partner, &other, 0x4c, slot, motion, |_| true),
                None
            );
            let reject = |change: fn(&mut CaptureLine)| {
                let mut bad = other.clone();
                change(&mut bad[1]);
                assert_eq!(check(&bad, 0x4c, Some(second)), None);
            };
            reject(|c| c.frame = 6.5);
            reject(|c| c.kind = 0x4b);
            reject(|c| c.costume = Some(7));
            reject(|c| c.costume = None);
            reject(|c| c.common = true);
            reject(|c| c.run = 0);
            reject(|c| c.run += 1);
            reject(|c| c.motion += 1);
            reject(|c| c.args[2] = Arg::Hash(0x31ed91fca));
            reject(|c| c.args[5] = Arg::Int(154));
            reject(|c| c.args[9] = Arg::Num(0.));
        }
    }

    #[test]
    fn climber_partner_name_must_belong_to_the_selected_move() {
        let body = "unsafe extern \"C\" fn game_attackairhi_nana() {\n}\n";
        assert!(crate::acmd::matches_climber_variant(body, "attack_air_hi"));
        assert!(!crate::acmd::matches_climber_variant(body, "attack_air_n"));
        assert!(!crate::acmd::matches_climber_variant(
            &body.replace("_nana", ""),
            "attack_air_hi"
        ));
    }
}
