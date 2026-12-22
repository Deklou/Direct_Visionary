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
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};

mod state;
use state::Families;

struct Base {
    packages: Vec<String>,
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
    client: u64,
    generation: u64,
    snapshot: Snapshot,
    extras: Extras,
    families: Families,
    overrides: Vec<String>,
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
static PENDING: Mutex<Option<Update>> = Mutex::new(None);
static ACTIVE: AtomicU64 = AtomicU64::new(0);

pub(super) fn seal(registry: compose::Registry, rules: Option<Value>, pending: Option<Snapshot>,
    packages: Vec<String>, warnings: Vec<String>, choices: Vec<compose::priorities::Choice>) {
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
        warnings,
        choices,
        registry,
        rules,
        snapshot,
        families,
    });
}

fn report(client: u64, generation: u64, error: Option<String>, overrides: &[String]) {
    if let Some(reason) = &error {
        diag::note(format!("NRO2 Live refused {client}/{generation}: {reason}"));
    }
    let ids = BASE
        .get()
        .map(|base| base.registry.replaceable())
        .unwrap_or_default();
    let mechanics = BASE.get().map(|base| &base.rules["mechanics"]);
    tcp::queue(
        json!({"header":"Nro2Live","body":{"client":client,"generation":generation,
        "error":error,"installed":ids,"mechanics":mechanics,"overrides":overrides}})
        .to_string(),
    );
}

fn prepare(base: &Base, msg: &Value, client: u64, generation: u64) -> Result<Update, String> {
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
    let (mut combined, mut overrides) = compose::preview_report(original, rules, &defaults)?;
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
    let hits = &snapshot.hitbox_rules_scoped;
    if hits
        .iter()
        .any(|r| r.category > 46 || !super::valid_motion(r.motion))
        || !hitbox_viewer::verified_runtime_hooks(hits)
        || !hurtbox_geometry::valid_snapshot(&extras.hurtbox_geometry_rules_scoped)
        || extras.effect_control_rules_scoped.len() > 4096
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
    Ok(Update {
        client,
        generation,
        snapshot,
        extras,
        families,
        overrides,
    })
}

// A connection may finish its handshake before the first fighter seals the registry.
#[derive(Default)]
pub(crate) struct Receiver {
    session: compose::Session,
    waiting: Option<(u64, Value)>,
}

impl Receiver {
    pub fn receive(&mut self, raw: &str) {
        let client = tcp::client_id();
        if raw.len() > compose::MAX_BYTES {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            return;
        };
        let msg = &value["nro2_live"];
        if let Ok(generation) = self.session.accept(client, msg) {
            self.waiting = Some((generation, msg.clone()));
        }
    }

    pub fn service(&mut self) {
        let Some(base) = BASE.get() else { return };
        let Some((generation, msg)) = self.waiting.take() else {
            return;
        };
        let client = tcp::client_id();
        if msg["client"].as_u64() != Some(client) { return; }
        if msg["report"] == true {
            tcp::queue(json!({"header":"ModReport","body":{"client":client,
                "packages":base.packages,"warnings":base.warnings,"choices":base.choices,"planner":2}}).to_string());
        }
        match prepare(base, &msg, client, generation) {
            Ok(update) => {
                let mut next = Some(update);
                loop {
                    if let Some(mut slot) = PENDING.try_lock() {
                        std::mem::swap(&mut *slot, &mut next);
                        break;
                    }
                    std::thread::yield_now();
                }
            }
            Err(error) => report(client, generation, Some(error), &[]),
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
    let active = ACTIVE.load(Ordering::Acquire);
    let current = if tcp::has_client() {
        tcp::client_id()
    } else {
        0
    };
    if active != 0 && active != current {
        if let Err(reason) = install(base, base.snapshot.clone(), Extras::default(), None) {
            diag::note(format!("NRO2 restore failed: {reason}"));
            return;
        }
        ACTIVE.store(0, Ordering::Release);
        diag::note(format!("NRO2 Live {active} restored base"));
    }
    let Some(next) = PENDING.try_lock().and_then(|mut slot| slot.take()) else {
        return;
    };
    if next.client != current || !tcp::has_client() || tcp::client_id() != current {
        return;
    }
    let error = match install(base, next.snapshot, next.extras, Some(next.families)) {
        Ok(()) => {
            ACTIVE.store(current, Ordering::Release);
            diag::note(format!("NRO2 Live applied {current}/{}", next.generation));
            None
        }
        Err(reason) => Some(reason.to_owned()),
    };
    report(current, next.generation, error, &next.overrides);
}
