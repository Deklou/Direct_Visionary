//! Called after kind, slot, motion and ID have been checked.
#[derive(Clone, Copy)]
pub(super) struct Window {
    start: f32,
    end: f32,
    variant: Option<[f32; 5]>,
}

impl Window {
    pub(super) fn new(
        start: Option<f32>,
        end: Option<f32>,
        func: Option<&str>,
        signature: Option<[f32; 5]>,
    ) -> Self {
        Self {
            start: start.unwrap_or(f32::NEG_INFINITY),
            end: end.unwrap_or(f32::INFINITY),
            variant: signature.filter(|_| func == Some("ATTACK_VARIANT")),
        }
    }

    pub(super) fn conflicts(self, other: Self) -> bool {
        self.start <= other.end && other.start <= self.end
            && !matches!((self.variant, other.variant), (Some(a), Some(b)) if a != b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_distinct_guarded_calls_may_share_a_window() {
        let variant = |damage, frame| Window::new(
            Some(frame), Some(frame), Some("ATTACK_VARIANT"),
            Some([damage, 50., 70., 0., 30.]),
        );
        let hit = variant(9.775, 10.);
        assert!(!hit.conflicts(variant(8.5, 10.)));
        assert!(!hit.conflicts(variant(9.775, 11.)));
        assert!(hit.conflicts(variant(9.775, 10.)));
        assert!(hit.conflicts(Window::new(None, None, Some("ATTACK"), Some([0.; 5]))));
        assert!(hit.conflicts(Window::new(Some(9.), Some(10.), None, None)));
    }
}
