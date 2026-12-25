//! Fork: the scene's own controls (end, next stage, next animation) shown bottom right with the game's
//! `CUiPrompt` for as long as the scene runs. Off unless `intimacy.scene_prompts` is on, or
//! `intimacy.scene_panel` is and the panel is not on screen: they take its place then.
//!
//! These prompts only inform. Nothing here reads them, so they never trigger anything; the scene keeps
//! reading its keys as before. What is on screen follows `is_scene_active()`, which `stop_scene` clears
//! first on every way out, so they go away however the scene ends.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::gamepad;
use crate::keybinds::{self, Action, Bindings, KeyChord, KeyPair, PadAction};

const REFRESH_MS: u64 = 100;

static ON: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static LAST_PLAN: Mutex<Option<Plan>> = Mutex::new(None);

/// One prompt: the pad button whose icon the game draws, and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub button: u32,
    pub text: String,
}

pub type Plan = [Option<Hint>; 3];

const CONTROLS: [(Action, PadAction, &str); 3] = [
    (Action::EndScene, PadAction::EndScene, "End Scene"),
    (Action::NextStage, PadAction::NextStage, "Next Stage"),
    (Action::NextPack, PadAction::NextPack, "Next Animation"),
];

/// Buttons lent to a key that has no icon: a prompt needs one, and two prompts on the same button
/// push each other off the screen.
const SPARE: [u32; 6] = [
    gamepad::BTN_B,
    gamepad::BTN_DPAD_RIGHT,
    gamepad::BTN_X,
    gamepad::BTN_Y,
    gamepad::BTN_A,
    gamepad::BTN_DPAD_LEFT,
];

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

fn wanted() -> bool {
    allowed()
        && crate::is_enabled()
        && crate::is_scene_active()
        && !crate::automation::ui_hidden_at(crate::now_ms())
        && !crate::rva::is_game_paused()
        && !crate::scene_panel::covers(crate::now_ms())
}

fn allowed() -> bool {
    enabled() || crate::scene_panel::enabled()
}

#[inline]
pub fn has_work() -> bool {
    SHOWN.load(Ordering::Acquire) || wanted()
}

/// Shows, refreshes or hides the prompts. Must run under the natives lock.
pub fn pump_locked(now_ms: u64) {
    if !wanted() {
        // Retried on the next pump when the prompt lock is busy: `SHOWN` stays set.
        if SHOWN.load(Ordering::Acquire) && crate::prompt::set_scene_hints(None).is_some() {
            SHOWN.store(false, Ordering::Release);
            LAST_MS.store(0, Ordering::Relaxed);
            *LAST_PLAN.lock().unwrap_or_else(|e| e.into_inner()) = None;
            tracing::info!("intimacy/scene_prompts: hidden");
        }
        return;
    }
    let last = LAST_MS.load(Ordering::Relaxed);
    if last != 0 && now_ms.saturating_sub(last) < REFRESH_MS {
        return;
    }
    LAST_MS.store(now_ms.max(1), Ordering::Relaxed);
    let kbm = crate::is_kbm_input_active();
    let plan = build_plan(&keybinds::current(), kbm, &icon_button);
    let Some(visible) = crate::prompt::set_scene_hints(Some(&plan)) else { return };
    SHOWN.store(visible != 0, Ordering::Release);
    let mut prev = LAST_PLAN.lock().unwrap_or_else(|e| e.into_inner());
    if prev.as_ref() != Some(&plan) {
        let list: Vec<String> = plan
            .iter()
            .flatten()
            .map(|h| format!("[{}] '{}'", keybinds::pad_btn_to_name(h.button), h.text))
            .collect();
        tracing::info!(
            "intimacy/scene_prompts: showing {visible} ({}): {}",
            if kbm { "keyboard" } else { "controller" },
            list.join(" | ")
        );
        *prev = Some(plan);
    }
}

/// The pad button whose icon the game draws as key `vk`, or 0.
fn icon_button(vk: i32) -> u32 {
    keybinds::crib_kb_to_icon_pad(KeyPair::single(vk)).map_or(0, |p| p.button)
}

fn build_plan(binds: &Bindings, kbm: bool, icon: &dyn Fn(i32) -> u32) -> Plan {
    let mut plan: Plan = [None, None, None];
    let mut used: Vec<u32> = Vec::new();
    let mut without_icon: Vec<(usize, String)> = Vec::new();
    for (i, &(key_action, pad_action, label)) in CONTROLS.iter().enumerate() {
        let (button, hold) = if kbm {
            let Some(chord) = pick_chord(binds.get(key_action), icon) else { continue };
            let button = icon(chord.key);
            if button == 0 {
                without_icon.push((i, format!("{}: {label}", chord_name(chord))));
                continue;
            }
            (button, (chord.modifier != 0).then(|| key_name(chord.modifier)))
        } else {
            let bind = binds.get_pad(pad_action);
            if bind.button == 0 {
                continue;
            }
            let hold = (bind.modifier != 0).then(|| keybinds::pad_btn_to_display_name(bind.modifier).to_owned());
            (bind.button, hold)
        };
        if used.contains(&button) {
            continue;
        }
        used.push(button);
        let text = match hold {
            Some(m) => format!("{label} (hold {m})"),
            None => label.to_owned(),
        };
        plan[i] = Some(Hint { button, text });
    }
    for (i, text) in without_icon {
        let Some(&button) = SPARE.iter().find(|b| !used.contains(b)) else { continue };
        used.push(button);
        plan[i] = Some(Hint { button, text });
    }
    plan
}

