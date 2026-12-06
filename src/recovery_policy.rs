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
    AddLimited(u16),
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
            if frame == 0 || !matches!(self.freefall, Freefall::Add | Freefall::AddLimited(_)) { return None; }
        }
        let (target, limit) = match (self.freefall, self.expected) {
            (Freefall::Native, target) => (target, None),
            (Freefall::Remove, Fall::Special) => (Fall::Normal, None),
            (Freefall::Add, Fall::Normal) => (Fall::Special, None),
            (Freefall::AddLimited(frames), Fall::Normal) if frames > 0 =>
                (Fall::Special, Some(frames)),
            (Freefall::Limit(frames), Fall::Special) if frames > 0 =>
                (Fall::Special, Some(frames)),
            _ => return None,
        };
        Some(Plan { target, limit, reuse: self.reuse })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    WolfSide,
    MarioUp,
    MarioNeutral,
    Observed(ObservedSource),
}

/// An exact terminal path observed in game, not a guessed status for a motion name.
/// Early Add is opt-in for observed normal exits; native resources and
/// special reuse are not audited by discovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedSource {
    pub fighter_kind: i32,
    pub status: i32,
    pub motion: u64,
    pub expected: Fall,
}

impl ObservedSource {
    pub fn valid(self) -> bool {
        // Fighter kinds and status families from the pinned 13.0.5 constants.
        // This is a conservative structural check, not an audit of every status.
        (0..=0x5d).contains(&self.fighter_kind)
            && (self.status == 0x36 || (0x1dc..=0x3ff).contains(&self.status)
                && self.status != 0x1e0)
            && self.motion > 0 && self.motion <= 0xff_ffff_ffff
            && self.motion != 0xc016dd1c6
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceObservation {
    pub client: u64,
    pub costume: u8,
    pub source: ObservedSource,
}

impl Source {
    pub fn from_selection(fighter: &str, motion: &str) -> Option<Self> {
        match (fighter, motion) {
            ("wolf", "special_s_start" | "special_air_s_start" | "special_s" | "special_air_s"
                | "special_s_end" | "special_air_s_end") => Some(Self::WolfSide),
            ("mario", "special_hi" | "special_air_hi") => Some(Self::MarioUp),
            ("mario", "special_n" | "special_air_n") => Some(Self::MarioNeutral),
            _ => None,
        }
    }

    pub fn from_status(kind: i32, status: i32) -> Option<Self> {
        match (kind, status) {
            (47, 0x1dd) => Some(Self::WolfSide),
            (0, 0x1de) => Some(Self::MarioUp),
            (0, 0x1dc) => Some(Self::MarioNeutral),
            _ => None,
        }
    }

    pub fn owner(self) -> (i32, i32) {
        match self {
            Self::WolfSide => (47, 0x1dd),
            Self::MarioUp => (0, 0x1de),
            Self::MarioNeutral => (0, 0x1dc),
            Self::Observed(source) => (source.fighter_kind, source.status),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WolfSide => "Wolf Side B (air end)",
            Self::MarioUp => "Mario Up B (ground + air)",
            Self::MarioNeutral => "Mario Neutral B (air)",
            Self::Observed(_) => "Observed natural exit",
        }
    }

    pub fn expected(self) -> Fall {
        match self { Self::MarioNeutral => Fall::Normal, Self::Observed(source) => source.expected, _ => Fall::Special }
    }

    pub fn motions(&self) -> &[u64] {
        match self {
            Self::WolfSide => &[0x1158d0953d],
            Self::MarioUp => &[0xa28f17495, 0xed8a31e01],
            Self::MarioNeutral => &[0xd483c0ed2],
            Self::Observed(source) => std::slice::from_ref(&source.motion),
        }
    }

    pub fn end_frame(self) -> u16 {
        match self { Self::WolfSide => 43, Self::MarioUp => 37, Self::MarioNeutral => 54, Self::Observed(_) => 0 }
    }

    pub fn reuse_slot(self) -> Option<Special> {
        match self { Self::MarioUp => Some(Special::Up), _ => None }
    }

    pub fn wire(self, costume_slots: Vec<u8>, freefall: Freefall, trigger: Trigger,
        reuse: Option<Special>) -> RuleWire {
        let (fighter_kind, status) = self.owner();
        RuleWire { fighter_kind, status, motions: self.motions().to_vec(), costume_slots,
            expected: self.expected(), freefall, trigger, reuse }
    }
}

/// Full replacement wire shared by the desktop and plugin. Audited sources
/// permit their verified options; observed normal exits may also opt into early Add.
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

    pub fn audited(&self) -> bool {
        Source::from_status(self.fighter_kind, self.status).is_some_and(|source|
            self.motions.as_slice() == source.motions())
    }

    /// Older discovery-capable plugins reject early rules for observed paths.
    pub fn requires_observed_early(&self) -> bool {
        !self.audited() && matches!(self.trigger, Trigger::AtFrame(_))
    }

    pub fn valid(&self) -> bool {
        if self.costume_slots.is_empty() || self.motions.is_empty()
            || self.motions.len() > 2 || self.rule().plan().is_none()
            || self.freefall == Freefall::Native {
            return false;
        }
        if let Some(source) = Source::from_status(self.fighter_kind, self.status) {
            if self.motions.as_slice() == source.motions() {
                return self.expected == source.expected()
                    && (self.reuse.is_none() || self.reuse == source.reuse_slot())
                    && !matches!(self.trigger, Trigger::AtFrame(n) if n >= source.end_frame());
            }
            // Never use a partial observed source to bypass a grouped audited path.
            if self.motions.iter().any(|m| source.motions().contains(m)) { return false; }
        }
        let [motion] = self.motions.as_slice() else { return false; };
        ObservedSource { fighter_kind: self.fighter_kind, status: self.status,
            motion: *motion, expected: self.expected }.valid()
            && self.reuse.is_none()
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Receipt of a successful queued rewrite. Only an identical native request
/// while that exact rewritten destination is still queued may reuse it.
#[derive(Clone, Copy, Debug)]
pub struct RewriteReceipt {
    pub source: Request,
    pub applied: Fall,
    pub frame_bits: u32,
    pub tick: u64,
}

impl RewriteReceipt {
    pub fn repeat(self, request: Request, queued: Option<Fall>, frame_bits: u32, tick: u64) -> Option<Plan> {
        if self.source.queued || !self.source.air || !self.source.ended
            || self.source.stopped || self.source.changing || self.source.clear_buffer
            || self.source.target == self.applied
            || !request.queued || queued != Some(self.applied)
            || frame_bits != self.frame_bits || tick != self.tick
            || (Request { queued: false, ..request }) != self.source {
            return None;
        }
        // Repeat the destination only, never rearm a timer or reuse lock.
        Some(Plan { target: self.applied, limit: None, reuse: None })
    }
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
    #[test]
    fn repeated_native_request_preserves_only_our_accepted_rewrite() {
        let source = Request {
            kind: 62, costume: 0, status: 0x1de, motion: 0xa28f17495,
            target: Fall::Special, air: true, ended: true, stopped: false,
            changing: false, queued: false, clear_buffer: false,
        };
        let receipt = RewriteReceipt { source, applied: Fall::Normal,
            frame_bits: 65.0f32.to_bits(), tick: 100 };
        let repeat = Request { queued: true, ..source };
        let check = |request, queue, frame, tick| receipt.repeat(request, queue, frame, tick);
        let frame = receipt.frame_bits;
        assert_eq!(check(repeat, Some(Fall::Normal), frame, 100),
            Some(Plan { target: Fall::Normal, limit: None, reuse: None }));
        for different in [
            Request { kind: 47, ..repeat }, Request { costume: 1, ..repeat },
            Request { status: 0x1e2, ..repeat }, Request { motion: 123, ..repeat },
            Request { target: Fall::Normal, ..repeat }, Request { air: false, ..repeat },
            Request { ended: false, ..repeat }, Request { stopped: true, ..repeat },
            Request { changing: true, ..repeat }, Request { clear_buffer: true, ..repeat },
            Request { queued: false, ..repeat },
        ] {
            assert!(check(different, Some(Fall::Normal), frame, 100).is_none());
        }
        assert!(check(repeat, Some(Fall::Special), frame, 100).is_none());
        assert!(check(repeat, None, frame, 100).is_none());
        assert!(check(repeat, Some(Fall::Normal), frame, 101).is_none());
        assert!(check(repeat, Some(Fall::Normal), 66.0f32.to_bits(), 100).is_none());
        let add_source = Request { target: Fall::Normal, ..source };
        let add = RewriteReceipt { source: add_source, applied: Fall::Special, ..receipt };
        assert_eq!(add.repeat(Request { queued: true, ..add_source }, Some(Fall::Special), frame, 100),
            Some(Plan { target: Fall::Special, limit: None, reuse: None }));
    }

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
        let limited = Rule { freefall: Freefall::AddLimited(20), ..rule };
        assert_eq!(early_plan(&[limited], request, 39.0, 40.0).unwrap().limit, Some(20));
        assert_eq!(plan(&[limited], Request { ended: true, ..request }).unwrap().limit, Some(20));
        assert!(early_plan(&[Rule { freefall: Freefall::AddLimited(0), ..rule }], request, 39.0, 40.0).is_none());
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
        // Observed paths are structurally validated rather than restricted to
        // the audited motion list. An invalid hash must still be rejected.
        assert!(!valid_snapshot(&[RuleWire { motions: vec![0], ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { trigger: Trigger::AtFrame(54), ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { costume_slots: vec![], ..wire.clone() }]));
        assert!(!valid_snapshot(&[RuleWire { reuse: Some(Special::Up), ..wire.clone() }]));
        let json = serde_json::to_string(&wire).unwrap();
        assert_eq!(serde_json::from_str::<RuleWire>(&json).unwrap(), wire);
    }

    #[test]
    fn observed_sources_only_modify_exact_natural_paths() {
        let source = ObservedSource { fighter_kind: 47, status: 0x1e2,
            motion: 0xfb29587f1, expected: Fall::Special };
        let wire = Source::Observed(source).wire(vec![1], Freefall::Limit(20), Trigger::NaturalEnd, None);
        assert!(wire.valid());
        assert!(!RuleWire { status: 0x1e0, ..wire.clone() }.valid());
        assert!(!RuleWire { status: 0x47, ..wire.clone() }.valid());
        assert!(!RuleWire { fighter_kind: 0x60, ..wire.clone() }.valid());
        assert!(!RuleWire { reuse: Some(Special::Up), ..wire.clone() }.valid());
        let request = Request { kind: 47, costume: 1, status: source.status, motion: source.motion, ..REQUEST };
        assert_eq!(plan(&[wire.rule()], request).unwrap().limit, Some(20));
        assert!(plan(&[wire.rule()], Request { costume: 2, ..request }).is_none());
        assert!(plan(&[wire.rule()], Request { status: 0x1dd, ..request }).is_none());
        assert!(plan(&[wire.rule()], Request { target: Fall::Normal, ..request }).is_none());
        let normal = Source::Observed(ObservedSource { expected: Fall::Normal, ..source });
        assert!(normal.wire(vec![1], Freefall::Add, Trigger::AtFrame(20), None).valid());
        assert!(normal.wire(vec![1], Freefall::Add, Trigger::NaturalEnd, None).valid());
    }

    #[test]
    fn observed_early_add_is_exact_and_opt_in() {
        let source = Source::Observed(ObservedSource { fighter_kind: 24, status: 0x36,
            motion: 0xa12345678, expected: Fall::Normal });
        let wire = source.wire(vec![0], Freefall::AddLimited(20), Trigger::AtFrame(30), None);
        assert!(wire.valid());
        assert!(wire.requires_observed_early());
        let request = Request { kind: 24, costume: 0, status: 0x36,
            motion: 0xa12345678, target: Fall::Normal, ended: false, ..REQUEST };
        assert_eq!(early_plan(&[wire.rule()], request, 29.5, 30.5),
            Some(Plan { target: Fall::Special, limit: Some(20), reuse: None }));
        for wrong in [
            Request { kind: 0, ..request }, Request { costume: 1, ..request },
            Request { status: 0x1de, ..request }, Request { motion: 1, ..request },
            Request { air: false, ..request }, Request { queued: true, ..request },
            Request { changing: true, ..request }, Request { stopped: true, ..request },
        ] { assert!(early_plan(&[wire.rule()], wrong, 29.5, 30.5).is_none()); }
        assert!(!RuleWire { trigger: Trigger::AtFrame(0), ..wire.clone() }.valid());
        assert!(!RuleWire { expected: Fall::Special, freefall: Freefall::Remove, ..wire.clone() }.valid());
        assert!(!RuleWire { reuse: Some(Special::Up), ..wire.clone() }.valid());
        assert!(!RuleWire { freefall: Freefall::AddLimited(0), ..wire.clone() }.valid());
        assert!(plan(&[wire.rule()], Request { ended: true, ..request }).is_some());
        assert!(!Source::MarioNeutral.wire(vec![0], Freefall::Add, Trigger::AtFrame(40), None).requires_observed_early());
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
