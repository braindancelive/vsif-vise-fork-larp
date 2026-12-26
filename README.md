# VISF Native VISE 0.1.25-native.5

> **18+ only.** This mod contains explicit sexual content between fictional
> adults and refuses characters the game marks as minors. Do not use it where
> such content is unlawful or unwelcome.

> [!IMPORTANT]
> **Animation packs are required for scenes and are not included.**
> Already have working packs? Keep them. For a fresh install, use packs you have permission to use.
> [Download the Windows pack importer](https://raw.githubusercontent.com/braindancelive/vsif-vise-fork-larp/main/tools/Import-VISFPacks.ps1) (save as `Import-VISFPacks.ps1`).
> Close the game, right-click the script and choose **Run with PowerShell**. Select your LARP folder, then an extracted VISF distribution, old installation or packs folder.
> It copies standard packs into `<LARP>\mods\intimacy\packs`, skips existing folders and leaves the originals in place. It does not download assets. Nested or unusual filenames may require manual installation.

This is the privately adapted native VISE build of **VISF**, based on
FrouDump **VISF-VISE-Port 1.0.0** (`af871cb1`) and fxceless **VISF
v0.1.25-wip** (`0cc2b84e`). It targets GTA VI **1.0.2.1**, LARP/LarpMoreBetter,
and native **VISE 0.9.10**.

It is a normal VISE ABI-1.10 plugin. It does **not** need VODKA, BBC Mods,
BBCVIHook, Custom Radio, its own XInput proxy, a replacement `xinput1_4.dll`,
or a second DLL loader.

The release also includes an optional, separately compiled VISE companion:
`plugins\visf-automode.asi`. It waits in READY on each scene; `\` starts/pauses/
resumes timed compatible-animation cycling, `;`/`'` select previous/next, mouse
moves the orbit camera, right Ctrl toggles its hidden-by-default panel, and
Backspace exits immediately. See
[`docs/AUTOMODE.md`](docs/AUTOMODE.md). Both `.asi` files belong in the active
VISE `plugins` directory; neither replaces VISE or its XInput proxy.

## What is verified

- Windows x64 release build succeeds with the static MSVC runtime.
- The DLL exports only `vise_plugin_init` and `vise_plugin_shutdown`.
- The compiled DLL imports only Windows system modules.
- VISE 1.10 C/Rust structure sizes and offsets match the exact `v0.9.10` tag.
- An offline host harness confirms metadata, old-ABI refusal, missing
  `target_image` refusal, unsupported game-build refusal, host logging, and
  shutdown without loading a game.
- Existing upstream fork unit tests pass (5 root, 23 payload before native
  additions; 27 final payload tests including four native-bridge tests).

**Not verified:** actual LARP startup, hook installation in the game process,
scene playback, phone tiles, pause settings, input, save behavior, or
coexistence with other live mods. Those require your manual runtime test.

## Manual installation

These are the stock VISE paths for the documented `LARP\bin\larp.exe` layout.
This development task did not inspect your installed tree. Use the folder that
actually owns your active `vise_core.dll`; never copy the files to two loaders.

1. Exit GTA VI/LARP completely.
2. Remove or rename any earlier `visf.dll` and `bbc_mods.dll` VISF copies.
   Leave VISE's own `xinput1_4.dll`, `vise_core.dll`, `vise-luau.asi`, and all
   other mods alone.
3. Copy **`plugins\visf.asi`** and **`plugins\visf-automode.asi`** from the release ZIP to:

   ```text
   <LARP>\bin\plugins\visf.asi
   <LARP>\bin\plugins\visf-automode.asi
   ```

4. Merge keys from `config\mods.ini.fragment` into **`<LARP>\mods.ini`**.
   Do not overwrite an existing `mods.ini`. The fragment's header explains how
   to avoid duplicate keys; the upstream parser uses the first occurrence.
   `intimacy.pause_menu = 1` is especially important with VISE's pause hooks.
5. Launch through LARP with native VISE 0.9.10.

No other file is required for the plugin to initialize. The ZIP intentionally
does not contain animation packs or portraits because the upstream fork says
their licenses are unconfirmed. With no authorized packs supplied, VISF can
initialize and show settings/phone integration, but a scene cannot start.

To supply authorized animation packs yourself, place their folders at:

```text
<LARP>\mods\intimacy\packs\<pack-name>\pack.json
<LARP>\mods\intimacy\packs\<pack-name>\*.panim
```

All packs found there are loaded. Do not place game files in `packs`.

The ZIP keeps `visf.asi` under `plugins\` specifically so aVIary's
**Settings > Sources > GitHub repository** importer guesses a VISE plugin
destination (`{exe}/plugins/visf.asi`) instead of putting it in the build's
generic `mods` folder. aVIary does
not merge the bundled `config\mods.ini.fragment`; add those keys to `mods.ini`
yourself. The curated official aVIary registry can describe merge-only `ini`
keys and workspace `{mods}/intimacy/packs` precisely after review, whereas an
unchecked GitHub source cannot.

## Expected diagnostics

In `<LARP>\logs\vise.log` (or the log path configured by VISE), look for:

```text
loaded plugin 'visf.asi'
VISF Native VISE 0.1.25-native.5: init (host ABI 1.10)
VISF Native VISE 0.1.25-native.5: loaded dormant; no hooks placed
```

The bundled fragment deliberately starts with `intimacy.enabled = 0`. Confirm
that VISE Menu and your phone tiles load unchanged, then set it to `1` and
restart to activate VISF. When enabled, success reads `ready; gameplay hooks
N/N, settings=ready`.

Detailed native diagnostics are written to `<LARP>\logs\visf.log`, including:

- `native VISE init target: build=1.0.2.1 ...`
- `native VISE dependency discovery: ...`
- `native VISE dormant: intimacy.enabled is off; zero hooks and zero UI hooks placed`
- `native VISE gameplay initialization: entry_check=true, hooks=N/N...`
- `native VISE UI registration: ...`
- `native VISE phone bridge: ...`
- `intimacy/vise_phone: ...` lines emitted lazily when the phone UI is probed.

If VISE reports `VISF Native VISE: initialization failed: ...`, the bridge has
refused initialization rather than guessing at an unknown game build. No
unsupported pre-title callback is exported by this release.

## Configuration

Settings live in `<LARP>\mods.ini` as `intimacy.*` keys and are also editable
under **Pause > VISF Settings** when that page registers successfully. The
fragment enables the fork's main options, leaves the optional VISE Pester
portrait replacement off because the portrait assets are excluded, and keeps
every non-VISF configuration line untouched.

## Manual uninstallation and rollback

1. Exit the game.
2. Delete `<LARP>\bin\plugins\visf.asi`.
3. In `<LARP>\mods.ini`, remove only the `intimacy.*` lines you added/changed.
   Keep all other mods' settings. If you replaced an existing file, restore its
   backup.
4. Restore any previous VISF build separately if desired. Do not copy this
   native build under the old `bbc_mods.dll` name or into `BBCVIHook`.

No save data, launcher configuration, or aVIary configuration is modified by
this project.

## Documentation

- [`docs/COMPATIBILITY.md`](docs/COMPATIBILITY.md) - Phase 1 source comparison,
  VISE 0.9.5 to 0.9.10 differences, failure analysis, modlist interactions.
- [`docs/TESTING.md`](docs/TESTING.md) - completed checks and manual runtime
  checklist.
- [`docs/AUTOMODE.md`](docs/AUTOMODE.md) - Auto Mode MVP controls, config,
  safety lease, and limits.
- [`docs/UPSTREAM_PORT_README.md`](docs/UPSTREAM_PORT_README.md) - preserved
  FrouDump port README for upstream context.
- [`CREDITS.md`](CREDITS.md) - authors and asset provenance.
- [`CHANGELOG.md`](CHANGELOG.md) - native adaptation changes.

## Quiet HUD

Press **Pause/Break** outside scenes while gameplay is active to hide or restore VISF prompts, the scene panel and feed notifications. A two-second confirmation shows the new state. HUD visibility resets on restart. Auto Mode keeps its own controls, including backslash for playback. Gameplay and job timers continue while muted.

## Source build

On Windows with Rust MSVC and Visual Studio Build Tools:

```powershell
git clone --depth 1 --branch v0.9.10 https://github.com/letilav0/VISE.git reference/vise-0.9.10
.\tools\build-release.ps1
```

The script compiles offline only when crates are already cached/vendored;
otherwise Cargo fetches the exact lockfile versions normally. It builds
payload, runs its release unit tests, creates the release layout, runs ABI and
host handshake checks when the reference headers are present, and writes a
ZIP under `dist`.

License: GPL-3.0-or-later for code; asset exclusions and third-party license
texts are in `THIRD-PARTY-NOTICES.md` and `THIRD-PARTY-LICENSES.txt`.
