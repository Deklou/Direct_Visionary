//! Shared editor/plugin cancel action catalogue.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CancelTarget {
    #[default]
    Grab,
    Jab,
    TiltF,
    TiltU,
    TiltD,
    SmashF,
    SmashU,
    SmashD,
    AirN,
    AirF,
    AirB,
    AirU,
    AirD,
    SpecialN,
    SpecialS,
    SpecialHi,
    SpecialLw,
    Jump,
    Walk,
    Dash,
    Crouch,
    Turn,
    Shield,
    SpotDodge,
    RollF,
    RollB,
    AirDodge,
    DashAttack,
    DashGrab,
    PivotGrab,
    AirLasso,
    PlatformDrop,
    // Contextual mode, expanded into concrete actions by the runtime.
    Input,
    FastFall,
}

impl CancelTarget {
    pub const GRABS: [Self; 4] = [Self::Grab, Self::DashGrab, Self::PivotGrab, Self::AirLasso];
    pub const JABS: [Self; 2] = [Self::Jab, Self::DashAttack];
    pub const TILTS: [Self; 3] = [Self::TiltF, Self::TiltU, Self::TiltD];
    pub const SMASHES: [Self; 3] = [Self::SmashF, Self::SmashU, Self::SmashD];
    pub const AERIALS: [Self; 5] = [Self::AirN, Self::AirF, Self::AirB, Self::AirU, Self::AirD];
    pub const SPECIALS: [Self; 4] = [Self::SpecialN, Self::SpecialS, Self::SpecialHi, Self::SpecialLw];
    pub const MOVEMENT: [Self; 7] = [Self::Jump, Self::Walk, Self::Dash, Self::Crouch, Self::Turn, Self::PlatformDrop, Self::FastFall];
    pub const DEFENSE: [Self; 5] = [Self::Shield, Self::SpotDodge, Self::RollF, Self::RollB, Self::AirDodge];

    // Resolve only one requested action; direction-specific actions precede movement.
    pub const PRIORITY: [Self; 33] = [Self::PivotGrab, Self::DashGrab, Self::Grab, Self::AirLasso, Self::AirDodge, Self::SpotDodge, Self::RollF, Self::RollB, Self::Shield, Self::SpecialHi, Self::SpecialLw, Self::SpecialS, Self::SpecialN, Self::DashAttack, Self::SmashU, Self::SmashD, Self::SmashF, Self::TiltU, Self::TiltD, Self::TiltF, Self::Jab, Self::AirN, Self::AirF, Self::AirB, Self::AirU, Self::AirD, Self::Jump, Self::PlatformDrop, Self::Crouch, Self::Dash, Self::Turn, Self::Walk, Self::FastFall];

