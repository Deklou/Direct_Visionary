#[path = "../../plugins/slight_replica/src/standalone_probe/live/delivery.rs"]
mod delivery;
#[path = "../../plugins/slight_replica/src/standalone_probe/live/status.rs"]
mod status;
use delivery::{Delivery, Details};

fn next(id: u64) -> Result<(u64, Details), String> {
    Ok((
        id,
        Details {
            overrides: vec![format!("edit {id}")],
            conflicts: vec![serde_json::json!(id)],
        },
    ))
}

#[test]
fn t06_reading_the_active_generation_does_not_consume_a_pending_update() {
    let mut q = Delivery::default();
    q.connect(1);
    q.submit(1, next(1));
    assert_eq!(q.publish(|_| Ok(())), Some((1, None)));
    q.submit(2, next(2));
    q.submit(3, Err("bad payload".into()));
    let (a, details) = q.receipt();
    assert!(a.valid(3));
    assert_eq!((a.active, a.prepared, a.requested), (1, Some(2), 3));
    assert_eq!(details.overrides, ["edit 1"]);
    assert_eq!(q.receipt().0, a);
    assert_eq!(q.publish(|_| Ok(())), Some((2, None)));
    let (b, details) = q.receipt();
    assert!(b.valid(3) && b.revision > a.revision);
    assert_eq!((b.active, b.prepared, b.requested), (2, None, 3));
    assert_eq!(b.rejection.as_deref(), Some("bad payload"));
    assert_eq!(details.overrides, ["edit 2"]);
    assert_eq!(details.conflicts, [serde_json::json!(2)]);
    q.submit(4, next(4));
    q.submit(5, next(5));
    assert_eq!(
        q.publish(|n| {
            assert_eq!(n, 5);
            Err("install failed")
        }),
        Some((5, Some("install failed".into())))
    );
    let c = q.receipt().0;
    assert!(c.valid(5));
    assert_eq!(c.active, 2);
    assert_eq!(c.rejection.as_deref(), Some("install failed"));
    assert!(q.publish(|_| panic!()).is_none());
    q.submit(6, next(6));
    q.publish(|_| Ok(()));
    assert_eq!(q.receipt().0.active, 6);
    assert!(q.receipt().0.rejection.is_none());
}

#[test]
fn t06_reconnection_cannot_claim_the_old_installation_or_skip_restoration() {
    let mut q = Delivery::default();
    q.connect(1);
    q.submit(1, next(1));
    q.publish(|_| Ok(()));
    q.submit(2, next(2));
    q.connect(0);
    assert!(q.publish(|_| panic!()).is_none());
    q.connect(2);
    q.submit(1, next(1));
    let (s, details) = q.receipt();
    assert!(s.valid(1) && s.restoring && s.active == 0 && details.overrides.is_empty());
    assert!(q.publish(|_| panic!()).is_none());
    q.restored();
    assert!(!q.restoring());
    assert_eq!(
        q.publish(|n| {
            assert_eq!(n, 1);
            Ok(())
        }),
        Some((1, None))
    );
    assert_eq!(q.receipt().0.active, 1);
    assert!(q.publish(|_| panic!()).is_none());
}

#[test]
fn t06_t09_queries_are_read_only_and_oversized_submissions_are_addressed() {
    use crate::compose::{Request, Session, MAX_BYTES};
    let mut session = Session::default();
    let query = r#"{"nro2_live":{"client":7,"status_v1":true}}"#;
    assert!(matches!(session.read(7, query), Ok(Request::Query)));
    assert!(session.read(8, query).is_err());
    assert!(session
        .read(
            7,
            r#"{"nro2_live":{"client":7,"generation":1,"status_v1":true}}"#
        )
        .is_err());
    assert!(session.read(7, "{").is_err());
    for (generation, bytes) in [
        (1, MAX_BYTES - 1),
        (2, MAX_BYTES),
        (3, MAX_BYTES + 1),
        (4, MAX_BYTES - 1),
    ] {
        let header =
            format!(r#"{{"nro2_live":{{"client":7,"generation":{generation},"rules":{{}}}}}}"#);
        let frame = header.replace("{}", &format!("{{{}}}", " ".repeat(bytes - header.len())));
        assert_eq!(frame.len(),bytes);
        let Ok(Request::Submit(update)) = session.read(7, &frame) else {
            panic!()
        };
        assert_eq!((update.client, update.generation), (7, generation));
        assert_eq!(update.message.is_ok(), bytes <= MAX_BYTES);
        assert!(session.read(7, &frame).is_err());
        assert!(matches!(session.read(7, query), Ok(Request::Query)));
    }
}

#[test]
fn repeated_sessions_never_publish_a_rejected_or_stale_generation() {
    let mut q = Delivery::default();
    let rounds = if std::env::var_os("VISIONARY_REGRESSION_FULL").is_some() { 10000 } else { 100 };
    for client in 1..=rounds {
        q.connect(client);
        let token = client * 10;
        q.submit(1, next(token + 1));
        q.submit(2, next(token + 2));
        if client > 1 {
            assert!(q.restoring());
            assert!(q.publish(|_| panic!("stale installation")).is_none());
            q.restored();
        }
        q.submit(3, Err("invalid snapshot".into()));
        let mut applied = None;
        assert_eq!(q.publish(|value| {
            applied = Some(value);
            Ok(())
        }), Some((2, None)));
        assert_eq!(applied, Some(token + 2));
        let (status, details) = q.receipt();
        assert!(status.valid(3), "invalid receipt");
        assert_eq!(status.active, 2);
        assert_eq!(status.rejection.as_deref(), Some("invalid snapshot"));
        assert_eq!(details.overrides, [format!("edit {}", token + 2)]);
        q.submit(4, next(token + 4));
        q.connect(0);
        assert!(q.pending().is_none(), "stale pending update");
        assert_eq!(q.receipt().0.active, 0);
    }
}
