// Unified mod project: every edit the toolkit makes — hitboxes/ACMD scripts, effect-call
// (spawn) edits, authored .eff value edits, effect transplants — in one serializable file.
// This file travels WITH exported mods so a mod can be re-opened for further editing.
//
// Two distinct concepts live near each other here and must not be conflated:
//   * TRANSPLANT — copying an emitter set out of a donor .eff into a fighter's .eff.
//     That's the operation; see `TransplantOp`.
//   * ONE-SLOT — scoping an edit so it only applies to specific costume/skin slots
//     (c00, c07, c12, c50 …; NOT limited to 0–7). That's a modifier, expressed as
//     `TransplantOp::one_slot_slots`, and it can ride on top of a transplant.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::data::{EditRecord, EffectCallEdit};

pub(crate) fn write_id(project: &std::path::Path, id: &str) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::io::Write;
    let path = project.with_extension("visionary-id");
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("project directory")?)?;
    writeln!(temp, "{id}")?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&path)?;
    Ok(())
}

pub(crate) fn file_state(path: &std::path::Path) -> anyhow::Result<String> {
    use sha2::{Digest, Sha256};
    if !path.try_exists()? { return Ok("-".into()); }
    let mut hash = Sha256::new();
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = [0; 16384];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 { break; }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PendingIdentity {
    id: String,
    before: String,
    after: String,
}

impl PendingIdentity {
    pub(crate) fn begin(project: &std::path::Path, staged: &std::path::Path, id: &str) -> anyhow::Result<std::fs::File> {
        let guard = Self { id: id.into(), before: file_state(project)?, after: file_state(staged)? };
        let mut temp = tempfile::NamedTempFile::new_in(project.parent().unwrap_or(std::path::Path::new(".")))?;
        serde_json::to_writer(&mut temp, &guard)?;
        temp.as_file().sync_all()?;
        temp.as_file().try_lock()?;
        Ok(temp.persist_noclobber(project.with_extension("visionary-pending"))?)
    }

    fn load(project: &std::path::Path) -> anyhow::Result<Option<(Self, std::fs::File)>> {
        let path = project.with_extension("visionary-pending");
        if !path.try_exists()? { return Ok(None); }
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        file.try_lock()?;
        let item: Self = serde_json::from_reader(&file)?;
        let hex = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
        anyhow::ensure!(hex(&item.id,32) && hex(&item.after,64)
            && (item.before == "-" || hex(&item.before,64)), "invalid identity recovery file");
        Ok(Some((item, file)))
    }
}

// Read-only, including after a crash. Only a subsequent write finishes the sidecar.
pub(crate) fn read_mod_id(project: &std::path::Path) -> anyhow::Result<Option<String>> {
    let Some((pending, _guard)) = PendingIdentity::load(project)? else { return read_sidecar(project) };
    pending_id(project, pending)
}

fn pending_id(project: &std::path::Path, pending: PendingIdentity) -> anyhow::Result<Option<String>> {
    let current = read_sidecar(project)?;
    let state = file_state(project)?;
    if state == pending.after {
        anyhow::ensure!(current.as_ref().is_none_or(|id| id == &pending.id), "identity changed during save");
        return Ok(Some(pending.id));
    }
    anyhow::ensure!(current.is_none() && state == pending.before, "project changed during save");
    Ok(None)
}

pub(crate) fn finish_identity(project: &std::path::Path) -> anyhow::Result<()> {
    let path = project.with_extension("visionary-pending");
    let Some((pending, _guard)) = PendingIdentity::load(project)? else { return Ok(()) };
    if let Some(id) = pending_id(project, pending)? {
        if read_sidecar(project)?.is_none() {
            write_id(project, &id)?;
        }
    }
    std::fs::remove_file(path)?;
    Ok(())
}

fn read_sidecar(project: &std::path::Path) -> anyhow::Result<Option<String>> {
    let path = project.with_extension("visionary-id");
    if !path.try_exists()? { return Ok(None); }
    let id = std::fs::read_to_string(path)?.trim().to_owned();
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        anyhow::bail!("invalid .visionary-id next to project");
    }
    Ok(Some(id))
}

pub const PROJECT_FILE_NAME: &str = "modproject.json";
/// 4: effect-call rotations are stored X, Y, Z as the ACMD slots carry them (3 and older stored
/// them reversed, from reading the slots as zr, yr, xr).
/// 5: saved cancel rules carry explicit character/costume bindings; older editors must not
/// reopen them and publish those rules for every costume.
/// 6: independent ACMD workspaces for each verified logical character.
/// 7: project-owned hurtbox geometry and joint rules.
/// 8: scoped self damage edits.
/// 9: scoped shieldstun overrides.
/// 10: scoped shield pushback overrides.
/// 11: scoped per-hitbox attacker hitlag overrides.
/// 12: saved, scoped animation playback ranges.
/// 13: scoped native additional reaction frames per source ATTACK.
/// 14: optional live wavedash mechanics, global and per engine fighter.
/// 15: optional global ledge hogging mechanic.
/// 16: saved scoped movement edits (single selected costume).
/// 17: movement edits use the verified logical owner's full costume scope.
/// 18: ordered movement events with independent gravity settings.
/// 19: native movement parameter overrides, independent of custom events.
/// 20: optional custom gravity speed cap.
/// 21: optional custom horizontal CONTROL brake.
/// 22: preserve initial vertical speed and targeted additive impulses.
/// 23: scoped native Mario Cape stall timing.
/// 24: scoped horizontal CONTROL tuning.
/// 25: explicit ATTACK transitions. Missing choices retain the previous planner.
pub const PROJECT_VERSION: u32 = 25;

/// Versions this build can open. Every field added since v1 carries `#[serde(default)]`, so
/// an older project loads with the new sections empty. [`ModProjectFile::migrate`] brings
/// it up to date and refuses files from newer editors.
pub const OLDEST_SUPPORTED_VERSION: u32 = 1;

/// The source and runtime provenance needed to reopen one move without fetching it again.
///
/// `body` is the merged source body shown to the editor before any saved project edits are
/// applied. Captures are optional because ordinary source loads do not need them; when present
/// they preserve the typed tails required for safe live injection of added or retimed calls.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MoveSourceSnapshot {
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captures: Vec<crate::game_link::CaptureLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModProjectFile {
    pub version: u32,
    pub name: String,
    /// fighter name (e.g. "mario") → all edits for that fighter
    #[serde(default)]
    pub fighters: HashMap<String, FighterMod>,
    /// Character select screen edits: ordering, names, hidden entries, and entries this
    /// project created. Added in v3.
    #[serde(default, skip_serializing_if = "RosterMod::is_empty")]
    pub roster: RosterMod,
}

/// Which ACMD portion of a saved project should be sent through the source exporter.
///
/// EFF edits deliberately do not belong to either scope: the source exporter produces a
/// Smashline project, while EFF edits ship through the dedicated mod-folder/developer export
/// paths. Keeping that boundary in one pure helper prevents the Edit Log's per-row export from
/// accidentally changing the meaning of a whole-project export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcmdProjectScope<'a> {
    /// Keep every fighter and every ACMD category represented by the project.
    All,
    /// Keep just one fighter/move pair, including every ACMD category recorded for it.
    Move {
        fighter: &'a str,
        move_name: &'a str,
    },
}

/// Return an ACMD-only view of `project` for a whole-project or one-move export.
///
/// This is intentionally a pure data transformation. It retains the complete edited values,
/// not just the sparse edit log: game scripts, effect deltas and full call lists, frame residue,
/// loss notes, sound/expression scripts, and capture provenance warnings all stay paired by move.
/// EFF records are removed because a Smashline source export cannot carry them. Runtime live
/// tweaks are kept only when their effect kind is present in a retained, enabled effect call;
/// this avoids producing a tweak-only line for a spawn the scoped export does not ship.
pub fn scope_acmd_project(project: &ModProjectFile, scope: AcmdProjectScope<'_>) -> ModProjectFile {
    let mut scoped = ModProjectFile {
        version: project.version,
        name: project.name.clone(),
        fighters: HashMap::new(),
        // Keep only authored-character identities as export safety metadata. The
        // source exporter needs them to prevent an unscoped ACMD replacement from
        // leaking onto a costume-backed character. No CSS edits are emitted.
        roster: RosterMod {
            authored: project
                .roster
                .authored
                .iter()
                .filter(|entry| match scope {
                    AcmdProjectScope::All => project.fighters.contains_key(&entry.donor),
                    AcmdProjectScope::Move { fighter, .. } => {
                        entry.donor.eq_ignore_ascii_case(fighter)
                    }
                })
                .cloned()
                .collect(),
            ..Default::default()
        },
    };

    // A whole-project export may have a tweak stored under one fighter while the corresponding
    // spawn is stored under another (older project files and hand-edited projects can do this).
    // Treat the retained ACMD project as one generated source and use the union of its effect
    // kinds, matching `source_project`'s global tweak collection.
    let all_retained_effects = match scope {
        AcmdProjectScope::All => project
            .fighters
            .values()
            .flat_map(|fighter| fighter.effect_calls_full.values())
            .flat_map(|calls| calls.iter())
            .filter(|call| !call.disabled)
            .map(|call| call.effect_name.to_ascii_lowercase())
            .filter(|name| !name.is_empty())
            .collect::<HashSet<_>>(),
        AcmdProjectScope::Move { .. } => HashSet::new(),
    };

    match scope {
        AcmdProjectScope::All => {
            for (fighter_name, fighter) in &project.fighters {
                scoped.fighters.insert(
                    fighter_name.clone(),
                    scoped_fighter(fighter, None, &all_retained_effects),
                );
            }
        }
        AcmdProjectScope::Move {
            fighter: selected_fighter,
            move_name: selected_move,
        } => {
            if let Some(fighter) = project.fighters.get(selected_fighter) {
                let retained_effects = fighter
                    .effect_calls_full
                    .get(selected_move)
                    .into_iter()
                    .flat_map(|calls| calls.iter())
                    .filter(|call| !call.disabled)
                    .map(|call| call.effect_name.to_ascii_lowercase())
                    .filter(|name| !name.is_empty())
                    .collect::<HashSet<_>>();
                scoped.fighters.insert(
                    selected_fighter.to_string(),
                    scoped_fighter(fighter, Some(selected_move), &retained_effects),
                );
            }
        }
    }

    // Global pins can affect an edited scoped script even when saved under another fighter.
    // Keep them visible to the exporter until it supports a safe combination; never silently
    // remove them from a source-only or partial export.
    if scoped.fighters.values().any(|fighter| fighter.scoped_acmd.iter().any(|bank| bank.edits.has_edits())) {
        for (name, fighter) in &project.fighters {
            if !fighter.live_tweaks.is_empty() {
                scoped.fighters.entry(name.clone()).or_default().live_tweaks = fighter.live_tweaks.clone();
            }
        }
    }
    scoped
}

/// Copy one fighter's ACMD fields, retaining either every move or one named move.
fn scoped_fighter(
    fighter: &FighterMod,
    selected_move: Option<&str>,
    retained_effects: &HashSet<String>,
) -> FighterMod {
    let mut scoped = fighter.clone();
    scoped.eff = None;
    if let Some(move_name) = selected_move {
        for bank in &mut scoped.scoped_acmd {
            bank.edits.retain_move(move_name);
        }
        scoped.scoped_acmd.retain(|bank| !bank.edits.is_empty());
    }
    scoped.acmd = scope_move_map(&fighter.acmd, selected_move);
    scoped.effect_calls = scope_move_map(&fighter.effect_calls, selected_move);
    scoped.effect_calls_full = scope_move_map(&fighter.effect_calls_full, selected_move);
    scoped.effect_dropped_lines = scope_move_map(&fighter.effect_dropped_lines, selected_move);
    scoped.effect_frame_residue = scope_move_map(&fighter.effect_frame_residue, selected_move);
    scoped.sound_scripts = scope_move_map(&fighter.sound_scripts, selected_move);
    scoped.expression_scripts = scope_move_map(&fighter.expression_scripts, selected_move);
    scoped.move_sources = scope_move_map(&fighter.move_sources, selected_move);
    scoped.capture_branch_warnings =
        scope_move_map(&fighter.capture_branch_warnings, selected_move);
    // The source-only ACMD exporter cannot install live cancel hooks.
    scoped.cancel_rules.clear();
    scoped.recovery_rules.clear();
    scoped.hurtbox_geometry.clear();
    if let Some(name) = selected_move {
        let motion = name.strip_prefix("0x").and_then(|hex| u64::from_str_radix(hex, 16).ok())
            .unwrap_or_else(|| hash40::hash40(&name.to_lowercase()).0);
        scoped.movement.retain(|edit| edit.motion == motion);
        scoped.self_damage.retain(|edit| edit.motion == motion);
        scoped.shieldstun.retain(|edit| edit.motion == motion);
        scoped.shield_pushback.retain(|edit| edit.motion == motion);
        scoped.attacker_hitlag.retain(|edit| edit.motion == motion);
        scoped.additional_hitstun.retain(|edit| edit.motion == motion);
        scoped.animation_speed.retain(|edit| edit.motion == motion);
    }
    scoped.live_tweaks = fighter
        .live_tweaks
        .iter()
        .filter(|tweak| retained_effects.contains(&tweak.effect_name.to_ascii_lowercase()))
        .cloned()
        .collect();
    scoped
}

fn scope_move_map<V: Clone>(
    source: &HashMap<String, V>,
    selected_move: Option<&str>,
) -> HashMap<String, V> {
    source
        .iter()
        .filter(|(move_name, _)| {
            selected_move.is_none_or(|selected| move_name.as_str() == selected)
        })
        .map(|(move_name, value)| (move_name.clone(), value.clone()))
        .collect()
}

impl Default for ModProjectFile {
    fn default() -> Self {
        Self {
            version: PROJECT_VERSION,
            name: "unnamed_mod".into(),
            fighters: HashMap::new(),
            roster: RosterMod::default(),
        }
    }
}

