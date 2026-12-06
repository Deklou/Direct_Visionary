//! Pure recovery policy shared by the plugin and host tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fall {
    Normal,
    Special,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freefall {
    Native,
    Remove,
    Add,
    Limit(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Neutral,
    Side,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub kind: i32,
    pub status: i32,
    pub motions: &'static [u64],
    pub costumes: &'static [u8],
    pub expected: Fall,
    pub freefall: Freefall,
    pub reuse: Option<Special>,
}

impl Rule {
    pub fn owns(self, kind: i32, costume: u8) -> bool {
        self.kind == kind && self.costumes.contains(&costume)
    }

    pub fn matches(self, request: Request) -> bool {
        self.owns(request.kind, request.costume)
            && self.status == request.status
            && self.motions.contains(&request.motion)
            && self.expected == request.target
    }

    fn plan(self) -> Option<Plan> {
        let (target, limit) = match (self.freefall, self.expected) {
            (Freefall::Native, target) => (target, None),
            (Freefall::Remove, Fall::Special) => (Fall::Normal, None),
            (Freefall::Add, Fall::Normal) => (Fall::Special, None),
            (Freefall::Limit(frames), Fall::Special) if frames > 0 =>
                (Fall::Special, Some(frames)),
            _ => return None,
        };
        Some(Plan { target, limit, reuse: self.reuse })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub kind: i32,
    pub costume: u8,
    pub status: i32,
    pub motion: u64,
    pub target: Fall,
    pub air: bool,
    pub ended: bool,
    pub stopped: bool,
    pub changing: bool,
    pub queued: bool,
    pub clear_buffer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub target: Fall,
    pub limit: Option<u16>,
    pub reuse: Option<Special>,
}

pub fn plan(rules: &[Rule], request: Request) -> Option<Plan> {
    if !request.air || !request.ended || request.stopped || request.changing
        || request.queued || request.clear_buffer {
        return None;
    }
    let mut matching = rules.iter().copied().filter(|rule| rule.matches(request));
    let rule = matching.next()?;
    // Ambiguous ownership or overlapping rules must not change gameplay.
    if matching.next().is_some() { return None; }
    rule.plan()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    Waiting(u16),
    Running(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Awaiting,
    InFall { paused: bool },
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Keep(Timer),
    Cancel,
    Expire,
}

impl Timer {
    pub fn step(self, observation: Observation) -> Step {
        match (self, observation) {
            (_, Observation::Interrupted) => Step::Cancel,
            (Self::Waiting(_), Observation::Awaiting) => Step::Keep(self),
            (Self::Waiting(frames), Observation::InFall { .. }) =>
                Step::Keep(Self::Running(frames)),
            (Self::Running(_), Observation::Awaiting) => Step::Cancel,
            (Self::Running(_), Observation::InFall { paused: true }) => Step::Keep(self),
            (Self::Running(frames), Observation::InFall { paused: false }) => {
                if frames <= 1 { Step::Expire }
                else { Step::Keep(Self::Running(frames - 1)) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RULE: Rule = Rule {
        kind: 47, status: 0x1dd, motions: &[123, 456], costumes: &[0, 1],
        expected: Fall::Special, freefall: Freefall::Remove, reuse: None,
    };
    const REQUEST: Request = Request {
        kind: 47, costume: 0, status: 0x1dd, motion: 123,
        target: Fall::Special, air: true, ended: true, stopped: false,
        changing: false, queued: false, clear_buffer: false,
    };

    #[test]
    fn exact_owner_and_natural_ending() {
        let rules = [RULE];
        assert_eq!(plan(&rules, REQUEST).unwrap().target, Fall::Normal);
        assert!(plan(&rules, Request { motion: 456, ..REQUEST }).is_some());
        for request in [
            Request { kind: 0, ..REQUEST },
            Request { costume: 2, ..REQUEST },
            Request { status: 0x1de, ..REQUEST },
            Request { motion: 789, ..REQUEST },
            Request { target: Fall::Normal, ..REQUEST },
            Request { air: false, ..REQUEST },
            Request { ended: false, ..REQUEST },
            Request { stopped: true, ..REQUEST },
            Request { changing: true, ..REQUEST },
            Request { queued: true, ..REQUEST },
            Request { clear_buffer: true, ..REQUEST },
        ] { assert!(plan(&rules, request).is_none()); }
        assert!(plan(&[], REQUEST).is_none());
        assert!(plan(&[RULE, RULE], REQUEST).is_none());
    }

    #[test]
    fn freefall_and_reuse_are_separate() {
        for freefall in [Freefall::Native, Freefall::Remove, Freefall::Limit(12)] {
            let rule = Rule { freefall, reuse: Some(Special::Up), ..RULE };
            let decision = plan(&[rule], REQUEST).unwrap();
            assert_eq!(decision.reuse, Some(Special::Up));
            assert_eq!(decision.target, if freefall == Freefall::Remove { Fall::Normal } else { Fall::Special });
            assert_eq!(decision.limit, if freefall == Freefall::Limit(12) { Some(12) } else { None });
        }
        let add = Rule { freefall: Freefall::Add, expected: Fall::Normal, ..RULE };
        assert_eq!(plan(&[add], Request { target: Fall::Normal, ..REQUEST }).unwrap(),
            Plan { target: Fall::Special, limit: None, reuse: None });
        for freefall in [Freefall::Add, Freefall::Limit(0)] {
            assert!(plan(&[Rule { freefall, ..RULE }], REQUEST).is_none());
        }
    }

    #[test]
    fn timer_waits_for_entry_pauses_and_expires() {
        let waiting = Timer::Waiting(2);
        let active = Observation::InFall { paused: false };
        let paused = Observation::InFall { paused: true };
        assert_eq!(waiting.step(Observation::Awaiting), Step::Keep(waiting));
        assert_eq!(waiting.step(active), Step::Keep(Timer::Running(2)));
        assert_eq!(Timer::Running(2).step(paused), Step::Keep(Timer::Running(2)));
        assert_eq!(Timer::Running(2).step(active), Step::Keep(Timer::Running(1)));
        assert_eq!(Timer::Running(1).step(active), Step::Expire);
        assert_eq!(Timer::Running(1).step(Observation::Interrupted), Step::Cancel);
        assert_eq!(waiting.step(Observation::Interrupted), Step::Cancel);
        assert_eq!(Timer::Running(1).step(Observation::Awaiting), Step::Cancel);
    }
}
