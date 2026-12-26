use crate::mod_project::{finish_identity, read_mod_id, write_id, PendingIdentity};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

fn compatible(field: &str, value: &crate::mod_project::ParamValue) -> bool {
    use crate::mod_project::ParamValue;
    matches!(field, "air_accel_x_mul" | "air_brake_x" | "air_speed_x_stable"
        | "dash_speed" | "ground_brake" | "run_accel_add" | "walk_accel_mul"
        | "walk_speed_max" | "weight")
        && matches!(value, ParamValue::Float(n) if n.is_finite() && n.abs() <= 1_000_000.0)
}

pub(super) fn can_embed_traits(project: &crate::mod_project::ModProjectFile) -> bool {
    let mut found = false;
    for edits in project.fighters.values() {
        for (field, value) in crate::roster::traits::edits_for(&edits.params) {
            if !compatible(field, value) { return false; }
            found = true;
        }
    }
    found
}

// Keep mixed and unverified parameters on the existing PRC path.
// The temporary PRC is also our reference for the value and type actually exported.
pub(super) fn embed_traits(
    root: &Path,
    project: &crate::mod_project::ModProjectFile,
    snapshot: &mut Value,
) -> Result<()> {
    use crate::roster::traits::{edits_for, FighterTraits, FIGHTER_PARAM_PATH};
    let path = root.join(FIGHTER_PARAM_PATH);
    let mut rows = std::collections::BTreeMap::new();
    for (fighter, edits) in &project.fighters {
        let fields = edits_for(&edits.params);
        if fields.is_empty() { continue; }
        let labels = fields.keys().map(|key| (hash40::hash40(key).0, key.clone())).collect();
        let table = FighterTraits::open(&path, fighter, &labels)?;
        for (field, value) in fields {
            if !compatible(field, value) {
                return Ok(());
            }
            if table.get(field) != Some(value) {
                bail!("fighter_param.prc: {fighter}.{field} differs from the saved edit");
            }
        }
        rows.insert(fighter, fields);
    }
    if !rows.is_empty() {
        snapshot["trait_rules"] = Value::Array(rows.into_iter().map(|(fighter, fields)|
            json!({"fighter":fighter,"fields":fields})).collect());
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn new_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("project ID: {e}"))?;
    Ok(hex(&bytes))
}

fn identity(project: &Path) -> Result<String> {
    finish_identity(project)?;
    if let Some(id) = read_mod_id(project)? { return Ok(id); }
    let id = new_id()?;
    write_id(project, &id)?;
    Ok(id)
}

pub(in crate::app) fn save_copy(
    project: &crate::mod_project::ModProjectFile, source: Option<&Path>,
    dest: &Path, assets: &str, independent: bool,
) -> Result<()> {
    let dir = dest.parent().context("missing project folder")?;
    if dest.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("json")) {
        bail!("Choose a .json project file");
    }
    let id = if independent {
        if dir.read_dir()?.next().is_some() {
            bail!("Choose an empty folder for the independent mod and its assets");
        }
        Some(new_id()?)
    } else {
        source.map(read_mod_id).transpose()?.flatten()
    };
    finish_identity(dest)?;
    let existing = read_mod_id(dest)?;
    if existing.is_some() && existing != id {
        bail!("Destination belongs to another mod. Choose a new project file.");
    }
    let temp = crate::mod_export::stage_project(project, dest, assets)?;
    if let (None, Some(id)) = (existing, id) {
        if dest.try_exists()? && crate::mod_project::file_state(dest)? == crate::mod_project::file_state(temp.path())? {
            // Le contenu est déjà publié. Seule l’identité reste à créer.
            return write_id(dest, &id);
        }
        let guard = PendingIdentity::begin(dest, temp.path(), &id)?;
        temp.persist(dest)?;
        drop(guard);
        finish_identity(dest).context("Project saved, identity recovery pending")?;
    } else {
        temp.persist(dest)?;
    }
    Ok(())
}

// Report only collisions between known exports. ARCropolis owns the actual files.
pub(super) fn file_digest(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut input = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut buf = [0u8; 16384];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 { break; }
        digest.update(&buf[..n]);
    }
    Ok(hex(&digest.finalize()))
}

