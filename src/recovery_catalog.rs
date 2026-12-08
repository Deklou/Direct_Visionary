//! Local discovery catalog for Smash 13.0.5. It contains evidence, never gameplay rules.
use crate::recovery_policy::{ObservedSource, SourceObservation};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

const MAX_ENTRIES: usize = 32768;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
pub const FILE_NAME: &str = "recovery_sources_13_0_5.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    costume: u8,
    source: ObservedSource,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    schema: u32,
    game_version: String,
    entries: Vec<Entry>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self { schema: 1, game_version: "13.0.5".into(), entries: Vec::new() }
    }
}

impl Catalog {
    pub fn remember(&mut self, observation: SourceObservation) -> bool {
        let entry = Entry { costume: observation.costume, source: observation.source };
        if !entry.source.valid() || self.entries.contains(&entry)
            || self.entries.len() >= MAX_ENTRIES {
            return false;
        }
        self.entries.push(entry);
        true
    }

    pub fn sources(&self, kind: i32, costume: u8, motion: u64) -> Vec<ObservedSource> {
        self.entries.iter().filter(|entry| entry.costume == costume
            && entry.source.fighter_kind == kind && entry.source.motion == motion)
            .map(|entry| entry.source).collect()
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() as u64 <= MAX_BYTES, "Recovery catalog too large");
        let mut catalog: Self = serde_json::from_slice(&bytes)?;
        anyhow::ensure!(catalog.schema == 1 && catalog.game_version == "13.0.5",
            "Incompatible recovery catalog");
        anyhow::ensure!(catalog.entries.len() <= MAX_ENTRIES
            && catalog.entries.iter().all(|entry| entry.source.valid()), "Invalid recovery catalog");
        catalog.entries.sort_unstable_by_key(|entry| (
            entry.source.fighter_kind, entry.costume, entry.source.motion, entry.source.status,
            entry.source.expected == crate::recovery_policy::Fall::Special,
        ));
        catalog.entries.dedup();
        Ok(catalog)
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let directory = path.parent().ok_or_else(|| anyhow::anyhow!("No catalog directory"))?;
        std::fs::create_dir_all(directory)?;
        let mut staged = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(staged.as_file_mut(), self)?;
        staged.as_file_mut().flush()?;
        staged.as_file().sync_all()?;
        staged.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery_policy::Fall;

    fn observation() -> SourceObservation {
        SourceObservation { client: 9, costume: 0, source: ObservedSource {
            fighter_kind: 47, status: 0x1e2, motion: 0xfb29587f1, expected: Fall::Special,
        }}
    }

    #[test]
    fn catalog_survives_restart_without_retaining_socket_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut catalog = Catalog::load(&path).unwrap();
        let observed = observation();
        assert!(catalog.remember(observed));
        assert!(!catalog.remember(SourceObservation { client: 12, ..observed }));
        catalog.save(&path).unwrap();
        let mut restored = Catalog::load(&path).unwrap();
        assert_eq!(restored.sources(47, 0, observed.source.motion), vec![observed.source]);
        assert!(restored.sources(47, 1, observed.source.motion).is_empty());
        assert!(restored.sources(0, 0, observed.source.motion).is_empty());
        assert!(restored.remember(SourceObservation { costume: 1, ..observed }));
        restored.save(&path).unwrap();
        assert_eq!(Catalog::load(&path).unwrap().sources(47, 1, observed.source.motion), vec![observed.source]);
    }

    #[test]
    fn invalid_or_incompatible_catalog_is_not_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, r#"{"schema":1,"game_version":"13.0.4","entries":[]}"#).unwrap();
        assert!(Catalog::load(&path).is_err());
        std::fs::write(&path, b"broken").unwrap();
        assert!(Catalog::load(&path).is_err());
        let mut catalog = Catalog::default();
        let observed = observation();
        assert!(!catalog.remember(SourceObservation {
            source: ObservedSource { status: 0x47, ..observed.source }, ..observed
        }));
    }
}
