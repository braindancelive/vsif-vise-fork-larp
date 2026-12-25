# Credits

This is a fork. Most of the code is not ours.

## Native VISE adaptation (2026-12-25)

This maintained fork adds the VISE 0.9.10 ABI bridge in
`payload/src/native_vise.rs`, returns structured initialization diagnostics,
and removes the original standalone XInput/runner bootstrap and legacy loader
from the maintained tree. The gameplay modules remain the GPL-3.0-or-later
work credited below. No BBC Mods source was copied. VISE is MIT-licensed; only
its public ABI definitions and documented host contract are used.

The upstream `release/` directory is deliberately removed from this maintained
tree: it contained prebuilt binaries and animation/portrait assets whose own
provenance section below says no explicit license was found. Packages built
from this fork also exclude those assets. The two Strangers textures compiled
into the code are the GPL-covered upstream assets listed below.

## Code

| Project | What is used | License |
|---|---|---|
| [VISF](https://github.com/fxceless/VISF) by fxceless, `v0.1.25-wip` | The whole base: `src`, `payload`, `loader`, `mods/intimacy`, and the two Strangers textures in `mods/intimacy/assets/strangers` | GPL-3.0-or-later |
| [VISF-port-vise](https://github.com/QQxiaoming/VISF-port-vise) by QQxiaoming, commit `da99937c13d9810d1874ef208f3b5ddf27536767` | How the phone apps register with VISE (`vise_phone.rs`), showing pictures through VISE (`photos.rs`), direct orders for people met on the street (`street_follow.rs`), holding reactions during a talk (`flirt.rs`). Written again here, following its code. | GPL-3.0-or-later |
| [Hot CofVIe](https://git.gtahub.st/Oselot/Hot-CofVIe) 1.4.0 | The tests of the adults-only check (`adult.rs`, after `plugin/core_engine.inl`) and what holding the focus needs (`focus.rs`, after `plugin/core_select.inl`) | GPL-3.0-or-later |
| [mod-appearance-menu](https://github.com/viper-mods/mod-appearance-menu) by viper-mods | The adult-model test, by way of Hot CofVIe | GPL-3.0-or-later |
| [Custom Radio](https://github.com/kunaiss/GTA-6-Custom-Radio-Station) 1.9.2 by kunaiss, `third_party/radio-native` | How the press of the pause-menu button is caught and where the button goes (`src/pause_entries.rs`) | GPL-3.0-or-later for that folder. We found no license for the rest of the repository, and use nothing from it. |
| [VISE](https://github.com/letilav0/VISE) by letilav0 and the VISE contributors | The layout of its game UI table (`game_ui.hpp`), and facts about the game from `game_ui.cpp` and its documentation. No file is copied. | MIT, Copyright (c) 2026 letilav0 |
| Rust crates (`tracing`, `windows`, `windows-sys` and what they need) | Built into the DLL; versions in `payload/Cargo.lock` | MIT, or MIT / Apache-2.0 |

The texts of the MIT licenses are in [release/THIRD-PARTY-LICENSES.txt](release/THIRD-PARTY-LICENSES.txt).

## Pictures

| Files | Author and source | License |
|---|---|---|
| `release/intimacy/pester/*.png`, 49 portraits | Taken from QQxiaoming/VISF-port-vise, commit `da99937c`. Made for VISF by fxceless, whose README calls them AI portraits. The tool is not named. | No explicit license found; shared publicly by the modding community; will be removed at the author's request. |
| `release/intimacy/apps/pester.png` and `fappages.png` | Same source | No explicit license found; shared publicly by the modding community; will be removed at the author's request. |

These pictures are not ours, and the GPL of this repository's code is not a statement about them. The date text inside each PNG was removed; the pixels are unchanged.

The logo and the banner in `docs/images` were made for this project. The screenshots there show the game, whose rights belong to their owners.

## Animations

| Files | Author and source | License |
|---|---|---|
| `release/intimacy/packs`, 15 packs: 15 `pack.json` and 142 `.panim` | Taken unchanged from VISF `v0.1.25-wip`, by fxceless. The original animators are not credited in the files. Some names in them may point to other people's work: two packs have "Billyy" in their name, and one position is labelled "SFM Doggy POV (Z1G3D 1:1)". We have not confirmed who made any of them. | No explicit license found; will be removed at the author's request. |

These animations are not ours, and the GPL of this repository's code is not a statement about them.

## Not included

- Files of the game. None are here.

This project has no relation with Rockstar Games, Take-Two or the authors above. Names and trademarks belong to their owners. If something of yours is here and you want it changed or removed, open an issue.
