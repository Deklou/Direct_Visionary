//! Only compare declarations verified against the installed plugin. Folder
//! names and revision strings alone cannot establish what the game loaded.
use crate::mod_export::shared_scripts::ScriptGroup;
use serde_json::{json, Value};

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
        && package["id"].as_str().is_some_and(|id| {
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

fn groups(package: &Value) -> Option<Vec<ScriptGroup>> {
    let rows = package["script_groups"].as_array()?;
    if rows.is_empty() || rows.len() > 4096 { return None; }
    let mut groups = Vec::new();
    for row in rows {
        let group: ScriptGroup = serde_json::from_value(row.clone()).ok()?;
        if !group.valid() || groups.iter().any(|other| !group.compatible(other)) {
            return None;
        }
        groups.push(group);
    }
    Some(groups)
}

pub(super) fn check_scripts(folders: &[(String, Value)], notes: &mut Vec<String>) {
    let scripted: Vec<_> = folders.iter()
        .filter(|(_, p)| p["scripts"].as_str().is_some_and(|s| !s.is_empty()))
        .map(|(name, p)| (name, &p["id"], groups(p)))
        .collect();
    for (i, (name, id, first)) in scripted.iter().enumerate() {
        for (other, second_id, second) in &scripted[..i] {
            if id == second_id { continue; } // Reported as duplicate or disputed revision.
            let (Some(a), Some(b)) = (first, second) else {
                notes.push(format!("{other} / {name}: unknown ACMD scope. The shared engine suspends competing scripts. Re-export older mods."));
                continue;
            };
            for group in a {
                if let Some(clash) = b.iter().find(|g| !group.compatible(g)) {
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
