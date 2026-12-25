# Third-party notices

VISF Native VISE is a modified version of FrouDump's VISF-VISE-Port 1.0.0,
which is a fork of fxceless's VISF `v0.1.25-wip`. The project code is licensed
under GPL-3.0-or-later; see `LICENSE` and `CREDITS.md`.

`visf-automode.asi` is an original companion in this fork, compiled from
`plugins/visf-automode/src/main.cpp` against the public MIT-licensed VISE SDK.
It links only the Windows static C runtime and KERNEL32; VISE itself is not
redistributed.

Rust dependencies built into `visf.asi` are listed with their license texts in
`THIRD-PARTY-LICENSES.txt`. The Rust standard library is MIT OR Apache-2.0.

VISE is MIT-licensed. Only its public ABI layouts and documented native plugin
contract were used; no VISE source or binary is included in the release.

## Assets deliberately excluded

`CREDITS.md` records that the animation packs and Pester/app portraits in the
upstream port have no explicit asset license. They are excluded from this
repository's generated release and are not represented as GPL-covered by this
adaptation. The two small Strangers textures embedded by the upstream GPL code
under `mods/intimacy/assets/strangers` remain part of the compiled code, as
identified in `CREDITS.md`.

No GTA VI/LARP files, screenshots, logos from the game, third-party release
binaries, or third-party mods are included.
