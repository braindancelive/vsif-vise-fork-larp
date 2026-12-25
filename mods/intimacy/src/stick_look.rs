//! Fork 13: the right stick turns the camera of a scene, in every camera.
//!
//! In the cameras of the mod it moves them, as in the original. In Game Camera the game turns its own, but during a
//! scene the mod switches every control of the game off each frame, looking around among them. While the stick is
//! the one to do it, `rva::lock_gameplay_controls_for_frame` gives those two back: `game_looks` says when.
//!
//! It also writes down, per scene, what the stick did in each camera, so that one try tells what is wrong.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::camera::{self, CamMode};
use crate::gamepad::PadState;
use crate::keybinds::{self, Bindings};
use crate::math::Vec3;

/// Who the stick speaks to in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turns {
    /// The camera of the mod.
    Mod,
    /// The camera of the game.
    Game,
    /// None: one of these buttons is held, which makes the stick or the triggers mean something else.
    Held(u32),
    /// None: the keyboard or the mouse is in use, and the stick is still.
    Away,
}

static GAME_LOOKS: AtomicBool = AtomicBool::new(false);
/// How many of the game's two controls for looking were given back the last time. 255: not tried yet.
static GIVEN: AtomicU8 = AtomicU8::new(NOT_TRIED);
const NOT_TRIED: u8 = 255;

/// The game's own controls for looking around are to stay on in this frame of the scene.
pub fn game_looks() -> bool {
    GAME_LOOKS.load(Ordering::Acquire)
}
pub fn note_given(n: usize) {
    GIVEN.store(n as u8, Ordering::Relaxed);
}

fn turns(pad: &PadState, binds: &Bindings, mode: CamMode, cam_on: bool, kbm: bool) -> Turns {
    let held = pad.held_of(binds.scene_used_pad_modifiers());
    if held != 0 {
        Turns::Held(held)
    } else if cam_on && mode != CamMode::Game {
        Turns::Mod
    } else if kbm && pad.right_stick() == (0.0, 0.0) {
        // The mouse does not turn the game's camera in a scene, and goes on not doing it.
        Turns::Away
    } else {
        Turns::Game
    }
}

/// One frame of the scene. Gives how much the stick and the triggers move the mod's camera: right, up, away.
pub fn step(pad: &PadState, binds: &Bindings, kbm: bool, dt: f32) -> (f32, f32, f32) {
    let (mode, cam_on) = (camera::mode(), camera::enabled());
    if !pad.connected() {
        GAME_LOOKS.store(false, Ordering::Release);
        SEEN.lock().unwrap_or_else(|e| e.into_inner()).unread += dt;
        return (0.0, 0.0, 0.0);
    }
    let t = turns(pad, binds, mode, cam_on, kbm);
    GAME_LOOKS.store(t == Turns::Game, Ordering::Release);
    for line in SEEN.lock().unwrap_or_else(|e| e.into_inner()).note(pad, mode, cam_on, t, camera::horizontal_basis().1, dt) {
        tracing::info!("intimacy/stick: {line}");
    }
    if t != Turns::Mod {
        return (0.0, 0.0, 0.0);
    }
    let (rx, ry) = pad.right_stick();
    let (lt, rt) = pad.triggers();
    (rx * 2.0 * dt, ry * 1.4 * dt, (lt - rt) * 1.6 * dt)
}

