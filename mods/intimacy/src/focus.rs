//! Fork: the mod's own option on whoever the player focuses by holding the aim control, next to the
//! game's Greet and Antagonize. Off unless `intimacy.focus_prompts` is on.
//!
//! - Every 200 ms, under the natives lock, the game is asked if the player holds the focus, whether he has
//!   a weapon out, and who the target is. Anything else than a clear yes takes the prompt away.
//! - Somebody with him gets two rows, "Spend Time" and "Send Home", which has to be held; a stranger he can
//!   flirt with gets "Flirt", which opens the usual Flirt dialog. It never starts a scene by itself.
//! - With `intimacy.focus_direct` the rows are the answers themselves, two ways to spend time or to flirt, and
//!   no box opens. A key only counts if it was seen up with its row on screen and the focus is still held. Next to
//!   a wall, a known piece of furniture or a parked car, as `furniture.rs` finds them, the rows name that place
//!   and it happens there; its own prompt is away meanwhile. Gone when the key goes down, nothing starts.
//! - The game says whether it draws each row, and that goes to the log. Without `intimacy.focus_direct` the first key
//!   opens the box with "Send Home" while that is not drawn. With it each key does what its own row says and nothing
//!   without it; only when the first row itself is not drawn its key opens the box, for the same place.
//! - With `intimacy.focus_direct` a controller has the same rows, on `keybinds::focus_pad_buttons`: the d-pad's right,
//!   the right stick's click and A held, which are what the game gets for E, C and Shift. Everything else the game does
//!   with a button is held back while its row is drawn; see `held_back_pad`. If the aim trigger is held and the game
//!   never says that he focuses, the usual prompts are back; see `BLIND_MS`. A change of device in the middle of a
//!   press takes it back.
//! - With `intimacy.focus_direct` the places have no prompt of their own on foot: they are
//!   used from the rows only. Inside a car see `car_rows.rs`.
//! - The rows go as soon as the focus is let go: that is looked at every `CHECK_MS` while they are there.
//! - While the second answer is on screen, what its key does in the game (C looks behind) is held back; see
//!   `held_back_key`.
//! - The person is pinned when the prompt appears, and checked again on the press and on the choice.
//! - Nothing is done to the person while she is only focused: calming or blocking her takes the game's own
//!   options away.
//!
//! While it works, "Send Home", "Spend Time" and Flirt are offered here only. With a controller but without
//! `intimacy.focus_direct`, or if the game's functions are not the expected ones, they stay where they always were.
//!
//! That the held focus and the empty hands have to be asked for as well as the target is known from
//! hot-cofvie 1.4.0 (GPL-3.0-or-later), `plugin/core_select.inl`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::adult::{self, Person};
use crate::furniture::FurnitureTarget;
use crate::keybinds::{self, Action, KeyPair};
use crate::native_ui::KitchenChoice;
use crate::rva::*;

const POLL_MS: u64 = 200;
const MAX_DIST_M: f32 = 3.0;
const MAX_DZ_M: f32 = 1.8;
/// The mod's state was in use: what is on screen stays until the next look.
const AGAIN: &str = "again";
/// "Send Home" has to be held this long, with Jason standing still.
const HOME_HOLD_MS: u64 = 1_000;
const HOME_MOVE_M: f32 = 0.4;
/// How often it is looked at whether the rows on screen still may be there.
const CHECK_MS: u64 = 10;
/// The game may say for one frame that the focus is not held.
const MISSES: u8 = 2;
/// A row that is asked for is drawn some frames later: until then a press that finds none does nothing.
const DRAW_MS: u64 = 250;
/// The rows: what the first and the second key do, and "Send Home".
const HOME: usize = 2;
/// Looks in a row that find another place before the rows name it, so that they do not flicker.
const SITE_LOOKS: u8 = 2;
/// The same wall some steps on is another place.
const SAME_SITE_M: f32 = 1.0;