pub(super) fn inventory(root: &Path, dir: &Path, files: &mut Value) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            inventory(root, &path, files)?;
        } else if kind.is_file() {
            let key = path.strip_prefix(root)?.to_str().context("non-UTF8 resource")?
                .replace('\\', "/").to_ascii_lowercase();
            if matches!(key.as_str(), "info.toml" | "readme.md") { continue; }
            if !files[&key].is_null() { bail!("ambiguous resource path {key}"); }
            files[&key] = json!(file_digest(&path)?);
        }
    }
    Ok(())
}

pub(super) fn package(project: &Path, root: &Path, rules: Value, source: Option<super::HybridSource>,
    model: &crate::mod_project::ModProjectFile) -> Result<(Value, Option<String>)> {
    let id = identity(project)?;
    let mut scripts = String::new();
    let (mut source, script_groups) = match source {
        Some(source) => (Some(source.text), source.groups),
        None => (None, Default::default()),
    };
    if let Some(text) = &mut source {
        // Keep the generator's native fallback until the owner commits this generation.
        let guard = "if !agent.module_accessor.is_null() && matches!(WorkModule::get_int";
        let count = text.matches("agent.acmd(\"").count();
        if count == 0 || count != text.matches(guard).count() { bail!("unverified shared ACMD guards"); }
        *text = text.replace(guard, &format!("if crate::standalone_probe::shared::enabled() && {}", &guard[3..]));
        syn::parse_file(text)?;
        if script_groups.iter().map(|group| group.scripts.len()).sum::<usize>() != count {
            bail!("incomplete shared ACMD registrations");
        }
        scripts = hex(&Sha256::digest(text.as_bytes()));
    }
    let mut files = json!({});
    inventory(root, root, &mut files)?;
    let revision = hex(&Sha256::digest(serde_json::to_vec(&(&rules, &scripts, &files))?));
    let mut requires = vec!["runtime-v1"];
    if rules.get("trait_rules").is_some() { requires.push("traits-v1"); }
    let mut targets = std::collections::BTreeMap::new();
    let mut script_fighters = std::collections::BTreeMap::new();
    for (fighter, edits) in &model.fighters {
        let Some(kind) = super::fighter_kind_id(fighter) else { continue };
        let agent = hash40::hash40(fighter).0;
        if script_groups.iter().any(|g| g.agent == agent) {
            script_fighters.insert(agent, (kind, fighter));
        }
        let display = crate::data::fighter_display_name(fighter);
        for motion in edits.scoped_acmd.iter().flat_map(|b| b.edits.move_sources.keys())
            .chain(edits.cancel_rules.keys()).chain(edits.move_sources.keys()) {
            let hash = super::VisionaryApp::motion_hash_from_name(motion);
            targets.insert(format!("{kind}:{hash}"), format!("{display} / {motion}"));
        }
    }
    if !script_groups.iter().all(|g| script_fighters.contains_key(&g.agent)) {
        script_fighters.clear();
    }
    let mut envelope = json!({"abi":1,"id":id,"engine":env!("CARGO_PKG_VERSION"),"revision":revision,
        "name":model.name,"targets":targets,"script_fighters":script_fighters,
        "requires":requires,"scripts":scripts,"script_groups":script_groups,"rules":rules,"files":files});
    let phases = crate::mod_export::shared_scripts::phase_commands(&rules);
    if !phases.is_empty() {
        envelope["required_phase_commands"] = json!(phases);
    }
    if serde_json::to_vec_pretty(&envelope)?.len() > 2 * 1024 * 1024 {
        bail!("shared snapshot exceeds 2 MiB");
    }
    Ok((envelope, source))
}

