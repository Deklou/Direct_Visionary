//! Stage roster edits onto the emulator SD for a manual reboot.
//!
//! Some edits reach the running game live (effect transplants via the
//! carrier, ACMD live rules). Roster edits do not: new costume slots, models,
//! animations, select-screen order/names, and fighter-wide values are served
//! from the SD card's mod folders, which Arcropolis reads at boot. Testing
//! those means staging the files and rebooting the emulator yourself — this
//! module is the staging half. (It used to relaunch the emulator too, but a
//! dirty kill corrupted emulator state and crashed the next boot; rebooting
//! by hand through the emulator UI is a clean shutdown and stays reliable.)

use std::path::{Path, PathBuf};

pub const DEV_MOD_NAME: &str = "visionary_dev";

fn active(sd: &Path) -> PathBuf {
    sd.join("ultimate/mods").join(DEV_MOD_NAME)
}

fn storage(sd: &Path) -> PathBuf {
    sd.join("effect_viewer/visionary_dev")
}

// Keep the original, including deployments made before session cleanup existed.
fn park(sd: &Path) -> anyhow::Result<()> {
    let source = active(sd);
    if !source.try_exists()? {
        return Ok(());
    }
    anyhow::ensure!(source.is_dir() && !source.is_symlink(), "Invalid visionary_dev folder");
    let root = storage(sd);
    std::fs::create_dir_all(&root)?;
    let backup = tempfile::Builder::new().prefix("backup-").tempdir_in(root)?;
    std::fs::rename(source, backup.path().join(DEV_MOD_NAME))?;
    let _ = backup.keep();
    Ok(())
}

pub fn stage_dev_mod<T>(
    sd: &Path,
    write: impl FnOnce(&Path) -> anyhow::Result<T>,
) -> anyhow::Result<(PathBuf, T)> {
    publish(sd, write, || {
        #[cfg(windows)]
        session::begin(sd)?;
        Ok(())
    })
}

