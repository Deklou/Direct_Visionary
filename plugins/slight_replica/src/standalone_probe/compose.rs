//! Host-testable startup planner. Only the owner holds parsed data.
#[path = "../../../../src/shared_scripts.rs"]
mod shared_scripts;
#[path = "../../../../src/rule_identity.rs"]
mod rule_identity;
use rule_identity::{attack_site, order_hits};
#[path = "../../../../src/mod_priorities.rs"]
pub mod priorities;
#[path = "decisions.rs"]
mod decisions;
use decisions::Decisions;
use conflicts::Reason;
#[path = "conflicts.rs"]
mod conflicts;
#[path = "sites.rs"]
mod sites;
use shared_scripts::ScriptGroup;
#[cfg(not(test))]
pub(super) use shared_scripts::PHASE_ENGINE;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(not(test))]
pub(super) use crate::slight::wavedash_edge::config;
#[cfg(test)]
#[path = "../slight/wavedash_config.rs"]
pub(super) mod config;

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOTAL: usize = 8 * 1024 * 1024;
const HITS: &str = "hitbox_rules_scoped";
const CANCELS: &str = "cancel_rules_scoped";
const RECOVERY: &str = "recovery_rules_scoped";
const SPAWNS: &str = "spawn_rules_scoped";

#[derive(Clone, Default)]
pub struct Registry {
    sources: BTreeMap<String, Option<Value>>,
    hybrids: BTreeMap<String, (String, Vec<ScriptGroup>)>,
    owners: BTreeMap<String, BTreeMap<u64, (i32, String)>>,
    files: BTreeMap<String, Value>,
    bytes: usize,
    overflow: bool,
    pub priorities: priorities::Priorities,
}

impl Registry {
    // The caller validates each complete snapshot with the runtime decoder first.
    pub fn insert(&mut self, mut package: Value, bytes: usize) -> Result<String, String> {
        let mut rules = package.get_mut("rules").ok_or("missing rules")?.take();
        let id = package["id"].as_str().ok_or("missing project ID")?;
        let required = if rules.get("trait_rules").is_some() {
            json!(["runtime-v1", "traits-v1"])
        } else {
            json!(["runtime-v1"])
        };
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || package["abi"] != 1 || package["requires"] != required
            || rules["format_version"] != 1 || rules["game_version"] != "13.0.5"
            || bytes == 0 || bytes > MAX_BYTES {
            return Err("unsupported project, protocol, game, schema, capability or size".into());
        }
        trait_fields(&rules)?;
        check_limits(&rules, "project")?;
        if !shared_scripts::valid_phase_declaration(&package, &rules) {
            return Err("inconsistent attack phase requirements".into());
        }
        let script = package["scripts"].as_str().unwrap_or("");
        let hybrid = if script.is_empty() { None } else {
            // Previous v1 packages did not describe their agents. Treat them as
            // overlapping every other provider, including a disputed revision.
            let groups = match &package["script_groups"] {
                Value::Null => Vec::new(),
                Value::Array(values) if !values.is_empty() && values.len() <= 4096 => {
                    let mut groups = Vec::new();
                    for value in values {
                        let group: ScriptGroup = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                        if !group.valid() || groups.iter().any(|other| !group.compatible(other)) {
                            return Err("invalid or overlapping script groups".into());
                        }
                        groups.push(group);
                    }
                    groups
                }
                _ => return Err("invalid script scope".into()),
            };
            Some((script.to_owned(), groups))
        };
        let owners = match (&hybrid, package.get("script_fighters")) {
            (Some((_,groups)), Some(map)) if !groups.is_empty() => {
                let owners: BTreeMap<u64,(i32,String)> = serde_json::from_value(map.clone())
                    .map_err(|_| "invalid script fighter map")?;
                if !owners.is_empty() && (!groups.iter().all(|g| owners.contains_key(&g.agent))
                    || owners.iter().any(|(agent,(kind,name))| *kind < 0 || name.is_empty()
                        || !groups.iter().any(|g| g.agent == *agent))) {
                    return Err("incomplete script fighter map".into());
                }
                (!owners.is_empty()).then_some(owners)
            }
            _ => None,
        };
        if let Some(old) = self.sources.get_mut(id) {
            if let Some(previous) = old.as_mut().filter(|v| **v != rules) {
                // Only compare revisions after normalizing independent groups.
                // Keep the accepted form deterministic in either load order.
                normalize_revision(previous);
                normalize_revision(&mut rules);
            }
            if old.as_ref() == Some(&rules) && self.files.get(id) == Some(&package["files"])
                && self.hybrids.get(id) == hybrid.as_ref() && self.owners.get(id) == owners.as_ref() {
                return Ok(format!("duplicate {id}"));
            }
            // A disputed revision may already have registered its Smashline
            // callbacks. Reserve every affected costume regardless of load order.
            if let Some((hash, groups)) = hybrid {
                self.hybrids.entry(id.to_owned()).and_modify(|(_, known)| {
                    if known.is_empty() || groups.is_empty() {
                        known.clear();
                    } else {
                        known.extend(groups.iter().cloned());
                        if known.len() > 4096 { known.clear(); }
                    }
                }).or_insert((hash, groups));
            }
            *old = None;
            return Ok(format!("conflicting revisions suspended {id}"));
        }
        if self.sources.len() >= 32 || self.bytes + bytes > MAX_TOTAL {
            self.overflow = true;
            return Err("registry capacity exceeded".into());
        }
        if let Some(map) = owners { self.owners.insert(id.to_owned(),map); }
        if let Some(spec) = hybrid { self.hybrids.insert(id.to_owned(), spec); }
        self.files.insert(id.to_owned(), package["files"].clone());
        self.bytes += bytes;
        self.sources.insert(id.to_owned(), Some(rules));
        Ok(format!("registered {id}"))
    }

