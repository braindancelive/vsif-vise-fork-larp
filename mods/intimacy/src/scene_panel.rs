//! Fork: a small panel on the bottom right with every control of the scene, named after the keys that are
//! really bound, or after the controller's buttons. Off unless `intimacy.scene_panel` is on.
//!
//! - The panel is painted once by Windows (GDI) on a worker thread, into one picture that holds all its
//!   forms, and handed to VISE with `picture_rgba`. VISE keeps 64 pictures for every mod together.
//! - The game draws parts of that picture with its own script sprite call, from a script of ours that
//!   `ViceHook.dll` runs every frame. No graphics hook and no overlay.
//! - It only informs: nothing here acts on the scene.
//! - `covers` says whether the panel is doing its job. While it is not, `scene_prompts` shows the three
//!   native prompts, so the controls are always somewhere.
//!
//! The picture table follows VISE's `game_ui.hpp` (MIT, letilav0 and the VISE contributors).

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use crate::gamepad;
use crate::keybinds::{self, Action, Bindings, KeyChord, KeyPair, PadAction, PadBind};
use crate::math::joaat32;

/// How long the placement controls stay after the last one was used.
const PLACE_MS: u64 = 8_000;
/// Without a frame of ours for this long the native prompts come back.
const STALE_MS: u64 = 1_500;
/// The picture is given back this long after its last use, once no frame can still hold it.
const RELEASE_AFTER_MS: u64 = 300;
const RETRY_MS: u64 = 50;
const REPORT_FRAMES: u32 = 300;
/// The other device has to be in use for this long, without a break, before the panel follows it.
const FOLLOW_MS: u64 = 400;

const PICTURE: &CStr = c"visf.scene.panel";
const PICTURE_NAME: &str = "visf.scene.panel";
const OK: i32 = 0;
const FULL: i32 = 5;
const NOT_FOUND: i32 = 6;
const UNAVAILABLE: i32 = 7;

const N_DRAW: u64 = 0x9F47_B86C_D5A2_8148; // GRAPHICS::_DRAW_SCRIPT_SPRITE_WITH_UV
const N_IN_DICT: u64 = 0x4212_8CC4_5D5A_E796; // GRAPHICS::_IS_TEXTURE_IN_DICT
const N_FRAME: u64 = 0x030E_FF3E_8820_56A7; // MISC::GET_FRAME_COUNT

static ON: AtomicBool = AtomicBool::new(false);
static FOLDED: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);
static TOLD_STALE: AtomicBool = AtomicBool::new(false);
/// When the scene was first seen, 0 outside of one.
static SINCE: AtomicU64 = AtomicU64::new(0);
/// Last time the panel was drawn, or left out on purpose.
static LAST_OK: AtomicU64 = AtomicU64::new(0);
static PLACE_UNTIL: AtomicU64 = AtomicU64::new(0);
static TARGET: AtomicU8 = AtomicU8::new(Target::Both as u8);
/// A painted picture waits for VISE.
static PENDING: AtomicBool = AtomicBool::new(false);
/// "Panel Controls": the device used last, or always the same one.
const AUTO: u8 = 0;
const KEYBOARD: u8 = 1;
const CONTROLLER: u8 = 2;
static CONTROLS: AtomicU8 = AtomicU8::new(AUTO);
/// The panel says the controller's buttons.
static ON_PAD: AtomicBool = AtomicBool::new(false);
/// Since when the device in use is not the one on the panel, 0 when it is.
static OTHER_SINCE: AtomicU64 = AtomicU64::new(0);
static RUN: Mutex<Run> = Mutex::new(Run::new());

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn controls() -> usize {
    CONTROLS.load(Ordering::Relaxed).into()
}

pub fn set_controls(i: usize) {
    CONTROLS.store(if i <= CONTROLLER.into() { i as u8 } else { AUTO }, Ordering::Relaxed);
}

/// Decides whose controls are shown. `fresh`: the scene has just begun, so there is nothing to hold on to.
fn follow_device(now: u64, fresh: bool) {
    let pad = match CONTROLS.load(Ordering::Relaxed) {
        KEYBOARD => false,
        CONTROLLER => true,
        _ => {
            let used = !crate::is_kbm_input_active();
            if !fresh && used != ON_PAD.load(Ordering::Relaxed) {
                let since = OTHER_SINCE.load(Ordering::Relaxed);
                if since == 0 {
                    OTHER_SINCE.store(now, Ordering::Relaxed);
                }
                if since == 0 || now.saturating_sub(since) < FOLLOW_MS {
                    return;
                }
            }
            used
        }
    };
    OTHER_SINCE.store(0, Ordering::Relaxed);
    if ON_PAD.swap(pad, Ordering::Relaxed) != pad {
        tracing::info!("intimacy/scene_panel: {} controls", if pad { "controller" } else { "keyboard" });
    }
}

fn run() -> MutexGuard<'static, Run> {
    RUN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Who the placement keys move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Target {
    Both = 0,
    You = 1,
    Partner = 2,
}
const TARGETS: [Target; 3] = [Target::Both, Target::You, Target::Partner];

impl Target {
    /// `mode` is the actor the scene moves, 2 for both.
    pub fn of(mode: u8, player_is_actor1: bool) -> Self {
        match mode {
            0 | 1 if (mode == 1) == player_is_actor1 => Self::You,
            0 | 1 => Self::Partner,
            _ => Self::Both,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Self::Both => "Moving: Both",
            Self::You => "Moving: You",
            Self::Partner => "Moving: Partner",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Folded,
    Normal,
    Place(Target),
}

fn view(now: u64) -> View {
    if FOLDED.load(Ordering::Relaxed) {
        View::Folded
    } else if now < PLACE_UNTIL.load(Ordering::Relaxed) {
        View::Place(TARGETS[TARGET.load(Ordering::Relaxed) as usize % 3])
    } else {
        View::Normal
    }
}

// What it says ------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Head(&'static str),
    /// The heading that also says who is being moved.
    PlaceHead,
    Row(Vec<Cap>, &'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Cap {
    /// A key or a button.
    Key(String),
    /// What stands between two of them.
    Join(&'static str),
}

/// The lines of each form.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Content {
    folded: Vec<Line>,
    normal: Vec<Line>,
    place: Vec<Line>,
    /// Buttons take more room: the columns are measured.
    measured: bool,
}

/// The key that folds the panel. If another action of the scene has the same one, that action wins and the
/// panel does not fold.
fn fold_key(binds: &Bindings) -> Option<String> {
    let keys = binds.get(Action::FoldPanel);
    chord(keys).filter(|_| binds.taken_by(Action::FoldPanel, keys).is_none())
}

fn group(head: Line, rows: Vec<Option<Line>>) -> Vec<Line> {
    let rows: Vec<Line> = rows.into_iter().flatten().collect();
    if rows.is_empty() { rows } else { std::iter::once(head).chain(rows).collect() }
}

fn show_controls(binds: &Bindings) -> Vec<Line> {
    fold_key(binds).map(|k| Line::Row(vec![Cap::Key(k)], "Show controls")).into_iter().collect()
}

/// The controller's side of `content`: what its buttons and sticks do in `tick_frame`, and nothing else.
/// Folding has no button, so that row is only there while folded, with its key.
fn pad_content(binds: &Bindings) -> Content {
    let row = |actions: &[PadAction], label: &'static str| -> Option<Line> {
        let caps = pad_caps(&actions.iter().map(|&a| binds.get_pad(a)).filter(|b| b.button != 0).collect::<Vec<_>>());
        (!caps.is_empty()).then_some(Line::Row(caps, label))
    };
    let key = |t: &str| Cap::Key(t.to_owned());
    let mut normal = group(Line::Head("SCENE"), vec![
        row(&[PadAction::NextStage, PadAction::PrevStage], "Next / previous stage"),
        row(&[PadAction::NextPack, PadAction::PrevPack], "Next / previous animation"),
        row(&[PadAction::SpeedUp, PadAction::SpeedDown], "Faster / slower"),
        row(&[PadAction::CycleOutfit], "Change outfit"),
        row(&[PadAction::EndScene], "End scene"),
    ]);
    // The camera does not listen while a button of these is held, so a trigger among them cannot zoom.
    let busy = binds.scene_used_pad_modifiers();
    let free = |b: u32| busy & b == 0;
    let zoom = match (free(gamepad::BTN_RT), free(gamepad::BTN_LT)) {
        (true, true) => Some((vec![gamepad::BTN_RT, gamepad::BTN_LT], "Zoom in / out")),
        (true, false) => Some((vec![gamepad::BTN_RT], "Zoom in")),
        (false, true) => Some((vec![gamepad::BTN_LT], "Zoom out")),
        (false, false) => None,
    };
    normal.extend(group(Line::Head("VIEW"), vec![
        row(&[PadAction::CycleCamera], "Change camera"),
        Some(Line::Row(vec![key("Right stick")], "Look")),
        zoom.map(|(b, label)| Line::Row(b.into_iter().map(|b| Cap::Key(button_name(b))).collect(), label)),
    ]));
    let mut place = normal.clone();
    // Held, `mover` turns the sticks and the D-pad into moving.
    let mover = binds.move_mod_mask();
    let moving = |with: Vec<Cap>, label: &'static str| -> Option<Line> {
        let held = (0..32).map(|i| 1u32 << i).filter(|b| mover & b != 0);
        let caps = held.flat_map(|b| [Cap::Key(button_name(b)), Cap::Join("+")]).chain(with).collect();
        (mover != 0).then_some(Line::Row(caps, label))
    };
    let who = || moving(vec![key("R3")], "Choose who to move");
    let go = || moving(vec![key("Left stick")], "Move");
    let either = |arrows: &str| vec![key(&format!("Right stick {arrows}")), Cap::Join("or"), key(&format!("D-pad {arrows}"))];
    normal.extend(group(Line::Head("PLACE"), vec![who(), go()]));
    place.extend(group(Line::PlaceHead, vec![
        who(),
        go(),
        moving(either("\u{2191}\u{2193}"), "Up / down"),
        moving(either("\u{2190}\u{2192}"), "Rotate"),
        row(&[PadAction::ResetPos], "Reset position"),
        row(&[PadAction::ErectDown, PadAction::ErectUp], "Angle down / up"),
    ]));
    Content { folded: show_controls(binds), normal, place, measured: true }
}

