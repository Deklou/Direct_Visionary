use super::*;
use std::path::Path;

fn projects_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/validation_projects")
}

fn load_case(name: &str) -> ModProjectFile {
    let path = projects_root().join(name).join(PROJECT_FILE_NAME);
    let json = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut project: ModProjectFile = serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    project.migrate().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(project.version, PROJECT_VERSION);
    assert!(!project.name.trim().is_empty());
    project
}

#[test]
fn validation_projects_round_trip() {
    let mut count = 0;
    for entry in std::fs::read_dir(projects_root()).unwrap() {
        let entry = entry.unwrap();
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        let name = entry.file_name().into_string().unwrap();
        let project = load_case(&name);
        let canonical = serde_json::to_value(&project).unwrap();
        let mut reloaded: ModProjectFile = serde_json::from_value(canonical.clone()).unwrap();
        reloaded.migrate().unwrap();
        assert_eq!(serde_json::to_value(&reloaded).unwrap(), canonical, "{name}");
        count += 1;
    }
    assert!(count >= 3, "missing validation projects");
}

#[test]
fn validation_vanilla_resets_mechanics() {
    let project = load_case("vanilla");
    assert!(project.is_empty());
    assert!(project.fighters.is_empty());
    assert!(project.roster.file_edits_empty());
    assert_eq!(project.roster.mechanics, MechanicsConfig::default());
    assert_eq!(project.roster.mechanics.wire(), wavedash_config::Snapshot::default());
}

#[test]
fn validation_ledge_hogging_is_independent() {
    let project = load_case("ledge-hogging");
    assert!(!project.is_empty());
    assert!(project.fighters.is_empty());
    assert!(project.roster.file_edits_empty());
    let mechanics = project.roster.mechanics;
    assert_eq!(mechanics.edit_count(), 1);
    let wire = mechanics.wire();
    assert!(wire.valid());
    assert!(wire.ledge_hogging);
    assert!(!wire.active());
    assert!(wire.fighters.is_empty());
    assert_eq!(wire.global, wavedash_config::Settings::default());
}

#[test]
fn validation_wavedash_banjo_is_fighter_scoped() {
    let project = load_case("wavedash-banjo");
    assert!(!project.is_empty());
    assert!(project.fighters.is_empty());
    assert!(project.roster.file_edits_empty());
    let mechanics = project.roster.mechanics;
    assert_eq!(mechanics.edit_count(), 1);
    assert_eq!(mechanics.fighters.len(), 1);
    let wire = mechanics.wire();
    assert!(wire.valid());
    assert!(!wire.ledge_hogging);
    assert!(wire.active());
    assert_eq!(wire.global, wavedash_config::Settings::default());
    let expected = wavedash_config::Settings {
        ignore_staling: true,
        ..Default::default()
    };
    let banjo = crate::app::fighter_kind_id("buddy").unwrap();
    let mario = crate::app::fighter_kind_id("mario").unwrap();
    assert_ne!(banjo, mario);
    assert_eq!(wire.for_kind(banjo), expected);
    assert_eq!(wire.for_kind(mario), wavedash_config::Settings::default());
}

#[test]
fn validation_wavedash_global_preserves_fighter_overrides() {
    let project = load_case("wavedash-global");
    assert!(!project.is_empty());
    assert!(project.fighters.is_empty());
    assert!(project.roster.file_edits_empty());
    let wire = project.roster.mechanics.wire();
    assert!(wire.valid());
    assert!(!wire.ledge_hogging);
    assert!(wire.active());
    assert_eq!(wire.fighters.len(), 1);
    let global = wavedash_config::Settings {
        edge_cancel: true,
        ..Default::default()
    };
    let override_settings = wavedash_config::Settings {
        ignore_staling: true,
        ..Default::default()
    };
    assert_eq!(wire.global, global);
    let mario = crate::app::fighter_kind_id("mario").unwrap();
    let mariod = crate::app::fighter_kind_id("mariod").unwrap();
    let banjo = crate::app::fighter_kind_id("buddy").unwrap();
    assert_eq!(wire.for_kind(mario), global);
    assert_eq!(wire.for_kind(mariod), global);
    assert_eq!(wire.for_kind(banjo), override_settings);
}
