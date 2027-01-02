//! Read-only preflight. A folder on disk does not prove ARCropolis loaded it.
mod packages;
use super::shared_export::{inventory, verify_endpoint};
use anyhow::Result;
use crate::mod_export::shared_scripts::{phase_commands, PHASE_ENGINE};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}};

const PLUGINS: &str = "atmosphere/contents/01006A800016E000/romfs/skyline/plugins";
const LIMIT: u64 = 32 * 1024 * 1024;

fn inspect_plugin(path: &Path, label: &str, notes: &mut Vec<String>,
    unverified_phases: &mut Vec<String>) -> Result<Option<Vec<u8>>> {
    let size = path.metadata()?.len();
    if size > LIMIT {
        notes.push(format!("{label}: plugin too large to inspect."));
        return Ok(None);
    }
    let bytes = fs::read(path)?;
    let known = path.file_name().is_some_and(|name| name == "lib_effect_viewer.nro")
        || path.with_file_name("runtime_rules.json").is_file()
        || [b"Visionary standalone".as_slice(), b"lib_effect_viewer", b"visionary_register_v1"]
            .iter().any(|marker| bytes.windows(marker.len()).any(|part| part == *marker));
    if !known { return Ok(None); }
    if verify_endpoint(&bytes).is_err() {
        notes.push(format!("{label}: legacy or unverified Visionary plugin. Update Live or re-export the original project before combining mods."));
        return Ok(None);
    }
    let marker = b"Visionary shared planner v2";
    if !bytes.windows(marker.len()).any(|part| part == marker) {
        notes.push(format!("{label}: older shared engine. Update Live and re-export before relying on priorities or partial script recovery."));
    }
    if !bytes.windows(PHASE_ENGINE.len()).any(|part| part == PHASE_ENGINE.as_bytes()) {
        unverified_phases.push(label.to_owned());
    }
    Ok(Some(bytes))
}

fn matches_plugin(image: &[u8], manifest: &[u8]) -> bool {
    !manifest.is_empty() && image.windows(manifest.len()).any(|part| part == manifest)
}

// Only inspect entries discovered inside the folder. Never follow a path
// supplied by a manifest. Hash loose files only when another mod claims them.
fn resources(root: &Path, dir: &Path, found: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            resources(root, &path, found)?;
        } else if kind.is_file() {
            let key = path.strip_prefix(root)?.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            if matches!(key.as_str(), "info.toml" | "readme.md" | "plugin.nro" | "runtime_rules.json" | "config.json") { continue; }
            anyhow::ensure!(found.insert(key.clone(), path).is_none(), "Ambiguous resource {key}");
        }
    }
    Ok(())
}

// ARCropolis reads config.json per mod. It belongs to the export, but
// different mods are not competing for a single copy of this file.
fn check_config(path: &Path, name: &str, expected: &Value, notes: &mut Vec<String>) -> Result<()> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            if expected.as_str() != Some(super::shared_export::file_digest(path)?.as_str()) {
                notes.push(format!("{name}: config.json has changed since export."));
            }
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => notes.push(format!("{name}: missing config.json. Reinstall the complete folder.")),
    }
    Ok(())
}

