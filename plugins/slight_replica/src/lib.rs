#![feature(proc_macro_hygiene)]
// The replica intentionally retains framework-compatible facade APIs that this standalone plugin
// does not call directly. They are documented and audited in AUDIT.md.
#![allow(dead_code)]

#[cfg(all(feature = "standalone-probe", feature = "standalone-runtime"))]
compile_error!("choose one standalone mode");

#[cfg(any(feature = "nro2-live", feature = "nro2-trace"))]
mod nro2_fixture;
#[cfg(all(feature = "nro2-live", any(feature = "standalone-runtime", feature = "standalone-probe")))]
compile_error!("Build the Live host separately from the autonomous probes");

mod rust_extender;
mod slight;
#[cfg(any(feature = "standalone-probe", feature = "standalone-runtime"))]
mod standalone_probe;
#[cfg(feature = "nro2-trace")]
use standalone_probe::nro2;
#[cfg(all(feature = "nro2-trace", feature = "standalone-source-effects"))]
compile_error!("NRO2 fixtures cannot register structural ACMD");
#[cfg(feature = "standalone-source-effects")]
mod standalone_effects {
    include!(env!("VISIONARY_STANDALONE_SOURCE"));
}

pub const PLUGIN_VERSION: &str = "0.1.0-slight-replica";

/// Jorge entry — `smashline_install` @ 71000013d0.
#[skyline::main(name = "_effect_viewer")]
pub fn smashline_install() {
    skyline::println!("[SLight] Start preinstall");
    slight::smash_utils::ensure_slight_dirs();
    #[cfg(not(feature = "nro2-trace"))]
    slight::diag::start_session();
    #[cfg(any(feature = "standalone-probe", feature = "standalone-runtime"))]
    let snapshot = match standalone_probe::prepare() {
        Ok(snapshot) => snapshot,
        Err(error) => {
            skyline::println!("[Visionary standalone] Refused: {error}");
            return;
        }
    };
    #[cfg(feature = "nro2-trace")]
    if !nro2::install_here() { return; }
    // The disabled set belongs in the boot log, not diag.txt: diag only flushes from the
    // per-frame driver, so a boot that never reaches a match leaves no other record of which
    // subsystems this run actually installed.
    let _ = std::fs::write(
        format!("{}/effect_viewer_boot.txt", slight::smash_utils::ERROR_LOGS),
        format!(
            "lib_effect_viewer v{PLUGIN_VERSION}\nbuild={}\ndisabled={}\n",
            slight::effect_viewer::live_eff::BUILD_TAG,
            slight::smash_utils::disabled_subsystems(),
        ),
    );

    #[cfg(feature = "nro2-live")]
    if !slight::hitbox_viewer::nro2_live::is_host() { return; }
    slight::effect_viewer::install_hooks();
    if !slight::smash_utils::subsystem_disabled("agent") {
        slight::agent_extender::install();
    }
    if !slight::smash_utils::subsystem_disabled("systems") {
        slight::main_smash::install_all();
        slight::jab_cancel::install();
        slight::wavedash_edge::install();
        slight::ledge_hogging::install();
        if !slight::smash_utils::subsystem_disabled("traits") {
            slight::fighter_traits::install();
        }
    }

    #[cfg(any(feature = "standalone-probe", feature = "standalone-runtime"))]
    if !standalone_probe::apply(snapshot) { return; }
    #[cfg(feature = "nro2-trace")]
    nro2::ready();
    #[cfg(feature = "nro2-live")]
    slight::hitbox_viewer::nro2_live::ready();
    #[cfg(feature = "standalone-source-effects")]
    standalone_effects::install();

    skyline::println!(
        "[SLight] Mod powered using the SLight framework by Jorge Rico Vivas (replica v{PLUGIN_VERSION})"
    );
}
