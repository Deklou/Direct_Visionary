//! The socket worker prepares complete generations. Only the game driver publishes them.
use super::{compose, Snapshot};
use crate::rust_extender::net::simple_server as tcp;
use crate::slight::{
    diag,
    effect_viewer::{control_rules, spawn_rules},
    fighter_traits, hitbox_viewer, hurtbox_geometry, jab_cancel, recovery_trace, wavedash_edge,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

mod status;
mod window;
mod measure;
pub(crate) use measure::observe;
mod delivery;
use delivery::{Delivery, Details};
use status::Status;
mod state;
use state::Families;

struct Base {
    packages: Vec<String>,
    base_installed: bool,
    warnings: Vec<String>,
    choices: Vec<compose::priorities::Choice>,
    registry: compose::Registry,
    families: Families,
    rules: Value,
    snapshot: Snapshot,
}

#[derive(Default, serde::Deserialize)]
struct Extras {
    hurtbox_geometry_rules_scoped: Vec<hurtbox_geometry::GeometryRule>,
    effect_control_rules_scoped: Vec<control_rules::ControlRule>,
}

struct Update {
    watch: Option<window::Watch>,
    snapshot: Snapshot,
    extras: Extras,
    families: Families,
}

const KEYS: [&str; 8] = [
    "mechanics",
    "hitbox_rules_scoped",
    "cancel_rules_scoped",
    "recovery_rules_scoped",
    "spawn_rules_scoped",
    "effect_control_rules_scoped",
    "hurtbox_geometry_rules_scoped",
    "trait_rules",
];

fn families(rules: &Value, extras: &Value) -> Families {
    std::array::from_fn(|i| {
        let v = if i < 5 || i == 7 {
            &rules[KEYS[i]]
        } else {
            &extras[KEYS[i]]
        };
        if v.is_null()
            || v.as_array().is_some_and(Vec::is_empty)
            || (i == 0 && *v == json!(wavedash_edge::config::Snapshot::default()))
        {
            Vec::new()
        } else {
            v.to_string().into_bytes()
        }
    })
}

static BASE: OnceLock<Base> = OnceLock::new();
static DELIVERY: OnceLock<Mutex<Delivery<Update>>> = OnceLock::new();

fn delivery() -> &'static Mutex<Delivery<Update>> {
    DELIVERY.get_or_init(|| Mutex::new(Delivery::default()))
}

// As with the effect queues, avoid parking a Skyline worker on contention.
fn worker_queue() -> parking_lot::MutexGuard<'static, Delivery<Update>> {
    loop {
        if let Some(queue) = delivery().try_lock() { return queue; }
        std::thread::yield_now();
    }
}

pub(super) fn seal(registry: compose::Registry, rules: Option<Value>, pending: Option<Snapshot>,
    packages: Vec<String>, warnings: Vec<String>, choices: Vec<compose::priorities::Choice>) {
    let base_installed = pending.is_some();
    let rules = rules
        .filter(|_| pending.is_some())
        .unwrap_or_else(compose::empty);
    let families = families(&rules, &Value::Null);
    let snapshot = pending.unwrap_or_else(|| Snapshot {
        format_version: 1,
        game_version: "13.0.5".into(),
        hitbox_rules_scoped: vec![],
        cancel_rules_scoped: vec![],
        recovery_rules_scoped: vec![],
        spawn_rules_scoped: vec![],
        mechanics: None,
        trait_rules: vec![],
    });
    let _ = BASE.set(Base {
        packages,
        base_installed,
        warnings,
        choices,
        registry,
        rules,
        snapshot,
        families,
    });
}

fn report(client: u64, generation: u64, error: Option<String>, receipt: (Status, Arc<Details>)) {
    if let Some(reason) = &error {
        diag::note(format!("NRO2 Live refused {client}/{generation}: {reason}"));
    }
    let (state, details) = receipt;
    let ids = BASE
        .get()
        .map(|base| base.registry.replaceable())
        .unwrap_or_default();
    let mechanics = BASE.get().map(|base| &base.rules["mechanics"]);
    tcp::queue(
        json!({"header":"Nro2Live","body":{"client":client,"generation":generation,
        "error":error,"installed":ids,"mechanics":mechanics,"state":state,
        "base_installed":BASE.get().is_some_and(|b| b.base_installed),
        "overrides":details.overrides,"attack_conflicts":details.conflicts}})
        .to_string(),
    );
}