/// Of the two keys an action may have: one the game can draw, else one named the same on every
/// keyboard layout, else the first.
fn pick_chord(pair: KeyPair, icon: &dyn Fn(i32) -> u32) -> Option<KeyChord> {
    let keys: Vec<KeyChord> = [pair.0, pair.1].into_iter().filter(|c| !c.is_none()).collect();
    keys.iter()
        .find(|c| icon(c.key) != 0)
        .or_else(|| keys.iter().find(|c| !is_layout_key(c.key)))
        .or(keys.first())
        .copied()
}

pub fn is_layout_key(vk: i32) -> bool {
    matches!(vk, 0xBA..=0xC0 | 0xDB..=0xDF)
}

fn chord_name(c: KeyChord) -> String {
    if c.modifier == 0 { key_name(c.key) } else { format!("{}+{}", key_name(c.modifier), key_name(c.key)) }
}

fn key_name(vk: i32) -> String {
    match vk {
        0x21 => "Page Up".to_owned(),
        0x22 => "Page Down".to_owned(),
        _ => keybinds::vk_to_name(vk),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybinds::{KbmIconMap, PadBind, Preset};

    fn vodka_icon(vk: i32) -> u32 {
        KbmIconMap::vodka_default().vk_to_pad_btn(vk)
    }

    fn texts(p: &Plan) -> Vec<&str> {
        p.iter().flatten().map(|h| h.text.as_str()).collect()
    }

    fn distinct(p: &Plan) -> bool {
        let b: Vec<u32> = p.iter().flatten().map(|h| h.button).collect();
        b.iter().enumerate().all(|(i, x)| *x != 0 && !b[..i].contains(x))
    }

    #[test]
    fn off_by_default() {
        assert!(!enabled());
        assert!(!has_work());
    }

    #[test]
    fn keyboard_names_keys_without_an_icon() {
        for preset in [Preset::Default, Preset::Tkl, Preset::VodkaSafe, Preset::VodkaTkl] {
            let p = build_plan(&Bindings::for_preset(preset), true, &vodka_icon);
            assert_eq!(texts(&p), ["Backspace: End Scene", "Page Up: Next Stage", "Insert: Next Animation"]);
            assert!(distinct(&p));
        }
    }

    #[test]
    fn controller_shows_each_button_and_its_modifier() {
        let b = Bindings::for_preset(Preset::VodkaSafe);
        let p = build_plan(&b, false, &vodka_icon);
        assert_eq!(
            texts(&p),
            ["End Scene (hold L1/LB)", "Next Stage (hold L1/LB)", "Next Animation (hold L1/LB)"]
        );
        let btn: Vec<u32> = p.iter().flatten().map(|h| h.button).collect();
        assert_eq!(btn, [gamepad::BTN_B, gamepad::BTN_DPAD_RIGHT, gamepad::BTN_X]);
    }

    #[test]
    fn keys_with_an_icon_use_it_and_spares_avoid_it() {
        let mut b = Bindings::for_preset(Preset::VodkaSafe);
        b.keys[Action::NextStage.idx()] = KeyPair::single(b'R' as i32); // drawn on the B button
        b.keys[Action::NextPack.idx()] = KeyPair::combo(keybinds::VK_CONTROL, b'E' as i32);
        let p = build_plan(&b, true, &vodka_icon);
        assert_eq!(texts(&p), ["Backspace: End Scene", "Next Stage", "Next Animation (hold Ctrl)"]);
        assert_eq!(p[1].as_ref().unwrap().button, gamepad::BTN_B);
        assert!(distinct(&p));
    }

    #[test]
    fn unbound_or_clashing_controls_are_left_out() {
        let mut b = Bindings::for_preset(Preset::Default);
        b.pad[PadAction::NextStage.idx()] = PadBind::NONE;
        b.pad[PadAction::NextPack.idx()] = PadBind::combo(gamepad::BTN_RB, gamepad::BTN_B);
        let p = build_plan(&b, false, &vodka_icon);
        assert_eq!(texts(&p), ["End Scene (hold L1/LB)"]);
        b.keys[Action::EndScene.idx()] = KeyPair::NONE;
        assert!(build_plan(&b, true, &vodka_icon)[0].is_none());
    }

    #[test]
    fn shown_all_scene_long_and_gone_on_every_way_out() {
        crate::sim::isolated("scene_prompts::tests::shown_all_scene_long_and_gone_on_every_way_out", || {
            use crate::prompt::sim_prompts as p;
            p::install();
            let on = |v| crate::SCENE_ACTIVE.store(v, Ordering::Release);

            // Switch off: nothing is made, not even hidden.
            on(true);
            assert!(!has_work());
            pump_locked(1_000);
            assert!(!p::created() && p::scene_texts().is_empty());

            set_enabled(true);
            let mut t = 2_000;
            for why in ["user exit", "actor despawned", "mod disabled", "switch off", "dismiss all followers"] {
                on(true);
                crate::SESSION.lock().unwrap().active = true;
                for _ in 0..50 {
                    t += 200;
                    assert!(has_work());
                    pump_locked(t);
                    assert_eq!(p::scene_texts().len(), 3);
                    assert_eq!(p::clashes(), 0);
                }
                crate::stop_scene(why);
                assert!(has_work(), "{why}: still to be hidden");
                pump_locked(t + 1);
                assert!(p::scene_texts().is_empty() && !has_work(), "{why}");
            }

            // Turned off, or the whole mod turned off, in the middle of a scene.
            on(true);
            pump_locked(t + 1_000);
            assert_eq!(p::scene_texts().len(), 3);
            set_enabled(false);
            pump_locked(t + 1_001);
            assert!(p::scene_texts().is_empty() && !has_work());
        });
    }
}