/// Buttons of one row. A held button they share is said once.
fn pad_caps(binds: &[PadBind]) -> Vec<Cap> {
    let mut caps = Vec::new();
    for (i, b) in binds.iter().enumerate() {
        if b.modifier != 0 && (i == 0 || binds[i - 1].modifier != b.modifier) {
            caps.extend((i != 0).then_some(Cap::Join("/")));
            caps.extend([Cap::Key(button_name(b.modifier)), Cap::Join("+")]);
        } else if i != 0 && binds[i - 1].modifier != b.modifier {
            caps.push(Cap::Join("/"));
        }
        caps.push(Cap::Key(button_name(b.button)));
    }
    caps
}

/// With both names: the mod reads PlayStation and Xbox controllers alike and cannot tell which one it is.
fn button_name(b: u32) -> String {
    match b {
        gamepad::BTN_DPAD_UP => "D-pad \u{2191}".to_owned(),
        gamepad::BTN_DPAD_DOWN => "D-pad \u{2193}".to_owned(),
        gamepad::BTN_DPAD_LEFT => "D-pad \u{2190}".to_owned(),
        gamepad::BTN_DPAD_RIGHT => "D-pad \u{2192}".to_owned(),
        _ => keybinds::pad_btn_to_display_name(b).to_owned(),
    }
}

fn content(binds: &Bindings) -> Content {
    let row = |actions: &[Action], label: &'static str| -> Option<Line> {
        let keys: Vec<Cap> = actions.iter().filter_map(|&a| chord(binds.get(a))).map(Cap::Key).collect();
        (!keys.is_empty()).then_some(Line::Row(keys, label))
    };
    let fold = || fold_key(binds).map(|k| Line::Row(vec![Cap::Key(k)], "Hide controls"));
    let mut normal = group(Line::Head("SCENE"), vec![
        row(&[Action::NextStage, Action::PrevStage], "Next / previous stage"),
        row(&[Action::NextPack, Action::PrevPack], "Next / previous animation"),
        row(&[Action::SpeedUp, Action::SpeedDown], "Faster / slower"),
        row(&[Action::CycleOutfit], "Change outfit"),
        row(&[Action::EndScene], "End scene"),
    ]);
    normal.extend(group(Line::Head("VIEW"), vec![
        row(&[Action::CycleCamera], "Change camera"),
        row(&[Action::CamPitchUp, Action::CamPitchDown, Action::CamYawLeft, Action::CamYawRight], "Look (or mouse)"),
        row(&[Action::CamZoomIn, Action::CamZoomOut], "Zoom (or wheel)"),
    ]));
    let mut place = normal.clone();
    let who = || row(&[Action::NudgeTarget], "Choose who to move");
    normal.extend(group(Line::Head("PLACE"), vec![who()]));
    place.extend(group(Line::PlaceHead, vec![
        who(),
        row(&[Action::NudgeLeft, Action::NudgeRight], "Left / right"),
        row(&[Action::NudgeForward, Action::NudgeBack], "Forward / back"),
        row(&[Action::NudgeUp, Action::NudgeDown], "Up / down"),
        row(&[Action::NudgeRotLeft, Action::NudgeRotRight], "Rotate"),
        row(&[Action::NudgeReset], "Reset position"),
        row(&[Action::ErectDown, Action::ErectUp], "Angle down / up"),
        row(&[Action::MoveMod], "Hold + WASD: move both"),
    ]));
    normal.extend(fold());
    place.extend(fold());
    Content { folded: show_controls(binds), normal, place, measured: false }
}

/// Of the two keys an action may have, the first one named the same on every keyboard layout.
fn chord(pair: KeyPair) -> Option<String> {
    let keys: Vec<KeyChord> = [pair.0, pair.1].into_iter().filter(|c| !c.is_none()).collect();
    let c = keys.iter().find(|c| !crate::scene_prompts::is_layout_key(c.key)).or(keys.first())?;
    Some(if c.modifier == 0 { key_name(c.key) } else { format!("{}+{}", key_name(c.modifier), key_name(c.key)) })
}

/// Short, as printed on the key.
fn key_name(vk: i32) -> String {
    match vk {
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x2D => "Ins",
        0x2E => "Del",
        0x60..=0x69 => return format!("Num {}", vk - 0x60),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return keybinds::vk_to_name(vk),
    }
    .to_owned()
}

// The picture -------------------------------------------------------------------------------------

/// Sizes are in units of a 1080-line screen. The picture has twice the pixels, for larger screens.
const SCALE: f32 = 2.0;
const SCREEN: (f32, f32) = (1920.0, 1080.0);
const MARGIN: f32 = 28.0;
const WIDTH: f32 = 372.0;
const FOLDED_WIDTH: f32 = 212.0;
const PAD: f32 = 12.0;
const ROW_H: f32 = 25.0;
const HEAD_H: f32 = 26.0;
const LABEL_X: f32 = 158.0;
const GAP: f32 = 4.0;

const BOX: [u8; 4] = [20, 20, 28, 214];
const CAP: [u8; 3] = [62, 62, 76];
const WHITE: [u8; 3] = [240, 240, 244];
const PINK: [u8; 3] = [255, 92, 168];

/// A part of the picture, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Part {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Parts {
    folded: Part,
    normal: Part,
    place: Part,
    /// One for each of `TARGETS`, laid over `place`.
    who: [Part; 3],
    /// Where they go inside `place`.
    who_y: f32,
}

struct Painted {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    parts: Parts,
}

fn height_of(lines: &[Line]) -> f32 {
    let body: f32 = lines.iter().map(|l| if matches!(l, Line::Row(..)) { ROW_H } else { HEAD_H }).sum();
    if lines.is_empty() { 0.0 } else { body + PAD * 2.0 - 4.0 }
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: f32, h: f32) -> Self {
        let (w, h) = ((w * SCALE).ceil() as usize, (h * SCALE).ceil() as usize);
        // Clear white: a see-through edge never darkens the text.
        Self { w, h, px: [255u8, 255, 255, 0].repeat(w * h) }
    }

    /// Lays a colour over a pixel; colours are not multiplied by alpha.
    fn blend(&mut self, x: usize, y: usize, c: [u8; 3], a: f32) {
        if x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let p = &mut self.px[(y * self.w + x) * 4..][..4];
        let under = f32::from(p[3]) / 255.0 * (1.0 - a);
        let out = a + under;
        for i in 0..3 {
            p[i] = ((f32::from(c[i]) * a + f32::from(p[i]) * under) / out).round() as u8;
        }
        p[3] = (out * 255.0).round() as u8;
    }

    /// A box with round corners, in units.
    fn round_box(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3], a: f32) {
        let [x, y, w, h, r] = [x, y, w, h, r].map(|v| v * SCALE);
        for py in y as usize..(y + h).ceil() as usize {
            for px in x as usize..(x + w).ceil() as usize {
                let dx = ((px as f32 + 0.5 - (x + w / 2.0)).abs() - (w / 2.0 - r)).max(0.0);
                let dy = ((py as f32 + 0.5 - (y + h / 2.0)).abs() - (h / 2.0 - r)).max(0.0);
                let cover = (r + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                self.blend(px, py, c, a * cover);
            }
        }
    }

    /// Text with its middle at `cy`, starting at `x` (units).
    fn text(&mut self, ink: &Ink, x: f32, cy: f32, c: [u8; 3]) {
        let (x, y) = ((x * SCALE).round() as usize, (cy * SCALE - ink.h as f32 / 2.0).round().max(0.0) as usize);
        for (i, &v) in ink.cover.iter().enumerate() {
            if v != 0 {
                self.blend(x + i % ink.w, y + i / ink.w, c, f32::from(v) / 255.0);
            }
        }
    }
}

