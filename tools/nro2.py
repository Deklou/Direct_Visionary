"""Run with python3 under WSL from the repository root. No deployment."""
import argparse
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PLUGIN = ROOT / "plugins/slight_replica"
TARGET = PLUGIN / "target-runtime-sound"
FIXTURES = [("a_marth", 21, 41277334910, 4, 20.0),
            ("b_drmario", 18, 46371980006, 3, 30.0)]


def payload(kind, motion, count, damage):
    rules = [dict(fighter_kind=kind, motion=motion, hitbox_id=i,
                  costume_slots=list(range(8)), suppress=False,
                  overrides=dict(damage=damage)) for i in range(count)]
    return json.dumps(dict(format_version=1, game_version="13.0.5",
                           hitbox_rules_scoped=rules, cancel_rules_scoped=[],
                           recovery_rules_scoped=[], spawn_rules_scoped=[]),
                      indent=2, sort_keys=True).encode()


def inspect(image, raw, shared):
    if image[16:20] != b"NRO0" or (raw is not None and image.count(raw) != 1):
        raise ValueError("Invalid NRO or unexpected embedded payload")
    strings, size, table, length = struct.unpack_from("<4I", image, 0x70)
    names = image[strings:strings + size]
    exports = {}
    for off in range(table, table + length, 24):
        index, flags, visibility, section, addr, _ = struct.unpack_from("<IBBHQQ", image, off)
        if section and flags == 0x12 and visibility == 0:
            exports[names[index:].split(b"\0", 1)[0]] = addr
    if (b"visionary_nro2_register_v1" in exports) != shared:
        raise ValueError("Wrong registration ABI for this mode")
    if raw is None:
        return dict(register=hex(exports[b"visionary_nro2_register_v1"]),
                    hook_attack=hex(exports[b"hook_attack"]))
    return dict(payload=hex(image.index(raw)), hook_attack=hex(exports[b"hook_attack"]))


def build_live():
    env = dict(os.environ, CARGO_TARGET_DIR=str(TARGET),
               RUSTFLAGS="-C link-arg=-Wl,--gc-sections")
    subprocess.run(["cargo", "skyline", "build", "--release", "--features",
                    "nro2-live"], cwd=PLUGIN, env=env, check=True)
    name = "lib_effect_viewer.nro"
    image = (TARGET / "aarch64-skyline-switch/release" / name).read_bytes()
    offsets = inspect(image, None, True)
    out = Path(tempfile.mkdtemp(prefix="nro2-live-", dir=ROOT.parent))
    (out / name).write_bytes(image)
    (out / "offsets.json").write_text(json.dumps(offsets, indent=2))
    print("Verified Live probe:", out)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--live", action="store_true", help="Build just the Live host")
    if parser.parse_args().live:
        build_live()
        return
    out = Path(tempfile.mkdtemp(prefix="nro2-", dir=ROOT.parent))
    print("Output:", out, flush=True)
    offsets = {}
    for mode in ("trace", "share"):
        for name, *args in FIXTURES:
            folder = out / mode / name
            folder.mkdir(parents=True)
            rules = folder / "runtime_rules.json"
            raw = payload(*args)
            rules.write_bytes(raw)
            env = dict(os.environ, VISIONARY_RUNTIME_RULES=str(rules),
                       CARGO_TARGET_DIR=str(TARGET),
                       RUSTFLAGS="-C link-arg=-Wl,--gc-sections")
            subprocess.run(["cargo", "skyline", "build", "--release", "--features",
                            "nro2-" + mode], cwd=PLUGIN, env=env, check=True)
            image = (TARGET / "aarch64-skyline-switch/release/lib_effect_viewer.nro").read_bytes()
            offsets[f"{mode}/{name}"] = inspect(image, raw, mode == "share")
            (folder / "plugin.nro").write_bytes(image)
            (folder / "info.toml").write_text(
                f'display_name = "NRO2 {mode} {name}"\nauthors = "Visionary"\n'
                'version = "1.0.0"\ndescription = "ATTACK probe"\ncategory = "Misc"\n')
    (out / "offsets.json").write_text(json.dumps(offsets, indent=2))
    print("Verified four packages:", out)


if __name__ == "__main__":
    main()
