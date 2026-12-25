//! Fork: inside a parked car with `intimacy.focus_direct`, the seat and then the way are chosen on the rows at the
//! bottom right, without a box.
//!
//! - First the seats, as before, but the key is held for `HOLD_MS`; the game fills the ring round it if its hold mode
//!   is the expected one. The time that counts is kept here, so it is the same without the ring.
//! - Then the two answers of the box for that seat, and "Back". One press. After `BACK_MS` without a key it goes back
//!   by itself.
//! - A key only counts if it was seen up, by the game's prompt and by the keyboard or the controller, with its row on
//!   screen: what chose the seat never answers the next step.
//! - A row that the game never draws has another way: the seats' own prompts for the first step, the box for the second.
//!
//! Without the switch, with a paying client or on foot nothing here is shown. It works with a controller as well.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::adult::{self, Person};
use crate::focus::{at_site, blocked, same_site};
use crate::furniture::FurnitureTarget;
use crate::furniture_catalog::FurnitureKind;
use crate::prompt;
use crate::rva::*;

/// How long the key of a seat is held.
pub const HOLD_MS: u64 = 3_000;
/// The second step goes back to the first after this long without a key.
const BACK_MS: u64 = 8_000;
const LOOK_MS: u64 = 50;
const IDLE_LOOK_MS: u64 = 200;
/// A row that was not drawn once in this time gets its other way.
const DRAW_MS: u64 = 1_200;
/// New rows take no key before this.
const SETTLE_MS: u64 = 150;
/// Looks in a row without the car standing still, or without her, before the rows go.
const MISSES: u8 = 2;
/// The rows: two seats, then nude, dressed and back.
const NUDE: usize = 2;
const OUTFIT: usize = 3;
const BACK: usize = 4;
/// Which of `Keys` each row is on.
const KEY: [usize; 5] = [0, 2, 0, 1, 2];

/// Down on the keyboard or the controller: X, Space or A, R or B.
pub type Keys = [bool; 3];

static ON: AtomicBool = AtomicBool::new(false);
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<State> = Mutex::new(State::NEW);

#[derive(Clone, Copy)]
struct Offer {
    person: Person,
    veh: usize,
    seats: [Option<FurnitureTarget>; 2],
    outfit: &'static str,
}

#[derive(Clone, Copy, Default)]
struct Seen {
    drawn: bool,
    hidden: u8,
    said: Option<u8>,
    lines: u8,
}

struct State {
    offer: Option<Offer>,
    /// The seat chosen, which is the second step.
    seat: Option<FurnitureTarget>,
    /// The rows of this step were asked for at this time; 0: not yet.
    since: u64,
    touched: u64,
    up: [bool; 5],
    held: Option<(usize, u64)>,
    seen: [Seen; 5],
    missed: u8,
    /// The car whose rows are not drawn: the usual prompts, until he is out of it.
    given_up: usize,
    said: &'static str,
}

impl State {
    const NEW: Self = Self {
        offer: None,
        seat: None,
        since: 0,
        touched: 0,
        up: [false; 5],
        held: None,
        seen: [Seen { drawn: false, hidden: 0, said: None, lines: 0 }; 5],
        missed: 0,
        given_up: 0,
        said: "",
    };
    /// To the seats, or to the answers for one.
    fn step(&mut self, seat: Option<FurnitureTarget>) {
        if self.held.is_some_and(|h| h.0 < 2) {
            prompt::car_row_let_go(self.held.map_or(0, |h| h.0));
        }
        self.seat = seat;
        self.since = 0;
        self.up = [false; 5];
        self.held = None;
        self.seen = [Seen::default(); 5];
        LAST_MS.store(0, Ordering::Relaxed);
    }
    fn wants(&self) -> [Option<String>; 5] {
        let Some(o) = &self.offer else { return [const { None }; 5] };
        let mut rows = [const { None }; 5];
        if let Some(seat) = &self.seat {
            rows[NUDE] = Some(at_site("Have Sex (Nude)", Some(seat)).to_owned());
            rows[OUTFIT] = Some(at_site(o.outfit, Some(seat)).to_owned());
            rows[BACK] = Some("Back".to_owned());
        } else {
            for (row, seat) in rows.iter_mut().zip(&o.seats) {
                *row = seat.map(|s| format!("Use {} (hold)", s.kind.prompt_noun()));
            }
        }
        rows
    }
}