impl ModProjectFile {
    /// Deliberately does not consult `effect_dropped_lines`. It is a note about what an export
    /// would lose, not an edit, so a project holding only that has nothing to build and must
    /// still count as empty — otherwise "No edits to export yet" turns into an export that
    /// produces no files.
    pub fn is_empty(&self) -> bool {
        self.fighters.values().all(|f| {
            !f.scoped_acmd.iter().any(|bank| bank.edits.has_edits())
                && f.acmd.is_empty()
                && f.effect_calls.values().all(|v| v.is_empty())
                && f.effect_calls_full.values().all(|v| v.is_empty())
                // An empty category script is an explicit replacement: it means the user
                // removed every call and wants the generated plugin to silence the stock
                // category. The map's presence, not the statement count, carries that intent.
                && f.sound_scripts.is_empty()
                && f.expression_scripts.is_empty()
                && f.eff.as_ref().map(|e| e.is_empty()).unwrap_or(true)
                && f.live_tweaks.is_empty()
                && f.cancel_rules.is_empty()
                && f.recovery_rules.is_empty()
                && f.hurtbox_geometry.is_empty()
                && f.movement.is_empty()
                && f.self_damage.is_empty()
                && f.shieldstun.is_empty()
                && f.shield_pushback.is_empty()
                && f.attacker_hitlag.is_empty()
                && f.additional_hitstun.is_empty()
                && f.animation_speed.is_empty()
                && f.params.is_empty()
        }) && self.roster.is_empty()
    }

    /// Bring a just-loaded project up to the current version.
    ///
    /// Every v1→v3 field addition is additive and defaulted, so there is no data to move;
    /// what this does is stamp the current version so a re-export is honestly labelled, and
    /// refuse a file from a *newer* build rather than silently dropping sections it does not
    /// understand. Silently dropping is the dangerous direction: the project would reopen
    /// looking complete and re-save with the user's roster work gone.
    pub fn migrate(&mut self) -> anyhow::Result<()> {
        if self.version > PROJECT_VERSION {
            anyhow::bail!(
                "this project was saved by a newer Visionary (project version {}, this build \
                 understands {PROJECT_VERSION}). Update Visionary rather than opening it here \
                 — saving would discard whatever it contains that this build cannot read.",
                self.version
            );
        }
        if self.version < OLDEST_SUPPORTED_VERSION {
            anyhow::bail!("unsupported project version {}", self.version);
        }
        if self.version < 4 {
            // Saved with the X and Z angles in each other's place; the script text itself was
            // always right, so only the stored calls turn round.
            let swap = |call: &mut crate::data::EffectCall| call.rotation.swap(0, 2);
            for fighter in self.fighters.values_mut() {
                for edit in fighter.effect_calls.values_mut().flatten() {
                    if let crate::data::EffectCallOp::Modify(call) | crate::data::EffectCallOp::Add(call) = &mut edit.op {
                        swap(call);
                    }
                    if let Some(call) = edit.pristine.as_mut() {
                        swap(call);
                    }
                }
                fighter.effect_calls_full.values_mut().flatten().for_each(swap);
            }
        }
        if self.version < 17 {
            // Identical V16 costume rules can be consolidated. Different values
            // cannot be widened safely without an explicit decision.
            for (fighter, edits) in &mut self.fighters {
                let mut merged: Vec<MovementEdit> = Vec::new();
                for edit in &edits.movement {
                    if let Some(previous) = merged.iter().find(|e|
                        e.binding == edit.binding && e.motion == edit.motion)
                    {
                        if previous.points != edit.points || previous.native != edit.native
                            || previous.cape_timing != edit.cape_timing || previous.control_tuning != edit.control_tuning {
                            anyhow::bail!("conflicting V16 movement edits for {fighter}, motion {:#x}; resolve in V16 before upgrading", edit.motion);
                        }
                    } else {
                        merged.push(edit.clone());
                    }
                }
                edits.movement = merged;
            }
        }
        fn restore_bare(
            records: &mut HashMap<String, EditRecord>,
            sources: &HashMap<String, MoveSourceSnapshot>,
        ) {
            for (name, record) in records {
                if !record.hitboxes_pristine.is_empty() || !record.hitboxes.is_empty() { continue; }
                let Some(source) = sources.get(name) else { continue };
                let script = crate::acmd::parse_acmd_script(&source.body);
                crate::app::restore_bare_rows(record, &script, &script.editor_hitboxes());
            }
        }
        for fighter in self.fighters.values_mut() {
            restore_bare(&mut fighter.acmd, &fighter.move_sources);
            for bank in &mut fighter.scoped_acmd {
                restore_bare(&mut bank.edits.acmd, &bank.edits.move_sources);
            }
        }
        self.version = PROJECT_VERSION;
        Ok(())
    }
}

/// Character select screen edits.
///
/// Every map here is **sparse** and keyed by [`crate::roster::RosterKey`], a stable string.
/// Sparse because two mods editing different parts of the roster must merge, and a whole-file
/// copy of `ui_chara_db` cannot; stable-keyed because the index an entry sits at is rebuilt on
/// every rescan and a positional key would silently retarget after installing a mod.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RosterMod {
    #[serde(default, skip_serializing_if = "MechanicsConfig::is_empty")]
    pub mechanics: MechanicsConfig,
    /// Desired character select position, for entries the user moved.
    ///
    /// `i8` because that is the width of the `disp_order` field it is written into; a wider
    /// type here would let the editor hold a position the file cannot store.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub order: std::collections::BTreeMap<crate::roster::RosterKey, i8>,
    /// Display-name overrides (shorthand: one string writes chr0/chr1/chr2 together).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub names: std::collections::BTreeMap<crate::roster::RosterKey, String>,
    /// Per-label name overrides: when present, these replace the corresponding chrN
    /// label individually. Lets the user edit all three `nam_chr{0,1,2}` strings
    /// independently instead of being forced to keep them in sync.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub name_variants: std::collections::BTreeMap<crate::roster::RosterKey, NameVariants>,
    /// Per-costume display names for a fighter's individual slots (c00..c255),
    /// even when those costumes are not separate roster cells. This is what lets
    /// a vanilla fighter's alt costumes each carry their own name while the CSS
    /// entry remains one.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub per_costume_names:
        std::collections::BTreeMap<String, std::collections::BTreeMap<u8, String>>,
    /// Entries this project created from nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authored: Vec<AuthoredEntry>,
    /// Entries hidden from the character select screen.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub hidden: std::collections::BTreeSet<crate::roster::RosterKey>,
    /// UI image overrides: RosterKey -> (image kind -> replacement).
    ///
    /// `kind` is the portrait set name (`chara_0`, `chara_1`, `chara_2`, `stock_90`, …)
    /// and the value records the PNG the user picked plus gamma toggles. Stored
    /// per entry so each character's images are editable independently.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub ui_images: std::collections::BTreeMap<
        crate::roster::RosterKey,
        std::collections::BTreeMap<String, UiImageOverride>,
    >,
    /// Per-entry overrides for `ui_chara_db` fields beyond `disp_order`/`can_select`
    /// (which live in `order`/`hidden`). Lets the user edit everything about a
    /// roster row — `color_num`, etc. — without touching the file copy.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub chara_overrides: std::collections::BTreeMap<crate::roster::RosterKey, CharaOverrides>,
}

impl RosterMod {
    pub fn is_empty(&self) -> bool {
        self.mechanics.is_empty() && self.file_edits_empty()
    }

    pub fn file_edits_empty(&self) -> bool {
        self.order.is_empty()
            && self.names.is_empty()
            && self.name_variants.is_empty()
            && self.per_costume_names.is_empty()
            && self.authored.is_empty()
            && self.hidden.is_empty()
            && self.ui_images.is_empty()
            && self.chara_overrides.is_empty()
    }
}

#[path = "../plugins/slight_replica/src/slight/wavedash_config.rs"]
pub mod wavedash_config;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MechanicsConfig {
    pub ledge_hogging: bool,
    pub global: wavedash_config::Settings,
    pub fighters: std::collections::BTreeMap<String, wavedash_config::Settings>,
}

impl MechanicsConfig {
    pub fn is_empty(&self) -> bool {
        !self.ledge_hogging && self.global == Default::default() && self.fighters.is_empty()
    }

    pub fn edit_count(&self) -> usize {
        usize::from(self.ledge_hogging) + usize::from(self.global != Default::default()) + self.fighters.len()
    }

    pub fn wire(&self) -> wavedash_config::Snapshot {
        wavedash_config::Snapshot {
            ledge_hogging: self.ledge_hogging,
            global: self.global,
            fighters: self.fighters.iter().filter_map(|(name, settings)| {
                crate::app::fighter_kind_id(name).map(|kind| (kind, *settings))
            }).collect(),
        }
    }
}

#[cfg(test)]
#[path = "mod_project_validation_tests.rs"]
mod validation_tests;

#[cfg(test)]
mod mechanics_tests {
    use super::*;

    #[test]
    fn global_ledge_hogging_persists_without_file_edits() {
        let mut roster: RosterMod = serde_json::from_str("{}").unwrap();
        assert!(!roster.mechanics.ledge_hogging);
        roster.mechanics.ledge_hogging = true;
        assert!(!roster.is_empty());
        assert!(roster.file_edits_empty());
        assert_eq!(roster.mechanics.edit_count(), 1);
        let loaded: RosterMod = serde_json::from_str(&serde_json::to_string(&roster).unwrap()).unwrap();
        assert_eq!(roster, loaded);
        assert!(loaded.mechanics.wire().ledge_hogging);
        assert!(!loaded.mechanics.wire().active());
    }

    #[test]
    fn mechanics_persist_and_old_rosters_are_vanilla() {
        let mut roster: RosterMod = serde_json::from_str("{}").unwrap();
        assert!(roster.is_empty());
        roster.mechanics.global.traction_percent = 50;
        roster.mechanics.fighters.insert("buddy".into(), Default::default());
        assert!(!roster.is_empty());
        assert!(roster.file_edits_empty());
        assert_eq!(roster.mechanics.edit_count(), 2);
        let saved = serde_json::to_string(&roster).unwrap();
        let loaded: RosterMod = serde_json::from_str(&saved).unwrap();
        assert_eq!(roster, loaded);
        assert_eq!(loaded.mechanics.wire().for_kind(84).traction_percent, 100);
        assert_eq!(loaded.mechanics.wire().for_kind(0).traction_percent, 50);
    }
}

/// Per-label name overrides for one roster entry.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NameVariants {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chr0: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chr1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chr2: Option<String>,
}

impl NameVariants {
    pub fn is_empty(&self) -> bool {
        self.chr0.is_none() && self.chr1.is_none() && self.chr2.is_none()
    }
}

/// One UI portrait / stock / result image replacement.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UiImageOverride {
    /// Filesystem path to the PNG the user picked.
    pub png_path: String,
    /// Apply gamma 2.2 correction when rendering the preview (brighten).
    #[serde(default)]
    pub gamma_render: bool,
    /// Apply inverse gamma when encoding to BNTX (darken/linearise).
    #[serde(default)]
    pub gamma_upload: bool,
}

/// Sparse overrides for fields of a `ui_chara_db` row.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CharaOverrides {
    /// How many costume slots the CSS offers for this character.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_num: Option<u8>,
    /// Save slot, when the user wants to move it independently of display order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_no: Option<i8>,
}

/// A character this project added to the roster.
///
/// Backed by a costume slot on `donor`; see `docs/roster/PLAN.md` for why a slot clone rather
/// than a new engine fighter ID. The scaffold deliberately records *where the user's files go*
/// rather than copying the donor's, so "did my model get picked up" is answerable.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuthoredEntry {
    /// Stable key, `"<donor>#c<NN>"` of the first slot.
    pub key: crate::roster::RosterKey,
    pub donor: String,
    /// First (primary) slot. Kept for every project written before multi-slot
    /// characters existed; [`AuthoredEntry::all_slots`] is what new code reads.
    pub slot: u8,
    /// Additional slots beyond [`AuthoredEntry::slot`]. Empty for every
    /// single-slot character, so old projects load unchanged. A new character
    /// with 8 skins holds all 8 here as primary + 7 additional.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<u8>,
    pub display_name: String,
    /// The `name_id` of the `ui_chara_db` row this entry adds. Distinct from the donor's, and
    /// what every select screen file for this character is named after.
    #[serde(default)]
    pub name_id: String,
    /// Whether the slot-gated ACMD agent has been scaffolded yet.
    #[serde(default)]
    pub moveset_scaffolded: bool,
    /// Where this character's files live on disk (the scaffold root the
    /// wizard created and imported as a mod). `None` for characters from
    /// before this was recorded — everything still works, there is just no
    /// folder to reveal. Optional so old projects load unchanged.
    #[serde(default)]
    pub files_root: Option<std::path::PathBuf>,
}

impl AuthoredEntry {
    /// Every costume slot this character owns, ascending and de-duplicated:
    /// the primary [`AuthoredEntry::slot`] plus [`AuthoredEntry::slots`].
    pub fn all_slots(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + self.slots.len());
        out.push(self.slot);
        out.extend(self.slots.iter().copied());
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Sparse parameter edits for one fighter.
///
/// Keyed by the param file's **game-relative** path and then by a dotted path scoped to this
/// fighter's part of that file. The traits proper live in one shared file that is not under any
/// fighter directory — `fighter/common/param/fighter_param.prc` holds a `fighter_param_table`
/// with one row per fighter, keyed by `fighter_kind` — so a path here is relative to this
/// fighter's row (`"weight"`), not to the file root.
///
/// Sparse for the same reason the ACMD edit log is, and more urgently: `fighter_param.prc` is a
/// single file shared by every fighter in the game, so a whole-file copy from one mod would
/// overwrite every other mod's fighter. It would also pin values from whatever base file
/// happened to be installed when the edit was made.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ParamMod {
    #[serde(default, flatten)]
    pub files: std::collections::BTreeMap<String, std::collections::BTreeMap<String, ParamValue>>,
}

