# Changelog

All changes specific to this native VISE adaptation are recorded here. The
original fork history is preserved in `docs/UPSTREAM_PORT_CHANGES.md`.

## 0.1.25-native.5 - 2026-12-26

- Press Pause/Break outside scenes to toggle VISF prompts, scene panel and feed notifications. A two-second confirmation shows whether the HUD is on or off.
- Backslash remains available for Auto Mode. Existing settings need no changes.

## 0.1.25-native.4 - 2026-12-25

### Changed

- Auto Mode no longer autostarts on scene entry. Every scene waits in READY.
- `\` is the explicit play/start, pause, and resume toggle.
- `;` selects the previous compatible scene/stage and `'` selects the next,
  whether Auto Play is ready, paused, or running.
- Removed the separate `F5` manual-skip-stage control.
- Moved the hidden-by-default status-panel toggle from commonly used `F1` to
  right Ctrl (`RCONTROL`). Backspace remains the end key.
- Automation API v2 adds a bounded previous-stage action alongside next.

## 0.1.25-native.3 - 2026-12-25

### Added

- Separate `visf-automode.asi` VISE companion implementing Auto Mode MVP:
  timed advancement across VISF-compatible stages/packs, configurable interval,
  pause/resume, manual skip, leased free-orbit mouse camera, hidden-by-default
  toggleable HUD, immediate Backspace exit, and stop on game interruption.
- Versioned `visf_get_automation_api_v1` export in VISF. It reports scene state
  and exposes bounded advance, heartbeat lease, end, and status actions.
- Renewable 500 ms render lease: Auto Mode suppresses VISF scene prompts/panel/
  toasts and forces orbit only while the companion keeps ticking. A companion
  failure automatically restores normal VISF presentation.
- `visf-automode.ini` fragment with interval and keyboard configuration.
- Offline Auto Mode harness covering API size/version, callback registration,
  hidden-by-default HUD, UI toggle, and unregister/shutdown.

## 0.1.25-native.2 - 2026-12-25

### Fixed

- Removed the Rust `OnceLock`/`catch_unwind` initialization-result wrapper that
  deadlocked inside `visf.asi` before dependency discovery or hook installation.
  VISE loads plugins synchronously on its core worker, so that deadlock stopped
  the worker and left VISE Menu unavailable and later phone apps unregistered.
- `vise_plugin_init` now calls the initialization body directly, exactly once,
  as required by the VISE 0.9.10 lifecycle.
- The plugin now stays completely dormant with zero gameplay and UI hooks when
  `intimacy.enabled` is off (or `BBC_MOD_INTIMACY` is false). Native VISE cannot
  be harmed by merely installing the plugin while it is disabled.
- When enabled, native VISE always uses the checked pause-menu chaining path;
  it no longer depends on a Vodka-era INI default.

### Verification

- Added `vise_valtarget_harness.cpp`, which reproduced the native.1 hang using
  an allocated dummy image and then confirmed native.2 progresses through
  dependency discovery and refuses hooks when dummy handler bytes do not match.
- Existing unit, ABI, and offline handshake suites are rerun for this build.

## 0.1.25-native.1 - 2026-12-25

### Changed

- Rebased the maintained working copy on FrouDump VISF-VISE-Port 1.0.0
  (`af871cb1d0c282b4215ad379ace5e5f4570c9248`), itself based on VISF
  `v0.1.25-wip` (`0cc2b84e7786a29900968e08cdf11bfa5c71e434`).
- Replaced the standalone `bbc_mods.dll` loader protocol with the VISE 0.9.10
  native plugin ABI 1.10: `vise_plugin_init` and `vise_plugin_shutdown`.
- `vise_plugin_init` now obtains the matched GTA VI image through VISE's
  `target_image` slot, validates build `1.0.2.1`, pins the plugin for process
  lifetime, and installs VISF's existing gameplay/settings code.
- Removed `DllMain` self-bootstrapping, the runner `LoadLibraryExW` IAT hook,
  the game-entry trampoline, `bbc_mod_init`, and sibling-DLL scanning.
- Removed the xInput proxy/legacy `loader` source and stale prebuilt `release`
  files from the maintained repository.
- Made the Rust DLL use the static MSVC runtime. The compiled mod imports only
  Windows system DLLs and has no `VSTI`/`VCRUNTIME` DLL companion.

### Added

- Size-tagged ABI checks for VISE 1.10, structured `vise.log` diagnostics, and
  detailed `logs\visf.log` phases for dependency discovery, target validation,
  hook placement, settings registration, phone bridge status, and failures.
- A process-lifetime module pin so VISE fault quarantine or unload cannot leave
  self-managed VISF detours pointing into unmapped memory.
- Install report from the intimacy module and a boolean registration result
  from the native settings module for honest initialization status.
- Offline ABI, host-contract, DLL export/import, unit, and packaging checks.
- `config/mods.ini.fragment`, which is a merge-only settings fragment and never
  replaces an existing `mods.ini`.

### Removed from release packaging

- Animation packs and Pester/app portraits are not included because the port's
  own `CREDITS.md` states that no explicit license was found for those assets.
  Users may supply packs they are authorized to use at the documented path.
- No proprietary game files, screenshots, binaries from third-party releases,
  installers, extra loaders, or unrelated mods are included.

### Not changed

- VISF gameplay, animation, phone, settings, keybind, and adult-model code is
  otherwise retained from FrouDump 1.0.0.
- No feature from VISF v0.1.26-wip through v0.1.33-wip was merged. Those tags
  add large new feature sets and assets; none is a standalone native-loader fix.

### Verification boundary

- Compile/static/offline checks pass as recorded in `docs/TESTING.md`.
- Runtime compatibility with the user's LARP/VISE process is deliberately
  unverified. This workspace did not access, launch, install into, or inject
  into the game.