pub(super) fn verify_endpoint(image: &[u8]) -> Result<()> {
    let word = |offset: usize| -> Result<usize> {
        Ok(u32::from_le_bytes(image.get(offset..offset + 4).context("short NRO")?.try_into()?) as usize)
    };
    let strings = word(0x70)?;
    let symbols = word(0x78)?;
    let names = image.get(strings..strings + word(0x74)?).context("NRO strings")?;
    let table = image.get(symbols..symbols + word(0x7c)?).context("NRO symbols")?;
    let mut count = 0;
    for entry in table.chunks_exact(24) {
        let offset = u32::from_le_bytes(entry[..4].try_into()?) as usize;
        if entry[4] == 0x12 && entry[5] == 0 && entry[6..8] != [0, 0]
            && names.get(offset..).is_some_and(|s| s.starts_with(b"visionary_register_v1\0")) {
            count += 1;
        }
    }
    if count != 1 { bail!("missing or ambiguous shared NRO endpoint"); }

    // A public hook name is safe for the owner only if its own references
    // cannot resolve to another NRO. Inspect both ELF64 RELA tables in MOD0.
    let module = word(4)?;
    if image.get(module..module + 4) != Some(b"MOD0") { bail!("missing MOD0"); }
    let mut pos = module + word(module + 4)?;
    let mut tags = std::collections::BTreeMap::new();
    loop {
        let tag = word(pos)?;
        if tag == 0 { break; }
        tags.insert(tag, word(pos + 8)?);
        pos += 16;
    }
    for (address, size) in [(7, 8), (23, 2)] {
        let start = *tags.get(&address).context("missing NRO relocation address")?;
        let len = *tags.get(&size).context("missing NRO relocation size")?;
        if len % 24 != 0 { bail!("invalid NRO relocation size"); }
        let relocs = image.get(start..start + len).context("invalid NRO relocation table")?;
        for reloc in relocs.chunks_exact(24) {
            let index = u32::from_le_bytes(reloc[12..16].try_into()?) as usize;
            let entry = table.get(index * 24..index * 24 + 24).context("invalid NRO relocation symbol")?;
            if entry[4] == 0x12 && entry[6..8] != [0, 0] {
                bail!("shared NRO still resolves a local function by name");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_traits_replace_the_staged_common_file() {
        use crate::mod_project::{ModProjectFile, ParamValue};
        use crate::roster::traits::{test_file, FIGHTER_PARAM_PATH};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FIGHTER_PARAM_PATH);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        prc::save(&file, &test_file(&[("mario", 98., 3)])).unwrap();
        let mut project = ModProjectFile::default();
        let edit = |project: &mut ModProjectFile, key: &str, value| {
            let params = &mut project.fighters.entry("mario".into()).or_default().params;
            params.files.insert(FIGHTER_PARAM_PATH.into(), [(key.to_owned(), value)].into());
        };
        let mut snapshot = json!({});
        assert!(!can_embed_traits(&project));
        edit(&mut project, "jump_squat_frame", ParamValue::I32(3));
        assert!(!can_embed_traits(&project));
        embed_traits(dir.path(), &project, &mut snapshot).unwrap();
        assert!(file.is_file() && snapshot.get("trait_rules").is_none());
        edit(&mut project, "weight", ParamValue::Float(99.));
        assert!(can_embed_traits(&project));
        assert!(embed_traits(dir.path(), &project, &mut snapshot).is_err());
        assert!(file.is_file());
        edit(&mut project, "weight", ParamValue::Float(98.));
        embed_traits(dir.path(), &project, &mut snapshot).unwrap();
        assert!(!file.exists());
        assert_eq!(snapshot["trait_rules"][0]["fields"]["weight"]["Float"], 98.0);
    }

    #[test]
    fn save_as_preserves_identity_and_independent_copy_cannot_replace_it() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.json");
        let copy = dir.path().join("copy.json");
        let fresh = dir.path().join("fresh");
        std::fs::create_dir(&fresh).unwrap();
        let fork = fresh.join("modproject.json");
        let project = crate::mod_project::ModProjectFile::default();
        let id = identity(&original).unwrap();
        save_copy(&project, Some(&original), &copy, "assets", false).unwrap();
        assert_eq!(identity(&copy).unwrap(), id);
        save_copy(&project, Some(&copy), &fork, "assets", true).unwrap();
        assert_ne!(identity(&fork).unwrap(), id);
        assert!(save_copy(&project, Some(&fork), &copy, "assets", false).is_err());
        assert!(save_copy(&project, Some(&copy), &copy, "assets", true).is_err());
        assert_eq!(identity(&copy).unwrap(), id);
    }

    #[test]
    fn identity_survives_reexport_and_does_not_depend_on_display_name() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.json");
        let b = dir.path().join("b.json");
        let id = identity(&a).unwrap();
        assert_eq!(identity(&a).unwrap(), id);
        assert_ne!(identity(&b).unwrap(), id);
        std::fs::write(a.with_extension("visionary-id"), "damaged").unwrap();
        assert!(identity(&a).is_err());
    }
}