impl ParamMod {
    pub fn is_empty(&self) -> bool {
        self.files.values().all(|fields| fields.is_empty())
    }

    pub fn field_count(&self) -> usize {
        self.files.values().map(|fields| fields.len()).sum()
    }
}

/// One edited parameter value, carrying the prc type it must be written back as.
///
/// The type is stored rather than inferred on write: `prc` files are typed, and writing a
/// float into a field the game reads as an int produces a file that loads and behaves wrongly
/// rather than one that fails.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    Bool(bool),
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    Float(f32),
    Hash(u64),
}

/// All move-local ACMD data travels together when switching logical characters.
/// Fighter-wide parameters, EFF resources, cancels and global pins are not part of this bank.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AcmdEdits {
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub acmd: HashMap<String, EditRecord>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub effect_calls: HashMap<String, Vec<EffectCallEdit>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub effect_calls_full: HashMap<String, Vec<crate::data::EffectCall>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub effect_dropped_lines: HashMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub effect_frame_residue: HashMap<String, std::collections::BTreeMap<u32, Vec<String>>>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub sound_scripts: HashMap<String, crate::data::AcmdScript>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub expression_scripts: HashMap<String, crate::data::AcmdScript>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub capture_branch_warnings: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub move_sources: HashMap<String, MoveSourceSnapshot>,
}

impl AcmdEdits {
    pub fn has_edits(&self) -> bool {
        !self.acmd.is_empty()
            || self.effect_calls.values().any(|edits| !edits.is_empty())
            || !self.effect_calls_full.is_empty()
            || !self.sound_scripts.is_empty()
            || !self.expression_scripts.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.acmd.is_empty()
            && self.effect_calls.is_empty()
            && self.effect_calls_full.is_empty()
            && self.effect_dropped_lines.is_empty()
            && self.effect_frame_residue.is_empty()
            && self.sound_scripts.is_empty()
            && self.expression_scripts.is_empty()
            && self.capture_branch_warnings.is_empty()
            && self.move_sources.is_empty()
    }

    pub fn take_from_fighter(fighter: &mut FighterMod) -> Self {
        Self {
            acmd: std::mem::take(&mut fighter.acmd),
            effect_calls: std::mem::take(&mut fighter.effect_calls),
            effect_calls_full: std::mem::take(&mut fighter.effect_calls_full),
            effect_dropped_lines: std::mem::take(&mut fighter.effect_dropped_lines),
            effect_frame_residue: std::mem::take(&mut fighter.effect_frame_residue),
            sound_scripts: std::mem::take(&mut fighter.sound_scripts),
            expression_scripts: std::mem::take(&mut fighter.expression_scripts),
            capture_branch_warnings: std::mem::take(&mut fighter.capture_branch_warnings),
            move_sources: std::mem::take(&mut fighter.move_sources),
        }
    }

    pub fn put_into_fighter(self, fighter: &mut FighterMod) {
        fighter.acmd = self.acmd;
        fighter.effect_calls = self.effect_calls;
        fighter.effect_calls_full = self.effect_calls_full;
        fighter.effect_dropped_lines = self.effect_dropped_lines;
        fighter.effect_frame_residue = self.effect_frame_residue;
        fighter.sound_scripts = self.sound_scripts;
        fighter.expression_scripts = self.expression_scripts;
        fighter.capture_branch_warnings = self.capture_branch_warnings;
        fighter.move_sources = self.move_sources;
    }

    fn retain_move(&mut self, selected: &str) {
        self.acmd.retain(|name, _| name == selected);
        self.effect_calls.retain(|name, _| name == selected);
        self.effect_calls_full.retain(|name, _| name == selected);
        self.effect_dropped_lines.retain(|name, _| name == selected);
        self.effect_frame_residue.retain(|name, _| name == selected);
        self.sound_scripts.retain(|name, _| name == selected);
        self.expression_scripts.retain(|name, _| name == selected);
        self.capture_branch_warnings.retain(|name, _| name == selected);
        self.move_sources.retain(|name, _| name == selected);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScopedAcmdEdits {
    pub binding: crate::cancel_rules::CancelBinding,
    pub edits: AcmdEdits,
}

/// Exact saved bindings, not only RosterKey, distinguish banks. A moved or renamed
/// character never silently adopts an earlier bank. Duplicate identical owners are
/// refused rather than choosing the last one and losing the other.
pub fn take_acmd_bank(
    banks: &mut Vec<ScopedAcmdEdits>,
    binding: &crate::cancel_rules::CancelBinding,
) -> Option<AcmdEdits> {
    let mut found = banks.iter().enumerate().filter(|(_, bank)| &bank.binding == binding);
    let first = found.next().map(|(index, _)| index);
    if found.next().is_some() {
        return None;
    }
    Some(first.map(|index| banks.remove(index).edits).unwrap_or_default())
}

/// Live, move-wide override; the native game owns the multiplier when this edit is absent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShieldstunEdit {
    pub binding: crate::cancel_rules::CancelBinding,
    pub motion: u64,
    pub multiplier: f32,
}

impl ShieldstunEdit {
    pub fn wire(&self) -> Option<crate::game_link::HitboxRuleWire> {
        use crate::game_link::{HbOverridesWire, HitboxRuleWire, CAT_SHIELDSTUN};
        let slots = &self.binding.scope.slots;
        if self.motion == 0 || self.motion > 0xffffffffff
            || slots.is_empty() || !slots.windows(2).all(|pair| pair[0] < pair[1])
            || !self.multiplier.is_finite() || !(0.1..=100.0).contains(&self.multiplier)
        {
            return None;
        }
        Some(HitboxRuleWire {
            motion: self.motion, category: CAT_SHIELDSTUN, hitbox_id: None,
            suppress: false, frame_start: None, frame_end: None,
            overrides: Some(HbOverridesWire { atk_mod_value: Some(self.multiplier), ..Default::default() }),
            inject: None, func: None,
        })
    }
}

/// Live, move-wide scale of the defender's native horizontal guard recoil.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShieldPushbackEdit {
    pub binding: crate::cancel_rules::CancelBinding,
    pub motion: u64,
    pub multiplier: f32,
}