// Live can schedule multiple legacy ATTACKs on distinct frames for
// the same ID. Reuse the wire validators without imposing the standalone
// restriction of one legacy spawn per ID. Check both sides of each
// composition so a rejected group cannot conceal malformed input.
fn validate_attacks(rules: &Value) -> Result<(), String> {
    let mut subset = compose::empty();
    let hits = rules["hitbox_rules_scoped"].as_array().ok_or("missing Live hitboxes")?;
    let rows: Vec<_> = hits.iter().filter(|row|
        matches!(row["category"].as_u64().unwrap_or(0), 0 | 37)
            || row["func"] == "ATTACK_INJECTED").collect();
    subset["hitbox_rules_scoped"] = json!(rows);
    let checked: Snapshot = serde_json::from_value(subset).map_err(|e| e.to_string())?;
    let mut spawns = std::collections::BTreeSet::new();
    let mut native = std::collections::BTreeMap::<_,Vec<_>>::new();
    for (r, raw) in checked.hitbox_rules_scoped.iter().zip(rows) {
        let valid = match r.category {
            0 => super::valid_attack_rule(r,raw,true),
            37 => super::valid_lifetime_rule(r),
            43 | 44 => super::validate_combat_rule(r,raw),
            _ => false,
        };
        if !valid || r.fighter_kind.is_none_or(|k| k < 0)
            || !super::valid_motion(r.motion) || !super::valid_scope(r.costume_slots.as_deref()) {
            return Err(format!("invalid Live ATTACK · fighter {:?} motion {} ID {:?}",r.fighter_kind,r.motion,r.hitbox_id));
        }
        if r.category != 0 { continue; }
        for slot in r.costume_slots.iter().flatten() {
            let key = (r.fighter_kind,r.motion,*slot);
            if let Some(inj) = &r.inject {
                if !spawns.insert((key,raw["inject"]["args"][0]["v"].as_u64(),inj.frame.max(0.).to_bits())) {
                    return Err("duplicate Live ATTACK spawn".into());
                }
            } else {
                native.entry((key,r.hitbox_id)).or_default().push((
                    r.frame_start.unwrap_or(f32::NEG_INFINITY), r.frame_end.unwrap_or(f32::INFINITY)));
            }
        }
    }
    for windows in native.values_mut() {
        windows.sort_unstable_by(|a,b| a.0.total_cmp(&b.0));
        if windows.windows(2).any(|p| p[0].1 >= p[1].0) {
            return Err("overlapping native Live ATTACK rules".into());
        }
    }
    if !hitbox_viewer::verified_runtime_hooks(&checked.hitbox_rules_scoped) {
        return Err("unavailable Live ATTACK hooks".into());
    }
    super::validate_dependencies(&checked)
}

fn prepare(base: &Base, msg: &Value) -> Result<(Update, Details), String> {
    let rules = &msg["rules"];
    if rules.as_object().is_none_or(|r| r.len() != KEYS.len()) || !rules["trait_rules"].is_array() {
        return Err("unknown or missing Live family".into());
    }
    let settings: wavedash_edge::config::Snapshot =
        serde_json::from_value(rules["wavedash_mechanics"].clone())
            .map_err(|error| error.to_string())?;
    if !settings.valid() {
        return Err("invalid Live mechanics".into());
    }
    // Validate before composition too. Empty/unknown overrides or a
    // suspended group must not be able to hide an invalid operation.
    compose::check_limits(rules, "Live")?;
    validate_attacks(rules)?;
    let replacement;
    let original = match &msg["replace"] {
        Value::String(id) => {
            replacement = base.registry.without(id)?;
            &replacement
        }
        Value::Null => &base.rules,
        _ => return Err("invalid replacement ID".into()),
    };
    let defaults = json!(wavedash_edge::config::Snapshot::default());
    // A project replacement changes the base itself. Never remove the
    // old project and then silently omit a disputed part of its replacement.
    let partial = msg["partial_attacks_v1"] == true && msg["replace"].is_null();
    let (mut combined, mut overrides, conflicts) = compose::preview_live(original, rules, &defaults, partial)?;
    validate_attacks(&combined)?;
    if let Some(id) = msg["replace"].as_str() {
        overrides.insert(0, format!("Replaced project {}", &id[..8]));
    }
    for field in msg["native_mechanics"].as_array().into_iter().flatten() {
        overrides.push(format!("Global {field} → native"));
    }
    compose::reset_globals(&mut combined["mechanics"], &defaults, &msg["native_mechanics"])?;
    let families = families(&combined, rules);
    let snapshot: Snapshot = serde_json::from_value(combined).map_err(|e| e.to_string())?;
    let extras: Extras = serde_json::from_value(rules.clone()).map_err(|e| e.to_string())?;
    if !hurtbox_geometry::valid_snapshot(&extras.hurtbox_geometry_rules_scoped) {
        return Err("invalid or overlapping hurtbox geometry".into());
    }
    let hits = &snapshot.hitbox_rules_scoped;
    if hits
        .iter()
        .any(|r| r.category > 46 || !super::valid_motion(r.motion))
        || !hitbox_viewer::verified_runtime_hooks(hits)
        || extras.effect_control_rules_scoped.iter().any(|r| {
            r.fighter_kind.is_none_or(|k| k < 0) || !super::valid_scope(r.costume_slots.as_deref())
        })
    {
        return Err("invalid rules or unavailable hooks".into());
    }
    if !extras.effect_control_rules_scoped.is_empty() && super::smash_utils::subsystem_disabled("effect") {
        return Err("required effect subsystem disabled".into());
    }
    super::validate_dependencies(&snapshot)?;
    super::validate_subsystems(&snapshot)?;
    Ok((Update { watch: window::Watch::parse(msg)?, snapshot, extras, families }, Details { overrides, conflicts }))
}

