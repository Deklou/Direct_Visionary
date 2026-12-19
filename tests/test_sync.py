import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "sync.ps1"
POWERSHELL = shutil.which("powershell.exe") or shutil.which("pwsh")


@unittest.skipUnless(POWERSHELL, "PowerShell required")
class SyncTests(unittest.TestCase):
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
        shutil.copyfile(SCRIPT, self.seed / "sync.ps1")
        (self.seed / "dev.ps1").write_text("portable=default\n")
        (self.seed / ".gitignore").write_text("private.txt\n")
        self.git(self.seed, "add", ".")
        self.git(self.seed, "commit", "-m", "base")
        self.git(self.seed, "remote", "add", "origin", str(self.origin))
        self.git(self.seed, "push", "-u", "origin", "main")
        self.git(root, "clone", str(self.origin), str(self.local))
        self.configure(self.local)

    def git(self, cwd, *args):
        return subprocess.check_output(
            ["git", *args], cwd=cwd, env=self.env, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace"
        ).strip()

    def configure(self, repo):
        self.git(repo, "config", "user.name", "Sync test")
        self.git(repo, "config", "user.email", "sync@example.invalid")
        self.git(repo, "config", "core.autocrlf", "false")

    def sync(self, success=True):
        result = subprocess.run(
            [POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy",
             "Bypass", "-File", str(self.local / "sync.ps1")],
            cwd=self.local, env=self.env, stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace",
            timeout=60,
        )
        self.assertEqual(result.returncode == 0, success, result.stdout)
        return result.stdout

    def write_local(self, name, content):
        (self.local / name).write_text(content)

    def local_branch(self):
        return self.git(self.local, "branch", "--show-current")

    def stashes(self):
        return self.git(self.local, "stash", "list", "--format=%H").splitlines()

    def update_remote(self, name, content, force=False):
        (self.seed / name).write_text(content)
        self.git(self.seed, "add", *(["-f"] if force else []), name)
        self.git(self.seed, "commit", "-m", "remote update")
        self.git(self.seed, "push")

    def start_feature(self):
        self.git(self.local, "switch", "-c", "test/sync")
        self.write_local("feature.txt", "feature\n")
        self.git(self.local, "add", "feature.txt")
        self.git(self.local, "commit", "-m", "feature")
        self.git(self.local, "push", "-u", "origin", "test/sync")

    def squash_feature(self):
        self.git(self.seed, "fetch", "origin")
        self.git(self.seed, "merge", "--squash", "origin/test/sync")
        self.git(self.seed, "commit", "-m", "squash feature")
        self.git(self.seed, "push")
        self.git(self.seed, "push", "origin", "--delete", "test/sync")

    def assert_synced(self):
        self.assertEqual(self.local_branch(), "main")
        self.assertEqual(self.git(self.local, "rev-parse", "HEAD"),
                         self.git(self.local, "rev-parse", "origin/main"))

    def test_squash_preserves_local_config_existing_stashes_and_branch(self):
        self.start_feature()
        self.write_local("dev.ps1", "portable=older\n")
        self.git(self.local, "stash", "push", "-m", "older", "--", "dev.ps1")
        previous = self.stashes()
        self.write_local("dev.ps1", "portable=BSD\n")
        self.squash_feature()
        self.sync()
        self.assert_synced()
        self.assertEqual((self.local / "dev.ps1").read_text(), "portable=BSD\n")
        self.assertEqual(self.stashes()[1:], previous)
        self.assertTrue(self.git(self.local, "branch", "--list", "test/sync"))
        self.assertEqual(self.git(self.local, "status", "--porcelain"), "M dev.ps1")
        before = self.stashes()
        self.sync()
        self.assertEqual(self.stashes(), before)

    def test_merged_branch_with_later_remote_commit(self):
        self.start_feature()
        self.git(self.seed, "fetch", "origin")
        self.git(self.seed, "merge", "--no-ff", "origin/test/sync", "-m", "merge")
        self.update_remote("upstream.txt", "later\n")
        self.git(self.seed, "push", "origin", "--delete", "test/sync")
        self.sync()
        self.assert_synced()
        self.assertTrue((self.local / "upstream.txt").is_file())

    def test_creates_missing_local_main(self):
        self.start_feature()
        self.git(self.local, "branch", "-d", "main")
        self.squash_feature()
        self.sync()
        self.assert_synced()
        self.assertEqual(self.stashes(), [])

    def test_updates_main_and_preserves_config(self):
        self.update_remote("upstream.txt", "new\n")
        self.write_local("dev.ps1", "portable=BSD\n")
        self.sync()
        self.assert_synced()
        self.assertEqual((self.local / "dev.ps1").read_text(), "portable=BSD\n")
        self.assertTrue((self.local / "upstream.txt").is_file())

    def test_unmerged_even_if_remote_branch_deleted(self):
        self.start_feature()
        self.git(self.seed, "push", "origin", "--delete", "test/sync")
        self.write_local("dev.ps1", "portable=BSD\n")
        self.sync(success=False)
        self.assertEqual(self.local_branch(), "test/sync")
        self.assertEqual((self.local / "dev.ps1").read_text(), "portable=BSD\n")
        self.assertEqual(self.stashes(), [])

    def test_unexpected_changes_refused(self):
        self.write_local("dev.ps1", "portable=BSD\n")
        self.write_local("untracked.txt", "keep me\n")
        self.sync(success=False)
        self.assertEqual((self.local / "untracked.txt").read_text(), "keep me\n")
        self.assertEqual(self.stashes(), [])

    def test_staged_dev_refused(self):
        self.write_local("dev.ps1", "portable=BSD\n")
        self.git(self.local, "add", "dev.ps1")
        self.sync(success=False)
        self.assertEqual(self.git(self.local, "diff", "--cached", "--name-only"), "dev.ps1")
        self.assertEqual(self.stashes(), [])

    def test_divergent_main_refused(self):
        self.write_local("local.txt", "local commit\n")
        self.git(self.local, "add", "local.txt")
        self.git(self.local, "commit", "-m", "local")
        head = self.git(self.local, "rev-parse", "HEAD")
        self.update_remote("upstream.txt", "new\n")
        self.sync(success=False)
        self.assertEqual(self.git(self.local, "rev-parse", "HEAD"), head)

    def test_conflict_keeps_backup(self):
        self.update_remote("dev.ps1", "portable=new_default\n")
        self.write_local("dev.ps1", "portable=BSD\n")
        self.sync(success=False)
        self.assert_synced()
        backup, = self.stashes()
        self.assertEqual(self.git(self.local, "show", f"{backup}:dev.ps1"), "portable=BSD")
        self.assertEqual(self.git(self.local, "diff", "--name-only", "--diff-filter=U"),
                         "dev.ps1")

    def test_ignored_file_not_overwritten(self):
        self.write_local("private.txt", "local data\n")
        self.update_remote("private.txt", "remote data\n", force=True)
        self.sync(success=False)
        self.assertEqual((self.local / "private.txt").read_text(), "local data\n")


if __name__ == "__main__":
    unittest.main()