impl ShieldPushbackEdit {
    pub fn wire(&self) -> Option<crate::game_link::HitboxRuleWire> {
        use crate::game_link::{HbOverridesWire, HitboxRuleWire, CAT_SHIELD_PUSHBACK};
        let slots = &self.binding.scope.slots;
        if self.motion == 0 || self.motion > 0xffffffffff
            || slots.is_empty() || !slots.windows(2).all(|pair| pair[0] < pair[1])
            || !self.multiplier.is_finite() || !(0.0..=100.0).contains(&self.multiplier)
        {
            return None;
        }
        Some(HitboxRuleWire {
            motion: self.motion, category: CAT_SHIELD_PUSHBACK, hitbox_id: None,
            suppress: false, frame_start: None, frame_end: None,
            overrides: Some(HbOverridesWire { atk_mod_value: Some(self.multiplier), ..Default::default() }),
            inject: None, func: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimationSpeedRange {
    pub start: u32,
    pub end: u32,
    pub speed: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimationSpeedEdit {
    pub binding: crate::cancel_rules::CancelBinding,
    pub motion: u64,
    pub ranges: Vec<AnimationSpeedRange>,
}

impl AnimationSpeedEdit {
    pub fn valid(&self) -> bool {
        let slots = &self.binding.scope.slots;
        self.motion != 0 && self.motion <= 0xffffffffff
            && !slots.is_empty() && slots.windows(2).all(|pair| pair[0] < pair[1])
            && !self.ranges.is_empty() && self.ranges.len() <= 2048
            && self.ranges.iter().all(|range| {
                range.start >= 1 && range.start <= range.end && range.end <= 100_000
                    && range.speed.is_finite() && (0.1..=10.0).contains(&range.speed)
            })
            && self.ranges.windows(2).all(|pair| pair[0].end < pair[1].start)
    }
}

/// Additional reaction-frame override for a native or uniquely added attack phase.
fn is_false(value: &bool) -> bool { !*value }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdditionalHitstunEdit {
    #[serde(default)]
    pub absolute: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub injected: bool,
    pub binding: crate::cancel_rules::CancelBinding,
    pub motion: u64,
    pub hitbox_id: u32,
    pub active_start: u32,
    pub active_end: u32,
    pub source_attack: [f32; 5],
    pub frames: f32,
}

impl AdditionalHitstunEdit {
    pub(crate) fn supports_absolute(motion: u64) -> bool {
        ["throw_lw", "throw_f", "throw_b", "throw_hi"].iter()
            .any(|name| hash40::hash40(name).0 == motion)
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.absolute == other.absolute && self.motion == other.motion && self.hitbox_id == other.hitbox_id
            && ((!self.injected && !other.injected && self.source_attack == other.source_attack)
                || (self.active_start <= other.active_end && other.active_start <= self.active_end))
    }

    pub fn wire(&self) -> Option<crate::game_link::HitboxRuleWire> {
        use crate::game_link::{HbOverridesWire, HitboxRuleWire, CAT_ADDITIONAL_HITSTUN};
        let slots = &self.binding.scope.slots;
        if self.motion == 0 || self.motion > 0xffffffffff
            || slots.is_empty() || !slots.windows(2).all(|pair| pair[0] < pair[1])
            || self.hitbox_id >= 8 || self.active_start > self.active_end || self.active_start > 100_000
            || (self.active_end > 100_000 && !(self.absolute && self.active_end == u32::MAX))
            || (self.absolute && (self.hitbox_id != 0 || !Self::supports_absolute(self.motion)))
            || (self.injected && (self.absolute || self.active_start == 0 || self.active_end >= 9999))
            || !self.source_attack.iter().all(|value| value.is_finite())
            || !self.frames.is_finite() || !(-40.0..=60.0).contains(&self.frames)
            || (self.frames * 2.0).fract() != 0.0
        { return None; }
        Some(HitboxRuleWire {
            motion: self.motion, category: CAT_ADDITIONAL_HITSTUN,
            hitbox_id: Some(self.hitbox_id as u64), suppress: false,
            frame_start: self.injected.then(|| crate::data::script_to_motion_frame(self.active_start)),
            frame_end: self.injected.then(|| crate::data::script_to_motion_frame(self.active_end) + 1.0),
            overrides: Some(HbOverridesWire {
                source_attack: (!self.injected).then_some(self.source_attack),
                atk_mod_value: Some(self.frames), ..Default::default()
            }),
            inject: None, func: Some(if self.injected { "ATTACK_INJECTED" }
                else if self.absolute { "ATTACK_ABS" } else { "ATTACK" }.into()),
        })
    }
}

/// Independent absolute attacker multiplier; the native ACMD hitlag remains the victim/shared value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttackerHitlagEdit {
    #[serde(default, skip_serializing_if = "is_false")]
    pub injected: bool,
    pub binding: crate::cancel_rules::CancelBinding,
    pub motion: u64,
    pub hitbox_id: u32,
    pub active_start: u32,
    pub active_end: u32,
    pub multiplier: f32,
}

impl AttackerHitlagEdit {
    pub fn overlaps(&self, other: &Self) -> bool {
        self.motion == other.motion && self.hitbox_id == other.hitbox_id
            && self.active_start <= other.active_end && other.active_start <= self.active_end
    }

    pub fn wire(&self) -> Option<crate::game_link::HitboxRuleWire> {
        use crate::game_link::{HbOverridesWire, HitboxRuleWire, CAT_ATTACKER_HITLAG};
        let slots = &self.binding.scope.slots;
        if self.motion == 0 || self.motion > 0xffffffffff
            || slots.is_empty() || !slots.windows(2).all(|pair| pair[0] < pair[1])
            || self.hitbox_id >= 8 || self.active_start > self.active_end
            || self.active_end > 100_000
            || (self.injected && (self.active_start == 0 || self.active_end >= 9999))
            || !self.multiplier.is_finite() || !(0.0..=5.0).contains(&self.multiplier)
        {
            return None;
        }
        Some(HitboxRuleWire {
            motion: self.motion, category: CAT_ATTACKER_HITLAG,
            hitbox_id: Some(self.hitbox_id as u64), suppress: false,
            frame_start: Some(if self.injected { crate::data::script_to_motion_frame(self.active_start) }
                else { (crate::data::script_to_motion_frame(self.active_start) - 0.5).max(0.0) }),
            frame_end: Some(crate::data::script_to_motion_frame(self.active_end)
                + if self.injected { 1.0 } else { 0.5 }),
            overrides: Some(HbOverridesWire { atk_mod_value: Some(self.multiplier), ..Default::default() }),
            inject: None, func: self.injected.then(|| "ATTACK_INJECTED".into()),
        })
    }
}

#[cfg(test)]
mod additional_hitstun_tests {
    use super::*;

    #[test]
    fn absolute_wire_is_distinct_and_legacy_edits_default_to_attack() {
        let mut edit = AdditionalHitstunEdit {
            injected: false,
            absolute: true,
            binding: crate::cancel_rules::CancelBinding {
                scope: crate::roster::edit_scope::EditScope {
                    key: crate::roster::RosterKey::fighter("marth"),
                    fighter: "marth".into(), slots: vec![0],
                },
                authored_name_id: None,
            },
            motion: hash40::hash40("throw_lw").0, hitbox_id: 0,
            active_start: 1, active_end: u32::MAX,
            source_attack: [4.0, 100.0, 80.0, 0.0, 50.0], frames: 40.0,
        };
        for fighter in ["marth", "mario", "koopa", "gaogaen", "trail"] {
            edit.binding.scope.key = crate::roster::RosterKey::fighter(fighter);
            edit.binding.scope.fighter = fighter.into();
            for slots in [vec![0], vec![8, 15, 20]] {
                edit.binding.scope.slots = slots;
                for motion in ["throw_lw", "throw_f", "throw_b", "throw_hi"] {
                    edit.motion = hash40::hash40(motion).0;
                    assert_eq!(edit.wire().unwrap().func.as_deref(), Some("ATTACK_ABS"));
                }
            }
        }
        let mut json = serde_json::to_value(&edit).unwrap();
        json.as_object_mut().unwrap().remove("absolute");
        let legacy: AdditionalHitstunEdit = serde_json::from_value(json).unwrap();
        assert!(!legacy.absolute && !legacy.injected && !legacy.overlaps(&edit));
        edit.hitbox_id = 1;
        assert!(edit.wire().is_none());
        edit.hitbox_id = 0;
        edit.motion = hash40::hash40("attack_air_hi").0;
        assert!(edit.wire().is_none());
    }

    #[test]
    fn native_hitstun_values_are_scoped_bounded_and_saved() {
        let mut edit = AdditionalHitstunEdit {
            injected: false,
            absolute: false,
            binding: crate::cancel_rules::CancelBinding {
                scope: crate::roster::edit_scope::EditScope {
                    key: crate::roster::RosterKey::fighter("marth"),
                    fighter: "marth".into(), slots: vec![0, 1],
                },
                authored_name_id: None,
            },
            motion: hash40::hash40("attack_s3_s").0,
            hitbox_id: 2, active_start: 8, active_end: 11,
            source_attack: [12.0, 361.0, 85.0, 0.0, 55.0], frames: 2.5,
        };
        let mut project = ModProjectFile::default();
        project.fighters.entry("marth".into()).or_default().additional_hitstun.push(edit.clone());
        assert!(!project.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let restored: ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.fighters["marth"].additional_hitstun, vec![edit.clone()]);
        let rule = edit.wire().unwrap();
        assert_eq!(rule.category, crate::game_link::CAT_ADDITIONAL_HITSTUN);
        assert_eq!(rule.hitbox_id, Some(2));
        assert_eq!(rule.frame_start, None);
        let values = rule.overrides.unwrap();
        assert_eq!(values.atk_mod_value, Some(2.5));
        assert_eq!(values.source_attack, Some(edit.source_attack));
        let mut added = edit.clone();
        added.injected = true;
        added.source_attack = [0.0; 5];
        let wire = added.wire().unwrap();
        assert_eq!(wire.func.as_deref(), Some("ATTACK_INJECTED"));
        assert_eq!((wire.frame_start, wire.frame_end), (Some(7.0), Some(11.0)));
        assert_eq!(wire.overrides.unwrap().source_attack, None);
        let decoded: AdditionalHitstunEdit = serde_json::from_value(serde_json::to_value(&added).unwrap()).unwrap();
        assert_eq!(decoded, added);
        added.absolute = true;
        assert!(added.wire().is_none());
        for value in [-40.0, -5.0, 0.0, 2.5, 60.0] {
            edit.frames = value;
            assert!(edit.wire().is_some());
        }
        for value in [-40.5, 60.5, 2.25, f32::NAN, f32::INFINITY] {
            edit.frames = value;
            assert!(edit.wire().is_none());
        }
        edit.frames = 0.0;
        edit.hitbox_id = 8;
        assert!(edit.wire().is_none());
        edit.hitbox_id = 2;
        let mut late = edit.clone();
        late.active_start = 20;
        late.active_end = 24;
        assert!(edit.overlaps(&late), "identical source signatures cannot be distinguished");
        late.source_attack[0] += 1.0;
        assert!(!edit.overlaps(&late));
        let old: FighterMod = serde_json::from_str("{}").unwrap();
        assert!(old.additional_hitstun.is_empty());
    }
}

#[cfg(test)]
mod attacker_hitlag_tests {
    use super::*;

    #[test]
    fn attacker_hitlag_is_saved_scoped_and_validated() {
        let mut edit = AttackerHitlagEdit {
            injected: false,
            binding: crate::cancel_rules::CancelBinding {
                scope: crate::roster::edit_scope::EditScope {
                    key: crate::roster::RosterKey::fighter("marth"),
                    fighter: "marth".into(), slots: vec![0, 1],
                },
                authored_name_id: None,
            },
            motion: hash40::hash40("attack_s3_s").0,
            hitbox_id: 2, active_start: 8, active_end: 11,
            multiplier: 0.0,
        };
        let mut project = ModProjectFile::default();
        project.fighters.entry("marth".into()).or_default().attacker_hitlag.push(edit.clone());
        assert!(!project.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let restored: ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.fighters["marth"].attacker_hitlag, vec![edit.clone()]);
        let rule = edit.wire().unwrap();
        assert_eq!(rule.category, crate::game_link::CAT_ATTACKER_HITLAG);
        assert_eq!(rule.hitbox_id, Some(2));
        assert_eq!(rule.frame_start, Some(6.5));
        assert_eq!(rule.frame_end, Some(10.5));
        assert_eq!(rule.overrides.unwrap().atk_mod_value, Some(0.0));
        let mut added = edit.clone();
        added.injected = true;
        let wire = added.wire().unwrap();
        assert_eq!(wire.func.as_deref(), Some("ATTACK_INJECTED"));
        assert_eq!((wire.frame_start, wire.frame_end), (Some(7.0), Some(11.0)));
        let decoded: AttackerHitlagEdit = serde_json::from_value(serde_json::to_value(&added).unwrap()).unwrap();
        assert_eq!(decoded, added);
        assert!(serde_json::to_value(&edit).unwrap().get("injected").is_none());
        for value in [0.5, 1.25, 5.0] {
            edit.multiplier = value;
            assert!(edit.wire().is_some());
        }
        for value in [-1.0, 5.01, f32::NAN, f32::INFINITY] {
            edit.multiplier = value;
            assert!(edit.wire().is_none());
        }
        edit.multiplier = 1.0;
        edit.hitbox_id = 8;
        assert!(edit.wire().is_none());
        edit.hitbox_id = 2;
        edit.active_end = 7;
        assert!(edit.wire().is_none());
        let mut early = edit.clone();
        early.active_start = 9;
        early.active_end = 23;
        let mut late = early.clone();
        late.active_start = 34;
        late.active_end = 34;
        assert!(!early.overlaps(&late));
        late.active_start = 23;
        assert!(early.overlaps(&late));
        let old: FighterMod = serde_json::from_str("{}").unwrap();
        assert!(old.attacker_hitlag.is_empty());
    }
}

#[cfg(test)]
mod shieldstun_tests {
    use super::*;

    #[test]
    fn shieldstun_is_saved_and_has_a_bounded_move_wide_wire_rule() {
        let mut edit = ShieldstunEdit {
            binding: crate::cancel_rules::CancelBinding {
                scope: crate::roster::edit_scope::EditScope {
                    key: crate::roster::RosterKey::fighter("mario"),
                    fighter: "mario".into(), slots: vec![0, 1],
                },
                authored_name_id: None,
            },
            motion: hash40::hash40("attack_s3_s").0,
            multiplier: 2.0,
        };
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().shieldstun.push(edit.clone());
        assert!(!project.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let restored: ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.fighters["mario"].shieldstun, vec![edit.clone()]);
        let rule = edit.wire().unwrap();
        assert_eq!(rule.category, crate::game_link::CAT_SHIELDSTUN);
        assert!(rule.hitbox_id.is_none() && rule.frame_start.is_none() && rule.frame_end.is_none());
        assert_eq!(rule.overrides.unwrap().atk_mod_value, Some(2.0));
        for value in [0.1, 5.0, 10.0, 100.0] {
            edit.multiplier = value;
            assert_eq!(edit.wire().unwrap().overrides.unwrap().atk_mod_value, Some(value));
        }
        for value in [f32::NAN, f32::INFINITY, 0.0, 0.09, 100.1] {
            edit.multiplier = value;
            assert!(edit.wire().is_none());
        }
        edit.multiplier = 1.0;
        edit.binding.scope.slots = vec![0, 0];
        assert!(edit.wire().is_none());
    }

    #[test]
    fn shield_pushback_is_saved_and_has_a_bounded_move_wide_wire_rule() {
        let mut edit = ShieldPushbackEdit {
            binding: crate::cancel_rules::CancelBinding {
                scope: crate::roster::edit_scope::EditScope {
                    key: crate::roster::RosterKey::fighter("mario"),
                    fighter: "mario".into(), slots: vec![0, 1],
                },
                authored_name_id: None,
            },
            motion: hash40::hash40("attack_s3_s").0,
            multiplier: 2.0,
        };
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().shield_pushback.push(edit.clone());
        assert!(!project.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let restored: ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.fighters["mario"].shield_pushback, vec![edit.clone()]);
        let rule = edit.wire().unwrap();
        assert_eq!(rule.category, crate::game_link::CAT_SHIELD_PUSHBACK);
        assert!(rule.hitbox_id.is_none() && rule.frame_start.is_none() && rule.frame_end.is_none());
        assert_eq!(rule.overrides.unwrap().atk_mod_value, Some(2.0));
        for value in [0.0, 0.1, 5.0, 10.0, 100.0] {
            edit.multiplier = value;
            assert_eq!(edit.wire().unwrap().overrides.unwrap().atk_mod_value, Some(value));
        }
        for value in [f32::NAN, f32::INFINITY, -0.01, 100.1] {
            edit.multiplier = value;
            assert!(edit.wire().is_none());
        }
        edit.multiplier = 1.0;
        edit.binding.scope.slots = vec![0, 0];
        assert!(edit.wire().is_none());
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovementEdit {
    pub binding: crate::cancel_rules::CancelBinding,
    pub motion: u64,
    #[serde(alias = "point", deserialize_with = "deserialize_movement_points")]
    pub points: Vec<crate::movement_trial_model::Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native: Vec<crate::movement_native::ParamEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cape_timing: Option<crate::movement_native::CapeTiming>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_tuning: Option<crate::movement_native::ControlTuning>,
}

// V16/V17 serialized a single point. Preserve its settings as the first event.
fn deserialize_movement_points<'de, D: serde::Deserializer<'de>>(d: D)
    -> Result<Vec<crate::movement_trial_model::Point>, D::Error>
{
    use crate::movement_trial_model::Point;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SavedPoints { Many(Vec<Point>), One(Point) }
    Ok(match SavedPoints::deserialize(d)? {
        SavedPoints::Many(points) => points,
        SavedPoints::One(point) => vec![point],
    })
}

impl MovementEdit {
    pub fn valid(&self) -> bool {
        let Some(kind) = crate::app::fighter_kind_id(&self.binding.scope.fighter) else { return false; };
        (!self.points.is_empty() || !self.native.is_empty() || self.cape_timing.is_some() || self.control_tuning.is_some())
            && self.control_tuning.is_none_or(|t| t.valid(kind, self.motion) && t != crate::movement_native::ControlTuning::STOCK)
            && self.cape_timing.is_none_or(|t| t.valid(kind, self.motion)
                && t != crate::movement_native::CapeTiming::STOCK && self.points.is_empty())
            && (self.points.is_empty() || crate::movement_trial_model::valid_points(&self.points))
            && (crate::movement_trial_model::fall_cap_supported(kind, self.motion)
                || self.points.iter().all(|p| p.fall_speed_cap.is_none()))
            && (crate::movement_trial_model::horizontal_brake_supported(self.motion)
                || self.points.iter().all(|p| p.horizontal_brake.is_none()))
            && crate::movement_native::valid_edits(kind, self.motion, &self.native)
            && crate::movement_trial_model::valid_motion(self.motion)
            && !self.binding.scope.slots.is_empty()
            && self.binding.scope.slots.windows(2).all(|pair| pair[0] < pair[1])
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FighterMod {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub movement: Vec<MovementEdit>,
    /// Live hurtbox edits with exact logical character and costume ownership.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hurtbox_geometry: Vec<(crate::cancel_rules::CancelBinding, crate::game_link::HurtboxGeometryWire)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub self_damage: Vec<crate::self_damage::Edit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shieldstun: Vec<ShieldstunEdit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shield_pushback: Vec<ShieldPushbackEdit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attacker_hitlag: Vec<AttackerHitlagEdit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_hitstun: Vec<AdditionalHitstunEdit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation_speed: Vec<AnimationSpeedEdit>,
    /// Independent ACMD banks; the historical maps below remain unassigned until
    /// the user explicitly moves them to a verified character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scoped_acmd: Vec<ScopedAcmdEdits>,
    #[serde(default)]
    pub display: String,
    /// Costume slots this fighter's edits belong to, when they belong to a slot-add mod rather
    /// than to the fighter itself.
    ///
    /// A moveset skinned onto an existing fighter's spare slots is still, to the game, that
    /// fighter — installing its scripts unscoped replaces the move on every costume, so the
    /// vanilla character stops working. Smashline scopes an agent with `set_costume`, and this
    /// is the list the export passes to it.
    ///
    /// Empty means the edits are the fighter's own and are installed for every costume, which
    /// is what an unscoped export has always done. `#[serde(default)]` keeps projects saved
    /// before this field loadable on exactly those terms.
    #[serde(default)]
    pub costume_slots: Vec<u8>,
    /// move name → hitbox/script edit (the hitbox editor's existing edit-log record)
    #[serde(default)]
    pub acmd: HashMap<String, EditRecord>,
    /// move name → effect-call (spawn) edits
    #[serde(default)]
    pub effect_calls: HashMap<String, Vec<EffectCallEdit>>,
    /// move name → full edited spawn list (what the exported effect script emits)
    #[serde(default)]
    pub effect_calls_full: HashMap<String, Vec<crate::data::EffectCall>>,
    /// move name → the lines the effect export throws away, as measured when the move was last
    /// read from a script.
    ///
    /// Stored rather than derived because it cannot be derived later: the export regenerates the
    /// function from `effect_calls_full`, and a line that became no call is in neither the calls
    /// nor the output. This is the only field here that changes no generated code — it exists so
    /// that exporting a reloaded project reports the same losses as the source pane does with the
    /// script open. Moves that lost nothing are left out, and `#[serde(default)]` keeps projects
    /// saved before C6c loadable; both simply report nothing, which is what they did before.
    #[serde(default)]
    pub effect_dropped_lines: HashMap<String, Vec<String>>,
    /// move name → effect lines keyed by the frame they belong to, for frames whose block held
    /// no spawn to attach them to. See [`crate::data::EffectScript::to_effect_calls_and_residue`].
    ///
    /// Stored for the same reason as `effect_dropped_lines` and derived at the same moment, but
    /// unlike that field this one **does** change generated code: the emitter writes these lines
    /// out at their frame. A project saved before E3 has none, so `#[serde(default)]` loads it
    /// and it exports exactly as it did then — the lines are dropped, and the note in
    /// `effect_dropped_lines` written by that older build still says so.
    #[serde(default)]
    pub effect_frame_residue: HashMap<String, std::collections::BTreeMap<u32, Vec<String>>>,
    /// move name → the whole edited `sound_` script (what the exported sound script emits)
    ///
    /// The whole script, not the changed calls, for the reason `effect_calls_full` is whole:
    /// an installed `sound_` function replaces the fighter's own, so a partial one would
    /// silence every call it left out. `#[serde(default)]` keeps projects saved before D1d
    /// loadable — they simply have no sounds, which is what was true when they were written.
    #[serde(default)]
    pub sound_scripts: HashMap<String, crate::data::AcmdScript>,
    /// move name → whole edited `expression_` script. Like `sound_scripts`, installing one
    /// replaces that category for the move, so the complete statement tree is stored.
    #[serde(default)]
    pub expression_scripts: HashMap<String, crate::data::AcmdScript>,
    /// move name → warning recorded when the move was loaded from one live-capture path while
    /// the cached source contained runtime branches. This is provenance, not an edit: it keeps
    /// an export from presenting an observed arm as if it were the complete source.
    #[serde(default)]
    pub capture_branch_warnings: HashMap<String, String>,
    /// move name → the merged source body and optional typed live-capture payload used to load it
    #[serde(default)]
    pub move_sources: HashMap<String, MoveSourceSnapshot>,
    /// Move name -> authored custom cancel rules, separate from vanilla behavior.
    #[serde(
        default,
        skip_serializing_if = "HashMap::is_empty",
        deserialize_with = "crate::cancel_rules::deserialize_rule_map"
    )]
    pub cancel_rules: HashMap<String, Vec<crate::cancel_rules::CancelRule>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recovery_rules: Vec<crate::recovery_rules::RecoveryEdit>,
    /// authored .eff edits for this fighter's effect file
    #[serde(default)]
    pub eff: Option<EffMod>,
    /// User-set runtime color/speed multipliers, exported as LAST_EFFECT_SET_* lines in
    /// the generated effect scripts and re-applied live on project load.
    #[serde(default)]
    pub live_tweaks: Vec<LiveTweak>,
    /// Sparse edits to this fighter's `.prc` parameter files — weight, gravity, speeds, and
    /// the rest of the fighter-wide values. Added in v3.
    #[serde(default, skip_serializing_if = "ParamMod::is_empty")]
    pub params: ParamMod,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EffMod {
    /// Source .eff path relative to the dump export root,
    /// e.g. "effect/fighter/mario/ef_mario.eff".
    pub source_rel: String,
    #[serde(default)]
    pub authored: Vec<AuthoredEdit>,
    /// Emitter sets copied in from a donor eff. Serialized as `one_slot` before the
    /// transplant/one-slot split; the alias keeps pre-split projects loadable.
    #[serde(default, alias = "one_slot")]
    pub transplants: Vec<TransplantOp>,
    /// Pool textures the user replaced with their own image.
    #[serde(default)]
    pub textures: Vec<TextureImport>,
    /// Pool textures the user ADDED, beyond the ones the eff shipped with.
    #[serde(default)]
    pub textures_added: Vec<TextureAddition>,
    /// Names of pool textures the user removed.
    #[serde(default)]
    pub textures_removed: Vec<String>,
    /// Emitter sets whose emitter LIST the user changed — emitters removed, duplicated or
    /// re-ordered. Recorded per set, and only for sets that differ from the source.
    #[serde(default)]
    pub rosters: Vec<EmitterRoster>,
    /// Effect entries whose spawn structure the user changed: which parts play at which frame,
    /// and which external model comes with them.
    #[serde(default)]
    pub entry_edits: Vec<EntryEdit>,
}

impl EffMod {
    pub fn is_empty(&self) -> bool {
        self.authored.is_empty()
            && self.transplants.is_empty()
            && self.textures.is_empty()
            && self.textures_added.is_empty()
            && self.textures_removed.is_empty()
            && self.rosters.is_empty()
            && self.entry_edits.is_empty()
    }
}

/// The emitter list one effect should end up with.
///
/// Declarative rather than a log of add/remove operations: each slot names an emitter of the
/// SOURCE set to clone, so applying the roster twice gives the same result as applying it once,
/// and a source eff that gained an emitter between sessions cannot shift the whole list by one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmitterRoster {
    pub set_name: String,
    /// The entry (kind) name that plays this set, for the UI and for carrier retargeting.
    #[serde(default)]
    pub entry_name: String,
    pub set_idx: usize,
    pub slots: Vec<EmitterSlot>,
}

/// One emitter in the result, and where its data comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmitterSlot {
    /// Flat parent-first index of the SOURCE emitter this slot clones.
    pub source_idx: usize,
    /// Name of that source emitter, preferred over the index when both are available.
    #[serde(default)]
    pub source_name: String,
    /// Name this emitter carries in the result. A duplicate is renamed so that authored edits,
    /// which address emitters by name, can still tell the two apart.
    #[serde(default)]
    pub name: String,
    /// Nesting depth in the result: 0 is a root emitter, 1 a child of the slot above it.
    #[serde(default)]
    pub depth: u8,
    /// Another emitter set in the same file to clone this slot from, by name. Empty means the
    /// set this roster rebuilds.
    ///
    /// How an effect is assembled from parts of others: an MHA hit rebuilt on Smash emitters
    /// takes its glow from one effect, its spark lines from another and its shock sheet from a
    /// third, each already carrying shaders the file holds.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_set: String,
}

/// Changes to what one effect entry SPAWNS — the eff header's side of an effect, as opposed to
/// the particle data the emitters carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntryEdit {
    /// The entry (kind) name, e.g. `kirby_dash`. Entries are addressed by name only: the entry
    /// table's order is not stable across a transplant, which appends to it.
    pub entry_name: String,
    /// Replacement primary emitter set. `None` leaves it alone; `Some("")` removes it.
    /// Multi-part entries commonly have no primary set because their content lives in variants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emitter_set: Option<String>,
    /// Replacement part list, each with its own start frame. `None` leaves the entry's parts
    /// alone; `Some(empty)` makes it a plain single-part effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variants: Option<Vec<VariantEdit>>,
    /// Replacement external model. `None` leaves it alone; `Some` with an empty name removes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelEdit>,
}

/// One part of a multi-part effect: an emitter set, when it starts, and what it hangs off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariantEdit {
    /// Frames after the effect begins before this part comes in.
    pub start_frame: u16,
    /// Emitter set this part plays, by name. Empty means "no set", which the format stores as 0.
    pub set_name: String,
    /// Bone the part attaches to. Empty keeps the effect's own attachment.
    #[serde(default)]
    pub bone: String,
}

/// The model an effect spawns alongside its particles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEdit {
    /// Model name as the eff's model table spells it. Empty removes the model.
    pub name: String,
    /// The model's spawn condition byte.
    #[serde(default)]
    pub flag: u8,
}

/// One pool texture replaced by an image of the user's.
///
/// Keyed by texture NAME, not pool index: the carrier and the exported eff both rebuild their
/// pools (pruning drops everything unreferenced), so an index recorded against the editor's
/// view names a different texture by the time it is applied. Names survive that.
///
/// The PNG is referenced by path rather than embedded, so the project file stays small and a
/// rebuild picks up whatever the image file says now — edit it in your paint program, send
/// again, and the new pixels ship without re-importing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureImport {
    pub texture_name: String,
    pub png_path: String,
    /// The PNG holds the texture's STORED channels rather than the editable form.
    ///
    /// Recorded per import because the two are not interchangeable: reading an editable image as
    /// raw (or the reverse) puts the shape in the wrong channel, which the game draws as a solid
    /// square. Defaults to false, so a project written before this field existed is read as
    /// editable — the only form there was.
    #[serde(default)]
    pub raw: bool,
}

/// A pool texture the user ADDED, on top of the ones the eff shipped with.
///
/// This is how one effect gets a texture of its own. A pool texture is shared by every emitter
/// that samples it, and the `ef_cmn_*` names are shared by dozens of effects inside a single eff,
/// so editing one to change a single effect changes all of them. Adding a private copy and
/// repointing just that emitter is the only way to alter one effect and leave the rest alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureAddition {
    /// The new pool texture's name — unique within the eff.
    pub texture_name: String,
    /// The existing pool texture this one is shaped like: it supplies the format, the channel
    /// swizzle and the required dimensions, and the pixels too when `png_path` is empty.
    pub template_name: String,
    /// Pixels from this PNG. Empty means "an exact copy of `template_name`", which is a rename
    /// rather than a re-encode and so loses nothing.
    #[serde(default)]
    pub png_path: String,
    /// The PNG holds stored channels rather than the editable form. See [`TextureImport::raw`].
    #[serde(default)]
    pub raw: bool,
}