fn publish<T>(
    sd: &Path,
    write: impl FnOnce(&Path) -> anyhow::Result<T>,
    before_publish: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<(PathBuf, T)> {
    if !sd.join("ultimate").is_dir() {
        anyhow::bail!(
            "{} does not look like an emulator SD root (no ultimate/). Pick the folder \
             containing your emulator's `ultimate` directory.",
            sd.display()
        );
    }
    let root = storage(sd);
    std::fs::create_dir_all(&root)?;
    let staging = tempfile::tempdir_in(root)?;
    let out = write(staging.path())?;
    let dest = active(sd);
    std::fs::create_dir_all(sd.join("ultimate/mods"))?;
    before_publish()?;
    let populated = std::fs::read_dir(staging.path())?.next().transpose()?.is_some();
    park(sd)?;
    if populated {
        std::fs::rename(staging.path(), &dest)?;
    }
    Ok((dest, out))
}

#[cfg(windows)]
pub mod session {
    use super::*;
    use std::fs::File;
    use std::os::windows::{fs::OpenOptionsExt, process::CommandExt};
    use std::process::Command;
    use std::sync::Mutex;

    // Windows releases these exclusive handles even when the editor crashes.
    static LEASES: Mutex<Vec<(PathBuf, File)>> = Mutex::new(Vec::new());

    fn lock(sd: &Path) -> std::io::Result<File> {
        File::options().write(true).create(true).truncate(false).share_mode(0)
            .open(storage(sd).join("session.lock"))
    }

    fn running() -> anyhow::Result<bool> {
        let system = PathBuf::from(std::env::var("SystemRoot")?).join("System32");
        let output = Command::new(system.join("tasklist.exe"))
            .args(["/FO", "CSV", "/NH"])
            .creation_flags(0x08000000)
            .output()?;
        anyhow::ensure!(output.status.success() && output.stdout.contains(&b'"'),
            "Could not check Ryujinx");
        Ok(String::from_utf8_lossy(&output.stdout).lines().any(|line| {
            line.split(',').next().unwrap_or("").trim_matches('"').eq_ignore_ascii_case("Ryujinx.exe")
        }))
    }

    fn watch(sd: &Path) -> anyhow::Result<()> {
        Command::new(std::env::current_exe()?)
            .arg("--park-visionary-dev").arg(sd)
            .creation_flags(0x08000000)
            .spawn()?;
        Ok(())
    }

    pub(super) fn begin(sd: &Path) -> anyhow::Result<()> {
        let mut leases = LEASES.lock().unwrap();
        anyhow::ensure!(!running()?, "Close Ryujinx before deploying the roster.");
        if !leases.iter().any(|(root, _)| root == sd) {
            let lease = lock(sd)?;
            watch(sd)?;
            leases.push((sd.to_owned(), lease));
        }
        Ok(())
    }

    fn try_cleanup(sd: &Path) -> anyhow::Result<bool> {
        let _lease = match lock(sd) {
            Ok(file) => file,
            Err(e) if e.raw_os_error() == Some(32) => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if active(sd).try_exists()? && running()? {
            return Ok(false);
        }
        park(sd)?;
        Ok(true)
    }

    #[test]
    fn editor_lease_blocks_cleanup() {
        let sd = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(storage(sd.path())).unwrap();
        let lease = lock(sd.path()).unwrap();
        assert!(!try_cleanup(sd.path()).unwrap());
        drop(lease);
        assert!(try_cleanup(sd.path()).unwrap());
    }

    pub fn recover(sd: &Path) -> anyhow::Result<()> {
        if active(sd).try_exists()? {
            std::fs::create_dir_all(storage(sd))?;
            if !try_cleanup(sd)? {
                watch(sd)?;
            }
        }
        Ok(())
    }

    pub fn cleanup(sd: &Path) -> anyhow::Result<()> {
        while !try_cleanup(sd)? {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_replaces_the_previous_deploy() {
        let sd = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(sd.path().join("ultimate")).unwrap();
        let stale = sd
            .path()
            .join("ultimate/mods")
            .join(DEV_MOD_NAME)
            .join("old.txt");
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::fs::write(&stale, b"stale").unwrap();

        let (dest, files) = publish(sd.path(), |dir| {
            std::fs::write(dir.join("new.prc"), b"new")?;
            Ok(vec!["new.prc".to_string()])
        }, || Ok(()))
        .unwrap();
        assert!(!stale.exists(), "previous deploy must not survive");
        assert!(dest.join("new.prc").is_file());
        assert_eq!(files, vec!["new.prc"]);
    }

    #[test]
    fn staging_refuses_a_directory_without_ultimate() {
        let dir = tempfile::tempdir().unwrap();
        let err = stage_dev_mod(dir.path(), |_| Ok(Vec::<String>::new())).unwrap_err();
        assert!(
            err.to_string().contains("ultimate"),
            "must say what is missing: {err}"
        );
    }
    #[test]
    fn cleanup_preserves_each_deploy_outside_mods() {
        let sd = tempfile::tempdir().unwrap();
        let dir = active(sd.path());
        for value in ["first", "second"] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("fighter_param.prc"), value).unwrap();
            park(sd.path()).unwrap();
            assert!(!dir.exists());
        }
        park(sd.path()).unwrap();
        let mut saved: Vec<_> = std::fs::read_dir(storage(sd.path())).unwrap()
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()
                .join(DEV_MOD_NAME).join("fighter_param.prc")).unwrap())
            .collect();
        saved.sort();
        assert_eq!(saved, ["first", "second"]);
    }

    #[test]
    fn failed_export_or_running_emulator_keeps_current_files() {
        let sd = tempfile::tempdir().unwrap();
        let dir = active(sd.path());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old"), b"original").unwrap();
        for fail_write in [true, false] {
            let result = publish(sd.path(), |path| {
                std::fs::write(path.join("partial"), b"new")?;
                anyhow::ensure!(!fail_write, "export failed");
                Ok(())
            }, || anyhow::bail!("emulator running"));
            assert!(result.is_err());
            assert_eq!(std::fs::read(dir.join("old")).unwrap(), b"original");
            assert!(!dir.join("partial").exists());
        }
    }
}
