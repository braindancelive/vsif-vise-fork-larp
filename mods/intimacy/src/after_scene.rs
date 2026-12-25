//! Fork: what happens once, when a scene is over and everyone is dressed and let go.
//!
//! - Seats: with `intimacy.focus_direct`, whoever sat in the car when a scene inside it began sits there again. Without
//!   that, or if it cannot be done, they stand beside the car as always, and the log says why.
//! - `intimacy.scene_refill`: health and the special ability's meter of the player are filled. Off by default.
//!
//! `undress.rs` keeps the clothes, the lock and their order as they were. For a scene that starts from the seats it is
//! only given no place to put them, so they stay where they are in the car for the rest of that update; this module
//! then seats them in the same one, before the companion follows again.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::math::Vec3;
use crate::rva::*;

/// A scene shorter than this fills nothing.
pub const REFILL_MIN_MS: u64 = 10_000;
/// The game has this long to show them in their seats.
const SEATED_MS: u64 = 1_000;
/// The car's own up, along the world's.
const UPRIGHT_MIN: f32 = 0.5;

type Spot = (Vec3, f32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sat {
    ped: usize,
    handle: u32,
    seat: i32,
    /// Where they go if not back to the seat.
    out: Spot,
}

#[derive(Clone, Copy, Debug)]
struct Seats {
    veh: usize,
    handle: u32,
    sat: [Sat; 2],
}

#[derive(Clone, Copy)]
enum Back {
    No,
    /// Sat there when the scene began.
    During(Seats),
    Waiting(Seats),
    /// The game was asked: until it shows them seated.
    Asked(Seats, u64),
}

struct State {
    began: u64,
    actors: [usize; 2],
    back: Back,
    refill: bool,
}

static REFILL: AtomicBool = AtomicBool::new(false);
static WORK: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State { began: 0, actors: [0; 2], back: Back::No, refill: false });

pub fn refill_enabled() -> bool {
    REFILL.load(Ordering::Relaxed)
}
pub fn set_refill(on: bool) {
    REFILL.store(on, Ordering::Relaxed);
}

fn handle_of(ent: usize) -> u32 {
    unsafe { rd::<u32>(ent + ENT_HANDLE_OFF) }.unwrap_or(0)
}

fn seat_of(ped: usize, veh: usize) -> Option<i32> {
    let last = vehicle_num_seats(veh).unwrap_or(0).min(16) as i32 - 1;
    (-1..last).find(|&s| get_ped_in_vehicle_seat(veh, s) == Some(ped))
}

/// The seats both have now, if the scene is one inside the car they are in.
fn seats_now(player: usize, other: usize, kind: Option<&str>, exits: Option<(Spot, Spot)>, veh: Option<usize>) -> Option<Seats> {
    let (veh, exits) = veh.zip(exits).filter(|_| matches!(kind, Some("car_front" | "car_rear")))?;
    if !crate::focus::direct_on() || crate::bootycall::is_paying_client_active_fast() {
        return None;
    }
    let with_him = crate::bootycall::following_companion_name(other).is_some() || crate::bootycall::nearby_partner_name(other).is_some();
    if !with_him || ped_current_vehicle(player) != Some(veh) || ped_current_vehicle(other) != Some(veh) {
        return None;
    }
    let (Some(a), Some(b)) = (seat_of(player, veh), seat_of(other, veh)) else {
        tracing::warn!("intimacy/seats: their seats could not be read: they will stand beside the car afterwards");
        return None;
    };
    let sat = |ped, seat, out| Sat { ped, handle: handle_of(ped), seat, out };
    Some(Seats { veh, handle: handle_of(veh), sat: [sat(player, a, exits.0), sat(other, b, exits.1)] })
}

/// A scene is about to lock both. True: they go back to their seats, so they are not to be put anywhere else.
/// `exits` is `(the player's, the other one's)`.
pub fn on_started(player: usize, other: usize, kind: Option<&str>, exits: Option<(Spot, Spot)>, veh: Option<usize>) -> bool {
    let seats = seats_now(player, other, kind, exits, veh);
    let Ok(mut st) = STATE.lock() else { return false };
    if let Some(s) = seats {
        tracing::info!("intimacy/seats: scene from the car {:#x}: player on seat {}, companion on seat {}", s.veh, s.sat[0].seat, s.sat[1].seat);
    }
    *st = State { began: crate::now_ms(), actors: [player, other], back: seats.map_or(Back::No, Back::During), refill: false };
    WORK.store(false, Ordering::Release);
    seats.is_some()
}