    pub fn overflowed(&self) -> bool { self.overflow }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.sources.keys().map(String::as_str)
    }

    pub fn status(&self, id: &str) -> &'static str {
        if !matches!(self.sources.get(id), Some(Some(_))) { "revision suspended" }
        else if self.hybrids.contains_key(id) && !self.scripts_enabled(id) {
            if self.owners.contains_key(id) { "scripts suspended · other fighters only" }
            else { "script conflict · suspended" }
        }
        else { "included in base" }
    }

    pub fn scripts_enabled(&self, id: &str) -> bool {
        let Some((_, groups)) = self.hybrids.get(id) else { return false };
        self.sources[id].is_some() && self.hybrids.iter().all(|(other, (_, occupied))| {
            other == id || (!groups.is_empty() && !occupied.is_empty()
                && groups.iter().all(|a| occupied.iter().all(|b| a.compatible(b))))
        })
    }

    // A module has one enable callback. Do not call every disabled group a clash.
    fn script_report(&self, id: &str, groups: &[ScriptGroup]) -> String {
        let others = self.hybrids.iter().filter(|(other, _)| other.as_str() != id)
            .map(|(_, (_, groups))| groups);
        if groups.is_empty() || others.clone().any(|g| g.is_empty()) {
            return "unknown ACMD scope".into();
        }
        let mut clashes = Vec::new();
        let mut collateral = Vec::new();
        // Bound diagnostic work even for large or disputed script manifests.
        let mut budget = 32_768;
        'groups: for group in groups {
            let mut conflict = false;
            for other in others.clone().flatten() {
                if budget == 0 { break 'groups; }
                budget -= 1;
                if !group.compatible(other) {
                    conflict = true;
                    break;
                }
            }
            let names = if conflict { &mut clashes } else { &mut collateral };
            if names.len() < 3 {
                let name = self.owners.get(id).and_then(|map| map.get(&group.agent))
                    .map(|(_, name)| name.chars().filter(|c| !c.is_control() && *c != '<').take(32).collect::<String>())
                    .unwrap_or_else(|| format!("{:#x}", group.agent));
                let slots = &group.slots[..group.slots.len().min(8)];
                let suffix = if group.slots.len() > slots.len() { "..." } else { "" };
                names.push(format!("{name} {slots:?}{suffix}"));
            }
            if clashes.len() == 3 && collateral.len() == 3 { break; }
        }
        let mut detail = if clashes.is_empty() { "clash outside displayed groups".into() }
            else { format!("clash: {}", clashes.join(", ")) };
        if !collateral.is_empty() {
            detail.push_str(&format!("; precaution: {}", collateral.join(", ")));
        }
        if groups.len() > clashes.len() + collateral.len() {
            detail.push_str("; more groups omitted");
        }
        detail
    }

    pub fn plan(&self) -> Result<(Value, Vec<String>), String> {
        self.plan_report().map(|(rules, notes, _)| (rules,notes))
    }

    pub fn plan_report(&self) -> Result<(Value, Vec<String>, Vec<priorities::Choice>), String> {
        if self.overflow { return Err("registry capacity exceeded".into()); }
        let mut decisions = Decisions::new(&self.priorities);
        let mut notes = Vec::new();
        let mut paths = BTreeMap::new();
        for (id, files) in &self.files {
            for (path, hash) in files.as_object().into_iter().flatten() {
                // Each ARCropolis folder owns its root config. Keep its digest for revisions.
                if path == "config.json" { continue; }
                let (first, original) = paths.entry(path).or_insert((id, hash));
                if *original != hash {
                    notes.push(format!("ARCropolis conflict {path} mods={first}/{id}, files unchanged"));
                }
            }
        }
        // A module has a single enable callback. If it loses a script, keep
        // only rules proven independent of every compiled agent in the module.
        let mut partial = BTreeMap::new();
        for (id, (_, groups)) in &self.hybrids {
            if self.scripts_enabled(id) || self.sources[id].is_none() { continue; }
            let scope = self.script_report(id, groups);
            let Some(owners) = self.owners.get(id) else {
                notes.push(format!("ACMD conflict {id} ({scope}): entire mod suspended (unknown dependencies)"));
                continue;
            };
            let mut rules = self.sources[id].as_ref().unwrap().clone();
            for family in FAMILIES.into_iter().chain(["trait_rules"]) {
                if let Some(rows) = rules.get_mut(family).and_then(Value::as_array_mut) {
                    rows.retain(|row| match family {
                        CANCELS | "trait_rules" => row["fighter"].as_str().is_some_and(|s|
                            owners.values().all(|(_,name)| !name.eq_ignore_ascii_case(s))),
                        _ => row["fighter_kind"].as_i64().is_some_and(|k|
                            owners.values().all(|(kind,_)| i64::from(*kind) != k)),
                    });
                }
            }
            rules.as_object_mut().unwrap().remove("mechanics");
            notes.push(format!("ACMD conflict {id} ({scope}): all scripts, mechanics and scripted fighters suspended. Separate their script groups or costumes."));
            partial.insert(id,rules);
        }
        let active: Vec<_> = self.sources.iter().filter_map(|(id, v)| {
            if self.hybrids.contains_key(id) && !self.scripts_enabled(id) {
                return partial.get(id).map(|rules| (id,rules));
            }
            Some((id, v.as_ref()?))
        }).collect();
        let Some((_, first)) = active.first() else { return Err("no active project".into()) };
        if active.len() == 1 { return Ok(((*first).clone(), notes, Vec::new())); }

        let mut out = json!({"format_version":1,"game_version":"13.0.5"});
        let mut traits = BTreeMap::new();
        for &(id, rules) in &active {
            for (key, value) in trait_fields(rules)? {
                traits.entry(key).or_insert_with(BTreeMap::new).insert(id.as_str(),value);
            }
        }
        write_traits(&mut out, traits.into_iter().filter_map(|(key, values)| {
            decisions.field(json!(["trait", key]), format!("Traits {}.{}", key.0, key.1),
                values.iter().map(|(&id,v)| (id,v)).collect()).map(|v| (key,v))
        }));
        let blocked = conflicts::standalone(&active, &mut notes)?;
        let mut budget = 1_000_000usize;
        for family in [HITS, CANCELS, RECOVERY, SPAWNS] {
            let mut groups = BTreeMap::<String, BTreeMap<&str, Vec<&Value>>>::new();
            let sources = active.iter().map(|&(id, rules)| {
                let rows = rules[family].as_array().map_or(&[] as &[Value], Vec::as_slice);
                let rows = if family == HITS { blocked.filter(rows)? } else { std::borrow::Cow::Borrowed(rows) };
                Ok::<_,String>((id, rows))
            }).collect::<Result<Vec<_>,_>>()?;
            for (id, source) in &sources {
                for row in source.iter() {
                    let key = scope(family, row);
                    groups.entry(key).or_default().entry(id).or_default().push(row);
                }
            }
            let mut rows = Vec::new();
            for (key, mut sources) in groups {
                let first = sources.values().next().unwrap();
                if sources.len() == 1 {
                    rows.extend(first.iter().copied().cloned());
                    continue;
                }
                let count = sources.values().map(Vec::len).sum::<usize>();
                let slots = sources.values().flatten().map(|r| r["costume_slots"].as_array().map_or(0,Vec::len)).sum::<usize>();
                budget = budget.checked_sub(count.saturating_mul(slots))
                    .ok_or_else(|| format!("overlap limit exceeded: {family} {key}"))?;
                let context = format!("{family} {key} {:?}", sources.keys().collect::<Vec<_>>());
                // A native duration can accompany a property edit. Never split a
                // spawn or a suppression from its clear and combat modifiers.
                if family == HITS && sources.values().flatten().all(|r| simple(r) || category(r) == 37) {
                    attacks(&sources, &context, &mut rows, &mut decisions)?;
                    sources.retain(|_, group| {
                        group.retain(|r| category(r) == 37);
                        !group.is_empty()
                    });
                }
                if family == CANCELS || family == RECOVERY || family == SPAWNS
                    || (family == HITS && sources.values().flatten().all(|r|
                        matches!(category(r), 1 | 4 | 5 | 7 | 12 | 43 | 44) && r["inject"].is_null()
                        && r["func"] != "ATTACK_INJECTED"))
                {
                    merge_settings(family, &sources, &context, &mut rows, &mut notes)?;
                    continue;
                }
                let linked = sites::linked_slots(family, sources.values().enumerate()
                    .flat_map(|(i, rows)| rows.iter().map(move |&row| (i, row))))?;
                let linked = linked.get(&key);
                let selected = if family == HITS { decisions.stalls(&key,&sources)? } else { None };
                // Do not reorder or splice dependent events inside an author's sequence.
                for (id, group) in &sources {
                    let mut suspended = BTreeSet::new();
                    for row in group {
                        let slots = row["costume_slots"].as_array().ok_or("missing slots")?;
                        let mut copy = (*row).clone();
                        let mut occupied = [false; 256];
                        for (other, rules) in &sources {
                            if other == id { continue; }
                            for r in rules {
                                let separate = independent(family, row, r);
                                if separate && linked.is_none() { continue; }
                                if vertical_stall(row) && vertical_stall(r)
                                    && selected.as_ref().is_some_and(|(winner,_)| winner == *id) { continue; }
                                for slot in r["costume_slots"].as_array().ok_or("missing slots")? {
                                    let slot = slot.as_u64().filter(|n| *n <= 255).ok_or("slot")?;
                                    if !separate || linked.is_some_and(|s| s.contains(&slot)) {
                                        occupied[slot as usize] = true;
                                    }
                                }
                            }
                        }
                        let keep: Vec<_> = slots.iter().filter(|slot|
                            !slot.as_u64().is_some_and(|n| n <= 255 && occupied[n as usize])
                        ).cloned().collect();
                        suspended.extend(slots.iter().filter(|s| !keep.contains(s)).filter_map(Value::as_u64)
                            .filter(|s| !vertical_stall(row) || !selected.as_ref().is_some_and(|(_,set)| set.contains(s))));
                        if !keep.is_empty() {
                            copy["costume_slots"] = Value::Array(keep);
                            rows.push(copy);
                        }
                    }
                    if !suspended.is_empty() {
                        notes.push(format!("overlapping sequence suspended {context} source={id} slots={suspended:?}"));
                    }
                }
            }
            if family == HITS { align_movement_slots(&mut rows)?; }
            if rows.len() > limit(family) { return Err(format!("combined limit exceeded: {family}")); }
            out[family] = Value::Array(rows);
        }
        let mut merged = json!(config::Snapshot::default());
        let defaults = merged["global"].clone();
        let mut blocked = BTreeSet::new();
        let mut disputed = BTreeSet::new();
        for (_, rules) in active {
            let m = &rules["mechanics"];
            if m["ledge_hogging"] == true { merged["ledge_hogging"] = json!(true); }
            // V24 stores all global defaults, even for an unrelated fighter override.
            for (field, value) in m["global"].as_object().into_iter().flatten() {
                if disputed.contains(field) || value == &defaults[field] { continue; }
                let current = &mut merged["global"][field];
                if *current == defaults[field] || current == value {
                    *current = value.clone();
                } else {
                    notes.push(format!("global {field} suspended: {current} vs {value}"));
                    *current = defaults[field].clone();
                    disputed.insert(field.clone());
                }
            }
            // A fighter override is a complete profile, including explicit defaults.
            for (kind, settings) in m["fighters"].as_object().into_iter().flatten() {
                if blocked.contains(kind) { continue; }
                if !merged["fighters"][kind].is_null() && merged["fighters"][kind] != *settings {
                    merged["fighters"].as_object_mut().unwrap().remove(kind);
                    blocked.insert(kind.clone());
                    notes.push(format!("mechanics override suspended fighter={kind}"));
                } else { merged["fighters"][kind] = settings.clone(); }
            }
        }
        let settings: config::Snapshot = serde_json::from_value(merged.clone()).map_err(|e| e.to_string())?;
        if settings.active() || settings.ledge_hogging { out["mechanics"] = merged; }
        check_limits(&out, "combined")?;
        notes.extend(decisions.notes);
        Ok((out, notes, decisions.choices))
    }
}

