use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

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

pub(super) fn package(project: &Path, rules: Value, mut source: Option<String>) -> Result<(Value, Option<String>)> {
    let id = identity(project)?;
    let mut scripts = String::new();
    if let Some(text) = &mut source {
        // Keep the generator's native fallback until the owner commits this generation.
        let guard = "if !agent.module_accessor.is_null() && matches!(WorkModule::get_int";
        let count = text.matches("agent.acmd(\"").count();
        if count == 0 || count != text.matches(guard).count() { bail!("unverified shared ACMD guards"); }
        *text = text.replace(guard, &format!("if crate::standalone_probe::shared::enabled() && {}", &guard[3..]));
        syn::parse_file(text)?;
        scripts = format!("{:x}", Sha256::digest(text.as_bytes()));
    }
    let revision = format!("{:x}", Sha256::digest(serde_json::to_vec(&(&rules, &scripts))?));
    let envelope = json!({"abi":1,"id":id,"engine":env!("CARGO_PKG_VERSION"),"revision":revision,
        "requires":["runtime-v1"],"scripts":scripts,"rules":rules});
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