/// One emitter's edited authored fields. Names are stored alongside indices; appliers
/// prefer the name match and fall back to the index with a warning (dump-revision drift).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthoredEdit {
    /// The EMITTER SET name (e.g. `P_KirbyDash`) — what `apply_authored` matches against
    /// `ptcl.emitter_list.emitter_sets[].name`.
    pub set_name: String,
    /// The ENTRY / KIND name (e.g. `kirby_dash`) — a DIFFERENT namespace: this is what the
    /// game spawns, what `TransplantOp::src_set_name` is resolved against (`entry_names`),
    /// and what an effect alias hashes. The two are related by
    /// `entries[i].emitter_set_id - 1 == set_idx`, not by position.
    ///
    /// Empty on projects saved before this field existed; callers that need a kind name must
    /// skip such edits rather than fall back to `set_name`, which would name a kind that does
    /// not exist and ship a carrier the game's loader can hang on.
    #[serde(default)]
    pub entry_name: String,
    pub set_idx: usize,
    pub emitter_name: String,
    pub emitter_idx: usize,
    pub fields: EmitterFieldEdits,
}

/// Absolute new values (pristine values are re-derivable from the source eff).
///
/// `attrs` is the general case and covers every field of the emitter; it is keyed by the stable
/// ids in [`crate::eff_attrs`]. The named fields below it predate that table and are kept for
/// projects saved before it existed — the editor re-records them as `attrs` the first time it
/// loads such a project, and both paths are applied (named first, so `attrs` wins a tie).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EmitterFieldEdits {
    /// Attribute id → new value, e.g. `"emission.rate": 12.5`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, crate::eff_attrs::AttrValue>,
    /// Sparse byte edits to emitter child sections. The section index disambiguates repeated
    /// magic values; the magic prevents a changed source file from applying bytes to the wrong
    /// section. Storing only changed offsets keeps projects small and avoids embedding source
    /// subsection blobs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subsections: Vec<SubsectionEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_rate: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifetime: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emitter_scale: Option<[f32; 3]>,
    /// Color key rows: [r, g, b, time]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color0: Option<Vec<[f32; 4]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color1: Option<Vec<[f32; 4]>>,
    /// Alpha key rows: [value, time]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha0: Option<Vec<[f32; 2]>>,
    /// Pool texture NAME this emitter's `sampler0` should read instead of its original one.
    ///
    /// A name rather than the picker's index: the index is against the editor's view of the
    /// merged eff, and every path that ships these bytes rebuilds its own pool — the carrier
    /// prunes everything unreferenced, so indices there mean something else entirely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SubsectionEdit {
    pub index: usize,
    pub magic: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bytes: std::collections::BTreeMap<usize, u8>,
}

impl EmitterFieldEdits {
    pub fn is_empty(&self) -> bool {
        self.attrs.is_empty()
            && self.subsections.is_empty()
            && self.emission_rate.is_none()
            && self.lifetime.is_none()
            && self.scale.is_none()
            && self.color_scale.is_none()
            && self.emitter_scale.is_none()
            && self.color0.is_none()
            && self.color1.is_none()
            && self.alpha0.is_none()
            && self.texture_name.is_none()
    }

    /// Number of edited fields (for the edit-tree badges).
    pub fn count(&self) -> usize {
        self.attrs.len()
            + self
                .subsections
                .iter()
                .map(|section| section.bytes.len())
                .sum::<usize>()
            + [
                self.emission_rate.is_some(),
                self.lifetime.is_some(),
                self.scale.is_some(),
                self.color_scale.is_some(),
                self.emitter_scale.is_some(),
                self.color0.is_some(),
                self.color1.is_some(),
                self.alpha0.is_some(),
                self.texture_name.is_some(),
            ]
            .iter()
            .filter(|b| **b)
            .count()
    }
}

/// A user-set runtime multiplier on one effect kind (from the live-override color×/speed
/// controls). Exports as LAST_EFFECT_SET_COLOR / LAST_EFFECT_SET_RATE after each spawn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveTweak {
    pub effect_name: String,
    /// [r, g, b, a] multiplier (alpha currently display-only in the export).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
}

/// Suffix used when the editor SUGGESTS a name for a transplanted entry.
///
/// This is a default for the name box only — the user may rename a transplant to anything,
/// so nothing downstream may depend on it. The plugin is told each transplant's real kind
/// mapping explicitly (`EffectAliasWire { from: hash(new_entry_name), to: donor }`), and
/// that is what makes an arbitrary name resolve in game. The plugin's suffix matching is
/// only an additive fallback, and it accepts the historical `_os` spelling too.
pub const TRANSPLANT_SUFFIX: &str = "_tp";

