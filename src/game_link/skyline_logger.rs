use std::io;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

const LOGGER_ADDR: &str = "127.0.0.1:6969";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const RETRY_DELAY: Duration = Duration::from_secs(1);

fn enabled(value: Option<&std::ffi::OsStr>, plugin: SocketAddr, ryujinx: bool) -> bool {
    if !plugin.ip().is_loopback() || plugin.port() == 6969 {
        return false;
    }
    match value {
        Some(value) => value == std::ffi::OsStr::new("1"),
        None => ryujinx,
    }
}

fn is_ryujinx_sd(root: &Path) -> bool {
    let named = |path: &Path, name: &str| {
        path.file_name().and_then(|part| part.to_str())
            .is_some_and(|part| part.eq_ignore_ascii_case(name))
    };
    if !named(root, "sdcard") {
        return false;
    }
    let Some(parent) = root.parent() else { return false };
    named(parent, "Ryujinx")
        || (named(parent, "portable")
            && parent.parent().is_some_and(|install| {
                install.join("Ryujinx.exe").is_file()
                    || (cfg!(target_os = "linux") && install.join("Ryujinx").is_file())
            }))
}

// Skyline's idle logger can monopolize Ryujinx's shared BSD service.
// Keep its TCP connection drained independently of the live-edit link.
pub(super) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !enabled(
        std::env::var_os("VISIONARY_SKYLINE_LOGGER").as_deref(),
        super::plugin_addr(),
        crate::scratch_dirs::emulator_sd_root().as_deref().is_some_and(is_ryujinx_sd),
    ) {
        return;
    }

    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("skyline-logger".into())
            .spawn(|| {
                let addr = LOGGER_ADDR.parse().unwrap();
                loop {
                    let _ = drain_once(addr);
                    std::thread::sleep(RETRY_DELAY);
                }
            });
    });
}

fn drain_once(addr: SocketAddr) -> io::Result<u64> {
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
    io::copy(&mut stream, &mut io::sink())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::io::Write;
    use std::net::{Shutdown, TcpListener};

    #[test]
    fn logger_defaults_to_local_ryujinx_and_honours_overrides() {
        let local = "127.0.0.1:7878".parse().unwrap();
        let remote = "192.0.2.1:7878".parse().unwrap();
        let logger = LOGGER_ADDR.parse().unwrap();
        assert!(!enabled(None, local, false));
        assert!(enabled(None, local, true));
        assert!(!enabled(Some(OsStr::new("0")), local, true));
        assert!(enabled(Some(OsStr::new("1")), local, false));
        assert!(!enabled(Some(OsStr::new("1")), remote, true));
        assert!(!enabled(Some(OsStr::new("1")), logger, true));
    }

    #[test]
    fn logger_recognizes_ryujinx_sd_layouts() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("custom-install");
        let sd = install.join("portable").join("sdcard");
        std::fs::create_dir_all(&sd).unwrap();
        assert!(!is_ryujinx_sd(&sd));
        std::fs::write(install.join("Ryujinx.exe"), []).unwrap();
        assert!(is_ryujinx_sd(&sd));
        assert!(is_ryujinx_sd(&temp.path().join("Ryujinx").join("sdcard")));
        assert!(!is_ryujinx_sd(&temp.path().join("eden").join("sdmc")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn logger_recognizes_native_portable_ryujinx() {
        let temp = tempfile::tempdir().unwrap();
        let sd = temp.path().join("portable").join("sdcard");
        let binary = temp.path().join("Ryujinx");
        std::fs::create_dir_all(&sd).unwrap();
        std::fs::create_dir(&binary).unwrap();
        assert!(!is_ryujinx_sd(&sd));
        std::fs::remove_dir(&binary).unwrap();
        std::fs::write(binary, []).unwrap();
        assert!(is_ryujinx_sd(&sd));
    }

    #[test]
    fn logger_drains_large_streams_and_accepts_a_new_session_after_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let payload = vec![0xAB; 512 * 1024];

        for _ in 0..2 {
            let worker = std::thread::spawn(move || drain_once(addr));
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            peer.write_all(&payload).unwrap();
            peer.shutdown(Shutdown::Write).unwrap();
            assert_eq!(worker.join().unwrap().unwrap(), payload.len() as u64);
        }
    }

    #[test]
    fn logger_unavailable_is_a_recoverable_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert!(drain_once(addr).is_err());
    }
}
