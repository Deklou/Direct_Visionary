#!/usr/bin/env bash
set -eu
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
cd -- "$here"
ryu="$here/../Ryujinx"
standalone="$here/../Ryujinx-1.1.1403-bsd-test-linux-x64"
if [[ -d "$standalone" ]]; then
    if [[ -d "$ryu" ]]; then
        echo "Deux dossiers Ryujinx détectés. Garder une seule copie dans ce pack." >&2
        exit 2
    fi
    ryu=$standalone
fi

# Only these two X11 libraries are bundled. Keep the system GPU drivers.
export LD_LIBRARY_PATH="$here/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export VISIONARY_SD_DIR="$ryu/portable/sdcard"
export VISIONARY_CACHE_DIR="$here/Cache"
export XDG_CACHE_HOME="$here/Cache/xdg"
export XDG_CONFIG_HOME="$here/Config"
export XDG_DATA_HOME="$here/Local"
case "${1:-}" in
    --check)
        command -v python3 >/dev/null || { echo "Le diagnostic nécessite Python 3." >&2; exit 2; }
        exec python3 -IB "$here/check_pack.py"
        ;;
    "") ;;
    *) echo "Usage : Visionary.sh [--check]" >&2; exit 2 ;;
esac

if command -v python3 >/dev/null; then
    python3 -IB "$here/check_pack.py" || echo "Pack incomplet, ouverture de l'éditeur seul possible." >&2
else
    echo "Python 3 absent, diagnostic ignoré." >&2
fi
mkdir -p "$XDG_CONFIG_HOME/visionary" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
root="$XDG_CONFIG_HOME/visionary/data_root"
if [[ -d "$here/Data/fighter" ]] && { [[ ! -s "$root" ]] || [[ ! -d "$(cat "$root")" ]]; }; then
    printf '%s' "$here/Data" > "$root"
fi
exec "$here/visionary" --no-auto-deploy
