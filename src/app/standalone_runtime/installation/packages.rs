//! Only compare declarations verified against the installed plugin. Folder
//! names and revision strings alone cannot establish what the game loaded.
use crate::mod_export::shared_scripts::ScriptGroup;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn supported(package: &Value) -> bool {
    let rules = &package["rules"];
    let required = if rules.get("trait_rules").is_some() {
        json!(["runtime-v1", "traits-v1"])
    } else {
        json!(["runtime-v1"])
    };
    package["abi"] == 1
        && rules["format_version"] == 1
        && rules["game_version"] == "13.0.5"
        && package["requires"] == required
        && crate::mod_export::shared_scripts::valid_phase_declaration(package, rules)
        && package["id"].as_str().is_some_and(|id| {
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

fn groups(package: &Value) -> Result<Vec<ScriptGroup>, &'static str> {
    // Older v1 exports omit this field. An explicit empty list is invalid.
    let rows = match &package["script_groups"] {
        Value::Null => return Ok(Vec::new()),
        Value::Array(rows) if (1..=4096).contains(&rows.len()) => rows,
        _ => return Err("invalid script scope"),
    };
    let mut groups = Vec::new();
    for row in rows {
        let group: ScriptGroup = serde_json::from_value(row.clone()).map_err(|_| "invalid script group")?;
        if !group.valid() || groups.iter().any(|other| !group.compatible(other)) {
            return Err("invalid or overlapping script groups");
        }
        groups.push(group);
    }
    if let Some(map) = package.get("script_fighters") {
        let owners: BTreeMap<u64, (i32, String)> =
            serde_json::from_value(map.clone()).map_err(|_| "invalid script fighter map")?;
        if !owners.is_empty() && (groups.iter().any(|g| !owners.contains_key(&g.agent))
            || owners.iter().any(|(agent, (kind, name))| *kind < 0 || name.is_empty()
                || !groups.iter().any(|g| g.agent == *agent))) {
            return Err("incomplete script fighter map");
        }
    }
    Ok(groups)
}

pub(super) fn check_scripts(folders: &[(String, Value)], notes: &mut Vec<String>) {
    let scripted: Vec<_> = folders.iter()
        .filter(|(_, p)| p["scripts"].as_str().is_some_and(|s| !s.is_empty()))
        .filter_map(|(name, p)| match groups(p) {
            Ok(groups) => Some((name, &p["id"], groups)),
            Err(reason) => {
                notes.push(format!("{name}: {reason}. The shared engine rejects this mod. Re-export it."));
                None
            }
        })
        .collect();
    for (i, (name, id, first)) in scripted.iter().enumerate() {
        for (other, second_id, second) in &scripted[..i] {
            if id == second_id { continue; } // Reported as duplicate or disputed revision.
            if first.is_empty() || second.is_empty() {
                notes.push(format!("{other} / {name}: unknown ACMD scope. The shared engine suspends competing scripts. Re-export older mods."));
                continue;
            }
            for group in first {
                if let Some(clash) = second.iter().find(|g| !group.compatible(g)) {
                    notes.push(format!(
                        "{other} / {name}: ACMD conflict on agent {:#x}, costumes {:?} / {:?}. If both register, all compiled scripts of both mods are suspended, including unrelated scripts.",
                        group.agent, clash.slots, group.slots
                    ));
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(id: usize, slots: &[u8], script: u64) -> Value {
        json!({"abi":1,"id":format!("{id:032x}"),"requires":["runtime-v1"],
            "rules":{"format_version":1,"game_version":"13.0.5"},
            "scripts":"compiled","script_groups":[{"agent":91,"slots":slots,"scripts":[script]}]})
    }

    #[test]
    fn version_and_identity_must_match_the_runtime_contract() {
        let mut p = package(1, &[0], 10);
        assert!(supported(&p));
        p["rules"]["trait_rules"] = json!([]);
        assert!(!supported(&p));
        p["requires"] = json!(["runtime-v1","traits-v1"]);
        assert!(supported(&p));
        p["requires"] = json!(["runtime-v1","traits-v1","future"]);
        assert!(!supported(&p));
        for id in ["", "invalid", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"] {
            let mut p = package(1, &[0], 10);
            p["id"] = json!(id);
            assert!(!supported(&p));
        }
    }

    #[test]
    fn script_ownership_matches_the_runtime_in_both_orders() {
        let a = package(1, &[0,1], 10);
        let mut old = package(2, &[0], 20);
        old.as_object_mut().unwrap().remove("script_groups");
        for (b, conflict) in [
            (a.clone(), false), (package(2, &[0,1], 20), false),
            (package(2, &[2], 10), false), (package(2, &[0,1], 10), true),
            (package(2, &[1,2], 20), true), (old, true),
        ] {
            let mut folders = [("A".into(), a.clone()), ("B".into(), b)];
            for _ in 0..2 {
                let mut notes = Vec::new();
                check_scripts(&folders, &mut notes);
                assert_eq!(notes.len(), usize::from(conflict));
                folders.reverse();
            }
        }
    }
}
