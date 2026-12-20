//! Host-testable startup planner. Only the owner holds parsed data.
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOTAL: usize = 8 * 1024 * 1024;
const HITS: &str = "hitbox_rules_scoped";
const CANCELS: &str = "cancel_rules_scoped";
const RECOVERY: &str = "recovery_rules_scoped";
const SPAWNS: &str = "spawn_rules_scoped";

#[derive(Default)]
pub struct Registry {
    sources: BTreeMap<String, Option<Value>>,
    hybrids: BTreeMap<String, String>,
    files: BTreeMap<String, Value>,
    bytes: usize,
    overflow: bool,
}

impl Registry {
    // The caller validates each complete snapshot with the runtime decoder first.
    pub fn insert(&mut self, package: Value, bytes: usize) -> Result<String, String> {
        let id = package["id"].as_str().ok_or("missing project ID")?;
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || package["abi"] != 1 || package["requires"] != json!(["runtime-v1"])
            || package["rules"]["format_version"] != 1 || package["rules"]["game_version"] != "13.0.5"
            || bytes == 0 || bytes > MAX_BYTES {
            return Err("unsupported project, protocol, game, schema, capability or size".into());
        }
        let rules = &package["rules"];
        let script = package["scripts"].as_str().unwrap_or("");
        if let Some(old) = self.sources.get_mut(id) {
            if old.as_ref() == Some(rules) && self.files.get(id) == Some(&package["files"])
                && self.hybrids.get(id).map_or("", String::as_str) == script {
                return Ok(format!("duplicate {id}"));
            }
            *old = None;
            return Ok(format!("conflicting revisions suspended {id}"));
        }
        if self.sources.len() >= 32 || self.bytes + bytes > MAX_TOTAL {
            self.overflow = true;
            return Err("registry capacity exceeded".into());
        }
        if !script.is_empty() { self.hybrids.insert(id.to_owned(), script.to_owned()); }
        self.files.insert(id.to_owned(), package["files"].clone());
        self.bytes += bytes;
        self.sources.insert(id.to_owned(), Some(rules.clone()));
        Ok(format!("registered {id}"))
    }

    pub fn overflowed(&self) -> bool { self.overflow }

    pub fn script_owner(&self) -> Option<&str> {
        // Even a disputed hybrid may already own Smashline registrations.
        // Never enable a second provider in this session.
        let mut ids = self.hybrids.keys();
        let id = ids.next()?;
        (ids.next().is_none() && self.sources[id].is_some()).then_some(id)
    }

