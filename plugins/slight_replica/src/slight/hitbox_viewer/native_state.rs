//! Native status writes belong to one capsule during one uninterrupted motion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Visit {
    pub id: u32,
    pub accessor: usize,
    pub kind: i32,
    pub costume: i32,
    pub status: i32,
    pub motion: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Capsule {
    pub index: i32,
    pub bone: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Write {
    pub visit: Visit,
    pub capsule: Capsule,
    frame: f32,
    end: f32,
    original: i32,
    written: i32,
}

impl Write {
    pub fn continues(self, visit: Visit, frame: f32) -> bool {
        self.visit == visit && frame.is_finite() && frame >= self.frame
    }

    /// The native command ran before the hook. Its new status supersedes any
    /// previous baseline, even if it equals our last write.
    pub fn record(
        previous: Option<Self>,
        visit: Visit,
        capsule: Capsule,
        frame: f32,
        end: f32,
        native_call: bool,
        before: i32,
        desired: i32,
        after: i32,
    ) -> Option<Self> {
        if after != desired || !(0..=3).contains(&before) || !frame.is_finite() || frame >= end {
            return None;
        }
        let original = previous
            .filter(|p| {
                !native_call
                    && p.continues(visit, frame)
                    && p.capsule == capsule
                    && p.written == before
            })
            .map_or(before, |p| p.original);
        (original != desired).then_some(Self {
            visit,
            capsule,
            frame,
            end,
            original,
            written: desired,
        })
    }

    /// Removal returns to the observed native value. Both authored and
    /// original windows have ended at the union boundary, hence NORMAL.
    pub fn restore(
        self,
        visit: Visit,
        frame: f32,
        resolved: Option<i32>,
        current: i32,
    ) -> Option<i32> {
        if !self.continues(visit, frame)
            || resolved != Some(self.capsule.index)
            || current != self.written
        {
            return None;
        }
        let status = if frame >= self.end { 0 } else { self.original };
        (status != current).then_some(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: Visit = Visit {
        id: 8,
        accessor: 44,
        kind: 7,
        costume: 0,
        status: 30,
        motion: 900,
    };
    const HEAD: Capsule = Capsule {
        index: 4,
        bone: Some(111),
    };

    #[test]
    fn t05_only_confirmed_changes_are_owned() {
        assert!(Write::record(None, A, HEAD, 4., 9., false, 2, 2, 2).is_none());
        assert!(Write::record(None, A, HEAD, 4., 9., false, 0, 2, 0).is_none());
        let w = Write::record(None, A, HEAD, 4., 9., false, 0, 2, 2).unwrap();
        let held = Write::record(Some(w), A, HEAD, 5., 9., false, 2, 2, 2).unwrap();
        assert_eq!(held.restore(A, 5., Some(4), 2), Some(0));
        assert_eq!(held.restore(A, 10., Some(4), 2), Some(0));
        assert_eq!(held.restore(A, 5., Some(4), 3), None);
        assert_eq!(held.restore(A, 5., Some(5), 2), None);
        assert_eq!(held.restore(A, 5., None, 2), None);
        assert!(Write::record(Some(w), A, HEAD, 5., 9., true, 2, 2, 2).is_none());
    }

    #[test]
    fn t05_no_delayed_restore_across_identity_or_phase() {
        let w = Write::record(None, A, HEAD, 4., 9., false, 1, 2, 2).unwrap();
        for other in [
            Visit { id: 520, ..A },
            Visit { accessor: 45, ..A },
            Visit { kind: 8, ..A },
            Visit { costume: 1, ..A },
            Visit { motion: 901, ..A },
            Visit { status: 31, ..A },
        ] {
            assert_eq!(w.restore(other, 5., Some(4), 2), None);
        }
        assert_eq!(w.restore(A, 3., Some(4), 2), None);
        assert_eq!(w.restore(A, f32::NAN, Some(4), 2), None);
        assert_eq!(w.restore(A, 5., Some(4), 2), Some(1));
        assert_eq!(w.restore(A, 9., Some(4), 2), Some(0));
    }

    #[test]
    fn t05_vanilla_reset_supersedes_original_and_groups_are_independent() {
        let w = Write::record(None, A, HEAD, 4., 9., false, 1, 2, 2).unwrap();
        let b = Visit { id: 520, ..A };
        let arm = Capsule {
            index: 2,
            bone: Some(222),
        };
        let second = Write::record(None, b, arm, 4., 12., false, 2, 0, 0).unwrap();
        let reset = Write::record(Some(w), A, HEAD, 6., 9., true, 0, 2, 2).unwrap();
        assert_eq!(reset.restore(A, 7., Some(4), 2), Some(0));
        assert_eq!(second.restore(b, 7., Some(2), 0), Some(2));
        assert_eq!(second.restore(b, 13., Some(2), 0), None);
    }
}

#[derive(Default)]
pub struct Playback {
    pub visit: Option<Visit>,
    frame: f32,
    pub fired: std::collections::HashSet<u64>,
}

impl Playback {
    /// Only a continuous visit has a previous frame. A repeated frame is still observed.
    pub fn observe(&mut self, visit: Visit, frame: f32) -> Option<f32> {
        let previous = (self.visit == Some(visit) && frame >= self.frame).then_some(self.frame);
        if previous.is_none() {
            self.fired.clear();
        }
        self.visit = Some(visit);
        self.frame = frame;
        previous
    }
}

/// A connected editor may introduce a phase into a move with no prior rules.
/// Without a client, keep only the visits still protecting a fired command.
pub fn observe_playback(
    states: &mut std::collections::HashMap<u32, Playback>,
    visit: Visit,
    frame: f32,
    has_events: bool,
    connected: bool,
) -> Option<f32> {
    if has_events || connected {
        return states.entry(visit.id).or_default().observe(visit, frame);
    }
    let state = states.get_mut(&visit.id)?;
    let previous = state.observe(visit, frame);
    if state.fired.is_empty() {
        states.remove(&visit.id);
    }
    previous
}

#[test]
fn t05_empty_live_project_tracks_the_move_before_its_first_phase() {
    let v = Visit { id: 8, accessor: 44, kind: 0, costume: 0, status: 47, motion: 900 };
    let other = Visit { id: 9, accessor: 45, ..v };
    let mut states = std::collections::HashMap::new();
    assert_eq!(observe_playback(&mut states, v, 5., false, true), None);
    assert_eq!(observe_playback(&mut states, v, 51., false, true), Some(5.));
    assert_eq!(observe_playback(&mut states, other, 17., false, true), None);
    assert_eq!(observe_playback(&mut states, v, 52., true, true), Some(51.));
    assert_eq!(observe_playback(&mut states, other, 22., true, true), Some(17.));
    assert_eq!(observe_playback(&mut states, v, 5., true, true), None);
    states.get_mut(&v.id).unwrap().fired.insert(42);
    observe_playback(&mut states, v, 20., false, false);
    assert!(states[&v.id].fired.contains(&42));
    observe_playback(&mut states, Visit { status: 0, ..v }, 0., false, false);
    assert!(!states.contains_key(&v.id));
    observe_playback(&mut states, other, 24., false, false);
    assert!(states.is_empty());
}

#[test]
fn t05_frame_zero_rearms_after_idle_restart_or_replacement_only() {
    let a = Visit {
        id: 8,
        accessor: 44,
        kind: 7,
        costume: 0,
        status: 30,
        motion: 900,
    };
    let mut p = Playback::default();
    assert_eq!(p.observe(a, 0.), None);
    p.fired.insert(42);
    assert_eq!(p.observe(a, 0.), Some(0.));
    assert_eq!(p.observe(a, 3.), Some(0.));
    assert!(p.fired.contains(&42));
    for (visit, frame) in [
        (a, 0.),
        (Visit { motion: 1, ..a }, 3.),
        (Visit { accessor: 99, ..a }, 3.),
        (Visit { status: 31, ..a }, 3.),
    ] {
        p.observe(a, 3.);
        p.fired.insert(42);
        assert_eq!(p.observe(visit, frame), None);
        assert!(p.fired.is_empty());
    }
}
