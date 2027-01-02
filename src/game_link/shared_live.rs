#[path = "../../plugins/slight_replica/src/standalone_probe/live/status.rs"]
mod status;
#[path = "../mod_priorities.rs"]
mod priorities;
#[path = "priority_menu.rs"]
mod priority_menu;

use super::{queue_latest_full_replace, GameLink, Shared};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const REPLACEMENT_ID: &str = "replacement ID";

const KEYS: [&str; 8] = [
    "hitbox_rules_scoped",
    "spawn_rules_scoped",
    "cancel_rules_scoped",
    "recovery_rules_scoped",
    "wavedash_mechanics",
    "effect_control_rules_scoped",
    "hurtbox_geometry_rules_scoped",
    "trait_rules",
];

// A native preview belongs to one site and one edit of one field. An
// unrelated property can change without cancelling the user's selection.
type NativeField = (String, String, String);

fn unique_attack_sites(rules: &Value) -> (Vec<(usize, String)>, bool) {
    let mut keys = std::collections::BTreeMap::new();
    for (index, row) in rules["hitbox_rules_scoped"].as_array().into_iter().flatten().enumerate() {
        if row["category"].as_u64().unwrap_or(0) != 0 || !row["inject"].is_null()
            || row["suppress"] == true || !row["hitbox_id"].is_u64() { continue; }
        let site = json!([row["fighter_kind"], row["motion"], row["hitbox_id"],
            row["costume_slots"], crate::rule_identity::attack_site(row)]).to_string();
        keys.entry(site).and_modify(|i| *i = None).or_insert(Some(index));
    }
    // Never let a checkbox address two indistinguishable calls.
    let ambiguous = keys.values().any(Option::is_none);
    let mut sites: Vec<_> = keys.into_iter().filter_map(|(site, i)| Some((i?, site))).collect();
    sites.sort_unstable_by_key(|(i, _)| *i);
    (sites, ambiguous)
}

#[derive(Default)]
pub(super) struct Live {
    pub enabled: bool,
    pub(super) partial_attacks: bool,
    pub(super) attack_variants: bool,
    pub(super) status_supported: bool,
    status: Option<status::Status>,
    last_query: Option<std::time::Instant>,
    refresh: bool,
    project_after: u64,
    conflicts: Vec<Value>,
    blocked: std::collections::BTreeSet<String>,
    rules: Value,
    dirty: bool,
    generation: u64,
    submitted: Option<std::time::Instant>,
    incomplete: Option<std::time::Instant>,
    confirmed: Option<u64>,
    overrides: Vec<String>,
    latency_ms: std::collections::VecDeque<u64>,
    pub pending: Option<String>,
    installed: Vec<String>,
    base_installed: Option<bool>,
    packages: Vec<String>,
    warnings: Vec<String>,
    reported: bool,
    priorities: priority_menu::Menu,
    mechanics: Value,
    native_mechanics: std::collections::BTreeSet<String>,
    project: Option<PathBuf>,
    id: Option<String>,
    replace: bool,
    native: std::collections::BTreeSet<NativeField>,
    error: Option<String>,
}

impl Live {
    pub(super) fn begin_project(&mut self) {
        self.project_after = self.generation;
        self.refresh = self.submitted.is_some();
        self.submitted = None;
        self.incomplete = self.enabled.then(std::time::Instant::now);
        self.error = None;
        self.latency_ms.clear();
        self.blocked.clear();
        self.rules = Value::Null;
        self.pending = None;
        self.replace = false;
        self.id = None;
        self.native.clear();
        self.native_mechanics.clear();
        self.dirty = false;
    }

    // A failed owner check must not turn a whole family into a clear.
    pub(super) fn block_family(&mut self, key:&str) -> bool {
        if !self.enabled || !KEYS.contains(&key) { return false; }
        self.blocked.insert(key.to_owned());
        if self.pending.take().is_some() { self.submitted = None; }
        self.dirty = true;
        true
    }

    fn stage(&mut self, frame: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let Some(payload) = frame
            .strip_prefix("<TCP_MESSAGE>")
            .and_then(|f| f.strip_suffix("</TCP_MESSAGE>"))
        else {
            return false;
        };
        let Ok(mut value) = serde_json::from_str::<Value>(payload) else {
            return false;
        };
        for key in KEYS {
            if let Some(rows) = value.get_mut(key) {
                if key == "hitbox_rules_scoped" {
                    if let Some(hits) = rows.as_array_mut() {
                        crate::rule_identity::order_hits(hits);
                    }
                }
                self.rules[key] = rows.take();
            } else if key.ends_with("_scoped")
                && value.get(key.trim_end_matches("_scoped")).is_some()
            {
                self.rules[key] = json!([]);
            } else {
                continue;
            }
            if key == "hitbox_rules_scoped" {
                self.blocked.remove("attack_variants");
                if !self.attack_variants && self.rules[key].as_array().is_some_and(|hits|
                    hits.iter().any(|h| h["func"] == "ATTACK_VARIANT" || crate::rule_identity::signed_climber(h)))
                {
                    self.blocked.insert("attack_variants".into());
                    if self.pending.take().is_some() { self.submitted = None; }
                }
            }
            self.blocked.remove(key);
            self.dirty = true;
            return true;
        }
        false
    }

    fn delayed(&self) -> bool {
        self.submitted.or(self.incomplete).is_some_and(|t| t.elapsed().as_secs() >= 5)
    }

    pub(super) fn outgoing(&mut self, client: Option<u64>) -> Option<String> {
        let client = client?;
        if let Some(frame) = self.pending.take() { return Some(frame); }
        if !self.enabled || !self.status_supported { return None; }
        let unsettled = self.status.as_ref().is_some_and(|s| s.prepared.is_some() || s.restoring);
        let due = self.last_query.is_none_or(|t| t.elapsed().as_secs() >= 5);
        if !self.refresh && !(due && (unsettled || (self.submitted.is_some() && self.delayed()))) {
            return None;
        }
        self.refresh = false;
        self.last_query = Some(std::time::Instant::now());
        let message = json!({"nro2_live":{"client":client,"status_v1":true}});
        Some(format!("<TCP_MESSAGE>{message}</TCP_MESSAGE>"))
    }

