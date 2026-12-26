//! Only loaded modules register. Never search the SD for other mods.
use super::{apply, compose::{priorities, Registry, MAX_BYTES}, validate, Snapshot};
use crate::slight::{diag, hitbox_viewer};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

type Enable = extern "C" fn();
type Register = unsafe extern "C" fn(*const u8, usize, Option<Enable>) -> usize;
static CLOSED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static BOOT: Mutex<Option<Boot>> = Mutex::new(None);

#[derive(Default)]
struct Boot {
    registry: Registry,
    pending: Option<Snapshot>,
    #[cfg(feature = "shared-live")]
    rules: Option<serde_json::Value>,
    scripts: Vec<(String, Enable)>,
    notes: Vec<String>,
    packages: Vec<(String, String)>,
    choices: Vec<priorities::Choice>,
    targets: std::collections::BTreeMap<String, String>,
    warnings: Vec<String>,
    failure: Option<String>,
}

fn token() -> usize { std::ptr::addr_of!(CLOSED) as usize }

pub(crate) fn enabled() -> bool { ENABLED.load(Ordering::Acquire) }
extern "C" fn enable() { ENABLED.store(true, Ordering::Release); }

impl Boot {
    fn add(&mut self, raw: &[u8], callback: Option<Enable>) -> Result<bool, String> {
        let package: serde_json::Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
        let hybrid = package["scripts"].as_str().is_some_and(|s| !s.is_empty());
        if hybrid != callback.is_some() { return Err("invalid script capability".into()); }
        let snapshot = validate(&package["rules"].to_string(), hybrid)?;
        if !hitbox_viewer::verified_runtime_hooks(&snapshot.hitbox_rules_scoped) {
            return Err("required sound, rate, hitlag or hitstun hook unavailable".into());
        }
        let id = package["id"].as_str().ok_or("missing ID")?.to_owned();
        let label = package["name"].as_str().unwrap_or("Unnamed mod").chars()
            .filter(|c| !c.is_control() && *c != '<').take(72).collect::<String>();
        let targets = package["targets"].as_object().cloned().unwrap_or_default();
        let revision = package["revision"].as_str().unwrap_or("?").chars().take(10).collect::<String>();
        let message = self.registry.insert(package, raw.len())?;
        diag::note(format!("NRO2 {message}"));
        let package = format!("{label} [{} / {revision}]{}", &id[..8], if hybrid { " · ACMD" } else { "" });
        if message.starts_with("registered ") {
            self.packages.push((id.clone(),package));
            for (key, target) in targets {
                if self.targets.len() >= 4096 { break; }
                if let Some(name) = target.as_str().filter(|s| s.len() <= 120 && !s.contains('<')) {
                    self.targets.entry(key).or_insert_with(|| name.to_owned());
                }
            }
        } else if self.warnings.len() < 64 {
            self.warnings.push(format!("{package}: {message}. Keep only one copy of this mod."));
        }
        let install = callback.is_some() && self.registry.scripts_enabled(&id)
            && !self.scripts.iter().any(|(registered, _)| registered == &id);
        // Register guarded scripts now, but enable them only after a successful
        // publication. Later arrivals can resolve an intermediate conflict.
        if let Some(cb) = callback.filter(|_| install) { self.scripts.push((id, cb)); }
        self.failure = self.rebuild().err();
        if let Some(error) = &self.failure {
            diag::note(format!("NRO2 generation refused: {error}"));
        }
        Ok(install)
    }

    fn discard_candidate(&mut self) {
        self.pending = None;
        #[cfg(feature = "shared-live")]
        { self.rules = None; }
        self.notes.clear();
        self.choices.clear();
    }

    fn rebuild(&mut self) -> Result<(), String> {
        self.discard_candidate();
        let (rules, notes, choices) = self.registry.plan_report()?;
        self.choices = choices;
        self.notes = notes;
        let scripts = self.scripts.iter().any(|(id, _)| self.registry.scripts_enabled(id));
        self.pending = Some(validate(&rules.to_string(), scripts)?);
        #[cfg(feature = "shared-live")]
        { self.rules = Some(rules); }
        Ok(())
    }
}

// Contract: static bytes valid for the duration of this call. Hybrid modules
// stay loaded until exit. Their only retained callback sets a local atomic flag.
#[no_mangle]
pub unsafe extern "C" fn visionary_register_v1(data: *const u8, len: usize, cb: Option<Enable>) -> usize {
    if data.is_null() && len == 0 { return token(); }
    if data.is_null() || len == 0 || len > MAX_BYTES { return 0; }
    let Some(mut state) = BOOT.try_lock() else { return 0 };
    if CLOSED.load(Ordering::Acquire) {
        diag::note("NRO2 late package refused, restart required");
        return 0;
    }
    let boot = state.get_or_insert_with(|| {
        let mut boot = Boot::default();
        let path = format!("sd:/{}", priorities::FILE);
        match priorities::read(std::path::Path::new(&path)) {
            Ok(saved) => boot.registry.priorities = saved,
            Err(e) => {
                let warning = format!("Ignoring unreadable priorities: {e}");
                diag::note(&warning);
                boot.warnings.push(warning);
            }
        }
        boot
    });
    match boot.add(std::slice::from_raw_parts(data, len), cb) {
        Ok(true) => 2,
        Ok(false) => 1,
        Err(error) => {
            if boot.registry.overflowed() {
                boot.discard_candidate();
                boot.failure = Some(error.clone());
            }
            if boot.warnings.len() < 64 { boot.warnings.push(format!("Package refused: {error}")); }
            diag::note(format!("NRO2 refused: {error}"));
            0
        }
    }
}

