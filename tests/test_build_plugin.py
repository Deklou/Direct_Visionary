import contextlib
import importlib.util
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "plugins/slight_replica/tools/build_plugin.py"
SPEC = importlib.util.spec_from_file_location("build_plugin", SCRIPT)
build_plugin = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(build_plugin)


class PluginBuildTests(unittest.TestCase):
    def test_build_profiles(self):
        standard = ["cargo", "skyline", "build", "--release"]
        limited = standard + ["--features", "effect-transform-test"]
        cases = [
            ("shared Live", "acmd", True, standard + ["--features", "shared-live"]),
            ("no SD specified", None, False, standard),
            ("no off.txt", None, True, standard),
            ("empty off.txt", "", True, standard),
            ("unrelated tokens", "hitbox,acmdtransform,acmd2", True, standard),
            ("acmd disabled", "acmd", True, limited),
            ("mixed case and separators", "\ufeffHITBOX_ACMD, reload\r\n", True, limited),
            ("effect disabled too", "acmd,effect,acmdtransform", True, limited),
            ("generic build ignores SD", "acmd", False, standard),
        ]
        for label, content, configure_sd, expected in cases:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                off = root / "portable SD" / "slight" / "debug" / "off.txt"
                if content is not None:
                    off.parent.mkdir(parents=True)
                    off.write_bytes(content.encode("utf-8"))
                target = root / "target"
                nro = target / "aarch64-skyline-switch/release/lib_effect_viewer.nro"
                argv = [str(SCRIPT)] + (["--debug-off", str(off)] if configure_sd else [])

                def compile_plugin(command, **kwargs):
                    self.assertEqual(command, expected)
                    self.assertEqual(kwargs["cwd"], SCRIPT.parents[1])
                    self.assertEqual(kwargs["env"]["CARGO_TARGET_DIR"], str(target))
                    self.assertIn("-C link-arg=-Wl,--gc-sections", kwargs["env"]["RUSTFLAGS"])
                    self.assertTrue(kwargs["check"])
                    nro.parent.mkdir(parents=True)
                    nro.write_bytes(b"test NRO")

                with (
                    patch.object(sys, "argv", argv),
                    patch.dict(os.environ, {"CARGO_TARGET_DIR": str(target), "RUSTFLAGS": "", "VISIONARY_NRO2": "1" if label == "shared Live" else "0"}),
                    patch.object(subprocess, "run", side_effect=compile_plugin) as run,
                    contextlib.redirect_stdout(io.StringIO()),
                ):
                    build_plugin.main()
                run.assert_called_once()
                self.assertEqual((target / "output/lib_effect_viewer.nro").read_bytes(), b"test NRO")
                if content is None:
                    self.assertFalse(off.exists())
                else:
                    self.assertEqual(off.read_bytes(), content.encode("utf-8"))

    def test_invalid_off_file_does_not_start_a_build(self):
        with tempfile.TemporaryDirectory() as tmp:
            off = Path(tmp) / "off.txt"
            off.write_bytes(b"\xffacmd")
            with (
                patch.object(sys, "argv", [str(SCRIPT), "--debug-off", str(off)]),
                patch.object(subprocess, "run") as run,
                self.assertRaises(UnicodeDecodeError),
            ):
                build_plugin.main()
            run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