    fn flush(&mut self, client: u64, project: Option<&Path>) {
        if !self.enabled || !self.dirty || !self.blocked.is_empty() {
            return;
        }
        if self.project.as_deref() != project {
            self.project = project.map(Path::to_owned);
            self.native.clear();
            self.native_mechanics.clear();
            self.replace = false;
        }
        if KEYS.iter().any(|key| self.rules.get(*key).is_none()) {
            self.incomplete.get_or_insert_with(std::time::Instant::now);
            return;
        }
        self.incomplete = None;
        self.error = None;
        self.dirty = false;
        self.generation += 1;
        self.submitted = None;
        let replace = self
            .id
            .as_ref()
            .filter(|id| self.replace && self.installed.contains(id));
        let mut rules = self.rules.clone();
        let mut retained = std::collections::BTreeSet::new();
        if !self.native.is_empty() {
            for (index, site) in unique_attack_sites(&rules).0 {
                let row = &mut rules["hitbox_rules_scoped"][index];
                for (field, value) in row["overrides"].as_object_mut().into_iter().flatten() {
                    if field == "source_attack" { continue; }
                    let mask = (site.clone(), field.clone(), value.to_string());
                    if self.native.contains(&mask) {
                        retained.insert(mask);
                        *value = Value::Null;
                    }
                }
            }
            self.native = retained;
        }
        let mechanics = &rules["wavedash_mechanics"];
        let defaults = json!(crate::mod_project::wavedash_config::Snapshot::default());
        self.native_mechanics.retain(|key| if key == "ledge_hogging" {
            mechanics[key] != true
        } else {
            mechanics["global"][key] == defaults["global"][key]
        });
        let mut message = json!({"nro2_live":{"client":client,"generation":self.generation,"report":!self.reported,
            "replace":replace,"rules":rules,"native_mechanics":self.native_mechanics}});
        if self.partial_attacks && replace.is_none() {
            message["nro2_live"]["partial_attacks_v1"] = json!(true);
        }
        if message.to_string().len() > 2 * 1024 * 1024 {
            self.error = Some("Live snapshot exceeds 2 MiB".into());
            self.pending = None;
            return;
        }
        self.pending = Some(format!("<TCP_MESSAGE>{message}</TCP_MESSAGE>"));
        self.submitted = Some(std::time::Instant::now());
    }

    pub(super) fn receive_report(&mut self, client: Option<u64>, body: &Value) {
        if !self.enabled || client.is_none() || body["client"].as_u64() != client { return; }
        if let (Ok(packages), Ok(warnings)) = (
            serde_json::from_value(body["packages"].clone()),
            serde_json::from_value(body["warnings"].clone()),
        ) {
            self.packages = packages;
            self.warnings = warnings;
            if body["planner"] != 2 {
                self.warnings.push("Older shared engine. Update the Live plugin to enable conflict priorities.".into());
            }
            self.priorities.choices = serde_json::from_value(body["choices"].clone()).unwrap_or_default();
            self.reported = true;
        }
    }

    pub fn acknowledge(&mut self, client: Option<u64>, body: &Value) {
        if !self.enabled || client.is_none() || body["client"].as_u64() != client { return; }
        let Some(event) = body["generation"].as_u64() else { return };
        let active;
        let mut timed = false;
        if self.status_supported {
            let Ok(state) = serde_json::from_value::<status::Status>(body["state"].clone()) else { return };
            if !state.valid(self.generation) || event > state.requested
                || self.status.as_ref().is_some_and(|old| state.revision <= old.revision
                    || state.requested < old.requested || state.active < old.active) { return; }
            active = (state.active != 0).then_some(state.active);
            // A query can settle a lost acknowledgement. It is not a latency sample.
            if state.requested == self.generation && state.requested > self.project_after
                && state.prepared != Some(state.requested) && self.submitted.is_some() {
                self.error = state.rejection.clone();
                timed = self.error.is_none() && event == state.requested;
                if !timed { self.submitted = None; }
            }
            self.status = Some(state);
        } else {
            // Legacy receipts cannot establish the latest requested state. A
            // late success can still advance the last confirmed generation.
            if event == 0 || event > self.generation || event <= self.confirmed.unwrap_or(0) { return; }
            let error = body["error"].as_str().map(str::to_owned);
            if event == self.generation {
                if self.submitted.is_none() { return; }
                self.error = error.clone();
                timed = error.is_none();
                if !timed { self.submitted = None; }
            }
            if error.is_some() {
                if event == self.generation { self.read_base(body); }
                return;
            }
            active = Some(event);
        }
        if timed {
            if let Some(sent) = self.submitted.take() {
                if self.latency_ms.len() == 128 { self.latency_ms.pop_front(); }
                self.latency_ms.push_back(sent.elapsed().as_millis() as u64);
            }
        }
        self.confirmed = active;
        self.conflicts = body["attack_conflicts"].as_array().into_iter().flatten()
            .cloned().collect();
        self.overrides = serde_json::from_value(body["overrides"].clone()).unwrap_or_default();
        self.read_base(body);
    }

    fn read_base(&mut self, body: &Value) {
        self.base_installed = body["base_installed"].as_bool();
        self.mechanics = body["mechanics"].clone();
        self.installed = serde_json::from_value(body["installed"].clone()).unwrap_or_default();
    }
}

fn attack_conflict(group: &Value, motion_name: impl Fn(i32, u64) -> Option<String>) -> String {
    if let Some(n) = group["omitted"].as_u64() {
        return format!("{n} more conflicts not shown");
    }
    let reason = match group["reason"].as_str() {
        Some("ambiguous") => "Cannot identify the same native attack",
        Some("multiple") => "Multiple matching attacks",
        Some("suppressed") => "Native attack suppressed by a mod",
        Some("injected") => "Slot used by an added attack",
        Some("linked") => "Only part of a linked sequence was edited",
        _ => "Unresolved attack conflict",
    };
    let slots = group["slots"].as_array().into_iter().flatten().filter_map(Value::as_u64)
        .map(|slot| format!("c{slot:02}")).collect::<Vec<_>>().join(", ");
    let kind = group["fighter_kind"].as_i64().and_then(|n| i32::try_from(n).ok());
    let fighter = kind.and_then(|id| crate::data::VANILLA_FIGHTERS.iter().copied()
        .find(|name| crate::app::fighter_kind_id(name) == Some(id)))
        .map(crate::data::fighter_display_name)
        .unwrap_or_else(|| format!("Fighter {}", group["fighter_kind"]));
    let motion = kind.zip(group["motion"].as_u64())
        .and_then(|(id, hash)| motion_name(id, hash))
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| format!("motion {}", group["motion"]));
    format!("{fighter} · {motion} · {slots} · IDs {} · {reason}", group["ids"])
}