    pub fn plan(&self) -> Result<(Value, Vec<String>), String> {
        if self.overflow { return Err("registry capacity exceeded".into()); }
        let mut notes = Vec::new();
        let mut paths = BTreeMap::new();
        for (id, files) in &self.files {
            for (path, hash) in files.as_object().into_iter().flatten() {
                let (first, original) = paths.entry(path).or_insert((id, hash));
                if *original != hash {
                    notes.push(format!("ARCropolis conflict {path} mods={first}/{id}, files unchanged"));
                }
            }
        }
        let script_owner = self.script_owner();
        let active: Vec<_> = self.sources.iter().filter_map(|(id, v)| {
            if self.hybrids.contains_key(id) && Some(id.as_str()) != script_owner {
                notes.push(format!("competing script package suspended {id}"));
                return None;
            }
            Some((id, v.as_ref()?))
        }).collect();
        let Some((_, first)) = active.first() else { return Err("no active project".into()) };
        if active.len() == 1 { return Ok(((*first).clone(), notes)); }

        let mut out = json!({"format_version":1,"game_version":"13.0.5"});
        for family in [HITS, CANCELS, RECOVERY, SPAWNS] {
            let mut groups = BTreeMap::<String, BTreeMap<&str, Vec<&Value>>>::new();
            for &(id, rules) in &active {
                for row in rules[family].as_array().into_iter().flatten() {
                    let key = scope(family, row);
                    groups.entry(key).or_default().entry(id).or_default().push(row);
                }
            }
            let mut rows = Vec::new();
            for (key, sources) in groups {
                let first = sources.values().next().unwrap();
                if sources.len() == 1 {
                    rows.extend(first.iter().copied().cloned());
                    continue;
                }
                let context = format!("{family} {key} {:?}", sources.keys().collect::<Vec<_>>());
                if family == HITS && sources.values().flatten().all(|r| simple(r)) {
                    attacks(&sources, &context, &mut rows, &mut notes)?;
                    continue;
                }
                // Do not reorder or splice dependent events inside an author's sequence.
                for (id, group) in &sources {
                    let mut suspended = false;
                    for row in group {
                        let slots = row["costume_slots"].as_array().ok_or("missing slots")?;
                        let mut copy = (*row).clone();
                        let keep: Vec<_> = slots.iter().filter(|slot| {
                            let overlap = sources.iter().any(|(other, other_rows)| {
                                other != id && other_rows.iter().any(|r|
                                    r["costume_slots"].as_array().is_some_and(|s| s.contains(slot)))
                            });
                            if !overlap { return true; }
                            suspended = true;
                            // Only a standalone horizontal impulse can survive a vertical stall conflict.
                            family == HITS && horizontal(row) && sources.iter().all(|(other, rs)|
                                other == id || rs.iter().all(|r| vertical_stall(r)))
                        }).cloned().collect();
                        if !keep.is_empty() {
                            copy["costume_slots"] = Value::Array(keep);
                            rows.push(copy);
                        }
                    }
                    if suspended { notes.push(format!("overlapping sequence suspended {context} source={id}")); }
                }
            }
            if (family == CANCELS && rows.len() > 512) || (family == SPAWNS && rows.len() > 4096) {
                return Err(format!("combined limit exceeded: {family}"));
            }
            out[family] = Value::Array(rows);
        }
        let mechanics: Vec<_> = active.iter().map(|(_, r)| &r["mechanics"]).filter(|m| !m.is_null()).collect();
        if let Some(base) = mechanics.first() {
            if mechanics.iter().all(|m| m["global"] == base["global"] && m["ledge_hogging"] == base["ledge_hogging"]) {
                let mut merged = (*base).clone();
                let mut blocked = BTreeSet::new();
                for m in mechanics {
                    for (kind, settings) in m["fighters"].as_object().into_iter().flatten() {
                        if blocked.contains(kind) { continue; }
                        if !merged["fighters"][kind].is_null() && merged["fighters"][kind] != *settings {
                            merged["fighters"].as_object_mut().unwrap().remove(kind);
                            blocked.insert(kind);
                            notes.push(format!("mechanics override suspended fighter={kind}"));
                        } else { merged["fighters"][kind] = settings.clone(); }
                    }
                }
                out["mechanics"] = merged;
            } else { notes.push("incompatible global mechanics suspended".into()); }
        }
        Ok((out, notes))
    }
}

fn category(row: &Value) -> u64 { row["category"].as_u64().unwrap_or(0) }

fn scope(family: &str, r: &Value) -> String {
    let kind = &r["fighter_kind"];
    let motion = &r["motion"];
    match family {
        CANCELS => format!("{}:{motion}", r["fighter"]),
        RECOVERY => format!("{kind}:{}", r["status"]),
        SPAWNS => format!("{kind}:{motion}:{}", r["eff_hash"]),
        _ => {
            let group = match category(r) {
                37 => 0, // lifetime and clear must stay with their ATTACK
                13..=16 | 19..=28 | 46 => 45,
                9 | 30 | 31 => 29,
                38..=40 => 38,
                n => n,
            };
            format!("{kind}:{motion}:{group}")
        }
    }
}

