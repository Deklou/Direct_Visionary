use std::io;
use std::net::{SocketAddr, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

const LOGGER_ADDR: &str = "127.0.0.1:6969";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const RETRY_DELAY: Duration = Duration::from_secs(1);

fn enabled(value: Option<&std::ffi::OsStr>, plugin: SocketAddr) -> bool {
    value == Some(std::ffi::OsStr::new("1")) && plugin.ip().is_loopback()
}

// Skyline's idle logger can monopolize Ryujinx's shared BSD service.
// Keep its TCP connection drained independently of the live-edit link.
pub(super) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !enabled(
        std::env::var_os("VISIONARY_SKYLINE_LOGGER").as_deref(),
        super::plugin_addr(),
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
    fn logger_is_opt_in_and_local_only() {
        let local = "127.0.0.1:7878".parse().unwrap();
        let remote = "192.0.2.1:7878".parse().unwrap();
        assert!(!enabled(None, local));
        assert!(!enabled(Some(OsStr::new("0")), local));
        assert!(enabled(Some(OsStr::new("1")), local));
        assert!(!enabled(Some(OsStr::new("1")), remote));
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
