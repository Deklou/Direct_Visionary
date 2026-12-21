//! Smashline keys its ACMD table by agent Hash40 and the exact costume vector.
//! Each script hash includes its category prefix (game_, effect_, etc.).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptGroup {
    pub agent: u64,
    pub slots: Vec<u8>,
    pub scripts: Vec<u64>,
}

impl ScriptGroup {
    pub fn valid(&self) -> bool {
        let hash = |n: u64| (1..=0xff_ffff_ffff).contains(&n);
        hash(self.agent)
            && !self.slots.is_empty()
            && self.slots.windows(2).all(|p| p[0] < p[1])
            && !self.scripts.is_empty()
            && self.scripts.iter().copied().all(hash)
            && self.scripts.windows(2).all(|p| p[0] < p[1])
    }

    pub fn compatible(&self, other: &Self) -> bool {
        if self.agent != other.agent {
            return true;
        }
        // A partial overlap would select the first registered costume group.
        if self.slots != other.slots {
            return self.slots.iter().all(|slot| other.slots.binary_search(slot).is_err());
        }
        self.scripts.iter().all(|name| other.scripts.binary_search(name).is_err())
    }
}
