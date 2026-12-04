#[derive(Debug, PartialEq, Eq)]
pub(super) enum ListenerSetupError {
    Bind(u32),
    Listen(u32),
}

pub(super) fn finish_listener_setup(
    fd: i32,
    bind_rc: u32,
    listen: impl FnOnce(i32) -> u32,
    close: impl FnOnce(i32),
) -> Result<(), ListenerSetupError> {
    if bind_rc != 0 {
        close(fd);
        return Err(ListenerSetupError::Bind(bind_rc));
    }
    let listen_rc = listen(fd);
    if listen_rc != 0 {
        close(fd);
        return Err(ListenerSetupError::Listen(listen_rc));
    }
    Ok(())
}

const ACCEPT_FAILURE_LIMIT: u8 = 3;

#[derive(Default)]
pub(super) struct AcceptFailures(u8);

impl AcceptFailures {
    pub(super) fn record(&mut self, errno: u32) -> u8 {
        // A nonblocking listener with no pending connection is healthy.
        // An interrupted or aborted connection is also retryable.
        if matches!(errno, 4 | 11 | 103) {
            self.reset();
        } else {
            self.0 = self.0.saturating_add(1);
        }
        self.0
    }

    pub(super) fn should_recreate(&self) -> bool {
        self.0 >= ACCEPT_FAILURE_LIMIT
    }

    pub(super) fn reset(&mut self) {
        self.0 = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn idle_listener_never_requests_recreation() {
        let mut failures = AcceptFailures::default();
        for _ in 0..10_000 {
            assert_eq!(failures.record(11), 0);
            assert!(!failures.should_recreate());
        }
    }

    #[test]
    fn consecutive_unexpected_accept_errors_request_recreation() {
        let mut failures = AcceptFailures::default();
        assert_eq!(failures.record(9), 1);
        assert!(!failures.should_recreate());
        assert_eq!(failures.record(22), 2);
        assert!(!failures.should_recreate());
        assert_eq!(failures.record(9), 3);
        assert!(failures.should_recreate());
    }

    #[test]
    fn retryable_errors_and_success_clear_the_failure_streak() {
        let mut failures = AcceptFailures::default();
        for errno in [4, 11, 103] {
            failures.record(9);
            failures.record(9);
            assert_eq!(failures.record(errno), 0);
            assert!(!failures.should_recreate());
        }
        failures.record(9);
        failures.record(9);
        failures.reset();
        assert_eq!(failures.record(9), 1);
        assert!(!failures.should_recreate());
    }

    #[test]
    fn failed_bind_closes_listener_without_listening() {
        let calls = RefCell::new(Vec::new());
        let result = finish_listener_setup(
            7, u32::MAX,
            |fd| { calls.borrow_mut().push(("listen", fd)); 0 },
            |fd| calls.borrow_mut().push(("close", fd)),
        );
        assert_eq!(result, Err(ListenerSetupError::Bind(u32::MAX)));
        assert_eq!(calls.into_inner(), vec![("close", 7)]);
    }

    #[test]
    fn failed_listen_closes_listener_and_reports_failure() {
        let calls = RefCell::new(Vec::new());
        let result = finish_listener_setup(
            7, 0,
            |fd| { calls.borrow_mut().push(("listen", fd)); u32::MAX },
            |fd| calls.borrow_mut().push(("close", fd)),
        );
        assert_eq!(result, Err(ListenerSetupError::Listen(u32::MAX)));
        assert_eq!(calls.into_inner(), vec![("listen", 7), ("close", 7)]);
    }

    #[test]
    fn successful_setup_keeps_listener_open() {
        let calls = RefCell::new(Vec::new());
        let result = finish_listener_setup(
            7, 0,
            |fd| { calls.borrow_mut().push(("listen", fd)); 0 },
            |fd| calls.borrow_mut().push(("close", fd)),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(calls.into_inner(), vec![("listen", 7)]);
    }
}