impl Shared {
    // The editor republishes all eight families for the new connection epoch.
    // Before negotiation even an empty legacy list can erase installed rules.
    pub(super) fn take_outbox(&mut self) -> Vec<String> {
        let mut frames = std::mem::take(&mut self.outbox);
        if self.client_id.is_none() || self.live.enabled {
            frames.retain(|frame| {
                let Some(body) = frame.strip_prefix("<TCP_MESSAGE>{\"") else { return true };
                let Some((key, _)) = body.split_once('"') else { return true };
                !KEYS.iter().any(|family| *family == key || family.strip_suffix("_scoped") == Some(key))
                    && !matches!(key, "mechanics_client" | "recovery_client")
            });
        }
        frames
    }

    pub(super) fn queue_rules(&mut self, frame: String) {
        if !self.live.stage(&frame) {
            queue_latest_full_replace(&mut self.outbox, frame);
        }
    }
}

impl GameLink {
    pub fn cancel_shared_replacement(&self) {
        if let Ok(mut shared) = self.shared.lock() {
            let live = &mut shared.live;
            live.replace = false;
            live.id = None;
            live.blocked.remove(REPLACEMENT_ID);
            live.pending = None;
            live.dirty = live.enabled;
        }
    }

    pub fn flush_shared_live(&self, project: Option<&Path>) {
        if self.sends_suppressed() {
            return;
        }
        let Ok(mut s) = self.shared.lock() else { return };
        let Some(client) = s.client_id else { return };
        if !s.live.enabled || !s.live.dirty { return; }
        // The sidecar can change while the editor is open. Never redirect a
        // replacement or silently send it as an overlay. Keep disk I/O off the lock.
        if s.live.replace && s.live.project.as_deref() == project {
            drop(s);
            let current = project.and_then(|path| crate::mod_project::read_mod_id(path).ok().flatten());
            let Ok(locked) = self.shared.lock() else { return };
            s = locked;
            if s.client_id != Some(client) || s.live.project.as_deref() != project { return; }
            let live = &mut s.live;
            if live.replace && !current.as_ref().is_some_and(|id|
                live.id.as_ref() == Some(id) && live.installed.contains(id))
            {
                live.blocked.insert(REPLACEMENT_ID.into());
                if live.pending.take().is_some() { live.submitted = None; }
                live.dirty = false;
                return;
            }
        }
        s.live.blocked.remove(REPLACEMENT_ID);
        s.live.flush(client, project);
    }

