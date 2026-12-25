# Changes from the original

Version **1.0.0**, 2026-12-22.

This is a modified version of VISF `v0.1.25-wip` (commit `0cc2b84e7786a29900968e08cdf11bfa5c71e434`, 2026-12-21). All the changes were made on **2026-12-22**. In the code, comments that start with "Fork:" mark them. The switches are off by default unless it says otherwise.

## Starting next to other mods
- VISF starts when another mod, such as Custom Radio, has already hooked the game's text function. It only stops if another copy of VISF is loaded. (`payload/src/double_load.rs`, new; `payload/src/self_bootstrap.rs`)
- The log starts when the DLL is loaded and says each step. (`payload/src/lib.rs`)
- With VISE, Pester, Fappages and Strangers are registered in its phone pages. Without VISE they work as before. (`vise_phone.rs`, new)
- `intimacy.pause_menu`: the settings page works even if other mods use the same menu. The page and its row are now called "VISF Settings". (`src/pause_entries.rs`, `src/native_screen.rs`, `src/host.rs`)
- Saving the settings only changes the lines you changed; comments, order and unknown keys stay. (`src/switches.rs`, `keybinds.rs`)
- A ready-to-use `mods.ini` is included in `release`. It turns VISF and the new options on.

## Animations
- The 15 animation packs of VISF `v0.1.25-wip` are included without changes, in `release/intimacy/packs`.

## Adults only (no switch)
- One check, closed by default, before every partner, flirt, undress and scene. (`adult.rs`, new)
- The one Pester profile whose model the game marks as a child's is never shown. In this repository its texts, outfit, body data and picture are also removed.

## Fixes (no switch)
- Clothes, hair and head come back after a scene. (`undress.rs`)
- The right stick turns the camera in Game Camera too. (`stick_look.rs`, new)

## New options
- `intimacy.focus_prompts` and `intimacy.focus_direct`: options on the person you focus, by keyboard and controller, and in a parked car. While an option is on screen, what its key or button does in the game is held back. After a scene in the seats both sit in them again. (`focus.rs`, `car_rows.rs`, `after_scene.rs`, new; `prompt.rs`)
- `intimacy.flirt_hold`: the person stands still during the talk. (`flirt.rs`)
- `intimacy.street_follow`: direct orders for people met on the street. (`street_follow.rs`, new)
- `intimacy.scene_prompts` and `intimacy.scene_panel`: the controls on screen during a scene, with your own keys or buttons. (`scene_prompts.rs`, `scene_panel.rs`, new)
- `intimacy.modal_names`: the person's name in the partner dialog. (`native_ui.rs`)
- `intimacy.pester_photos`: pictures and icons through VISE, without changing game files. (`photos.rs`, new)
- `intimacy.scene_refill`: health and special ability after a scene. (`after_scene.rs`)
- New keys, all of which can be changed: E, C and Shift on a focused person, Numpad `.` to fold the panel, and three controller buttons. (`keybinds.rs`, `gamepad.rs`)

## Tests
- A simulated game in memory and a simulated pause menu. (`sim.rs`, `payload/src/pause_menu_tests.rs`, new)

Smaller edits to connect all this are in `lib.rs`, `rva.rs`, `mandy_sink.rs`, `bootycall.rs`, `escort.rs`, `strip_club.rs`, `furniture.rs`, `fappages.rs`, `pester.rs`, `phone.rs`, `dualsense.rs`, `Cargo.toml` (all in `mods/intimacy`) and `payload/src/larp_loader.rs`. `loader` is unchanged.

Files without a folder above are in `mods/intimacy/src`. Prices and odds are the original's.