#[cfg(not(feature = "shared-live"))]
fn submit(register: Register) {
    let cb = cfg!(feature = "standalone-source-effects").then_some(enable as Enable);
    let status = unsafe { register(super::RULES_JSON.as_ptr(), super::RULES_JSON.len(), cb) };
    if status == 0 { skyline::println!("[Visionary] shared registration refused"); }
    #[cfg(feature = "standalone-source-effects")]
    if status == 2 { crate::standalone_effects::install(); }
}

pub(crate) fn owner() -> bool {
    if !super::ver::is_13_0_5() || ["hitbox", "agent", "systems", "movementtrial"]
        .iter().any(|name| super::smash_utils::subsystem_disabled(name)) {
        skyline::println!("[Visionary] shared runtime requires Smash 13.0.5 and enabled core hooks");
        return false;
    }
    let mut address = 0usize;
    let rc = unsafe {
        skyline::nn::ro::LookupSymbol(&mut address, b"visionary_register_v1\0".as_ptr().cast())
    };
    if rc != 0 || address == 0 {
        skyline::println!("[Visionary] shared endpoint unavailable");
        return false;
    }
    let register: Register = unsafe { std::mem::transmute(address) };
    let owner = unsafe { register(std::ptr::null(), 0, None) };
    if owner == token() { return true; }
    #[cfg(feature = "shared-live")]
    skyline::println!("[Visionary] Live unavailable: another runtime already owns the hooks");
    #[cfg(not(feature = "shared-live"))]
    if owner != 0 { submit(register); }
    false
}

pub(crate) fn start() {
    diag::note(format!("NRO2 owner={:#x}", token()));
    diag::note(super::compose::PHASE_ENGINE);
    super::validation::start();
    #[cfg(not(feature = "shared-live"))]
    submit(visionary_register_v1);
}

// Seal exactly once on the existing game-thread driver. No timers or disk scans.
pub(crate) fn publish() {
    if CLOSED.load(Ordering::Acquire) { return; }
    let Some(mut state) = BOOT.try_lock() else { return };
    if CLOSED.swap(true, Ordering::AcqRel) { return; }
    let mut boot = state.take().unwrap_or_default();
    drop(state);
    let mut packages = Vec::new();
    for (id, package) in &boot.packages {
        let status = if boot.pending.is_none() { "not applied" } else { boot.registry.status(id) };
        let line = format!("{status} · {package}");
        diag::note(format!("Visionary mod: {line}"));
        packages.push(line);
    }
    for choice in &mut boot.choices {
        if let Some(word) = choice.target.split_whitespace().next() {
            let key = word.split(':').take(2).collect::<Vec<_>>().join(":");
            if let Some(label) = boot.targets.get(&key) {
                choice.target = choice.target.replacen(word,label,1);
            }
        }
        for (id, value) in &mut choice.options {
            if let Some((_, name)) = boot.packages.iter().find(|(owner,_)| owner == id) {
                *value = format!("{name} · {value}");
            }
        }
        diag::note(format!("NRO2 choice {} {:?} selected={:?}", choice.target,choice.options,choice.applied));
    }
    if let Some(error) = boot.failure.take() {
        boot.warnings.push(format!("No autonomous rules applied: {error}"));
    }
    if boot.pending.is_none() && !boot.packages.is_empty() {
        boot.warnings.push("Autonomous base unavailable. Check sd:/slight/diag.txt.".into());
    }
    for note in boot.notes.iter().take(128) {
        let mut line = note.chars().take(512).collect::<String>();
        for id in boot.registry.ids() { line = line.replace(id, &id[..8]); }
        for word in note.split_whitespace() {
            let key = word.split(':').take(2).collect::<Vec<_>>().join(":");
            if let Some(label) = boot.targets.get(&key) {
                line = line.replace(word, label);
            }
        }
        boot.warnings.push(line.replace("hitbox_rules_scoped", "attack / movement")
            .replace("cancel_rules_scoped", "cancel").replace("spawn_rules_scoped", "effect"));
    }
    if boot.notes.len() > 128 {
        boot.warnings.push(format!("{} more conflicts in sd:/slight/diag.txt", boot.notes.len()-128));
    }
    let callbacks: Vec<_> = boot.scripts.into_iter()
        .filter_map(|(id, cb)| boot.registry.scripts_enabled(&id).then_some(cb)).collect();
    for note in boot.notes { diag::note(format!("NRO2 {note}")); }
    let Some(snapshot) = boot.pending else {
        #[cfg(feature = "shared-live")]
        super::live::seal(Registry::default(), None, None, packages, boot.warnings, boot.choices);
        if cfg!(feature = "shared-live") { diag::note("NRO2 Live without autonomous rules"); }
        else { diag::note("NRO2 no valid generation"); }
        return;
    };
    let counts = (snapshot.hitbox_rules_scoped.len(), snapshot.cancel_rules_scoped.len(),
        snapshot.recovery_rules_scoped.len(), snapshot.spawn_rules_scoped.len());
    #[cfg(feature = "shared-live")]
    let base = snapshot.clone();
    if !apply(snapshot) {
        #[cfg(feature = "shared-live")]
        {
            boot.warnings.push("Autonomous rules could not be applied.".into());
            packages = boot.packages.iter().map(|(_,name)| format!("not applied · {name}")).collect();
            super::live::seal(Registry::default(), None, None, packages, boot.warnings, boot.choices);
        }
        return;
    }
    #[cfg(feature = "shared-live")]
    super::live::seal(boot.registry, boot.rules, Some(base), packages, boot.warnings, boot.choices);
    for enable in callbacks { enable(); }
    diag::note(format!("NRO2 published hits/cancels/recovery/spawns={counts:?}"));
}
