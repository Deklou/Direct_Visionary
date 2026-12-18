"""Regenerate the conservative cancel source catalogue from pinned lua_const.rs.

Input: skyline-smash 258a566618eb5e5540df572d6cbacf48728a1b98/src/lua_const.rs.
Run from the repository root; the file must be supplied locally.
"""
import argparse
import re
from collections import defaultdict
from pathlib import Path

PIN = "258a566618eb5e5540df572d6cbacf48728a1b98"
COMMON = "WAIT WALK WALK_BRAKE DASH RUN RUN_BRAKE TURN TURN_DASH TURN_RUN TURN_RUN_BRAKE JUMP_SQUAT JUMP JUMP_AERIAL FLY FALL FALL_AERIAL SQUAT SQUAT_WAIT SQUAT_F SQUAT_B SQUAT_RV LANDING LANDING_LIGHT LANDING_ATTACK_AIR GUARD_ON GUARD GUARD_OFF ESCAPE ESCAPE_F ESCAPE_B ESCAPE_AIR ESCAPE_AIR_SLIDE PASS APPEAL ATTACK ATTACK_100 ATTACK_DASH ATTACK_S3 ATTACK_HI3 ATTACK_LW3 ATTACK_S4_START ATTACK_S4_HOLD ATTACK_S4 ATTACK_HI4_START ATTACK_HI4_HOLD ATTACK_HI4 ATTACK_LW4_START ATTACK_LW4_HOLD ATTACK_LW4 ATTACK_AIR SPECIAL_N SPECIAL_S SPECIAL_HI SPECIAL_LW".split()
DENY = set("CATCH CAPTURE THROW CLING EAT SWALLOW BITE GRAB FINAL DAMAGE STUN DEAD REBIRTH ENTRY WIN LOSE BURY SLEEP RIDE RIDING CARRY DRAG LINK PULL PULLED TARGET HITSTOP HIT".split())
TESTS = "\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn common_actions_are_supported_without_a_fighter_exception() {\n        for kind in [0x00, 0x11, 0x18, 0x30] {\n            for status in [0x03, 0x12, 0x18, 0x27, 0x36, 0x1DF] {\n                assert!(source_allowed(kind, status));\n            }\n        }\n    }\n\n    #[test]\n    fn fighter_specific_statuses_are_not_interchangeable() {\n        assert!(source_allowed(0x18, 0x1E8)); // Ganon special_lw_end\n        assert!(!source_allowed(0x11, 0x1E8)); // Zelda final_loop\n        assert!(source_allowed(0x19, 0x1E3)); // Mewtwo special_n_shoot\n        assert!(!source_allowed(0x18, 0x1E3)); // Ganon special_air_s_catch\n        assert!(!source_allowed(0x11, 0x1E9)); // Zelda final_finish\n        assert!(!source_allowed(0x7F, 0x1E8)); // Unknown fighter\n    }\n\n    #[test]\n    fn protected_and_unknown_statuses_remain_excluded() {\n        for kind in [0x00, 0x11, 0x18, 0x30] {\n            for status in [-1, 0x10, 0x19, 0x1E, 0x41, 0x47, 0xB5, 0xB6, 0x1D9, 0x1E0, 0x7FFF] {\n                assert!(!source_allowed(kind, status));\n            }\n        }\n    }\n}\n"

def pattern(values):
    values = sorted(set(values))
    result = []
    i = 0
    while i < len(values):
        j = i
        while j + 1 < len(values) and values[j + 1] == values[j] + 1:
            j += 1
        if j - i >= 2:
            result.append(f"0x{values[i]:X}..=0x{values[j]:X}")
        else:
            result.extend(f"0x{v:X}" for v in values[i:j + 1])
        i = j + 1
    return " | ".join(result)

def candidate(name):
    return bool(re.match(r"^(?:ATTACK(?:_|$)|SPECIAL_|[A-Z0-9]+_SPECIAL_)", name)) and not DENY.intersection(name.split("_"))

def generate(source):
    values = {n: int(v, 16) for n, v in re.findall(r"^\s+(FIGHTER_[A-Z0-9_]+): (0x[0-9A-Fa-f]+),$", source, re.M)}
    groups = {}
    for symbol, status in values.items():
        match = re.fullmatch(r"FIGHTER_([A-Z0-9]+)_STATUS_KIND_([A-Z0-9_]+)", symbol)
        if not match:
            continue
        name, phase = match.groups()
        kind = values.get("FIGHTER_KIND_" + name)
        end = values.get(f"FIGHTER_{name}_STATUS_KIND_NUM")
        if kind is None or end is None or kind >= values["FIGHTER_KIND_TERM"] or not values["FIGHTER_STATUS_KIND_MAX"] <= status < end:
            continue
        group_name, statuses = groups.setdefault(kind, (name, defaultdict(list)))
        if group_name != name:
            raise ValueError(f"Ambiguous fighter {kind}")
        statuses[status].append(phase)
    lines = [
        "//! Generated conservative source catalogue for Smash 13.0.5.",
        f"//! skyline-smash {PIN}, src/lua_const.rs.",
        "//! Regenerate with plugins/slight_replica/tools/generate_cancel_sources.py.",
        "//! Names classify candidates, not a proof of runtime safety. Unknown phases,",
        "//! capture/throw/final states and protected common statuses remain excluded.",
        "",
        "pub fn source_allowed(kind: i32, status: i32) -> bool {",
        f"    if matches!(status, {pattern(values['FIGHTER_STATUS_KIND_' + n] for n in COMMON)}) {{",
        "        return true;",
        "    }",
        "    match kind {",
    ]
    for kind, (name, statuses) in sorted(groups.items()):
        selected = [status for status, names in statuses.items() if all(map(candidate, names))]
        if selected:
            lines.append(f"        0x{kind:X} => matches!(status, {pattern(selected)}), // {name}")
    lines.extend(["        _ => false,", "    }", "}", ""])
    return "\n".join(lines) + TESTS

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lua_const", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = Path("src/cancel_sources.rs")
    generated = generate(args.lua_const.read_text(encoding="utf-8"))
    if args.check:
        if output.read_text(encoding="utf-8") != generated:
            raise SystemExit("Cancel source catalogue is outdated")
    else:
        output.write_text(generated, encoding="utf-8")