type TraitFields = BTreeMap<(String, String), Value>;

fn trait_fields(rules: &Value) -> Result<TraitFields, String> {
    let mut result = BTreeMap::new();
    let Some(rows) = rules.get("trait_rules") else { return Ok(result) };
    let mut fighters = BTreeSet::new();
    for row in rows.as_array().ok_or("invalid trait list")? {
        let fighter = row["fighter"].as_str().ok_or("missing trait fighter")?;
        let fields = row["fields"].as_object().ok_or("missing trait fields")?;
        if fighter.is_empty() || fighter.len() > 40 || !fighters.insert(fighter)
            || fighters.len() > 94 || fields.is_empty() || fields.len() > 369 {
            return Err(format!("invalid or duplicate trait row: {fighter}"));
        }
        for (field, value) in fields {
            result.insert((fighter.to_owned(), field.clone()), value.clone());
        }
    }
    Ok(result)
}

fn write_traits(out: &mut Value, fields: impl IntoIterator<Item = ((String, String), Value)>) {
    let mut rows = BTreeMap::<String, BTreeMap<String, Value>>::new();
    for ((fighter, field), value) in fields {
        rows.entry(fighter).or_default().insert(field, value);
    }
    if !rows.is_empty() {
        out["trait_rules"] = Value::Array(rows.into_iter().map(|(fighter, fields)|
            json!({"fighter":fighter,"fields":fields})).collect());
    }
}

