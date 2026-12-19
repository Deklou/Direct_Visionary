import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "validation.ps1"
FIXTURES = ROOT / "tests" / "validation_projects"
POWERSHELL = shutil.which("powershell.exe") or shutil.which("pwsh")


@unittest.skipUnless(POWERSHELL, "PowerShell required")
class ValidationCopyTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.destination = Path(temporary.name).resolve()
        self.env = dict(os.environ, TEMP=str(self.destination),
                        TMP=str(self.destination), TMPDIR=str(self.destination))

    def invoke(self, *args, success=True):
        result = subprocess.run(
            [POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
             "-File", str(SCRIPT), *args],
            cwd=ROOT, env=self.env, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace",
            timeout=30,
        )
        self.assertEqual(result.returncode == 0, success, result.stdout)
        return result.stdout.strip()

    def test_lists_without_creating_projects(self):
        listed = self.invoke().splitlines()
        expected = sorted(path.parent.name for path in FIXTURES.glob("*/modproject.json"))
        self.assertEqual(sorted(listed), expected)
        self.assertEqual(list(self.destination.iterdir()), [])

    def test_unique_copies_preserve_source(self):
        for case in ("vanilla", "ledge-hogging", "wavedash-banjo"):
            with self.subTest(case=case):
                reference = FIXTURES / case / "modproject.json"
                before = reference.read_bytes()
                first = Path(self.invoke("-Case", case)).resolve()
                self.assertEqual(first.name, "modproject.json")
                self.assertEqual(first.parent.parent, self.destination)
                self.assertEqual(first.read_bytes(), before)
                first.write_text("changed by test")
                second = Path(self.invoke("-Case", case)).resolve()
                self.assertNotEqual(first, second)
                self.assertEqual(second.read_bytes(), before)
                self.assertEqual(first.read_text(), "changed by test")
                self.assertEqual(reference.read_bytes(), before)

    def test_unknown_and_traversal_refused(self):
        self.invoke("-Case", "not-a-scenario", success=False)
        self.invoke("-Case", "../vanilla", success=False)
        self.assertEqual(list(self.destination.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
