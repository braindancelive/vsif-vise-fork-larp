<p align="center">
  <img src="docs/images/logo-round.png" alt="VISF (VISE Compatible)" width="480">
</p>

> **18+ ONLY.** This mod contains explicit sexual content between fictional adults. Do not download it, use it or share it if you are under 18, or where such content is not allowed.

# VISF-VISE-Port 1.0.0

An unofficial fork of **[VISF (VI Sex Framework)](https://github.com/fxceless/VISF)** by fxceless, based on version [`v0.1.25-wip`](https://github.com/fxceless/VISF/tree/v0.1.25-wip) (commit `0cc2b84e7786a29900968e08cdf11bfa5c71e434`). It makes VISF start and work next to VISE and Custom Radio, and adds some optional features.

It is not made, checked or supported by the author of VISF. Please do not report problems with this fork there.

The mod only accepts adult characters: a check on the game's own data runs before every interaction and scene, and it has no switch.

- What changed: [CHANGES.md](CHANGES.md)
- Whose work this is: [CREDITS.md](CREDITS.md)
- License: [GPL-3.0-or-later](LICENSE) for the code. The pictures and the animations have their own notes in [CREDITS.md](CREDITS.md).

## What's new

- Works together with VISE and Custom Radio, with its own "VISF Settings" page in the pause menu.
- Hold aim on someone to choose an option from a list, with keyboard or controller.
- In a parked car, hold a button to choose the front or back seat.
- On-screen controls during a scene.
- Pester pictures and app icons on the phone (needs VISE).
- Health and special ability are refilled after a scene of 10 seconds or more.
- Fixed: clothes and hair come back after a scene, and the right stick moves the camera in Game Camera.
- Adults only: a check that is always on.

More detail is in [CHANGES.md](CHANGES.md). The options are on with the included `mods.ini`.

## Features

- Paired scenes for Jason and Lucia, together or with other adults: 142 positions in 15 animation packs, with smooth transitions and adjustable speed.
- Many places: beds, couches, chairs, tables, counters, walls and parked cars (front seat, back seat, hood, trunk and side).
- Meet people: as Jason, flirt on the street and in clubs, and invite them home.
- Phone apps: Pester (dating) and Fappages (escorts, or paying clients as Lucia), plus contacts and WhatUp! messages.
- Jack of Hearts job: work at the strip club as Lucia, with pole dances, tips and private dances.
- Street and apartment work as Lucia, with paying clients.
- Scene cameras: orbit, first person, close-up and the game camera.
- Move, rotate and adjust the scene while it plays.
- Body physics, facial expressions and voices.
- Outfits come back when the scene ends.
- Keyboard and controller support, with vibration, DualSense haptics over USB, and keys you can change.

Most of these features come from the original VISF by fxceless; they were not all tested in this fork. What this fork adds is in [CHANGES.md](CHANGES.md).

## Screenshots

The game is in Spanish in these pictures; the texts of the mod are in English. The pink frame marks what the mod adds. The other rows (SALUDAR, MOLESTAR, APACIGUAR, PROVOCAR) are the game's own. The titles and frames were added to the pictures afterwards.

| Someone you meet | Someone who is with you |
|---|---|
| ![The player in front of a woman in a parking lot. The framed options are Bold Invite Home on C and Smooth Flirt on E.](docs/images/focus-stranger.jpg) | ![The player with a companion. The framed options are Have Sex (Her Outfit) on C, Have Sex (Nude) on E and Send Home (hold) on Shift.](docs/images/focus-companion.jpg) |
| Hold aim with empty hands: **E** Smooth Flirt, **C** Bold Invite Home. | **E** or **C** to choose, hold **Shift** for one second to send her home. |

| Next to a parked car | In a parked car |
|---|---|
| ![The player and a companion beside a blue car. The framed options end in Car Side, and Send Home (hold) is on Shift.](docs/images/focus-car-side.jpg) | ![The player and a companion sitting in a parked car. The framed options are Use Front Seat on X and Use Backseat on R.](docs/images/car-seats.jpg) |
| The same options, for the spot beside you. | **X** front seat, **R** back seat. |

The car picture shows the original's prompts. With `intimacy.focus_direct`, which the included `mods.ini` turns on, they say "(hold)" and you hold the key for 3 seconds.

![The settings page: a list of keyboard and mouse keybinds on the left and the help text of the selected one on the right.](docs/images/settings.jpg)

**Pause > VISF Settings**: keys and options, with a help text for each one.

The first three pictures need `intimacy.focus_prompts` and `intimacy.focus_direct`, which the included `mods.ini` turns on; see [Installation](#installation).

## What you need

| | |
|---|---|
| Game version | 1.0.2.1. The addresses in the code are for that version only. |
| [VODKA](https://github.com/skuza-oss/vodka) | Needed. |
| [VISE](https://github.com/letilav0/VISE) | Recommended. Without it the scene panel and the Pester pictures are not shown and the phone apps use VISF's own tiles. |

**What was tested.** One person played this fork on one Windows PC: VODKA 0.9.0, VISE 0.9.5 and Custom Radio 1.9.2, with other mods loaded. The exact DLL in `release` had a short test in the game: the settings page, the options on a focused person, one scene and the Pester pictures. The longer test, with keyboard and with a controller, was done with the build before it. That build has the same code, except that 1.0.0 empties the data of one refused Pester profile, corrects two texts (the name in the log and one help line) and has no file paths inside. The automatic tests pass.

**What was not tested.** LARP, Linux, other versions of the game, VODKA, VISE or Custom Radio, and playing without VISE. Other mods may conflict.

## Installation

Close the game first. `VODKA` below is the folder with `vodka.exe`.

1. **Remove the original VISF DLL** (`bbc_mods.dll`), if you have it. Only one VISF can run. Do not delete `xinput1_4.dll` if you use VISE: VISE has a file with that name.
2. Copy `release\visf.dll` to `VODKA\mods\visf.dll`.
3. Copy `release\intimacy` into `VODKA\mods`, so that you have `VODKA\mods\intimacy\packs`, `VODKA\mods\intimacy\pester` and `VODKA\mods\intimacy\apps`. The animations are in `packs`; without them no scene can start.
4. Copy `release\mods.ini` next to `vodka.exe`. VODKA does not come with this file; it is made for this mod, and without it VISF stays off. **If you already have a `mods.ini`, do not replace it:** add these lines to it. If it already has some of them, change those, because only the first line of each key counts.

   This file turns on the options you see in the screenshots. To turn one off, put `0`, or change it in the game. The values without the file are in [Settings](#settings-modsini).

5. Start the game and open the pause menu. If you see **VISF Settings**, the mod is installed. If not, look at the log: `VODKA\logs\visf.log`.

**To uninstall**, delete `VODKA\mods\visf.dll`, and delete `VODKA\mods.ini` or, if other mods use it, only its `intimacy.` lines.

VISF's `Pester-UI-Patcher.exe` is not needed for the pictures if you use VISE and turn on `intimacy.pester_photos`.

## How to use it

1. Play as Jason, outside missions and with nobody following you. Walk up to an adult woman on the street or in a club, with empty hands (no weapon).
2. Hold aim on her from close by (right mouse button, or LT / L2). The options appear at the bottom right.
3. Keep aiming and choose:
   - **Smooth Flirt**: E, or D-pad right.
   - **Bold Invite Home**: C, or right stick click (R3).
4. She may say yes at once. If not, a short chat opens: pick the replies she likes to convince her. If she says no in the end, wait three minutes or try someone else.
5. If she says yes, she follows you. Aim at her again to see the new options.

You can change the keys in **Pause > VISF Settings**. All the controls are in [Controls](#controls).

## Settings (`mods.ini`)

`1` is on, `0` is off. These are the values when there is no `mods.ini` or it does not have the key. The `mods.ini` in `release` turns on `intimacy.enabled` and every on/off option of the first table.

Added by this fork:

| Key | Default | What it does |
|---|---|---|
| `intimacy.pause_menu` | 0 | Keeps the VISF Settings page when other mods use the pause menu too. Read when the game starts. |
| `intimacy.focus_prompts` | 0 | Options appear when you hold aim on someone with empty hands. |
| `intimacy.focus_direct` | 0 | Needs `focus_prompts`. The choices are the options themselves, on foot and in a parked car. Needed for the focus options with a controller. |
| `intimacy.flirt_hold` | 0 | The person stands still during the flirt talk. |
| `intimacy.street_follow` | 0 | People met on the street follow with direct orders. |
| `intimacy.scene_prompts` | 0 | Three on-screen controls during a scene. |
| `intimacy.scene_panel` | 0 | A panel with every control of the scene. Needs VISE. |
| `intimacy.scene_panel.controls` | `auto` | `auto`, `keyboard` or `controller`. |
| `intimacy.modal_names` | 0 | The partner dialog shows the person's name. |
| `intimacy.pester_photos` | 0 | Pester pictures and app icons through VISE. |
| `intimacy.scene_refill` | 0 | Fills health and the special ability after a scene of 10 seconds or more. |

From the original:

| Key | Default | | Key | Default |
|---|---|---|---|---|
| `intimacy.enabled` | 0 | | `intimacy.auto_undress` | 1 |
| `intimacy.strangers` | 0 | | `intimacy.erect_pose` | 1 |
| `intimacy.free_scene_movement` | 0 | | `intimacy.breast_physics` | 1 |
| `intimacy.flirt` | 1 | | `intimacy.butt_physics` | 1 |
| `intimacy.escort_dance` | 1 | | `intimacy.auto_size_align` | 1 |
| `intimacy.escort_solicit` | 1 | | `intimacy.scene_camera` | 1 |
| `intimacy.strip_club_job` | 1 | | `intimacy.scene_toasts` | 1 |
| `intimacy.mandy_sink` | 1 | | `intimacy.ds_triggers` | 1 |
| `intimacy.mandy_bootycall` | 1 | | `intimacy.partner_prompts` | 1 |
| `intimacy.safehouse_interactions` | 1 | | | |

`intimacy.strangers` saves a portrait taken from the game window. It stays on your PC, in the `strangers` folder.

## Controls

Defaults. All can be changed in VISF Settings or in `intimacy-keys.ini`. With the `vodka_safe` preset (`preset = vodka_safe`), F7 becomes F5 and F10 is not used, because VODKA uses both.

| During a scene | Keyboard | Controller |
|---|---|---|
| End the scene | Backspace or F10 | LB + B |
| Next / previous stage | `]` / `[` or PgUp / PgDn | LB + D-pad right / left |
| Next / previous animation pack | `\` or Insert / Delete | LB + X / LB + A |
| Faster / slower | `+` / `-` | LB + D-pad up / down |
| Change camera | F6 | LB + RB |
| Turn the camera | Mouse, or I J K L | Right stick |
| Zoom | Wheel, or O / P | LT / RT |
| Change undress level | F9 | LB + Y |
| Move the scene | Numpad 4 6 8 2 7 9, `/`, `*` | Hold RB + sticks or D-pad |
| Who is moved / reset position | Numpad 0 / Numpad 5 | reset: RB + left stick click |
| Male angle | Numpad 1 / 3 | not set |
| Fold the panel (fork) | Numpad `.` | none |

| Outside a scene | Keyboard | Controller |
|---|---|---|
| Accept Mandy after her mission | the dialog, or F7 | the dialog |
| Quick start with someone near | F8 | LB + D-pad up |

| With `focus_prompts` and `focus_direct` (fork) | Keyboard | Controller |
|---|---|---|
| First option on the focused person | E | D-pad right |
| Second option | C | Right stick click |
| Send Home, hold one second | Shift | A |
| In a parked car: front seat, hold 3 seconds | X | X |
| In a parked car: back seat, hold 3 seconds | R | B |

After the seat, each option shows its own button. The buttons use Xbox names.

## Known limits

- The original's own limits remain: it is a work in progress, bodies can clip, and only one companion follows at a time.
- With keyboard and mouse, the mouse does not turn the camera while the scene uses Game Camera. Change camera with F6.
- The panel shows PlayStation and Xbox names together, because the mod does not know which controller you have.
- If a row of the panel or a menu cannot be drawn, the mod falls back to the simpler prompts and writes the reason in the log.
- One Pester profile of the original is deliberately empty and is never shown, so there are 49 women, not 50.

## The animations and pictures

`release\intimacy\packs` has the 15 animation packs of VISF `v0.1.25-wip` (142 positions), unchanged. They are not ours, and we found no explicit license for them; see [CREDITS.md](CREDITS.md).

`release\intimacy` also has 49 Pester portraits and 2 app icons, one portrait for each profile. The mod works without them: Pester then shows the game's own pictures. They come from [QQxiaoming/VISF-port-vise](https://github.com/QQxiaoming/VISF-port-vise); see [CREDITS.md](CREDITS.md).

## Building

You need Windows, Rust 1.88 or later (made with 1.100.1, `x86_64-pc-windows-msvc`) and the Visual Studio 2022 C++ build tools. In PowerShell, from this folder:

```powershell
$env:CARGO_TARGET_DIR = "$env:TEMP\visf-target"
# Optional: keeps your own folders out of the DLL.
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$PWD=visf", "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo", "--remap-path-prefix=$env:USERPROFILE\.rustup=rustup" -join [char]0x1f
cd payload
cargo test --release --lib --locked -- --test-threads=1
cargo build --release --locked
```

The result is `bbc_mods.dll` in `visf-target\release`; rename it to `visf.dll`. The other tests run with `cargo test --release --lib` in the main folder and in `mods\intimacy`. In `payload`, keep `--test-threads=1`: those tests patch code in memory and, run at the same time, the test program sometimes crashes. Without `--lib` the documentation tests fail, as in the original.

`loader` is the original's `xinput1_4.dll` loader. It is not needed with VODKA and is not in `release`.