    pub fn label(self) -> &'static str {
        match self {
            Self::Grab => "Standing Grab",
            Self::Jab => "Jab",
            Self::TiltF => "Forward Tilt",
            Self::TiltU => "Up Tilt",
            Self::TiltD => "Down Tilt",
            Self::SmashF => "Forward Smash",
            Self::SmashU => "Up Smash",
            Self::SmashD => "Down Smash",
            Self::AirN => "Neutral Air",
            Self::AirF => "Forward Air",
            Self::AirB => "Back Air",
            Self::AirU => "Up Air",
            Self::AirD => "Down Air",
            Self::SpecialN => "Neutral Special",
            Self::SpecialS => "Side Special",
            Self::SpecialHi => "Up Special",
            Self::SpecialLw => "Down Special",
            Self::Jump => "Jump",
            Self::Walk => "Walk",
            Self::Dash => "Dash",
            Self::Crouch => "Crouch",
            Self::Turn => "Turn",
            Self::Shield => "Shield",
            Self::SpotDodge => "Spot Dodge",
            Self::RollF => "Forward Roll",
            Self::RollB => "Backward Roll",
            Self::AirDodge => "Air Dodge",
            Self::DashAttack => "Dash Attack",
            Self::DashGrab => "Dash Grab",
            Self::PivotGrab => "Pivot Grab",
            Self::AirLasso => "Air Lasso",
            Self::PlatformDrop => "Platform Drop",
            Self::Input => "Contextual Input",
            Self::FastFall => "Fast Fall (native)",
        }
    }

    pub fn bit(self) -> u64 {
        1u64 << (self as u8)
    }

    pub fn contextual(self) -> bool {
        !matches!(self, Self::Input | Self::AirLasso | Self::FastFall)
    }

    pub fn action_mask(self, air: bool) -> u64 {
        if self == Self::Input {
            Self::PRIORITY.into_iter()
                .filter(|target| target.contextual() && target.supports_situation(air))
                .fold(0, |mask, target| mask | target.bit())
        } else if self.supports_situation(air) {
            self.bit()
        } else {
            0
        }
    }

    pub fn supports_situation(self, air: bool) -> bool {
        match self {
            Self::Input => true,
            Self::Jump | Self::SpecialN | Self::SpecialS | Self::SpecialHi | Self::SpecialLw => true,
            Self::AirN | Self::AirF | Self::AirB | Self::AirU | Self::AirD | Self::AirDodge | Self::AirLasso | Self::FastFall => air,
            _ => !air,
        }
    }

    pub fn legacy_compatible(self) -> bool {
        !matches!(self, Self::Jab | Self::AirN | Self::AirF | Self::AirB | Self::AirU
            | Self::AirD | Self::Turn | Self::SpotDodge | Self::RollF | Self::RollB | Self::AirDodge
            | Self::DashAttack | Self::DashGrab | Self::PivotGrab | Self::AirLasso | Self::PlatformDrop | Self::Input | Self::FastFall)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_contains_each_action_once() {
        let groups: &[&[CancelTarget]] = &[&CancelTarget::GRABS, &CancelTarget::JABS,
            &CancelTarget::TILTS, &CancelTarget::SMASHES, &CancelTarget::AERIALS,
            &CancelTarget::SPECIALS, &CancelTarget::MOVEMENT, &CancelTarget::DEFENSE];
        let mut mask = 0u64;
        for target in groups.iter().flat_map(|group| group.iter()) {
            assert_eq!(mask & target.bit(), 0);
            mask |= target.bit();
            assert!(CancelTarget::PRIORITY.contains(target));
            let json = serde_json::to_string(target).unwrap();
            assert_eq!(serde_json::from_str::<CancelTarget>(&json).unwrap(), *target);
        }
        let mut priority = 0u64;
        for target in CancelTarget::PRIORITY {
            assert_eq!(priority & target.bit(), 0);
            priority |= target.bit();
        }
        assert_eq!(priority, mask);
    }

    #[test]
    fn contextual_masks_only_include_legal_concrete_actions() {
        for air in [false, true] {
            let mask = CancelTarget::Input.action_mask(air);
            for target in CancelTarget::PRIORITY {
                assert_eq!(mask & target.bit() != 0,
                    target.contextual() && target.supports_situation(air));
            }
            assert_eq!(mask & CancelTarget::Input.bit(), 0);
        }
    }

    #[test]
    fn contextual_platform_drop_precedes_crouch_and_stays_ground_only() {
        let ground = CancelTarget::Input.action_mask(false);
        let air = CancelTarget::Input.action_mask(true);
        assert_ne!(ground & CancelTarget::PlatformDrop.bit(), 0);
        assert_eq!(air & CancelTarget::PlatformDrop.bit(), 0);
        let priority = CancelTarget::PRIORITY;
        assert!(priority.iter().position(|t| *t == CancelTarget::PlatformDrop).unwrap()
            < priority.iter().position(|t| *t == CancelTarget::Crouch).unwrap());
        assert_eq!((ground | air) & (CancelTarget::AirLasso.bit() | CancelTarget::FastFall.bit()), 0);
    }

    #[test]
    fn ground_and_air_actions_do_not_cross_situations() {
        for target in CancelTarget::JABS.into_iter().chain([CancelTarget::Grab,
            CancelTarget::DashGrab, CancelTarget::PivotGrab, CancelTarget::PlatformDrop])
            .chain(CancelTarget::TILTS).chain(CancelTarget::SMASHES) {
            assert!(target.supports_situation(false));
            assert!(!target.supports_situation(true));
        }
        for target in CancelTarget::AERIALS.into_iter().chain([CancelTarget::AirDodge, CancelTarget::AirLasso, CancelTarget::FastFall]) {
            assert!(!target.supports_situation(false));
            assert!(target.supports_situation(true));
        }
        for target in CancelTarget::SPECIALS.into_iter().chain([CancelTarget::Jump]) {
            assert!(target.supports_situation(false));
            assert!(target.supports_situation(true));
        }
    }
}