struct Ink {
    w: usize,
    h: usize,
    cover: Vec<u8>,
}

impl Ink {
    fn units(&self) -> f32 {
        self.w as f32 / SCALE
    }
}

use gdi::Pen;

mod gdi {
    use super::{Ink, SCALE};
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::*;

    /// Windows' text drawing into memory. Never touches a window or the screen.
    pub struct Pen {
        dc: HDC,
        bitmap: HBITMAP,
        fonts: [HFONT; 3],
        old: [HGDIOBJ; 2],
        bits: *mut u32,
    }
    const W: i32 = 1024;
    const H: i32 = 96;

    #[derive(Clone, Copy)]
    pub enum Face {
        Label = 0,
        Key = 1,
        Head = 2,
    }

    impl Pen {
        pub fn new() -> Result<Self, String> {
            // SAFETY: plain GDI calls on objects made here; `Drop` frees whatever was made.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                if dc.is_null() {
                    return Err("Windows gave no drawing context".into());
                }
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = W;
                info.bmiHeader.biHeight = -H;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                let mut pen = Self { dc, bitmap, fonts: [std::ptr::null_mut(); 3], old: [std::ptr::null_mut(); 2], bits: bits.cast() };
                if bitmap.is_null() || bits.is_null() {
                    return Err("Windows gave no bitmap".into());
                }
                pen.old[0] = SelectObject(dc, bitmap);
                for (i, (size, weight)) in [(16.5, 400), (13.5, 700), (14.0, 700)].into_iter().enumerate() {
                    let mut f: LOGFONTW = std::mem::zeroed();
                    f.lfHeight = -((size * SCALE) as i32);
                    f.lfWeight = weight;
                    f.lfQuality = ANTIALIASED_QUALITY as _;
                    for (to, c) in f.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
                        *to = c;
                    }
                    pen.fonts[i] = CreateFontIndirectW(&f);
                    if pen.fonts[i].is_null() {
                        return Err("Windows gave no font".into());
                    }
                }
                pen.old[1] = SelectObject(dc, pen.fonts[0]);
                SetTextColor(dc, 0x00FF_FFFF);
                SetBkColor(dc, 0);
                SetBkMode(dc, OPAQUE as _);
                Ok(pen)
            }
        }

        pub fn ink(&self, text: &str, face: Face) -> Result<Ink, String> {
            let t: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: `bits` is the W x H bitmap selected into `dc`; the size is cut to it.
            unsafe {
                SelectObject(self.dc, self.fonts[face as usize]);
                std::slice::from_raw_parts_mut(self.bits, (W * H) as usize).fill(0);
                let mut size: SIZE = std::mem::zeroed();
                if GetTextExtentPoint32W(self.dc, t.as_ptr(), t.len() as i32, &mut size) == 0
                    || TextOutW(self.dc, 0, 0, t.as_ptr(), t.len() as i32) == 0
                {
                    return Err(format!("Windows could not draw '{text}'"));
                }
                let _ = GdiFlush();
                let (w, h) = (size.cx.clamp(1, W) as usize, size.cy.clamp(1, H) as usize);
                let bits = std::slice::from_raw_parts(self.bits, (W * H) as usize);
                let cover = (0..w * h).map(|i| (bits[i / w * W as usize + i % w] >> 8) as u8).collect();
                Ok(Ink { w, h, cover })
            }
        }
    }

    impl Drop for Pen {
        fn drop(&mut self) {
            // SAFETY: objects made in `new`, put out of use before they are deleted.
            unsafe {
                for o in self.old.into_iter().filter(|o| !o.is_null()) {
                    SelectObject(self.dc, o);
                }
                for f in self.fonts.into_iter().filter(|f| !f.is_null()) {
                    DeleteObject(f);
                }
                if !self.bitmap.is_null() {
                    DeleteObject(self.bitmap);
                }
                DeleteDC(self.dc);
            }
        }
    }
}

fn cap_ink(pen: &Pen, cap: &Cap) -> Result<Ink, String> {
    match cap {
        Cap::Key(t) => pen.ink(t, gdi::Face::Key),
        Cap::Join(t) => pen.ink(t, gdi::Face::Label),
    }
}
fn cap_width(ink: &Ink, cap: &Cap) -> f32 {
    if matches!(cap, Cap::Key(_)) { (ink.units() + 11.0).max(22.0) } else { ink.units() }
}

fn paint(content: &Content) -> Result<Painted, String> {
    use gdi::Face;
    let pen = Pen::new()?;
    let hs = [&content.folded, &content.normal, &content.place].map(|l| height_of(l));
    let (mut width, mut label_x) = (WIDTH, LABEL_X);
    if content.measured {
        let (mut caps_w, mut label_w) = (0f32, 0f32);
        for line in content.normal.iter().chain(&content.place) {
            let Line::Row(caps, label) = line else { continue };
            let mut w = 0.0;
            for c in caps {
                w += cap_width(&cap_ink(&pen, c)?, c) + 4.0;
            }
            caps_w = caps_w.max(w);
            label_w = label_w.max(pen.ink(label, Face::Label)?.units());
        }
        label_x = PAD + caps_w + 6.0;
        width = WIDTH.max(label_x + label_w + PAD);
    }
    let total = hs.iter().sum::<f32>() + GAP * 6.0 + HEAD_H * 3.0;
    let mut cv = Canvas::new(width, total);
    let mut parts = Parts::default();
    let part = |y: f32, w: f32, h: f32| Part { x: 0.0, y: y * SCALE, w: w * SCALE, h: h * SCALE };
    let mut top = 0.0;
    for (i, lines) in [&content.folded, &content.normal, &content.place].into_iter().enumerate() {
        let (w, h) = (if i == 0 { FOLDED_WIDTH } else { width }, hs[i]);
        let at = part(top, w, h);
        *[&mut parts.folded, &mut parts.normal, &mut parts.place][i] = at;
        if h > 0.0 {
            cv.round_box(0.0, top, w, h, 7.0, [BOX[0], BOX[1], BOX[2]], f32::from(BOX[3]) / 255.0);
        }
        let mut y = top + PAD - 2.0;
        for line in lines {
            match line {
                Line::Head(t) => {
                    cv.text(&pen.ink(t, Face::Head)?, PAD, y + HEAD_H / 2.0, PINK);
                    y += HEAD_H;
                }
                Line::PlaceHead => {
                    cv.text(&pen.ink("PLACE", Face::Head)?, PAD, y + HEAD_H / 2.0, PINK);
                    parts.who_y = (y - top) * SCALE;
                    y += HEAD_H;
                }
                Line::Row(keys, label) => {
                    let mut x = PAD;
                    for k in keys {
                        let ink = cap_ink(&pen, k)?;
                        let cap = cap_width(&ink, k);
                        if matches!(k, Cap::Key(_)) {
                            cv.round_box(x, y + 2.5, cap, ROW_H - 5.0, 4.0, CAP, 1.0);
                        }
                        cv.text(&ink, x + (cap - ink.units()) / 2.0, y + ROW_H / 2.0, WHITE);
                        x += cap + 4.0;
                    }
                    let left = if i == 0 { x + 6.0 } else { label_x.max(x + 6.0) };
                    cv.text(&pen.ink(label, Face::Label)?, left, y + ROW_H / 2.0, WHITE);
                    y += ROW_H;
                }
            }
        }
        top += h + GAP;
    }
    for (i, t) in TARGETS.into_iter().enumerate() {
        parts.who[i] = part(top, width, HEAD_H);
        cv.text(&pen.ink(t.text(), Face::Head)?, label_x, top + HEAD_H / 2.0, WHITE);
        top += HEAD_H + GAP;
    }
    Ok(Painted { width: cv.w as u32, height: cv.h as u32, rgba: cv.px, parts })
}

/// A sprite as the game takes it: middle and size as a share of the screen, then the part of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sprite {
    at: [f32; 4],
    uv: [f32; 4],
}

