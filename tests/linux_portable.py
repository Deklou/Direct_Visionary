"""Exercise a freshly extracted Release in an isolated pack on an X11 test display."""

import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time


def frame(header, body):
    data = json.dumps({"header": header, "body": json.dumps(body)})
    return f"<TCP_MESSAGE>{data}</TCP_MESSAGE>".encode()


def session(game, logger, number):
    with game.accept()[0] as live, logger.accept()[0] as log:
        live.settimeout(15)
        log.settimeout(15)
        live.sendall(frame("GiveClientId", {"GiveClientId": {
            "client_id": number, "nro2_live_v1": True, "collision_opacity_v1": True,
        }}))
        log.sendall(b"x" * (1024 * 1024))
        log.shutdown(socket.SHUT_WR)
        assert not log.recv(1)
        data = bytearray()
        deadline = time.monotonic() + 15
        while b'"command":"ping"' not in data:
            chunk = live.recv(65536)
            assert chunk and time.monotonic() < deadline, "Missing Live ping"
            data.extend(chunk)
        live.sendall(frame("Pong", {}))
        print(f"Session {number}: TCP ping, Pong sent, 1 MiB logger stream drained", flush=True)


def run(root, source):
    editor = root / "Visionary"
    shutil.copytree(source, editor)
    launch = editor / "Visionary.sh"
    ryu = root / "Ryujinx"
    sd = ryu / "portable/sdcard"
    sd.mkdir(parents=True)
    (ryu / "Ryujinx").touch()
    (editor / "Data/fighter").mkdir()
    fixture = Path(__file__).resolve().parent / "validation_projects/ledge-hogging"
    shutil.copytree(fixture, editor / "Projects/Test")
    env = {k: v for k, v in os.environ.items() if not k.startswith("VISIONARY_")}
    env["HOME"] = str(root)
    env["VISIONARY_SD_DIR"] = str(root / "wrong")
    before = set(root.rglob("*"))
    result = subprocess.run([launch, "--check"], cwd=root, env=env, capture_output=True, text=True)
    assert result.returncode == 1 and "prod.keys" in result.stdout, result
    assert before == set(root.rglob("*"))
    with socket.create_server(("127.0.0.1", 7878)) as game, socket.create_server(("127.0.0.1", 6969)) as logger:
        game.settimeout(30)
        logger.settimeout(30)
        proc = subprocess.Popen([launch], cwd=root, env=env)
        try:
            session(game, logger, 1)
            session(game, logger, 2)
            windows = subprocess.check_output(["xwininfo", "-root", "-tree"])
            assert b"Visionary" in windows, windows
            assert proc.poll() is None
            assert (editor / "Config/visionary/data_root").read_text() == str(editor / "Data")
            assert not any(sd.iterdir()), "Unexpected write to the emulated SD"
        finally:
            proc.terminate()
            proc.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="Visionary test ") as folder:
        run(Path(folder), Path(sys.argv[1]).resolve())
