//! Native VISE plugin for **VISF (VI Sex Framework — WIP)** + Mod Settings.
//!
//! VISE 0.9.10 loads native plugins through `vise_plugin_init` after matching GTA VI 1.0.2.1.
//! This build installs VISF from that supported callback, using VISE's `target_image` result.
//! It has no runner IAT hook, no game-entry trampoline and no `bbc_mod_init` loader protocol.

#[cfg(test)]
mod double_load;
#[cfg(test)]
mod pause_menu_tests;
pub(crate) mod larp_loader;
mod native_vise;

#[unsafe(no_mangle)]
pub extern "C" fn visf_get_automation_api_v1() -> *const std::ffi::c_void {
    intimacy::automation::api()
}

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::AtomicUsize;

static INIT_ONCE: Once = Once::new();
static LOG_ONCE: Once = Once::new();

fn detour_check_bridge(target: usize, entry: &[u8]) -> Result<(), String> {
    // SAFETY: the callers pass function entries inside the mapped title.
    unsafe { larp_loader::can_detour(target, entry) }
}

fn detour_bridge(
    target: usize,
    entry: &[u8],
    rip_rel: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    // SAFETY: called before the title starts executing.
    unsafe { larp_loader::detour(target, entry, rip_rel, hook, original) }
}

fn log_path() -> PathBuf {
    let log_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .map(|d| {
            if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                d.parent().map(PathBuf::from).unwrap_or(d)
            } else {
                d
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
        .join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    log_dir.join("visf.log")
}

pub(crate) fn init_logging() {
    LOG_ONCE.call_once(|| {
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(true);
        if let Ok(file) = options.open(log_path()) {
            let _ = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_target(false)
                .with_writer(std::sync::Mutex::new(file))
                .try_init();
        }
    });
}

/// Installs VISF after VISE has supplied a matched target image. Kept crate-private: no
/// standalone loader may call it before VISE's own lifecycle has started.
pub(crate) fn initialize_for_vise(
    base: usize,
    tls_index: u32,
    trigger: &'static str,
) -> Result<native_vise::StartupReport, String> {
    INIT_ONCE.call_once(|| {
        init_logging();
        tracing::info!(
            "VISF (VI Sex Framework) v{} native VISE initialization ({trigger}, base={base:#x}, \
             tls_index={tls_index:#x})",
            env!("CARGO_PKG_VERSION")
        );
        bbc_mods::host::set_detour(detour_bridge);
        bbc_mods::host::set_detour_check(detour_check_bridge);
        bbc_mods::host::set_title_tls_index(tls_index);
    });
    native_vise::run_initialization(|| {
        let dependencies =
            native_vise::dependency_summary(&["vise_core.dll", "vise-luau.asi", "xinput1_4.dll"]);
        tracing::info!("native VISE dependency discovery: {dependencies}");
        tracing::info!(
            "native VISE startup: standalone IAT hook=disabled, game-entry hook=disabled, \
             bbc_mod_init=absent"
        );

        let env_enabled = std::env::var_os("BBC_MOD_INTIMACY").map(|v| {
            let v = v.to_string_lossy();
            v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true")
        });
        let configured_enabled = env_enabled.unwrap_or_else(|| {
            bbc_mods::switches::configured_bool("intimacy.enabled").unwrap_or(false)
        });
        if !configured_enabled {
            tracing::info!(
                "native VISE dormant: intimacy.enabled is off; zero hooks and zero UI hooks placed"
            );
            return Ok(native_vise::StartupReport {
                total_hooks: 0,
                placed_hooks: 0,
                settings_ready: false,
                dormant: true,
            });
        }

        let report = intimacy::install(base);
        tracing::info!(
            "native VISE gameplay initialization: entry_check={}, hooks={}/{}, enabled={}",
            report.entry_check_ok,
            report.placed_hooks,
            report.total_hooks,
            report.enabled
        );
        if !report.entry_check_ok {
            intimacy::force_disable();
            return Err(
                "GTA VI 1.0.2.1 handler verification failed; no VISF gameplay hooks were placed"
                    .to_owned(),
            );
        }
        if report.placed_hooks != report.total_hooks {
            intimacy::force_disable();
            return Err(format!(
                "VISF gameplay hooks incomplete ({}/{} placed); VISF was disabled",
                report.placed_hooks, report.total_hooks
            ));
        }

        let settings_ready = bbc_mods::pause_entries::install_for_vise(base);
        if settings_ready {
            tracing::info!("native VISE UI registration: VISF native settings page installed");
        } else {
            tracing::warn!(
                "native VISE UI registration: VISF native settings page unavailable; gameplay \
                 and phone integration remain available (set intimacy.pause_menu = 1 for \
                 VISE-compatible pause chaining)"
            );
        }

        let ui = native_vise::phone_bridge_summary();
        tracing::info!("native VISE phone bridge: {ui}");
        Ok(native_vise::StartupReport {
            total_hooks: report.total_hooks,
            placed_hooks: report.placed_hooks,
            settings_ready,
            dormant: false,
        })
    })
}
