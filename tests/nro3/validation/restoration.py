"""Vérifier hors ligne les sauvegardes du pilote et des essais sur copie."""
import re
from pathlib import PurePosixPath

from campaign import LIVE, MODS, OFF, PLUGINS, PRIORITIES, load_plan, plain
from capture import digest, read, require

MOD_ROOT = PurePosixPath(MODS.as_posix())
PLUGIN_ROOT = PurePosixPath(PLUGINS.as_posix())


def inventory(files):
    require(isinstance(files, dict) and OFF.as_posix() in files, "Profil absent de l’inventaire")
    for name, value in files.items():
        path = PurePosixPath(name)
        require(path.as_posix() == name and ".." not in path.parts and "\\" not in name
                and (name in (OFF.as_posix(), PRIORITIES.as_posix())
                     or MOD_ROOT in path.parents or PLUGIN_ROOT in path.parents)
                and re.fullmatch("[0-9a-f]{64}", value), "Fichier ou empreinte hors inventaire")


def backup_files(root):
    files = {}

    def visit(path):
        path = plain(path)
        key = path.relative_to(root).as_posix()
        if path.is_dir():
            files[key] = None
            for entry in path.iterdir():
                visit(entry)
        else:
            require(path.is_file() and path.stat().st_nlink == 1, "Sauvegarde non isolée")
            files[key] = digest(path)

    visit(root)
    return files


def moved_files(folder, log, mounted):
    saved = plain(folder/"sauvegarde")
    roots = {f.name: f for f in saved.iterdir()}
    require(LIVE.name in roots and roots.keys() == log["files"].keys(),
            "Liste des sauvegardes différente")
    before = log["before"]
    moved = {LIVE.as_posix(), PRIORITIES.as_posix()}
    for name, path in roots.items():
        rel = PurePosixPath(LIVE.as_posix()) if name == LIVE.name else MOD_ROOT/name
        files = backup_files(path)
        stored = {(rel/k).as_posix():v for k,v in files.items() if v is not None}
        expected = {k:v for k,v in before.items() if PurePosixPath(k).is_relative_to(rel)}
        require(files == log["files"][name] and expected == stored
                and (path.is_file() if name == LIVE.name else path.is_dir()),
                "Contenu sauvegardé différent de l’original")
        moved.update(expected)
    require(all(mounted.get(k) == v for k,v in before.items() if k not in moved)
            and all(k in before or MOD_ROOT in PurePosixPath(k).parents or k in moved for k in mounted),
            "Écart hors des fichiers préparés")


def session_record(folder, build, before):
    """Relire les fichiers du dossier privé, sans ouvrir l'installation désignée par sd."""
    plan = load_plan(folder)
    finish = plain(folder/"finish.json")
    end = read(finish)
    mounted = plan["before"]
    inventory(mounted)
    require(plan["config"]["build"] == build and end["removed"] is True and end["cancelled"] is False
            and end["after"] == mounted and end["plan"] == digest(folder/"plan.json")
            and end["diag"] == digest(plain(folder/"diag.txt")) != plan["previous"],
            "Fin de séance différente du plan")
    restored = plain(folder/"restored.json")
    ack = read(restored)
    journals = [f for f in ("intent.json","backup.json") if plain(folder/f).is_file()]
    require(len(journals) == 1, "Journal de sauvegarde absent ou ambigu")
    journal = folder/journals[0]
    log = read(journal)
    require(log["build"] == build and log["sd"] == plan["sd"] and plan["sd"]
            and log["before"] == ack["before"] == ack["after"] == before,
            "Destination, révision ou inventaire restauré différent")
    if journal.name == "intent.json":
        require(ack["intent"] == digest(journal), "Journal de déplacement différent")
        moved_files(folder,log,mounted)
    else:
        require(ack["backups_kept"] is True and ack["build"] == build
                and digest(plain(folder/"original.nro")) == before[LIVE.as_posix()]
                and mounted == {**before, LIVE.as_posix():log["candidate"]},
                "Original du pilote ou remplacement du Live différent")
    return dict(run=plan["config"]["run"], finish=digest(finish),
                journal=digest(journal), restored=digest(restored))


def check_restoration(folder, names, build, note, manifest):
    before = note["before"]
    inventory(before)
    require(LIVE.as_posix() in before and before == note["after"] and note["backups_kept"] is True
            and manifest["build"] == build and set(manifest["sessions"]) == set(names),
            "Inventaire ou liste de restaurations incomplet")
    runs = set()
    for name in names:
        actual = session_record(folder/name,build,before)
        require(actual == manifest["sessions"][name] and actual["run"] not in runs,
                "Restauration étrangère ou séance réutilisée")
        runs.add(actual["run"])
