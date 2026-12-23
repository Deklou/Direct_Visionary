//! Only an explicit editor action writes this file. The owner reads it once at boot.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read};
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

fn missing(path: &Path, error: &io::Error) -> bool {
    match error.kind() {
        ErrorKind::NotFound => true,
        // Skyline File::open reports a missing path (514) as Other.
        // Its metadata implementation maps the same result to NotFound.
        ErrorKind::Other => matches!(path.try_exists(), Ok(false)),
        _ => false,
    }
}

pub fn read(path: &Path) -> Result<Priorities, String> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if missing(path, &e) => return Ok(Priorities::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut data = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() > MAX_BYTES { return Err("Priority file exceeds 256 KiB".into()); }
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

#[test]
fn skyline_missing_priorities_require_a_confirmed_absence() {
    let existing = std::env::current_exe().unwrap();
    let absent = existing.with_extension("absent-priorities.json");
    let error = io::Error::other("Result code: 514");
    assert!(missing(&absent, &error));
    assert!(!missing(&existing, &error));
    assert!(!missing(Path::new("invalid\0path"), &error));
    assert!(!missing(&absent, &ErrorKind::PermissionDenied.into()));
}