fn check(sd: &Path, candidate: Option<&Value>) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let plugins = sd.join(PLUGINS);
    let mut live = 0;
    let mut unverified_phases = Vec::new();
    if plugins.try_exists()? {
        for entry in fs::read_dir(plugins)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && inspect_plugin(&entry.path(), &entry.file_name().to_string_lossy(), &mut notes, &mut unverified_phases)?.is_some() {
                live += 1;
            }
        }
    }
    if live > 1 { notes.push("Several Visionary plugins in Skyline. Keep one Live plugin.".into()); }
    let mut ids = BTreeMap::new();
    let mut paths: BTreeMap<String, Vec<(usize, Option<PathBuf>)>> = BTreeMap::new();
    let mut folders = Vec::new();
    if let Some(package) = candidate { folders.push(("New export".to_owned(), package.clone())); }
    let mods = sd.join("ultimate/mods");
    if mods.try_exists()? {
        for entry in fs::read_dir(&mods)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() { continue; }
            let root = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let plugin = root.join("plugin.nro");
            let rules = root.join("runtime_rules.json");
            let mut package = json!({});
            if plugin.try_exists()? && plugin.symlink_metadata()?.is_file() {
                if let Some(image) = inspect_plugin(&plugin, &name, &mut notes, &mut unverified_phases)? {
                    if rules.is_file() && rules.symlink_metadata()?.is_file() && rules.metadata()?.len() <= 2 * 1024 * 1024 {
                        let data = fs::read(&rules)?;
                        if matches_plugin(&image, &data) {
                            package = serde_json::from_slice(&data).unwrap_or(Value::Null);
                        } else {
                            notes.push(format!("{name}: runtime_rules.json differs from plugin.nro. Only the embedded rules run. Reinstall both files together."));
                        }
                    }
                    if !packages::supported(&package) {
                        notes.push(format!("{name}: missing or incompatible runtime_rules.json. Re-export this mod."));
                        package = json!({});
                    }
                }
            } else if rules.is_file() {
                notes.push(format!("{name}: runtime_rules.json without plugin.nro cannot apply gameplay rules."));
            }
            folders.push((name, package));
        }
    }
    folders[usize::from(candidate.is_some())..].sort_by(|a, b| a.0.cmp(&b.0));
    packages::check_scripts(&folders, &mut notes);
    if !unverified_phases.is_empty() {
        unverified_phases.sort();
        // Inspect the rules themselves, including exports predating the declaration.
        for (name, package) in &folders {
            let mut commands = phase_commands(&package["rules"]);
            if package["rules"]["hitbox_rules_scoped"].as_array().into_iter().flatten()
                .any(crate::rule_identity::signed_climber)
            {
                commands.push("Ice Climbers role matching");
            }
            if !commands.is_empty() {
                notes.push(format!("{name} requires {}. Support unconfirmed in {}. An older engine may reject this mod or apply its rules to the wrong role. Update Live and re-export older mods.",
                    commands.join(", "), unverified_phases.join(", ")));
            }
        }
    }
    for (index, (name, package)) in folders.iter().enumerate() {
        let is_candidate = index == 0 && candidate.is_some();
        if let Some(id) = package["id"].as_str() {
            let rev = package["revision"].as_str();
            if let Some((other, old)) = ids.insert(id, (name, rev)) {
                let action = if old == rev && rev.is_some() {
                    "Duplicate mod. Install only one copy."
                } else {
                    "Same project ID with different revisions. Conflicting versions can be suspended. Replace the old folder or duplicate the project as an independent mod."
                };
                notes.push(format!("{other} / {name}: {action}"));
            }
        }
        if let Some(export) = candidate.filter(|_| !is_candidate) {
            if export["name"].is_string() && export["name"] == package["name"] && export["id"] != package["id"] {
                notes.push(format!("{name}: same name, different ID. This export will not replace that mod. For an update, check the original .visionary-id file."));
            }
        }
        let mut found = BTreeMap::new();
        if !is_candidate {
            let root = mods.join(name);
            resources(&root, &root, &mut found)?;
        }
        for key in package["files"].as_object().into_iter().flat_map(|m| m.keys()) {
            if is_candidate {
                if key == "config.json" { continue; }
                paths.entry(key.clone()).or_default().push((index,None));
            } else if key == "config.json" {
                let config = mods.join(name).join("config.json");
                check_config(&config, name, &package["files"][key], &mut notes)?;
            } else if !found.contains_key(key) {
                notes.push(format!("{name}: missing resource {key}. Reinstall the complete folder."));
            }
        }
        for (key, path) in found {
            paths.entry(key).or_default().push((index,Some(path)));
        }
    }
    for (key, claims) in paths {
        if key == crate::roster::traits::FIGHTER_PARAM_PATH {
            for (name, package) in &folders {
                if package["rules"]["trait_rules"].is_array() {
                    let files = claims.iter().map(|(i,_)| folders[*i].0.as_str()).collect::<Vec<_>>();
                    notes.push(format!("{name}: runtime Traits can override {key} from {}. Check shared fields.", files.join(", ")));
                }
            }
        }
        let mut first = None;
        for (index, file) in &claims {
            let (name, package) = &folders[*index];
            let expected = package["files"][&key].as_str();
            if claims.len() == 1 && expected.is_none() { continue; }
            let digest = match file {
                Some(path) => super::shared_export::file_digest(path)?,
                None => expected.unwrap_or_default().to_owned(),
            };
            if expected.is_some_and(|s| s != digest) {
                notes.push(format!("{name}: {key} has changed since export."));
            }
            if let Some((other, old)) = &first {
                if old != &digest {
                    notes.push(format!("{other} / {name}: different copies of {key}. Only one file can be loaded. Resolve this before installing."));
                }
            } else {
                first = Some((name, digest));
            }
        }
    }
    notes.sort();
    notes.dedup();
    Ok(notes)
}