fn sprites(view: View, parts: &Parts, size: (u32, u32)) -> Vec<Sprite> {
    let main = match view {
        View::Folded => parts.folded,
        View::Normal => parts.normal,
        View::Place(_) => parts.place,
    };
    let (left, top) = (SCREEN.0 - MARGIN - main.w / SCALE, SCREEN.1 - MARGIN - main.h / SCALE);
    let sprite = |p: Part, x: f32, y: f32| {
        let (w, h) = (p.w / SCALE, p.h / SCALE);
        let (tw, th) = (size.0 as f32, size.1 as f32);
        Sprite {
            at: [(x + w / 2.0) / SCREEN.0, (y + h / 2.0) / SCREEN.1, w / SCREEN.0, h / SCREEN.1],
            uv: [p.x / tw, p.y / th, (p.x + p.w) / tw, (p.y + p.h) / th],
        }
    };
    let mut out = Vec::with_capacity(2);
    if main.h > 0.0 {
        out.push(sprite(main, left, top));
        if let View::Place(t) = view {
            out.push(sprite(parts.who[t as usize], left, top + parts.who_y / SCALE));
        }
    }
    out
}

// Drawing it --------------------------------------------------------------------------------------

/// The functions of `ViceHook.dll` used here.
#[derive(Clone, Copy)]
struct Hook {
    register: unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn()),
    wait: unsafe extern "C" fn(u32),
    init: unsafe extern "C" fn(u64),
    push: unsafe extern "C" fn(u64),
    call: unsafe extern "C" fn() -> *mut u64,
    /// A C++ bool: only the low byte means anything.
    exists: unsafe extern "C" fn(u64) -> u8,
}

impl Hook {
    fn find() -> Result<Self, String> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let name: Vec<u16> = "ViceHook.dll\0".encode_utf16().collect();
        let module = unsafe { GetModuleHandleW(name.as_ptr()) };
        if module.is_null() {
            return Err("ViceHook.dll is not loaded".into());
        }
        let get = |n: &CStr| {
            unsafe { GetProcAddress(module, n.as_ptr().cast()) }
                .map(|f| f as *const () as usize)
                .ok_or_else(|| format!("ViceHook.dll has no {}", n.to_string_lossy()))
        };
        // SAFETY: exported functions with these signatures in every ViceHook since 0.6.
        unsafe {
            Ok(Self {
                register: std::mem::transmute::<usize, unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn())>(get(c"scriptRegister")?),
                wait: std::mem::transmute::<usize, unsafe extern "C" fn(u32)>(get(c"scriptWait")?),
                init: std::mem::transmute::<usize, unsafe extern "C" fn(u64)>(get(c"nativeInit")?),
                push: std::mem::transmute::<usize, unsafe extern "C" fn(u64)>(get(c"nativePush64")?),
                call: std::mem::transmute::<usize, unsafe extern "C" fn() -> *mut u64>(get(c"nativeCall")?),
                exists: std::mem::transmute::<usize, unsafe extern "C" fn(u64) -> u8>(get(c"nativeExists")?),
            })
        }
    }

    /// Only from our script. `None` when the call gave no result.
    fn native(&self, hash: u64, args: &[u64]) -> Option<u64> {
        unsafe {
            (self.init)(hash);
            args.iter().for_each(|&a| (self.push)(a));
            let r = (self.call)();
            (!r.is_null()).then(|| r.read_unaligned())
        }
    }

    fn draw(&self, key: u64, s: &Sprite) -> bool {
        let f = |v: f32| u64::from(v.to_bits());
        let [x, y, w, h] = s.at.map(f);
        let [u1, v1, u2, v2] = s.uv.map(f);
        let hash = u64::from(joaat32(PICTURE_NAME));
        self.native(N_DRAW, &[key, hash, x, y, w, h, 0, 255, 255, 255, 255, u1, v1, u2, v2]).is_some()
    }
}

#[derive(Default)]
struct Stats {
    frames: u32,
    missed: u32,
    total_us: u64,
    max_us: u64,
}

struct Run {
    hook: Option<Hook>,
    /// The words of the picture asked for last.
    content: Option<Content>,
    painting: bool,
    painted: Option<Painted>,
    /// What VISE holds: its key, its size and where everything is.
    held: Option<(u64, (u32, u32), Parts)>,
    checked: bool,
    last_used: u64,
    next_release: u64,
    last_frame: Option<u32>,
    stats: Stats,
}

impl Run {
    const fn new() -> Self {
        Self {
            hook: None,
            content: None,
            painting: false,
            painted: None,
            held: None,
            checked: false,
            last_used: 0,
            next_release: 0,
            last_frame: None,
            stats: Stats { frames: 0, missed: 0, total_us: 0, max_us: 0 },
        }
    }
}

fn fail(why: &str) {
    if !FAILED.swap(true, Ordering::AcqRel) {
        tracing::warn!("intimacy/scene_panel: NOT DRAWN: {why}; the three native prompts are used in this scene");
    }
}

/// The panel is on screen, starting, or left out on purpose: no native prompts then.
pub fn covers(now: u64) -> bool {
    enabled()
        && !FAILED.load(Ordering::Acquire)
        && SINCE.load(Ordering::Acquire) != 0
        && now.saturating_sub(LAST_OK.load(Ordering::Acquire)) < STALE_MS
}

/// One of the placement keys or buttons was used.
pub fn place_used(now: u64) {
    PLACE_UNTIL.store(now + PLACE_MS, Ordering::Relaxed);
}

/// Once per frame from the mod's own tick, in and out of a scene.
pub fn frame(now: u64, paused: bool, binds: &Bindings, fold_pressed: bool, target: Target) {
    if !enabled() || crate::automation::ui_hidden_at(now) || !crate::is_scene_active() {
        if SINCE.swap(0, Ordering::AcqRel) != 0 {
            PLACE_UNTIL.store(0, Ordering::Relaxed);
        }
        return;
    }
    let now = now.max(1);
    TARGET.store(target as u8, Ordering::Relaxed);
    follow_device(now, SINCE.load(Ordering::Relaxed) == 0);
    if SINCE.load(Ordering::Relaxed) == 0 {
        FAILED.store(false, Ordering::Release);
        TOLD_STALE.store(false, Ordering::Relaxed);
        LAST_OK.store(now, Ordering::Release);
        SINCE.store(now, Ordering::Release);
        let mut r = run();
        r.stats = Stats::default();
        r.last_frame = None;
    }
    if paused {
        // Scripts stand still: not a fault of the panel.
        LAST_OK.store(now, Ordering::Release);
        return;
    }
    if FAILED.load(Ordering::Acquire) {
        return;
    }
    if fold_key(binds).is_none() {
        FOLDED.store(false, Ordering::Relaxed);
    } else if fold_pressed {
        let folded = !FOLDED.fetch_xor(true, Ordering::Relaxed);
        tracing::info!("intimacy/scene_panel: {}", if folded { "folded" } else { "unfolded" });
    }
    if let Err(why) = prepare(binds) {
        fail(&why);
    }
    if now.saturating_sub(LAST_OK.load(Ordering::Acquire)) >= STALE_MS && !TOLD_STALE.swap(true, Ordering::Relaxed) {
        let r = run();
        let why = if r.painting || r.painted.is_some() {
            "VISE has not taken the picture"
        } else if r.held.is_some() && !r.checked {
            "the game does not find the picture"
        } else {
            "our script does not run"
        };
        tracing::warn!("intimacy/scene_panel: NOT DRAWN for {STALE_MS} ms: {why}; the three native prompts are used until it is");
    }
}

/// Gets the script and the picture going, and a new picture when the keys or the device change.
fn prepare(binds: &Bindings) -> Result<(), String> {
    if crate::vise_phone::picture_api().is_none() {
        return Err("there is no VISE that takes pictures".into());
    }
    let mut r = run();
    if r.hook.is_none() {
        let hook = Hook::find()?;
        for n in [N_DRAW, N_IN_DICT, N_FRAME] {
            if unsafe { (hook.exists)(n) } == 0 {
                return Err(format!("ViceHook does not know the game function {n:#018x}"));
            }
        }
        let module = own_module()?;
        r.hook = Some(hook);
        drop(r);
        unsafe { (hook.register)(module, script) };
        tracing::info!("intimacy/scene_panel: script handed to ViceHook");
        r = run();
    }
    if r.painting {
        return Ok(());
    }
    let words = if ON_PAD.load(Ordering::Relaxed) { pad_content(binds) } else { content(binds) };
    if r.content.as_ref() == Some(&words) {
        return Ok(());
    }
    r.content = Some(words.clone());
    r.painting = true;
    drop(r);
    let work = move || {
        let begun = Instant::now();
        let done = paint(&words);
        let mut r = run();
        r.painting = false;
        match done {
            Ok(p) => {
                tracing::info!("intimacy/scene_panel: painted {}x{} in {} ms", p.width, p.height, begun.elapsed().as_millis());
                r.painted = Some(p);
                PENDING.store(true, Ordering::Release);
            }
            Err(why) => {
                r.content = None;
                drop(r);
                fail(&why);
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("intimacy-panel".into()).spawn(work) {
        let mut r = run();
        r.painting = false;
        r.content = None;
        return Err(format!("no painting thread ({e})"));
    }
    Ok(())
}

fn own_module() -> Result<*mut c_void, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
    };
    let mut m = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let ok = unsafe { GetModuleHandleExW(flags, script as *const () as *const u16, &mut m) };
    if ok == 0 || m.is_null() { Err("Windows does not know our own module".into()) } else { Ok(m) }
}

/// Our script. ViceHook runs it on the game's script thread; it never returns.
unsafe extern "C" fn script() {
    let Some(hook) = run().hook else { return };
    loop {
        let wait = std::panic::catch_unwind(|| script_step(crate::now_ms())).unwrap_or_else(|_| {
            fail("our script broke");
            1_000
        });
        unsafe { (hook.wait)(wait) };
    }
}

/// From natives that game scripts run, the way the phone's pictures already go. Free when idle.
#[inline]
pub fn script_tick() {
    if PENDING.load(Ordering::Acquire) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        upload(crate::now_ms(), &NEXT);
    }
}

