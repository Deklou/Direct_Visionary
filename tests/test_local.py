import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
POWERSHELL = shutil.which("powershell.exe") or shutil.which("pwsh")
BRANCH = "test/local"


@unittest.skipUnless(POWERSHELL, "PowerShell required")
class LocalTestWorkflow(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.origin = root / "origin.git"
        self.seed = root / "seed"
        self.local = root / "local"
        self.env = dict(os.environ, GIT_CONFIG_NOSYSTEM="1",
                        GIT_CONFIG_GLOBAL=str(root / "empty.gitconfig"), GIT_TERMINAL_PROMPT="0")
        self.git(root, "init", "--bare", "-b", "main", str(self.origin))
        self.git(root, "init", "-b", "main", str(self.seed))
        self.configure(self.seed)
        shutil.copyfile(ROOT / "test.ps1", self.seed / "test.ps1")
        (self.seed / "dev.ps1").write_text(
            "param([string]$Action)\n"
            "$portable = 'default'\n"
            "Write-Host \"DISPATCH:${Action}:${portable}\"\n"
        )
        self.git(self.seed, "add", ".")
        self.git(self.seed, "commit", "-m", "base")
        self.git(self.seed, "remote", "add", "origin", str(self.origin))
        self.git(self.seed, "push", "-u", "origin", "main")
        self.git(root, "clone", str(self.origin), str(self.local))
        self.configure(self.local)
        self.git(self.seed, "switch", "-c", BRANCH)
        self.update_remote("feature.txt", "feature\n", first=True)

    def git(self, cwd, *args):
        return subprocess.check_output(
            ["git", *args], cwd=cwd, env=self.env, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace"
        ).strip()

    def configure(self, repo):
        self.git(repo, "config", "user.name", "Local test")
        self.git(repo, "config", "user.email", "test@example.invalid")
        self.git(repo, "config", "core.autocrlf", "false")

    def update_remote(self, name, content, first=False):
        (self.seed / name).write_text(content)
        self.git(self.seed, "add", name)
        self.git(self.seed, "commit", "-m", "update")
        self.git(self.seed, "push", *(["-u", "origin", BRANCH] if first else []))
        self.head = self.git(self.seed, "rev-parse", "HEAD")

    def configure_local(self, value="BSD"):
        path = self.local / "dev.ps1"
        path.write_text(path.read_text().replace("default", value))

    def stashes(self):
        return self.git(self.local, "stash", "list", "--format=%H").splitlines()

    def run_test(self, mode="Prepare", success=True, commit=None):
        result = subprocess.run(
            [POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
             "-File", str(self.local / "test.ps1"), "-Branch", BRANCH,
             "-Commit", commit or self.head, "-Mode", mode],
            cwd=self.local, env=self.env, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace",
            timeout=60,
        )
        self.assertEqual(result.returncode == 0, success, result.stdout)
        return result.stdout

    def assert_branch(self, name, head=None):
        self.assertEqual(self.git(self.local, "branch", "--show-current"), name)
        if head:
            self.assertEqual(self.git(self.local, "rev-parse", "HEAD"), head)

    def test_prepare_preserves_configuration_and_existing_stashes(self):
        self.configure_local("older")
        self.git(self.local, "stash", "push", "-m", "older", "--", "dev.ps1")
        old = self.stashes()
        self.configure_local()
        output = self.run_test()
        self.assert_branch(BRANCH, self.head)
        self.assertIn("portable = 'BSD'", (self.local / "dev.ps1").read_text())
        self.assertNotIn("DISPATCH:", output)
        self.assertEqual(self.stashes()[1:], old)
        before = self.stashes()
        for mode in ("Editor", "Plugin", "All"):
            self.assertIn(f"DISPATCH:{mode}:BSD", self.run_test(mode))
        self.assertEqual(self.stashes(), before)

    def test_updates_existing_branch(self):
        self.run_test()
        self.configure_local()
        self.update_remote("feature.txt", "next\n")
        self.assertIn("DISPATCH:Editor:BSD", self.run_test("Editor"))
        self.assert_branch(BRANCH, self.head)
        self.assertEqual((self.local / "feature.txt").read_text(), "next\n")

    def test_unexpected_commit_refused(self):
        self.configure_local()
        self.assertNotIn("DISPATCH:", self.run_test("All", False, "0" * 40))
        self.assert_branch("main")
        self.assertEqual(self.stashes(), [])
        self.assertIn("portable = 'BSD'", (self.local / "dev.ps1").read_text())

    def test_untracked_refused(self):
        (self.local / "local.txt").write_text("keep")
        self.assertNotIn("DISPATCH:", self.run_test("All", False))
        self.assert_branch("main")
        self.assertEqual((self.local / "local.txt").read_text(), "keep")

    def test_staged_configuration_refused(self):
        self.configure_local()
        self.git(self.local, "add", "dev.ps1")
        self.run_test("All", False)
        self.assert_branch("main")
        self.assertEqual(self.git(self.local, "diff", "--cached", "--name-only"), "dev.ps1")
        self.assertEqual(self.stashes(), [])

    def test_other_branch_refused(self):
        self.git(self.local, "switch", "-c", "test/other")
        self.run_test("All", False)
        self.assert_branch("test/other")

    def test_divergent_target_refused(self):
        self.run_test()
        (self.local / "local.txt").write_text("local")
        self.git(self.local, "add", "local.txt")
        self.git(self.local, "commit", "-m", "local")
        head = self.git(self.local, "rev-parse", "HEAD")
        self.update_remote("feature.txt", "next\n")
        self.assertNotIn("DISPATCH:", self.run_test("All", False))
        self.assert_branch(BRANCH, head)

    def test_conflict_keeps_backup_and_never_dispatches(self):
        path = self.seed / "dev.ps1"
        self.update_remote("dev.ps1", path.read_text().replace("default", "new"))
        self.configure_local()
        self.assertNotIn("DISPATCH:", self.run_test("All", False))
        self.assert_branch(BRANCH, self.head)
        backup, = self.stashes()
        self.assertIn("portable = 'BSD'", self.git(self.local, "show", f"{backup}:dev.ps1"))


@unittest.skipUnless(POWERSHELL and os.name == "nt", "Windows PowerShell required")
class DevModes(unittest.TestCase):
    def test_component_selection(self):
        # Native tools are replaced by PowerShell functions. No emulator or toolchain is used.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-b", "test/modes", str(root)], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            portable = root / "portable"
            target = portable / "sdcard/atmosphere/contents/01006A800016E000/romfs/skyline/plugins/lib_effect_viewer.nro"
            target.parent.mkdir(parents=True)
            target.write_bytes(b"untouched NRO")
            gui = root / "target/release/visionary.exe"
            gui.parent.mkdir(parents=True)
            # Present for Plugin preflight; never launched because the WSL mock fails.
            gui.write_bytes(b"not an executable")
            script = (ROOT / "dev.ps1").read_text().replace(
                r"C:\Emulateurs\Ryujinx_Modding\portable",
                str(portable).replace("'", "''"),
            )
            script = script.replace("Join-Path (Join-Path $HOME 'Desktop') 'Visionary_Test'", "$PSScriptRoot")
            (root / "dev.ps1").write_text(script.replace("& $gui", "Invoke-MockEditor"))
            harness = root / "harness.ps1"
            harness.write_text(
                "param([string]$Mode)\n"
                "function Get-Process { param($Name, $ErrorAction) }\n"
                "function cargo { Write-Host 'MOCK-CARGO'; Set-Content -LiteralPath (Join-Path $PSScriptRoot 'target/release/visionary.exe') -Value 'mock'; $global:LASTEXITCODE = 0 }\n"
                "function Invoke-MockEditor { Write-Host \"MOCK-GUI $args\" }\n"
                "function wsl.exe { Write-Host 'MOCK-WSL'; $global:LASTEXITCODE = 17 }\n"
                "& (Join-Path $PSScriptRoot 'dev.ps1') -Action $Mode\n"
            )
            for branch, mode, cargo, wsl in (
                ("test/modes", "Editor", True, False), ("test/modes", "Plugin", False, True),
                ("test/modes", "All", True, True), ("test/modes", "Build", True, True),
                ("main", "Build", True, True), ("other", "Build", False, False),
            ):
                with self.subTest(branch=branch, mode=mode):
                    subprocess.run(["git", "symbolic-ref", "HEAD", f"refs/heads/{branch}"], cwd=root, check=True)
                    if mode == "Editor":
                        gui.unlink(missing_ok=True)
                    else:
                        gui.write_bytes(b"not an executable")
                    result = subprocess.run(
                        [POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                         "-File", str(harness), "-Mode", mode],
                        cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                        text=True, encoding="utf-8", errors="replace", timeout=60,
                    )
                    self.assertEqual("MOCK-CARGO" in result.stdout, cargo, result.stdout)
                    self.assertEqual("MOCK-WSL" in result.stdout, wsl, result.stdout)
                    self.assertEqual("MOCK-GUI --no-auto-deploy" in result.stdout, mode == "Editor", result.stdout)
                    self.assertEqual(target.read_bytes(), b"untouched NRO")


if __name__ == "__main__":
    unittest.main()