/// The scene is over: clothes and lock are already queued.
pub fn on_stopped() {
    let now = crate::now_ms();
    let Ok(mut st) = STATE.lock() else { return };
    if let Back::During(s) = st.back {
        st.back = Back::Waiting(s);
    }
    let lasted = now.saturating_sub(st.began);
    if refill_enabled() && st.began != 0 {
        if lasted >= REFILL_MIN_MS {
            st.refill = true;
        } else {
            tracing::info!("intimacy/refill: nothing filled: the scene lasted {lasted} ms of {REFILL_MIN_MS}");
        }
    }
    st.began = 0;
    WORK.store(!matches!(st.back, Back::No) || st.refill, Ordering::Release);
}

#[inline]
pub fn has_work() -> bool {
    WORK.load(Ordering::Acquire)
}

/// Why they cannot sit there again.
unsafe fn no_seat(s: &Seats) -> Option<&'static str> {
    if !is_vehicle_live(s.veh) || handle_of(s.veh) != s.handle {
        return Some("the car is gone");
    }
    if s.sat.iter().any(|p| !is_ped_live(p.ped) || handle_of(p.ped) != p.handle) {
        return Some("one of them is gone");
    }
    if s.sat.iter().any(|p| is_ped_dead_or_dying(p.ped)) {
        return Some("one of them is dead");
    }
    if entity_basis_and_pos(s.veh).is_none_or(|(_, _, up, _)| up.z < UPRIGHT_MIN) {
        return Some("the car is not on its wheels");
    }
    match unsafe { vehicle_on_fire_locked(s.veh) } {
        Some(false) => {}
        Some(true) => return Some("the car is on fire"),
        None => return Some("it cannot be asked whether the car is on fire"),
    }
    let ours = s.sat.map(|p| p.ped);
    if s.sat.iter().any(|p| get_ped_in_vehicle_seat(s.veh, p.seat).is_some_and(|who| !ours.contains(&who))) {
        return Some("a seat is taken");
    }
    None
}

unsafe fn put_out(s: &Seats, why: &str) {
    tracing::warn!("intimacy/seats: NOT back in the seats: {why}. They stand beside the car, as always");
    for p in s.sat.iter().filter(|p| is_ped_live(p.ped) && handle_of(p.ped) == p.handle) {
        unsafe { set_entity_coords_locked(p.ped, p.out.0, p.out.1) };
    }
}

unsafe fn seat_again(back: Back, now: u64) -> Back {
    match back {
        Back::Waiting(s) => unsafe {
            if let Some(why) = no_seat(&s) {
                put_out(&s, why);
                return Back::No;
            }
            for p in &s.sat {
                if !set_ped_into_vehicle_locked(p.ped, s.veh, p.seat) {
                    put_out(&s, "the game's function could not be used");
                    return Back::No;
                }
            }
            Back::Asked(s, now)
        },
        Back::Asked(s, since) => {
            let seated = s.sat.map(|p| ped_current_vehicle(p.ped) == Some(s.veh));
            if seated == [true; 2] {
                tracing::info!(
                    "intimacy/seats: both sit in the car again after {} ms (seats {} and {})",
                    now.saturating_sub(since),
                    s.sat[0].seat,
                    s.sat[1].seat
                );
                Back::No
            } else if now.saturating_sub(since) < SEATED_MS {
                back
            } else {
                unsafe { put_out(&s, &format!("the game does not show them seated (player={}, companion={})", seated[0], seated[1])) };
                Back::No
            }
        }
        _ => Back::No,
    }
}

/// Fills both bars once, or says why not.
unsafe fn refill(actors: [usize; 2]) {
    let no = |why: &str| tracing::info!("intimacy/refill: nothing filled: {why}");
    let Some(player) = local_player_ped().filter(|&p| is_ped_live(p)) else { return no("no player") };
    if !actors.contains(&player) {
        return no("the player is somebody else now");
    }
    if is_ped_dead_or_dying(player) {
        return no("the player is dead");
    }
    match mission_flag() {
        Some(false) => {}
        Some(true) => return no("a mission is on"),
        None => return no("it cannot be told whether a mission is on"),
    }
    match unsafe { ped_incapacitated_locked(player) } {
        Some(false) => {}
        Some(true) => return no("the player is knocked out"),
        None => return no("it cannot be asked whether the player is knocked out"),
    }
    match unsafe { fill_health_locked(player) } {
        Some((before, after, max)) => tracing::info!("intimacy/refill: health {before} -> {after} (maximum {max})"),
        None => tracing::warn!("intimacy/refill: HEALTH not filled: the game's functions are not the expected ones"),
    }
    match unsafe { fill_ability_locked(player) } {
        Some([None, None]) => tracing::warn!("intimacy/refill: FOCUS METER not filled: the player has no special ability"),
        Some(slots) => {
            for (i, (before, after)) in slots.iter().enumerate().filter_map(|(i, s)| s.map(|s| (i, s))) {
                tracing::info!("intimacy/refill: special ability {i} (the focus meter): {before:.2} -> {after:.2}");
            }
        }
        None => tracing::warn!("intimacy/refill: FOCUS METER not filled: the game's functions are not the expected ones"),
    }
}

