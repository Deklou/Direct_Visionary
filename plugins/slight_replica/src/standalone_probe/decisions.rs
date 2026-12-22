use super::{category, horizontal, independent, slots, vertical_stall, HITS};
use super::priorities::{Choice, Priorities};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Decisions<'a> {
    pub saved: &'a Priorities,
    pub choices: Vec<Choice>,
    pub notes: Vec<String>,
    bytes: usize,
}

impl<'a> Decisions<'a> {
    pub fn new(saved: &'a Priorities) -> Self {
        Self { saved, choices: Vec::new(), notes: Vec::new(), bytes: 0 }
    }

    // Exact canonical input, including every provider and only the contested
    // operation. A re-export changing another move keeps the decision valid.
    fn pick(&mut self, site: Value, target: String, values: &BTreeMap<&str, &Value>,
            describe: impl Fn(&Value) -> String) -> Option<String> {
        let key = json!([site,values]).to_string();
        let applied = self.saved.get(&key).filter(|id| values.contains_key(id.as_str())).cloned();
        if self.choices.len() < 128 && self.bytes.saturating_add(key.len()) <= 128 * 1024 {
            self.bytes += key.len();
            self.choices.push(Choice {
                key, target, applied: applied.clone(),
                options: values.iter().map(|(id,v)| (id.to_string(),describe(v))).collect(),
            });
        } else if self.bytes != usize::MAX {
            self.notes.push("Priority list truncated. See diag.txt for remaining conflicts.".into());
            self.bytes = usize::MAX;
        }
        applied
    }

    pub fn field(&mut self, site: Value, target: String, values: BTreeMap<&str, &Value>) -> Option<Value> {
        let first = *values.values().next()?;
        if values.values().all(|v| *v == first) { return Some(first.clone()); }
        let winner = self.pick(site, target.clone(), &values, Value::to_string);
        let options: Vec<_> = values.iter().map(|(id,v)| format!("{}={v}", &id[..8])).collect();
        let decision = winner.as_ref().map_or("inherit", |id| &id[..8]);
        self.notes.push(format!("{target} · {} · {decision}", options.join(" / ")));
        winner.map(|id| values[id.as_str()].clone())
    }

    // Only two isolated vertical sequences can be selected. Keep the existing
    // conservative resolver for coupled X/Y operations and multi-way overlaps.
    pub fn stalls(&mut self, key: &str, sources: &BTreeMap<&str, Vec<&Value>>)
        -> Result<Option<(String, BTreeSet<u64>)>, String>
    {
        if sources.len() != 2 || !sources.values().flatten().all(|r|
            category(r) == 45 && (horizontal(r) || vertical_stall(r))) { return Ok(None); }
        let mut values = BTreeMap::new();
        for (&owner, group) in sources {
            let mut vertical = group.iter().copied().filter(|r| vertical_stall(r));
            let Some(row) = vertical.next() else { return Ok(None) };
            if vertical.next().is_some() || sources.values().flatten().any(|other|
                horizontal(other) && !independent(HITS, row, other)) { return Ok(None); }
            values.insert(owner, row);
        }
        let mut rows = values.values();
        let a = *rows.next().unwrap();
        let b = *rows.next().unwrap();
        let right = slots(b)?;
        let shared: BTreeSet<_> = slots(a)?.iter().filter(|s| right.contains(s))
            .map(|s| s.as_u64().unwrap()).collect();
        if shared.is_empty() { return Ok(None); }
        let target = format!("{key} · gravity · slots {shared:?}");
        let winner = if a == b {
            Some(values.keys().next().unwrap().to_string())
        } else {
            self.pick(json!(["gravity", key, shared]), target.clone(), &values, |r| {
                let args = &r["inject"]["args"];
                format!("F{}–{} · gravity {}% · Y {}{}",args[4]["v"],args[5]["v"],
                    args[6]["v"],args[2]["v"],if args[8]["v"] == 1 {" · once in air"} else {""})
            })
        };
        if let Some(owner) = winner {
            if a != b { self.notes.push(format!("{target} · selected {}", &owner[..8])); }
            return Ok(Some((owner,shared)));
        }
        Ok(None)
    }
}
