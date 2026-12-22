//! Read-only preflight. A folder on disk does not prove ARCropolis loaded it.
use super::shared_export::{inventory, verify_endpoint};
use anyhow::Result;
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

const PLUGINS: &str = "atmosphere/contents/01006A800016E000/romfs/skyline/plugins";
const LIMIT: u64 = 32 * 1024 * 1024;

fn inspect_plugin(path: &Path, label: &str, notes: &mut Vec<String>) -> Result<bool> {
    let size = path.metadata()?.len();
    if size > LIMIT {
        notes.push(format!("{label}: plugin too large to inspect."));
        return Ok(false);
    }
    let bytes = fs::read(path)?;
    let known = path.file_name().is_some_and(|name| name == "lib_effect_viewer.nro")
        || path.with_file_name("runtime_rules.json").is_file()
        || [b"Visionary standalone".as_slice(), b"lib_effect_viewer", b"visionary_register_v1"]
            .iter().any(|marker| bytes.windows(marker.len()).any(|part| part == *marker));
    if !known { return Ok(false); }
    if verify_endpoint(&bytes).is_err() {
        notes.push(format!("{label}: legacy or unverified Visionary plugin. Update Live or re-export the original project before combining mods."));
        return Ok(false);
    }
    Ok(true)
}

fn check(sd: &Path, candidate: Option<&Value>) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    let plugins = sd.join(PLUGINS);
    let mut live = 0;
    if plugins.try_exists()? {
        for entry in fs::read_dir(plugins)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && inspect_plugin(&entry.path(), &entry.file_name().to_string_lossy(), &mut notes)? {
                live += 1;
            }
        }
    }
    if live > 1 { notes.push("Several Visionary plugins in Skyline. Keep one Live plugin.".into()); }
    let mut ids = BTreeMap::new();
    let mut paths = BTreeMap::new();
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
            if plugin.try_exists()? {
                if inspect_plugin(&plugin, &name, &mut notes)? {
                    if rules.is_file() && rules.metadata()?.len() <= 2 * 1024 * 1024 {
                        package = serde_json::from_slice(&fs::read(&rules)?).unwrap_or(Value::Null);
                    }
                    if package["abi"] != 1 || package["rules"]["game_version"] != "13.0.5"
                        || package["rules"]["format_version"] != 1 || !package["id"].is_string() {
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
    // Compare known paths with actual files, including mods that have no NRO.
    // Never open a path supplied by a third-party manifest outside its mod.
    let mut keys = std::collections::BTreeSet::from([
        crate::roster::traits::FIGHTER_PARAM_PATH.to_owned(),
    ]);
    for (_, package) in &folders {
        if let Some(files) = package["files"].as_object() {
            for key in files.keys() {
                if !key.is_empty() && !key.contains([':', '\\']) &&
                    key.split('/').all(|s| !matches!(s, "" | "." | "..")) {
                    keys.insert(key.clone());
                }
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
                    "Different revisions of one mod are suspended. Replace the old folder or duplicate the project as an independent mod."
                };
                notes.push(format!("{other} / {name}: {action}"));
            }
        }
        let root = mods.join(name);
        for key in &keys {
            let digest = if is_candidate {
                package["files"][key].as_str().map(str::to_owned)
            } else {
                let file = root.join(key);
                if !file.is_file() {
                    if package["files"].get(key).is_some() {
                        notes.push(format!("{name}: missing resource {key}. Reinstall the complete folder."));
                    }
                    continue;
                }
                if !file.canonicalize()?.starts_with(root.canonicalize()?) { continue; }
                Some(super::shared_export::file_digest(&file)?)
            };
            if let Some(digest) = digest {
                if package["files"][key].as_str().is_some_and(|expected| expected != digest) {
                    notes.push(format!("{name}: {key} has changed since export."));
                }
                if let Some((other, old)) = paths.get(key) {
                    if old != &digest {
                        notes.push(format!("{other} / {name}: different copies of {key}. Only one file can be loaded. Resolve this before installing."));
                    }
                } else {
                    paths.insert(key, (name, digest));
                }
            }
        }
    }
    notes.sort();
    notes.dedup();
    Ok(notes)
}

pub(super) fn confirm_export(root: &Path, package: &Value) -> Result<bool> {
    let Some(sd) = crate::scratch_dirs::emulator_sd_root() else { return Ok(true) };
    let mut candidate = package.clone();
    if !candidate["files"].is_object() {
        candidate["files"] = json!({});
        inventory(root, root, &mut candidate["files"])?;
    }
    let warnings = check(&sd, Some(&candidate)).unwrap_or_else(|e| vec![format!("Incomplete SD check: {e}")]);
    if warnings.is_empty() { return Ok(true); }
    let summary = warnings.into_iter().take(8).collect::<Vec<_>>().join("\n\n");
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
            Ok(notes) => notes.into_iter().take(12).collect::<Vec<_>>().join("\n\n"),
        },
    };
    rfd::MessageDialog::new().set_title("Installed mods")
        .set_description(format!("{result}\n\nRead-only check of Skyline and top-level mod folders. The Live report shows what actually registered.")).show();
}

#[cfg(test)]
mod tests {
    use super::*;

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