pub(super) fn confirm_export(root: &Path, package: &Value) -> Result<bool> {
    let sd = crate::scratch_dirs::emulator_sd_root();
    let mut candidate = package.clone();
    if !candidate["files"].is_object() {
        candidate["files"] = json!({});
        inventory(root, root, &mut candidate["files"])?;
    }
    let warnings = match sd {
        Some(sd) => check(&sd, Some(&candidate)).unwrap_or_else(|e| vec![format!("Incomplete SD check: {e}")]),
        None => vec!["Emulator SD not found. Installed mods could not be checked.".to_owned()],
    };
    if warnings.is_empty() { return Ok(true); }
    let mut summary = warnings.iter().take(8).cloned().collect::<Vec<_>>().join("\n\n");
    if warnings.len() > 8 { summary.push_str(&format!("\n… {} more. Check installed mods for details.", warnings.len()-8)); }
    Ok(rfd::MessageDialog::new().set_title("Check installed mods")
        .set_description(format!("{summary}\n\nFolders may be inactive. Export to a new folder anyway? No installed files will be changed."))
        .set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes)
}

pub(in crate::app) fn show_inventory() {
    let result = match crate::scratch_dirs::emulator_sd_root() {
        None => "Emulator SD folder not found.".to_owned(),
        Some(sd) => match check(&sd, None) {
            Err(error) => format!("Incomplete inspection: {error:#}"),
            Ok(notes) if notes.is_empty() => "No known conflicts detected.".to_owned(),
            Ok(notes) => {
                for (page, group) in notes.chunks(8).enumerate() {
                    let dialog = rfd::MessageDialog::new()
                        .set_title(format!("Installed mods · {} / {}", page+1, notes.len().div_ceil(8)))
                        .set_description(format!("{}\n\nFolders may be inactive. Check Live for actual registrations.", group.join("\n\n")));
                    if (page+1)*8 >= notes.len() { dialog.show(); break; }
                    if dialog.set_buttons(rfd::MessageButtons::OkCancel).show() != rfd::MessageDialogResult::Ok { break; }
                }
                return;
            },
        },
    };
    rfd::MessageDialog::new().set_title("Installed mods")
        .set_description(format!("{result}\n\nRead-only check of Skyline and top-level mod folders. The Live report shows what actually registered.")).show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_warning_depends_on_actual_commands_and_possible_owners() {
        use super::super::{nro3::compose, shared_export::binary_tests::endpoint_fixture};
        let sd = tempfile::tempdir().unwrap();
        let plugins = sd.path().join(PLUGINS);
        fs::create_dir_all(&plugins).unwrap();
        let path = plugins.join("lib_effect_viewer.nro");
        let mut p = json!({"abi":1,"id":"a".repeat(32),"rules":compose::empty(),"requires":["runtime-v1"]});
        let mut old = endpoint_fixture();
        old.extend_from_slice(b"Visionary shared planner v2");
        fs::write(&path, &old).unwrap();
        assert!(check(sd.path(), Some(&p)).unwrap().is_empty());
        p["rules"]["hitbox_rules_scoped"] = json!([{"inject":{"command":"ATTACK_NEW"}}]);
        assert!(packages::supported(&p));
        let warnings = check(sd.path(), Some(&p)).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("ATTACK_NEW") && warnings[0].contains("lib_effect_viewer.nro"));
        p["required_phase_commands"] = json!(["ATTACK_PHASE"]);
        assert!(!packages::supported(&p));
        p["required_phase_commands"] = json!(["ATTACK_NEW"]);
        assert!(packages::supported(&p));
        assert_eq!(check(sd.path(), Some(&p)).unwrap(), warnings);
        let mut variants = p.clone();
        variants["rules"]["hitbox_rules_scoped"] = json!([{"func":"ATTACK_VARIANT"}]);
        variants["required_phase_commands"] = json!(["ATTACK_VARIANT"]);
        let mut old = endpoint_fixture();
        old.extend_from_slice(b"Visionary shared planner v2 + attack-phases-v1");
        fs::write(&path, old).unwrap();
        assert!(check(sd.path(), Some(&variants)).unwrap().iter().any(|w| w.contains("ATTACK_VARIANT")));
        let mut duo = p.clone();
        duo["rules"]["hitbox_rules_scoped"] = json!([{"fighter_kind":76, "func":"ATTACK",
            "overrides":{"source_attack":[6.75,70,154.8,0,20]}}]);
        duo["required_phase_commands"] = json!([]);
        assert!(check(sd.path(), Some(&duo)).unwrap().iter().any(|w| w.contains("Ice Climbers")));
        let mut current = endpoint_fixture();
        current.extend_from_slice(PHASE_ENGINE.as_bytes());
        fs::write(&path, &current).unwrap();
        assert!(check(sd.path(), Some(&p)).unwrap().is_empty());
        assert!(check(sd.path(), Some(&duo)).unwrap().is_empty());
        assert!(check(sd.path(), Some(&variants)).unwrap().is_empty());
        assert_eq!(fs::read(path).unwrap(), current);
    }

    #[test]
    fn hybrid_cannot_be_removed_from_the_live_base() {
        use super::super::nro3::compose;
        let mut registry = compose::Registry::default();
        let id = "a".repeat(32);
        let package = json!({"abi":1, "id":id, "rules":compose::empty(),
            "requires":["runtime-v1"], "scripts":"compiled"});
        registry.insert(package, 500).unwrap();
        assert!(registry.replaceable().is_empty());
        assert!(registry.without(&id).is_err());
    }

    #[test]
    fn a_single_hybrid_export_gets_the_same_script_checks_as_the_engine() {
        use super::super::nro3::compose;
        let group = json!({"agent":91,"slots":[0],"scripts":[1]});
        let mut package = json!({"abi":1,"id":"a".repeat(32),"rules":compose::empty(),
            "requires":["runtime-v1"],"scripts":"compiled"});
        let check = |p: &Value, valid: bool| {
            let mut notes = Vec::new();
            packages::check_scripts(&[("A".into(), p.clone())], &mut notes);
            assert_eq!(compose::Registry::default().insert(p.clone(), 500).is_ok(), valid);
            assert_eq!(notes.is_empty(), valid, "{notes:?}");
        };
        check(&package, true);
        for invalid in [json!([]), json!({}), json!([group, group]),
            json!([{"agent":91,"slots":[1,0],"scripts":[1]}])] {
            package["script_groups"] = invalid;
            check(&package, false);
        }
        package["script_groups"] = json!([group]);
        for (owners, valid) in [
            (json!({}), true), (json!({"91":[0,"mario"]}), true),
            (Value::Null, false), (json!({"91":[-1,"mario"]}), false),
            (json!({"91":[0,""]}), false), (json!({"92":[0,"mario"]}), false),
            (json!({"91":[0,"mario"],"92":[1,"link"]}), false),
        ] {
            package["script_fighters"] = owners;
            check(&package, valid);
        }
        package["script_groups"] = Value::Null;
        check(&package, true);
    }

    #[test]
    fn config_is_checked_per_mod_without_modifying_it() {
        let sd = tempfile::tempdir().unwrap();
        let mut notes = Vec::new();
        for name in ["A", "B"] {
            let folder = sd.path().join("ultimate/mods").join(name);
            fs::create_dir_all(&folder).unwrap();
            let config = folder.join("config.json");
            fs::write(&config, name).unwrap();
            let digest = json!(super::super::shared_export::file_digest(&config).unwrap());
            check_config(&config, name, &digest, &mut notes).unwrap();
            assert!(notes.is_empty());
            check_config(&config, name, &json!("changed"), &mut notes).unwrap();
            assert!(notes.pop().unwrap().contains("changed"));
            assert_eq!(fs::read_to_string(&config).unwrap(), name);
        }
        assert!(check(sd.path(), None).unwrap().is_empty());
        check_config(&sd.path().join("config.json"), "C", &json!("x"), &mut notes).unwrap();
        assert!(notes[0].contains("missing"));
    }

    #[test]
    fn loose_resources_are_compared_without_a_manifest() {
        let sd = tempfile::tempdir().unwrap();
        let mods = sd.path().join("ultimate/mods");
        for name in ["A", "B"] {
            fs::create_dir_all(mods.join(name).join("effect")).unwrap();
            fs::write(mods.join(name).join("effect/test.eff"), b"same").unwrap();
        }
        assert!(check(sd.path(), None).unwrap().is_empty());
        fs::write(mods.join("B/effect/test.eff"), b"different").unwrap();
        let notes = check(sd.path(), None).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("effect/test.eff"));
        assert!(matches_plugin(b"prefix{1}suffix", b"{1}"));
        assert!(!matches_plugin(b"prefix{1}suffix", b"{2}"));
        assert!(!matches_plugin(b"prefix{1}suffix", b""));
    }

    #[test]
    fn old_plugins_and_resource_only_conflicts_are_reported_without_changes() {
        let sd = tempfile::tempdir().unwrap();
        let root = sd.path().join("ultimate/mods/old");
        fs::create_dir_all(root.join("fighter")).unwrap();
        fs::write(root.join("plugin.nro"), b"Visionary standalone").unwrap();
        fs::write(root.join("fighter/data.prc"), b"old").unwrap();
        let candidate = json!({"files":{"fighter/data.prc":"different"}});
        let notes = check(sd.path(), Some(&candidate)).unwrap();
        assert!(notes.iter().any(|s| s.contains("legacy")));
        assert!(notes.iter().any(|s| s.contains("fighter/data.prc")));
        assert_eq!(fs::read(root.join("fighter/data.prc")).unwrap(), b"old");
        fs::remove_file(root.join("plugin.nro")).unwrap();
        assert_eq!(check(sd.path(), Some(&candidate)).unwrap().len(), 1);
    }
}
