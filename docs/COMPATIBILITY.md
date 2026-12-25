# Native VISE compatibility assessment

## 1. Inspected sources

| Source | Revision inspected | License | Role |
| --- | --- | --- | --- |
| fxceless/VISF | `22cf346b` main, tags through `v0.1.33-wip`; baseline `0cc2b84e` = `v0.1.25-wip` | GPL-3.0-or-later | Original implementation and later changes |
| FrouDump/VISF-VISE-Port | `af871cb1d0c282b4215ad379ace5e5f4570c9248` = `v1.0.0` | GPL-3.0-or-later code; animation/portrait assets expressly unconfirmed | Preferred base |
| letilav0/vise | exact tags `v0.9.5`, `v0.9.10`, plus post-release main inspected only to avoid using unreleased APIs | MIT | Target loader and ABI |
| fxceless/bbc-mods | `64e8a397` main | GPL-3.0-or-later | Architectural reference only; no code copied |

The source checkouts live only under this development workspace's ignored
`reference/` directory. No installed-game source was used for this analysis.

## 2. FrouDump 1.0.0 architecture and initialization defect

The port is not a VISE native plugin. Its output is `bbc_mods.dll`, renamed
`visf.dll`, built as a standalone Rust `cdylib`.

- `payload/src/lib.rs` exports `bbc_mod_init(base, tls_index)`, not
  `vise_plugin_init`.
- `payload/src/self_bootstrap.rs` runs from `DllMain`. It patches the runner
  executable's `LoadLibraryExW` IAT, intercepts mapping of the title, and arms
  a 14-byte jump at `game_scarlett_master.exe+0x056A1EC8`. Its trampoline
  restores the entry and calls `bbc_mod_init` before the first game instruction.
- The removed `loader/xinput1_4.dll` proxy is the other path into that same
  entry. It forwards XInput, watches title mapping, and calls `bbc_mod_init`
  before the title runs.
- If neither path successfully initializes it, gameplay hooks and the native
  settings installer are never called. Plain loading alone does not run VISF.

Under native VISE, VISE supplies its own `xinput1_4.dll` and discovers
`plugins\*.asi`. A plain ASI without `vise_plugin_init` is intentionally kept
mapped but never invoked. If the port's `DllMain` runs when VISE loads it as a
plain ASI, the title has already been mapped and its entry has already run, so
the late one-shot entry patch has nothing to intercept. The port also scans
sibling `mods\*.dll` files from that fallback and calls `bbc_mod_init`, which
would be a competing loader inside a native VISE session. This explains the
failure beyond an installation-path mistake.

## 3. VODKA versus LARP dependencies

| Concern | FrouDump/VODKA behavior | LARP + native VISE requirement |
| --- | --- | --- |
| Entry into the mod | VODKA's `mods\` loader or xInput proxy invokes `bbc_mod_init` before title entry | VISE calls exported `vise_plugin_init` |
| XInput | Port shipped its own `loader/xinput1_4.dll` and also relied on VODKA's loader | Never replace VISE's XInput proxy |
| Directory | `vodka.exe` beside `mods\visf.dll`; `mods.ini` beside `vodka.exe` | `larp.exe` under `bin`; VISE plugin under active `plugins` directory; settings resolve to `<LARP>\mods.ini` |
| Runtime service | VODKA loader protocol `bbc_mod_init`; optional direct reads of `vise_core.dll` | VISE ABI host table and `target_image` |
| Game mapping | Port IAT-hooks runner and expects to initialize before entry | VISE matches title and loads ABI plugins itself |

No VODKA-specific exported symbol is imported by the code. The VODKA coupling
is structural: loader protocol, directory assumptions, XInput proxy, and
pre-entry timing.

## 4. What the native adaptation changes

`payload/src/native_vise.rs` exports exactly:

```c
vise_status_t vise_plugin_init(const vise_host_api_v1 *host,
                               vise_plugin_info_v1 *info);
void vise_plugin_shutdown(const vise_host_api_v1 *host);
```

It calls only `host->log` and `host->target_image`, validates host size and ABI
1.10, validates game build `1.0.2.1` and image bounds, then calls the existing
`intimacy::install` and settings installer. The DLL is pinned for process life
before installing detours so a later VISE quarantine/unload cannot leave
dangling callback addresses.

`DllMain` self-bootstrap, runner IAT patching, entry trampoline, sibling DLL
scanning, `bbc_mod_init`, and the legacy XInput loader are removed from the
maintained build. Per-user exe/wrapper parsing inside `larp_loader.rs` remains
only as VISF's internal inline-detour implementation and does not load a
plugin or hook title startup.

The phone module still uses VISE's exported, size/version-tagged
`vise_core_get_gameui_api` table. VISE 0.9.10 does not expose phone tile
registration in the public host API. The offsets used by the port were
independently compiled against exact `v0.9.10` headers:

