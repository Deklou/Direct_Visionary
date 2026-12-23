//! Conservative, motion-local observation of direct hitboxes.
//! The authored window must begin after the move's last active phase.
#[derive(Clone, Copy, Debug)]
pub struct WhiffHistory {
    observed_start: bool,
    seen_active: bool,
    contacted: bool,
    active: bool,
    last_frame: f32,
}

impl WhiffHistory {
    pub fn new(frame: f32) -> Self {
        Self {
            observed_start: frame.is_finite() && (0.0..=1.0).contains(&frame),
            seen_active: false,
            contacted: false,
            active: false,
            last_frame: frame,
        }
    }

    pub fn observations(&self) -> (bool, bool, bool) {
        (self.observed_start, self.seen_active, self.contacted)
    }

    pub fn observe(&mut self, frame: f32, active: bool, contact: bool) -> bool {
        if frame < self.last_frame || !self.last_frame.is_finite() {
            *self = Self::new(frame);
        }
        if !frame.is_finite() || frame < 0.0 {
            self.observed_start = false;
        }
        self.last_frame = frame;
        self.seen_active |= active;
        self.contacted |= contact;
        self.active = active;
        self.observed_start && self.seen_active && !self.active && !self.contacted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_and_active_frames_are_not_whiffs() {
        let mut h = WhiffHistory::new(0.0);
        assert!(!h.observe(1.0, false, false));
        assert!(!h.observe(4.0, true, false));
        assert!(h.observe(8.0, false, false));
        assert!(!h.observe(10.0, true, false));
        assert!(h.observe(14.0, false, false));
    }

    #[test]
    fn contact_is_latched_across_hitbox_phases() {
        let mut h = WhiffHistory::new(0.0);
        assert!(!h.observe(4.0, true, true));
        assert!(!h.observe(8.0, false, false));
        assert!(!h.observe(12.0, true, false));
        assert!(!h.observe(16.0, false, false));
        assert!(!h.observe(0.0, false, false));
        assert!(!h.observe(4.0, true, false));
        assert!(h.observe(8.0, false, false));
    }

    #[test]
    fn incomplete_history_and_no_hitbox_fail_closed() {
        let mut h = WhiffHistory::new(6.0);
        assert!(!h.observe(6.0, true, false));
        assert!(!h.observe(8.0, false, false));
        let mut h = WhiffHistory::new(0.0);
        assert!(!h.observe(20.0, false, false));
    }
}