/// While it is, the seats have no prompt of their own.
pub fn on() -> bool {
    ON.load(Ordering::Acquire)
}

#[inline]
pub fn has_work(now: u64) -> bool {
    let on = on();
    (on || crate::focus::direct_on())
        && now.saturating_sub(LAST_MS.load(Ordering::Relaxed)) >= if on { LOOK_MS } else { IDLE_LOOK_MS }
}

/// What may be offered now, or why nothing is. `Err("")`: the mod's state is in use, nothing changes.
fn look() -> Result<Offer, &'static str> {
    if !crate::focus::direct_on() {
        return Err("off");
    }
    if let Some(why) = blocked() {
        return Err(why);
    }
    let player = local_player_ped().filter(|&p| is_ped_live(p) && !is_ped_dead_or_dying(p)).ok_or("no player")?;
    let veh = ped_current_vehicle(player).ok_or("not in a car")?;
    if crate::bootycall::is_paying_client_active_fast() {
        return Err("a paying client");
    }
    let her = crate::bootycall::active_scene_partner_ped()
        .filter(|&p| !is_ped_dead_or_dying(p) && ped_current_vehicle(p) == Some(veh))
        .ok_or("nobody with him in the car")?;
    let with_him = crate::bootycall::try_following_companion_name(her).ok_or("")?.is_some() || crate::bootycall::nearby_partner_name(her).is_some();
    if !with_him {
        return Err("nobody with him in the car");
    }
    let outfit = crate::bootycall::try_outfit_row().ok_or("")?.ok_or("a paying client")?;
    let (a, b) = crate::bootycall::places_beside_him().ok_or("the car is not standing still, or has no room")?;
    let mut seats = [None; 2];
    for t in [Some(a), b].into_iter().flatten().filter(|t| t.entity == veh) {
        match t.kind {
            FurnitureKind::CarFront => seats[0] = Some(t),
            FurnitureKind::CarRear | FurnitureKind::TruckBed => seats[1] = Some(t),
            _ => {}
        }
    }
    if seats.iter().all(Option::is_none) {
        return Err("the car is not standing still, or has no room");
    }
    let person = adult::pin(her, "car rows").ok_or("she is not allowed")?;
    Ok(Offer { person, veh, seats, outfit })
}

/// The seat of `o` that is the same as `s`, as it is now.
fn seat_now(o: &Offer, s: &FurnitureTarget) -> Option<FurnitureTarget> {
    o.seats.iter().flatten().find(|n| same_site(s, n)).copied()
}