/// Must run under the natives lock, before the companion's own pump.
pub fn pump_locked(now: u64) {
    // They are still dressed and locked.
    let held = crate::undress::has_pending_entity_cmds();
    let Ok(mut st) = STATE.try_lock() else { return };
    if held || matches!(st.back, Back::During(_)) {
        return;
    }
    st.back = unsafe { seat_again(st.back, now) };
    if matches!(st.back, Back::No) && std::mem::take(&mut st.refill) && refill_enabled() && crate::is_enabled() {
        unsafe { refill(st.actors) };
    }
    WORK.store(!matches!(st.back, Back::No) || st.refill, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{self, Call};

    const EXITS: Option<(Spot, Spot)> = Some(((Vec3::new(-2.0, 0.0, 5.0), 0.0), (Vec3::new(2.0, 0.0, 5.0), 0.0)));

    fn setup() {
        crate::prompt::sim_prompts::install();
        crate::focus::set_enabled(true);
        crate::focus::set_direct(true);
        sim::plant_calls();
        sim::set_mission(Some(false));
        sim::set_pos(1, 1.5);
        crate::bootycall::request_adopt_live_companion(sim::ped(1), "Valeria", false);
        for i in 0..3 {
            unsafe { crate::bootycall::pump_script_thread_locked(1_000 + i * 200) };
        }
        assert!(crate::bootycall::following_companion_name(sim::ped(1)).is_some());
        sim::take_calls();
    }
    fn sit(his: i32, hers: i32) {
        sim::off_the_seats();
        sim::set_seat(his, Some(0));
        sim::set_seat(hers, Some(1));
    }
    /// A scene from the car, as `start_scene` and `stop_scene` have it, up to where everything is queued.
    fn scene(kind: &str) -> bool {
        let (a, b) = (sim::ped(0), sim::ped(1));
        let kept = on_started(a, b, Some(kind), EXITS, Some(sim::car()));
        let put = |spot| if kept { None } else { Some(spot) };
        let e = EXITS.unwrap();
        let at = Vec3::new(0.0, 0.0, 5.0);
        crate::undress::request_lock_actors(a, at, 0.0, b, at, 0.0, put(e.0), put(e.1), true);
        crate::undress::pump_under_natives_lock();
        sim::off_the_seats();
        sim::take_calls();
        kept
    }
    fn over() {
        crate::undress::request_unlock_all();
        on_stopped();
    }
    fn seat_calls() -> Vec<Call> {
        sim::take_calls().into_iter().filter(|c| matches!(c, Call::Seat(..) | Call::Move(_))).collect()
    }
    /// The next update of the game.
    fn update(now: u64) -> Vec<Call> {
        crate::undress::pump_under_natives_lock();
        pump_locked(now);
        seat_calls()
    }

    #[test]
    fn both_sit_where_they_sat() {
        sim::isolated("after_scene::tests::both_sit_where_they_sat", || {
            setup();
            for (kind, his, hers) in [("car_front", -1, 0), ("car_rear", -1, 0), ("car_rear", 1, 2), ("car_front", 0, -1)] {
                sit(his, hers);
                assert!(scene(kind));
                pump_locked(5_000);
                assert!(!has_work() && seat_calls().is_empty(), "not while it goes on");
                over();
                // The lock is not undone yet, as while they are being dressed.
                pump_locked(6_000);
                assert!(has_work() && seat_calls().is_empty(), "first the clothes and the lock");
                assert_eq!(update(6_100), [Call::Seat(0, his), Call::Seat(1, hers)], "and never beside the car");
                pump_locked(6_110);
                assert!(!has_work());
                assert_eq!((ped_current_vehicle(sim::ped(0)), ped_current_vehicle(sim::ped(1))), (Some(sim::car()), Some(sim::car())));
                assert!(update(9_000).is_empty(), "once");
            }
        });
    }

    #[test]
    fn beside_the_car_when_it_cannot_be() {
        sim::isolated("after_scene::tests::beside_the_car_when_it_cannot_be", || {
            setup();
            let out = [Call::Move(0), Call::Move(1)];
            type Do = fn();
            let cases: [(&str, Do, Do); 7] = [
                ("taken", || { sim::set_present(2, true); sim::set_seat(0, Some(2)) }, sim::off_the_seats),
                ("gone", || sim::set_car_there(false), || sim::set_car_there(true)),
                ("overturned", || sim::set_car_up(-1.0), || sim::set_car_up(1.0)),
                ("burning", || sim::set_on_fire(true), || sim::set_on_fire(false)),
                ("dead", || sim::set_dead(1, true), || sim::set_dead(1, false)),
                ("not to be asked", || unsafe { sim::put(base() + 0x04BF_6C7E, 0u8) }, sim::plant_calls),
                ("knocked over", || sim::set_car_up(0.2), || sim::set_car_up(1.0)),
            ];
            for (why, spoil, mend) in cases {
                sit(-1, 0);
                assert!(scene("car_front"));
                spoil();
                over();
                assert_eq!(update(6_000), out, "{why}");
                assert!(!has_work(), "{why}");
                mend();
            }
            // She is gone: he stands beside the car.
            sit(-1, 0);
            assert!(scene("car_front"));
            sim::set_present(1, false);
            over();
            assert_eq!(update(6_000), [Call::Move(0)]);
            sim::set_present(1, true);
            // The game does nothing.
            sit(-1, 0);
            assert!(scene("car_front"));
            sim::set_seating(false);
            over();
            assert_eq!(update(7_000), [Call::Seat(0, -1), Call::Seat(1, 0)]);
            assert!(update(7_500).is_empty() && has_work(), "it has some time");
            assert_eq!(update(8_000), out);
            assert!(!has_work());
        });
    }

    #[test]
    fn as_always_for_everything_else() {
        sim::isolated("after_scene::tests::as_always_for_everything_else", || {
            setup();
            let usual = |kind: &str, why: &str| {
                assert!(!scene(kind), "{why}");
                over();
                assert_eq!(update(6_000), [Call::Move(0), Call::Move(1)], "{why}");
                assert!(!has_work(), "{why}");
            };
            for kind in ["table", "wall", "bed"] {
                sit(-1, 0);
                usual(kind, kind);
            }
            sim::off_the_seats();
            usual("car_front", "on foot");
            for i in 0..2 {
                sit(-1, 0);
                let set = [crate::focus::set_direct as fn(bool), crate::focus::set_enabled][i];
                set(false);
                usual("car_front", "switch off");
                set(true);
            }
            sit(-1, 0);
            crate::bootycall::sim_paying();
            usual("car_rear", "a paying client");
        });
    }

    fn fill(ms_ago: u64) -> Vec<Call> {
        on_started(sim::ped(0), sim::ped(1), None, None, None);
        STATE.lock().unwrap().began = crate::now_ms().saturating_sub(ms_ago).max(1);
        on_stopped();
        for t in 0..3 {
            pump_locked(6_000 + t);
        }
        sim::take_calls().into_iter().filter(|c| matches!(c, Call::Health(..) | Call::Meter(..))).collect()
    }

    #[test]
    fn both_bars_are_filled_once() {
        sim::isolated("after_scene::tests::both_bars_are_filled_once", || {
            setup();
            while crate::now_ms() < REFILL_MIN_MS + 100 {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            assert!(!refill_enabled() && fill(REFILL_MIN_MS + 50).is_empty() && !has_work(), "off");
            set_refill(true);
            let all = [Call::Health(0, 100), Call::Meter(0, 0), Call::Meter(0, 1)];
            assert_eq!(fill(REFILL_MIN_MS), all, "only his, once");
            assert_eq!(sim::bars(), (100, [100; 2]));
            on_stopped();
            pump_locked(9_000);
            assert!(sim::take_calls().is_empty(), "the end of a scene counts once");
            // Already full, and one meter only.
            sim::set_bars(100, 100, 1);
            assert_eq!(fill(REFILL_MIN_MS), [Call::Meter(0, 0)]);
            sim::set_bars(40, 20, 2);
            assert!(fill(REFILL_MIN_MS - 1_000).is_empty(), "too short");
            type Set = fn(bool);
            let cases: [(&str, Set); 5] = [
                ("knocked out", sim::set_knocked_out),
                ("dead", |on| sim::set_dead(0, on)),
                ("mission", |on| sim::set_mission(Some(on))),
                ("mission not known", |on| sim::set_mission(if on { None } else { Some(false) })),
                ("turned off", |on| set_refill(!on)),
            ];
            for (why, set) in cases {
                set(true);
                assert!(fill(REFILL_MIN_MS).is_empty(), "{why}");
                set(false);
            }
            assert_eq!(sim::bars(), (40, [20; 2]));
            // One of the two functions is another one: the other bar is filled.
            for (at, want) in [(0x03C1_3C34usize, &all[1..]), (0x0450_8378, &all[..1])] {
                unsafe { sim::put(base() + at, 0u8) };
                assert_eq!(fill(REFILL_MIN_MS), want);
                sim::plant_calls();
                sim::set_bars(40, 20, 2);
            }
            assert_eq!(fill(REFILL_MIN_MS), all);
        });
    }
}