static ON: AtomicBool = AtomicBool::new(false);
static DIRECT: AtomicBool = AtomicBool::new(false);
/// The rows on screen are answers.
static ANSWERS_SHOWN: AtomicBool = AtomicBool::new(false);
static CHECK_AT: AtomicU64 = AtomicU64::new(0);
/// Checks in a row that said that the focus is not held.
static MISSED: AtomicU8 = AtomicU8::new(0);
static SHOWN: AtomicBool = AtomicBool::new(false);
/// The second row is asked for as an answer, and whether the game drew it when last seen. Kept here so that the
/// control update does not take the prompts' lock.
static SECOND: AtomicBool = AtomicBool::new(false);
static SECOND_DRAWN: AtomicBool = AtomicBool::new(false);
/// Its key: down or not, and when that was read.
static SECOND_DOWN: AtomicBool = AtomicBool::new(false);
static KEYS_AT: AtomicU64 = AtomicU64::new(0);
/// The key that went down, or was down, with the row there, until it is up. 0: none.
static PRESSED_KEY: AtomicI32 = AtomicI32::new(0);
/// On a controller: which rows are drawn (a bit each), the rows' buttons that are down, and those that went down, or
/// were down, with their row there, until they are up.
static DRAWN: AtomicU8 = AtomicU8::new(0);
static PAD_DOWN: AtomicU32 = AtomicU32::new(0);
static PAD_PRESSED: AtomicU32 = AtomicU32::new(0);
/// The device of the last frame was a controller.
static WAS_PAD: AtomicBool = AtomicBool::new(false);
static AIM_HELD: AtomicBool = AtomicBool::new(false);
/// The aim trigger is held since then (0: it is not), on foot and with nothing in the way.
static AIM_SINCE: AtomicU64 = AtomicU64::new(0);
/// Held for this long, unarmed, and the game says that he does not focus: it cannot be told with this controller.
const BLIND_MS: u64 = 1_500;
static PAD_BLIND: AtomicBool = AtomicBool::new(false);
/// What was looked at longer ago than this says nothing about now.
const STALE_MS: u64 = 300;
static LAST_MS: AtomicU64 = AtomicU64::new(0);
/// 0 not looked at yet, 1 the game's functions are the expected ones, 2 they are not.
static GAME: AtomicU8 = AtomicU8::new(0);
static STATE: Mutex<State> = Mutex::new(State {
    offer: None,
    since: 0,
    up: [false; 2],
    told: false,
    site_off: 0,
    box_site: None,
    said: "",
    rows: [Seen::NEW; 3],
    home: Home::Up,
});

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The companion who follows him.
    Companion { name: &'static str },
    /// The other protagonist, close by in free roam: she has no home to be sent to.
    Partner { name: &'static str },
    Flirt,
}

#[derive(Clone, Copy)]
struct Offer {
    person: Person,
    kind: Kind,
    rows: [Option<&'static str>; 3],
    /// The first two rows are answers, not the way to a box.
    direct: bool,
    /// Where it happens, if not where he stands.
    site: Option<FurnitureTarget>,
}

/// What the log already says about a row.
#[derive(Clone, Copy)]
struct Seen {
    looks: u8,
    hidden: u8,
    said: Option<u8>,
}

impl Seen {
    const NEW: Self = Self { looks: 0, hidden: 0, said: None };
}

/// The key of "Send Home".
#[derive(Clone, Copy, Debug, PartialEq)]
enum Home {
    /// Down since before the row was there, or already used: it has to go up first.
    Spent,
    Up,
    Down { since: u64, at: crate::math::Vec3 },
}

struct State {
    offer: Option<Offer>,
    since: u64,
    /// Seen up with the row drawn, for the first two keys.
    up: [bool; 2],
    /// The second key is down and the log says that its row is not there.
    told: bool,
    /// Looks in a row that found another place than the rows name.
    site_off: u8,
    /// The place the rows named when the box with "Spend Time" opened.
    box_site: Option<FurnitureTarget>,
    said: &'static str,
    rows: [Seen; 3],
    home: Home,
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on {
        LAST_MS.store(0, Ordering::Relaxed);
        crate::bootycall::refresh_prompts();
    }
}

pub fn direct() -> bool {
    DIRECT.load(Ordering::Relaxed)
}

pub fn set_direct(on: bool) {
    if DIRECT.swap(on, Ordering::Relaxed) != on {
        LAST_MS.store(0, Ordering::Relaxed);
    }
}

/// Both switches, and the mod itself, are on.
pub fn direct_on() -> bool {
    enabled() && direct() && crate::is_enabled()
}

/// Whether the places have no prompt of their own now: the rows are answers, the car has rows of its own, or he is on
/// foot, where the places are used from the rows only. A paying client has no answers on them: those keep the prompts.
pub fn replaces_place_prompts() -> bool {
    SHOWN.load(Ordering::Acquire) && ANSWERS_SHOWN.load(Ordering::Acquire)
        || crate::car_rows::on()
        || direct()
            && active()
            && !crate::bootycall::is_paying_client_active_fast()
            && local_player_ped().is_some_and(|p| ped_current_vehicle(p).is_none())
}

/// `text` with the place, always the same string for the same two.
pub(crate) fn at_site(text: &'static str, site: Option<&FurnitureTarget>) -> &'static str {
    static TEXTS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let Some(site) = site else { return text };
    let whole = format!("{text} - {}", site.kind.prompt_noun());
    let mut texts = TEXTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = texts.iter().find(|t| **t == whole) {
        return t;
    }
    let t: &'static str = Box::leak(whole.into_boxed_str());
    texts.push(t);
    t
}

pub(crate) fn same_site(a: &FurnitureTarget, b: &FurnitureTarget) -> bool {
    a.kind == b.kind && a.entity == b.entity && a.anchor_pos.dist(b.anchor_pos) <= SAME_SITE_M
}

/// The place for the rows: `now`, or the one they name while it is not sure that it changed.
fn steady_site(before: Option<FurnitureTarget>, now: Option<FurnitureTarget>, off: &mut u8) -> Option<FurnitureTarget> {
    let same = match (&before, &now) {
        (Some(a), Some(b)) => same_site(a, b),
        (None, None) => true,
        _ => false,
    };
    *off = if same { 0 } else { *off + 1 };
    if same || *off >= SITE_LOOKS {
        *off = 0;
        now
    } else {
        before
    }
}

/// The button whose icon the game draws as `key`, or 0.
fn button_of(key: i32) -> u32 {
    keybinds::crib_kb_to_icon_pad(KeyPair::single(key)).map_or(0, |p| p.button)
}
/// The keys of the rows: one key with an icon each, never the same.
fn keys() -> [i32; 3] {
    let binds = keybinds::current();
    [Action::FocusUse, Action::FocusSecond, Action::FocusHome].map(|a| binds.get(a).0.key)
}
fn button() -> u32 {
    buttons()[0]
}
/// The device in use is a controller.
fn on_pad() -> bool {
    !crate::is_kbm_input_active()
}
/// The button each row is drawn with, on the device in use.
fn buttons() -> [u32; 3] {
    if on_pad() { keybinds::focus_pad_buttons() } else { keys().map(button_of) }
}

fn game_ok() -> bool {
    match GAME.load(Ordering::Acquire) {
        0 if base() == 0 => false,
        0 => {
            let ok = focus_functions_ok();
            GAME.store(if ok { 1 } else { 2 }, Ordering::Release);
            if ok {
                tracing::info!("intimacy/focus: the game's focus functions are the expected ones");
            } else {
                tracing::warn!("intimacy/focus: the game's focus functions are not the expected ones: focus prompts stay off");
            }
            ok
        }
        n => n == 1,
    }
}

/// True while the options are offered on focus, and so nowhere else.
pub fn active() -> bool {
    could_be() && !(on_pad() && PAD_BLIND.load(Ordering::Relaxed))
}

/// `active`, but for a focus that cannot be read with the controller: it is still looked at, and may come back.
fn could_be() -> bool {
    enabled() && crate::is_enabled() && (!on_pad() || direct()) && game_ok() && button() != 0
}

/// The buttons whose own use in the game is held back in this frame, with a controller; as `held_back_key`, for all
/// three rows.
pub fn held_back_pad() -> u32 {
    held_back_pad_at(crate::now_ms())
}

fn held_back_pad_at(now: u64) -> u32 {
    let fresh = |at: &AtomicU64| now.saturating_sub(at.load(Ordering::Relaxed)) <= STALE_MS;
    let drawn = DRAWN.load(Ordering::Relaxed);
    if drawn == 0 && PAD_PRESSED.load(Ordering::Relaxed) == 0 {
        return 0;
    }
    if !on_pad() || !direct_on() || !active() || blocked().is_some() {
        PAD_PRESSED.store(0, Ordering::Relaxed);
        return 0;
    }
    let down = if fresh(&KEYS_AT) { PAD_DOWN.load(Ordering::Relaxed) } else { 0 };
    let mut mask = PAD_PRESSED.fetch_and(down, Ordering::Relaxed) & down;
    if SHOWN.load(Ordering::Acquire) && MISSED.load(Ordering::Relaxed) == 0 && fresh(&CHECK_AT) {
        mask |= (0..3).filter(|i| drawn & 1 << i != 0).fold(0, |m, i| m | buttons()[i]);
    }
    mask
}

/// The key whose own use in the game is held back in this frame. `mandy_sink::hook_control_update` asks every frame and
/// has the game itself switch that control off for the frame, so it is back by itself when this says `None`.
///
/// That is while the second answer is on screen and the focus is held. If its key is down when they go, it stays
/// so until the key is up: the press belonged to the row, and the camera must not turn at the end of it.
pub fn held_back_key() -> Option<i32> {
    held_back_at(crate::now_ms())
}

fn held_back_at(now: u64) -> Option<i32> {
    let fresh = |at: &AtomicU64| now.saturating_sub(at.load(Ordering::Relaxed)) <= STALE_MS;
    let second = SECOND.load(Ordering::Acquire);
    if !second && PRESSED_KEY.load(Ordering::Relaxed) == 0 {
        return None;
    }
    if on_pad() || !direct_on() || !active() || blocked().is_some() {
        PRESSED_KEY.store(0, Ordering::Relaxed);
        return None;
    }
    let down = SECOND_DOWN.load(Ordering::Relaxed) && fresh(&KEYS_AT);
    if second && MISSED.load(Ordering::Relaxed) == 0 && fresh(&CHECK_AT) {
        if SECOND_DRAWN.load(Ordering::Relaxed) {
            let key = keys()[1];
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::info!("intimacy/focus: the game's own use of key {key:#x} is held back while the second row is on screen");
            }
            return Some(key);
        }
    }
    if !down {
        PRESSED_KEY.store(0, Ordering::Relaxed);
    }
    Some(PRESSED_KEY.load(Ordering::Relaxed)).filter(|&k| k != 0)
}

/// `undress.rs` asks this and calls `pump_locked`: the car's rows and what comes after a scene go the same way.
#[inline]
pub fn has_work(now_ms: u64) -> bool {
    crate::after_scene::has_work() || crate::car_rows::has_work(now_ms) || rows_have_work(now_ms)
}

fn rows_have_work(now_ms: u64) -> bool {
    let shown = SHOWN.load(Ordering::Acquire);
    (enabled() || shown)
        && (now_ms.saturating_sub(LAST_MS.load(Ordering::Relaxed)) >= POLL_MS
            || (shown && now_ms.saturating_sub(CHECK_AT.load(Ordering::Relaxed)) >= CHECK_MS))
}

/// Why nobody may be offered anything now, whoever is focused. Only memory is read: from any thread.
pub(crate) fn blocked() -> Option<&'static str> {
    if crate::is_scene_active() || is_game_paused() || crate::native_ui::is_modal_open() || is_cellphone_active() || is_on_mission() {
        Some("busy")
    } else if mission_flag() == Some(true) {
        Some("on a mission")
    } else {
        None
    }
}

/// Whether the rows on screen may stay until the next full look.
unsafe fn may_stay_locked() -> bool {
    if !enabled() || blocked().is_some() {
        return false;
    }
    let Some(player) = local_player_ped() else { return false };
    if ped_current_vehicle(player).is_some() || unsafe { ped_is_armed_locked(player) } {
        return false;
    }
    if unsafe { player_focus_held_locked() } {
        MISSED.store(0, Ordering::Relaxed);
        return true;
    }
    MISSED.fetch_add(1, Ordering::Relaxed) + 1 < MISSES
}

/// Who may be offered something now, or why nobody is.
unsafe fn look_locked() -> Result<Offer, &'static str> {
    if !could_be() {
        return Err("off");
    }
    if let Some(why) = blocked() {
        return Err(why);
    }
    let player = local_player_ped().filter(|&p| is_ped_live(p) && !is_ped_dead_or_dying(p)).ok_or("no player")?;
    if ped_current_vehicle(player).is_some() {
        return Err("in a vehicle");
    }
    unsafe {
        if !player_focus_held_locked() {
            let since = AIM_SINCE.load(Ordering::Relaxed);
            let now = crate::now_ms();
            let keys_fresh = now.saturating_sub(KEYS_AT.load(Ordering::Relaxed)) <= STALE_MS;
            if on_pad() && since != 0 && keys_fresh && now.saturating_sub(since) >= BLIND_MS && !ped_is_armed_locked(player) && !PAD_BLIND.swap(true, Ordering::Relaxed) {
                tracing::warn!("intimacy/focus: the aim trigger is held and the game does not say that he focuses: the usual prompts are back for the controller");
                crate::bootycall::refresh_prompts();
            }
            return Err("not focusing");
        }
        if on_pad() && PAD_BLIND.swap(false, Ordering::Relaxed) {
            tracing::info!("intimacy/focus: the focus is read with the controller: the rows are offered on it again");
        }
        if ped_is_armed_locked(player) {
            return Err("armed");
        }
    }
    let target = unsafe { player_focus_target_locked() }.ok_or("nobody focused")?;
    let ppos = entity_world_pos(player).ok_or("no player")?;
    let mut found = None;
    for_each_live_ped(player, |ped, pos, _| {
        if found.is_none()
            && (pos.z - ppos.z).abs() <= MAX_DZ_M
            && ppos.dist(pos) <= MAX_DIST_M
            && unsafe { entity_to_ref16_locked(ped) }.is_some_and(|r| r.0 == target.0)
        {
            found = Some(ped);
        }
    });
    let ped = found.ok_or("the focused one is not a person within reach")?;
    if is_ped_dead_or_dying(ped) || ped_current_vehicle(ped).is_some() {
        return Err("the focused one is dead or in a vehicle");
    }
    let person = adult::pin(ped, "focus").ok_or("the focused one is not allowed")?;
    let kind = if let Some(name) = crate::bootycall::try_following_companion_name(ped).ok_or(AGAIN)? {
        Kind::Companion { name }
    } else if let Some(name) = crate::bootycall::nearby_partner_name(ped) {
        Kind::Partner { name }
    } else if crate::flirt::can_flirt_with(player, ped).ok_or(AGAIN)? {
        Kind::Flirt
    } else {
        return Err("no option for the focused one");
    };
    let spend = |outfit| match outfit {
        Some(outfit) => ([Some("Have Sex (Nude)"), Some(outfit)], true),
        // A paying client has a box of his own.
        None => ([Some("Spend Time"), None], false),
    };
    let ([first, second], direct) = match kind {
        Kind::Flirt if self::direct() => ([Some("Smooth Flirt"), Some("Bold Invite Home")], true),
        Kind::Flirt => ([Some("Flirt"), None], false),
        _ if self::direct() => spend(crate::bootycall::try_outfit_row().ok_or(AGAIN)?),
        _ => spend(None),
    };
    let home = matches!(kind, Kind::Companion { .. }).then_some("Send Home (hold)");
    let site = if direct && kind != Kind::Flirt { crate::bootycall::place_beside_him() } else { None };
    Ok(Offer { person, kind, rows: [first, second, home], direct, site })
}

/// Shows or hides the prompts. Must run under the natives lock.
pub fn pump_locked(now_ms: u64) {
    // First: they sit in the car again before anything else is decided about them.
    if crate::after_scene::has_work() {
        crate::after_scene::pump_locked(now_ms);
    }
    if crate::car_rows::has_work(now_ms) {
        crate::car_rows::pump_locked(now_ms);
    }
    if rows_have_work(now_ms) {
        pump_rows_locked(now_ms);
    }
}

fn pump_rows_locked(now_ms: u64) {
    CHECK_AT.store(now_ms, Ordering::Relaxed);
    if now_ms.saturating_sub(LAST_MS.load(Ordering::Relaxed)) < POLL_MS && unsafe { may_stay_locked() } {
        return;
    }
    LAST_MS.store(now_ms, Ordering::Relaxed);
    let mut look = unsafe { look_locked() };
    if matches!(look, Err(AGAIN)) {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    if let Some(o) = look.as_mut().ok().filter(|o| o.direct) {
        match &st.offer {
            Some(b) if b.person == o.person && b.kind == o.kind && b.direct => {
                let before = b.site;
                o.site = steady_site(before, o.site, &mut st.site_off);
            }
            _ => st.site_off = 0,
        }
        for text in o.rows[..HOME].iter_mut().flatten() {
            *text = at_site(text, o.site.as_ref());
        }
    }
    let texts = look.as_ref().map_or([None; 3], |o| o.rows);
    let buttons = buttons();
    let want = [0, 1, 2].map(|i| texts[i].filter(|_| buttons[i] != 0).map(|t| (t, buttons[i])));
    let Some(rows) = crate::prompt::set_focus_prompts(want) else {
        // The prompts were busy: nothing can be chosen until it is known what is on screen.
        st.offer = None;
        DRAWN.store(0, Ordering::Relaxed);
        SECOND.store(false, Ordering::Release);
        return;
    };
    let visible = rows[0].on;
    let offer = look.as_ref().ok().filter(|_| visible).copied();
    let same = match (&st.offer, &offer) {
        (Some(a), Some(b)) => a.person == b.person && a.kind == b.kind && a.rows == b.rows,
        (None, None) => true,
        _ => false,
    };
    if !same {
        // A key held while the focus went from one to another is not a press on the new one.
        crate::prompt::reset_focus_latch();
        st.home = Home::Spent;
        st.rows = [Seen::NEW; 3];
        st.up = [false; 2];
        st.since = now_ms;
        MISSED.store(0, Ordering::Relaxed);
    }
    let said = match (&look, visible) {
        (Err(why), _) => *why,
        (Ok(_), false) => "the prompt could not be shown",
        (Ok(_), true) => "",
    };
    if let Some(o) = offer.filter(|_| !same) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if on_pad() && !SAID.swap(true, Ordering::Relaxed) {
            unsafe { log_lock_on_buttons(buttons) };
        }
        let device = if on_pad() { "controller" } else { "keyboard" };
        tracing::info!("intimacy/focus: {device}: asking for {:?} (ped={:#x}, handle={:#x})", texts, o.person.ped, o.person.handle);
    } else if st.said != said && !said.is_empty() {
        tracing::info!("intimacy/focus: nothing shown: {said}");
    }
    if offer.is_some() && same {
        for i in 0..3 {
            watch_row(&mut st.rows[i], i, texts[i], rows[i]);
        }
    }
    st.said = said;
    st.offer = offer;
    ANSWERS_SHOWN.store(offer.is_some_and(|o| o.direct), Ordering::Release);
    SECOND_DRAWN.store(rows[1].on && rows[1].why == 0, Ordering::Relaxed);
    DRAWN.store((0..3).filter(|&i| visible && rows[i].on && rows[i].why == 0).fold(0, |m, i| m | 1 << i), Ordering::Relaxed);
    SECOND.store(offer.is_some_and(|o| o.direct) && rows[1].on, Ordering::Release);
    SHOWN.store(visible, Ordering::Release);
}

