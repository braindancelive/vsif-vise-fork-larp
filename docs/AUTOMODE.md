# VISF Auto Mode companion (MVP)

`plugins/visf-automode.asi` is an optional VISE plugin that runs beside
`plugins/visf.asi`. It is not part of VISF's core logic and uses no inline
hooks, no synthetic keyboard input, and no direct reads of VISF's internal
memory. VISE fault-isolates its tick, key, and HUD callbacks.

## Behaviour

- Auto Mode **never starts by itself**. When VISF starts a scene it attaches in
  `READY` state and changes nothing until the player explicitly starts it.
- `\` starts Auto Play, pauses it, and resumes it. Once started, it advances one
  compatible stage across VISF's current anchor/mode after every configured
  interval; VISF's compatible-pack boundary logic performs the transition.
- `;` steps to the previous compatible scene/stage and `'` steps to the next.
  Both work before Auto Play starts and while it is paused or running. A manual
  step while engaged resets the interval timer.
- While attached, Auto Mode leases VISF's free **Scene Free Orbit** camera. Raw
  mouse movement and wheel zoom continue to use VISF's existing orbit camera.
- VISF's scene panel, native scene prompts, and scene toasts are suppressed by
  a renewable lease. Auto Mode's own compact status panel is hidden by default
  and right Ctrl (`RCONTROL`) toggles it. Right Ctrl was chosen instead of a
  commonly claimed F-key by other mods or launchers.
- `Backspace` ends the scene immediately through VISF's normal `"user exit"`
  cleanup path.
- Game pause, loss of game focus, VISE Menu opening, a gap in game ticks, or a
  VISF scene ending stops automatic advancement. A later new VISF scene returns
  to `READY` and waits for `\` again.
- The companion can load before VISF: it waits for the `visf.asi` API export and
  retries without installing hooks or failing VISE startup.
- If the companion stops ticking, crashes, or is unloaded, its 500 ms lease
  expires and VISF restores its normal scene UI and camera mode.

## Configuration

The optional file is `<LARP>\visf-automode.ini`. Defaults apply if it is absent.
Copy values from `config\visf-automode.ini.fragment`; never overwrite another
mod's file.

| Key | Default | Meaning |
| --- | --- | --- |
| `enabled` | `1` | `0` keeps the companion loaded but clears its lease and ignores scene control |
| `transition_ms` | `8000` | Automatic transition interval in milliseconds, clamped to 1500–600000 |
| `play_key` | `\` (`BACKSLASH`) | Start, pause and resume Auto Play |
| `prev_key` | `;` (`SEMICOLON`) | Previous compatible scene/stage |
| `next_key` | `'` (`APOSTROPHE`) | Next compatible scene/stage |
| `ui_key` | right Ctrl (`RCONTROL`) | Show/hide Auto Mode status panel |
| `end_key` | `Backspace` | End scene through VISF's user-exit cleanup |

Key values accept a letter or digit, `F1`–`F12`, `Backspace`, `Pause`,
`RightBracket`, `SEMICOLON`, `APOSTROPHE`, `BACKSLASH`, `RCONTROL`, or a numeric
Windows virtual-key value such as `0xBA`.

## Status panel

Hidden unless right Ctrl is pressed. It shows:

- `WAITING FOR VISF SCENE`
- `READY — PRESS PLAY TO START`
- `RUNNING`
- `PAUSED`
- `STOPPED — GAME INTERRUPTED`
- `DISABLED IN CONFIG`

plus compatible pack position, current stage/total, configured interval, and
the active keys. It uses VISE's public HUD drawing API and invokes no game
native from the render callback.

## Safety boundary and current limits

- Auto Mode adds a second compiled module, so a companion failure is isolated
  from VISF. The narrow automation API in VISF is passive unless leased.
- Advancing follows VISF's existing stage/pack transitions; it does not invent
  new compatibility matching.
- Stopping on interruption is one-way for that VISF scene. A new scene returns
  to `READY`; it does not start until `\` is pressed.
- The companion currently uses keyboard controls. Controller bindings and a
  persisted UI preference are outside this MVP.
- Pack selection starts from VISF's normal quick-start selection and advances
  across compatible stages/packs from there.
- Runtime game verification remains required; offline checks cover the API
  table, callbacks, lease expiry logic, hidden-by-default HUD, build/imports,
  and source tests only.
