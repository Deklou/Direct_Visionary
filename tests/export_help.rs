//! Classic ACMD and the complete mod folder have different export capabilities.
use std::path::Path;

#[test]
fn export_help_does_not_describe_supported_edits_as_live_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stale = Vec::new();
    for (file, guidance) in [
        ("app.rs", "Export mod… requires an enabled capsule with Normal status"),
        ("app/cancels.rs", "Export mod… use enabled cancels"),
        ("app/movement_trial.rs", "Choose Apply to save these events for export"),
        ("app/recovery.rs", "Special fall · Live and Export mod…"),
        ("app/self_damage.rs", "Export mod… support native triggers"),
        ("app/attacker_hitlag.rs", "Export mod… includes this setting for verified attack phases"),
        ("app/additional_hitstun.rs", "Export mod… includes verified edits"),
        ("app/acmd_banks.rs", "ACMD source export cannot include this setting"),
        ("mod_export.rs", "ACMD source export cannot include this setting"),
    ] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        let mut mentions_full_export = false;
        for (index, line) in source.lines().enumerate() {
            if line.trim_start().starts_with("//") || !line.contains('"') {
                continue;
            }
            mentions_full_export |= line.contains("Export mod…") && line.contains(guidance);
            if ["Live only · Cancel help", "Live only · native landing",
                "direct fighter hits. Live only.", "override this value. Live only.",
                "Standalone Smashline export is not implemented",
                "live-only in this build", "Standalone export is not supported",
                "Not exported to a standalone mod", "and standalone export are not supported",
                "standalone mod export does not install", "is not installed by standalone mod export",
            ].iter().any(|phrase| line.contains(*phrase)) {
                stale.push(format!("{file}:{}", index + 1));
            }
        }
        assert!(mentions_full_export, "Missing full export guidance in {file}");
    }
    assert!(stale.is_empty(), "Outdated export guidance in {stale:?}");
}