/// Prefix for the RUNTIME-ONLY clone of an edited fighter effect.
///
/// Authored edits cannot be applied to the fighter's own eff in a live match (its reparse
/// rebuilds from the resident buffer and never re-reads the file), so the edited entry is
/// cloned into the live carrier and the original kind is aliased onto the clone. That clone
/// needs a name, and it must live in a namespace the user can never reach:
///
///  * NOT the transplant suffix — transplants take ANY user-chosen name, so a user could
///    type the exact name the editor generated and the two would fight over one alias.
///  * Reserved: [`is_reserved_entry_name`] rejects it in the transplant name box, so the
///    collision is impossible by construction rather than merely unlikely.
///
/// This name never reaches an exported mod. On export the edits are applied to the fighter's
/// OWN eff under its ORIGINAL entry name (`rebuild_eff_bytes` → `apply_authored`); the clone
/// exists purely so the running game can be updated without a reload it does not support.
pub const EDIT_CLONE_PREFIX: &str = "vsnedit_";

/// True if `name` is in a namespace Visionary reserves for its own generated entries.
///
/// Used to keep user-chosen transplant names out of the editor's internal namespace.
pub fn is_reserved_entry_name(name: &str) -> bool {
    name.trim().to_lowercase().starts_with(EDIT_CLONE_PREFIX)
}

/// A TRANSPLANT: copy an emitter set from a donor eff into this fighter's eff, either
/// under a new entry name or replacing an existing entry in place.
///
/// `one_slot_slots` is the (optional) ONE-SLOT scoping layered on top of the transplant —
/// the transplant is the operation, the slot list narrows which costumes see it.
///
/// Was named `OneSlotOp` before the transplant/one-slot split. The struct name is invisible
/// to serde, but the renamed `one_slot_slots` field carries a `serde(alias)` for its old
/// on-disk name (`slots`) so projects saved before the split still load.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransplantOp {
    pub new_entry_name: String,
    /// Donor .eff relative to the export root ("" = same file as the target).
    pub src_file_rel: String,
    pub src_set_name: String,
    pub src_set_idx: usize,
    /// ONE-SLOT scoping: costume slots this transplant applies to (0 = c00 …). Slot numbers
    /// are real costume indices and are NOT limited to 0–7 — added-costume mods use much
    /// larger ones. Empty = every costume: the transplant lands in the base
    /// ef_<fighter>.eff; otherwise it lands in ef_<fighter>_cXX.eff files, one per slot.
    /// Serialized as `slots` before the transplant/one-slot split.
    #[serde(default, alias = "slots", skip_serializing_if = "Vec::is_empty")]
    pub one_slot_slots: Vec<u8>,
    /// When set, the donor REPLACES this existing entry's emitter set(s) in place — every
    /// use switches, with no ACMD redirect needed — instead of being appended as a new
    /// entry. This is how a one-slot-scoped transplant is normally authored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace_entry: Option<String>,
}

