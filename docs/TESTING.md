# Verification and runtime test checklist

## Verified in this isolated workspace

1. Cloned all four requested source repositories. Inspected exact revisions
   listed in `COMPATIBILITY.md`.
2. Confirmed GPL-3.0-or-later for VISF code, MIT for VISE, and FrouDump's
   explicit warning that animation/portrait asset licenses are unconfirmed.
3. Inspected FrouDump's standalone `DllMain`/IAT/entry bootstrap and absence of
   VISE exports.
4. Confirmed `vise_plugin_start_early` is absent from exact tag v0.9.10. It is
   neither exported nor called by the released DLL.
5. Compiled `tools/check_vise_abi.cpp` against exact VISE 0.9.10 headers:
   target image 40 bytes, plugin info 56, full host 240, target_image offset
   96, game UI table 776/version 1, phone constants matching the Rust bridge.
6. Built payload with Rust 1.97.1 `x86_64-pc-windows-msvc`, release profile,
   static CRT. Dependencies/versions are locked by `payload/Cargo.lock`.
7. `dumpbin /exports`: exactly `vise_plugin_init` and `vise_plugin_shutdown`;
   `bbc_mod_init` and `vise_plugin_start_early` absent.
8. `dumpbin /dependents`: only Windows system modules; no `VCRUNTIME140.dll`
   or separate Rust runtime.
9. Root library tests: 5 passed.
10. Final payload tests: 27 passed, including four new native bridge tests
    (FFI layout, host compatibility, target validation, one-time init). Upstream
    23 payload tests continue to pass. The one upstream `dead_code` warning for
    `pack.rs::BoneTrack::sample` remains.
11. Intimacy module tests: 332 passed, 0 failed, 2 ignored by upstream design
    (one requires the Windows D3D11 software driver; one requires a local game
    directory). The full run exposed an off-by-one in the new test's offline
    clock; its production lease comparison was already correct and the fixed
    lease test passes independently. Those two ignored tests were not run
    because this task forbids game access.
12. Offline C++ VISE 1.10 host harness loaded the compiled DLL and verified
    exports, metadata, null args, ABI-1.9 refusal, missing-target refusal,
    unsupported-build refusal, host log callback, and shutdown.
13. The allocated dummy-target harness reproduced native.1 hanging before its
    initialization closure. Native.2 completes dormant initialization with
    status OK and zero hooks; enabled mode reaches handler verification and
    refuses the dummy bytes with zero hooks placed.
14. Release assembly is checked to contain no packs, portraits, screenshots,
    legacy loaders, prebuilt third-party DLLs, installers, or game files.
15. Auto Mode companion: offline C++ harness checks VISF's 56-byte automation
    API v2, callback registration through the VISE host table, HUD hidden by
    default, right-Ctrl toggling, tick/key handling, and clean unregister. Rust lease
    unit test verifies hidden/orbit overrides expire after 500 ms.

## Auto Mode runtime checklist

1. Start VISF disabled, then enabled; confirm the companion waits silently and
   does not disturb VISE Menu.
2. Start a scene with authorized packs. Confirm it begins cycling after the
   configured `transition_ms` and stays within compatible packs/stages.
3. Confirm a new scene remains READY and does not advance by itself.
   Press `\` to start. Verify right Ctrl shows the panel and hides it again. Confirm VISF's
   scene panel, prompts, and stage toasts are hidden while Auto Mode runs.
4. Move the mouse and wheel; verify free orbit yaw/pitch/zoom.
5. Press `\`: advancement pauses while animation/camera continue. Press `\`:
   it resumes with a fresh interval.
6. Press `;` and `'` while READY, paused, and running: exactly one compatible
   scene/stage moves backward/forward.
7. Press Backspace: scene exits immediately with outfits/camera restored.
8. During another scene, verify it is READY. Press `\` to start, then open VISE Menu or the game pause menu: automatic
   cycling stops. After resuming, it stays stopped until a new VISF scene.
9. Disable/remove only `visf-automode.asi`: VISF's normal prompts/panel/camera
   must return within about half a second without restarting.

No item in this section claims in-game execution.

## Runtime test checklist for the user

Use a current save backup and test with a minimal native VISE profile first if
practical.

### A. Load and diagnostics

1. Confirm only VISE owns `xinput1_4.dll`; remove other VISF `visf.dll` and
   `bbc_mods.dll` copies. Leave `vise-luau.asi` and the listed mods installed.
2. Install `visf.asi` only at the active VISE `plugins` path and merge the
   `intimacy.*` fragment into the active `mods.ini`.
3. Start LARP. Capture `logs\vise.log` and `logs\visf.log` immediately.
4. Expected `vise.log`: plugin loaded, `init (host ABI 1.10)`, then either
   `ready; gameplay hooks N/N, settings=ready`
   (or `settings=unavailable`), or one explicit refusal.
5. Expected `visf.log`: target build `1.0.2.1`, dependency discovery, hook count,
   UI registration, phone bridge line. Record exact `N/N`.
6. If initialization fails, stop before entering gameplay and return both logs;
   do not workaround by enabling a second loader.

### B. Pause/settings and existing pause mods

1. Open pause menu with the full listed modlist. Confirm VISE Plugins/settings,
   Enhanced Save Manager, Hideout, Mission Replay and VISF rows are reachable.
2. Open VISF Settings, change one harmless option, back out, reopen, and confirm
   navigation/focus returns correctly.
3. Exit/reopen pause several times and switch controller/mouse/keyboard focus.
4. Change a setting, exit game, verify only that `mods.ini` value changed and
   comments/other mods' keys stayed intact.

### C. Phone and relationship/input overlap

1. Open phone with VISF enabled and confirm Fappages/Pester/Strangers occupy
   real VISE pages next to Real Garages/other apps. Scroll every page; no tile
   should vanish or open on focus.
2. Trigger/swipe a few tiles to ensure VISF presses are consumed once.
3. With Swipe/Leonida Local/etc., focus prompts near a partner and pedestrian;
   confirm E/C/Shift/controller bindings do not trigger game/Swipe actions at
   the same time.
4. With `pester_photos=0`, confirm phone falls back without errors. If you
   later supply authorized portraits, retest that option.

### D. Authorized animation packs

1. If you supply packs you are authorized to use, place them under
   `<LARP>\mods\intimacy\packs\<pack>\pack.json` plus `.panim` files.
2. Restart and verify `visf.log` reports the expected pack count (15 for the
   original v0.1.25 set).
3. Start one scene on foot, one in a bed/furniture, one in a parked car.
   Exercise stage next/previous, camera change, end scene, outfit restoration,
   and `intimacy.scene_refill`.
4. Confirm no crashes with Dynamic Weather, VI Interiors, Boatworks, or
   VICEHUSTLING active; capture the faulting module/RVA from `vise.log` if any.

### E. Wider modlist and shutdown

1. Play across character switch, save/reload, mission start/end, travel,
   safehouse/interior transition, weather change, boat/garage access, and a
   short VICEHUSTLING activity.
2. Check for frame spikes or stuck pause/input state after closing VISF.
3. Exit normally. Since VISF detours are process-lifetime by design, exit
   cleanly should not need plugin unloading.
4. Uninstall by deleting only `visf.asi` and removing its `intimacy.*` keys;
   verify VISE and all unrelated mods still launch.

Report: LARP/VISE versions, exact logs, crash dump/module, changed setting,
active packs, and reproduction steps.