```text
vise_gameui_api_v1 size=776 version=1 ctx=16 app_add=144 app_remove=152
picture_release=296 app_poll=384 picture_rgba=592
```

Those are internal-but-versioned VISE core exports, stricter than arbitrary
address patching. The bridge falls back to VISF's own tiles if the table is
missing, too short, or has an unexpected version.

## 5. VISE 0.9.5 to 0.9.10

Both exact release tags declare host ABI major 1, minor 10. The public C header
diff is small: 0.9.10 adds `VISE_PAUSE_ENTRY_FLAG_TOP_LEVEL` and clarifies
selection/return semantics. Existing vtable slots keep offsets.

The implementation changed substantially between tags (1,427 added and 287
removed lines across core plugin/lifecycle files). Relevant behavior:

- native pause entries gained the full **VISE Plugins** presentation and native
  settings work;
- hook thread suspension, plugin fault isolation, log fallback, plugin startup
  ordering and address matching were hardened;
- phone Home, pause routing, frame-generation overlay, GameInput and numerous
  1.0.2.1 hook fixes landed;
- the exact 0.9.10 tag still does **not** export `vise_plugin_start_early`.

`vise_plugin_start_early` first appears after 0.9.10 on main. An early prototype
using it was rejected during static verification and removed; the delivered DLL
does not export or depend on that unreleased callback.

For native mods the practical v1.10 contract is unchanged, so the bridge is
built against exact 0.9.10 headers. It also checks the full 240-byte host table
minimum. ABI minor 9 or earlier is refused.

## 6. Later upstream VISF work

Upstream tags after the port base are:

- `v0.1.26-wip`: multiple guests, seven new packs, vocal intensity;
- `v0.1.27-wip`: Strangers launcher discovery, physics sliders, wall alignment;
- `v0.1.28-wip` to `v0.1.31-wip`: trio/alignment and many new positions;
- `v0.1.32-wip`: Siren;
- `v0.1.33-wip`: fixes Lucia's phone getting stuck after Siren.

The only standalone bug fix plausibly relevant before Siren is v0.1.27's
Strangers archive discovery. It is intertwined with `strangers.rs` changes on
a codebase FrouDump already rewrote. The phone fix addresses a feature
introduced in v0.1.32 and does not exist in the v0.1.25 base. Blindly merging
later commits would import approximately 8,556 inserted lines, 99 files, new
features, and proprietary-looking animation assets contrary to the task. No
later feature commit is merged in native.1.

## 7. Existing-modlist interaction review

This is static analysis only; runtime coexistence is untested.

| Area / mods | Interaction | Current mitigation / residual risk |
| --- | --- | --- |
| VISE core 0.9.10 | Owns XInput, title matching, plugin initialization, pause/phone services | Uses ABI plugin entry; no competing loader |
| Phone: Real Garages VI, Leonida Local and other VISE phone apps | Share finite Home pages/tiles | VISF registers through VISE's page grid only while phone is away; waits/falls back on refusal. Live fill/launch order needs test |
| Pause: VISE, Enhanced Save Manager, Hideout Cooldown Reset, Mission Replay and other pause integrations | Share pause routes, rows, focus, input | Port chains supported detours and deliberately queues after VISE rows. Enable `intimacy.pause_menu=1`. Direct native chaining remains its highest residual risk |
| Relationships: Swipe, Leonida Local, VISF strangers/flirt | May add prompts or intercept dialogue/input | VISF only activates configured focus/flirt flows; no code integration. Test prompt ownership and E/C/Shift conflicts |
| Input: VISE MnK, controller, gamepad mods, mouse code | VISF reads mouse/keyboard/XInput and holds some game controls during focus/prompts | All customizable in VISF Settings; static conflict resolution is impossible |
| Dynamic Weather, Brian's Boatworks, VI Interiors, VICEHUSTLING | No shared data ABI found in source | Hook call-site collisions and frame time still require runtime test |
| Persistent Cars / older VISF | No Persistent Cars binary is loaded by this build | Keep other VISF copies (`visf.dll`, `bbc_mods.dll`) disabled; two VISF copies would double-hook |

Rust crates are statically linked with the MSVC CRT. Imports observed in the
release DLL are Windows system components only (`kernel32`, `ntdll`, `user32`,
`gdi32`, `ole32`, `oleaut32`, `combase`, `d3d11`, and Windows API sets).

## 8. Remaining runtime question

VISE 0.9.10 has only `vise_plugin_init`, not the later pre-title callback.
Therefore this build installs from `vise_plugin_init`, which is supported and
always called for a correct plugin. Static source shows VISE loading native
plugins after matching the title and before normal gameplay, but only a real
LARP run can prove VISF's many entry-byte checks still match at that instant
with the existing modlist. The plugin validates all signatures first; on a
mismatch it disables itself instead of forcing hooks.
