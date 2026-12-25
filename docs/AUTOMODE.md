# VISF Auto Mode companion (MVP)

`plugins/visf-automode.asi` is an optional VISE plugin that runs beside
`plugins/visf.asi`. It is not part of VISF's core logic and uses no inline
hooks, no synthetic keyboard input, and no direct reads of VISF's internal
memory. VISE fault-isolates its tick, key, and HUD callbacks.

## Behaviour

- When VISF starts a scene, Auto Mode attaches to that scene and advances one
  compatible stage across VISF's current anchor/mode after every configured
  interval. VISF's own compatible-pack boundary logic performs the transition.
- `P` pauses/resumes automatic advancement. The animation and free orbit camera
  continue while automatic advancement is paused.
- `F5` advances manually, including while auto-advance is paused, and resets the
  interval timer.
- While attached, Auto Mode leases VISF's free **Scene Free Orbit** camera. Raw
  mouse movement and wheel zoom continue to use VISF's existing orbit camera.
- VISF's scene panel, native scene prompts, and scene toasts are suppressed by
  a renewable lease. Auto Mode's own compact status panel is hidden by default
  and `F1` toggles it.
- `Backspace` ends the scene immediately through VISF's normal `"user exit"`
  cleanup path.
- Game pause, loss of game focus, VISE Menu opening, a gap in game ticks, or a
  VISF scene ending stops automatic advancement. A later new VISF scene starts
  Auto Mode again.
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
| `pause_key` | `P` | Pause/resume automatic advancement |
| `skip_key` | `F5` | Manual next compatible stage |
| `ui_key` | `F1` | Show/hide Auto Mode status panel |
| `end_key` | `Backspace` | End scene through VISF's user-exit cleanup |

Key values accept a letter or digit, `F1`–`F12`, `Backspace`, `Pause`,
`RightBracket`, or a numeric Windows virtual-key value such as `0x50`.

## Status panel

Hidden unless `F1` is pressed. It shows:

- `WAITING FOR VISF SCENE`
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
- Stopping on interruption is one-way for that VISF session. Starting a new
  VISF scene reattaches automatically.
- The companion currently uses keyboard controls. Controller bindings and a
  persisted UI preference are outside this MVP.
- Pack selection starts from VISF's normal quick-start selection and advances
  across compatible stages/packs from there.
- Runtime game verification remains required; offline checks cover the API
  table, callbacks, lease expiry logic, hidden-by-default HUD, build/imports,
  and source tests only.