#[cfg(test)]
pub(super) mod binary_tests {
    use super::*;

    pub(in crate::app::standalone_runtime) fn endpoint_fixture() -> Vec<u8> {
        let mut image = vec![0u8; 336];
        image[4] = 200;
        image[200..204].copy_from_slice(b"MOD0");
        image[204] = 8;
        for (i, tag) in [7, 8, 23, 2].into_iter().enumerate() {
            image[208 + i * 16] = tag;
        }
        image[0x70] = 128;
        image[0x74] = 24;
        image[0x78] = 152;
        image[0x7c] = 24;
        let name = b"visionary_register_v1\0";
        image[128..128 + name.len()].copy_from_slice(name);
        image[156] = 0x12;
        image[158] = 1;
        image
    }

    #[test]
    fn verify_exported_symbol_and_not_just_embedded_text() {
        let mut image = endpoint_fixture();
        image[156] = 0;
        assert!(verify_endpoint(&image).is_err());
        image[156] = 0x12;
        verify_endpoint(&image).unwrap();
        image[216..220].copy_from_slice(&288u32.to_le_bytes());
        image[232] = 24;
        assert!(verify_endpoint(&image).is_err());
        image[232] = 0;
        image[0x7c] = 48;
        image.copy_within(152..176, 176);
        assert!(verify_endpoint(&image).is_err());
        assert!(verify_endpoint(&image[..160]).is_err());
    }

    #[test]
    fn export_declares_only_used_attack_phases() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("export");
        std::fs::create_dir(&root).unwrap();
        let project = dir.path().join("modproject.json");
        std::fs::write(&project, "{}").unwrap();
        let model = crate::mod_project::ModProjectFile::default();
        let export = |names: &[&str]| {
            let hits: Vec<_> = names.iter().map(|name| json!({"inject":{"command":name}})).collect();
            package(&project, &root, json!({"hitbox_rules_scoped":hits}), None, &model).unwrap().0
        };
        assert!(export(&["ATTACK"]).get("required_phase_commands").is_none());
        let phases = export(&["ATTACK_PHASE", "ATTACK_NEW", "ATTACK_PHASE", "ATTACK"]);
        assert_eq!(phases["required_phase_commands"], json!(["ATTACK_NEW", "ATTACK_PHASE"]));
        assert_eq!(phases["requires"], json!(["runtime-v1"]));
    }

    #[test]
    fn resource_digest_changes_without_touching_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("export");
        std::fs::create_dir_all(root.join("fighter")).unwrap();
        let file = root.join("fighter/Param.prc");
        let project = dir.path().join("modproject.json");
        std::fs::write(&project, "{}").unwrap();
        std::fs::write(&file, "abc").unwrap();
        let model = crate::mod_project::ModProjectFile::default();
        let (a, _) = package(&project, &root, json!({}), None, &model).unwrap();
        std::fs::write(&file, "def").unwrap();
        let (b, _) = package(&project, &root, json!({}), None, &model).unwrap();
        assert_eq!(a["id"], b["id"]);
        assert_ne!(a["files"]["fighter/param.prc"], b["files"]["fighter/param.prc"]);
        assert_ne!(a["revision"], b["revision"]);
        assert_eq!(std::fs::read_to_string(&project).unwrap(), "{}");
    }
}

#[cfg(test)]
mod interruptions {
    use super::*;
    use crate::mod_export::{stage_project, write_portable_project};
    use crate::mod_project::ModProjectFile;
    use std::fs;

