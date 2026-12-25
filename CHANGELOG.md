# Changelog

All changes specific to this native VISE adaptation are recorded here. The
original fork history is preserved in `docs/UPSTREAM_PORT_CHANGES.md`.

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
