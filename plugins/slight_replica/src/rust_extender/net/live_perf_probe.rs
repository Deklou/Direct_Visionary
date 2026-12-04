//! Temporary opt-in diagnostic ID on the last field of a hitbox snapshot.
//! Shared with the editor; do not parse or scan the full JSON on the normal path.
pub(crate) fn id(payload: &str) -> Option<u64> {
    let payload = payload.strip_suffix('}')?;
    let tail = &payload.as_bytes()[payload.len().saturating_sub(48)..];
    let marker = b",\"live_perf_id\":";
    let at = tail.windows(marker.len()).rposition(|window| window == marker)?;
    let number = std::str::from_utf8(&tail[at + marker.len()..]).ok()?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_perf_id_requires_numeric_trailing_field() {
        assert_eq!(id(r#"{"hitbox_rules_scoped":[],"live_perf_id":17}"#), Some(17));
        assert_eq!(id(r#"{"hitbox_rules_scoped":[]}"#), None);
        assert_eq!(id(r#"{"hitbox_rules_scoped":[],"live_perf_id":"17"}"#), None);
        assert_eq!(id(r#"{"hitbox_rules_scoped":[],"live_perf_id":17,"other":0}"#), None);
        assert_eq!(id(r#"{"hitbox_rules_scoped":[],"live_perf_id":18446744073709551615}"#), Some(u64::MAX));
        assert_eq!(id(r#"{"hitbox_rules_scoped":[],"live_perf_id":18446744073709551616}"#), None);
    }
}