    pub fn shared_live_menu(&self, ui: &mut egui::Ui, project: Option<&Path>,
                            motion_name: impl Fn(i32, u64) -> Option<String>) {
        let Ok(mut s) = self.shared.lock() else {
            return;
        };
        if !s.live.enabled {
            if s.client_id.is_some() {
                ui.colored_label(ui.visuals().warn_fg_color, "Legacy Live plugin. Update it before installing shared mods.");
            }
            return;
        }
        let live = &mut s.live;
        if !live.partial_attacks {
            ui.colored_label(ui.visuals().warn_fg_color,
                "This Live plugin cannot isolate attack conflicts. One conflict can block the whole update. Update the plugin and restart the game.");
        } else if live.replace {
            ui.weak("Replacement applies the whole project. An unresolved conflict can block this update.");
        }
        if live.status_supported {
            if ui.small_button("Refresh Live status").on_hover_text("Read the game state without sending the project again.").clicked() {
                live.refresh = true;
            }
            if let Some(state) = &live.status {
                if state.restoring {
                    ui.weak("Waiting for the previous connection to release its rules.");
                } else if state.active == 0 {
                    ui.weak("No Live update installed.");
                }
                if let Some(n) = state.prepared {
                    ui.weak(format!("Update #{n} prepared, waiting for the game."));
                }
            } else {
                ui.weak("Active Live update unknown.");
            }
        } else {
            ui.weak("This plugin cannot query the active Live update.");
        }
        if let Some(generation) = live.confirmed {
            if generation <= live.project_after {
                ui.colored_label(ui.visuals().warn_fg_color,format!("Update #{generation} belongs to the previous project."));
            }
            if live.conflicts.is_empty() {
                ui.label(format!("Last confirmed Live update #{generation}"));
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Live update #{generation} partially applied"));
                ui.weak("These attacks kept their installed settings. Check the listed attacks and costumes in your project.");
                egui::ScrollArea::vertical().id_salt("live_conflicts").max_height(136.).show(ui, |ui| {
                    for group in &live.conflicts { ui.label(attack_conflict(group, &motion_name)); }
                });
            }
            if !live.overrides.is_empty() {
                ui.collapsing("Installed settings overridden by this update", |ui| {
                    egui::ScrollArea::vertical().id_salt("live_masks").max_height(172.).show(ui, |ui| {
                        for line in &live.overrides { ui.label(line); }
                    });
                });
            }
        }
        if !live.blocked.is_empty() {
            for key in &live.blocked {
                let reason = match key.as_str() {
                    REPLACEMENT_ID => "Identity changed, missing or unavailable. Restore the original .visionary-id and retry, or turn off replacement.",
                    "attack_variants" => "Update the Live plugin to target attack variants or Ice Climbers roles.",
                    "hurtbox_geometry_rules_scoped" => "Invalid or overlapping hurtbox owners. Check fighter, costume and capsule index.",
                    "recovery_rules_scoped" => "Invalid, overlapping or excessive recovery rules.",
                    "wavedash_mechanics" => "Invalid mechanics settings.",
                    _ => "Invalid fighter or costume scope.",
                };
                ui.colored_label(ui.visuals().error_fg_color,format!("Project not sent · {key} · {reason}"));
            }
            if live.blocked.contains(REPLACEMENT_ID) && ui.button("Retry replacement").clicked() {
                live.dirty = true;
            }
        } else if live.incomplete.is_some() && live.delayed() {
            let missing = KEYS.iter().copied().filter(|k| live.rules.get(*k).is_none()).collect::<Vec<_>>();
            ui.colored_label(ui.visuals().warn_fg_color,format!(
                "Project not sent. Missing {}. Check plugin capabilities and reconnect.",missing.join(", ")));
        } else if live.submitted.is_some() {
            if live.delayed() {
                ui.colored_label(ui.visuals().warn_fg_color,format!(
                    "No confirmation for #{}. Start or resume a match. If it persists, resend or reconnect.",live.generation));
            } else {
                ui.weak(format!("Waiting for Live update #{}",live.generation));
            }
        }
        if live.incomplete.is_none() && (live.delayed() || live.error.is_some() || !live.reported)
            && !live.rules.is_null() && ui.button("Resend current project and refresh mod report").clicked() {
            live.dirty = true;
            live.reported = false;
        }
        let n = live.latency_ms.len();
        if n > 0 {
            let mut times: Vec<_> = live.latency_ms.iter().copied().collect();
            times.sort_unstable();
            ui.weak(format!("Live confirmed · {n} updates · median {} ms · p95 {} ms",
                times[(n - 1) / 2], times[(95 * n).div_ceil(100) - 1]))
                .on_hover_text("From queuing a snapshot to its game-thread acknowledgement. Excludes rejected and superseded updates.");
        }
        if live.reported {
            ui.label(format!("{} registered mods", live.packages.len()));
            if live.base_installed == Some(false) && !live.packages.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, "No autonomous rules loaded. Live runs without the registered mods.");
            }
            ui.weak("The base lists installed rules. Actual hits depend on the fighter, costume and action. Live cannot replace files or compiled scripts.");
            live.priorities.show(ui);
            egui::ScrollArea::vertical().id_salt("installed_mods").max_height(172.).show(ui, |ui| {
                for package in &live.packages { ui.label(package); }
                for warning in &live.warnings {
                    ui.colored_label(ui.visuals().warn_fg_color, warning);
                }
                if !live.warnings.is_empty() {
                    ui.weak("Edit the conflicting settings or keep one version. Restart Smash after changing installed files.");
                }
                if live.packages.iter().any(|name| name.ends_with(" · ACMD")) {
                    ui.weak("ACMD scripts stay installed during Live edits. Re-export and restart to change them.");
                }
            });
        } else {
            ui.weak("No mod report yet. Start a match and check the Live plugin version.");
        }
        if let Some(reason) = &live.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Live update #{} rejected · {reason}",live.generation),
            );
        }
        if !live.mechanics.is_null() && !live.replace {
            let defaults = json!(crate::mod_project::wavedash_config::Snapshot::default());
            let project = &live.rules["wavedash_mechanics"];
            ui.collapsing("Use native global mechanics for this preview", |ui| {
                ui.weak("Only inherited settings are listed. Fighter overrides still apply.");
                for (field, label) in [
                    ("ledge_hogging", "Ledge Hogging"), ("edge_cancel", "Edge cancel"),
                    ("early_cancel", "Early ground actions"), ("cancel_frames", "Cancel delay"),
                    ("allow_walk", "Allow walk"), ("allow_turn", "Allow turn"),
                    ("preserve_momentum", "Preserve attack momentum"),
                    ("traction_percent", "Traction"), ("ignore_staling", "Ignore staling"),
                ] {
                    let inherited = if field == "ledge_hogging" {
                        live.mechanics[field] == true && project[field] != true
                    } else {
                        live.mechanics["global"][field] != defaults["global"][field]
                            && project["global"][field] == defaults["global"][field]
                    };
                    if !inherited { continue; }
                    let mut reset = live.native_mechanics.contains(field);
                    if ui.checkbox(&mut reset, label).changed() {
                        if reset { live.native_mechanics.insert(field.into()); }
                        else { live.native_mechanics.remove(field); }
                        live.dirty = true;
                    }
                }
            });
        }
        if !live.installed.is_empty() || !live.packages.is_empty() {
            ui.collapsing("Use native ATTACK values for this preview", |ui| {
                ui.weak("Applies to the current edit only. Removing an edit restores the installed mod.");
                let (sites, ambiguous) = unique_attack_sites(&live.rules);
                if ambiguous {
                    ui.colored_label(ui.visuals().warn_fg_color, "Native preview unavailable for indistinguishable ATTACK calls.");
                }
                for (index, site) in sites {
                    let row = &live.rules["hitbox_rules_scoped"][index];
                    for (field, value) in row["overrides"].as_object().into_iter().flatten() {
                        if field == "source_attack" { continue; }
                        let mask = (site.clone(), field.clone(), value.to_string());
                        let mut native = live.native.contains(&mask);
                        let window = match (row["frame_start"].as_f64(), row["frame_end"].as_f64()) {
                            (Some(lo), Some(hi)) => format!(" · motion frames {lo:.2}–{hi:.2}"),
                            _ => String::new(),
                        };
                        let label = format!("Fighter {} · motion {} · ID {} · {}{window} · {}",
                            row["fighter_kind"],row["motion"],row["hitbox_id"],row["costume_slots"],field);
                        if ui.push_id(&mask,|ui| ui.checkbox(&mut native,label)).inner.changed() {
                            if native { live.native.insert(mask); } else { live.native.remove(&mask); }
                            live.dirty = true;
                        }
                    }
                }
            });
        }
        let Some(path) = project.filter(|p| Some(*p) == live.project.as_deref()) else {
            return;
        };
        drop(s);
        let id = crate::mod_project::read_mod_id(path);
        let Ok(mut s) = self.shared.lock() else {
            return;
        };
        let live = &mut s.live;
        if live.project.as_deref() != Some(path) { return; }
        if let Err(error) = &id {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Cannot verify .visionary-id · {error}"));
        }
        let id = id.ok().flatten();
        if live.replace || id.as_ref().is_some_and(|id| live.installed.contains(id)) {
            if ui
                .checkbox(&mut live.replace, "Preview instead of installed mod")
                .changed()
            {
                live.native_mechanics.clear();
                live.id = if live.replace { id } else { None };
                live.blocked.remove(REPLACEMENT_ID);
                live.dirty = true;
            }
        }
    }

    pub fn live_rejected(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.live.error.is_some() || !s.live.blocked.is_empty())
    }

    pub fn live_partial(&self) -> bool {
        self.shared.lock().is_ok_and(|s| !s.live.conflicts.is_empty())
    }

    pub fn mod_warnings(&self) -> bool {
        self.shared.lock().is_ok_and(|s| s.live.delayed() || !s.live.warnings.is_empty()
            || (s.client_id.is_some() && (!s.live.enabled || !s.live.partial_attacks)))
    }
}