/// Writes down, once and when it changes, whether the game draws a row asked for one look ago or more.
fn watch_row(seen: &mut Seen, i: usize, text: Option<&str>, row: crate::prompt::Row) {
    let Some(text) = text.filter(|_| row.on) else { return };
    seen.hidden = if row.why == 0 { 0 } else { seen.hidden.saturating_add(1) };
    if seen.said != Some(row.why) && seen.looks < 12 {
        seen.said = Some(row.why);
        seen.looks += 1;
        let (flags, control, types, place) = (row.flags, row.control, row.types, row.place);
        if row.why == 0 {
            tracing::info!("intimacy/focus: the game DRAWS '{text}' (flags={flags:#x}, control={control:#x}, types={types:#x}, order={place})");
        } else {
            tracing::info!(
                "intimacy/focus: the game does NOT draw '{text}': reason {} ({}) (flags={flags:#x}, control={control:#x}, types={types:#x})",
                row.why,
                crate::prompt::why_hidden(row.why)
            );
        }
    }
    if let Some(done) = crate::prompt::help_focus_row(i, row, seen.hidden) {
        tracing::info!("intimacy/focus: '{text}': {done}");
        *seen = Seen { looks: seen.looks, ..Seen::NEW };
    }
}

/// The keys of the rows, as they are in this frame.
#[derive(Clone, Copy, Default)]
pub struct Keys {
    /// The first one went down.
    pub use_pressed: bool,
    pub use_held: bool,
    pub second_held: bool,
    pub home_held: bool,
}

impl Keys {
    /// The rows' buttons on a controller. With a shoulder button they are something else of the mod.
    pub fn of_pad(pad: &crate::gamepad::PadState, on_foot: bool) -> Self {
        use crate::gamepad::{BTN_LB, BTN_RB};
        let [first, second, home] = keybinds::focus_pad_buttons();
        let alone = on_foot && !pad.any_held(BTN_LB | BTN_RB);
        Self {
            use_pressed: alone && pad.pressed(first),
            use_held: on_foot && pad.held(first),
            second_held: alone && pad.held(second),
            home_held: alone && pad.held(home),
        }
    }
}

/// Reads the keys and the dialog's answer.
pub fn tick_frame(keys: Keys) {
    tick_at(crate::now_ms(), keys);
}

/// Whether "Send Home" has been held for long enough.
fn home_held_long(st: &mut State, now: u64, held: bool) -> bool {
    let here = local_player_ped().and_then(entity_world_pos).unwrap_or(crate::math::Vec3::ZERO);
    st.home = match st.home {
        _ if !held => Home::Up,
        Home::Up => Home::Down { since: now, at: here },
        // Shift is also his run: not while he is on his way.
        Home::Down { at, .. } if here.dist_2d(at) > HOME_MOVE_M => Home::Spent,
        h => h,
    };
    matches!(st.home, Home::Down { since, .. } if now.saturating_sub(since) >= HOME_HOLD_MS)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Row(usize),
    /// A press that does not count.
    Nothing,
}

/// What the first two keys say with `intimacy.focus_direct`. `None`: nothing, or, with the first key pressed, that
/// its row is missing and the box has to open.
fn direct_answer(st: &mut State, o: &Offer, now: u64, pressed: bool, keys: Keys) -> Option<Answer> {
    let seen = [0, 1, 2].map(crate::prompt::focus_drawn);
    let drawn = seen.map(|d| d == Some(true));
    if let Some(d) = seen[1] {
        SECOND_DRAWN.store(d, Ordering::Relaxed);
    }
    let down = [pressed || keys.use_held, keys.second_held];
    let hit = [pressed && st.up[0], down[1] && st.up[1]];
    for i in 0..2 {
        st.up[i] = drawn[i] && !down[i];
    }
    let held = MISSED.load(Ordering::Relaxed) == 0;
    let coming = now.saturating_sub(st.since) < DRAW_MS;
    if !down[1] || drawn[1] {
        st.told = false;
    } else if let Some(text) = o.rows[1].filter(|_| held && !coming && !st.told) {
        st.told = true;
        tracing::info!("intimacy/focus: the second key does nothing: '{text}' is not drawn");
    }
    match hit {
        _ if !held => (pressed || hit[1]).then_some(Answer::Nothing),
        [true, true] => Some(Answer::Nothing),
        [_, true] if drawn[1] => Some(Answer::Row(1)),
        [true, _] if drawn[0] => Some(Answer::Row(0)),
        // Down since before the row was there, or the rows are only just coming.
        _ if pressed && (drawn[0] || coming) => Some(Answer::Nothing),
        _ => None,
    }
}

/// What the box makes sure of when it is answered, and that they are still next to each other.
fn still_with_him(o: &Offer, ped: usize) -> bool {
    let with_him = match o.kind {
        Kind::Companion { .. } => crate::bootycall::following_companion_name(ped).is_some(),
        Kind::Partner { .. } => crate::bootycall::nearby_partner_name(ped).is_some(),
        Kind::Flirt => false,
    };
    let near = local_player_ped()
        .and_then(entity_world_pos)
        .zip(entity_world_pos(ped))
        .is_some_and(|(a, b)| a.dist(b) <= MAX_DIST_M);
    with_him && near && !is_ped_dead_or_dying(ped)
}

/// Whether the controller's aim trigger is held, before each `tick_frame`.
pub fn note_aim(held: bool) {
    AIM_HELD.store(held, Ordering::Relaxed);
}

/// The controller's part of a frame: which of the rows' buttons are down, and the aim trigger.
fn note_pad(now: u64, keys: Keys) {
    let pad = on_pad();
    if WAS_PAD.swap(pad, Ordering::Relaxed) != pad {
        // Half a press on one device is none on the other, and its button is another one.
        crate::prompt::reset_focus_latch();
        PRESSED_KEY.store(0, Ordering::Relaxed);
        PAD_PRESSED.store(0, Ordering::Relaxed);
        if let Ok(mut st) = STATE.lock() {
            st.up = [false; 2];
            st.home = Home::Spent;
        }
        if SHOWN.load(Ordering::Acquire) {
            // The other button's icon at once.
            LAST_MS.store(0, Ordering::Relaxed);
            tracing::info!("intimacy/focus: now with the {}: a press begun on the other one does not count", if pad { "controller" } else { "keyboard" });
        }
    }
    if !pad || !AIM_HELD.load(Ordering::Relaxed) || blocked().is_some() || local_player_ped().is_none_or(|p| ped_current_vehicle(p).is_some()) {
        AIM_SINCE.store(0, Ordering::Relaxed);
    } else if AIM_SINCE.load(Ordering::Relaxed) == 0 {
        AIM_SINCE.store(now.max(1), Ordering::Relaxed);
    }
    if !pad {
        PAD_DOWN.store(0, Ordering::Relaxed);
        PAD_PRESSED.store(0, Ordering::Relaxed);
        return;
    }
    let b = buttons();
    let held = [keys.use_held, keys.second_held, keys.home_held];
    let down = (0..3).filter(|&i| held[i]).fold(0, |m, i| m | b[i]);
    PAD_DOWN.store(down, Ordering::Relaxed);
    let mut pressed = PAD_PRESSED.load(Ordering::Relaxed) & down;
    if SHOWN.load(Ordering::Acquire) && MISSED.load(Ordering::Relaxed) == 0 {
        let seen = [0, 1, 2].map(crate::prompt::focus_drawn);
        if seen.iter().all(|s| s.is_some()) {
            DRAWN.store((0..3).filter(|&i| seen[i] == Some(true)).fold(0, |m, i| m | 1 << i), Ordering::Relaxed);
        }
        // Noted here: the press may take the row away before the next control update.
        let drawn = DRAWN.load(Ordering::Relaxed);
        pressed |= (0..3).filter(|&i| held[i] && drawn & 1 << i != 0).fold(0, |m, i| m | b[i]);
    }
    PAD_PRESSED.store(pressed, Ordering::Relaxed);
}

