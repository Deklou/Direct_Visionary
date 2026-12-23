//! A slot belongs to a fighter and motion. Within it each bit represents
//! one of the eight ATTACK IDs, including its suppressions and injected modifiers.
use super::{attack_id, category, slots, HITS};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Slot(i64, u64, u64);

fn key(row: &Value, slot: &Value) -> Result<Slot, String> {
    Ok(Slot(
        row["fighter_kind"]
            .as_i64()
            .ok_or("missing ATTACK fighter")?,
        row["motion"].as_u64().ok_or("missing ATTACK motion")?,
        slot.as_u64().ok_or("missing ATTACK slot")?,
    ))
}

fn bit(row: &Value) -> u8 {
    attack_id(row).filter(|id| *id < 8).map_or(0, |id| 1 << id)
}

fn ids(bits: u8) -> Vec<u8> {
    (0..8).filter(|id| bits & (1 << id) != 0).collect()
}

#[derive(Default)]
struct Links([u8; 8]);

impl Links {
    fn join(&mut self, bits: u8) {
        let group = self.expand(bits);
        for (i, linked) in self.0.iter_mut().enumerate() {
            if group & (1 << i) != 0 {
                *linked = group;
            }
        }
    }

    fn expand(&self, mut bits: u8) -> u8 {
        for (i, linked) in self.0.iter().enumerate() {
            if bits & (1 << i) != 0 {
                bits |= linked;
            }
        }
        bits
    }
}

#[derive(Default)]
struct Site {
    links: Links,
    present: u8,
    shared: u8,
    base_linked: u8,
    live_lifetimes: u8,
}

// Protection overlaps at a continuing handoff, even when both spawns
// are native and the wire contains no explicit ATTACK_PHASE or Part.
// Only separate coincident windows if both Parts are known to differ.
#[derive(Default)]
struct Author {
    present: u8,
    protections: Vec<(u8, f32, f32)>,
    spawns: BTreeMap<(u8, u32), i64>,
}

#[derive(Default)]
struct Sites {
    entries: BTreeMap<Slot, Site>,
    work: usize,
}

impl Sites {
    fn charge(&mut self, cost: usize) -> Result<(), String> {
        self.work = self.work.saturating_add(cost);
        if self.work > 1_000_000 {
            return Err("ATTACK dependency limit exceeded".into());
        }
        Ok(())
    }