/// Hands the painted picture to VISE. Each caller has its own `next`: VISE may refuse one and take it from
/// the other.
fn upload(now: u64, next: &AtomicU64) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if now < next.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some((ctx, put)) = crate::vise_phone::picture_api()
        && let Some(p) = RUN.try_lock().ok().and_then(|mut r| r.painted.take())
    {
        PENDING.store(false, Ordering::Release);
        let mut key = 0;
        // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
        let status = unsafe { put(ctx as *mut c_void, PICTURE.as_ptr(), p.width, p.height, p.rgba.as_ptr(), p.rgba.len(), &mut key) };
        let mut r = run();
        match status {
            OK if key != 0 => {
                tracing::info!("intimacy/scene_panel: VISE took the picture (key {key:#018x})");
                r.held = Some((key, (p.width, p.height), p.parts));
                r.checked = false;
                r.last_used = now;
            }
            UNAVAILABLE => {
                next.store(now + RETRY_MS, Ordering::Relaxed);
                if r.painted.is_none() {
                    r.painted = Some(p);
                }
                PENDING.store(true, Ordering::Release);
            }
            _ => {
                // Painted again in the next scene.
                r.content = None;
                drop(r);
                fail(&if status == FULL { "VISE's 64 pictures are taken".to_owned() } else { format!("VISE refused the picture (status {status})") });
            }
        }
    }
    BUSY.store(false, Ordering::Release);
}

/// One turn of the script. Returns how long to wait, in ms; 0 is the next frame.
fn script_step(now: u64) -> u32 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let wanted = enabled() && crate::is_scene_active() && SINCE.load(Ordering::Acquire) != 0 && !FAILED.load(Ordering::Acquire);
    if !wanted {
        report(&mut run(), true);
        give_back(now);
        return 100;
    }
    if PENDING.load(Ordering::Acquire) {
        upload(now, &NEXT);
    }
    let hidden = crate::rva::is_game_paused()
        || crate::rva::is_cellphone_active()
        || crate::native_ui::is_modal_open();
    let mut r = run();
    let Some(hook) = r.hook else { return 100 };
    let Some((key, size, parts)) = r.held else { return 0 };
    if hidden {
        LAST_OK.store(now, Ordering::Release);
        r.last_used = now;
        r.last_frame = None;
        return 0;
    }
    let (checked, last) = (r.checked, r.last_frame);
    // Never held across a call into the game.
    drop(r);
    let begun = Instant::now();
    if !checked {
        let hash = u64::from(joaat32(PICTURE_NAME));
        if hook.native(N_IN_DICT, &[key, hash]).is_none_or(|v| v & 0xFF == 0) {
            return 0;
        }
        run().checked = true;
    }
    let Some(frame) = hook.native(N_FRAME, &[]).map(|v| v as u32) else {
        fail("the game's frame number cannot be read");
        return 0;
    };
    if Some(frame) == last {
        return 0;
    }
    for s in sprites(view(now), &parts, size) {
        if !hook.draw(key, &s) {
            fail("the game's sprite call was refused");
            return 0;
        }
    }
    let mut r = run();
    if let Some(last) = last {
        r.stats.missed += frame.wrapping_sub(last).saturating_sub(1).min(1_000);
    }
    r.last_frame = Some(frame);
    r.last_used = now;
    LAST_OK.store(now, Ordering::Release);
    TOLD_STALE.store(false, Ordering::Relaxed);
    let us = begun.elapsed().as_micros() as u64;
    r.stats.frames += 1;
    r.stats.total_us += us;
    r.stats.max_us = r.stats.max_us.max(us);
    if r.stats.frames == 1 {
        tracing::info!("intimacy/scene_panel: DRAWING: the game has the picture and got the first frame ({:?})", view(now));
    } else if r.stats.frames == REPORT_FRAMES {
        report(&mut r, false);
    }
    0
}

fn report(r: &mut Run, end: bool) {
    let s = &r.stats;
    if s.frames != 0 {
        tracing::info!(
            "intimacy/scene_panel: {}: {} frames drawn, {} us each (longest {} us), {} game frames without it",
            if end { "scene over" } else { "COST" },
            s.frames,
            s.total_us / u64::from(s.frames),
            s.max_us,
            s.missed
        );
    }
    if end {
        r.stats = Stats::default();
    }
}