fn tick_at(now: u64, keys: Keys) {
    note_pad(now, keys);
    SECOND_DOWN.store(keys.second_held, Ordering::Relaxed);
    KEYS_AT.store(now, Ordering::Relaxed);
    if !keys.second_held {
        PRESSED_KEY.store(0, Ordering::Relaxed);
    } else if SECOND.load(Ordering::Acquire) && SECOND_DRAWN.load(Ordering::Relaxed) && MISSED.load(Ordering::Relaxed) == 0 {
        // Noted here: the press may take the row away before the next control update.
        PRESSED_KEY.store(self::keys()[1], Ordering::Relaxed);
    }
    if SHOWN.load(Ordering::Acquire) && blocked().is_some() {
        // The script thread may be standing still, as in the pause menu.
        crate::prompt::focus_rows_yield();
    }
    if let Some(choice) = crate::native_ui::take_focus_choice() {
        // Only the person the dialog was opened for, and only if she still follows him.
        let ped = crate::native_ui::take_partner().filter(|&p| crate::bootycall::following_companion_name(p).is_some());
        match (choice, ped) {
            (KitchenChoice::Decline, _) => tracing::info!("intimacy/focus: not now"),
            (_, None) => tracing::info!("intimacy/focus: she is no longer with him, nothing done"),
            (KitchenChoice::Bikini, Some(ped)) => {
                let site = STATE.lock().ok().and_then(|mut st| st.box_site.take());
                crate::bootycall::spend_time_at(ped, site);
            }
            (KitchenChoice::Nude, Some(_)) => crate::bootycall::send_companion_home(),
        }
        return;
    }
    if !SHOWN.load(Ordering::Acquire) {
        return;
    }
    let pressed = crate::prompt::poll_focus_triggered() | keys.use_pressed;
    let Ok(mut st) = STATE.try_lock() else { return };
    if blocked().is_some() || !active() {
        st.home = Home::Spent;
        st.up = [false; 2];
        return;
    }
    let long = home_held_long(&mut st, now, keys.home_held);
    let companion = matches!(st.offer, Some(Offer { kind: Kind::Companion { .. }, .. }));
    let drawn = |i: usize| crate::prompt::focus_drawn(i) == Some(true);
    // Not drawn, it is not on offer. Both keys at once: the other one counts.
    let send_home = long && !pressed && companion && drawn(HOME);
    let answer = st.offer.filter(|o| o.direct && !send_home).and_then(|o| direct_answer(&mut st, &o, now, pressed, keys));
    match answer {
        Some(Answer::Nothing) => return,
        None if !pressed && !send_home => return,
        _ => {}
    }
    st.home = Home::Spent;
    st.box_site = None;
    let Some(offer) = st.offer.take() else { return };
    let Some(ped) = offer.person.still("focus press") else { return };
    // The next look shows what there is by then.
    LAST_MS.store(0, Ordering::Relaxed);
    if send_home {
        if crate::bootycall::following_companion_name(ped).is_some() {
            tracing::info!("intimacy/focus: 'Send Home' held ({:?}, ped={ped:#x})", offer.kind);
            crate::bootycall::send_companion_home();
        }
        return;
    }
    // Never somewhere else than the rows say: the place as it is now, or nothing.
    let now_there = crate::bootycall::place_beside_him();
    let site = offer.site.and_then(|s| now_there.filter(|n| same_site(&s, n)));
    if let Some(gone) = offer.site.filter(|_| site.is_none()) {
        tracing::info!("intimacy/focus: no longer beside the {}: nothing done, the rows are asked for again", gone.kind.prompt_noun());
        return;
    }
    if let Some(Answer::Row(i)) = answer {
        tracing::info!("intimacy/focus: '{}' taken ({:?}, ped={ped:#x})", offer.rows[i].unwrap_or("?"), offer.kind);
        match offer.kind {
            Kind::Flirt => crate::flirt::start_with(offer.person, Some(i == 1)),
            _ if !still_with_him(&offer, ped) => tracing::info!("intimacy/focus: she is no longer with him, nothing done"),
            _ => crate::bootycall::spend_time_as(offer.person, i == 0, site),
        }
        return;
    }
    tracing::info!("intimacy/focus: option taken ({:?}, ped={ped:#x})", offer.kind);
    if offer.direct {
        tracing::info!("intimacy/focus: '{}' is not drawn: the box instead, with its place", offer.rows[0].unwrap_or("?"));
    }
    match offer.kind {
        Kind::Companion { name } if !drawn(HOME) => {
            tracing::info!("intimacy/focus: 'Send Home' is not drawn: the box with both options instead");
            st.box_site = site;
            crate::native_ui::open_focus_modal(offer.person, name);
        }
        Kind::Companion { .. } => crate::bootycall::spend_time_at(ped, site),
        Kind::Partner { .. } => crate::bootycall::spend_time_at(ped, site),
        Kind::Flirt => crate::flirt::start_with(offer.person, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ui::sim_modal;
    use crate::prompt::sim_prompts;
    use crate::sim::{self, Call};

    const NO_CHECK: u32 = 1 << 17;
    const ALWAYS: u32 = 1 << 18;

    fn tick_frame(use_pressed: bool, home_held: bool) {
        super::tick_frame(Keys { use_pressed, home_held, ..Keys::default() });
    }
    fn tick_at(now: u64, use_pressed: bool, home_held: bool) {
        super::tick_at(now, Keys { use_pressed, home_held, ..Keys::default() });
    }

    const BOTH: &str = "Spend Time + Send Home (hold)";

    /// Everything is set before the game gets to know the prompt, and nothing is swapped afterwards.
    #[test]
    fn rows_are_complete_when_registered() {
        sim::isolated("focus::tests::rows_are_complete_when_registered", || {
            setup();
            sim::set_focus(Some(1));
            assert_eq!(look().as_deref(), Some("Flirt"));
            follow_him(1_000);
            assert_eq!(look().as_deref(), Some(BOTH));
            let rows = sim_prompts::focus();
            let lock_on = 1u64 << 14 | 1 << 17 | 1 << 18;
            for (n, i) in [0, HOME].into_iter().enumerate() {
                let (flags, control) = sim_prompts::focus_at_birth(i);
                assert_eq!(flags & (lock_on | 1), lock_on | 1, "row {i}");
                assert_eq!(control, sim_prompts::control_of(button_of(keys()[i])), "row {i}");
                assert_eq!(control, rows[n].1, "row {i} keeps it");
            }
            assert_eq!([0, HOME].map(sim_prompts::types_at_birth), [NO_CHECK, 0]);
            assert_ne!(rows[0].1, rows[1].1);
        });
    }

    /// Other keys chosen in the menu: the rows show them the next time.
    #[test]
    fn rows_follow_the_chosen_keys() {
        sim::isolated("focus::tests::rows_follow_the_chosen_keys", || {
            let ini = std::env::temp_dir().join(format!("visf-focus-{}.ini", std::process::id()));
            // SAFETY: this process runs this test alone, on this thread.
            unsafe { std::env::set_var("BBC_INTIMACY_KEYS_INI", &ini) };
            setup();
            sim::set_focus(Some(1));
            follow_him(1_000);
            assert_eq!(look().as_deref(), Some(BOTH));
            for (action, key) in [(Action::FocusHome, 0x09), (Action::FocusUse, i32::from(b'Q')), (Action::FocusHome, i32::from(b'E'))] {
                keybinds::set_action_keys(action, KeyPair::single(key));
                // The menu is open meanwhile: the rows are away.
                sim::set_held(false);
                assert_eq!(look(), None);
                sim::set_held(true);
                assert_eq!(look().as_deref(), Some(BOTH));
                let rows = sim_prompts::focus();
                for (i, k) in [keys()[0], keys()[HOME]].into_iter().enumerate() {
                    assert_eq!(rows[i].1, sim_prompts::control_of(button_of(k)), "row {i}");
                }
            }
            assert_eq!([keys()[0], keys()[HOME]], [i32::from(b'Q'), i32::from(b'E')]);
            let _ = std::fs::remove_file(&ini);
        });
    }

    #[test]
    fn spend_time_is_one_press_and_send_home_a_long_one() {
        sim::isolated("focus::tests::spend_time_is_one_press_and_send_home_a_long_one", || {
            setup();
            sim::set_focus(Some(1));
            follow_him(1_000);
            let sent = || {
                unsafe { crate::bootycall::pump_script_thread_locked(9_000) };
                sim::take_calls().contains(&Call::Wander(1))
            };
            let hold = |from: u64, ms: u64| {
                for t in (from..=from + ms).step_by(50) {
                    tick_at(t, false, true);
                }
            };
            let fresh = || {
                assert_eq!(look().as_deref(), Some(BOTH));
                tick_at(0, false, false);
            };
            // Down before the row was there.
            assert_eq!(look().as_deref(), Some(BOTH));
            hold(10_000, 5_000);
            assert!(!sent(), "it has to go up first");
            // A tap, or let go just before the end.
            fresh();
            hold(20_000, 900);
            tick_at(20_950, false, false);
            hold(21_000, 900);
            assert!(!sent());
            // He runs.
            fresh();
            hold(30_000, 500);
            sim::set_pos(0, 0.5);
            hold(30_550, 3_000);
            sim::set_pos(0, 0.0);
            assert!(!sent());
            // He turns to another one half way.
            sim::set_present(2, true);
            sim::set_pos(2, 2.0);
            fresh();
            hold(40_000, 600);
            sim::set_focus(Some(2));
            assert_eq!(look(), None, "with company nobody else is on offer");
            hold(40_650, 3_000);
            sim::set_focus(Some(1));
            look();
            hold(43_700, 3_000);
            assert!(!sent());
            // The focus is let go, a weapon comes out, or the switch is off.
            for spoil in 0..3 {
                fresh();
                hold(50_000, 600);
                match spoil {
                    0 => sim::set_held(false),
                    1 => sim::set_armed(true),
                    _ => set_enabled(false),
                }
                if spoil < 2 {
                    assert_eq!(look(), None);
                }
                hold(50_650, 3_000);
                tick_at(54_000, true, false);
                assert!(!sent() && !crate::native_ui::is_modal_open(), "{spoil}");
                sim::set_held(true);
                sim::set_armed(false);
                set_enabled(true);
                look();
            }
            // Not drawn, not on offer.
            fresh();
            sim_prompts::hide_focus(HOME, 34);
            hold(60_000, 3_000);
            assert!(!sent());
            sim_prompts::hide_focus(HOME, 0);
            // Both at once: the usual box, and she stays.
            fresh();
            hold(70_000, 950);
            tick_at(71_000, true, true);
            hold(71_050, 3_000);
            assert!(sim_modal::kind_is_partner() && !sent());
            assert_eq!(crate::native_ui::take_partner(), Some(sim::ped(1)));
            crate::native_ui::dismiss_kitchen_choice_modal();
            // One press, no box in between.
            fresh();
            press();
            assert!(sim_modal::kind_is_partner() && !crate::is_scene_active());
            crate::native_ui::dismiss_kitchen_choice_modal();
            // And held to the end.
            fresh();
            hold(80_000, 1_000);
            assert!(sent() && !crate::native_ui::is_modal_open());
            assert_eq!(look(), None, "walking off, not on offer");
        });
    }

    fn setup() {
        sim_prompts::install();
        keybinds::sim_vodka_icons();
        set_enabled(true);
        GAME.store(1, Ordering::Release);
        sim::set_pos(1, 1.5);
        sim::take_calls();
    }
    fn text() -> Option<String> {
        let rows = sim_prompts::focus();
        (!rows.is_empty()).then(|| rows.into_iter().map(|p| p.0).collect::<Vec<_>>().join(" + "))
    }
    /// Looks again at once, as the script thread would every 200 ms.
    fn look() -> Option<String> {
        pump_locked(LAST_MS.load(Ordering::Relaxed) + POLL_MS);
        text()
    }
    /// The E key goes up and down, read through the game's prompt.
    fn press() {
        sim_prompts::press_focus(false);
        tick_frame(false, false);
        sim_prompts::press_focus(true);
        tick_frame(false, false);
        sim_prompts::press_focus(false);
        tick_frame(false, false);
    }
    fn follow_him(t: u64) {
        sim::set_pos(1, 1.5);
        crate::bootycall::request_adopt_live_companion(sim::ped(1), "Valeria", false);
        for i in 0..3 {
            unsafe { crate::bootycall::pump_script_thread_locked(t + i * 200) };
        }
        assert_eq!(crate::bootycall::following_companion_name(sim::ped(1)), Some("Valeria"));
        sim::take_calls();
    }

    #[test]
    fn functions_that_are_not_the_expected_ones_leave_it_off() {
        sim::isolated("focus::tests::functions_that_are_not_the_expected_ones_leave_it_off", || {
            set_enabled(true);
            sim::set_focus(Some(1));
            assert!(!active() && look().is_none() && GAME.load(Ordering::Relaxed) == 2);
            // And only the exact bytes are accepted.
            for (rva, bytes) in FOCUS_SIM {
                for (i, b) in bytes.iter().enumerate() {
                    unsafe { sim::put(base() + rva + i, *b) };
                }
            }
            assert!(focus_functions_ok());
            for (rva, bytes) in FOCUS_SIM {
                unsafe { sim::put(base() + rva + 5, !bytes[5]) };
                assert!(!focus_functions_ok());
                unsafe { sim::put(base() + rva + 5, bytes[5]) };
            }
        });
    }

    #[test]
    fn off_asks_the_game_nothing() {
        sim::isolated("focus::tests::off_asks_the_game_nothing", || {
            setup();
            set_enabled(false);
            sim::set_focus(Some(1));
            assert!(!has_work(u64::MAX) && !active());
            assert!(look().is_none() && !sim_prompts::focus_created());
            tick_frame(true, false);
            assert!(!crate::native_ui::is_modal_open() && !crate::flirt::has_script_work());
            // Send Home is where it always was.
            follow_him(1_000);
            assert!(sim_prompts::others().contains(&"Send Valeria Home".to_owned()), "{:?}", sim_prompts::others());
        });
    }

    #[test]
    fn gone_as_soon_as_something_does_not_hold() {
        sim::isolated("focus::tests::gone_as_soon_as_something_does_not_hold", || {
            setup();
            assert_eq!(look(), None, "nobody focused");
            sim::set_focus(Some(1));
            let back = |why: &str| assert_eq!(look().as_deref(), Some("Flirt"), "{why}");
            let gone = |why: &str| {
                assert_eq!(look(), None, "{why}");
                tick_frame(true, false);
                assert!(!crate::flirt::has_script_work() && !crate::native_ui::is_modal_open(), "{why}");
            };
            back("focused");
            assert_eq!(sim_prompts::focus()[0].1, sim_prompts::control_of(button()));
            sim::set_focus(None);
            gone("nobody");
            sim::set_focus(Some(1));
            sim::set_held(false);
            gone("let go: only passing by");
            sim::set_held(true);
            sim::set_focus(Some(1));
            back("again");
            sim::set_armed(true);
            gone("armed");
            sim::set_armed(false);
            back("weapon away");
            sim::set_dead(1, true);
            gone("dead");
            sim::set_dead(1, false);
            back("alive");
            sim::set_pos(1, 3.2);
            gone("too far");
            sim::set_pos(1, 1.5);
            back("near");
            sim::set_in_car(0, true);
            gone("he is in a car");
            sim::set_in_car(0, false);
            back("on foot");
            for data in sim::REFUSED {
                sim::set_data(1, data);
                gone("not allowed");
                sim::set_data(1, sim::Data::Adult);
                back("allowed");
            }
            sim::set_present(1, false);
            gone("despawned");
            sim::set_present(1, true);
            back("there");
            // Nothing is done to her while she is only focused.
            assert!(sim::take_calls().is_empty() && !sim::blocked(1));
            set_enabled(false);
            assert_eq!(look(), None, "switched off");
        });
    }

    #[test]
    fn a_stranger_gets_the_flirt_dialog_and_never_a_scene() {
        sim::isolated("focus::tests::a_stranger_gets_the_flirt_dialog_and_never_a_scene", || {
            setup();
            sim::set_focus(Some(1));
            look();
            // Gone between the look and the press.
            sim::reuse_slot(1);
            press();
            assert!(!crate::flirt::has_script_work(), "somebody else in her place");
            assert_eq!(look().as_deref(), Some("Flirt"));
            // He turns to another one: that is who it starts with.
            sim::set_present(2, true);
            sim::set_pos(2, 2.0);
            sim::set_focus(Some(2));
            sim_prompts::press_focus(true);
            assert_eq!(look().as_deref(), Some("Flirt"));
            tick_frame(false, false);
            assert!(!crate::flirt::has_script_work(), "a key already down is not a press");
            press();
            unsafe { crate::flirt::pump_script_thread_locked(5_000) };
            assert!(sim_modal::kind_is_flirt() && !crate::is_scene_active());
            assert!(sim::take_calls().iter().all(|c| !matches!(c, Call::Face(1) | Call::Clear(1))));
            assert_eq!(look(), None, "not with a dialog open");
        });
    }

    #[test]
    fn the_companion_gets_her_name_and_the_same_two_paths() {
        sim::isolated("focus::tests::the_companion_gets_her_name_and_the_same_two_paths", || {
            setup();
            follow_him(1_000);
            assert!(sim_prompts::others().is_empty(), "only on focus: {:?}", sim_prompts::others());
            sim::set_focus(Some(1));
            assert_eq!(look().as_deref(), Some(BOTH));
            // The game does not draw the second row: the first key opens the box, as before.
            sim_prompts::hide_focus(HOME, 34);

            press();
            assert!(sim_modal::kind_is_focus());
            sim_modal::answer(KitchenChoice::Decline);
            tick_frame(false, false);
            assert!(!crate::native_ui::is_modal_open());

            look();
            press();
            sim_modal::answer(KitchenChoice::Bikini);
            tick_frame(false, false);
            assert!(sim_modal::kind_is_partner() && !crate::is_scene_active(), "the usual box comes next");
            assert_eq!(crate::native_ui::take_partner(), Some(sim::ped(1)));
            crate::native_ui::dismiss_kitchen_choice_modal();

            // Another one stands closer and she is gone when he answers.
            for spoil in [0, 1, 2] {
                look();
                press();
                assert!(sim_modal::kind_is_focus(), "{spoil}");
                sim::set_present(2, true);
                sim::set_pos(2, 0.5);
                match spoil {
                    0 => sim::set_present(1, false),
                    1 => sim::set_data(1, sim::Data::ChildClass),
                    _ => sim::set_data(1, sim::Data::NoPerson),
                }
                sim_modal::answer(KitchenChoice::Bikini);
                tick_frame(false, false);
                assert!(!crate::native_ui::is_modal_open(), "{spoil}");
                sim::set_present(1, true);
                sim::set_data(1, sim::Data::Adult);
            }

            look();
            press();
            sim_modal::answer(KitchenChoice::Nude);
            tick_frame(false, false);
            sim::take_calls();
            // He opens it once more before she has turned round, and answers when she is on her way.
            look();
            press();
            assert!(sim_modal::kind_is_focus());
            unsafe { crate::bootycall::pump_script_thread_locked(9_000) };
            assert!(sim::take_calls().contains(&Call::Wander(1)));
            sim_modal::answer(KitchenChoice::Bikini);
            tick_frame(false, false);
            assert!(!crate::native_ui::is_modal_open(), "she already left");
            assert_eq!(look(), None, "walking off, not on offer");
        });
    }

    /// The game says that E is off while he focuses: its state is passed over from the start, and after four
    /// looks without being drawn, everything. "Send Home" is drawn as it is and stays so.
    #[test]
    fn a_row_that_is_not_drawn_gets_help_step_by_step() {
        sim::isolated("focus::tests::a_row_that_is_not_drawn_gets_help_step_by_step", || {
            setup();
            sim::set_mission(Some(false));
            sim::set_focus(Some(1));
            follow_him(1_000);
            look();
            assert_eq!([0, HOME].map(sim_prompts::focus_types), [NO_CHECK, 0]);
            sim_prompts::hide_focus(0, 13);
            for _ in 0..3 {
                look();
            }
            assert_eq!(sim_prompts::focus_types(0), NO_CHECK);
            look();
            assert_eq!([0, HOME].map(sim_prompts::focus_types), [NO_CHECK | ALWAYS, 0]);
            sim_prompts::hide_focus(0, 0);
            // Away: never of that type. Back: at once.
            sim::set_held(false);
            assert_eq!(look(), None);
            assert_eq!(sim_prompts::focus_types(0), NO_CHECK);
            sim::set_held(true);
            look();
            assert_eq!(sim_prompts::focus_types(0), NO_CHECK | ALWAYS);
            // "Send Home" only for a control that is off, not for the game's other reasons.
            for (why, types) in [(34, 0), (13, NO_CHECK)] {
                sim_prompts::hide_focus(HOME, why);
                for _ in 0..2 {
                    look();
                }
                assert_eq!(sim_prompts::focus_types(HOME), types, "{why}");
            }
            for _ in 0..4 {
                look();
            }
            assert_eq!(sim_prompts::focus_types(HOME), NO_CHECK | ALWAYS);
        });
    }

    /// Without the game's checks the mod's own have to do: each of them takes the rows and the type away.
    #[test]
    fn nothing_is_forced_on_screen_at_the_wrong_moment() {
        sim::isolated("focus::tests::nothing_is_forced_on_screen_at_the_wrong_moment", || {
            setup();
            sim::set_focus(Some(1));
            // Not known whether a mission is on: never forced.
            sim::set_mission(None);
            assert_eq!(look().as_deref(), Some("Flirt"));
            sim_prompts::hide_focus(0, 13);
            for _ in 0..8 {
                look();
            }
            assert_eq!(sim_prompts::focus_types(0), NO_CHECK);
            sim::set_mission(Some(false));
            for _ in 0..5 {
                look();
            }
            let forced = || {
                look();
                assert_eq!(sim_prompts::focus_types(0), NO_CHECK | ALWAYS);
            };
            type Set = fn(bool);
            let cases: [(&str, Set, bool); 7] = [
                ("pause", sim::set_paused, true),
                ("phone", sim::set_phone, true),
                ("mission", |on| sim::set_mission(Some(on)), true),
                ("scene", |on| crate::sim_scene(on), true),
                ("vehicle", |on| sim::set_in_car(0, on), false),
                ("weapon", sim::set_armed, false),
                (
                    "dialog",
                    |on| {
                        if on {
                            crate::native_ui::open_focus_modal(adult::pin(sim::ped(1), "t").unwrap(), "V")
                        } else {
                            crate::native_ui::dismiss_kitchen_choice_modal()
                        }
                    },
                    true,
                ),
            ];
            for (why, set, any_thread) in cases {
                forced();
                set(true);
                if any_thread {
                    // The script thread stands still.
                    tick_frame(false, false);
                    assert_eq!(sim_prompts::focus_types(0), NO_CHECK, "{why}");
                }
                // One check, not a full look.
                pump_locked(LAST_MS.load(Ordering::Relaxed) + CHECK_MS);
                assert_eq!((text(), sim_prompts::focus_types(0)), (None, NO_CHECK), "{why}");
                assert_eq!(look(), None, "{why}");
                set(false);
            }
            forced();
        });
    }

    #[test]
    fn gone_within_two_checks_of_letting_go() {
        sim::isolated("focus::tests::gone_within_two_checks_of_letting_go", || {
            setup();
            sim::set_focus(Some(1));
            assert_eq!(look().as_deref(), Some("Flirt"));
            let t = LAST_MS.load(Ordering::Relaxed);
            assert!(!has_work(t + CHECK_MS - 1) && has_work(t + CHECK_MS));
            pump_locked(t + 10);
            assert!(text().is_some() && LAST_MS.load(Ordering::Relaxed) == t, "no full look");
            // For one frame the game says no.
            sim::set_held(false);
            pump_locked(t + 20);
            sim::set_held(true);
            pump_locked(t + 30);
            sim::set_held(false);
            pump_locked(t + 40);
            assert!(text().is_some());
            pump_locked(t + 50);
            assert_eq!(text(), None);
            assert!(!has_work(t + 100) && has_work(t + 250), "back to the usual pace");
        });
    }

    const THREE: &str = "Have Sex (Nude) + Have Sex (Her Outfit) + Send Home (hold)";

    fn keys_at(t: u64, first: bool, second: bool) {
        super::tick_at(t, Keys { use_pressed: first, use_held: first, second_held: second, home_held: false });
    }
    /// The answer the usual code finds, and for whom.
    fn answered() -> Option<(KitchenChoice, usize)> {
        let (c, mission) = crate::native_ui::take_choice()?;
        assert!(!mission);
        Some((c, crate::native_ui::take_partner().unwrap()))
    }
    /// Let go and focused again.
    fn again() -> (String, u64) {
        sim::set_held(false);
        assert_eq!(look(), None);
        sim::set_held(true);
        let rows = look().unwrap();
        (rows, LAST_MS.load(Ordering::Relaxed))
    }

    #[test]
    fn direct_rows_answer_without_a_box() {
        sim::isolated("focus::tests::direct_rows_answer_without_a_box", || {
            setup();
            set_direct(true);
            sim::set_mission(Some(false));
            sim::set_focus(Some(1));
            follow_him(1_000);
            let her = sim::ped(1);
            let fresh = || {
                let (rows, t) = again();
                assert_eq!(rows, THREE);
                t
            };
            let none = |why: &str| {
                assert!(answered().is_none() && !crate::native_ui::is_modal_open(), "{why}");
            };
            for (second, choice) in [(false, KitchenChoice::Nude), (true, KitchenChoice::Bikini)] {
                // Down since before the row was there.
                let t = fresh();
                for i in 0..20 {
                    keys_at(t + 300 + i, !second && i == 0, second);
                }
                none("held from before");
                // Up, then down.
                keys_at(t + 400, false, false);
                none("only up");
                keys_at(t + 410, !second, second);
                assert_eq!(answered(), Some((choice, her)));
                assert!(crate::furniture::take_pending_scene().is_none(), "where he stands");
                assert!(!crate::native_ui::is_modal_open());
                keys_at(t + 420, !second, second);
                none("once");

                // Let go of the focus, both keys at once, walked off, gone.
                let t = fresh();
                keys_at(t + 10, false, false);
                sim::set_held(false);
                pump_locked(t + 20);
                keys_at(t + 21, !second, second);
                none("letting go");
                let t = fresh();
                keys_at(t + 10, false, false);
                keys_at(t + 20, true, true);
                none("both");
                let t = fresh();
                keys_at(t + 10, false, false);
                sim::set_pos(1, 3.5);
                keys_at(t + 20, !second, second);
                none("too far");
                sim::set_pos(1, 1.5);
                let t = fresh();
                keys_at(t + 10, false, false);
                sim::set_mission(Some(true));
                keys_at(t + 20, !second, second);
                none("a mission began");
                sim::set_mission(Some(false));
                let t = fresh();
                keys_at(t + 10, false, false);
                sim::set_data(1, sim::Data::ChildClass);
                keys_at(t + 20, !second, second);
                none("not allowed");
                sim::set_data(1, sim::Data::Adult);
                // Not allowed any more between the press and the answer.
                let t = fresh();
                keys_at(t + 10, false, false);
                keys_at(t + 20, !second, second);
                sim::set_data(1, sim::Data::ChildClass);
                assert!(crate::native_ui::take_choice().is_some() && crate::native_ui::take_partner().is_none());
                sim::set_data(1, sim::Data::Adult);
            }
        });
    }

    #[test]
    fn the_first_key_does_what_its_row_says_whatever_else_is_missing() {
        sim::isolated("focus::tests::the_first_key_does_what_its_row_says_whatever_else_is_missing", || {
            setup();
            set_direct(true);
            sim::set_focus(Some(1));
            follow_him(1_000);
            for hide in [vec![1], vec![HOME], vec![1, HOME]] {
                let (rows, t) = again();
                assert_eq!(rows, THREE);
                hide.iter().for_each(|&i| sim_prompts::hide_focus(i, 34));
                keys_at(t + 290, false, false);
                keys_at(t + 300, true, false);
                assert!(!crate::native_ui::is_modal_open(), "{hide:?}");
                assert_eq!(answered(), Some((KitchenChoice::Nude, sim::ped(1))), "{hide:?}");
                hide.iter().for_each(|&i| sim_prompts::hide_focus(i, 0));
            }
            // Its own row is missing: the box, and with "Send Home" gone too the one that has it.
            for (hide, focus_box) in [(vec![0], false), (vec![0, HOME], true)] {
                let (_, t) = again();
                hide.iter().for_each(|&i| sim_prompts::hide_focus(i, 34));
                keys_at(t + 10, false, false);
                keys_at(t + 20, true, false);
                assert!(!crate::native_ui::is_modal_open(), "they are only just coming");
                keys_at(t + 290, false, false);
                keys_at(t + 300, true, false);
                assert_eq!((sim_modal::kind_is_focus(), sim_modal::kind_is_partner()), (focus_box, !focus_box), "{hide:?}");
                crate::native_ui::dismiss_kitchen_choice_modal();
                let _ = crate::native_ui::take_partner();
                hide.iter().for_each(|&i| sim_prompts::hide_focus(i, 0));
            }
            // The second key does nothing without its row.
            let (_, t) = again();
            sim_prompts::hide_focus(1, 34);
            keys_at(t + 290, false, false);
            keys_at(t + 300, false, true);
            assert!(answered().is_none() && !crate::native_ui::is_modal_open());
        });
    }

    /// Another option has the button of the second row: it goes first, then with the other control of its key.
    #[test]
    fn a_row_that_lost_its_button_wins_it() {
        sim::isolated("focus::tests::a_row_that_lost_its_button_wins_it", || {
            setup();
            sim::set_mission(Some(false));
            sim::set_focus(Some(1));
            // Without the switch nothing of the kind.
            assert_eq!(look().as_deref(), Some("Flirt"));
            sim_prompts::hide_focus(0, 3);
            for _ in 0..3 {
                look();
            }
            assert_eq!(sim_prompts::focus_score(0), 0.0);
            sim_prompts::hide_focus(0, 0);
            set_direct(true);
            assert_eq!(look().as_deref(), Some("Smooth Flirt + Bold Invite Home"));
            let control = || sim_prompts::focus()[1].1;
            let first = control();
            for why in [3, 36] {
                sim_prompts::hide_focus(1, why);
                look();
                assert_eq!((sim_prompts::focus_score(1), control()), (1.0e6, first), "{why}");
                assert_eq!(sim_prompts::focus_types(1), NO_CHECK);
            }
            for _ in 0..2 {
                look();
            }
            assert_ne!(control(), first, "the other control of the same key");
            let second = control();
            // Drawn now: it stays so, also the next time.
            sim_prompts::hide_focus(1, 0);
            again();
            assert_eq!((sim_prompts::focus_score(1), control()), (1.0e6, second));
            // Nothing else is touched, and it ends.
            sim_prompts::hide_focus(1, 3);
            for _ in 0..12 {
                look();
            }
            assert_eq!((sim_prompts::focus_score(0), sim_prompts::focus_score(1), control()), (0.0, 1.0e6, second));
            assert_eq!(sim_prompts::focus_types(1), NO_CHECK, "never forced for this");
        });
    }

    /// What one control update switches off, `ms` after the last look at the focus and the keys.
    fn off(ms: u64) -> Vec<u16> {
        let before = (CHECK_AT.load(Ordering::Relaxed), KEYS_AT.load(Ordering::Relaxed));
        let then = crate::now_ms().saturating_sub(ms);
        CHECK_AT.store(then, Ordering::Relaxed);
        KEYS_AT.store(then, Ordering::Relaxed);
        let ids = sim::controls_off();
        CHECK_AT.store(before.0, Ordering::Relaxed);
        KEYS_AT.store(before.1, Ordering::Relaxed);
        ids
    }
    fn id_of(input: &str) -> u16 {
        crate::math::joaat32(input) as u16 | 1
    }
    fn check() {
        pump_locked(CHECK_AT.load(Ordering::Relaxed) + CHECK_MS);
    }

    /// C looks behind in the game: not while its row is there, with either of the two controls the row may have.
    #[test]
    fn the_second_keys_own_use_is_held_back_only_with_its_row() {
        sim::isolated("focus::tests::the_second_keys_own_use_is_held_back_only_with_its_row", || {
            let ini = std::env::temp_dir().join(format!("visf-back-{}.ini", std::process::id()));
            // SAFETY: this process runs this test alone, on this thread.
            unsafe { std::env::set_var("BBC_INTIMACY_KEYS_INI", &ini) };
            while crate::now_ms() < 2_000 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            setup();
            sim::plant_controls();
            sim::set_mission(Some(false));
            sim::set_focus(Some(1));
            // The box needs no second key.
            assert_eq!(look().as_deref(), Some("Flirt"));
            assert!(off(0).is_empty());
            set_direct(true);
            for (key, input) in [
                (i32::from(b'C'), Some("INPUT_LOOK_BEHIND")),
                (i32::from(b'V'), Some("INPUT_NEXT_CAMERA")),
                (keybinds::VK_CONTROL, Some("INPUT_DUCK")),
            ] {
                keybinds::set_action_keys(Action::FocusSecond, KeyPair::single(key));
                assert_eq!(keys()[1], key);
                let want: Vec<u16> = input.map(id_of).into_iter().collect();
                // The row with its usual control, and with the other one of the key: the one that is switched off.
                for other in [false, true] {
                    let (rows, mut t) = again();
                    assert_eq!(rows, "Smooth Flirt + Bold Invite Home");
                    if other {
                        for _ in 0..5 {
                            sim_prompts::hide_focus(1, 3);
                            look();
                        }
                        assert!(off(0).is_empty(), "not on screen: the key is the game's");
                        assert_eq!(sim_prompts::focus()[1].1, want[0]);
                        sim_prompts::hide_focus(1, 0);
                        look();
                        t = LAST_MS.load(Ordering::Relaxed);
                    }
                    keys_at(t + 1, false, false);
                    assert_eq!(off(0), want);
                    // The row is what it was, and still does not have its control looked at.
                    let row = sim_prompts::focus()[1].clone();
                    look();
                    assert_eq!((off(0), sim_prompts::focus()[1].clone()), (want.clone(), row));
                    assert_ne!(sim_prompts::focus_types(1) & NO_CHECK, 0);
                    assert_ne!(sim_prompts::focus_at_birth(1).0 & 1 << 61, 0);

                    // The focus is let go: at the first check, though the row may still be there for one more.
                    sim::set_held(false);
                    check();
                    assert!(text().is_some() && off(0).is_empty());
                    check();
                    assert!(text().is_none() && off(0).is_empty());

                    // Not with the row there and everything else in the way.
                    let ways: [(&str, fn(bool)); 5] = [
                        ("paused", |on| sim::set_paused(on)),
                        ("scene", |on| crate::sim_scene(on)),
                        ("controller", |on| crate::sim_kbm(!on)),
                        ("the prompts' switch", |on| set_enabled(!on)),
                        ("the answers' switch", |on| set_direct(!on)),
                    ];
                    for (why, set) in ways {
                        for down in [false, true] {
                            let (_, t) = again();
                            keys_at(t + 1, false, false);
                            assert_eq!(off(0), want);
                            if down {
                                SECOND_DOWN.store(true, Ordering::Relaxed);
                                PRESSED_KEY.store(key, Ordering::Relaxed);
                                assert_eq!(off(0), want);
                            }
                            set(true);
                            assert!(held_back_at(CHECK_AT.load(Ordering::Relaxed)).is_none(), "{why}");
                            // The controller holds back its own buttons.
                            if why != "scene" && why != "controller" {
                                assert!(off(0).is_empty(), "{why}");
                            }
                            set(false);
                            SECOND_DOWN.store(false, Ordering::Relaxed);
                        }
                    }
                    // Nobody looks any more, as with the script thread standing still.
                    let (_, t) = again();
                    keys_at(t + 1, false, false);
                    assert!(!off(STALE_MS - 100).is_empty() && off(STALE_MS + 100).is_empty());
                }
            }
            let _ = std::fs::remove_file(&ini);
        });
    }

    /// Pressed for its row and still down when that goes: it is nothing to the game until it has been up.
    #[test]
    fn a_press_for_the_row_never_reaches_the_game() {
        sim::isolated("focus::tests::a_press_for_the_row_never_reaches_the_game", || {
            while crate::now_ms() < 2_000 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            setup();
            sim::plant_controls();
            sim::set_mission(Some(false));
            set_direct(true);
            sim::set_focus(Some(1));
            let back = vec![id_of("INPUT_LOOK_BEHIND")];
            look();
            let t = LAST_MS.load(Ordering::Relaxed);
            // He lets go of the focus with the key down, before the row has seen it up.
            keys_at(t + 1, false, true);
            assert_eq!(off(0), back);
            sim::set_held(false);
            check();
            check();
            assert!(text().is_none());
            for i in 0..50 {
                keys_at(t + 100 + i * 20, false, true);
                assert_eq!(off(0), back, "{i}");
            }
            keys_at(t + 1_200, false, false);
            assert!(off(0).is_empty(), "up: the game's again");
            keys_at(t + 1_210, false, true);
            assert!(off(0).is_empty(), "a new press is the game's");
            keys_at(t + 1_220, false, false);

            // The mod is told of no key any more, or goes away, with the key down.
            for gone in [false, true] {
                let (_, t) = again();
                keys_at(t + 1, false, true);
                assert_eq!(off(0), back);
                sim::set_held(false);
                check();
                check();
                assert_eq!(off(0), back);
                if gone {
                    set_enabled(false);
                    assert!(off(0).is_empty());
                    set_enabled(true);
                } else {
                    assert!(off(STALE_MS + 100).is_empty());
                }
                assert!(off(0).is_empty(), "and it does not come back");
                keys_at(t + 500, false, false);
            }

            // The press that counts: the row goes at once, the key a moment later.
            let (_, t) = again();
            keys_at(t + 300, false, false);
            keys_at(t + 310, false, true);
            assert!(crate::flirt::has_script_work());
            for i in 0..10 {
                look();
                keys_at(t + 320 + i, false, true);
                assert_eq!(off(0), back, "{i}");
            }
            assert!(text().is_none());
            keys_at(t + 400, false, false);
            assert!(off(0).is_empty());
        });
    }

    #[test]
    fn direct_flirt_opens_no_box_and_goes_on_as_always() {
        sim::isolated("focus::tests::direct_flirt_opens_no_box_and_goes_on_as_always", || {
            setup();
            set_direct(true);
            sim::set_focus(Some(1));
            // A wall is nothing to a stranger's rows.
            crate::furniture::sim_active(Some((place(FurnitureKind::Wall, 0, 0.5), None)));
            assert_eq!(look().as_deref(), Some("Smooth Flirt + Bold Invite Home"));
            let t = LAST_MS.load(Ordering::Relaxed);
            keys_at(t + 300, false, false);
            keys_at(t + 310, false, true);
            assert!(crate::flirt::has_script_work() && !crate::native_ui::is_modal_open());
            let mut phases = vec![];
            for at in (5_000..7_000).step_by(100) {
                unsafe { crate::flirt::pump_script_thread_locked(at) };
                phases.push(crate::flirt::sim_phase());
                assert!(!crate::native_ui::is_modal_open());
            }
            // Time to turn to each other, then his line and her reaction.
            assert_eq!(phases[..9], ["choosing"; 9]);
            assert_eq!(phases[10], "reacting");
            assert!(!crate::is_scene_active());
        });
    }

    use crate::furniture_catalog::FurnitureKind;

    fn place(kind: FurnitureKind, entity: usize, x: f32) -> FurnitureTarget {
        let at = crate::math::Vec3::new(x, 0.0, 5.0);
        FurnitureTarget {
            entity,
            key64: 0,
            kind,
            is_building: false,
            world_pos: at,
            anchor_pos: at,
            anchor_yaw: 0.0,
            surface_z: 4.0,
            floor_z: 4.0,
            dist_to_player: x,
            exit_spots: None,
            car_constraint: None,
        }
    }
    fn find(p: Option<FurnitureTarget>) {
        crate::furniture::sim_active(p.map(|p| (p, None)));
    }
    fn there() -> Option<(FurnitureKind, usize)> {
        crate::furniture::take_pending_scene().map(|p| (p.kind, p.entity))
    }
    fn with_place(noun: &str) -> String {
        format!("Have Sex (Nude) - {noun} + Have Sex (Her Outfit) - {noun} + Send Home (hold)")
    }

    #[test]
    fn the_rows_name_the_place_and_it_happens_there() {
        sim::isolated("focus::tests::the_rows_name_the_place_and_it_happens_there", || {
            setup();
            set_direct(true);
            sim::set_focus(Some(1));
            follow_him(1_000);
            let her = sim::ped(1);
            use FurnitureKind::*;
            for (kind, entity, noun) in [
                (Wall, 0, "Wall"),
                (Couch, 0x7000, "Couch"),
                (Bed, 0x7100, "Bed"),
                (CarHood, 0x8000, "Car Hood"),
                (CarTrunk, 0x8000, "Car Trunk"),
                (CarSide, 0x8000, "Car Side"),
                (TruckBed, 0x8000, "Truck Bed"),
            ] {
                for second in [false, true] {
                    // With a second place it is the first one.
                    crate::furniture::sim_active(Some((place(kind, entity, 0.8), Some(place(CarRear, 0x9000, 1.0)))));
                    let (rows, t) = again();
                    assert_eq!(rows, with_place(noun));
                    keys_at(t + 10, false, false);
                    // A little farther along: the same place, as it is now.
                    find(Some(place(kind, entity, 1.2)));
                    keys_at(t + 20, !second, second);
                    let want = if second { KitchenChoice::Bikini } else { KitchenChoice::Nude };
                    assert_eq!(answered(), Some((want, her)), "{noun}");
                    let got = crate::furniture::take_pending_scene().unwrap();
                    assert_eq!((got.kind, got.entity, got.anchor_pos.x), (kind, entity, 1.2));

                    // Gone, or another one, before the key goes down.
                    let other = if kind == Wall { Couch } else { Wall };
                    for now in [None, Some(place(other, 0x7000, 0.8)), Some(place(kind, entity, 3.0))] {
                        find(Some(place(kind, entity, 0.8)));
                        let (_, t) = again();
                        keys_at(t + 10, false, false);
                        find(now);
                        keys_at(t + 20, !second, second);
                        assert!(answered().is_none() && there().is_none() && !crate::native_ui::is_modal_open(), "{noun}");
                        // And the rows say so at once.
                        let rows = look().unwrap();
                        assert_eq!(rows, now.map_or(THREE.to_owned(), |n| with_place(n.kind.prompt_noun())));
                    }
                }
            }
        });
    }

    #[test]
    fn the_named_place_does_not_flicker() {
        sim::isolated("focus::tests::the_named_place_does_not_flicker", || {
            setup();
            set_direct(true);
            sim::set_focus(Some(1));
            follow_him(1_000);
            let hood = place(FurnitureKind::CarHood, 0x8000, 0.8);
            let side = place(FurnitureKind::CarSide, 0x8000, 0.8);
            find(Some(hood));
            look();
            for i in 0..20 {
                find(match i % 4 {
                    0 => Some(side),
                    2 => None,
                    _ => Some(hood),
                });
                assert_eq!(look(), Some(with_place("Car Hood")), "{i}");
            }
            find(Some(side));
            assert_eq!(look(), Some(with_place("Car Hood")));
            assert_eq!(look(), Some(with_place("Car Side")));
            find(None);
            look();
            assert_eq!(look().as_deref(), Some(THREE));
            // Along a wall it stays the wall.
            for i in 0..20 {
                find(Some(place(FurnitureKind::Wall, 0, i as f32 * 0.3)));
                if i > 0 {
                    assert_eq!(look(), Some(with_place("Wall")), "{i}");
                } else {
                    look();
                }
            }
        });
    }

    #[test]
    fn a_missing_row_keeps_the_place_in_the_box() {
        sim::isolated("focus::tests::a_missing_row_keeps_the_place_in_the_box", || {
            setup();
            set_direct(true);
            sim::set_focus(Some(1));
            follow_him(1_000);
            find(Some(place(FurnitureKind::Wall, 0, 0.8)));
            for hide in [vec![0], vec![0, 1], vec![0, HOME]] {
                let (_, t) = again();
                hide.iter().for_each(|&i| sim_prompts::hide_focus(i, 34));
                keys_at(t + 290, false, false);
                keys_at(t + 300, true, false);
                if hide == [0, HOME] {
                    assert!(sim_modal::kind_is_focus());
                    sim_modal::answer(KitchenChoice::Bikini);
                    keys_at(t + 310, false, false);
                }
                assert!(sim_modal::kind_is_partner() && crate::native_ui::is_modal_open());
                assert_eq!(there(), Some((FurnitureKind::Wall, 0)), "{hide:?}");
                crate::native_ui::dismiss_kitchen_choice_modal();
                let _ = crate::native_ui::take_partner();
                hide.iter().for_each(|&i| sim_prompts::hide_focus(i, 0));
            }
        });
    }

    #[test]
    fn on_foot_a_place_is_used_from_the_rows_only() {
        sim::isolated("focus::tests::on_foot_a_place_is_used_from_the_rows_only", || {
            setup();
            sim::set_focus(Some(1));
            sim::set_held(false);
            follow_him(1_000);
            find(Some(place(FurnitureKind::Wall, 0, 0.8)));
            let mut t = 2_000;
            let mut own = || {
                t += 100;
                unsafe { crate::bootycall::pump_script_thread_locked(t) };
                let on = crate::bootycall::furniture_prompt_visible();
                assert_eq!(sim_prompts::others().contains(&"Use Wall with Valeria".to_owned()), on);
                on
            };
            assert!(own());
            // Switch off: as it was, also while he focuses.
            sim::set_held(true);
            assert_eq!(look().as_deref(), Some(BOTH));
            assert!(own());
            set_direct(true);
            assert_eq!(look(), Some(with_place("Wall")));
            assert!(!crate::bootycall::furniture_prompt_visible(), "not even in the same frame");
            assert!(!own() && !own());
            assert_eq!(look(), Some(with_place("Wall")), "still found meanwhile");
            // Not focusing: nothing on Space, and what it does is not asked.
            sim::set_held(false);
            assert_eq!(look(), None);
            assert!(!own() && !own());
            assert!(crate::bootycall::place_beside_him().is_some(), "still found");
            // A controller has the same rows.
            crate::sim_kbm(false);
            assert!(!own());
            crate::sim_kbm(true);
            assert!(!own());
            // Either switch off: as always.
            set_direct(false);
            assert!(own());
            set_direct(true);
            set_enabled(false);
            assert!(own());
        });
    }

    /// A paying client keeps his box, his prices and the places' own prompts.
    #[test]
    fn a_paying_client_is_as_before() {
        sim::isolated("focus::tests::a_paying_client_is_as_before", || {
            setup();
            set_direct(true);
            sim::set_focus(Some(1));
            follow_him(1_000);
            crate::bootycall::sim_paying();
            find(Some(place(FurnitureKind::Couch, 0x7000, 0.8)));
            assert_eq!(look().as_deref(), Some(BOTH));
            unsafe { crate::bootycall::pump_script_thread_locked(2_000) };
            assert!(crate::bootycall::furniture_prompt_visible());
            let t = LAST_MS.load(Ordering::Relaxed);
            keys_at(t + 300, false, false);
            keys_at(t + 310, true, false);
            assert!(crate::native_ui::is_modal_open() && there().is_none() && answered().is_none());
        });
    }

    #[test]
    fn no_place_without_the_partner_prompts() {
        sim::isolated("focus::tests::no_place_without_the_partner_prompts", || {
            setup();
            find(Some(place(FurnitureKind::Wall, 0, 0.8)));
            crate::bootycall::set_partner_prompts_enabled(true);
            assert!(crate::bootycall::place_beside_him().is_some());
            crate::bootycall::set_partner_prompts_enabled(false);
            assert!(crate::bootycall::place_beside_him().is_none());
        });
    }

    // ---- fork 12: with a controller

    use crate::gamepad::{BTN_A, BTN_B, BTN_DPAD_RIGHT, BTN_LB, BTN_RTHUMB, BTN_X, BTN_Y, PadState};

    /// A stranger or the companion in front, with a controller and everything on.
    fn pad_setup(companion: bool) {
        while crate::now_ms() < 2_000 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        setup();
        sim::plant_controls();
        sim::set_mission(Some(false));
        set_direct(true);
        sim::set_focus(Some(1));
        if companion {
            follow_him(1_000);
        }
        crate::sim_kbm(false);
    }
    /// One frame with these buttons down.
    fn pad_at(t: u64, was: u32, down: u32) {
        super::tick_at(t, Keys::of_pad(&PadState::sim(was, down), true));
    }

    #[test]
    fn a_controller_has_the_same_rows_and_no_box() {
        sim::isolated("focus::tests::a_controller_has_the_same_rows_and_no_box", || {
            pad_setup(false);
            let controls = |n: usize| {
                let want = [BTN_DPAD_RIGHT, BTN_RTHUMB, BTN_A].map(sim_prompts::control_of);
                assert_eq!(sim_prompts::focus().iter().map(|r| r.1).collect::<Vec<_>>(), want[..n]);
            };
            // Without the answers it is as before.
            set_direct(false);
            assert_eq!(look(), None);
            assert!(!active());
            set_direct(true);
            assert_eq!(look().as_deref(), Some("Smooth Flirt + Bold Invite Home"));
            controls(2);
            let t = LAST_MS.load(Ordering::Relaxed);
            // The game's own buttons for the one in focus, and getting in, are nothing here.
            for b in [BTN_X, BTN_B, BTN_Y, BTN_LB | BTN_DPAD_RIGHT] {
                pad_at(t + 300, 0, 0);
                pad_at(t + 310, 0, b);
                pad_at(t + 320, b, b);
                assert!(!crate::flirt::has_script_work() && !crate::native_ui::is_modal_open());
            }
            pad_at(t + 330, 0, 0);
            pad_at(t + 340, 0, BTN_RTHUMB);
            assert!(crate::flirt::has_script_work() && !crate::native_ui::is_modal_open());
        });
    }

    #[test]
    fn a_controller_chooses_for_the_companion() {
        sim::isolated("focus::tests::a_controller_chooses_for_the_companion", || {
            pad_setup(true);
            let her = sim::ped(1);
            for (button, choice) in [(BTN_DPAD_RIGHT, KitchenChoice::Nude), (BTN_RTHUMB, KitchenChoice::Bikini)] {
                // Down since before the row was there.
                let (rows, t) = again();
                assert_eq!(rows, THREE);
                for i in 0..20 {
                    pad_at(t + 300 + i, if i == 0 { 0 } else { button }, button);
                }
                assert!(answered().is_none() && !crate::native_ui::is_modal_open());
                pad_at(t + 400, button, 0);
                pad_at(t + 410, 0, button);
                assert_eq!(answered(), Some((choice, her)));
                assert!(!crate::native_ui::is_modal_open());
            }
            // With the place beside him.
            find(Some(place(FurnitureKind::Wall, 0, 0.8)));
            let (_, t) = again();
            assert_eq!(look(), Some(with_place("Wall")));
            pad_at(t + 700, 0, 0);
            pad_at(t + 710, 0, BTN_DPAD_RIGHT);
            assert_eq!(answered(), Some((KitchenChoice::Nude, her)));
            assert_eq!(there(), Some((FurnitureKind::Wall, 0)));
            find(None);

            // Send Home: only held, and standing still.
            let (_, t) = again();
            let follows = || {
                for i in 0..3 {
                    unsafe { crate::bootycall::pump_script_thread_locked(60_000 + i * 200) };
                }
                crate::bootycall::following_companion_name(her).is_some()
            };
            pad_at(t + 10, 0, 0);
            for i in 0..90 {
                pad_at(t + 20 + i * 10, BTN_A, BTN_A);
            }
            pad_at(t + 950, BTN_A, 0);
            pad_at(t + 960, 0, BTN_A);
            pad_at(t + 1_800, BTN_A, BTN_A);
            assert!(follows(), "never a whole second");
            pad_at(t + 1_970, BTN_A, BTN_A);
            assert!(!follows());
        });
    }

    /// What the game does with the three buttons is off only while their rows are drawn, or until they are up.
    #[test]
    fn a_controllers_buttons_do_nothing_else_while_their_row_is_there() {
        sim::isolated("focus::tests::a_controllers_buttons_do_nothing_else_while_their_row_is_there", || {
            pad_setup(true);
            let sorted = |mut v: Vec<u16>| {
                v.sort();
                v
            };
            let own = [BTN_DPAD_RIGHT, BTN_RTHUMB, BTN_A].map(sim_prompts::control_of);
            // The buttons cannot be read: what is known by name.
            let known = sorted(["INPUT_SELECT_QUICKSELECT_SIDEARMS_RIGHT", "INPUT_LOOK_BEHIND", "INPUT_SPECIAL_ABILITY_SECONDARY", "INPUT_SPRINT"].map(id_of).to_vec());
            let (_, t) = again();
            pad_at(t + 1, 0, 0);
            assert_eq!(sorted(off(0)), known);
            // They can: everything on the same three buttons, by whatever name, and nothing on the others.
            let (right, rs, a, x) = (0x3001u32, 0x3002, 0x3003, 0x3004);
            sim::plant_pad_controls(&[
                (own[0], &[0x1005, right]),
                (own[1], &[rs]),
                (own[2], &[a]),
                (id_of("INPUT_SPRINT"), &[a]),
                (id_of("INPUT_LOOK_BEHIND"), &[rs]),
                (0x120, &[rs, 0x2001]),
                (0x122, &[x]),
                (0x124, &[0x5000, right]),
                (0x126, &[x, a]),
                (0x128, &[]),
            ]);
            std::thread::sleep(std::time::Duration::from_millis(1_050));
            let mut all = known.clone();
            all.extend([0x120, 0x124, 0x126]);
            let (_, t) = again();
            pad_at(t + 1, 0, 0);
            let got = off(0);
            assert_eq!(sorted(got.clone()), sorted(all.clone()));
            assert!(own.iter().all(|o| !got.contains(o)), "a row keeps its own control");

            // A row that is not drawn leaves its button to the game.
            sim_prompts::hide_focus(HOME, 3);
            look();
            pad_at(LAST_MS.load(Ordering::Relaxed) + 1, 0, 0);
            let got = off(0);
            assert!(!got.contains(&id_of("INPUT_SPRINT")) && got.contains(&0x120) && got.contains(&0x124));
            sim_prompts::hide_focus(HOME, 0);

            // Let go of the focus: the game's at once, but for a button that was pressed for a row.
            for down in [0, BTN_RTHUMB] {
                let (_, t) = again();
                pad_at(t + 1, 0, 0);
                pad_at(t + 2, down, down);
                let _ = answered();
                sim::set_held(false);
                check();
                check();
                assert!(text().is_none());
                pad_at(t + 40, down, down);
                let got = off(0);
                assert_eq!(got.contains(&0x120), down != 0);
                assert!(!got.contains(&id_of("INPUT_SPRINT")) && !got.contains(&0x124));
                pad_at(t + 50, down, 0);
                assert!(off(0).is_empty());
                pad_at(t + 60, 0, down);
                assert!(off(0).is_empty(), "a new press is the game's");
                pad_at(t + 70, down, 0);
            }
            // Anything else in the way.
            let ways: [(&str, fn(bool)); 5] = [
                ("paused", |on| sim::set_paused(on)),
                ("scene", |on| crate::sim_scene(on)),
                ("keyboard", |on| crate::sim_kbm(on)),
                ("the prompts' switch", |on| set_enabled(!on)),
                ("the answers' switch", |on| set_direct(!on)),
            ];
            for (why, set) in ways {
                let (_, t) = again();
                pad_at(t + 1, 0, BTN_A);
                assert_ne!(held_back_pad_at(CHECK_AT.load(Ordering::Relaxed)), 0);
                set(true);
                assert_eq!(held_back_pad_at(CHECK_AT.load(Ordering::Relaxed)), 0, "{why}");
                set(false);
            }
            // Nobody looks any more.
            let (_, t) = again();
            pad_at(t + 1, 0, 0);
            assert!(!off(STALE_MS - 100).is_empty() && off(STALE_MS + 100).is_empty());
        });
    }

    #[test]
    fn a_change_of_device_takes_half_a_press_back() {
        sim::isolated("focus::tests::a_change_of_device_takes_half_a_press_back", || {
            let ini = std::env::temp_dir().join(format!("visf-device-{}.ini", std::process::id()));
            // SAFETY: this process runs this test alone, on this thread.
            unsafe { std::env::set_var("BBC_INTIMACY_KEYS_INI", &ini) };
            pad_setup(true);
            // Another button, so that the icon has to change.
            sim::set_held(true);
            let controls = || sim_prompts::focus().iter().map(|r| r.1).collect::<Vec<_>>();
            crate::sim_kbm(true);
            keybinds::pad_choice_set(keybinds::PadAction::FocusUse, 3);
            assert_eq!(keybinds::focus_pad_buttons(), [crate::gamepad::BTN_DPAD_LEFT, BTN_RTHUMB, BTN_A]);
            let (rows, mut t) = again();
            assert_eq!(rows, THREE);
            let keyboard = controls();
            for to_pad in [true, false, true, false] {
                // Shift or A for most of the second, and up for the other two.
                let frame = |t: u64, pad: bool, second: bool, home: bool| {
                    if pad {
                        let m = if second { BTN_RTHUMB } else { 0 } | if home { BTN_A } else { 0 };
                        pad_at(t, m, m);
                    } else {
                        super::tick_at(t, Keys { second_held: second, home_held: home, ..Keys::default() });
                    }
                };
                frame(t + 1, !to_pad, false, false);
                for i in 0..90 {
                    frame(t + 10 + i * 10, !to_pad, false, true);
                }
                crate::sim_kbm(!to_pad);
                // The button of the other device is down in its first frame, and the hold goes on.
                frame(t + 920, to_pad, true, true);
                frame(t + 1_100, to_pad, true, true);
                frame(t + 1_950, to_pad, true, true);
                assert!(answered().is_none() && !crate::native_ui::is_modal_open());
                assert!(crate::bootycall::following_companion_name(sim::ped(1)).is_some());
                assert_eq!(look().as_deref(), Some(THREE), "the same rows");
                if to_pad {
                    assert_eq!(controls()[0], sim_prompts::control_of(crate::gamepad::BTN_DPAD_LEFT));
                    assert_ne!(controls(), keyboard);
                } else {
                    assert_eq!(controls(), keyboard);
                }
                t = LAST_MS.load(Ordering::Relaxed);
            }
            // And with it up first, it counts.
            crate::sim_kbm(false);
            pad_at(t + 1, 0, 0);
            pad_at(t + 2, 0, 0);
            pad_at(t + 3, 0, BTN_RTHUMB);
            assert_eq!(answered(), Some((KitchenChoice::Bikini, sim::ped(1))));
            let _ = std::fs::remove_file(&ini);
        });
    }

    /// The aim trigger is held and the game says nothing: no option may be left without a way.
    #[test]
    fn a_focus_that_cannot_be_read_gives_the_prompts_back() {
        sim::isolated("focus::tests::a_focus_that_cannot_be_read_gives_the_prompts_back", || {
            pad_setup(true);
            sim::set_held(false);
            let mut t = 2_000;
            let mut others = || {
                t += 100;
                unsafe { crate::bootycall::pump_script_thread_locked(t) };
                !sim_prompts::others().is_empty()
            };
            let hold = |aim: bool, ms: u64| {
                let end = crate::now_ms() + ms;
                while crate::now_ms() < end {
                    note_aim(aim);
                    super::tick_at(crate::now_ms(), Keys::default());
                    pump_rows_locked(crate::now_ms());
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            };
            hold(false, 1_800);
            assert!(active() && !others(), "not aiming says nothing");
            hold(true, 1_000);
            hold(false, 40);
            hold(true, 1_000);
            assert!(active());
            sim::set_armed(true);
            hold(true, 1_000);
            assert!(active(), "with a weapon he aims");
            sim::set_armed(false);
            hold(true, 300);
            assert!(!active() && others(), "the usual prompts");
            // The keyboard is not concerned, and one reading brings the rows back.
            crate::sim_kbm(true);
            assert!(active());
            crate::sim_kbm(false);
            assert!(!active());
            sim::set_held(true);
            hold(true, 300);
            assert!(active());
            assert_eq!(text().as_deref(), Some(THREE));
            assert!(!others());
        });
    }

    #[test]
    fn a_paying_client_is_as_before_with_a_controller() {
        sim::isolated("focus::tests::a_paying_client_is_as_before_with_a_controller", || {
            pad_setup(true);
            crate::bootycall::sim_paying();
            find(Some(place(FurnitureKind::Couch, 0x7000, 0.8)));
            assert_eq!(look().as_deref(), Some(BOTH));
            unsafe { crate::bootycall::pump_script_thread_locked(2_000) };
            assert!(crate::bootycall::furniture_prompt_visible());
            let t = LAST_MS.load(Ordering::Relaxed);
            pad_at(t + 300, 0, 0);
            pad_at(t + 310, 0, BTN_RTHUMB);
            assert!(answered().is_none());
        });
    }
}
