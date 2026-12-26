"""Run real planner tests against isolated, deliberately broken copies."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
PLUGIN = Path("plugins/slight_replica/src")
PROBE = PLUGIN / "standalone_probe"
CONFLICT = "regressions::local_conflict_preserves_independent_changes"
RESTORE = "regressions::every_family_restores_after_failed_and_repeated_updates"
SESSION = "nro3::session::repeated_sessions_never_publish_a_rejected_or_stale_generation"

# Each entry needs a unique anchor, one test and the diagnostic it must produce.
QUICK = [
    ("duplicate on_flag hook", "../slight/wavedash_edge.rs", "pub(super) unsafe fn after_on_flag(",
     "#[skyline::hook(replace = smash::app::lua_bind::WorkModule::on_flag)]\npub(super) unsafe fn after_on_flag(",
     "work_on_flag_has_one_owner", "duplicate WorkModule::on_flag target"),
    ("global refusal", "compose.rs", "conflicts::Live::new(original, rows, partial)?",
     "conflicts::Live::new(original, rows, false)?", CONFLICT, "global refusal mask="),
    ("silent cancel loss", "compose.rs", "out[family] = Value::Array(combined);",
     """out[family] = Value::Array(combined);
        if family == CANCELS && !conflicts.is_empty() { out[family] = json!(original); }""",
     CONFLICT, "lost cancel_rules_scoped"),
]
EXTENDED = [
    ("cancel lost in both paths", "live/state.rs", "if v.is_null()", "if i == 2 || v.is_null()",
     CONFLICT, "missing cancel_rules_scoped"),
    ("per-mod config treated as shared", "compose.rs", 'if path == "config.json" { continue; }', "",
     "coexistence::config_is_local_but_shared_resources_still_conflict", "false resource conflict:"),
    ("ignored phase declaration", "compose.rs", "if !shared_scripts::valid_phase_declaration(&package, &rules)",
     "if false", "coexistence::phase_requirements_follow_the_rules_even_with_legacy_packages",
     "inconsistent phase declaration accepted"),
    ("ignored geometry", "live/state.rs", "i < 5 || i == 7", "i < 5 || i >= 6",
     CONFLICT, "missing hurtbox_geometry_rules_scoped"),
    ("failed restore recorded", "live/state.rs", "apply(std::array::from_fn(|i| old[i] != new[i]))?;",
     "let result = apply(std::array::from_fn(|i| old[i] != new[i])); if result.is_err() { *installed = None; return result; }",
     RESTORE, "wrong families"),
    ("stale client", "live/delivery.rs", "self.pending = None;", "",
     SESSION, "stale pending update"),
    ("lost refusal", "live/delivery.rs", "Err(reason) => self.status.rejection = Some(reason),",
     "Err(_) => self.status.rejection = None,", SESSION, "invalid receipt"),
]

MANIFEST = """[package]
name = "planner"
version = "0.1.0"
edition = "2021"
[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
[[test]]
name = "shared_runtime"
path = "tests/shared_runtime.rs"
"""


def run(root, test=None, full=False):
    env = os.environ.copy()
    env.pop("VISIONARY_REGRESSION_FULL", None)
    if full:
        env["VISIONARY_REGRESSION_FULL"] = "1"
    cmd = ["cargo", "test", "--release", "--test", "shared_runtime", "--color", "never"]
    if test:
        cmd += ["--locked", "--offline", "--", "--exact", test]
    else:
        cmd += ["--", "--nocapture"]
    return subprocess.run(cmd, cwd=root, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True, timeout=360)


def check(root, full):
    # Copy only source and public fixtures. Never edit the user's working tree.
    shutil.copytree(ROOT / PLUGIN, root / PLUGIN)
    shutil.copytree(ROOT / "tests/nro3", root / "tests/nro3")
    for path in ("tests/shared_runtime.rs", "src/shared_scripts.rs", "src/mod_priorities.rs",
                 "src/rule_identity.rs", "Cargo.lock"):
        (root / path).parent.mkdir(exist_ok=True)
        shutil.copyfile(ROOT / path, root / path)
    (root / "Cargo.toml").write_text(MANIFEST, encoding="utf-8")
    baseline = run(root, full=full)
    print(baseline.stdout, flush=True)
    if baseline.returncode:
        raise SystemExit("Baseline failed before mutation testing")
    for name, file, before, after, test, marker in QUICK + (EXTENDED if full else []):
        if f"test {test} ... ok" not in baseline.stdout:
            raise SystemExit(f"Missing baseline test: {test}")
        path = root / PROBE / file
        source = path.read_text(encoding="utf-8")
        if source.count(before) != 1:
            raise SystemExit(f"Update mutation anchor: {name}")
        path.write_text(source.replace(before, after), encoding="utf-8")
        try:
            result = run(root, test)
        finally:
            path.write_text(source, encoding="utf-8")
        if (result.returncode != 101 or f"test {test} ... FAILED" not in result.stdout
                or marker not in result.stdout or "1 failed" not in result.stdout):
            print(result.stdout)
            raise SystemExit(f"Mutation survived or failed unexpectedly: {name}")
        print(f"Detected: {name} ({test})", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="all costume sets and extended mutations")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="visionary-") as tmp:
        check(Path(tmp), args.full)
