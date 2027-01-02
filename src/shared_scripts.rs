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

// Older v1 engines may accept only ATTACK. The endpoint alone cannot tell.
pub const PHASE_ENGINE: &str = "Visionary shared planner v2 + attack-phases-v1 + attack-variants-v1";

pub fn phase_commands(rules: &serde_json::Value) -> Vec<&'static str> {
    let mut commands = std::collections::BTreeSet::new();
    for row in rules["hitbox_rules_scoped"].as_array().into_iter().flatten() {
        if row["func"] == "ATTACK_VARIANT" {
            commands.insert("ATTACK_VARIANT");
        }
        match row["inject"]["command"].as_str() {
            Some("ATTACK_NEW") => { commands.insert("ATTACK_NEW"); }
            Some("ATTACK_PHASE") => { commands.insert("ATTACK_PHASE"); }
            _ => continue,
        }
    }
    commands.into_iter().collect()
}

pub fn valid_phase_declaration(package: &serde_json::Value, rules: &serde_json::Value) -> bool {
    match package.get("required_phase_commands") {
        None => true, // Legacy manifests have no declaration.
        Some(declared) => *declared == serde_json::json!(phase_commands(rules)),
    }
}