/// "effect/fighter/mario/ef_mario.eff" → "mario"; falls back to the file stem.
pub fn fighter_from_source_rel(source_rel: &str) -> String {
    let parts: Vec<&str> = source_rel.split('/').collect();
    if let Some(pos) = parts.iter().position(|p| *p == "fighter") {
        if let Some(name) = parts.get(pos + 1) {
            return (*name).to_string();
        }
    }
    std::path::Path::new(source_rel)
        .file_stem()
        .map(|s| s.to_string_lossy().trim_start_matches("ef_").to_string())
        .unwrap_or_else(|| source_rel.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{EffectCall, EffectCallOp};

    /// A `modproject.json` exactly as builds before the transplant/one-slot rename wrote it:
    /// `EffMod.one_slot` holding `OneSlotOp`s whose costume scoping lived in `slots`.
    /// Both were renamed (`transplants` / `one_slot_slots`); the `serde(alias)`es are the
    /// only thing keeping the user's existing saved projects loadable, so this pins them.
    const LEGACY_PROJECT_JSON: &str = r#"{
      "version": 1,
      "name": "legacy_mod",
      "fighters": {
        "kirby": {
          "display": "Kirby",
          "acmd": {},
          "effect_calls": {},
          "effect_calls_full": {},
          "eff": {
            "source_rel": "effect/fighter/kirby/ef_kirby.eff",
            "authored": [],
            "one_slot": [
              {
                "new_entry_name": "alucard_backdash_os",
                "src_file_rel": "effect/assist/alucard/ef_alucard.eff",
                "src_set_name": "alucard_backdash",
                "src_set_idx": 3
              },
              {
                "new_entry_name": "kirby_swing_for_kirby_appeal",
                "src_file_rel": "",
                "src_set_name": "kirby_swing",
                "src_set_idx": 7,
                "slots": [0, 7, 12, 50],
                "replace_entry": "kirby_appeal"
              }
            ]
          },
          "live_tweaks": []
        }
      }
    }"#;

    #[test]
    fn legacy_project_file_still_deserializes() {
        let project: ModProjectFile =
            serde_json::from_str(LEGACY_PROJECT_JSON).expect("pre-rename project must still load");
        let eff = project.fighters["kirby"]
            .eff
            .as_ref()
            .expect("eff mod present");

        // `one_slot` → `transplants`: both ops survive, in order.
        assert_eq!(eff.transplants.len(), 2, "legacy `one_slot` array dropped");
        assert!(!eff.is_empty());
        assert_eq!(eff.transplants[0].new_entry_name, "alucard_backdash_os");
        assert_eq!(
            eff.transplants[0].src_file_rel,
            "effect/assist/alucard/ef_alucard.eff"
        );
        assert_eq!(eff.transplants[0].src_set_idx, 3);
        // Absent `slots` means "every costume" — no one-slot scoping.
        assert!(eff.transplants[0].one_slot_slots.is_empty());
        assert!(eff.transplants[0].replace_entry.is_none());

        // `slots` → `one_slot_slots`: the one-slot scoping on the second (replace) op,
        // including slots well past the vanilla c00–c07.
        assert_eq!(eff.transplants[1].one_slot_slots, vec![0, 7, 12, 50]);
        assert_eq!(
            eff.transplants[1].replace_entry.as_deref(),
            Some("kirby_appeal")
        );
    }

    #[test]
    fn legacy_project_round_trips_through_the_new_field_names() {
        let loaded: ModProjectFile = serde_json::from_str(LEGACY_PROJECT_JSON).unwrap();
        let written = serde_json::to_string(&loaded).unwrap();

        // New saves use the new on-disk names…
        assert!(written.contains("\"transplants\""), "{written}");
        assert!(written.contains("\"one_slot_slots\""), "{written}");
        assert!(!written.contains("\"one_slot\":"), "{written}");

        // …and reloading them yields the same project.
        let reloaded: ModProjectFile = serde_json::from_str(&written).unwrap();
        let a = reloaded.fighters["kirby"].eff.as_ref().unwrap();
        let b = loaded.fighters["kirby"].eff.as_ref().unwrap();
        assert_eq!(a.transplants.len(), b.transplants.len());
        for (x, y) in a.transplants.iter().zip(&b.transplants) {
            assert_eq!(x.new_entry_name, y.new_entry_name);
            assert_eq!(x.src_file_rel, y.src_file_rel);
            assert_eq!(x.src_set_name, y.src_set_name);
            assert_eq!(x.src_set_idx, y.src_set_idx);
            assert_eq!(x.one_slot_slots, y.one_slot_slots);
            assert_eq!(x.replace_entry, y.replace_entry);
        }
    }

    #[test]
    fn move_source_snapshot_round_trips_the_merged_body_and_typed_capture_tail() {
        let snapshot = MoveSourceSnapshot {
            body: "unsafe extern \"C\" fn game_fixture(...) {}".into(),
            captures: vec![crate::game_link::CaptureLine {
                costume: None,
                kind: 7,
                motion: 0x1234,
                frame: 3.5,
                func: "ATTACK".into(),
                args: vec![
                    crate::game_link::LuaArgWire::Hash(0xfeed),
                    crate::game_link::LuaArgWire::Num(1.25),
                    crate::game_link::LuaArgWire::Int(-4),
                    crate::game_link::LuaArgWire::Bool(true),
                    crate::game_link::LuaArgWire::Nil,
                ],
                run: 9,
                common: false,
            }],
        };
        let mut project = ModProjectFile::default();
        project.fighters.insert(
            "mario".into(),
            FighterMod {
                move_sources: HashMap::from([("fixture".into(), snapshot.clone())]),
                ..Default::default()
            },
        );

        let json = serde_json::to_string(&project).unwrap();
        assert!(json.contains("game_fixture"));
        assert!(json.contains("\"captures\""));
        let loaded: ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.fighters["mario"].move_sources["fixture"], snapshot);
        assert!(
            loaded.is_empty(),
            "source provenance alone is not a mod edit"
        );
    }

    #[test]
    fn legacy_version_one_projects_default_move_sources_empty() {
        let project: ModProjectFile = serde_json::from_str(LEGACY_PROJECT_JSON).unwrap();
        assert_eq!(project.version, 1);
        assert!(project.fighters["kirby"].move_sources.is_empty());
    }

    /// The one-slot side must not assume the vanilla 8 costumes anywhere in the format.
    #[test]
    fn one_slot_scoping_survives_slot_numbers_past_the_vanilla_eight() {
        let op = TransplantOp {
            new_entry_name: "donor_os".into(),
            src_file_rel: String::new(),
            src_set_name: "donor".into(),
            src_set_idx: 0,
            one_slot_slots: vec![8, 15, 16, 99, 255],
            replace_entry: Some("target".into()),
        };
        let json = serde_json::to_string(&op).unwrap();
        let back: TransplantOp = serde_json::from_str(&json).unwrap();
        assert_eq!(back.one_slot_slots, vec![8, 15, 16, 99, 255]);
    }

    #[test]
    fn kinetic_acmd_points_survive_project_round_trip() {
        use crate::data::{
            AcmdScript, AcmdStmt, ClrSpeedCall, ExcuteStmt, WorkFlagAction, WorkFlagCall,
            WorkModuleIncIntCall, WorkModuleSetCall, WorkModuleSetKind, WorkTransitionTermAction,
            WorkTransitionTermCall,
        };

        let script = AcmdScript {
            stmts: vec![
                AcmdStmt::Frame(4.0),
                AcmdStmt::Excute(vec![
                    ExcuteStmt::ClrSpeed(ClrSpeedCall {
                        kinetic_kind: "*FIGHTER_KINETIC_ENERGY_ID_GRAVITY".into(),
                    }),
                    ExcuteStmt::SetAir,
                    ExcuteStmt::WorkFlag(WorkFlagCall {
                        action: WorkFlagAction::On,
                        flag: "*FIGHTER_STATUS_ATTACK_FLAG_START_SMASH_HOLD".into(),
                    }),
                    ExcuteStmt::WorkTransitionTerm(WorkTransitionTermCall {
                        action: WorkTransitionTermAction::Enable,
                        transition_term: "*FIGHTER_STATUS_TRANSITION_TERM_ID_DASH_TO_RUN".into(),
                    }),
                    ExcuteStmt::WorkModuleIncInt(WorkModuleIncIntCall {
                        slot: "*FIGHTER_STATUS_WORK_INT_NEXT_STEP".into(),
                    }),
                    ExcuteStmt::WorkModuleSet(WorkModuleSetCall {
                        kind: WorkModuleSetKind::Int,
                        receiver: "agent.module_accessor".into(),
                        value: "4".into(),
                        slot: "*FIGHTER_STATUS_WORK_INT_NEXT_STEP".into(),
                    }),
                    ExcuteStmt::WorkModuleSet(WorkModuleSetCall {
                        kind: WorkModuleSetKind::Int64,
                        receiver: "boma".into(),
                        value: "hash40(\"fall_damage\") as i64".into(),
                        slot: "FIGHTER_STATUS_FINAL_WORK_INT_REQUEST_LOOP_DAMAGE_MOTION".into(),
                    }),
                ]),
            ],
        };
        let mut project = ModProjectFile::default();
        project.fighters.insert(
            "mario".into(),
            FighterMod {
                acmd: HashMap::from([(
                    "attack_air_n".into(),
                    EditRecord {
                        fighter: "mario".into(),
                        fighter_display: "Mario".into(),
                        move_name: "attack_air_n".into(),
                        script: script.clone(),
                        hitboxes_pristine: Vec::new(),
                        hitboxes: Vec::new(),
                        slot_scope: None,
                        slot_scopes: Vec::new(),
                    },
                )]),
                ..Default::default()
            },
        );

        let written = serde_json::to_string(&project).unwrap();
        let reloaded: ModProjectFile = serde_json::from_str(&written).unwrap();
        let loaded = &reloaded.fighters["mario"].acmd["attack_air_n"].script;
        assert_eq!(loaded.to_clr_speed_events(), script.to_clr_speed_events());
        assert_eq!(loaded.to_set_air_events(), script.to_set_air_events());
        assert_eq!(loaded.to_work_flag_events(), script.to_work_flag_events());
        assert_eq!(
            loaded.to_work_transition_term_events(),
            script.to_work_transition_term_events()
        );
        assert_eq!(
            loaded.to_work_module_inc_int_events(),
            script.to_work_module_inc_int_events()
        );
        assert_eq!(
            loaded.to_work_module_set_events(),
            script.to_work_module_set_events()
        );
    }

    fn fixture_effect_call(name: &str) -> EffectCall {
        let source = format!(
            r#"
unsafe extern "C" fn effect_fixture(agent: &mut L2CAgentBase) {{
    if macros::is_excute(agent) {{
        macros::EFFECT(agent, Hash40::new("{name}"), Hash40::new("top"), 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, true);
    }}
}}
"#
        );
        crate::acmd::parse_effect_script(&source)
            .to_effect_calls()
            .into_iter()
            .next()
            .expect("fixture effect call")
    }

    fn fixture_sound_script() -> crate::data::AcmdScript {
        crate::acmd::parse_sound_script(
            r#"
unsafe extern "C" fn sound_fixture(agent: &mut L2CAgentBase) {
    if macros::is_excute(agent) {
        macros::PLAY_SE(agent, Hash40::new("se_common_swing"));
    }
}
"#,
        )
    }

    fn fixture_expression_script() -> crate::data::AcmdScript {
        crate::acmd::parse_expression_script(
            r#"
unsafe extern "C" fn expression_fixture(agent: &mut L2CAgentBase) {
    if macros::is_excute(agent) {
        macros::QUAKE(agent, *CAMERA_QUAKE_KIND_L);
    }
}
"#,
        )
    }

    #[test]
    fn acmd_scope_keeps_effect_only_sound_only_expression_only_and_mixed_moves() {
        let effect_only = fixture_effect_call("sys_flash");
        let mixed_effect = fixture_effect_call("sys_smash_flash");
        let mut project = ModProjectFile {
            version: PROJECT_VERSION,
            name: "category_scope".into(),
            ..Default::default()
        };
        project.fighters.insert(
            "mario".into(),
            FighterMod {
                effect_calls_full: HashMap::from([
                    ("effect_only".into(), vec![effect_only]),
                    ("mixed".into(), vec![mixed_effect]),
                ]),
                sound_scripts: HashMap::from([
                    ("sound_only".into(), fixture_sound_script()),
                    ("mixed".into(), fixture_sound_script()),
                ]),
                expression_scripts: HashMap::from([
                    ("expression_only".into(), fixture_expression_script()),
                    ("mixed".into(), fixture_expression_script()),
                ]),
                acmd: HashMap::from([(
                    "mixed".into(),
                    EditRecord {
                        fighter: "mario".into(),
                        fighter_display: "Mario".into(),
                        move_name: "mixed".into(),
                        script: crate::data::AcmdScript::default(),
                        hitboxes_pristine: Vec::new(),
                        hitboxes: Vec::new(),
                        slot_scope: None,
                        slot_scopes: Vec::new(),
                    },
                )]),
                eff: Some(EffMod {
                    source_rel: "effect/fighter/mario/ef_mario.eff".into(),
                    ..Default::default()
                }),
                live_tweaks: vec![LiveTweak {
                    effect_name: "SYS_SMASH_FLASH".into(),
                    color: Some([1.2, 1.0, 1.0, 1.0]),
                    speed: None,
                }],
                ..Default::default()
            },
        );

        let scoped = scope_acmd_project(&project, AcmdProjectScope::All);
        let fighter = &scoped.fighters["mario"];
        assert!(fighter.eff.is_none(), "ACMD scope must omit EFF edits");
        assert!(fighter.effect_calls_full.contains_key("effect_only"));
        assert!(fighter.sound_scripts.contains_key("sound_only"));
        assert!(fighter.expression_scripts.contains_key("expression_only"));
        assert!(fighter.acmd.contains_key("mixed"));
        assert_eq!(fighter.live_tweaks.len(), 1);
        assert_eq!(fighter.live_tweaks[0].effect_name, "SYS_SMASH_FLASH");
    }

    #[test]
    fn scoped_acmd_keeps_character_ownership_without_exporting_css_edits() {
        let mut project = ModProjectFile::default();
        project.fighters.insert("mario".into(), FighterMod::default());
        project.fighters.insert("luigi".into(), FighterMod::default());
        project.roster.names.insert(
            crate::roster::RosterKey::fighter("mario"), "Mario renamed".into(),
        );
        for (donor, slot) in [("mario", 8), ("luigi", 12)] {
            project.roster.authored.push(AuthoredEntry {
                key: crate::roster::RosterKey::slot(donor, slot),
                donor: donor.into(),
                slot,
                slots: vec![slot + 1],
                display_name: format!("{donor} custom"),
                name_id: format!("custom_{donor}"),
                moveset_scaffolded: true,
                files_root: None,
            });
        }
        let scoped = scope_acmd_project(
            &project,
            AcmdProjectScope::Move { fighter: "mario", move_name: "attack_11" },
        );
        assert_eq!(scoped.roster.authored.len(), 1);
        assert_eq!(scoped.roster.authored[0].all_slots(), vec![8, 9]);
        assert_eq!(scoped.roster.authored[0].donor, "mario");
        assert!(scoped.roster.names.is_empty());
        assert!(scoped.roster.order.is_empty());
        assert!(scoped.roster.ui_images.is_empty());
        let reloaded: ModProjectFile = serde_json::from_str(
            &serde_json::to_string(&scoped).unwrap(),
        ).unwrap();
        assert_eq!(reloaded.roster.authored[0].key, scoped.roster.authored[0].key);
        assert_eq!(reloaded.roster.authored[0].all_slots(), vec![8, 9]);
    }

    /// Version 3 and older stored effect-call rotations reversed; the script text was right, so
    /// opening one turns every stored call round once and the export writes the same slots.
    #[test]
    fn an_older_project_has_its_stored_effect_rotations_put_in_slot_order() {
        let mut call = fixture_effect_call("sys_attack_arc");
        call.rotation = [80.0, 15.0, 0.0];
        let mut fighter = FighterMod::default();
        fighter.effect_calls.insert(
            "attack_hi3".into(),
            vec![EffectCallEdit { index: 0, op: EffectCallOp::Modify(call.clone()), pristine: Some(call.clone()) }],
        );
        fighter.effect_calls_full.insert("attack_hi3".into(), vec![call]);
        let mut project = ModProjectFile {
            version: 3,
            name: "old".into(),
            fighters: HashMap::from([("pit".to_string(), fighter)]),
            roster: Default::default(),
        };
        project.migrate().unwrap();
        let fighter = &project.fighters["pit"];
        let edit = &fighter.effect_calls["attack_hi3"][0];
        let EffectCallOp::Modify(modified) = &edit.op else { panic!() };
        assert_eq!(modified.rotation, [0.0, 15.0, 80.0]);
        assert_eq!(edit.pristine.as_ref().unwrap().rotation, [0.0, 15.0, 80.0]);
        assert_eq!(fighter.effect_calls_full["attack_hi3"][0].rotation, [0.0, 15.0, 80.0]);

        // Once is enough: a current project is left alone.
        project.migrate().unwrap();
        let EffectCallOp::Modify(again) = &project.fighters["pit"].effect_calls["attack_hi3"][0].op else { panic!() };
        assert_eq!(again.rotation, [0.0, 15.0, 80.0]);
    }

    #[test]
    fn one_move_acmd_scope_isolates_every_category_and_filters_live_tweaks() {
        let first_call = fixture_effect_call("sys_first");
        let second_call = fixture_effect_call("sys_second");
        let first_edit = EffectCallEdit {
            index: 0,
            op: EffectCallOp::Modify(first_call.clone()),
            pristine: Some(first_call.clone()),
        };
        let second_edit = EffectCallEdit {
            index: 0,
            op: EffectCallOp::Modify(second_call.clone()),
            pristine: Some(second_call.clone()),
        };
        let first_record = EditRecord {
            fighter: "mario".into(),
            fighter_display: "Mario".into(),
            move_name: "first".into(),
            script: crate::data::AcmdScript::default(),
            hitboxes_pristine: Vec::new(),
            hitboxes: Vec::new(),
            slot_scope: None,
            slot_scopes: Vec::new(),
        };
        let second_record = EditRecord {
            move_name: "second".into(),
            ..first_record.clone()
        };
        let mut project = ModProjectFile {
            version: PROJECT_VERSION,
            name: "one_move_scope".into(),
            ..Default::default()
        };
        project.fighters.insert(
            "mario".into(),
            FighterMod {
                acmd: HashMap::from([
                    ("first".into(), first_record),
                    ("second".into(), second_record),
                ]),
                effect_calls: HashMap::from([
                    ("first".into(), vec![first_edit]),
                    ("second".into(), vec![second_edit]),
                ]),
                effect_calls_full: HashMap::from([
                    ("first".into(), vec![first_call]),
                    ("second".into(), vec![second_call]),
                ]),
                effect_dropped_lines: HashMap::from([
                    ("first".into(), vec!["first loss".into()]),
                    ("second".into(), vec!["second loss".into()]),
                ]),
                effect_frame_residue: HashMap::from([
                    (
                        "first".into(),
                        std::collections::BTreeMap::from([(4, vec!["first residue".into()])]),
                    ),
                    (
                        "second".into(),
                        std::collections::BTreeMap::from([(8, vec!["second residue".into()])]),
                    ),
                ]),
                sound_scripts: HashMap::from([
                    ("first".into(), fixture_sound_script()),
                    ("second".into(), fixture_sound_script()),
                ]),
                expression_scripts: HashMap::from([
                    ("first".into(), fixture_expression_script()),
                    ("second".into(), fixture_expression_script()),
                ]),
                capture_branch_warnings: HashMap::from([
                    ("first".into(), "first warning".into()),
                    ("second".into(), "second warning".into()),
                ]),
                move_sources: HashMap::from([
                    (
                        "first".into(),
                        MoveSourceSnapshot {
                            body: "first source".into(),
                            ..Default::default()
                        },
                    ),
                    (
                        "second".into(),
                        MoveSourceSnapshot {
                            body: "second source".into(),
                            ..Default::default()
                        },
                    ),
                ]),
                eff: Some(EffMod {
                    source_rel: "effect/fighter/mario/ef_mario.eff".into(),
                    ..Default::default()
                }),
                live_tweaks: vec![
                    LiveTweak {
                        effect_name: "sys_first".into(),
                        color: Some([1.1, 1.0, 1.0, 1.0]),
                        speed: None,
                    },
                    LiveTweak {
                        effect_name: "sys_second".into(),
                        color: Some([1.0, 1.1, 1.0, 1.0]),
                        speed: None,
                    },
                ],
                ..Default::default()
            },
        );
        project.fighters.insert(
            "luigi".into(),
            FighterMod {
                eff: Some(EffMod {
                    source_rel: "effect/fighter/luigi/ef_luigi.eff".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );

        let scoped = scope_acmd_project(
            &project,
            AcmdProjectScope::Move {
                fighter: "mario",
                move_name: "first",
            },
        );
        assert_eq!(scoped.fighters.len(), 1);
        let fighter = &scoped.fighters["mario"];
        assert!(fighter.eff.is_none());
        assert_eq!(fighter.acmd.keys().collect::<Vec<_>>(), vec!["first"]);
        assert_eq!(
            fighter.effect_calls.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.effect_calls_full.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.effect_dropped_lines.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.effect_frame_residue.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.sound_scripts.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.expression_scripts.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.capture_branch_warnings.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(
            fighter.move_sources.keys().collect::<Vec<_>>(),
            vec!["first"]
        );
        assert_eq!(fighter.move_sources["first"].body, "first source");
        assert_eq!(fighter.live_tweaks.len(), 1);
        assert_eq!(fighter.live_tweaks[0].effect_name, "sys_first");
    }

    /// The plugin hardcodes this prefix (`acmd_hooks::EDIT_CLONE_PREFIX`) because it cannot
    /// depend on this crate. At spawn time it is the only signal that tells an authored edit's
    /// redirect apart from a transplant's — and they need opposite fallback behaviour when the
    /// carrier is not up yet. If the two ever drift, transplants silently render nothing.
    #[test]
    fn edit_clone_prefix_matches_the_plugin_copy() {
        let plugin_src =
            include_str!("../plugins/slight_replica/src/slight/effect_viewer/acmd_hooks.rs");
        let declared = plugin_src
            .lines()
            .find_map(|l| l.trim().strip_prefix("const EDIT_CLONE_PREFIX: &str = "))
            .map(|l| l.trim_end_matches(';').trim_matches('"'))
            .expect("the plugin no longer declares EDIT_CLONE_PREFIX");
        assert_eq!(
            declared, EDIT_CLONE_PREFIX,
            "editor and plugin disagree on the reserved edit-clone prefix"
        );
    }
}

/// Project format v3 — the roster and parameter sections.
///
/// Version handling is the one part of the project format whose failures are silent: a file
/// that loads with a section quietly missing looks healthy and re-saves with the user's work
/// gone. These pin both directions of that.
#[cfg(test)]
mod version_three_tests {
    use super::*;

    /// A v2 project as an older build wrote it — no `roster`, no `params`.
    const V2_PROJECT_JSON: &str = r#"{
        "version": 2,
        "name": "older_mod",
        "fighters": {
            "mario": {
                "display": "Mario",
                "acmd": {},
                "live_tweaks": []
            }
        }
    }"#;

    #[test]
    fn a_v2_project_loads_with_the_new_sections_empty_and_migrates_to_v3() {
        let mut project: ModProjectFile =
            serde_json::from_str(V2_PROJECT_JSON).expect("v2 projects must still load");
        assert_eq!(project.version, 2);
        assert!(project.roster.is_empty());
        assert!(project.fighters["mario"].params.is_empty());
        // Loading a v2 file must not invent edits — an empty project stays exportable-as-nothing.
        assert!(project.is_empty());

        project.migrate().expect("v2 is supported");
        assert_eq!(project.version, PROJECT_VERSION);
    }

    /// Dropping sections this build does not understand is the dangerous direction: the
    /// project would reopen looking complete and re-save with the newer build's work gone.
    #[test]
    fn a_project_from_a_newer_build_is_refused_rather_than_silently_downgraded() {
        let mut project = ModProjectFile {
            version: PROJECT_VERSION + 1,
            ..Default::default()
        };
        let error = project
            .migrate()
            .expect_err("a newer project must be refused");
        assert!(
            error
                .to_string()
                .contains(&(PROJECT_VERSION + 1).to_string()),
            "the refusal has to name the version that wrote the file: {error}"
        );
        // And it must not have been stamped on the way out.
        assert_eq!(project.version, PROJECT_VERSION + 1);
    }

    #[test]
    fn roster_and_param_edits_round_trip_and_keep_the_project_non_empty() {
        let key = crate::roster::RosterKey::slot("mario", 8);
        let mut project = ModProjectFile::default();
        project.roster.order.insert(key.clone(), 12);
        project.roster.names.insert(key.clone(), "Vision".into());
        project.roster.authored.push(AuthoredEntry {
            key: key.clone(),
            donor: "mario".into(),
            slot: 8,
            slots: Vec::new(),
            display_name: "Vision".into(),
            name_id: "vision".into(),
            moveset_scaffolded: false,
            files_root: None,
        });
        project
            .fighters
            .entry("mario".into())
            .or_default()
            .params
            .files
            .entry("param/fighter_param.prc".into())
            .or_default()
            .insert("weight".into(), ParamValue::Float(104.0));

        assert!(!project.is_empty());
        let json = serde_json::to_string(&project).unwrap();
        let reloaded: ModProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(reloaded.roster, project.roster);
        assert_eq!(
            reloaded.fighters["mario"].params.files["param/fighter_param.prc"]["weight"],
            ParamValue::Float(104.0)
        );
    }

    /// A param edit alone is a real edit. Before v3 the emptiness check listed every section
    /// that existed at the time, which is exactly the shape that goes quietly wrong when a new
    /// one is added — a project holding only trait edits would report "No edits to export yet".
    #[test]
    fn a_project_holding_only_a_param_edit_is_not_empty() {
        let mut project = ModProjectFile::default();
        project
            .fighters
            .entry("mario".into())
            .or_default()
            .params
            .files
            .entry("param/fighter_param.prc".into())
            .or_default()
            .insert("weight".into(), ParamValue::Float(104.0));
        assert!(!project.is_empty());
    }

    /// Likewise for a roster-only project: hiding a character is an edit with no fighter
    /// entry behind it at all.
    #[test]
    fn a_project_holding_only_a_roster_edit_is_not_empty() {
        let mut project = ModProjectFile::default();
        project
            .roster
            .hidden
            .insert(crate::roster::RosterKey::fighter("ridley"));
        assert!(!project.is_empty());
    }
}

#[cfg(test)]
mod acmd_bank_tests {
    use super::*;
    use crate::cancel_rules::CancelBinding;
    use crate::roster::{RosterKey, edit_scope::EditScope};

    fn binding(slot: u8) -> CancelBinding {
        CancelBinding {
            scope: EditScope {
                key: if slot == 0 { RosterKey::fighter("mario") } else { RosterKey::slot("mario", slot) },
                fighter: "mario".into(),
                slots: (slot..slot + 8).collect(),
            },
            authored_name_id: (slot != 0).then(|| format!("mario_{slot}")),
        }
    }

    #[test]
    fn animation_speed_round_trips_with_exact_owner_and_counts_as_edit() {
        let edit = AnimationSpeedEdit {
            binding: binding(8),
            motion: hash40::hash40("attack_hi3").0,
            ranges: vec![
                AnimationSpeedRange { start: 3, end: 50, speed: 1.8 },
                AnimationSpeedRange { start: 53, end: 55, speed: 0.8 },
            ],
        };
        assert!(edit.valid());
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().animation_speed.push(edit.clone());
        assert!(!project.is_empty());
        let loaded: ModProjectFile = serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(loaded.fighters["mario"].animation_speed, vec![edit.clone()]);
        let mut overlap = edit;
        overlap.ranges[1].start = 50;
        assert!(!overlap.valid());
        overlap.ranges[1].start = 53;
        overlap.ranges[1].speed = f32::NAN;
        assert!(!overlap.valid());
    }

    #[test]
    fn hurtbox_geometry_round_trips_with_exact_owner_and_counts_as_edit() {
        let owner = binding(8);
        let rule = crate::game_link::HurtboxGeometryWire {
            fighter_kind: 0, costume_slots: owner.scope.slots.clone(),
            index: 1, bone: 1, endpoint1: [1.0, 2.0, 3.0],
            endpoint2: [4.0, 5.0, 6.0], radius: 20.0, status: 0,
            disabled: true, apply_geometry: true,
        };
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default()
            .hurtbox_geometry.push((owner.clone(), rule.clone()));
        assert!(!project.is_empty());
        let loaded: ModProjectFile = serde_json::from_str(
            &serde_json::to_string(&project).unwrap()).unwrap();
        assert_eq!(loaded.fighters["mario"].hurtbox_geometry, vec![(owner, rule)]);
        assert!(scope_acmd_project(&loaded, AcmdProjectScope::All).is_empty());
    }

    fn bank(slot: u8, source: &str) -> ScopedAcmdEdits {
        let mut edits = AcmdEdits::default();
        let name = "attack_hi3".to_string();
        edits.acmd.insert(name.clone(), EditRecord {
            fighter: "mario".into(), fighter_display: "Mario".into(), move_name: name.clone(),
            script: Default::default(), hitboxes_pristine: Vec::new(), hitboxes: Vec::new(),
            slot_scope: Some(slot), slot_scopes: (slot+1..slot+8).collect(),
        });
        edits.sound_scripts.insert(name.clone(), Default::default());
        edits.expression_scripts.insert(name.clone(), Default::default());
        edits.effect_calls_full.insert(name.clone(), Vec::new());
        edits.move_sources.insert(name, MoveSourceSnapshot { body: source.into(), captures: Vec::new() });
        ScopedAcmdEdits { binding: binding(slot), edits }
    }

    #[test]
    fn scoped_acmd_banks_keep_same_move_separate_after_roundtrip() {
        let mut project = ModProjectFile::default();
        let fighter = project.fighters.entry("mario".into()).or_default();
        fighter.scoped_acmd = vec![bank(0, "original"), bank(8, "first mod"), bank(16, "second mod")];
        fighter.move_sources.insert("attack_hi3".into(), MoveSourceSnapshot { body: "legacy".into(), captures: Vec::new() });
        let mut loaded: ModProjectFile = serde_json::from_str(&serde_json::to_string(&project).unwrap()).unwrap();
        assert!(!loaded.is_empty());
        let fighter = loaded.fighters.get_mut("mario").unwrap();
        let mut first = take_acmd_bank(&mut fighter.scoped_acmd, &binding(8)).unwrap();
        assert_eq!(first.move_sources["attack_hi3"].body, "first mod");
        assert!(first.sound_scripts.contains_key("attack_hi3"));
        assert!(first.expression_scripts.contains_key("attack_hi3"));
        assert!(first.effect_calls_full.contains_key("attack_hi3"));
        first.acmd.remove("attack_hi3");
        fighter.scoped_acmd.push(ScopedAcmdEdits { binding: binding(8), edits: first });
        assert_eq!(take_acmd_bank(&mut fighter.scoped_acmd, &binding(0)).unwrap().move_sources["attack_hi3"].body, "original");
        assert_eq!(take_acmd_bank(&mut fighter.scoped_acmd, &binding(16)).unwrap().move_sources["attack_hi3"].body, "second mod");
        assert!(take_acmd_bank(&mut fighter.scoped_acmd, &binding(8)).unwrap().acmd.is_empty());
        assert_eq!(fighter.move_sources["attack_hi3"].body, "legacy");
    }

    #[test]
    fn scoped_acmd_banks_never_guess_changed_or_duplicate_identity() {
        let mut banks = vec![bank(8, "saved")];
        let mut changed = binding(8);
        changed.scope.slots = vec![8, 9];
        assert!(take_acmd_bank(&mut banks, &changed).unwrap().is_empty());
        changed = binding(8);
        changed.authored_name_id = Some("new_name".into());
        assert!(take_acmd_bank(&mut banks, &changed).unwrap().is_empty());
        assert_eq!(banks.len(), 1);
        banks.push(bank(8, "duplicate"));
        assert!(take_acmd_bank(&mut banks, &binding(8)).is_none());
        assert_eq!(banks.len(), 2);
    }

    #[test]
    fn scoped_acmd_bank_partial_export_preserves_or_refuses_data() {
        let mut project = ModProjectFile::default();
        project.fighters.entry("mario".into()).or_default().scoped_acmd = vec![bank(8, "source")];
        let selected = scope_acmd_project(&project, AcmdProjectScope::Move { fighter: "mario", move_name: "attack_hi3" });
        assert_eq!(selected.fighters["mario"].scoped_acmd.len(), 1);
        assert!(crate::mod_export::source_project(&selected).is_err());
        let other = scope_acmd_project(&project, AcmdProjectScope::Move { fighter: "mario", move_name: "attack_11" });
        assert!(other.fighters["mario"].scoped_acmd.is_empty());
        assert!(other.is_empty());
    }

    #[test]
    fn scoped_acmd_bank_moves_all_fields_without_touching_shared_data() {
        let mut fighter = FighterMod::default();
        fighter.scoped_acmd.push(bank(8, "mod"));
        fighter.display = "Mario".into();
        bank(0, "legacy").edits.put_into_fighter(&mut fighter);
        let legacy = AcmdEdits::take_from_fighter(&mut fighter);
        assert_eq!(legacy.move_sources["attack_hi3"].body, "legacy");
        assert!(fighter.acmd.is_empty());
        assert_eq!(fighter.scoped_acmd.len(), 1);
        assert_eq!(fighter.display, "Mario");
        legacy.put_into_fighter(&mut fighter);
        assert!(fighter.acmd.contains_key("attack_hi3"));
        assert_eq!(fighter.scoped_acmd[0].edits.move_sources["attack_hi3"].body, "mod");
    }
}

#[cfg(test)]
mod movement_project_tests {
    use super::*;
    use crate::movement_trial_model::{Direction, Operation, Point};

    #[test]
    fn native_only_movement_is_saved_and_validated() {
        use crate::movement_native::{ParamEdit, Route, Value, MARIO_CAPE};
        let binding = crate::cancel_rules::CancelBinding {
            scope: crate::roster::edit_scope::EditScope {
                key: crate::roster::RosterKey::fighter("mario"),
                fighter: "mario".into(), slots: vec![0, 4],
            }, authored_name_id: None,
        };
        let param = ParamEdit { route: Route { status: 477, parent: 0xfea97fe73, child: 0x1632aee85c, entry: false },
            original: Value::Float(0.031), value: Value::Float(0.01) };
        let edit = MovementEdit { binding, motion: MARIO_CAPE, points: vec![], native: vec![param], cape_timing: None, control_tuning: None };
        let mut p = ModProjectFile::default();
        p.fighters.entry("mario".into()).or_default().movement.push(edit.clone());
        assert!(!p.is_empty());
        crate::mod_export::validate_project(&p).unwrap();
        let restored: ModProjectFile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(restored.fighters["mario"].movement, vec![edit]);
        assert!(crate::mod_export::source_project(&restored).is_err());
        p.fighters.get_mut("mario").unwrap().movement[0].native.push(param);
        assert!(crate::mod_export::validate_project(&p).is_err());
    }

    #[test]
    fn movement_round_trip_and_scope() {
        let binding = crate::cancel_rules::CancelBinding {
            scope: crate::roster::edit_scope::EditScope {
                key: crate::roster::RosterKey::fighter("mario"),
                fighter: "mario".into(), slots: vec![0, 4],
            }, authored_name_id: None,
        };
        let edit = MovementEdit {
            binding, motion: hash40::hash40("attack_air_n").0,
            native: Vec::new(), cape_timing: None, control_tuning: None,
            points: vec![Point { x: 0.5, y: 0.0, operation: Operation::Add, direction: Direction::Facing,
                stall: true, stall_start: 5, stall_end: 14, ..Point::default() }],
        };
        let mut p = ModProjectFile::default();
        p.fighters.entry("mario".into()).or_default().movement.push(edit.clone());
        assert!(!p.is_empty());
        crate::mod_export::validate_project(&p).unwrap();
        let restored: ModProjectFile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(restored.fighters["mario"].movement, vec![edit.clone()]);
        assert!(crate::mod_export::source_project(&restored).is_err());
        let scoped = scope_acmd_project(&restored, AcmdProjectScope::Move { fighter: "mario", move_name: "attack_air_n" });
        assert_eq!(scoped.fighters["mario"].movement, vec![edit.clone()]);
        let scoped = scope_acmd_project(&restored, AcmdProjectScope::Move { fighter: "mario", move_name: "attack_air_f" });
        assert!(scoped.fighters["mario"].movement.is_empty());
        p.fighters.get_mut("mario").unwrap().movement.push(edit.clone());
        assert!(crate::mod_export::validate_project(&p).is_err());
        p.version = 16;
        p.migrate().unwrap();
        assert_eq!(p.fighters["mario"].movement, vec![edit.clone()]);
        let mut legacy = serde_json::to_value(&p).unwrap();
        legacy["version"] = serde_json::json!(16);
        let first = &mut legacy["fighters"]["mario"]["movement"][0];
        let mut old_point = first["points"][0].clone();
        for field in ["gravity_percent", "initial_y", "once_per_airtime"] {
            old_point.as_object_mut().unwrap().remove(field);
        }
        first.as_object_mut().unwrap().remove("points");
        first["point"] = old_point;
        first["slot"] = serde_json::json!([4]);
        let mut legacy: ModProjectFile = serde_json::from_value(legacy).unwrap();
        legacy.migrate().unwrap();
        assert_eq!(legacy.fighters["mario"].movement, vec![edit.clone()]);
        let mut conflicting = edit.clone();
        conflicting.points[0].x = 2.0;
        legacy.fighters.get_mut("mario").unwrap().movement.push(conflicting);
        legacy.version = 16;
        assert!(legacy.migrate().is_err());
        assert_eq!(legacy.version, 16);
        let mut multiple = restored.clone();
        let edits = &mut multiple.fighters.get_mut("mario").unwrap().movement;
        edits[0].points.push(Point { frame: 19, ..Point::default() });
        crate::mod_export::validate_project(&multiple).unwrap();
        let decoded: ModProjectFile = serde_json::from_str(&serde_json::to_string(&multiple).unwrap()).unwrap();
        assert_eq!(decoded.fighters["mario"].movement, multiple.fighters["mario"].movement);
        let mut old: ModProjectFile = serde_json::from_str(r#"{"version":15,"name":"old","fighters":{"mario":{}}}"#).unwrap();
        old.migrate().unwrap();
        assert_eq!(old.version, PROJECT_VERSION);
        assert!(old.fighters["mario"].movement.is_empty());
    }
}