fn category(row: &Value) -> u64 { row["category"].as_u64().unwrap_or(0) }

// The injected ATTACK carries its ID in the first Lua argument. Its clear,
// lifetime and combat modifiers must follow it on exactly the same costumes.
fn attack_id(r: &Value) -> Option<u64> {
    match category(r) {
        0 if !r["inject"].is_null() => r["inject"]["args"][0]["v"].as_u64(),
        0 | 37 => r["hitbox_id"].as_u64(),
        43 | 44 if r["func"] == "ATTACK_INJECTED" => r["hitbox_id"].as_u64(),
        _ => None,
    }
}

fn scope(family: &str, r: &Value) -> String {
    let kind = &r["fighter_kind"];
    let motion = &r["motion"];
    match family {
        CANCELS => format!("{}:{motion}", r["fighter"]),
        RECOVERY if r["trigger"] == "reuse_on_air" => format!("{kind}:reuse:{}", r["reuse"]),
        RECOVERY => kind.to_string(),
        SPAWNS => format!("{kind}:{motion}:{}", r["eff_hash"]),
        _ => {
            if let Some(id) = attack_id(r) {
                return format!("{kind}:{motion}:attack:{id}");
            }
            // Native specialized collisions and combat modifiers have their
            // own ID space. Do not mask sibling IDs on the same move.
            if matches!(category(r), 1 | 4 | 5 | 7 | 12 | 43 | 44) && r["hitbox_id"].is_u64() {
                return format!("{kind}:{motion}:{}:{}", category(r), r["hitbox_id"]);
            }
            let group = match category(r) {
                6 => 41, // native setoff and Shieldstun write the same property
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
    // Add, SetGravityY, None and AddGravityY can leave horizontal speed alone.
    // Clear and MultiplyEnergies also write X, even with an X argument of zero.
    category(r) == 45 && matches!(args[0]["v"].as_u64(), Some(0 | 4 | 8 | 10))
        && args[4]["v"].as_u64().is_some_and(|n| n > 0)
        && args[1]["v"].as_f64() == Some(0.0) && args[10]["v"].as_f64().unwrap_or(-1.0) == -1.0
}

fn simple(r: &Value) -> bool {
    category(r) == 0 && r["inject"].is_null() && r["suppress"] != true
        && r["overrides"].is_object() && r["hitbox_id"].is_u64()
}

// Match the scalar fields decoded as f32 by HitboxRule. In particular,
// hashes, angles, flags, unknown fields and explicit nulls stay exact.
fn attack_float(field: &str, value: &Value) -> Option<f32> {
    if !matches!(field, "damage" | "size" | "hitlag" | "sdi" | "hitbox_attr"
        | "x" | "y" | "z" | "x2" | "y2" | "z2") { return None; }
    let n = value.as_f64()? as f32;
    n.is_finite().then_some(n)
}

fn same_field(field: &str, a: &Value, b: &Value) -> bool {
    if field == "source_attack" {
        let floats = |v: &Value| serde_json::from_value::<[f32; 5]>(v.clone()).ok();
        return a == b || floats(a).zip(floats(b)).is_some_and(|(x, y)| x == y);
    }
    a == b || attack_float(field, a).zip(attack_float(field, b))
        .is_some_and(|(x, y)| x.to_bits() == y.to_bits())
}

fn normalize_revision(rules: &mut Value) {
    let Some(rows) = rules.get_mut(HITS).and_then(Value::as_array_mut) else { return };
    order_hits(rows);
    for row in rows.iter_mut().filter(|row| simple(row)) {
        for (field, value) in row["overrides"].as_object_mut().unwrap() {
            if let Some(n) = attack_float(field, value) { *value = json!(n); }
        }
    }
}

// These families describe settings, not repeated events. Compare the
// actual owners of each operation before dropping duplicates. A shared
// permission must not conflict with its siblings in the same project.
fn merge_settings(family: &str, sources: &BTreeMap<&str, Vec<&Value>>, context: &str,
                  output: &mut Vec<Value>, notes: &mut Vec<String>) -> Result<(), String> {
    let mut by_slot = BTreeMap::<u64, BTreeMap<String, BTreeSet<&str>>>::new();
    let mut unique = BTreeMap::new();
    let mut expanded = 0;
    for (&owner, group) in sources {
        for &row in group {
            let mut value = row.clone();
            value.as_object_mut().ok_or("invalid setting")?.remove("costume_slots");
            let key = value.to_string();
            unique.insert(key.clone(),value);
            for slot in slots(row)? {
                expanded += 1;
                if expanded > 16384 { return Err(format!("too many settings in {context}")); }
                by_slot.entry(slot.as_u64().unwrap()).or_default()
                    .entry(key.clone()).or_default().insert(owner);
            }
        }
    }
    let mut kept = BTreeMap::<&str, Vec<u64>>::new();
    let mut rejected = BTreeMap::<&str, Vec<u64>>::new();
    for (&slot, operations) in &by_slot {
        for (key, authors) in operations {
            if operations.iter().any(|(other, owners)| authors.is_disjoint(owners)
                && !independent(family, &unique[key], &unique[other])) {
                for owner in authors { rejected.entry(owner).or_default().push(slot); }
            } else {
                kept.entry(key).or_default().push(slot);
            }
        }
    }
    for (key, slots) in kept {
        let mut row = unique.remove(key).unwrap();
        row["costume_slots"] = json!(slots);
        output.push(row);
    }
    for (owner, slots) in rejected {
        notes.push(format!("overlapping settings suspended {context} source={owner} slots={slots:?}"));
    }
    Ok(())
}

fn attacks(sources: &BTreeMap<&str, Vec<&Value>>, context: &str,
           output: &mut Vec<Value>, decisions: &mut Decisions<'_>) -> Result<(), String> {
    let mut sites = BTreeMap::<(u64, u64), BTreeMap<&str, Vec<&Value>>>::new();
    let mut expanded = 0;
    for (&id, rows) in sources {
        for &r in rows {
            if !simple(r) { continue; }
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
        let windows: Vec<_> = by_source.iter().flat_map(|(&owner, rows)|
            rows.iter().map(move |&row| (owner, row))).collect();
        let mut handled = BTreeSet::new();
        for (i, &(owner, row)) in windows.iter().enumerate() {
            if !handled.insert(i) { continue; }
            let mut matching = Vec::new();
            let mut ambiguous = false;
            for (j, &(other, candidate)) in windows.iter().enumerate() {
                if attack_site(row) == attack_site(candidate) {
                    handled.insert(j);
                    matching.push((other, candidate));
                } else if other != owner && !distinct_windows(row,candidate) {
                    ambiguous = true;
                }
            }
            if ambiguous {
                decisions.notes.push(format!("ambiguous ATTACK suspended {context} id={id} slot={slot} frame={}", row["frame_start"]));
                continue;
            }
            let mut result = row.clone();
            result["costume_slots"] = json!([slot]);
            let mut fields = BTreeMap::new();
            for (source, candidate) in matching {
                for (field, value) in candidate["overrides"].as_object().unwrap() {
                    fields.entry(field).or_insert_with(BTreeMap::new).insert(source,value);
                }
            }
            let mut overrides = json!({});
            for (field, values) in fields {
                let first = *values.values().next().unwrap();
                let value = if values.values().all(|v| same_field(field, first, v)) {
                    Some(first.clone())
                } else {
                    let key = scope(HITS,row);
                    let site = json!([key, slot, row["func"], row["frame_start"], row["frame_end"],
                        row["overrides"]["source_attack"], field]);
                    let target = format!("{key} · ID {id} · c{slot:02} · {} · {field}", row["frame_start"]);
                    decisions.field(site,target,values)
                };
                if let Some(value) = value { overrides[field.as_str()] = value; }
            }
            if overrides.as_object().unwrap().keys().any(|k| k != "source_attack") {
                result["overrides"] = overrides;
                output.push(result);
            }
        }
    }
    Ok(())
}

// Live is always composed against the sealed registry, never the previous preview.
pub const FAMILIES: [&str; 4] = [HITS, CANCELS, RECOVERY, SPAWNS];

fn limit(family: &str) -> usize {
    match family {
        CANCELS | RECOVERY => 512,
        SPAWNS | "effect_control_rules_scoped" => 4096,
        "hurtbox_geometry_rules_scoped" => 128,
        "trait_rules" => 94,
        _ => 16384,
    }
}

pub fn check_limits(rules: &Value, stage: &str) -> Result<(), String> {
    for family in FAMILIES.into_iter().chain(["effect_control_rules_scoped", "hurtbox_geometry_rules_scoped", "trait_rules"]) {
        if rules[family].as_array().is_some_and(|rows| rows.len() > limit(family)) {
            return Err(format!("{stage} limit exceeded: {family}"));
        }
    }
    Ok(())
}

pub fn empty() -> Value {
    json!({"format_version":1,"game_version":"13.0.5","hitbox_rules_scoped":[],
        "cancel_rules_scoped":[],"recovery_rules_scoped":[],"spawn_rules_scoped":[]})
}

impl Registry {
    pub fn replaceable(&self) -> Vec<&str> {
        self.sources.iter().filter(|(id, rules)| rules.is_some() && !self.hybrids.contains_key(*id))
            .map(|(id, _)| id.as_str()).collect()
    }

    pub fn without(&self, id: &str) -> Result<Value, String> {
        if !self.replaceable().contains(&id) { return Err("unknown, suspended or scripted project".into()); }
        let mut copy = self.clone();
        copy.sources.remove(id);
        if copy.sources.values().all(Option::is_none) { return Ok(empty()); }
        Ok(copy.plan()?.0)
    }
}

// The movement scheduler requires every event affecting a costume to name
// the same set of costumes. Split only where the actual schedules differ.
fn align_movement_slots(rows: &mut Vec<Value>) -> Result<(), String> {
    let events = rows.iter().enumerate().filter(|(_, r)| category(r) == 45);
    let mut check = events.clone();
    let Some((_, first)) = check.next() else { return Ok(()) };
    if check.all(|(_, r)| r["costume_slots"] == first["costume_slots"]) { return Ok(()); }

    let mut schedules = BTreeMap::<(i64, u64, u64), Vec<usize>>::new();
    for (index, row) in events {
        let kind = row["fighter_kind"].as_i64().ok_or("missing movement fighter")?;
        let motion = row["motion"].as_u64().ok_or("missing movement motion")?;
        for slot in slots(row)? {
            schedules.entry((kind, motion, slot.as_u64().unwrap())).or_default().push(index);
        }
    }
    let mut groups = BTreeMap::<Vec<usize>, Vec<Value>>::new();
    for ((_, _, slot), events) in schedules {
        groups.entry(events).or_default().push(json!(slot));
    }
    let mut assigned = BTreeSet::new();
    for (events, costumes) in groups {
        for index in events {
            if assigned.insert(index) {
                rows[index]["costume_slots"] = Value::Array(costumes.clone());
            } else {
                if rows.len() >= 16384 { return Err("combined movement limit exceeded".into()); }
                let mut copy = rows[index].clone();
                copy["costume_slots"] = Value::Array(costumes.clone());
                rows.push(copy);
            }
        }
    }
    Ok(())
}

fn distinct_windows(a: &Value, b: &Value) -> bool {
    let before = |x: &Value, y: &Value| x["frame_end"].as_f64().zip(y["frame_start"].as_f64())
        .is_some_and(|(end, start)| (end as f32) < start as f32);
    let source = &a["overrides"]["source_attack"];
    if a["func"] == "ATTACK_VARIANT" && b["func"] == "ATTACK_VARIANT" {
        return attack_site(a)[3] != attack_site(b)[3] || before(a, b) || before(b, a);
    }
    (source.is_null() || source != &b["overrides"]["source_attack"]) && (before(a,b) || before(b,a))
}

// A native FT_MOTION_RATE edit writes one existing call. Only recognize
// complete rounding buckets from the editor, never a partial range, a
// suppression, or a MotionModule injection with a coupled restoration.
fn rate_site(row: &Value) -> bool {
    if category(row) != 9 || !row["inject"].is_null() || row["suppress"] != false
        || !row["func"].is_null() || !row["hitbox_id"].is_null()
        || !row["overrides"].as_object().is_some_and(|o| o.len() == 1)
        || !row["overrides"]["motion_rate"].as_f64().is_some_and(|v| v > 0. && v <= 100000.)
    { return false; }
    let Some((lo, hi)) = row["frame_start"].as_f64().zip(row["frame_end"].as_f64()) else { return false };
    let frame = lo as f32 + 0.5;
    (0.0..=99999.0).contains(&frame) && frame.fract() == 0. && lo as f32 == frame - 0.5
        && hi as f32 == (frame + 0.5).next_down()
}

fn independent(family: &str, a: &Value, b: &Value) -> bool {
    match family {
        CANCELS => {
            let before = |x: &Value, y: &Value| x["end_frame"].as_u64().zip(y["start_frame"].as_u64())
                .is_some_and(|(end, start)| end < start);
            a["sync_combo"] != true && b["sync_combo"] != true && (before(a,b) || before(b,a))
        }
        HITS if matches!(category(a), 3 | 8 | 29 | 32) => sites::separate(a,b),
        HITS if category(a) == 9 && category(b) == 9 =>
            rate_site(a) && rate_site(b) && distinct_windows(a, b),
        HITS if matches!(category(a), 5 | 43 | 44) && a["func"] != "ATTACK_INJECTED"
            && b["func"] != "ATTACK_INJECTED" => distinct_windows(a,b),
        // Movement events share an ID space. Keep independent axes together
        // only when the runtime can validate both events without renumbering.
        HITS if category(a) == 45 && category(b) == 45 => a["hitbox_id"] != b["hitbox_id"]
            && ((horizontal(a) && vertical_stall(b)) || (horizontal(b) && vertical_stall(a))),
        // Mirror recovery_policy::valid_snapshot. A manual source (-1)
        // claims its motion regardless of the current status.
        RECOVERY => (a["status"] != b["status"] && a["status"] != -1 && b["status"] != -1)
            || a["motions"].as_array().zip(b["motions"].as_array())
                .is_some_and(|(x,y)| !x.iter().any(|m| y.contains(m))),
        SPAWNS => sites::effect(a) && sites::effect(b) && distinct_windows(a, b),
        _ => false,
    }
}

fn slots(row: &Value) -> Result<&Vec<Value>, String> {
    row["costume_slots"].as_array().filter(|s| !s.is_empty() && s.len() <= 256
        && s.iter().all(|v| v.as_u64().is_some_and(|n| n <= 255))
        && s.windows(2).all(|p| p[0].as_u64() < p[1].as_u64()))
        .ok_or_else(|| "invalid Live costumes".into())
}

#[derive(Clone, Default)]
struct Masks {
    entries: BTreeMap<String, BTreeSet<u64>>,
    truncated: bool,
}

impl Masks {
    fn record(&mut self, label: String, slot: Option<u64>) {
        if self.entries.len() >= 64 && !self.entries.contains_key(&label) {
            self.truncated = true;
            return;
        }
        self.entries.entry(label).or_default().extend(slot);
    }

    fn finish(self) -> Vec<String> {
        let mut lines: Vec<_> = self.entries.into_iter().map(|(label,slots)| {
            if slots.is_empty() { label } else { format!("{label} · slots {slots:?}") }
        }).collect();
        if self.truncated { lines.push("More than 64 overrides. Only the first 64 are listed.".into()); }
        lines
    }
}

fn overlay_rows(family: &str, base: &[Value], live: &[Value], masks: &mut Masks, plan: &mut conflicts::Live) -> Result<Vec<Value>, String> {
    if live.is_empty() { return Ok(base.to_vec()); }
    // An unchanged permission must not mask other installed destinations.
    let mut additions = Vec::new();
    if family == CANCELS {
        let mut installed = BTreeSet::new();
        let key = |row: &Value| {
            let mut data = row.clone();
            data.as_object_mut().map(|m| m.remove("costume_slots"));
            data.to_string()
        };
        for row in base {
            let k = key(row);
            for slot in slots(row)? { installed.insert((k.clone(), slot.as_u64().unwrap())); }
        }
        for row in live {
            let k = key(row);
            let extra: Vec<_> = slots(row)?.iter().filter(|s|
                !installed.contains(&(k.clone(), s.as_u64().unwrap()))).cloned().collect();
            if !extra.is_empty() {
                let mut copy = row.clone();
                copy["costume_slots"] = Value::Array(extra);
                additions.push(copy);
            }
        }
    }
    let live = if family == CANCELS { additions.as_slice() } else { live };
    let mut groups = BTreeMap::<String, Vec<&Value>>::new();
    for row in live {
        slots(row)?;
        if family != CANCELS && !row["fighter_kind"].as_i64().is_some_and(|k| (0..=i32::MAX as i64).contains(&k)) {
            return Err(format!("invalid Live fighter in {family}"));
        }
        if family == HITS && category(row) > 46 { return Err("unsupported Live category".into()); }
        groups.entry(scope(family,row)).or_default().push(row);
    }
    let mut result = Vec::new();
    let linked = sites::linked_slots(family, base.iter().map(|r| (0, r))
        .chain(live.iter().map(|r| (1, r))))?;
    let mut inherit = BTreeMap::<(String,u64,u64),Vec<&Value>>::new();
    let mut comparisons = 0usize;
    for row in base {
        let key = scope(family,row);
        let Some(changes) = groups.get(&key) else { result.push(row.clone()); continue };
        let mut keep = Vec::new();
        for slot in slots(row)? {
            let mut covered = false;
            // A complete phase sequence replaces the slot, including any native
            // overrides. A sparse edit alone still cannot overwrite an injection.
            let phased = family == HITS && attack_id(row).is_some() && changes.iter().any(|change|
                matches!(change["inject"]["command"].as_str(), Some("ATTACK_PHASE" | "ATTACK_NEW"))
                    && change["costume_slots"].as_array().unwrap().contains(slot));
            for change in changes {
                comparisons += 1;
                if comparisons > 1_000_000 { return Err("Live overlap limit exceeded".into()); }
                if !change["costume_slots"].as_array().unwrap().contains(slot) { continue; }
                if independent(family, row, change)
                    && !linked.get(&key).is_some_and(|s| s.contains(&slot.as_u64().unwrap())) { continue; }
                if phased && simple(change) { continue; }
                if family == HITS && simple(change) && category(row) == 0 && row["suppress"] == true {
                    if distinct_windows(row, change) { continue; }
                    plan.conflict(row,slot,Reason::Suppressed)?;
                    continue;
                }
                if family == HITS && simple(change) && category(row) == 37 {
                    // A field edit does not reschedule an existing native hit.
                    continue;
                }
                if family == HITS && simple(change) && category(row) == 0 && !row["inject"].is_null() {
                    plan.conflict(row,slot,Reason::Injected)?;
                    continue;
                }
                if family == HITS && simple(row) && simple(change) {
                    if row["hitbox_id"] != change["hitbox_id"] || distinct_windows(row, change) { continue; }
                    if attack_site(row) != attack_site(change) {
                        plan.conflict(row,slot,Reason::Ambiguous)?;
                        continue;
                    }
                    let originals = inherit.entry((key.clone(),slot.as_u64().unwrap(),row["hitbox_id"].as_u64().unwrap())).or_default();
                    if originals.iter().any(|other| !distinct_windows(other,row)) {
                        plan.conflict(row,slot,Reason::Multiple)?;
                        continue;
                    }
                    originals.push(row);
                    for (field, value) in change["overrides"].as_object().unwrap() {
                        if row["overrides"].get(field).is_some_and(|old| !same_field(field, old, value)) {
                            let next = if value.is_null() { "native".to_owned() } else { value.to_string() };
                            masks.record(format!("ATTACK {key} {field} · {} → {next}",row["overrides"][field]),slot.as_u64());
                        }
                    }
                } else if row != *change {
                    masks.record(format!("{} {key}", family.trim_end_matches("_rules_scoped")),slot.as_u64());
                }
                // Linked sequences are replaced together, including their clears.
                covered = true;
            }
            if !covered { keep.push(slot.clone()); }
        }
        if !keep.is_empty() {
            let mut copy = row.clone();
            copy["costume_slots"] = Value::Array(keep);
            result.push(copy);
        }
    }
    for row in live {
        if family != HITS || !simple(row) { result.push(row.clone()); continue; }
        let key = scope(family,row);
        let mut variants: Vec<Value> = Vec::new();
        for slot in slots(row)? {
            let mut fields = row["overrides"].clone();
            if let Some(matches) = inherit.get(&(key.clone(),slot.as_u64().unwrap(),row["hitbox_id"].as_u64().unwrap())) {
                for original in matches {
                    if original["hitbox_id"] != row["hitbox_id"] || distinct_windows(original,row) { continue; }
                    for (field, value) in original["overrides"].as_object().unwrap() {
                        if fields.get(field).is_none() { fields[field] = value.clone(); }
                    }
                }
            }
            // An explicit null requests the native argument. Absence inherits the mod.
            fields.as_object_mut().unwrap().retain(|_, value| !value.is_null());
            if !fields.as_object().unwrap().keys().any(|k| k != "source_attack") { continue; }
            if let Some(same) = variants.iter_mut().find(|r| r["overrides"] == fields) {
                same["costume_slots"].as_array_mut().unwrap().push(slot.clone());
            } else {
                let mut copy = row.clone();
                copy["costume_slots"] = json!([slot]);
                copy["overrides"] = fields;
                variants.push(copy);
            }
        }
        result.extend(variants);
    }
    if family == HITS { align_movement_slots(&mut result)?; }
    Ok(result)
}

// A V24 default normally means "inherit". Only an explicit preview choice
// can reset an installed global value, never a per-fighter override.
pub fn reset_globals(settings: &mut Value, defaults: &Value, fields: &Value) -> Result<(), String> {
    if fields.is_null() { return Ok(()); }
    for field in fields.as_array().ok_or("invalid mechanics selection")? {
        let key = field.as_str().ok_or("invalid mechanics field")?;
        if key == "ledge_hogging" {
            settings.as_object_mut().ok_or("invalid mechanics")?.remove(key);
        } else {
            let value = defaults["global"].get(key).ok_or("unknown global mechanic")?;
            settings["global"][key] = value.clone();
        }
    }
    Ok(())
}

pub fn preview(base: &Value, live: &Value, defaults: &Value) -> Result<Value, String> {
    preview_report(base,live,defaults).map(|(value,_)| value)
}

pub fn preview_report(base: &Value, live: &Value, defaults: &Value) -> Result<(Value, Vec<String>), String> {
    preview_live(base, live, defaults, false).map(|(value,masks,_)| (value,masks))
}

pub fn preview_live(base: &Value, live: &Value, defaults: &Value, partial: bool)
    -> Result<(Value, Vec<String>, Vec<Value>), String> {
    check_limits(live,"Live")?;
    let mut masks = Masks::default();
    let mut conflicts = Vec::new();
    let mut out = empty();
    let mut traits = trait_fields(base)?;
    for (key,value) in trait_fields(live)? {
        if let Some(old) = traits.get(&key).filter(|v| **v != value) {
            masks.record(format!("Traits {}.{} · {old} → {value}",key.0,key.1),None);
        }
        traits.insert(key,value);
    }
    write_traits(&mut out, traits);
    for family in FAMILIES {
        let rows = live[family].as_array().ok_or_else(|| format!("missing {family}"))?;
        let limit = limit(family);
        let original: &[Value] = base[family].as_array().map_or(&[],Vec::as_slice);
        let combined = if family == HITS {
            // The first pass is provisional. If any group is suspended, rebuild
            // from the immutable base so neither inherited fields nor masks leak.
            let mut plan = conflicts::Live::new(original, rows, partial)?;
            let mut trial = masks.clone();
            let candidate = overlay_rows(family,original,rows,&mut trial,&mut plan)?;
            let (blocked, report) = plan.finish();
            let result = if report.is_empty() { candidate } else {
                conflicts = report;
                trial = masks.clone();
                let filtered = blocked.filter(rows)?;
                let mut check = conflicts::Live::new(original, &filtered, false)?;
                overlay_rows(family,original,&filtered,&mut trial,&mut check)?
            };
            masks = trial;
            result
        } else {
            overlay_rows(family,original,rows,&mut masks,&mut conflicts::Live::default())?
        };
        if combined.len() > limit { return Err(format!("combined limit exceeded: {family}")); }
        out[family] = Value::Array(combined);
    }
    let m = &live["wavedash_mechanics"];
    if !m.is_object() { return Err("missing Live mechanics".into()); }
    let mut settings = if base["mechanics"].is_null() { defaults.clone() } else { base["mechanics"].clone() };
    for (field, value) in m["global"].as_object().ok_or("missing global settings")? {
        if value != &defaults["global"][field] {
            let old = &settings["global"][field];
            if old != &defaults["global"][field] && old != value {
                masks.record(format!("Global {field} · {old} → {value}"),None);
            }
            settings["global"][field] = value.clone();
        }
    }
    if m["ledge_hogging"] == true { settings["ledge_hogging"] = json!(true); }
    for (kind, value) in m["fighters"].as_object().ok_or("missing fighter settings")? {
        if settings["fighters"].get(kind).is_some_and(|old| old != value) {
            masks.record(format!("Mechanics · fighter {kind}"),None);
        }
        settings["fighters"][kind] = value.clone();
    }
    out["mechanics"] = settings;
    check_limits(&out, "combined")?;
    Ok((out,masks.finish(),conflicts))
}

#[derive(Default)]
pub struct Session {
    client: u64,
    generation: u64,
}

impl Session {
    pub fn accept(&mut self, current: u64, message: &Value) -> Result<u64, String> {
        let generation = message["generation"].as_u64().ok_or("missing generation")?;
        if current == 0 || message["client"].as_u64() != Some(current)
            || generation == 0 || (current == self.client && generation <= self.generation) {
            return Err("stale Live session or generation".into());
        }
        self.client = current;
        self.generation = generation;
        Ok(generation)
    }
}

pub enum Request {
    Query,
    Submit(Submission),
}

pub struct Submission {
    pub client: u64,
    pub generation: u64,
    pub message: Result<Value, &'static str>,
}

impl Session {
    pub fn read(&mut self, current: u64, raw: &str) -> Result<Request, String> {
        // For an oversized frame serde skips the rule tree. Only a valid
        // address can receive a refusal, and only in its original session.
        let oversized = raw.len() > MAX_BYTES;
        let msg = if oversized {
            #[derive(serde::Deserialize)]
            struct Envelope {
                nro2_live: Address,
            }
            #[derive(serde::Deserialize)]
            struct Address {
                client: u64,
                generation: u64,
            }
            let a = serde_json::from_str::<Envelope>(raw)
                .map_err(|_| "invalid oversized frame")?
                .nro2_live;
            json!({"client":a.client,"generation":a.generation})
        } else {
            let mut value =
                serde_json::from_str::<Value>(raw).map_err(|_| "malformed Live frame")?;
            value
                .get_mut("nro2_live")
                .ok_or("missing Live envelope")?
                .take()
        };
        if msg["status_v1"] == true {
            if current == 0
                || msg["client"].as_u64() != Some(current)
                || msg.get("generation").is_some()
                || msg.get("rules").is_some()
            {
                return Err("invalid Live status request".into());
            }
            return Ok(Request::Query);
        }
        let generation = self.accept(current, &msg)?;
        Ok(Request::Submit(Submission {
            client: current,
            generation,
            message: if oversized {
                Err("Live snapshot exceeds 2 MiB")
            } else {
                Ok(msg)
            },
        }))
    }
}