#[cfg(test)]
impl GameLink {
    pub(crate) fn connect_test_live(&self, client: u64) {
        self.shared.lock().unwrap().status = super::LinkStatus::Connected;
        super::handle_frame(&self.shared, &json!({"header":"GiveClientId","body":{"GiveClientId":{
            "client_id":client, "nro2_live_v1":true, "nro3_partial_attacks_v1":true, "attack_variants_v1":true,
            "scoped_acmd":true, "scoped_cancels":true, "general_cancels_v3":true,
            "scoped_recovery_v1":true, "wavedash_mechanics_v1":true
        }}}).to_string());
    }

    pub(crate) fn take_test_live(&self) -> Option<Value> {
        let mut shared = self.shared.lock().unwrap();
        let client = shared.client_id;
        let frame = shared.live.outgoing(client)?;
        let body = frame.strip_prefix("<TCP_MESSAGE>").unwrap().strip_suffix("</TCP_MESSAGE>").unwrap();
        Some(serde_json::from_str::<Value>(body).unwrap()["nro2_live"].take())
    }
}

#[cfg(test)]
#[path = "../../tests/nro3/inputs.rs"]
mod inputs;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_link::{handle_frame, LinkStatus};

    #[test]
    fn only_latest_applied_updates_are_timed_once() {
        let mut live = Live { enabled: true, ..Default::default() };
        for generation in 1..=140 {
            live.generation = generation;
            live.submitted = Some(std::time::Instant::now());
            live.acknowledge(Some(7), &json!({"client":7,"generation":generation-1}));
            assert!(live.submitted.is_some());
            let ack = json!({"client":7,"generation":generation});
            live.acknowledge(Some(7), &ack);
            live.acknowledge(Some(7), &ack);
            assert_eq!(live.latency_ms.len(), (generation as usize).min(128));
        }
        live.begin_project();
        live.submitted = Some(std::time::Instant::now());
        live.acknowledge(Some(7), &json!({"client":7,"generation":140,"error":"refused"}));
        assert!(live.latency_ms.is_empty());
    }

    #[test]
    fn lost_and_late_acknowledgements_keep_the_last_confirmed_preview() {
        let mut live = Live { enabled: true, generation: 1, ..Default::default() };
        live.submitted = Some(std::time::Instant::now());
        live.acknowledge(Some(7), &json!({"client":7,"generation":1,"overrides":["weight"]}));
        live.generation = 2;
        live.submitted = Some(std::time::Instant::now() - std::time::Duration::from_secs(6));
        assert!(live.delayed());
        live.acknowledge(Some(7), &json!({"client":7,"generation":2,"error":"refused"}));
        assert!(!live.delayed());
        assert_eq!(live.confirmed,Some(1));
        assert_eq!(live.overrides,["weight"]);
        live.begin_project();
        live.acknowledge(Some(7), &json!({"client":7,"generation":2}));
        assert_eq!(live.confirmed,Some(1));
        assert!(live.error.is_none());
    }

    #[test]
    fn nro3_t06_refusal_can_precede_the_previous_success() {
        let mut live = Live { enabled: true, ..Default::default() };
        let submit = |live: &mut Live, generation| {
            live.generation = generation;
            live.submitted = Some(std::time::Instant::now());
        };
        submit(&mut live, 1);
        live.acknowledge(Some(7), &json!({"client":7,"generation":1,"overrides":["weight"]}));
        submit(&mut live, 2);
        submit(&mut live, 3);
        // G2 prepared, G3 refused before the tick that publishes G2.
        live.acknowledge(Some(7), &json!({"client":7,"generation":3,"error":"refused"}));
        live.acknowledge(Some(7), &json!({"client":7,"generation":2,"overrides":["damage"]}));
        assert_eq!(live.error.as_deref(), Some("refused"));
        assert_eq!(live.confirmed, Some(2));
        assert_eq!(live.overrides, ["damage"]);
        submit(&mut live, 4);
        live.acknowledge(Some(7), &json!({"client":7,"generation":4,"overrides":["size"]}));
        assert_eq!(live.confirmed, Some(4));
        assert_eq!(live.overrides, ["size"]);
        assert!(live.error.is_none());
    }

    #[test]
    fn nro3_t06_lost_ack_query_reconciles_a_late_partial_without_resending() {
        let mut live = Live { enabled:true, status_supported:true, generation:3, ..Default::default() };
        let receipt = |revision,active,prepared:Option<u64>| json!({"client":7,"generation":0,
            "state":{"revision":revision,"active":active,"requested":3,"prepared":prepared,
                "rejection":"invalid","restoring":false},
            "attack_conflicts":[{"reason":"linked","ids":[1,2],"slots":[0]}],
            "overrides":["kept"]});
        live.submitted = Some(std::time::Instant::now() - std::time::Duration::from_secs(6));
        let query = live.outgoing(Some(7)).unwrap();
        assert!(query.contains("status_v1") && !query.contains("rules") && !query.contains("generation"));
        assert!(live.outgoing(Some(7)).is_none());
        live.acknowledge(Some(7),&receipt(4,1,Some(2)));
        assert!(live.submitted.is_none() && live.confirmed == Some(1));
        assert_eq!(live.error.as_deref(),Some("invalid"));
        live.last_query = None;
        assert!(live.outgoing(Some(7)).is_some());
        live.acknowledge(Some(7),&receipt(5,2,None));
        live.acknowledge(Some(7),&receipt(4,1,Some(2)));
        live.acknowledge(Some(7),&receipt(6,4,None));
        live.acknowledge(Some(8),&receipt(7,3,None));
        assert_eq!(live.confirmed,Some(2));
        assert_eq!(live.error.as_deref(),Some("invalid"));
        assert!(live.conflicts.len()==1 && live.latency_ms.is_empty());
        assert_eq!(live.overrides,["kept"]);
        live.last_query = None;
        assert!(live.outgoing(Some(7)).is_none());
        live.begin_project();
        assert_eq!(live.project_after,3);
        assert!(live.confirmed.unwrap() <= live.project_after && live.error.is_none());
        live.generation=4;
        live.submitted=Some(std::time::Instant::now());
        live.acknowledge(Some(7), &json!({"client":7,"generation":0,
            "state":{"revision":7,"active":4,"requested":4,"prepared":null,"rejection":null,"restoring":false}}));
        assert_eq!(live.confirmed,Some(4));
        assert!(live.submitted.is_none() && live.conflicts.is_empty() && live.latency_ms.is_empty());
    }

    #[test]
    fn nro3_t06_late_installation_never_confirms_the_new_project() {
        let mut live = Live { enabled:true, status_supported:true, generation:1, ..Default::default() };
        live.begin_project();
        live.generation=2;
        live.submitted=Some(std::time::Instant::now());
        let success=|n| json!({"client":7,"generation":n,
            "state":{"revision":n*2,"active":n,"requested":n,"prepared":null,"rejection":null,"restoring":false}});
        live.acknowledge(Some(7), &success(1));
        assert!(live.submitted.is_some() && live.confirmed.unwrap()<=live.project_after);
        live.acknowledge(Some(7), &success(2));
        live.acknowledge(Some(7), &success(1));
        assert_eq!(live.confirmed,Some(2));
        assert_eq!(live.latency_ms.len(),1);
    }

    #[test]
    fn reports_belong_to_the_current_connection() {
        let mut live = Live { enabled: true, ..Default::default() };
        let report = json!({"client":7,"packages":["A"],"warnings":["conflict"],"planner":2});
        live.receive_report(Some(8), &report);
        assert!(!live.reported);
        live.receive_report(Some(7), &report);
        assert_eq!(live.warnings, ["conflict"]);
        assert!(live.reported);
    }

    #[test]
    fn startup_clears_never_reach_a_shared_socket() {
        let link = GameLink::default();
        let publish = || {
            link.send_scoped_hitbox_rules(&[]);
            link.send_scoped_spawn_rules(&[]);
            link.send_scoped_effect_control_rules(&[]);
            link.clear_cancel_rules();
            link.send_hurtbox_geometry_rules(&[]);
        };
        publish();
        let mut s = link.shared.lock().unwrap();
        assert_eq!(s.outbox.len(), 5);
        s.outbox.push(r#"<TCP_MESSAGE>{"command":"ping"}</TCP_MESSAGE>"#.into());
        let sent = s.take_outbox();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("ping"));
        drop(s);
        publish();
        let mut s = link.shared.lock().unwrap();
        s.client_id = Some(1);
        s.live.enabled = true;
        assert!(s.take_outbox().is_empty());
        s.live.enabled = false;
        drop(s);
        publish();
        assert_eq!(link.shared.lock().unwrap().take_outbox().len(), 5);
    }

    #[test]
    fn native_field_survives_sibling_edits_but_not_a_new_value_or_site() {
        let mut live = Live { enabled: true, ..Default::default() };
        for key in KEYS { live.rules[key] = json!([]); }
        let h = "hitbox_rules_scoped";
        let row = json!({"fighter_kind":1,"motion":123,"hitbox_id":0,"costume_slots":[0],
            "frame_start":3.5,"frame_end":4.49,"overrides":{"damage":19,"size":4}});
        let mut later = row.clone();
        later["frame_start"] = json!(7.5);
        later["frame_end"] = json!(8.49);
        live.rules[h] = json!([row, later]);
        let key = (unique_attack_sites(&live.rules).0[0].1.clone(), "damage".into(), "19".into());
        let send = |live: &mut Live| {
            live.dirty = true;
            live.flush(7, None);
            let frame = live.pending.take().unwrap();
            let text = frame.strip_prefix("<TCP_MESSAGE>").unwrap().strip_suffix("</TCP_MESSAGE>").unwrap();
            serde_json::from_str::<Value>(text).unwrap()["nro2_live"]["rules"][h].clone()
        };
        live.native.insert(key.clone());
        live.rules[h][0]["overrides"]["size"] = json!(6);
        let sent = send(&mut live);
        assert_eq!(sent[0]["overrides"], json!({"damage":null,"size":6}));
        assert_eq!(sent[1], later);
        assert_eq!(live.rules[h][0]["overrides"]["damage"], 19);
        for (field, value) in [("damage", json!(21)), ("costume_slots", json!([1])),
            ("func", json!("ATTACK_IGNORE_THROW")), ("source_attack", json!([7,40,30,0,20]))] {
            live.rules[h] = json!([row]);
            live.native.insert(key.clone());
            let target = &mut live.rules[h][0];
            if field == "damage" || field == "source_attack" {
                target["overrides"][field] = value;
            } else {
                target[field] = value;
            }
            assert_eq!(send(&mut live), live.rules[h]);
            assert!(live.native.is_empty());
        }
        live.rules[h] = json!([row, row]);
        live.native.insert(key);
        assert_eq!(unique_attack_sites(&live.rules), (vec![], true));
        assert_eq!(send(&mut live), live.rules[h]);
        assert!(live.native.is_empty());
    }

    #[test]
    fn live_staging_guards_signed_climber_attacks_only() {
        for supported in [false, true] {
            let mut live = Live { enabled: true, attack_variants: supported, ..Default::default() };
            for kind in [0x4b, 0x4c, 0] {
                let frame = format!("<TCP_MESSAGE>{}</TCP_MESSAGE>", json!({"hitbox_rules_scoped":[{
                    "fighter_kind":kind, "func":"ATTACK", "overrides":{"source_attack":[9,70,129,0,20]}
                }]}));
                assert!(live.stage(&frame));
                assert_eq!(live.blocked.contains("attack_variants"), !supported && kind != 0);
            }
        }
    }

    #[test]
    fn live_staging_requires_variant_support_only_for_conditional_hits() {
        for supported in [false, true] {
            let mut live = Live { enabled: true, attack_variants: supported, ..Default::default() };
            for func in ["ATTACK", "ATTACK_VARIANT", "ATTACK"] {
                let frame = format!("<TCP_MESSAGE>{}</TCP_MESSAGE>",
                    json!({"hitbox_rules_scoped":[{"func":func}]}));
                assert!(live.stage(&frame));
                assert_eq!(live.blocked.contains("attack_variants"), !supported && func == "ATTACK_VARIANT");
            }
        }
    }

    #[test]
    fn live_staging_orders_moves_without_reordering_their_calls() {
        let mut live = Live { enabled: true, ..Default::default() };
        let row = |motion, id| json!({"fighter_kind":1,"motion":motion,"hitbox_id":id});
        let a = row(10, 3);
        let b = row(10, 0);
        let other = row(20, 2);
        for input in [json!([other,a,b]), json!([a,other,b]), json!([a,b,other])] {
            let frame = format!("<TCP_MESSAGE>{}</TCP_MESSAGE>", json!({"hitbox_rules_scoped": input}));
            assert!(live.stage(&frame));
            assert_eq!(live.rules["hitbox_rules_scoped"], json!([a,b,other]));
        }
    }

    #[test]
    fn native_mechanics_are_temporary_and_yield_to_project_edits() {
        let mut live = Live { enabled: true, dirty: true, ..Default::default() };
        for key in KEYS { live.rules[key] = json!([]); }
        live.rules["wavedash_mechanics"] = json!(crate::mod_project::wavedash_config::Snapshot::default());
        live.native_mechanics.insert("traction_percent".into());
        live.native_mechanics.insert("ledge_hogging".into());
        live.flush(7, None);
        let frame = live.pending.take().unwrap();
        assert!(frame.contains(r#""native_mechanics":["ledge_hogging","traction_percent"]"#));

        live.rules["wavedash_mechanics"]["global"]["traction_percent"] = json!(75);
        live.dirty = true;
        live.flush(7, None);
        assert!(live.pending.take().unwrap().contains(r#""native_mechanics":["ledge_hogging"]"#));
        live.begin_project();
        assert!(live.native_mechanics.is_empty());
    }

    #[test]
    fn nro3_partial_requires_negotiation_and_follows_the_confirmed_generation() {
        let link = GameLink::default();
        let handshake = |client, capable| {
            handle_frame(&link.shared,&json!({"header":"GiveClientId","body":{
                "GiveClientId":{"client_id":client,"nro2_live_v1":true,"nro3_partial_attacks_v1":capable}
            }}).to_string())
        };
        let submit = |client| {
            let mut s = link.shared.lock().unwrap();
            let live = &mut s.live;
            for key in KEYS { live.rules[key] = json!([]); }
            live.dirty = true;
            live.flush(client,None);
            live.pending.take().unwrap()
        };
        assert!(!link.mod_warnings());
        handshake(6,false);
        assert!(link.mod_warnings());
        assert!(!submit(6).contains("partial_attacks_v1"));
        handshake(7,true);
        assert!(!link.mod_warnings());
        assert!(submit(7).contains(r#""partial_attacks_v1":true"#));
        let ack = |body: Value| link.shared.lock().unwrap().live.acknowledge(Some(7),&body);
        let partial = json!({"client":7,"generation":1,"attack_conflicts":[
            {"reason":"linked","fighter_kind":1,"motion":123,"slots":[0,7],"ids":[2,3]}]});
        ack(partial.clone());
        assert!(link.live_partial() && !link.live_rejected());
        {
            let s = link.shared.lock().unwrap();
            let line = attack_conflict(&s.live.conflicts[0], |kind, motion| {
                assert_eq!((kind, motion), (1, 123));
                Some("attack_air_hi".into())
            });
            assert!(line.contains("Donkey Kong") && line.contains("attack_air_hi") && line.contains("c00, c07"), "{line}");
            assert!(attack_conflict(&s.live.conflicts[0], |_, _| None).contains("motion 123"));
        }
        submit(7);
        ack(json!({"client":7,"generation":2,"error":"invalid"}));
        assert!(link.live_rejected() && link.live_partial());
        submit(7);
        ack(json!({"client":7,"generation":3,"attack_conflicts":[]}));
        ack(partial);
        assert!(!link.live_rejected() && !link.live_partial());
        {
            let mut s = link.shared.lock().unwrap();
            s.live.id = Some("one".into());
            s.live.installed.push("one".into());
            s.live.replace = true;
        }
        let replace = submit(7);
        assert!(replace.contains(r#""replace":"one""#) && !replace.contains("partial_attacks_v1"));
        handshake(8,false);
        assert!(link.mod_warnings());
        assert!(!submit(8).contains("partial_attacks_v1"));
    }

    #[test]
    fn nro3_t09_invalid_geometry_never_becomes_an_empty_family() {
        let link = GameLink::default();
        {
            let mut s = link.shared.lock().unwrap();
            s.status = LinkStatus::Connected;
            s.client_id = Some(7);
            s.scoped_acmd_supported = true;
            s.live.enabled = true;
            for key in KEYS { s.live.rules[key] = json!([]); }
        }
        let row=super::super::HurtboxGeometryWire {
            fighter_kind:1, costume_slots:vec![0,1], index:1, bone:12, endpoint1:[0.;3], endpoint2:[1.;3],
            radius:3.,status:0,disabled:false,apply_geometry:true,
        };
        assert!(link.send_hurtbox_geometry_rules(std::slice::from_ref(&row)));
        link.flush_shared_live(None);
        assert!(link.shared.lock().unwrap().live.pending.is_some());
        let mut conflict = row.clone();
        conflict.costume_slots=vec![1,2];
        assert!(!link.send_hurtbox_geometry_rules(&[row.clone(),conflict.clone()]));
        link.send_scoped_hitbox_rules(&[]);
        link.flush_shared_live(None);
        assert!(link.live_rejected());
        {
            let s=link.shared.lock().unwrap();
            assert!(s.live.pending.is_none());
            assert_eq!(s.live.rules["hurtbox_geometry_rules_scoped"].as_array().unwrap().len(),1);
        }
        conflict.costume_slots=vec![2];
        assert!(link.send_hurtbox_geometry_rules(&[row,conflict]));
        link.flush_shared_live(None);
        assert!(!link.live_rejected());
        assert!(link.shared.lock().unwrap().live.pending.is_some());
        assert!(link.send_hurtbox_geometry_rules(&[]));
        link.flush_shared_live(None);
        assert!(link.shared.lock().unwrap().live.pending.as_ref().unwrap()
            .contains(r#""hurtbox_geometry_rules_scoped":[]"#));
    }

    #[test]
    fn replacement_never_follows_a_changed_or_missing_identity() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("test.json");
        let sidecar = project.with_extension("visionary-id");
        let a = "a".repeat(32);
        let b = "b".repeat(32);
        let link = GameLink::default();
        {
            let mut s = link.shared.lock().unwrap();
            s.client_id = Some(7);
            let live = &mut s.live;
            live.enabled = true;
            live.installed = vec![a.clone(), b.clone()];
            live.project = Some(project.clone());
            live.id = Some(a.clone());
            live.replace = true;
            for key in KEYS { live.rules[key] = json!([]); }
        }
        let send = || {
            link.shared.lock().unwrap().live.dirty = true;
            link.flush_shared_live(Some(&project));
            link.shared.lock().unwrap().live.pending.take()
        };
        std::fs::write(&sidecar, &a).unwrap();
        assert!(send().unwrap().contains(&a));
        for id in [None, Some("invalid"), Some(b.as_str())] {
            match id {
                Some(id) => std::fs::write(&sidecar, id).unwrap(),
                None => std::fs::remove_file(&sidecar).unwrap(),
            }
            assert!(send().is_none());
            assert!(link.live_rejected());
            assert_eq!(link.shared.lock().unwrap().live.generation, 1);
        }
        std::fs::write(&sidecar, &a).unwrap();
        assert!(send().unwrap().contains(&a));
        assert!(!link.live_rejected());
        std::fs::remove_file(&sidecar).unwrap();
        assert!(send().is_none());
        link.cancel_shared_replacement();
        assert!(send().unwrap().contains(r#""replace":null"#));
        assert!(!link.live_rejected());
    }

    #[test]
    fn switching_project_never_reuses_a_missing_or_blocked_family() {
        let defaults = json!(crate::mod_project::wavedash_config::Snapshot::default());
        let values = inputs::witnesses(&[0, 7], &defaults);
        let mut live = Live { enabled: true, ..Default::default() };
        let stage = |live: &mut Live, key: &str, data: &Value| {
            let frame = json!({(key): data[key]});
            assert!(live.stage(&format!("<TCP_MESSAGE>{frame}</TCP_MESSAGE>")));
            live.flush(7, None);
        };
        let sent = |live: &mut Live| {
            let frame = live.pending.take().unwrap();
            let body = frame.strip_prefix("<TCP_MESSAGE>").unwrap()
                .strip_suffix("</TCP_MESSAGE>").unwrap();
            serde_json::from_str::<Value>(body).unwrap()["nro2_live"]["rules"].take()
        };
        let all = inputs::selection(inputs::ALL, &values, &defaults);
        for (i, last) in inputs::INPUTS.into_iter().enumerate() {
            let one = inputs::selection(1 << i, &values, &defaults);
            live.begin_project();
            for key in KEYS {
                if key != last {
                    stage(&mut live, key, &all);
                    assert!(live.pending.is_none(), "missing {last}");
                }
            }
            stage(&mut live, last, &all);
            assert_eq!(sent(&mut live), all);
            assert!(live.block_family(last));
            for key in KEYS {
                if key != last {
                    stage(&mut live, key, &one);
                    assert!(live.pending.is_none(), "blocked {last}");
                }
            }
            stage(&mut live, last, &one);
            assert_eq!(sent(&mut live), one);
        }
    }

    #[test]
    fn complete_project_only_and_new_handshake_resets_preview() {
        let link = GameLink::default();
        link.shared.lock().unwrap().status = LinkStatus::Connected;
        let handshake = |client| {
            handle_frame(&link.shared,&json!({"header":"GiveClientId","body":{
            "GiveClientId":{"client_id":client,"nro2_live_v1":true,"scoped_acmd":true,"scoped_cancels":true,
                "scoped_recovery_v1":true,"wavedash_mechanics_v1":true}}}).to_string())
        };
        handshake(7);
        link.send_trait_rules(&[]);
        link.send_scoped_hitbox_rules(&[]);
        link.send_scoped_spawn_rules(&[]);
        link.send_recovery_rules(&[]);
        link.send_scoped_effect_control_rules(&[]);
        link.send_hurtbox_geometry_rules(&[]);
        link.send_wavedash_mechanics(&Default::default());
        link.flush_shared_live(None);
        assert!(link.shared.lock().unwrap().live.pending.is_none());
        link.clear_cancel_rules();
        link.flush_shared_live(None);
        {
            let mut s = link.shared.lock().unwrap();
            assert!(s.outbox.is_empty());
            let frame = s.live.pending.take().unwrap();
            assert!(frame.starts_with(r#"<TCP_MESSAGE>{"nro2_live":"#));
            assert!(KEYS.iter().all(|key| frame.contains(key)));
            s.live.acknowledge(
                Some(7),
                &json!({"client":7,"generation":1,"error":"refused"}),
            );
            s.live
                .acknowledge(Some(7), &json!({"client":7,"generation":0}));
            assert_eq!(s.live.error.as_deref(), Some("refused"));
        }
        link.begin_project_batch();
        link.end_project_batch();
        link.clear_cancel_rules();
        link.flush_shared_live(None);
        assert!(link.shared.lock().unwrap().live.pending.is_none());
        handshake(8);
        let mut s = link.shared.lock().unwrap();
        s.live
            .acknowledge(Some(8), &json!({"client":7,"generation":1,"error":"late"}));
        assert!(s.live.error.is_none() && s.live.rules.is_null() && s.live.pending.is_none());
    }
}