/// Outside of a scene VISE gets its picture back.
fn give_back(now: u64) {
    let key = {
        let mut r = run();
        if r.painting {
            return;
        }
        r.painted = None;
        PENDING.store(false, Ordering::Release);
        r.content = None;
        let Some((key, ..)) = r.held else { return };
        if now < r.last_used + RELEASE_AFTER_MS || now < r.next_release {
            return;
        }
        r.next_release = now + 1_000;
        key
    };
    // An older VISE keeps it: the next scene puts its own in the same place.
    let Some((ctx, release)) = crate::vise_phone::picture_release_api() else { return };
    let status = unsafe { release(ctx as *mut c_void, key) };
    if status == OK || status == NOT_FOUND {
        run().held = None;
        tracing::info!("intimacy/scene_panel: picture given back to VISE");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybinds::Preset;
    use crate::sim::isolated;
    use std::sync::atomic::{AtomicI32, AtomicU32};

    fn row(lines: &[Line], label: &str) -> Option<Vec<String>> {
        lines.iter().find_map(|l| match l {
            Line::Row(k, t) if *t == label => Some(
                k.iter().map(|c| match c { Cap::Key(t) => t.clone(), Cap::Join(t) => (*t).to_owned() }).collect(),
            ),
            _ => None,
        })
    }

    #[test]
    fn says_every_control_with_the_real_keys() {
        let mut b = Bindings::for_preset(Preset::VodkaSafe);
        let c = content(&b);
        for (label, keys) in [
            ("Next / previous stage", vec!["PgUp", "PgDn"]),
            ("Next / previous animation", vec!["Ins", "Del"]),
            ("Faster / slower", vec!["Num +", "Num -"]),
            ("Change outfit", vec!["F9"]),
            ("End scene", vec!["Backspace"]),
            ("Change camera", vec!["F6"]),
            ("Hide controls", vec!["Num ."]),
            ("Choose who to move", vec!["Num 0"]),
        ] {
            assert_eq!(row(&c.normal, label).unwrap(), keys, "{label}");
            assert_eq!(row(&c.place, label).unwrap(), keys, "{label}");
        }
        for (label, keys) in [
            ("Left / right", vec!["Num 4", "Num 6"]),
            ("Forward / back", vec!["Num 8", "Num 2"]),
            ("Up / down", vec!["Num 9", "Num 7"]),
            ("Rotate", vec!["Num /", "Num *"]),
            ("Reset position", vec!["Num 5"]),
            ("Angle down / up", vec!["Num 1", "Num 3"]),
        ] {
            assert_eq!(row(&c.place, label).unwrap(), keys, "{label}");
            assert!(row(&c.normal, label).is_none(), "{label}: only while placing");
        }
        assert_eq!(c.folded, [Line::Row(vec![Cap::Key("Num .".into())], "Show controls")]);
        assert!(c.place.contains(&Line::PlaceHead) && !c.normal.contains(&Line::PlaceHead));

        // Rebound, unbound and combined keys are said as they are.
        b.keys[Action::EndScene.idx()] = KeyPair::single(0x7B);
        b.keys[Action::CycleOutfit.idx()] = KeyPair::NONE;
        b.keys[Action::NudgeReset.idx()] = KeyPair::combo(keybinds::VK_CONTROL, i32::from(b'R'));
        let c = content(&b);
        assert_eq!(row(&c.normal, "End scene").unwrap(), ["F12"]);
        assert!(row(&c.normal, "Change outfit").is_none());
        assert_eq!(row(&c.place, "Reset position").unwrap(), ["Ctrl+R"]);

        b.keys[Action::FoldPanel.idx()] = KeyPair::single(i32::from(b'H'));
        let c = content(&b);
        assert_eq!(row(&c.folded, "Show controls").unwrap(), ["H"]);
        assert_eq!(row(&c.place, "Hide controls").unwrap(), ["H"]);

        // The fold key taken by an action, by hand in the file: it stays that action's.
        b.keys[Action::CycleOutfit.idx()] = b.get(Action::FoldPanel);
        for keys in [b.get(Action::FoldPanel), KeyPair::NONE] {
            b.keys[Action::FoldPanel.idx()] = keys;
            let c = content(&b);
            assert!(fold_key(&b).is_none() && c.folded.is_empty() && row(&c.normal, "Hide controls").is_none());
        }
    }

    #[test]
    fn every_preset_can_fold() {
        for (p, key) in [(Preset::Default, "Num ."), (Preset::Tkl, "N"), (Preset::VodkaSafe, "Num ."), (Preset::VodkaTkl, "N")] {
            assert_eq!(fold_key(&Bindings::for_preset(p)).as_deref(), Some(key));
        }
    }

    #[test]
    fn says_what_the_controller_really_does() {
        let mut b = Bindings::for_preset(Preset::VodkaSafe);
        for (swapped, act, mv) in [(false, "L1/LB", "R1/RB"), (true, "R1/RB", "L1/LB")] {
            b.pad = Bindings::pad_defaults(swapped);
            let c = pad_content(&b);
            for (label, caps) in [
                ("Next / previous stage", vec![act, "+", "D-pad \u{2192}", "D-pad \u{2190}"]),
                ("Next / previous animation", vec![act, "+", "Square/X", "Cross/A"]),
                ("Faster / slower", vec![act, "+", "D-pad \u{2191}", "D-pad \u{2193}"]),
                ("Change outfit", vec![act, "+", "Triangle/Y"]),
                ("End scene", vec![act, "+", "Circle/B"]),
                ("Change camera", vec![act, "+", mv]),
                ("Look", vec!["Right stick"]),
                ("Zoom in / out", vec!["R2/RT", "L2/LT"]),
                ("Choose who to move", vec![mv, "+", "R3"]),
                ("Move", vec![mv, "+", "Left stick"]),
            ] {
                assert_eq!(row(&c.normal, label).unwrap(), caps, "{label}");
                assert_eq!(row(&c.place, label).unwrap(), caps, "{label}");
            }
            for (label, caps) in [
                ("Up / down", vec![mv, "+", "Right stick \u{2191}\u{2193}", "or", "D-pad \u{2191}\u{2193}"]),
                ("Rotate", vec![mv, "+", "Right stick \u{2190}\u{2192}", "or", "D-pad \u{2190}\u{2192}"]),
                ("Reset position", vec![mv, "+", "L3"]),
            ] {
                assert_eq!(row(&c.place, label).unwrap(), caps, "{label}");
                assert!(row(&c.normal, label).is_none());
            }
            // Not bound, or without a button of its own.
            assert!(row(&c.place, "Angle down / up").is_none() && row(&c.place, "Hide controls").is_none());
            assert_eq!(row(&c.folded, "Show controls").unwrap(), ["Num ."]);
        }
        // Another button, another held button, none at all.
        b.pad = Bindings::pad_defaults(false);
        b.pad[PadAction::EndScene.idx()] = PadBind::single(gamepad::BTN_BACK);
        b.pad[PadAction::PrevStage.idx()] = PadBind::combo(gamepad::BTN_LTHUMB, gamepad::BTN_A);
        b.pad[PadAction::SpeedDown.idx()] = PadBind::single(gamepad::BTN_DPAD_DOWN);
        b.pad[PadAction::CycleOutfit.idx()] = PadBind::NONE;
        b.pad[PadAction::ErectUp.idx()] = PadBind::combo(gamepad::BTN_LB, gamepad::BTN_LTHUMB);
        b.pad[PadAction::MoveMod.idx()] = PadBind::single(gamepad::BTN_LT);
        let c = pad_content(&b);
        assert_eq!(row(&c.normal, "End scene").unwrap(), ["Create/Back"]);
        assert_eq!(row(&c.normal, "Next / previous stage").unwrap(), ["L1/LB", "+", "D-pad \u{2192}", "/", "L3", "+", "Cross/A"]);
        assert_eq!(row(&c.normal, "Faster / slower").unwrap(), ["L1/LB", "+", "D-pad \u{2191}", "/", "D-pad \u{2193}"]);
        assert!(row(&c.normal, "Change outfit").is_none());
        assert_eq!(row(&c.place, "Angle down / up").unwrap(), ["L1/LB", "+", "L3"]);
        assert_eq!(row(&c.normal, "Move").unwrap(), ["L2/LT", "+", "Left stick"]);
        assert_eq!(row(&c.normal, "Zoom in").unwrap(), ["R2/RT"], "the left trigger moves the scene");
        b.pad[PadAction::MoveMod.idx()] = PadBind::NONE;
        let c = pad_content(&b);
        assert!(row(&c.place, "Move").is_none() && row(&c.place, "Choose who to move").is_none());
        assert!(!c.normal.contains(&Line::Head("PLACE")));
    }

    #[test]
    fn names_who_is_moved() {
        for (mode, player_first, who) in [
            (2, true, Target::Both),
            (2, false, Target::Both),
            (1, true, Target::You),
            (0, true, Target::Partner),
            (1, false, Target::Partner),
            (0, false, Target::You),
        ] {
            assert_eq!(Target::of(mode, player_first), who);
        }
    }

    #[test]
    fn fits_on_the_screen_and_in_the_picture() {
        let mut all: Vec<Content> =
            [Preset::Default, Preset::Tkl, Preset::VodkaSafe, Preset::VodkaTkl].map(|p| content(&Bindings::for_preset(p))).to_vec();
        for swapped in [false, true] {
            let mut b = Bindings::for_preset(Preset::VodkaSafe);
            b.pad = Bindings::pad_defaults(swapped);
            b.pad[PadAction::ErectUp.idx()] = PadBind::combo(gamepad::BTN_LB, gamepad::BTN_LTHUMB);
            all.push(pad_content(&b));
        }
        for c in all {
            let p = paint(&c).unwrap();
            assert!(p.width <= 1024 && p.height <= 4096, "{}x{}", p.width, p.height);
            assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
            for v in [View::Folded, View::Normal, View::Place(Target::You)] {
                let s = sprites(v, &p.parts, (p.width, p.height));
                assert_eq!(s.len(), if matches!(v, View::Place(_)) { 2 } else { 1 });
                for Sprite { at: [x, y, w, h], uv: [u1, v1, u2, v2] } in s {
                    assert!(x - w / 2.0 > 0.5 && x + w / 2.0 < 1.0 && y - h / 2.0 > 0.0 && y + h / 2.0 < 1.0);
                    assert!(0.0 <= u1 && u1 < u2 && u2 <= 1.0 && 0.0 <= v1 && v1 < v2 && v2 <= 1.0);
                }
            }
        }
    }

    // The scene, with a pretended VISE, ViceHook and game --------------------------------------

    static STATUS: AtomicI32 = AtomicI32::new(OK);
    static IN_DICT: AtomicBool = AtomicBool::new(true);
    static REFUSE_DRAW: AtomicBool = AtomicBool::new(false);
    static GAME_FRAME: AtomicU32 = AtomicU32::new(1);
    static UPLOADS: AtomicU32 = AtomicU32::new(0);
    static RELEASED: AtomicU32 = AtomicU32::new(0);
    static CALL: Mutex<(u64, Vec<u64>)> = Mutex::new((0, Vec::new()));
    static DRAWN: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());
    const KEY: u64 = 0x1234_5678_9ABC;

    unsafe extern "C" fn put(_: *mut c_void, _: *const i8, w: u32, h: u32, _: *const u8, len: usize, key: *mut u64) -> i32 {
        assert_eq!(len, (w * h * 4) as usize);
        UPLOADS.fetch_add(1, Ordering::Relaxed);
        let s = STATUS.load(Ordering::Relaxed);
        if s == OK {
            unsafe { *key = KEY };
        }
        s
    }
    unsafe extern "C" fn release(_: *mut c_void, key: u64) -> i32 {
        assert_eq!(key, KEY);
        RELEASED.fetch_add(1, Ordering::Relaxed);
        OK
    }
    unsafe extern "C" fn register(_: *mut c_void, _: unsafe extern "C" fn()) {}
    unsafe extern "C" fn wait(_: u32) {}
    unsafe extern "C" fn init(h: u64) {
        *CALL.lock().unwrap() = (h, Vec::new());
    }
    unsafe extern "C" fn push(v: u64) {
        CALL.lock().unwrap().1.push(v);
    }
    unsafe extern "C" fn call() -> *mut u64 {
        static ANSWER: AtomicU64 = AtomicU64::new(0);
        let (h, args) = CALL.lock().unwrap().clone();
        let v = match h {
            N_FRAME => u64::from(GAME_FRAME.load(Ordering::Relaxed)),
            N_IN_DICT => {
                assert_eq!(args, [KEY, u64::from(joaat32(PICTURE_NAME))]);
                u64::from(IN_DICT.load(Ordering::Relaxed))
            }
            N_DRAW if REFUSE_DRAW.load(Ordering::Relaxed) => return std::ptr::null_mut(),
            N_DRAW => {
                assert_eq!(args.len(), 15);
                DRAWN.lock().unwrap().push(args);
                0
            }
            _ => panic!("unknown call {h:#x}"),
        };
        ANSWER.store(v, Ordering::Relaxed);
        ANSWER.as_ptr()
    }
    unsafe extern "C" fn exists(_: u64) -> u8 {
        1
    }

    struct Scene {
        t: u64,
        binds: Bindings,
        target: Target,
    }
    impl Scene {
        fn new() -> Self {
            crate::prompt::sim_prompts::install();
            crate::vise_phone::set_picture_api(Some(put));
            crate::vise_phone::set_picture_release(Some(release));
            run().hook = Some(Hook { register, wait, init, push, call, exists });
            set_enabled(true);
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            Self { t: crate::now_ms() + 1_000, binds: Bindings::for_preset(Preset::VodkaSafe), target: Target::Both }
        }
        /// One frame: the mod's tick, then our script if it runs. Returns what was drawn.
        fn step(&mut self, script: bool, fold: bool) -> Vec<Vec<u64>> {
            self.t += 20;
            GAME_FRAME.fetch_add(1, Ordering::Relaxed);
            DRAWN.lock().unwrap().clear();
            frame(self.t, crate::rva::is_game_paused(), &self.binds, fold, self.target);
            if script {
                script_step(self.t);
            }
            DRAWN.lock().unwrap().clone()
        }
        fn until_drawn(&mut self) -> bool {
            for _ in 0..500 {
                if !self.step(true, false).is_empty() {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.t -= 15;
            }
            false
        }
        /// Until the painting is over and VISE has answered.
        fn settle(&mut self) {
            for _ in 0..500 {
                self.step(true, false);
                if FAILED.load(Ordering::Relaxed) || UPLOADS.load(Ordering::Relaxed) != 0 {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("never settled");
        }
        fn end(&mut self) {
            crate::SCENE_ACTIVE.store(false, Ordering::Release);
            for _ in 0..40 {
                assert!(self.step(true, false).is_empty(), "nothing outside of the scene");
            }
        }
        /// Panel or prompts, by the panel's own clock.
        fn covered(&self) -> bool {
            covers(self.t)
        }
    }

    /// `scene_prompts` reads the real clock, so it is asked with the panel's state moved to it.
    fn native_prompts() -> usize {
        crate::scene_prompts::pump_locked(crate::now_ms());
        crate::prompt::sim_prompts::scene_texts().len()
    }

    #[test]
    fn draws_folds_and_follows_who_is_moved() {
        isolated("scene_panel::tests::draws_folds_and_follows_who_is_moved", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            assert!(s.covered());
            assert_eq!(native_prompts(), 0, "no native prompts under the panel");
            let normal = s.step(true, false);
            assert_eq!(normal.len(), 1);
            assert_eq!(normal[0][..2], [KEY, u64::from(joaat32(PICTURE_NAME))]);
            // Twice in one frame of the game: drawn once.
            DRAWN.lock().unwrap().clear();
            script_step(s.t);
            assert!(DRAWN.lock().unwrap().is_empty());

            // A placement key brings its part, with the name of who moves, for a while.
            place_used(s.t);
            let mut names = Vec::new();
            for who in TARGETS {
                s.target = who;
                let d = s.step(true, false);
                assert_eq!(d.len(), 2);
                assert_ne!(d[0], normal[0]);
                names.push(d[1].clone());
            }
            assert!(names[0] != names[1] && names[1] != names[2] && names[0] != names[2]);
            for _ in 0..PLACE_MS / 20 {
                s.step(true, false);
            }
            assert_eq!(s.step(true, false), normal);

            // Folded it stays folded, also while placing and in the next scene.
            let folded = s.step(true, true);
            assert!(folded.len() == 1 && folded != normal);
            place_used(s.t);
            assert_eq!(s.step(true, false), folded);
            s.end();
            assert_eq!(RELEASED.load(Ordering::Relaxed), 1, "VISE has its picture back, once");
            assert!(run().held.is_none());
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            assert!(s.until_drawn());
            assert_eq!(s.step(true, false), folded);
            assert_eq!(s.step(true, true), normal);
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 2, "one picture a scene");

            // New keys: a new picture under the same name, and the panel is never gone meanwhile.
            s.binds.keys[Action::EndScene.idx()] = KeyPair::single(0x7B);
            for _ in 0..200 {
                assert_eq!(s.step(true, false).len(), 1);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 3);
        });
    }

    #[test]
    fn hidden_when_it_should_be_without_the_prompts_coming_back() {
        isolated("scene_panel::tests::hidden_when_it_should_be_without_the_prompts_coming_back", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            // One of our boxes is open.
            crate::native_ui::on_modal_posted(7);
            for _ in 0..200 {
                assert!(s.step(true, false).is_empty() && s.covered());
            }
            crate::native_ui::dismiss_kitchen_choice_modal();
            assert_eq!(s.step(true, false).len(), 1);
            // Paused: scripts stand still for as long as it takes.
            let pauses = crate::rva::BASE.load(Ordering::Relaxed) + 0x0744_62F0;
            unsafe { crate::sim::put(pauses, 1u64) };
            assert!(crate::rva::is_game_paused());
            for i in 0..500 {
                assert!(s.step(i % 2 == 0, false).is_empty() && s.covered());
            }
            unsafe { crate::sim::put(pauses, 0u64) };
            assert_eq!(s.step(true, false).len(), 1);
            // Controller in hand: the panel stays, without the prompts.
            crate::ACTIVE_INPUT_KBM.store(false, Ordering::Relaxed);
            assert!(s.step(true, false).len() == 1 && s.covered());
            assert_eq!(native_prompts(), 0);
            crate::ACTIVE_INPUT_KBM.store(true, Ordering::Relaxed);
            assert_eq!(s.step(true, false).len(), 1);
            // Off in the middle of a scene.
            set_enabled(false);
            assert!(s.step(true, false).is_empty() && !s.covered());
            assert_eq!(native_prompts(), 0, "and nothing else either: both switches are off");
        });
    }

    /// Whose controls the panel says, once whatever was being painted is there. Never a frame without it.
    fn shown_after(s: &mut Scene, ms: u64) -> bool {
        for _ in 0..ms / 20 {
            assert!(s.step(true, false).len() == 1 && s.covered());
        }
        for _ in 0..500 {
            if !run().painting && !PENDING.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            assert_eq!(s.step(true, false).len(), 1);
            s.t -= 20;
        }
        run().content.as_ref().unwrap().measured
    }

    #[test]
    fn follows_the_device_in_use_without_flicker() {
        isolated("scene_panel::tests::follows_the_device_in_use_without_flicker", || {
            let hand = |pad: bool| crate::ACTIVE_INPUT_KBM.store(!pad, Ordering::Relaxed);
            let mut s = Scene::new();
            // Begun with the controller: its controls at once.
            hand(true);
            assert!(s.until_drawn() && shown_after(&mut s, 0));
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 1);
            assert_eq!(native_prompts(), 0);
            hand(false);
            assert!(shown_after(&mut s, FOLLOW_MS - 60), "not yet");
            assert!(!shown_after(&mut s, 200));
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 2);
            // Both at once, for a long time: nothing moves.
            for i in 0..400 {
                hand(i % 3 != 0);
                assert_eq!(s.step(true, false).len(), 1);
            }
            hand(false);
            assert!(!shown_after(&mut s, 1_000));
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 2);
            assert_eq!(native_prompts(), 0);
            // Chosen by hand it does not follow anything.
            set_controls(2);
            assert!(shown_after(&mut s, 100));
            hand(true);
            hand(false);
            assert!(shown_after(&mut s, 1_000));
            set_controls(1);
            assert!(!shown_after(&mut s, 100));
            hand(true);
            assert!(!shown_after(&mut s, 1_000));
            assert_eq!(native_prompts(), 0);
            set_controls(0);
            assert!(shown_after(&mut s, 1_000));
            // Placed with the controller: who is moved is said too.
            place_used(s.t);
            assert_eq!(s.step(true, false).len(), 2);
            // Over: one picture, given back once.
            s.end();
            assert_eq!(RELEASED.load(Ordering::Relaxed), 1);
            // It breaks in the controller's version: its own prompts come back.
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            assert!(s.until_drawn());
            REFUSE_DRAW.store(true, Ordering::Relaxed);
            s.step(true, false);
            assert!(!s.covered());
            assert_eq!(native_prompts(), 3);
            assert!(crate::prompt::sim_prompts::scene_texts().iter().all(|t| t.contains("L1/LB")));
        });
    }

    /// Runs a scene that goes wrong and checks that the native prompts are there.
    fn goes_wrong(spoil: fn(), settle: bool) {
        let mut s = Scene::new();
        spoil();
        if settle {
            s.settle();
        }
        for _ in 0..STALE_MS / 20 + 5 {
            assert!(s.step(true, false).is_empty());
        }
        assert!(!s.covered());
        // The real clock is behind the pretended one.
        LAST_OK.store(0, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(STALE_MS.saturating_sub(crate::now_ms()) + 10));
        assert_eq!(native_prompts(), 3);
        crate::SCENE_ACTIVE.store(false, Ordering::Release);
        assert_eq!(native_prompts(), 0);
    }

    #[test]
    fn prompts_without_vise() {
        isolated("scene_panel::tests::prompts_without_vise", || {
            goes_wrong(|| crate::vise_phone::set_picture_api(None), false);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }
    #[test]
    fn prompts_without_vicehook() {
        isolated("scene_panel::tests::prompts_without_vicehook", || {
            goes_wrong(|| run().hook = None, false);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }
    #[test]
    fn prompts_when_vise_is_full() {
        isolated("scene_panel::tests::prompts_when_vise_is_full", || {
            goes_wrong(|| STATUS.store(FULL, Ordering::Relaxed), true);
            assert_eq!(UPLOADS.load(Ordering::Relaxed), 1);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }
    #[test]
    fn prompts_while_vise_does_not_take_it() {
        isolated("scene_panel::tests::prompts_while_vise_does_not_take_it", || {
            goes_wrong(|| STATUS.store(UNAVAILABLE, Ordering::Relaxed), true);
            // Not given up: the next scene, or a later moment of this one, can work.
            assert!(!FAILED.load(Ordering::Relaxed) && UPLOADS.load(Ordering::Relaxed) > 5);
        });
    }
    #[test]
    fn prompts_when_the_game_lacks_the_picture() {
        isolated("scene_panel::tests::prompts_when_the_game_lacks_the_picture", || {
            goes_wrong(|| IN_DICT.store(false, Ordering::Relaxed), true);
        });
    }
    #[test]
    fn prompts_when_the_sprite_call_is_refused() {
        isolated("scene_panel::tests::prompts_when_the_sprite_call_is_refused", || {
            goes_wrong(|| REFUSE_DRAW.store(true, Ordering::Relaxed), true);
            assert!(FAILED.load(Ordering::Relaxed));
        });
    }

    #[test]
    fn prompts_when_our_script_stops_and_panel_again_when_it_runs() {
        isolated("scene_panel::tests::prompts_when_our_script_stops_and_panel_again_when_it_runs", || {
            let mut s = Scene::new();
            assert!(s.until_drawn());
            for _ in 0..STALE_MS / 20 + 1 {
                s.step(false, false);
            }
            assert!(!s.covered());
            assert_eq!(s.step(true, false).len(), 1);
            assert!(s.covered());
            // A fault in one scene is not carried into the next one.
            REFUSE_DRAW.store(true, Ordering::Relaxed);
            s.step(true, false);
            assert!(!s.covered());
            REFUSE_DRAW.store(false, Ordering::Relaxed);
            s.end();
            crate::SCENE_ACTIVE.store(true, Ordering::Release);
            assert!(s.until_drawn() && s.covered());
        });
    }

    #[test]
    fn does_nothing_when_off() {
        isolated("scene_panel::tests::does_nothing_when_off", || {
            let mut s = Scene::new();
            set_enabled(false);
            for _ in 0..50 {
                assert!(s.step(true, true).is_empty());
            }
            assert!(run().content.is_none() && UPLOADS.load(Ordering::Relaxed) == 0 && !FOLDED.load(Ordering::Relaxed));
        });
    }

    // Sample --------------------------------------------------------------------------------------

    /// Lays the sprites on a pretended screen the way the game is asked to.
    fn screen(p: &Painted, view: View, w: usize, h: usize) -> Vec<u8> {
        let mut out: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let v = 70 + (x * 60 / w + y * 50 / h) as u8;
                [v, v - 10, v - 25]
            })
            .collect();
        for s in sprites(view, &p.parts, (p.width, p.height)) {
            let [cx, cy, sw, sh] = s.at;
            let (x0, y0) = ((cx - sw / 2.0) * w as f32, (cy - sh / 2.0) * h as f32);
            let (pw, ph) = (sw * w as f32, sh * h as f32);
            for y in y0.max(0.0) as usize..((y0 + ph).ceil() as usize).min(h) {
                for x in x0.max(0.0) as usize..((x0 + pw).ceil() as usize).min(w) {
                    // Four samples a pixel.
                    let mut sum = [0f32; 4];
                    for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let (u, v) = ((x as f32 + dx - x0) / pw, (y as f32 + dy - y0) / ph);
                        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                            continue;
                        }
                        let tx = ((s.uv[0] + (s.uv[2] - s.uv[0]) * u) * p.width as f32) as usize;
                        let ty = ((s.uv[1] + (s.uv[3] - s.uv[1]) * v) * p.height as f32) as usize;
                        let t = &p.rgba[(ty * p.width as usize + tx) * 4..][..4];
                        let a = f32::from(t[3]) / 255.0;
                        (0..3).for_each(|i| sum[i] += f32::from(t[i]) * a / 4.0);
                        sum[3] += a / 4.0;
                    }
                    let o = &mut out[(y * w + x) * 3..][..3];
                    (0..3).for_each(|i| o[i] = (f32::from(o[i]) * (1.0 - sum[3]) + sum[i]) as u8);
                }
            }
        }
        out
    }

    /// An uncompressed PNG.
    fn png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
        let raw: Vec<u8> = rgb.chunks(w * 3).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect();
        let mut z = vec![0x78, 1];
        let n = raw.chunks(65_535).count();
        for (i, c) in raw.chunks(65_535).enumerate() {
            z.push(u8::from(i + 1 == n));
            z.extend((c.len() as u16).to_le_bytes());
            z.extend((!(c.len() as u16)).to_le_bytes());
            z.extend(c);
        }
        let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &x| {
            let a = (a + u32::from(x)) % 65_521;
            (a, (b + a) % 65_521)
        });
        z.extend((b << 16 | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let body = [kind, data].concat();
            let crc = !body.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
            out.extend(body);
            out.extend(crc.to_be_bytes());
        };
        let head = [&(w as u32).to_be_bytes()[..], &(h as u32).to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
        chunk(b"IHDR", &head);
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        out
    }

    /// Writes the sample pictures into the folder `VISF_PANEL_PNG`, with the keys of the file `VISF_PANEL_KEYS`.
    #[test]
    fn sample_pictures() {
        let Some(dir) = std::env::var_os("VISF_PANEL_PNG").map(std::path::PathBuf::from) else { return };
        let binds = std::env::var_os("VISF_PANEL_KEYS")
            .map_or_else(|| Bindings::for_preset(Preset::VodkaSafe), |f| Bindings::parse_ini(&std::fs::read_to_string(f).unwrap()));
        let views = [("folded", View::Folded), ("normal", View::Normal), ("place", View::Place(Target::Partner))];
        let mut shots = Vec::new();
        for (device, words) in [("", content(&binds)), ("controller-", pad_content(&binds))] {
            let p = paint(&words).unwrap();
            println!("picture {device}{}x{}", p.width, p.height);
            for (name, v) in views {
                for (w, h) in [(1920, 1080), (1280, 720), (3840, 2160)] {
                    std::fs::write(dir.join(format!("panel-{device}{name}-{h}.png")), png(w, h, &screen(&p, v, w, h))).unwrap();
                }
                if device.is_empty() || v != View::Folded {
                    shots.push(screen(&p, v, 1920, 1080));
                }
            }
        }
        // Side by side, cut from the 1080 screens: keyboard, then controller.
        let (cw, ch) = (520, 760);
        let count = shots.len();
        let all: Vec<u8> = (0..ch)
            .flat_map(|y| shots.iter().flat_map(move |s| s[((1080 - ch + y) * 1920 + 1920 - cw) * 3..][..cw * 3].iter().copied()))
            .collect();
        std::fs::write(dir.join("panel-muestra.png"), png(cw * count, ch, &all)).unwrap();
    }
}