    #[test]
    fn hors_jeu_g08_arret_du_processus() {
        const VAR: &str = "V75_CHILD_INTERRUPTION";
        const PREFIX: &str = "visionary-recovery-";
        if let Ok(phase) = std::env::var(VAR) {
            assert!(matches!(phase.as_str(), "before" | "after"));
            let dir = std::env::current_dir().unwrap().canonicalize().unwrap();
            assert_eq!(dir.parent().unwrap(), std::env::temp_dir().canonicalize().unwrap());
            assert!(dir.file_name().unwrap().to_string_lossy().starts_with(PREFIX));
            let path = dir.join("simulation.json");
            let p = ModProjectFile { name: "apres".into(), ..Default::default() };
            let staged = stage_project(&p, &path, "assets").unwrap();
            let _guard = PendingIdentity::begin(&path, staged.path(), &"ef".repeat(16)).unwrap();
            if phase == "after" {
                staged.persist(&path).unwrap();
            }
            // Sortie sans dérouler la pile ni exécuter les destructeurs.
            std::process::exit(19);
        }
        for published in [false, true] {
            let dir = tempfile::Builder::new().prefix(PREFIX).tempdir().unwrap();
            let path = dir.path().join("simulation.json");
            let old = ModProjectFile { name: "avant".into(), ..Default::default() };
            write_portable_project(&old, &path, "assets").unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("hors_jeu_g08_arret_du_processus")
                .current_dir(dir.path())
                .env(VAR, if published { "after" } else { "before" })
                .output().unwrap().status;
            assert_eq!(status.code(), Some(19));
            let expected = published.then(|| "ef".repeat(16));
            assert_eq!(read_mod_id(&path).unwrap(), expected);
            finish_identity(&path).unwrap();
            let read: ModProjectFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(read.name, if published { "apres" } else { "avant" });
            assert_eq!(read_mod_id(&path).unwrap(), expected);
            assert!(!path.with_extension("visionary-pending").exists());
        }
    }

    #[test]
    fn hors_jeu_g08_reprise_entre_les_ecritures() {
        for exists in [false, true] {
            for cut in 0..=3 {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("projet.json");
                let pending = path.with_extension("visionary-pending");
                let id = "ab".repeat(16);
                let old = ModProjectFile { name: "avant".into(), ..Default::default() };
                let new = ModProjectFile { name: "apres".into(), ..Default::default() };
                if exists {write_portable_project(&old, &path, "assets").unwrap();}
                let before = fs::read(&path).ok();
                {
                    let staged = stage_project(&new, &path, "assets").unwrap();
                    if cut >= 1 {
                        let guard = PendingIdentity::begin(&path, staged.path(), &id).unwrap();
                        assert!(finish_identity(&path).is_err());
                        if cut >= 2 {staged.persist(&path).unwrap();}
                        drop(guard);
                        if cut == 3 {write_id(&path, &id).unwrap();}
                    }
                }
                let expected = if cut < 2 { None } else { Some(id.clone()) };
                assert_eq!(read_mod_id(&path).unwrap(), expected);
                assert_eq!(pending.exists(), cut >= 1);
                for _ in 0..2 {
                    finish_identity(&path).unwrap();
                    assert!(!pending.exists());
                    assert_eq!(read_mod_id(&path).unwrap(), expected);
                    if cut < 2 {assert_eq!(fs::read(&path).ok(), before);}
                    else {
                        let p: ModProjectFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                        assert_eq!(p.name, "apres");
                        assert_eq!(identity(&path).unwrap(), id);
                    }
                }
            }
        }
    }

    #[test]
    fn hors_jeu_g08_journal_ou_destination_modifiee() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("projet.json");
        let pending = path.with_extension("visionary-pending");
        let id = "12".repeat(16);
        let new = ModProjectFile { name: "apres".into(), ..Default::default() };
        let staged = stage_project(&new, &path, "assets").unwrap();
        drop(PendingIdentity::begin(&path, staged.path(), &id).unwrap());
        fs::write(&path, b"autre").unwrap();
        assert!(finish_identity(&path).is_err());
        assert!(read_mod_id(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"autre");
        assert!(pending.is_file());
        fs::write(&pending, b"{").unwrap();
        assert!(finish_identity(&path).is_err());
        assert!(read_mod_id(&path).is_err());
        assert_eq!(fs::read(&pending).unwrap(), b"{");
    }
}
