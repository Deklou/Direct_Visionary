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
        && observed.args[3].as_f32() == Some(hit.damage)
        && observed.args[4].as_f32() == Some(hit.angle as f32)
        && observed.args[6].as_f32() == Some(hit.fkb as f32)
        && observed.args[7].as_f32() == Some(hit.kb_base as f32)
        && observed.args[8].as_f32() == Some(hit.size)
}

fn variant_matches(
    candidate: &[Hitbox],
    other: &[Hitbox],
    captures: &[CaptureLine],
    kind: i32,
    slot: u8,
    motion: u64,
) -> bool {
    if candidate.is_empty() || other.is_empty() {
        return false;
    }
    let verified = crate::game_link::verified_saved_captures(captures, kind, motion, &[slot]);
    let calls: Vec<_> = verified
        .iter()
        .filter(|c| !c.common && c.func == "ATTACK")
        .collect();
    let matches = |hits: &[Hitbox]| {
        hits.len() == calls.len() && hits.iter().zip(&calls).all(|(h, c)| matches_attack(h, c))
    };
    matches(candidate) && !matches(other)
}

impl VisionaryApp {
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
        let partner = crate::acmd::parse_acmd_script(body).editor_hitboxes();
        let base = crate::acmd::cached_script_body(&fighter.name, name)
            .map(|s| crate::acmd::parse_acmd_script(&s).editor_hitboxes())
            .unwrap_or_default();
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
        let partner_only = variant_matches(&partner, &base, &observed, kind, slot, motion);
        let standard_only = variant_matches(&base, &partner, &observed, kind, slot, motion);
        ui.label(if partner_only {
            "Capture matches partner attacks"
        } else if standard_only {
            "Capture matches standard attacks"
        } else {
            "Role unverified. Comparing scripts does not switch the active source."
        });
        if (partner_only || standard_only) && ui.button("Use observed attacks").clicked() {
            self.load_from_capture();
            ui.close();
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
        let h = Hitbox {
            id: 0,
            func: "ATTACK".into(),
            active_start: 7,
            damage: 6.75,
            angle: 70,
            size: 4.6,
            ..Default::default()
        };
        let mut args = vec![Arg::Nil; 36];
        args[0] = Arg::Int(0);
        args[1] = Arg::Int(h.part as i64);
        args[3] = Arg::Num(6.75);
        args[4] = Arg::Int(70);
        args[6] = Arg::Int(h.fkb.into());
        args[7] = Arg::Int(h.kb_base.into());
        args[8] = Arg::Num(4.6);
        let c = CaptureLine {
            motion: 456,
            kind: 0x4c,
            costume: Some(4),
            run: 2,
            func: "ATTACK".into(),
            frame: 6.,
            common: false,
            args,
        };
        let partner = [h.clone()];
        let standard = [Hitbox { damage: 9., ..h }];
        let check =
            |calls: &[CaptureLine]| variant_matches(&partner, &standard, calls, 0x4c, 4, 456);
        assert!(check(std::slice::from_ref(&c)));
        assert!(!check(&[]));
        assert!(!variant_matches(
            &partner,
            &partner,
            std::slice::from_ref(&c),
            0x4c,
            4,
            456
        ));
        for wrong in [
            CaptureLine {
                frame: 17.,
                ..c.clone()
            },
            CaptureLine {
                kind: 0x4b,
                ..c.clone()
            },
            CaptureLine {
                costume: Some(0),
                ..c.clone()
            },
            CaptureLine {
                costume: None,
                ..c.clone()
            },
            CaptureLine {
                common: true,
                ..c.clone()
            },
            CaptureLine {
                run: 0,
                ..c.clone()
            },
            CaptureLine {
                motion: 123,
                ..c.clone()
            },
        ] {
            assert!(!check(&[wrong]));
        }
        let body = "unsafe extern \"C\" fn game_attackairhi_nana() {\n}\n";
        assert!(crate::acmd::matches_climber_variant(body, "attack_air_hi"));
        assert!(!crate::acmd::matches_climber_variant(body, "attack_air_n"));
        assert!(!crate::acmd::matches_climber_variant(
            &body.replace("_nana", ""),
            "attack_air_hi"
        ));
    }
}
