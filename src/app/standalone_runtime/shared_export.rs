use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// Created only on explicit shared export. Opening or saving a V24 project stays unchanged.
fn identity(project: &Path) -> Result<String> {
    let path = project.with_extension("visionary-id");
    if !path.try_exists()? {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("project ID: {e}"))?;
        let id = u128::from_le_bytes(bytes);
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("project directory")?)?;
        use std::io::Write;
        writeln!(temp, "{id:032x}")?;
        temp.persist_noclobber(&path)?;
    }
    let id = std::fs::read_to_string(path)?.trim().to_owned();
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        bail!("invalid .visionary-id next to project");
    }
    Ok(id)
}

// Report only collisions between known exports. ARCropolis owns the actual files.
fn inventory(root: &Path, dir: &Path, files: &mut Value) -> Result<()> {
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
            let mut input = std::fs::File::open(&path)?;
            let mut digest = Sha256::new();
            let mut buf = [0u8; 16384];
            loop {
                use std::io::Read;
                let n = input.read(&mut buf)?;
                if n == 0 { break; }
                digest.update(&buf[..n]);
            }
            if !files[&key].is_null() { bail!("ambiguous resource path {key}"); }
            files[&key] = json!(hex(&digest.finalize()));
        }
    }
    Ok(())
}

pub(super) fn package(project: &Path, root: &Path, rules: Value, mut source: Option<String>) -> Result<(Value, Option<String>)> {
    let id = identity(project)?;
    let mut scripts = String::new();
    if let Some(text) = &mut source {
        // Keep the generator's native fallback until the owner commits this generation.
        let guard = "if !agent.module_accessor.is_null() && matches!(WorkModule::get_int";
        let count = text.matches("agent.acmd(\"").count();
        if count == 0 || count != text.matches(guard).count() { bail!("unverified shared ACMD guards"); }
        *text = text.replace(guard, &format!("if crate::standalone_probe::shared::enabled() && {}", &guard[3..]));
        syn::parse_file(text)?;
        scripts = hex(&Sha256::digest(text.as_bytes()));
    }
    let mut files = json!({});
    inventory(root, root, &mut files)?;
    let revision = hex(&Sha256::digest(serde_json::to_vec(&(&rules, &scripts, &files))?));
    let envelope = json!({"abi":1,"id":id,"engine":env!("CARGO_PKG_VERSION"),"revision":revision,
        "requires":["runtime-v1"],"scripts":scripts,"rules":rules,"files":files});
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
mod binary_tests {
    use super::*;

    #[test]
    fn verify_exported_symbol_and_not_just_embedded_text() {
        let mut image = vec![0u8; 200];
        image[0x70] = 128;
        image[0x74] = 24;
        image[0x78] = 152;
        image[0x7c] = 24;
        let name = b"visionary_register_v1\0";
        image[128..128 + name.len()].copy_from_slice(name);
        assert!(verify_endpoint(&image).is_err());
        image[156] = 0x12;
        image[158] = 1;
        verify_endpoint(&image).unwrap();
        image[0x7c] = 48;
        image.copy_within(152..176, 176);
        assert!(verify_endpoint(&image).is_err());
        assert!(verify_endpoint(&image[..160]).is_err());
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
        let (a, _) = package(&project, &root, json!({}), None).unwrap();
        std::fs::write(&file, "def").unwrap();
        let (b, _) = package(&project, &root, json!({}), None).unwrap();
        assert_eq!(a["id"], b["id"]);
        assert_ne!(a["files"]["fighter/param.prc"], b["files"]["fighter/param.prc"]);
        assert_ne!(a["revision"], b["revision"]);
        assert_eq!(std::fs::read_to_string(&project).unwrap(), "{}");
    }
}