    fn add(&mut self, rows: &[Value], live: bool) -> Result<(), String> {
        let mut authors = BTreeMap::<Slot, Author>::new();
        for row in rows {
            let id = bit(row);
            if id == 0 {
                continue;
            }
            for slot in slots(row)? {
                self.charge(1)?;
                let author = authors.entry(key(row, slot)?).or_default();
                author.present |= id;
                if category(row) == 37 && row["inject"].is_null() {
                    if let Some((lo, hi)) =
                        row["frame_start"].as_f64().zip(row["frame_end"].as_f64())
                    {
                        author.protections.push((id, lo as f32, hi as f32));
                    }
                } else if category(row) == 0 {
                    let inject = &row["inject"];
                    if let Some((frame, part)) = inject["frame"]
                        .as_f64()
                        .zip(inject["args"][1]["v"].as_i64())
                    {
                        author
                            .spawns
                            .insert((id, ((frame as f32 - 0.5).max(0.)).to_bits()), part);
                    }
                }
            }
        }
        for (slot, author) in authors {
            let windows = &author.protections;
            self.charge(windows.len().saturating_mul(windows.len()))?;
            let site = self.entries.entry(slot).or_default();
            site.shared |= author.present & site.present;
            site.present |= author.present;
            for (i, &(a, start, end)) in windows.iter().enumerate() {
                if live {
                    site.live_lifetimes |= a;
                }
                for &(b, lo, hi) in &windows[..i] {
                    if a == b || end <= lo || hi <= start {
                        continue;
                    }
                    let parts = author
                        .spawns
                        .get(&(a, start.to_bits()))
                        .zip(author.spawns.get(&(b, lo.to_bits())));
                    if parts.is_some_and(|(x, y)| x != y) {
                        continue;
                    }
                    site.links.join(a | b);
                    if !live {
                        site.base_linked |= a | b;
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Blocked(BTreeMap<Slot, u8>);

impl Blocked {
    pub(super) fn filter<'a>(
        &self,
        rows: &'a [Value],
    ) -> Result<std::borrow::Cow<'a, [Value]>, String> {
        if self.0.is_empty() {
            return Ok(std::borrow::Cow::Borrowed(rows));
        }
        let mut filtered = Vec::new();
        for row in rows {
            let id = bit(row);
            let mut copy = row.clone();
            if id != 0 {
                let mut keep = Vec::new();
                for slot in slots(row)? {
                    if self
                        .0
                        .get(&key(row, slot)?)
                        .is_none_or(|bits| bits & id == 0)
                    {
                        keep.push(slot.clone());
                    }
                }
                if keep.is_empty() {
                    continue;
                }
                copy["costume_slots"] = Value::Array(keep);
            }
            filtered.push(copy);
        }
        Ok(std::borrow::Cow::Owned(filtered))
    }
}

// Compute the closure across *all* authors before removing any rows. A
// third provider cannot become the winner by virtue of traversal order.
pub(super) fn standalone(
    active: &[(&String, &Value)],
    notes: &mut Vec<String>,
) -> Result<Blocked, String> {
    let mut sites = Sites::default();
    for (_, rules) in active {
        sites.add(rules[HITS].as_array().map_or(&[], Vec::as_slice), false)?;
    }
    let mut blocked = Blocked::default();
    let mut groups = BTreeMap::<_, Vec<u64>>::new();
    for (slot, site) in sites.entries {
        let disputed = site.shared & site.base_linked;
        if disputed == 0 {
            continue;
        }
        let all = site.links.expand(disputed);
        blocked.0.insert(slot, all);
        groups
            .entry((slot.0, slot.1, all))
            .or_default()
            .push(slot.2);
    }
    for ((fighter, motion, all), slots) in groups {
        notes.push(format!(
            "Linked ATTACK sequence suspended {fighter}:{motion} IDs={:?} slots={slots:?}",
            ids(all)
        ));
    }
    Ok(blocked)
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reason {
    Suppressed,
    Injected,
    Ambiguous,
    Multiple,
    Linked,
}

impl Reason {
    fn message(self) -> &'static str {
        match self {
            Self::Suppressed => "native edit overlaps a suppressed ATTACK",
            Self::Injected => "native edit overlaps an injected ATTACK",
            Self::Ambiguous => "ambiguous Live ATTACK",
            Self::Multiple => "multiple Live matches",
            Self::Linked => "incomplete Live ATTACK sequence",
        }
    }
}

#[derive(Default)]
pub(super) struct Live {
    partial: bool,
    sites: Sites,
    blocked: Blocked,
    groups: BTreeMap<(i64, u64, u8, Reason), Vec<u64>>,
}

impl Live {
    pub(super) fn new(base: &[Value], live: &[Value], partial: bool) -> Result<Self, String> {
        let mut plan = Self {
            partial,
            ..Self::default()
        };
        if base.is_empty() || live.is_empty() {
            return Ok(plan);
        }
        plan.sites.add(base, false)?;
        plan.sites.add(live, true)?;
        let mut incomplete = Vec::new();
        for (&slot, site) in &plan.sites.entries {
            let mut shared = site.shared & site.base_linked;
            while shared != 0 {
                let group = site.links.expand(1 << shared.trailing_zeros());
                shared &= !group;
                if group & site.base_linked & !site.live_lifetimes != 0 {
                    incomplete.push((slot, group));
                }
            }
        }
        for (slot, group) in incomplete {
            plan.suspend(slot, group, Reason::Linked)?;
        }
        Ok(plan)
    }

    fn suspend(&mut self, slot: Slot, group: u8, reason: Reason) -> Result<(), String> {
        if !self.partial || group == 0 {
            return Err(format!(
                "{} {}:{}:attack:{} slot={}",
                reason.message(),
                slot.0,
                slot.1,
                group.trailing_zeros(),
                slot.2
            ));
        }
        let bits = self.blocked.0.entry(slot).or_default();
        if *bits & group == 0 {
            *bits |= group;
            self.groups
                .entry((slot.0, slot.1, group, reason))
                .or_default()
                .push(slot.2);
        }
        Ok(())
    }

    pub(super) fn conflict(
        &mut self,
        row: &Value,
        slot: &Value,
        reason: Reason,
    ) -> Result<(), String> {
        let k = key(row, slot)?;
        let id = bit(row);
        let group = self
            .sites
            .entries
            .get(&k)
            .map_or(id, |site| site.links.expand(id));
        self.suspend(k, group, reason)
    }

    pub(super) fn finish(self) -> (Blocked, Vec<Value>) {
        let count = self.groups.len();
        let mut report: Vec<_> = self.groups.into_iter().take(32).map(|((fighter,motion,bits,reason),mut slots)| {
            slots.sort_unstable();
            serde_json::json!({"fighter_kind":fighter,"motion":motion,"ids":ids(bits),"slots":slots,"reason":reason})
        }).collect();
        if count > report.len() {
            report.push(serde_json::json!({"omitted":count-report.len()}));
        }
        (self.blocked, report)
    }
}
