#[derive(Debug, PartialEq, Eq)]
pub(super) enum ListenerSetupError {
    Bind(u32),
    Listen(u32),
}

// Keep the existing setup behavior for the initial regression tests.
pub(super) fn finish_listener_setup(
    fd: i32,
    bind_rc: u32,
    listen: impl FnOnce(i32) -> u32,
    _close: impl FnOnce(i32),
) -> Result<(), ListenerSetupError> {
    if bind_rc != 0 {
        return Err(ListenerSetupError::Bind(bind_rc));
    }
    let _ = listen(fd);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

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