// A connection may finish its handshake before the first fighter seals the registry.
#[derive(Default)]
pub(crate) struct Receiver {
    session: compose::Session,
    waiting: Option<compose::Submission>,
    query: Option<u64>,
}

impl Receiver {
    pub fn receive(&mut self, raw: &str) {
        let client = tcp::client_id();
        match self.session.read(client,raw) {
            Ok(compose::Request::Query) => self.query = Some(client),
            Ok(compose::Request::Submit(update)) => self.waiting = Some(update),
            Err(reason) => diag::note(format!("NRO3 ignored frame: {reason}")),
        }
    }

    pub fn service(&mut self) {
        let Some(base) = BASE.get() else { return };
        let client = tcp::client_id();
        let query = self.query.take() == Some(client);
        let waiting = self.waiting.take().filter(|update| update.client == client);
        if client == 0 || (!query && waiting.is_none()) { return; }
        let mut reply = None;
        if let Some(update) = waiting {
            let generation = update.generation;
            if update.message.as_ref().is_ok_and(|msg| msg["report"] == true) {
                tcp::queue(json!({"header":"ModReport","body":{"client":client,
                    "packages":base.packages,"warnings":base.warnings,"choices":base.choices,"planner":2}}).to_string());
            }
            let next = update.message.map_err(str::to_owned).and_then(|msg| prepare(base,&msg))
                .map_err(|reason| reason.chars().take(512).collect::<String>());
            if tcp::client_id() != client { return; }
            if let Err(reason) = &next { reply = Some((generation, Some(reason.clone()))); }
            let mut queue = worker_queue();
            queue.connect(client);
            queue.submit(generation, next);
        }
        if query || reply.is_some() {
            let receipt = {
                let mut queue = worker_queue();
                if tcp::client_id() != client { return; }
                queue.connect(client);
                queue.receipt()
            };
            // Query replies are never legacy acknowledgements of an update.
            let (generation,error) = reply.unwrap_or((0,None));
            report(client,generation,error,receipt);
        }
    }
}

fn install(
    base: &Base,
    snapshot: Snapshot,
    extras: Extras,
    next: Option<Families>,
) -> Result<(), &'static str> {
    state::install(&base.families, next, |changed| {
        if changed[0] {
            wavedash_edge::apply_standalone(snapshot.mechanics.unwrap_or_default())?;
        }
        if changed[1] {
            hitbox_viewer::set_rules(snapshot.hitbox_rules_scoped);
        }
        if changed[2] {
            jab_cancel::set_rules(snapshot.cancel_rules_scoped);
        }
        if changed[3] {
            recovery_trace::set_standalone_rules(snapshot.recovery_rules_scoped);
        }
        if changed[4] {
            spawn_rules::set_rules(snapshot.spawn_rules_scoped);
        }
        if changed[5] {
            control_rules::set_rules(extras.effect_control_rules_scoped);
        }
        if changed[6] {
            hurtbox_geometry::set_rules(extras.hurtbox_geometry_rules_scoped);
        }
        if changed[7] {
            fighter_traits::set_rules(snapshot.trait_rules);
        }
        Ok(())
    })
}

pub(crate) fn tick() {
    let Some(base) = BASE.get() else { return };
    let Some(mut queue) = delivery().try_lock() else { return };
    let current = if tcp::has_client() { tcp::client_id() } else { 0 };
    queue.connect(current);
    if queue.restoring() {
        if let Err(reason) = install(base, base.snapshot.clone(), Extras::default(), None) {
            diag::note(format!("NRO2 restore failed: {reason}"));
            return;
        }
        measure::set(0, 0, None);
        queue.restored();
        diag::note("NRO2 Live restored base");
    }
    if current == 0 || !tcp::has_client() || tcp::client_id() != current { return; }
    let Some(next) = queue.pending() else { return; };
    let gate = match &next.watch {
        Some(watch) => measure::ready(watch, current, queue.receipt().0.active),
        None => Ok(true),
    };
    if gate == Ok(false) { return; }
    let mut watch = None;
    let Some((generation,error)) = queue.publish(|next| {
        gate?;
        watch = next.watch;
        install(base, next.snapshot, next.extras, Some(next.families))
    }) else { return; };
    if error.is_none() {
        measure::set(current, generation, watch);
    }
    let receipt = queue.receipt();
    drop(queue);
    if error.is_none() {
        if let Some(first) = receipt.1.conflicts.first() {
            diag::note(format!("NRO3 Live partial {current}/{generation} · first conflict {first}"));
        } else {
            diag::note(format!("NRO2 Live applied {current}/{generation}"));
        }
    }
    report(current,generation,error,receipt);
}
