//! Pure recovery policy shared by the plugin and host tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fall {
    Normal,
    Special,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freefall {
    Native,
    Remove,
    Add,
    Limit(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    NaturalEnd,
    AtFrame(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Special {
    Neutral,
    Side,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug)]
pub struct Rule<'a> {
    pub kind: i32,
    pub status: i32,
    pub motions: &'a [u64],
    pub costumes: &'a [u8],
    pub expected: Fall,
    pub freefall: Freefall,
    pub trigger: Trigger,
    pub reuse: Option<Special>,
}

impl Rule<'_> {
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
        // Only Add supports an early exit in this experiment.
        if let Trigger::AtFrame(frame) = self.trigger {
            if frame == 0 || self.freefall != Freefall::Add { return None; }
        }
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

/// Full replacement wire shared by the desktop and plugin. The native source
/// catalog is deliberately limited to paths verified in game.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleWire {
    pub fighter_kind: i32,
    pub status: i32,
    pub motions: Vec<u64>,
    pub costume_slots: Vec<u8>,
    pub expected: Fall,
    pub freefall: Freefall,
    pub trigger: Trigger,
    pub reuse: Option<Special>,
}

impl RuleWire {
    pub fn rule(&self) -> Rule<'_> {
        Rule { kind: self.fighter_kind, status: self.status, motions: &self.motions,
            costumes: &self.costume_slots, expected: self.expected, freefall: self.freefall,
            trigger: self.trigger, reuse: self.reuse }
    }

    pub fn valid(&self) -> bool {
        if self.costume_slots.is_empty() || self.motions.is_empty()
            || self.motions.len() > 2 || self.rule().plan().is_none()
            || self.freefall == Freefall::Native {
            return false;
        }
        let (expected, motions, max_frame, reuse): (Fall, &[u64], u16, Option<Special>) =
            match (self.fighter_kind, self.status) {
                (47, 0x1dd) => (Fall::Special, &[0x1158d0953d], 43, None),
                (0, 0x1de) => (Fall::Special, &[0xa28f17495, 0xed8a31e01], 37, Some(Special::Up)),
                (0, 0x1dc) => (Fall::Normal, &[0xd483c0ed2], 54, None),
                _ => return false,
            };
        self.expected == expected && self.motions.iter().all(|m| motions.contains(m))
            && (self.reuse.is_none() || self.reuse == reuse)
            && !matches!(self.trigger, Trigger::AtFrame(n) if n >= max_frame)
    }
}

/// Reject the complete snapshot on malformed or overlapping ownership.
pub fn valid_snapshot(rules: &[RuleWire]) -> bool {
    rules.len() <= 512 && rules.iter().all(RuleWire::valid)
        && rules.iter().enumerate().all(|(i, a)| !rules[..i].iter().any(|b| {
            a.fighter_kind == b.fighter_kind && a.status == b.status
                && a.motions.iter().any(|m| b.motions.contains(m))
                && a.costume_slots.iter().any(|c| b.costume_slots.contains(c))
        }))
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

pub fn plan(rules: &[Rule<'_>], request: Request) -> Option<Plan> {
    plan_iter(rules.iter().copied(), request)
}

pub fn plan_iter<'a>(rules: impl Iterator<Item = Rule<'a>>, request: Request) -> Option<Plan> {
    if !request.air || !request.ended || request.stopped || request.changing
        || request.queued || request.clear_buffer {
        return None;
    }
    let mut matching = rules.filter(|rule| rule.matches(request));
    let rule = matching.next()?;
    // Ambiguous ownership or overlapping rules must not change gameplay.
    if matching.next().is_some() { return None; }
    rule.plan()
}

// AtFrame is an optional early Add. The ordinary natural ending remains the
// fallback if the early crossing could not safely request a transition.
pub fn early_plan(rules: &[Rule<'_>], request: Request, previous: f32, frame: f32) -> Option<Plan> {
    early_plan_iter(rules.iter().copied(), request, previous, frame)
}

pub fn early_plan_iter<'a>(rules: impl Iterator<Item = Rule<'a>>, request: Request, previous: f32, frame: f32) -> Option<Plan> {
    if !request.air || request.ended || request.stopped || request.changing
        || request.queued || request.clear_buffer || request.target != Fall::Normal
        || !previous.is_finite() || !frame.is_finite() || previous < 0.0 {
        return None;
    }
    // A competing rule for the same source is ambiguous even if it expects
    // a different native destination (there is no native request yet).
    let mut matching = rules.filter(|rule| {
        rule.owns(request.kind, request.costume)
            && rule.status == request.status && rule.motions.contains(&request.motion)
    });
    let rule = matching.next()?;
    if matching.next().is_some() || !rule.matches(request) { return None; }
    let Trigger::AtFrame(threshold) = rule.trigger else { return None; };
    let threshold = f32::from(threshold);
    if previous >= threshold || frame < threshold { return None; }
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
    const RULE: Rule<'static> = Rule {
        kind: 47, status: 0x1dd, motions: &[123, 456], costumes: &[0, 1],
        expected: Fall::Special, freefall: Freefall::Remove, trigger: Trigger::NaturalEnd, reuse: None,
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
    fn early_add_crosses_threshold_without_replacing_other_requests() {
        let rule = Rule { expected: Fall::Normal, freefall: Freefall::Add,
            trigger: Trigger::AtFrame(40), ..RULE };
        let request = Request { target: Fall::Normal, ended: false, ..REQUEST };
        let rules = [rule];
        assert_eq!(early_plan(&rules, request, 39.13, 40.87).unwrap().target, Fall::Special);
        for (previous, frame) in [(38.0, 39.0), (40.0, 41.0), (41.0, 1.0), (39.0, f32::NAN)] {
            assert!(early_plan(&rules, request, previous, frame).is_none());
        }
        for request in [
            Request { air: false, ..request },
            Request { stopped: true, ..request },
            Request { changing: true, ..request },
            Request { queued: true, ..request },
            Request { clear_buffer: true, ..request },
            Request { ended: true, ..request },
            Request { motion: 789, ..request },
            Request { costume: 2, ..request },
        ] { assert!(early_plan(&rules, request, 39.0, 41.0).is_none()); }
        assert!(early_plan(&[rule, RULE], request, 39.0, 41.0).is_none());
        assert!(early_plan(&[Rule { trigger: Trigger::NaturalEnd, ..rule }], request, 39.0, 41.0).is_none());
        assert!(early_plan(&[Rule { trigger: Trigger::AtFrame(0), ..rule }], request, 0.0, 41.0).is_none());
        assert_eq!(plan(&rules, Request { ended: true, ..request }).unwrap().target, Fall::Special);
    }

    #[test]
    fn wire_rejects_unknown_sources_and_conflicting_owners() {
        let wire = RuleWire { fighter_kind: 0, status: 0x1dc,
            motions: vec![0xd483c0ed2], costume_slots: vec![0, 1],
            expected: Fall::Normal, freefall: Freefall::Add,
            trigger: Trigger::AtFrame(40), reuse: None };
        assert!(valid_snapshot(&[]));
        assert!(valid_snapshot(&[wire.clone()]));
        assert!(!valid_snapshot(&[wire.clone(), wire.clone()]));
        assert!(valid_snapshot(&[wire.clone(), RuleWire { costume_slots: vec![8], ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { motions: vec![123], ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { trigger: Trigger::AtFrame(54), ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { costume_slots: vec![], ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { reuse: Some(Special::Up), ..wire.clone() }]));
        let json = serde_json::to_string(&wire).unwrap();
        assert_eq!(serde_json::from_str::<RuleWire>(&json).unwrap(), wire);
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