/// The scene is over: nothing of it is left, and what the stick did is written down.
pub fn scene_over() {
    GAME_LOOKS.store(false, Ordering::Release);
    let seen = std::mem::take(&mut *SEEN.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(line) = seen.summary() {
        tracing::info!("intimacy/stick: {line}");
    }
}

const CAMERAS: usize = 5;
/// Pushed this long, a camera that turns has turned.
const JUDGE_S: f32 = 0.6;

#[derive(Clone, Copy, Default)]
struct InCamera {
    time: f32,
    /// The furthest the stick got, before the dead zone.
    reach: f32,
    pushed: f32,
    held_back: f32,
    /// Degrees the camera turned towards the side the stick was pushed to, whichever sign that has.
    turned: f32,
    sideways: f32,
    said: bool,
    said_held: bool,
    judged: bool,
}

struct Seen {
    cameras: [InCamera; CAMERAS],
    /// Seconds without a controller to read: none there, or a key is down.
    unread: f32,
    /// Where the camera looked and the side the stick was on, one frame ago.
    last: Option<(CamMode, Vec3, f32)>,
}
impl Default for Seen {
    fn default() -> Self {
        Self::NEW
    }
}
static SEEN: Mutex<Seen> = Mutex::new(Seen::NEW);

impl Seen {
    const NEW: Self = Self {
        cameras: [InCamera {
            time: 0.0, reach: 0.0, pushed: 0.0, held_back: 0.0, turned: 0.0, sideways: 0.0, said: false, said_held: false, judged: false,
        }; CAMERAS],
        unread: 0.0,
        last: None,
    };

    /// At most three lines for each camera of a scene.
    fn note(&mut self, pad: &PadState, mode: CamMode, cam_on: bool, t: Turns, fwd: Vec3, dt: f32) -> Vec<String> {
        let mut out = Vec::new();
        let (x, y) = pad.right_stick();
        let c = &mut self.cameras[mode as usize];
        let name = if cam_on { mode.label() } else { format!("{} (scene cameras off)", mode.label()) };
        c.time += dt;
        c.reach = c.reach.max(pad.right_reach());
        if let Some((m, was, side)) = self.last.take()
            && m == mode
            && side != 0.0
        {
            let turned = (was.x * fwd.y - was.y * fwd.x).atan2(was.x * fwd.x + was.y * fwd.y).to_degrees();
            // More in one frame is a cut.
            if turned.abs() < 45.0 {
                c.turned += turned * side.signum();
            }
        }
        if (x, y) == (0.0, 0.0) {
            return out;
        }
        if let Turns::Held(b) = t {
            c.held_back += dt;
            if !std::mem::replace(&mut c.said_held, true) {
                out.push(format!("{name}: the right stick arrives ({x:+.2}, {y:+.2}) but does not look: held {}", names(b)));
            }
            return out;
        }
        c.pushed += dt;
        if x != 0.0 {
            c.sideways += dt;
            self.last = Some((mode, fwd, x));
        }
        if !std::mem::replace(&mut c.said, true) {
            let who = if t == Turns::Mod { "the mod moves this camera" } else { "the game moves this camera" };
            out.push(format!("{name}: the right stick arrives ({x:+.2}, {y:+.2}); {who}"));
        } else if !c.judged && c.sideways >= JUDGE_S {
            c.judged = true;
            let given = match (t, GIVEN.load(Ordering::Relaxed)) {
                (Turns::Game, NOT_TRIED) => "; its two controls for looking: not asked for".to_owned(),
                (Turns::Game, n) => format!("; its two controls for looking: {n} given back"),
                _ => String::new(),
            };
            out.push(format!("{name}: pushed sideways {:.1} s, the camera turned {:.0} degrees{given}", c.sideways, c.turned.abs()));
        }
        out
    }

    fn summary(&self) -> Option<String> {
        let used: Vec<String> = [CamMode::Game, CamMode::Orbit, CamMode::Actor0Pov, CamMode::Actor1Pov, CamMode::CinematicSide]
            .into_iter()
            .map(|m| (m, self.cameras[m as usize]))
            .filter(|(_, c)| c.time > 0.0)
            .map(|(m, c)| {
                format!(
                    "{} {:.0} s (furthest {:.2}, pushed {:.1} s, turned {:.0} degrees, held back {:.1} s)",
                    m.label(), c.time, c.reach, c.pushed, c.turned.abs(), c.held_back
                )
            })
            .collect();
        (!used.is_empty()).then(|| format!("right stick in this scene: {}; controller not read {:.0} s", used.join(", "), self.unread))
    }
}

fn names(buttons: u32) -> String {
    let each: Vec<&str> = (0..32).map(|i| 1u32 << i).filter(|b| buttons & b != 0).map(keybinds::pad_btn_to_name).collect();
    each.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{BTN_LB, BTN_RB};
    use crate::sim;

    const ALL: [CamMode; 5] = [CamMode::Game, CamMode::Orbit, CamMode::Actor0Pov, CamMode::Actor1Pov, CamMode::CinematicSide];
    const DT: f32 = 0.016;
    fn stick(buttons: u32, x: f32, y: f32) -> PadState {
        PadState::sim_sticks(buttons, (x * 32767.0) as i16, (y * 32767.0) as i16, 0, 0)
    }
    fn id_of(input: &str) -> u16 {
        crate::math::joaat32(input) as u16 | 1
    }
    fn look() -> Vec<u16> {
        vec![id_of("INPUT_LOOK_LR"), id_of("INPUT_LOOK_UD")]
    }
    fn go_to(m: CamMode) {
        while camera::mode() != m {
            camera::cycle_mode();
        }
    }

    /// The whole way of a PlayStation pad: the game's object, the mod's copy, the poll, the camera.
    #[test]
    fn the_stick_of_the_games_own_pad_turns_every_camera() {
        sim::isolated("stick_look::tests::the_stick_of_the_games_own_pad_turns_every_camera", || {
            sim::plant_looks();
            crate::sim_scene(true);
            let binds = Bindings::for_preset(keybinds::Preset::Default);
            for m in ALL {
                go_to(m);
                let mut pad = PadState::new();
                crate::dualsense::sim_pad(0.0, 0.0);
                pad.poll(false, true);
                assert!(pad.connected());
                assert_eq!(step(&pad, &binds, false, DT), (0.0, 0.0, 0.0), "{m:?}");
                // Right and up: the game keeps down as positive.
                crate::dualsense::sim_pad(1.0, -1.0);
                pad.poll(false, true);
                let (yaw, pitch, zoom) = step(&pad, &binds, false, DT);
                if m == CamMode::Game {
                    assert_eq!((yaw, pitch), (0.0, 0.0));
                    assert_eq!(sim::controls_on()[2..], look(), "the game moves its own");
                } else {
                    assert!(yaw > 0.03 && pitch > 0.02 && zoom == 0.0, "{m:?} {yaw} {pitch}");
                    assert_eq!(sim::controls_on().len(), 2, "{m:?}: only the pause menu, as always");
                }
            }
        });
    }

    #[test]
    fn looking_goes_back_to_the_game_only_for_the_stick_in_its_own_camera() {
        sim::isolated("stick_look::tests::looking_goes_back_to_the_game_only_for_the_stick_in_its_own_camera", || {
            sim::plant_looks();
            crate::sim_scene(true);
            let binds = Bindings::for_preset(keybinds::Preset::Default);
            let pause = vec![id_of("INPUT_FRONTEND_PAUSE"), id_of("INPUT_FRONTEND_PAUSE_ALTERNATE")];
            let on = |pad: &PadState, kbm: bool| {
                assert_eq!(step(pad, &binds, kbm, DT), (0.0, 0.0, 0.0));
                let on = sim::controls_on();
                assert_eq!(on[..2], pause);
                on[2..].to_vec()
            };
            go_to(CamMode::Game);
            assert_eq!(on(&stick(0, 0.0, 0.0), false), look(), "small pushes are the game's to judge");
            assert_eq!(on(&stick(0, 0.9, 0.0), false), look());
            assert_eq!(on(&stick(0, 0.9, 0.0), true), look(), "the mouse was the last one, the stick is pushed now");
            assert!(on(&stick(0, 0.0, 0.0), true).is_empty(), "with keyboard and mouse as always");
            assert!(on(&PadState::new(), false).is_empty(), "no controller");
            assert_eq!(binds.scene_used_pad_modifiers(), BTN_LB | BTN_RB);
            for b in [BTN_LB, BTN_RB] {
                assert!(on(&stick(b, 0.9, 0.0), false).is_empty(), "held, the stick moves the scene");
            }

            // With the scene cameras switched off it is the game's camera, whatever the mode.
            go_to(CamMode::Orbit);
            camera::set_enabled(false);
            assert_eq!(on(&stick(0, 0.9, 0.0), false), look());
            camera::set_enabled(true);

            // The scene ends: the mod touches no control any more, and the next one starts clean.
            go_to(CamMode::Game);
            assert_eq!(on(&stick(0, 0.9, 0.0), false), look());
            scene_over();
            assert_eq!(sim::controls_on(), pause);
            crate::sim_scene(false);
            assert!(sim::controls_on().is_empty());
        });
    }

    #[test]
    fn a_control_that_is_not_there_is_not_given_back() {
        sim::isolated("stick_look::tests::a_control_that_is_not_there_is_not_given_back", || {
            sim::plant_looks();
            crate::sim_scene(true);
            sim::plant(0x00B1_B050, no_control as *const () as usize);
            go_to(CamMode::Game);
            step(&stick(0, 0.9, 0.0), &Bindings::for_preset(keybinds::Preset::Default), false, DT);
            assert!(sim::controls_on().is_empty());
            assert_eq!(GIVEN.load(Ordering::Relaxed), 0);
        });
    }
    extern "win64" fn no_control(_map: usize, out: *mut [u8; 4], _hash: u32) {
        unsafe { *out = [0; 4] };
    }

    #[test]
    fn triggers_zoom_where_they_did() {
        let binds = Bindings::for_preset(keybinds::Preset::Default);
        let busy = binds.scene_used_pad_modifiers();
        let pad = PadState::sim_sticks(0, 0, 0, 80, 0);
        assert_eq!(turns(&pad, &binds, CamMode::Orbit, true, false), Turns::Mod);
        assert_eq!(turns(&PadState::sim_sticks(busy, 0, 0, 0, 0), &binds, CamMode::Orbit, true, false), Turns::Held(busy));
    }

    #[test]
    fn the_log_tells_what_the_stick_did_and_stays_short() {
        let dir = |deg: f32| Vec3::new(deg.to_radians().sin(), deg.to_radians().cos(), 0.0);
        let run = |speed: f32, t: Turns, x: f32| {
            let (mut s, mut lines) = (Seen::NEW, Vec::new());
            for i in 0..500 {
                // To the right for a while, then to the left: it adds up.
                let side = if i < 250 { 1.0 } else { -1.0 };
                let at = if i < 250 { i as f32 } else { 500.0 - i as f32 } * speed;
                lines.extend(s.note(&stick(0, x * side, 0.0), CamMode::Game, true, t, dir(at), DT));
            }
            (lines, s.summary().unwrap())
        };
        let (lines, end) = run(1.0, Turns::Game, 1.0);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("Game Camera: the right stick arrives (+1.00, +0.00); the game moves this camera"), "{lines:?}");
        assert!(lines[1].contains("pushed sideways 0.6 s, the camera turned 3"), "{lines:?}");
        assert!(end.contains("Game Camera 8 s (furthest 1.00, pushed 8.0 s, turned 49"), "{end}");
        let (lines, end) = run(0.0, Turns::Game, 1.0);
        assert!(lines[1].contains("turned 0 degrees") && end.contains("turned 0 degrees"), "{lines:?} {end}");
        let (lines, end) = run(0.0, Turns::Held(BTN_RB), 1.0);
        assert_eq!(lines, ["Game Camera: the right stick arrives (+1.00, +0.00) but does not look: held RB"]);
        assert!(end.contains("pushed 0.0 s") && end.contains("held back 8.0 s"), "{end}");
        // It does not arrive, or too little of it.
        let (lines, end) = run(0.0, Turns::Game, 0.1);
        assert!(lines.is_empty() && end.contains("furthest 0.10, pushed 0.0 s"), "{end}");
        assert_eq!(Seen::NEW.summary(), None);
    }
}
