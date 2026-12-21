//! The socket worker prepares complete generations. Only the game driver publishes them.
use super::{compose, Snapshot};
use crate::rust_extender::net::simple_server as tcp;
use crate::slight::{diag, effect_viewer::{control_rules, spawn_rules}, fighter_traits, hitbox_viewer,
    hurtbox_geometry, jab_cancel, recovery_trace, wavedash_edge};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::{OnceLock, atomic::{AtomicU64, Ordering}};

struct Base {
    registry: compose::Registry,
    rules: Value,
    snapshot: Snapshot,
}

#[derive(Default, serde::Deserialize)]
struct Extras {
    trait_rules: Vec<fighter_traits::TraitRule>,
    hurtbox_geometry_rules_scoped: Vec<hurtbox_geometry::GeometryRule>,
    effect_control_rules_scoped: Vec<control_rules::ControlRule>,
}

struct Update {
    client: u64,
    generation: u64,
    snapshot: Snapshot,
    extras: Extras,
}

static BASE: OnceLock<Base> = OnceLock::new();
static PENDING: Mutex<Option<Update>> = Mutex::new(None);
static ACTIVE: AtomicU64 = AtomicU64::new(0);

pub(super) fn seal(registry: compose::Registry, pending: Option<Snapshot>) {
    let rules = if pending.is_some() {
        registry.plan().map(|p| p.0).unwrap_or_else(|_| compose::empty())
    } else { compose::empty() };
    let snapshot = pending.unwrap_or_else(|| Snapshot {
        format_version: 1, game_version: "13.0.5".into(), hitbox_rules_scoped: vec![],
        cancel_rules_scoped: vec![], recovery_rules_scoped: vec![], spawn_rules_scoped: vec![], mechanics: None,
    });
    let _ = BASE.set(Base { registry, rules, snapshot });
}

fn report(client: u64, generation: u64, error: Option<String>) {
    if let Some(reason) = &error { diag::note(format!("NRO2 Live refused {client}/{generation}: {reason}")); }
    let ids = BASE.get().map(|base| base.registry.replaceable()).unwrap_or_default();
    tcp::queue(json!({"header":"Nro2Live","body":{"client":client,"generation":generation,
        "error":error,"installed":ids}}).to_string());
}

fn prepare(base: &Base, msg: &Value, client: u64, generation: u64) -> Result<Update,String> {
    let rules = &msg["rules"];
    let original = match &msg["replace"] {
        Value::String(id) => base.registry.without(id)?,
        Value::Null => base.rules.clone(),
        _ => return Err("invalid replacement ID".into()),
    };
    let defaults = json!(wavedash_edge::config::Snapshot::default());
    let combined = compose::preview(&original,rules,&defaults)?;
    let snapshot: Snapshot = serde_json::from_value(combined).map_err(|e| e.to_string())?;
    let extras: Extras = serde_json::from_value(rules.clone()).map_err(|e| e.to_string())?;
    let hits = &snapshot.hitbox_rules_scoped;
    if !hitbox_viewer::verified_runtime_hooks(hits)
        || snapshot.cancel_rules_scoped.iter().any(|r| !r.valid())
        || !recovery_trace::policy::valid_snapshot(&snapshot.recovery_rules_scoped)
        || !hurtbox_geometry::valid_snapshot(&extras.hurtbox_geometry_rules_scoped)
        || extras.trait_rules.len() > fighter_traits::ROW_COUNT
        || extras.trait_rules.iter().enumerate().any(|(i,r)| !r.valid()
            || extras.trait_rules[..i].iter().any(|other| other.fighter == r.fighter))
        || extras.effect_control_rules_scoped.len() > 4096
        || extras.effect_control_rules_scoped.iter().any(|r| r.fighter_kind.is_none_or(|k| k < 0)
            || !super::valid_scope(r.costume_slots.as_deref()))
    { return Err("invalid rules or unavailable hooks".into()); }
    hitbox_viewer::validate_standalone_movement(hits)?;
    Ok(Update {client,generation,snapshot,extras})
}

// A connection may finish its handshake before the first fighter seals the registry.
#[derive(Default)]
pub(crate) struct Receiver {
    session: compose::Session,
    waiting: Option<(u64,Value)>,
}

impl Receiver {
    pub fn receive(&mut self, raw: &str) {
        let client = tcp::client_id();
        if raw.len() > compose::MAX_BYTES {
            report(client,0,Some("Live snapshot exceeds 2 MiB".into()));
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(raw) else { return };
        let msg = &value["nro2_live"];
        if let Ok(generation) = self.session.accept(client,msg) {
            self.waiting = Some((generation,msg.clone()));
        }
    }

    pub fn service(&mut self) {
        let Some(base) = BASE.get() else { return };
        let Some((generation,msg)) = self.waiting.take() else { return };
        let client = tcp::client_id();
        match prepare(base,&msg,client,generation) {
            Ok(update) => {
                let mut next = Some(update);
                loop {
                    if let Some(mut slot) = PENDING.try_lock() {
                        std::mem::swap(&mut *slot,&mut next);
                        break;
                    }
                    std::thread::yield_now();
                }
            }
            Err(error) => report(client,generation,Some(error)),
        }
    }
}

fn install(snapshot: Snapshot, extras: Extras) -> Result<(), &'static str> {
    wavedash_edge::apply_standalone(snapshot.mechanics.unwrap_or_default())?;
    hitbox_viewer::set_rules(snapshot.hitbox_rules_scoped);
    jab_cancel::set_rules(snapshot.cancel_rules_scoped);
    recovery_trace::set_standalone_rules(snapshot.recovery_rules_scoped);
    spawn_rules::set_rules(snapshot.spawn_rules_scoped);
    control_rules::set_rules(extras.effect_control_rules_scoped);
    hurtbox_geometry::set_rules(extras.hurtbox_geometry_rules_scoped);
    fighter_traits::set_rules(extras.trait_rules);
    Ok(())
}

pub(crate) fn tick() {
    let Some(base) = BASE.get() else { return };
    let active = ACTIVE.load(Ordering::Acquire);
    let current = if tcp::has_client() { tcp::client_id() } else { 0 };
    if active != 0 && active != current {
        if let Err(reason) = install(base.snapshot.clone(),Extras::default()) {
            diag::note(format!("NRO2 restore failed: {reason}"));
            return;
        }
        ACTIVE.store(0,Ordering::Release);
        diag::note(format!("NRO2 Live {active} restored base"));
    }
    let Some(next) = PENDING.try_lock().and_then(|mut slot| slot.take()) else { return };
    if next.client != current || !tcp::has_client() || tcp::client_id() != current { return; }
    let error = match install(next.snapshot,next.extras) {
        Ok(()) => {
            ACTIVE.store(current,Ordering::Release);
            diag::note(format!("NRO2 Live applied {current}/{}",next.generation));
            None
        }
        Err(reason) => Some(reason.to_owned()),
    };
    report(current,next.generation,error);
}