fn horizontal(r: &Value) -> bool {
    let args = &r["inject"]["args"];
    category(r) == 45 && r["inject"]["command"] == "MOVEMENT_TRIAL_V3"
        && args[0]["v"] == 0 && args[2]["v"].as_f64() == Some(0.0)
        && args[4]["v"] == 0 && args[5]["v"] == 0
}

fn vertical_stall(r: &Value) -> bool {
    let args = &r["inject"]["args"];
    category(r) == 45 && args[4]["v"].as_u64().is_some_and(|n| n > 0)
        && args[1]["v"].as_f64() == Some(0.0) && args[10]["v"].as_f64().unwrap_or(-1.0) == -1.0
}

fn simple(r: &Value) -> bool {
    category(r) == 0 && r["inject"].is_null() && r["suppress"] != true
        && r["overrides"].is_object() && r["hitbox_id"].is_u64()
}

fn attacks(sources: &BTreeMap<&str, Vec<&Value>>, context: &str,
           output: &mut Vec<Value>, notes: &mut Vec<String>) -> Result<(), String> {
    let mut sites = BTreeMap::<(u64, u64), BTreeMap<&str, Vec<&Value>>>::new();
    let mut expanded = 0;
    for (&id, rows) in sources {
        for &r in rows {
            for slot in r["costume_slots"].as_array().ok_or("missing slots")? {
                expanded += 1;
                if expanded > 16384 { return Err("too many ATTACK sites".into()); }
                sites.entry((r["hitbox_id"].as_u64().unwrap(), slot.as_u64().ok_or("slot")?))
                    .or_default().entry(id).or_default().push(r);
            }
        }
    }
    for ((id, slot), by_source) in sites {
        let rows = by_source.values().next().unwrap();
        if by_source.len() == 1 {
            for &r in rows {
                let mut copy = r.clone();
                copy["costume_slots"] = json!([slot]);
                output.push(copy);
            }
            continue;
        }
        let windows: Vec<_> = by_source.values().flatten().copied().collect();
        let disjoint = windows.iter().enumerate().all(|(i, a)| windows[..i].iter().all(|b| {
            let before = |x: &Value, y: &Value| {
                x["frame_end"].as_f64().zip(y["frame_start"].as_f64())
                    .is_some_and(|(end, start)| (end as f32) < start as f32)
            };
            let sa = &a["overrides"]["source_attack"];
            let sb = &b["overrides"]["source_attack"];
            (sa.is_null() || sb.is_null() || sa != sb) && (before(a, b) || before(b, a))
        }));
        if disjoint {
            for r in windows {
                let mut copy = r.clone();
                copy["costume_slots"] = json!([slot]);
                output.push(copy);
            }
            continue;
        }
        let mut result = rows[0].clone();
        result["costume_slots"] = json!([slot]);
        let selector = |r: &Value| json!([r["func"], r["frame_start"], r["frame_end"], r["overrides"]["source_attack"]]);
        if by_source.values().any(|rs| rs.len() != 1 || selector(rs[0]) != selector(&result)) {
            notes.push(format!("ambiguous ATTACK suspended {context} id={id} slot={slot}"));
            continue;
        }
        let mut fields = BTreeMap::<String, Option<Value>>::new();
        for row in by_source.values().flatten() {
            for (field, value) in row["overrides"].as_object().unwrap() {
                let entry = fields.entry(field.clone()).or_insert_with(|| Some(value.clone()));
                if entry.as_ref() != Some(value) {
                    if let Some(old) = entry.take() {
                        notes.push(format!("native {context} id={id} slot={slot} field={field} values={old}/{value}"));
                    }
                }
            }
        }
        let mut overrides = json!({});
        for (field, value) in fields {
            if let Some(v) = value { overrides[&field] = v; }

        }
        if overrides.as_object().unwrap().keys().any(|k| k != "source_attack") {
            result["overrides"] = overrides;
            output.push(result);
        }
    }
    Ok(())
}
