"""Require a passing test result for every entry in the public coverage matrix."""
from pathlib import Path
import re
import sys


def check(report):
    matrix = Path(__file__).with_name("coverage.md").read_text(encoding="utf-8")
    rows = re.findall(r"^\| ([DTA]\d+) \| (.+)$", matrix, re.MULTILINE)
    required = {f"D{i:02}" for i in range(1, 9)} | {f"T{i:02}" for i in range(1, 11)}
    required.update(f"A{i:02}" for i in range(1, 24))
    keys = [key for key, _ in rows]
    if len(set(keys)) != len(keys):
        raise SystemExit("Duplicate coverage ID in tests/nro3/coverage.md")
    if missing_rows := sorted(required.difference(keys)):
        raise SystemExit("Missing coverage rows: " + ", ".join(missing_rows))
    passed = set(re.findall(r"^test ([\w:]+) \.\.\. ok$", report, re.MULTILINE))
    missing = []
    for key, row in rows:
        names = re.findall(r"`([\w:]+)`", row)
        if not names:
            raise SystemExit(f"{key}: no test specified")
        missing.extend(f"{key}: {name}" for name in names if name not in passed)
    if missing:
        raise SystemExit("Required tests missing or skipped:\n" + "\n".join(missing))
    print(f"Coverage verified for {len(rows)} rows")


if __name__ == "__main__":
    check(Path(sys.argv[1]).read_text(encoding="utf-8-sig"))