/// Shows or hides the rows. Must run under the natives lock.
pub fn pump_locked(now: u64) {
    LAST_MS.store(now, Ordering::Relaxed);
    let look = look();
    if matches!(look, Err("")) {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    let st = &mut *st;
    if st.given_up != 0 && local_player_ped().and_then(ped_current_vehicle) != Some(st.given_up) {
        st.given_up = 0;
    }
    match look {
        Ok(_) if st.given_up != 0 => st.offer = None,
        Ok(o) => {
            st.missed = 0;
            if st.offer.is_none_or(|b| b.person != o.person || b.veh != o.veh) {
                st.step(None);
            } else if let Some(s) = st.seat
                && seat_now(&o, &s).is_none()
            {
                tracing::info!("intimacy/car: the {} is not there any more: back to the seats", s.kind.prompt_noun());
                st.step(None);
            }
            st.offer = Some(o);
            st.said = "";
        }
        Err(why) => {
            st.missed = st.missed.saturating_add(1);
            // One look may miss the car. Everything else is sure.
            if st.offer.is_some() && st.missed < MISSES && why.starts_with("the car") {
                return;
            }
            if st.offer.take().is_some() {
                tracing::info!("intimacy/car: the rows go: {why}");
                st.step(None);
            } else if st.said != why {
                tracing::debug!("intimacy/car: nothing shown: {why}");
            }
            st.said = why;
        }
    }
    LAST_MS.store(now, Ordering::Relaxed);
    let wants = st.wants();
    let Some(rows) = prompt::set_car_rows([0, 1, 2, 3, 4].map(|i| wants[i].as_deref()), HOLD_MS as u32) else { return };
    let shown = st.offer.is_some();
    if shown && st.since == 0 {
        st.since = now.max(1);
        st.touched = now;
        tracing::info!("intimacy/car: asking for {:?}", wants.iter().flatten().collect::<Vec<_>>());
    } else if shown {
        for i in 0..5 {
            if let Some(text) = &wants[i] {
                watch(&mut st.seen[i], i, text, rows[i]);
            }
        }
    }
    ON.store(shown, Ordering::Release);
}

/// Writes down whether the game draws the row, and helps it once it is known that it does not.
fn watch(seen: &mut Seen, i: usize, text: &str, row: prompt::Row) {
    let drawn = row.on && row.why == 0;
    seen.drawn |= drawn;
    seen.hidden = if drawn { 0 } else { seen.hidden.saturating_add(1) };
    let why = if row.on { row.why } else { 0xFF };
    if seen.said != Some(why) && seen.lines < 6 {
        seen.said = Some(why);
        seen.lines += 1;
        if drawn {
            tracing::info!("intimacy/car: the game DRAWS '{text}' (control={:#x}, types={:#x})", row.control, row.types);
        } else {
            tracing::info!(
                "intimacy/car: the game does NOT draw '{text}': reason {why} ({}) (control={:#x}, types={:#x})",
                prompt::why_hidden(why),
                row.control,
                row.types
            );
        }
    }
    if let Some(done) = prompt::help_car_row(i, row, seen.hidden) {
        tracing::info!("intimacy/car: '{text}': {done}");
        seen.hidden = 0;
    }
}

pub fn tick_frame(keys: Keys) {
    tick_at(crate::now_ms(), keys);
}

fn tick_at(now: u64, keys: Keys) {
    if !on() {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    let st = &mut *st;
    let Some(offer) = st.offer else { return };
    if blocked().is_some() {
        // The script thread may be standing still, as in the pause menu.
        if st.seat.is_some() || st.held.is_some() || st.up != [false; 5] {
            st.step(None);
        }
        return;
    }
    if st.since == 0 {
        return;
    }
    let Some(rows) = prompt::car_rows_now() else { return };
    let age = now.saturating_sub(st.since);
    let was_up = st.up;
    let mut hit = [false; 5];
    for i in 0..5 {
        let (drawn, down) = rows[i];
        hit[i] = drawn && down && was_up[i];
        st.up[i] = drawn && (was_up[i] || (!down && !keys[KEY[i]] && age >= SETTLE_MS));
    }
    if keys.contains(&true) || rows.iter().any(|r| r.0 && r.1) {
        st.touched = now;
    }
    let mine = if st.seat.is_some() { NUDE..5 } else { 0..2 };
    let never = mine.clone().find(|&i| st.wants()[i].is_some() && !st.seen[i].drawn && !rows[i].0);
    if let Some(i) = never.filter(|_| age >= DRAW_MS) {
        let text = st.wants()[i].take().unwrap_or_default();
        if let Some(seat) = st.seat {
            tracing::warn!("intimacy/car: '{text}' is never drawn: the box instead, for the {}", seat.kind.prompt_noun());
            st.step(None);
            if let Some(ped) = offer.person.still("car box") {
                crate::bootycall::spend_time_at(ped, seat_now(&offer, &seat));
            }
        } else {
            tracing::warn!("intimacy/car: '{text}' is never drawn: the seats' usual prompts instead, until he gets out");
            st.step(None);
            st.given_up = offer.veh;
        }
        return;
    }
    let one = (hit.iter().filter(|&&h| h).count() == 1).then(|| hit.iter().position(|&h| h)).flatten();
    if let Some(seat) = st.seat {
        match one {
            Some(BACK) => {
                tracing::info!("intimacy/car: 'Back': the seats again");
                st.step(None);
            }
            Some(i) => take(st, offer, seat, i == NUDE),
            None => {
                // A press is over when both keys that went down together are up again.
                for i in 0..5 {
                    st.up[i] &= !hit[i];
                }
                if now.saturating_sub(st.touched) >= BACK_MS {
                    tracing::info!("intimacy/car: no key for {BACK_MS} ms: the seats again");
                    st.step(None);
                }
            }
        }
        return;
    }
    match (one, st.held) {
        (Some(i), Some((h, since))) if h == i => {
            if now.saturating_sub(since) >= HOLD_MS
                && let Some(seat) = offer.seats[i]
            {
                tracing::info!("intimacy/car: '{}' held for {} ms: the answers", seat.kind.prompt_noun(), now.saturating_sub(since));
                st.step(Some(seat));
            }
        }
        (Some(i), None) => st.held = Some((i, now)),
        (_, held) => {
            if let Some((i, since)) = held {
                tracing::info!("intimacy/car: let go after {} ms of {HOLD_MS}: nothing", now.saturating_sub(since));
                prompt::car_row_let_go(i);
                st.held = None;
            }
            // Both at once, or one after the other: up first.
            for i in 0..2 {
                st.up[i] &= !hit[i];
            }
        }
    }
}

/// An answer for `seat`: everything is looked at again, and it goes the way of the box.
fn take(st: &mut State, offer: Offer, seat: FurnitureTarget, nude: bool) {
    st.offer = None;
    st.step(None);
    let Some(ped) = offer.person.still("car press") else { return };
    let with_him = crate::bootycall::following_companion_name(ped).is_some() || crate::bootycall::nearby_partner_name(ped).is_some();
    let both_in = [Some(ped), local_player_ped()].into_iter().all(|p| p.and_then(ped_current_vehicle) == Some(offer.veh));
    let there = crate::bootycall::places_beside_him()
        .and_then(|(a, b)| [Some(a), b].into_iter().flatten().find(|n| same_site(&seat, n)));
    let Some(there) = there.filter(|_| with_him && both_in) else {
        tracing::info!("intimacy/car: nothing done: she, the car or the {} is not as it was", seat.kind.prompt_noun());
        return;
    };
    tracing::info!("intimacy/car: '{}' taken for the {} (ped={ped:#x})", if nude { "Nude" } else { offer.outfit }, seat.kind.prompt_noun());
    crate::bootycall::spend_time_as(offer.person, nude, Some(there));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamepad::{BTN_A, BTN_B, BTN_X};
    use crate::native_ui::{KitchenChoice, sim_modal};
    use crate::prompt::sim_prompts;
    use crate::sim;

    const X: Keys = [true, false, false];
    const SPACE: Keys = [false, true, false];
    const R: Keys = [false, false, true];
    const UP: Keys = [false; 3];
    const SEATS: &[&str] = &["Use Front Seat (hold)", "Use Backseat (hold)"];
    const FRONT: &[&str] = &["Have Sex (Nude) - Front Seat", "Have Sex (Her Outfit) - Front Seat", "Back"];
    const REAR: &[&str] = &["Have Sex (Nude) - Backseat", "Have Sex (Her Outfit) - Backseat", "Back"];

    fn seat(kind: FurnitureKind) -> FurnitureTarget {
        let at = crate::math::Vec3::new(if kind == FurnitureKind::CarFront { 0.4 } else { -0.8 }, 0.0, 5.0);
        FurnitureTarget {
            entity: sim::car(),
            key64: 0,
            kind,
            is_building: false,
            world_pos: at,
            anchor_pos: at,
            anchor_yaw: 0.0,
            surface_z: 4.0,
            floor_z: 4.0,
            dist_to_player: 0.0,
            exit_spots: None,
            car_constraint: None,
        }
    }
    fn parked(on: bool) {
        crate::furniture::sim_active(on.then(|| (seat(FurnitureKind::CarFront), Some(seat(FurnitureKind::CarRear)))));
    }
    /// Everything of the fork is on, as the user has it.
    fn setup() {
        sim_prompts::install();
        sim_prompts::install_hold_mode();
        crate::keybinds::sim_vodka_icons();
        sim::plant_calls();
        sim::set_mission(Some(false));
        for set in [crate::focus::set_enabled as fn(bool), crate::focus::set_direct, crate::after_scene::set_refill, crate::street_follow::set_enabled] {
            set(true);
        }
        sim::set_pos(1, 1.0);
        crate::bootycall::request_adopt_live_companion(sim::ped(1), "Valeria", false);
        for i in 0..3 {
            unsafe { crate::bootycall::pump_script_thread_locked(1_000 + i * 200) };
        }
        sim::set_seat(-1, Some(0));
        sim::set_seat(0, Some(1));
        parked(true);
        clock().store(10_000, Ordering::Relaxed);
        pass(100, UP);
    }
    fn clock() -> &'static AtomicU64 {
        static T: AtomicU64 = AtomicU64::new(0);
        &T
    }
    /// `ms` go by with `keys` down, frame by frame, as the game has it.
    fn pass(ms: u64, keys: Keys) {
        let end = clock().load(Ordering::Relaxed) + ms;
        while clock().load(Ordering::Relaxed) < end {
            let now = clock().fetch_add(10, Ordering::Relaxed) + 10;
            let down: Vec<u32> = [BTN_X, BTN_A, BTN_B].into_iter().zip(keys).filter(|k| k.1).map(|k| k.0).collect();
            sim_prompts::hold_buttons(&down);
            if crate::focus::has_work(now) {
                crate::focus::pump_locked(now);
            }
            unsafe { crate::bootycall::pump_script_thread_locked(now) };
            tick_at(now, keys);
        }
    }
    fn answered() -> Option<(KitchenChoice, Option<FurnitureKind>)> {
        let (c, mission) = crate::native_ui::take_choice()?;
        assert!(!mission);
        assert_eq!(crate::native_ui::take_partner(), Some(sim::ped(1)));
        Some((c, crate::furniture::take_pending_scene().map(|p| p.kind)))
    }
    fn quiet() {
        assert!(answered().is_none() && !crate::native_ui::is_modal_open());
    }
    /// Lets go and holds the key of a seat to the end.
    fn choose(keys: Keys) {
        // A box or the phone has the car looked for again.
        parked(true);
        pass(300, UP);
        assert_eq!(sim_prompts::car(), SEATS);
        pass(HOLD_MS + 100, keys);
    }

    #[test]
    fn a_seat_and_then_the_way() {
        sim::isolated("car_rows::tests::a_seat_and_then_the_way", || {
            setup();
            assert_eq!(sim_prompts::car(), SEATS);
            assert!(sim_prompts::others().is_empty() && !crate::bootycall::furniture_prompt_visible(), "{:?}", sim_prompts::others());
            assert_eq!(sim_prompts::car_controls(), [BTN_X, BTN_B].map(sim_prompts::control_of));
            for (key, rows, place) in [(X, FRONT, FurnitureKind::CarFront), (R, REAR, FurnitureKind::CarRear)] {
                for (answer, choice) in [(X, KitchenChoice::Nude), (SPACE, KitchenChoice::Bikini)] {
                    choose(key);
                    assert_eq!(sim_prompts::car(), rows);
                    assert_eq!(sim_prompts::car_controls(), [BTN_X, BTN_A, BTN_B].map(sim_prompts::control_of));
                    // Still down from before: neither "Nude" nor "Back".
                    pass(1_000, key);
                    assert_eq!(sim_prompts::car(), rows);
                    quiet();
                    pass(300, UP);
                    pass(50, answer);
                    assert_eq!(answered(), Some((choice, Some(place))));
                    pass(1_000, answer);
                    quiet();
                }
            }
        });
    }

    #[test]
    fn a_seat_has_to_be_held_to_the_end() {
        sim::isolated("car_rows::tests::a_seat_has_to_be_held_to_the_end", || {
            setup();
            pass(300, UP);
            for _ in 0..4 {
                pass(HOLD_MS - 200, X);
                pass(30, UP);
            }
            assert_eq!(sim_prompts::car(), SEATS, "never added up");
            // Down since before the rows were there.
            parked(false);
            pass(300, X);
            assert!(sim_prompts::car().is_empty());
            parked(true);
            pass(HOLD_MS + 1_000, X);
            assert_eq!(sim_prompts::car(), SEATS);
            // Both, and one while the other is down.
            pass(300, UP);
            pass(HOLD_MS + 500, [true, false, true]);
            pass(300, UP);
            pass(2_000, X);
            pass(100, [true, false, true]);
            pass(HOLD_MS + 500, X);
            assert_eq!(sim_prompts::car(), SEATS);
            choose(R);
            assert_eq!(sim_prompts::car(), REAR);
            quiet();
        });
    }

    #[test]
    fn the_ring_is_the_games_and_empty_after_letting_go() {
        sim::isolated("car_rows::tests::the_ring_is_the_games_and_empty_after_letting_go", || {
            setup();
            pass(300, UP);
            assert!(sim_prompts::ring(0, None).is_some() && sim_prompts::ring(1, None).is_some());
            pass(1_000, X);
            sim_prompts::ring(0, Some((4, 0.3)));
            pass(20, UP);
            assert_eq!(sim_prompts::ring(0, None), Some((0, 0.0)));
            pass(300, UP);
            pass(HOLD_MS + 50, X);
            assert_eq!(sim_prompts::car(), FRONT);
        });
    }

    /// The game's hold mode is another one: the same time, without the ring.
    #[test]
    fn without_the_ring_it_is_the_same() {
        sim::isolated("car_rows::tests::without_the_ring_it_is_the_same", || {
            setup();
            assert!(sim_prompts::ring(0, None).is_some());
            let at = crate::rva::sim_calls().into_iter().find(|c| c.1 == RVA_PROMPT_HOLD_MODE).unwrap().0;
            unsafe { sim::put(base() + at, 0u8) };
            sim_prompts::forget_car();
            pass(300, UP);
            assert_eq!(sim_prompts::ring(0, None), None);
            pass(HOLD_MS - 200, X);
            assert_eq!(sim_prompts::car(), SEATS);
            pass(300, X);
            assert_eq!(sim_prompts::car(), FRONT);
        });
    }

    #[test]
    fn back_by_the_key_or_by_itself() {
        sim::isolated("car_rows::tests::back_by_the_key_or_by_itself", || {
            setup();
            choose(R);
            pass(300, UP);
            pass(50, R);
            pass(50, R);
            assert_eq!(sim_prompts::car(), SEATS);
            // Still down: it does not choose the rear again.
            pass(HOLD_MS + 1_000, R);
            assert_eq!(sim_prompts::car(), SEATS);
            choose(X);
            assert_eq!(sim_prompts::car(), FRONT);
            pass(BACK_MS - 500, UP);
            assert_eq!(sim_prompts::car(), FRONT);
            // Any key starts the time again.
            pass(50, [true, true, false]);
            pass(BACK_MS - 500, UP);
            assert_eq!(sim_prompts::car(), FRONT, "two at once is no answer");
            pass(1_000, UP);
            assert_eq!(sim_prompts::car(), SEATS);
            quiet();
        });
    }

    #[test]
    fn closed_when_something_changes() {
        sim::isolated("car_rows::tests::closed_when_something_changes", || {
            setup();
            type Set = fn(bool);
            let cases: [(&str, Set); 8] = [
                ("drives off", |on| parked(!on)),
                ("pause", sim::set_paused),
                ("phone", sim::set_phone),
                ("mission", |on| sim::set_mission(Some(on))),
                ("scene", |on| crate::sim_scene(on)),
                ("he gets out", |on| sim::set_in_car(0, !on)),
                ("she gets out", |on| sim::set_in_car(1, !on)),
                ("not allowed", |on| sim::set_data(1, if on { sim::Data::ChildClass } else { sim::Data::Adult })),
            ];
            for (why, set) in cases {
                choose(X);
                pass(300, UP);
                assert_eq!(sim_prompts::car(), FRONT, "{why}");
                set(true);
                // In the very same frame the key does nothing.
                sim_prompts::hold_buttons(&[BTN_X]);
                tick_at(clock().load(Ordering::Relaxed) + 1, X);
                quiet();
                pass(300, UP);
                assert!(sim_prompts::car().is_empty(), "{why}: {:?}", sim_prompts::car());
                pass(100, X);
                quiet();
                set(false);
                parked(true);
                sim::take_calls();
                pass(400, UP);
                // Turned away once, she is no longer with him.
                if why != "not allowed" {
                    assert_eq!(sim_prompts::car(), SEATS, "{why}: from the beginning");
                }
            }
        });
    }

    #[test]
    fn a_row_that_is_never_drawn_has_another_way() {
        sim::isolated("car_rows::tests::a_row_that_is_never_drawn_has_another_way", || {
            setup();
            for i in NUDE..5 {
                choose(R);
                sim_prompts::hide_car(i, 34);
                // The row was drawn for a moment here: as if it never had been.
                STATE.lock().unwrap().seen[i] = Seen::default();
                pass(DRAW_MS - 200, UP);
                assert!(!crate::native_ui::is_modal_open(), "{i}");
                pass(300, UP);
                assert!(sim_modal::kind_is_partner() && crate::native_ui::is_modal_open(), "{i}");
                assert_eq!(crate::furniture::take_pending_scene().map(|p| p.kind), Some(FurnitureKind::CarRear));
                crate::native_ui::dismiss_kitchen_choice_modal();
                let _ = crate::native_ui::take_partner();
                sim_prompts::hide_car(i, 0);
            }
            // Drawn before and not now, as with the radio wheel open: no box, and its key does nothing.
            choose(X);
            pass(300, UP);
            sim_prompts::hide_car(NUDE, 34);
            pass(3_000, UP);
            pass(100, X);
            quiet();
            sim_prompts::hide_car(NUDE, 0);
            // A seat: its usual prompts, until he has been out.
            pass(BACK_MS + 100, UP);
            assert_eq!(sim_prompts::car(), SEATS);
            sim_prompts::hide_car(1, 34);
            STATE.lock().unwrap().step(None);
            STATE.lock().unwrap().since = 0;
            pass(DRAW_MS + 300, UP);
            assert!(sim_prompts::car().is_empty() && !on());
            assert_eq!(sim_prompts::others(), ["Use Front Seat with Valeria", "Use Backseat with Valeria"]);
            assert!(crate::bootycall::furniture_prompt_visible());
            sim_prompts::hide_car(1, 0);
            sim::set_in_car(0, false);
            pass(300, UP);
            sim::set_in_car(0, true);
            parked(true);
            pass(500, UP);
            assert_eq!(sim_prompts::car(), SEATS);
        });
    }

    #[test]
    fn one_seat_only() {
        sim::isolated("car_rows::tests::one_seat_only", || {
            setup();
            crate::furniture::sim_active(Some((seat(FurnitureKind::CarFront), None)));
            pass(300, UP);
            assert_eq!(sim_prompts::car(), SEATS[..1]);
            pass(HOLD_MS + 500, R);
            assert_eq!(sim_prompts::car(), SEATS[..1]);
            pass(300, UP);
            pass(HOLD_MS + 50, X);
            assert_eq!(sim_prompts::car(), FRONT);
        });
    }

    #[test]
    fn with_a_controller_too() {
        sim::isolated("car_rows::tests::with_a_controller_too", || {
            setup();
            crate::sim_kbm(false);
            choose(R);
            assert_eq!(sim_prompts::car(), REAR);
            pass(300, UP);
            pass(50, SPACE);
            assert_eq!(answered(), Some((KitchenChoice::Bikini, Some(FurnitureKind::CarRear))));
        });
    }

    /// X, A and B of a controller, through both steps, with the ring and with the first press of each let go.
    #[test]
    fn every_button_of_a_controller() {
        sim::isolated("car_rows::tests::every_button_of_a_controller", || {
            setup();
            crate::sim_kbm(false);
            for (seat, rows, place) in [(X, FRONT, FurnitureKind::CarFront), (R, REAR, FurnitureKind::CarRear)] {
                for (answer, choice) in [(X, KitchenChoice::Nude), (SPACE, KitchenChoice::Bikini)] {
                    choose(seat);
                    assert_eq!(sim_prompts::car(), rows);
                    assert_eq!(sim_prompts::car_controls(), [BTN_X, BTN_A, BTN_B].map(sim_prompts::control_of));
                    // Back with B, and in again.
                    pass(300, UP);
                    pass(50, R);
                    assert_eq!(sim_prompts::car(), SEATS);
                    pass(300, UP);
                    pass(HOLD_MS - 300, seat);
                    pass(100, UP);
                    assert_eq!(sim_prompts::car(), SEATS, "let go too soon");
                    choose(seat);
                    pass(300, UP);
                    pass(50, answer);
                    assert_eq!(answered(), Some((choice, Some(place))));
                }
            }
        });
    }

    #[test]
    fn a_paying_client_and_the_switch_off_are_as_before() {
        sim::isolated("car_rows::tests::a_paying_client_and_the_switch_off_are_as_before", || {
            setup();
            let usual = || {
                pass(400, UP);
                assert!(sim_prompts::car().is_empty() && !on());
                assert_eq!(sim_prompts::others(), ["Use Front Seat with Valeria", "Use Backseat with Valeria"]);
                assert!(crate::bootycall::furniture_prompt_visible());
            };
            for set in [crate::focus::set_direct as fn(bool), crate::focus::set_enabled] {
                set(false);
                usual();
                set(true);
                pass(400, UP);
                assert_eq!(sim_prompts::car(), SEATS);
            }
            crate::bootycall::sim_paying();
            usual();
        });
    }
}
