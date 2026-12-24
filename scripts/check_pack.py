"""Read-only inventory of a portable pack. Never report personal paths or file contents."""

import ctypes
import json
import os
import platform
import re
import sys
from pathlib import Path


def present(path):
    return path.is_file() and path.stat().st_size > 0


def populated(path):
    return path.is_dir() and any(path.iterdir())


def windows_paths(value):
    if isinstance(value, dict):
        return any(windows_paths(item) for item in value.values())
    if isinstance(value, list):
        return any(windows_paths(item) for item in value)
    return isinstance(value, str) and bool(re.match(r"^(?:[A-Za-z]:[\\/]|\\\\)", value))


def check(editor):
    root = editor.parent
    ryu = root / "Ryujinx"
    standalone = root / "Ryujinx-1.1.1403-bsd-test-linux-x64"
    if standalone.is_dir():
        if ryu.is_dir():
            print("Deux dossiers Ryujinx détectés.")
            return 2
        ryu = standalone
    portable = ryu / "portable"
    sd = portable / "sdcard"
    title = sd / "atmosphere/contents/01006A800016E000"
    plugins = title / "romfs/skyline/plugins"
    mods = sd / "ultimate/mods"
    missing = []
    warnings = []

    if sys.platform.startswith("linux"):
        if platform.machine() != "x86_64":
            missing.append("architecture x86_64")
        if not os.environ.get("DISPLAY"):
            warnings.append("affichage X11 ou XWayland pour Ryujinx")
        libraries = ["libvulkan.so.1", "libasound.so.2", "libssl.so.3", "libcrypto.so.3", "libxkbcommon.so.0"]
        if os.environ.get("DISPLAY"):
            libraries.extend(["libX11.so.6", "libXi.so.6", "libxkbcommon-x11.so.0", "libXcursor.so.1"])
        for lib in libraries:
            try:
                ctypes.CDLL(lib)
            except OSError:
                warnings.append(lib)
        limit = Path("/proc/sys/vm/max_map_count")
        if limit.is_file() and int(limit.read_text()) < 524288:
            warnings.append("vm.max_map_count inférieur à 524288")
        for binary in (editor / "visionary", ryu / "Ryujinx"):
            if not present(binary) or not os.access(binary, os.X_OK):
                missing.append(binary.name + " exécutable")

    if not present(portable / "system/prod.keys"):
        missing.append("system/prod.keys")
    if not any((portable / "bis/system/Contents/registered").glob("*.nca")):
        missing.append("firmware installé")
    for folder in ("Base", "Update", "DLC"):
        game = root / "Games/Smash Ultimate" / folder
        if not any(p.suffix.lower() in (".xci", ".nsp") and present(p) for p in game.glob("*")):
            (warnings if folder == "DLC" else missing).append("jeu " + folder)
    if not populated(portable / "bis/user/save"):
        warnings.append("sauvegardes")
    for name in ("main.npdm", "subsdk9"):
        if not present(title / "exefs" / name):
            missing.append("Skyline " + name)
    for name in ("libarcropolis.nro", "libnro_hook.nro", "libsmashline_plugin.nro", "lib_effect_viewer.nro"):
        if not present(plugins / name):
            missing.append(name)
    if len(list(plugins.glob("*effect_viewer*.nro"))) > 1:
        warnings.append("plusieurs plugins effect_viewer")
    profile = sd / "slight/debug/off.txt"
    if not present(profile) or "acmd" not in re.split(r"[^a-z0-9]+", profile.read_text().lower()):
        warnings.append("profil réduit acmd")
    marker = sd / "effect_viewer/live_assets/pool.version"
    if not (present(mods / "visionary_live_assets/config.json")
            and present(marker) and marker.read_bytes() == b"2"):
        warnings.append("support des effets Live v2")
    standalone_count = sum(present(p) for p in mods.glob("*/plugin.nro"))
    if not standalone_count:
        warnings.append("mods autonomes")
    for folder in ("Data/fighter", "Data/effect"):
        if not populated(editor / folder):
            missing.append(folder)
    if not populated(editor / "Cache/script-cache"):
        warnings.append("cache des scripts hors ligne")

    projects = sorted((editor / "Projects").rglob("modproject.json"))
    if not projects:
        warnings.append("projets")
    for index, project in enumerate(projects, 1):
        try:
            data = json.loads(project.read_text(encoding="utf-8"))
            if not isinstance(data, dict):
                raise ValueError()
        except (ValueError, RecursionError):
            missing.append(f"projet {index} JSON invalide")
            continue
        if windows_paths(data):
            warnings.append(f"projet {index} avec chemins Windows")
        identity = project.with_suffix(".visionary-id")
        if not present(identity) or not re.fullmatch("[0-9a-f]{32}", identity.read_text().strip()):
            warnings.append(f"projet {index} sans identifiant valide")

    print(f"Inventaire uniquement — {standalone_count} mod(s) autonome(s), {len(projects)} projet(s).")
    if missing:
        print("Absent ou invalide — " + ", ".join(missing))
    if warnings:
        print("À vérifier — " + ", ".join(warnings))
    return int(bool(missing))


if __name__ == "__main__":
    try:
        # A separate Windows staging directory can be checked before transfer.
        editor = Path(sys.argv[1]).resolve() / "Visionary" if len(sys.argv) == 2 else Path(__file__).resolve().parent
        sys.exit(check(editor))
    except (OSError, ValueError, RecursionError):
        sys.exit("Diagnostic incomplet — fichier inaccessible ou illisible.")
