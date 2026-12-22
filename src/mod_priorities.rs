//! Only an explicit editor action writes this file. The owner reads it once at boot.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "slight/visionary-priorities-v1.json";
pub const MAX_BYTES: usize = 256 * 1024;
pub type Priorities = BTreeMap<String, String>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Choice {
    pub key: String,
    pub target: String,
    pub options: BTreeMap<String, String>,
    pub applied: Option<String>,
}

pub fn read(path: &Path) -> Result<Priorities, String> {
    use std::io::{ErrorKind, Read};
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Priorities::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut data = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() > MAX_BYTES { return Err("Priority file exceeds 256 KiB".into()); }
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}
