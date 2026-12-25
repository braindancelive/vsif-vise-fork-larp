//! Fork: walks a woman met on the street after Jason and in and out of his car with direct tasks,
//! instead of leaving it to the game's player group. Off unless `intimacy.street_follow` is on.
//!
//! The idea (navigation and vehicle tasks for street NPCs only) and the vehicle entry values are from
//! QQxiaoming/VISF-port-vise (GPL-3.0), `docs/port-fixes.md` and `interaction/bootycall.rs`; the rules
//! below are written for this fork. Companions booked by phone keep the player group: the same port saw the
//! game crash 42 ms after a street NPC was put in it.
//!
//! Beside Jason she needs a task that lasts, or her own street walk takes her away again. First she is told
//! to turn to him without a time limit: if the game keeps that, she stands with its own relaxed posture and
//! now and then makes a gesture. The turn ends as soon as she faces him (seen in the game on 22 December), so she
//! is then told to stand still, which leaves her the game's own posture, with the same gesture now and then. If
//! that is not the function it should be, or does not last, she plays a looping idle, eased in. Which one it is
//! goes to the log.
//!
//! Beside a car or with Jason up against her the game pushes her aside. That is no walk, so she is left alone; and a
//! turn that got her nowhere, because something is in the way, is not given again until he or she has moved.
//!
//! While he walks she keeps walking: a stop, a turn and a start for every few metres looked as if she went
//! back. The spot she walks to is a little ahead of him, and she only stops once he has.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::math::{Vec3, joaat32};
use crate::rva::{
    DEFAULT_NAVMESH_FINAL_HEADING, TASK_ID_CONTROL_MOVEMENT, TASK_ID_ENTER_VEHICLE, entity_world_pos,
    get_ped_in_vehicle_seat,
    TASK_ID_SCRIPTED_ANIM, TASK_ID_STAND_STILL, TASK_ID_TURN_TO_FACE_ENTITY, clear_ped_tasks_primary_locked, clear_ped_tasks_real_locked, entity_yaw,
    has_anim_dict_loaded_locked, is_ped_task_active, is_script_task_active_locked, request_anim_dict_locked,
    task_enter_vehicle_locked, task_follow_nav_mesh_to_coord_locked, task_leave_vehicle_locked,
    stand_still_ok, task_scripted_anim_locked, task_stand_still_locked, task_turn_ped_to_face_entity_locked, vehicle_door_lock_state, vehicle_num_seats,
};

const TASK_ID_LEAVE_VEHICLE: u32 = 0x35;
/// She stops this near and starts again a bit farther, so small steps of Jason's do not move her.
const STOP_DIST_M: f32 = 2.2;
const START_DIST_M: f32 = 3.2;
const RUN_DIST_M: f32 = 8.0;
/// Farther than this she catches up on foot before being sent to the car.
const ENTER_DIST_M: f32 = 45.0;
/// No limit.
pub const STAND_TASK_MS: i32 = -1;
/// A turn that is still on after this is one that lasts.
const HOLD_PROVEN_MS: u64 = 2_500;
/// Jason counts as walking until this long after his last step.
const STILL_MS: u64 = 800;
const WALKING_MPS: f32 = 0.4;
const SAMPLE_MS: u64 = 200;
const LEAD_M: f32 = 1.5;
/// Nearer than this behind a walking Jason she slows down.
const CLOSE_M: f32 = 1.8;
/// A route that ended while he walks is followed by the next one this soon.
const NAV_GAP_MS: u64 = 250;
/// Standing, she must not end up farther than this from where she stopped.
const DRIFT_M: f32 = 0.7;
/// Told to stand still, she has no steps of her own to make.
const DRIFT_STILL_M: f32 = 0.5;
/// Room for her last steps.
const SETTLE_MS: u64 = 1_000;
/// Between gestures, in seconds: the first one, and the ones after it.
const GESTURE_FIRST_S: (u64, u64) = (15, 30);
const GESTURE_NEXT_S: (u64, u64) = (30, 60);
/// Never two orders to turn closer than this.
const FACE_RETRY_MS: u64 = 300;
/// Standing idle she turns to him again when he has walked this far round her.
const REFACE_RAD: f32 = 1.6;
const REFACE_MIN_MS: u64 = 2_500;
/// Told to stand still, she first turns up to this many times more if she does not look at him.
const LOOK_RAD: f32 = 0.9;
const LOOK_TRIES: u8 = 2;
const STEP_AWAY_M: f32 = 0.25;
/// As long as she is seen to turn, up to this, nothing else is ordered.
const TURN_MAX_MS: u64 = 1_500;
/// Between two looks at where she is. Faster than this without a task that walks, she was pushed: she walks at 1.5 m/s
/// (the log of 22 December: 0.5 m and more in 0.11 s, beside the car).
const PUSH_LOOK_MS: u64 = 100;
const PUSH_MPS: f32 = 2.5;
const PUSH_MIN_M: f32 = 0.15;
/// Pushed for longer than this in one go, it is a walk after all.
const PUSH_MAX_MS: u64 = 1_500;
/// Not looked at for longer than this, where she was says nothing.
const LOOK_GAP_MS: u64 = 1_000;
/// A turn that brought her less than this nearer to looking at him was in vain.
const TURN_MIN_RAD: f32 = 0.1;
/// It is given again when he has moved this far, times the turns in vain in a row up to `VAIN_MAX`, or she this far.
const VAIN_STEP_M: f32 = 0.5;
const VAIN_MAX: u8 = 3;
const ROOM_M: f32 = 0.3;
/// Told to stand still this often in a row without staying so, it does not work.
const STILL_TRIES: u8 = 3;
/// The idle Flirt already uses for a yes.
const IDLE_DICT: &str = "ambient@scenarios@stand@flirty@female_a@average@idles@idle_lo";
const IDLE_CLIP: &str = "idle_b";
const NAV_MIN_MS: u64 = 700;
const NAV_RENEW_MS: u64 = 2_000;
const ENTER_RETRY_MS: u64 = 2_500;
const LEAVE_RETRY_MS: u64 = 1_500;

static ON: AtomicBool = AtomicBool::new(false);
/// Whether a turn without limit lasts: 0 not known, 1 yes, 2 it ends once she faces him.
static TURN_LASTS: AtomicU8 = AtomicU8::new(0);

/// `TASK_STAND_STILL`: 0 not looked at, 1 it may be used, 2 not.
static STAND_STILL: AtomicU8 = AtomicU8::new(0);

fn can_stand() -> bool {
    match STAND_STILL.load(Ordering::Relaxed) {
        0 if crate::rva::base() != 0 => {
            let ok = stand_still_ok();
            STAND_STILL.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
            if ok {
                tracing::info!("intimacy/street_follow: TASK_STAND_STILL is the expected function: she stands with the game's own posture");
            } else {
                tracing::warn!("intimacy/street_follow: TASK_STAND_STILL is not the expected function: she plays the idle instead");
            }
            ok
        }
        n => n == 1,
    }
}

/// Tests: the function's bytes were changed.
#[cfg(test)]
pub fn sim_look_again() {
    STAND_STILL.store(0, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Wait,
    Nav { run: bool },
    Face,
    /// The game's own posture, once she faces him.
    Stand,
    /// The loop, when neither the turn nor that lasts.
    Idle,
    /// Once, now and then.
    Gesture,
    Enter { seat: i32 },
    Leave { force: bool },
}

#[derive(Clone, Copy, Debug)]
struct View {
    ppos: Vec3,
    her: Vec3,
    dist: f32,
    /// She is to stay where she is, wherever he is.
    stay: bool,
    jason_veh: Option<usize>,
    her_veh: Option<usize>,
    /// Free passenger seat in Jason's vehicle.
    seat: Option<i32>,
    entering: bool,
    leaving: bool,
    moving: bool,
    turning: bool,
    idling: bool,
    idle_ready: bool,
    still: bool,
    can_stand: bool,
    /// Angle between where she looks and Jason.
    off_rad: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Follow {
    last_ms: u64,
    last: Step,
    nav_to: Vec3,
    leave_tries: u32,
    /// How far off she looked when the idle began: only his moving round her counts.
    idle_off: f32,
    was_off: f32,
    /// Where she was when she was told to turn.
    face_at: Vec3,
    /// Jason a moment ago, when he last moved, and which way.
    seen: Vec3,
    seen_ms: u64,
    walked_ms: u64,
    walking_now: bool,
    dir: Vec3,
    /// Where she stopped, and until when that may still shift.
    anchor: Vec3,
    settle_ms: u64,
    face_ms: u64,
    short_turns: u8,
    /// Turns given because she did not look at him, and orders to stand still that did not last.
    look_tries: u8,
    still_tries: u8,
    gesture_ms: u64,
    /// She walked off while standing: her walk has to be taken away before the next order.
    strayed: bool,
    stray_said: Vec3,
    /// Where she was at the last look, whether this one is a new look, and since when she is being pushed.
    at: Vec3,
    at_ms: u64,
    looked: bool,
    pushed_since: u64,
    /// How far off she looked when told to turn; after a turn in vain, where he and she were, and how many in a row.
    face_off: f32,
    vain: Option<(Vec3, Vec3)>,
    vain_turns: u8,
}

impl Follow {
    pub const fn new() -> Self {
        Self {
            last_ms: 0,
            last: Step::Wait,
            nav_to: Vec3::ZERO,
            leave_tries: 0,
            idle_off: 0.0,
            was_off: 0.0,
            face_at: Vec3::ZERO,
            seen: Vec3::ZERO,
            seen_ms: 0,
            walked_ms: 0,
            walking_now: false,
            dir: Vec3::ZERO,
            anchor: Vec3::ZERO,
            settle_ms: 0,
            face_ms: 0,
            short_turns: 0,
            look_tries: 0,
            still_tries: 0,
            gesture_ms: 0,
            strayed: false,
            stray_said: Vec3::ZERO,
            at: Vec3::ZERO,
            at_ms: 0,
            looked: false,
            pushed_since: 0,
            face_off: std::f32::consts::PI,
            vain: None,
            vain_turns: 0,
        }
    }

    /// Already told to turn to him at `at`, and to stay there.
    pub fn standing(now: u64, at: Vec3) -> Self {
        let mut f = Self { last: Step::Face, last_ms: now, face_ms: now, face_at: at, anchor: at, settle_ms: now, ..Self::new() };
        f.gesture_ms = now + seconds(now, GESTURE_FIRST_S);
        f
    }

    /// She plays a clip that is not from here: she turns to him again when it ends.
    pub fn other_clip(&mut self) {
        self.last = Step::Gesture;
    }

    /// Whether Jason is walking.
    fn watch_jason(&mut self, now: u64, ppos: Vec3) -> bool {
        if self.seen_ms == 0 {
            (self.seen, self.seen_ms) = (ppos, now);
        } else if now.saturating_sub(self.seen_ms) >= SAMPLE_MS {
            let (dx, dy) = (ppos.x - self.seen.x, ppos.y - self.seen.y);
            let d = (dx * dx + dy * dy).sqrt();
            self.walking_now = d * 1_000.0 / (now - self.seen_ms) as f32 > WALKING_MPS;
            if self.walking_now {
                self.walked_ms = now;
                self.dir = Vec3::new(dx / d, dy / d, 0.0);
            }
            (self.seen, self.seen_ms) = (ppos, now);
        }
        self.walked_ms != 0 && now.saturating_sub(self.walked_ms) < STILL_MS
    }

    /// Whether she was pushed since the last look: then the place she keeps to moves along.
    fn watch_her(&mut self, now: u64, v: &View) {
        let ms = now.saturating_sub(self.at_ms);
        self.looked = self.at_ms == 0 || ms >= PUSH_LOOK_MS;
        if !self.looked {
            return;
        }
        let d = v.her.dist_2d(self.at);
        let pushed = self.at_ms != 0 && ms <= LOOK_GAP_MS && !v.moving && d >= PUSH_MIN_M && d * 1_000.0 / ms as f32 > PUSH_MPS;
        if !pushed {
            self.pushed_since = 0;
        } else {
            if self.pushed_since == 0 {
                self.pushed_since = self.at_ms;
                if matches!(self.last, Step::Face | Step::Stand | Step::Idle | Step::Gesture) {
                    tracing::info!("intimacy/street_follow: pushed {d:.2} m in {ms} ms (still={}): not a walk, left alone", v.still);
                }
            }
            if now - self.pushed_since <= PUSH_MAX_MS {
                for p in [&mut self.anchor, &mut self.face_at] {
                    (p.x, p.y) = (p.x + v.her.x - self.at.x, p.y + v.her.y - self.at.y);
                }
            }
        }
        (self.at, self.at_ms) = (v.her, now);
    }

    /// A turn is over: whether it got her anywhere.
    fn judge_turn(&mut self, v: &View) {
        if v.off_rad < LOOK_RAD || self.face_off - v.off_rad >= TURN_MIN_RAD {
            (self.vain, self.vain_turns) = (None, 0);
        } else if self.vain.is_none() {
            self.vain = Some((v.ppos, v.her));
            self.vain_turns = (self.vain_turns + 1).min(VAIN_MAX);
            if self.vain_turns == 1 {
                tracing::info!("intimacy/street_follow: the turn got her nowhere (off={:.2}): not again until he or she has moved", v.off_rad);
            }
        }
    }

    /// Whether another turn would be in vain too.
    fn no_turn(&mut self, v: &View) -> bool {
        let Some((him, her)) = self.vain else { return false };
        if v.ppos.dist_2d(him) < VAIN_STEP_M * f32::from(self.vain_turns) && v.her.dist_2d(her) < ROOM_M {
            return true;
        }
        self.vain = None;
        self.look_tries = self.look_tries.min(LOOK_TRIES - 1);
        false
    }

    /// Beside him, with `TASK_STAND_STILL`: turned to him, then standing, with a gesture now and then.
    fn stand_still(&mut self, now: u64, v: &View, may_turn: bool) -> Step {
        let age = now.saturating_sub(self.last_ms);
        // The game says that the turn is over a tenth of a second after the order, looking at him or not.
        let still_turning = v.off_rad < std::mem::replace(&mut self.was_off, v.off_rad) - 0.005 && age < TURN_MAX_MS;
        match self.last {
            // With the turn over she has nothing to do, and is already on her way.
            Step::Face if !v.turning && self.looked && now >= self.settle_ms && v.her.dist_2d(self.face_at) > STEP_AWAY_M => {
                self.strayed = true;
                // Better not looking at him than gone: only if he walks round her.
                self.look_tries = LOOK_TRIES;
                self.vain = None;
                self.anchor = v.her;
                self.idle_off = v.off_rad;
                return Step::Stand;
            }
            // A turn that lasts is over for her when she looks at him.
            // Over and looking at him, she is told to stand at once: with nothing to do she would walk off.
            Step::Face if (v.turning && (v.off_rad >= LOOK_RAD || age < HOLD_PROVEN_MS)) || (v.off_rad >= LOOK_RAD && (age < FACE_RETRY_MS || still_turning)) => {
                if v.off_rad < REFACE_RAD || !may_turn {
                    return Step::Wait;
                }
                self.judge_turn(v);
                return if self.no_turn(v) { Step::Wait } else { Step::Face };
            }
            Step::Gesture if v.idling || age < FACE_RETRY_MS => return Step::Wait,
            Step::Stand if !v.still => {
                if age < FACE_RETRY_MS {
                    return Step::Wait;
                }
                // Cut off by something else after a while: that is no failure.
                self.still_tries = if age < REFACE_MIN_MS { self.still_tries + 1 } else { 0 };
                if self.still_tries >= STILL_TRIES {
                    STAND_STILL.store(2, Ordering::Relaxed);
                    tracing::warn!("intimacy/street_follow: TASK_STAND_STILL does not last: she plays the idle instead");
                    return Step::Face;
                }
            }
            _ => {}
        }
        if self.last == Step::Face {
            self.judge_turn(v);
        }
        if v.off_rad < LOOK_RAD {
            self.look_tries = 0;
            (self.vain, self.vain_turns) = (None, 0);
        } else if self.no_turn(v) {
            // Something is in the way: she stands as she is.
        } else if self.last == Step::Stand && may_turn && v.off_rad - self.idle_off >= REFACE_RAD {
            self.look_tries = 0;
            return Step::Face;
        } else if may_turn && self.look_tries < LOOK_TRIES {
            self.look_tries += 1;
            return Step::Face;
        }
        if self.last == Step::Stand && v.still {
            if now < self.gesture_ms || !v.idle_ready {
                return Step::Wait;
            }
            self.gesture_ms = now + seconds(now, GESTURE_NEXT_S);
            return Step::Gesture;
        }
        self.idle_off = v.off_rad;
        Step::Stand
    }

    /// What to do beside him.
    fn stand(&mut self, now: u64, v: &View) -> Step {
        let age = now.saturating_sub(self.last_ms);
        if !matches!(self.last, Step::Face | Step::Stand | Step::Idle | Step::Gesture) {
            self.anchor = v.her;
            self.settle_ms = now + SETTLE_MS;
            self.short_turns = 0;
            self.look_tries = 0;
            (self.vain, self.vain_turns) = (None, 0);
            self.still_tries = 0;
            self.gesture_ms = now + seconds(now, GESTURE_FIRST_S);
            return Step::Face;
        }
        if now < self.settle_ms {
            self.anchor = v.her;
        } else if self.looked && v.her.dist_2d(self.anchor) > if v.can_stand { DRIFT_STILL_M } else { DRIFT_M } {
            self.anchor = v.her;
            self.strayed = true;
            self.vain = None;
            // Standing first: the turn comes after it, if she needs one.
            self.idle_off = v.off_rad;
            return if v.can_stand { Step::Stand } else { Step::Face };
        }
        let may_turn = now.saturating_sub(self.face_ms) >= REFACE_MIN_MS;
        let lasts = TURN_LASTS.load(Ordering::Relaxed);
        if v.can_stand && self.last != Step::Idle {
            return self.stand_still(now, v, may_turn);
        }
        match self.last {
            Step::Face if v.turning => {
                if age >= HOLD_PROVEN_MS {
                    self.short_turns = 0;
                    if TURN_LASTS.swap(1, Ordering::Relaxed) != 1 {
                        tracing::info!("intimacy/street_follow: the turn lasts: she stands with the game's own posture");
                    }
                }
                if v.off_rad >= REFACE_RAD && may_turn {
                    Step::Face
                } else if now >= self.gesture_ms && v.idle_ready && lasts == 1 {
                    self.gesture_ms = now + seconds(now, GESTURE_NEXT_S);
                    Step::Gesture
                } else {
                    Step::Wait
                }
            }
            Step::Face => {
                self.short_turns = self.short_turns.saturating_add(1);
                if self.short_turns == 2 && TURN_LASTS.swap(2, Ordering::Relaxed) != 2 {
                    tracing::info!("intimacy/street_follow: the turn ends once she faces him: she plays the idle instead");
                }
                let lasts = TURN_LASTS.load(Ordering::Relaxed);
                if v.idle_ready && lasts == 2 {
                    self.idle_off = v.off_rad;
                    Step::Idle
                } else if age < FACE_RETRY_MS && !(v.idle_ready && lasts == 0) && !v.stay {
                    Step::Wait
                } else {
                    Step::Face
                }
            }
            Step::Idle if v.idling && !(may_turn && v.off_rad - self.idle_off >= REFACE_RAD) => Step::Wait,
            // Cut off by something else: she goes on with it, without turning each time.
            Step::Idle if !may_turn => {
                if age < FACE_RETRY_MS { Step::Wait } else { Step::Idle }
            }
            Step::Gesture if v.idling => Step::Wait,
            _ => Step::Face,
        }
    }

    /// What to order now; `Wait` keeps the task she has.
    fn decide(&mut self, now: u64, v: &View) -> Step {
        let age = now.saturating_sub(self.last_ms);
        let jason_walks = self.watch_jason(now, v.ppos);
        self.watch_her(now, v);
        let step = match (v.jason_veh, v.her_veh) {
            (Some(a), Some(b)) if a == b => {
                *self = Self::new();
                return Step::Wait;
            }
            (_, Some(_)) => {
                let again = matches!(self.last, Step::Leave { .. });
                if v.leaving || (again && age < LEAVE_RETRY_MS) {
                    return Step::Wait;
                }
                self.leave_tries = if again { self.leave_tries + 1 } else { 0 };
                Step::Leave { force: self.leave_tries >= 3 }
            }
            (Some(_), None) if v.dist <= ENTER_DIST_M && v.seat.is_some() => {
                let again = matches!(self.last, Step::Enter { .. });
                if again && (v.entering || age < ENTER_RETRY_MS) {
                    return Step::Wait;
                }
                Step::Enter { seat: v.seat.unwrap_or(0) }
            }
            _ => {
                let standing = matches!(self.last, Step::Face | Step::Stand | Step::Idle | Step::Gesture);
                let walking = matches!(self.last, Step::Nav { .. });
                let near = v.dist <= if standing { START_DIST_M } else { STOP_DIST_M };
                // Walking, she stops when he has been still for a moment, or when he is and her route ended.
                let he_stopped = !jason_walks || (!self.walking_now && !v.moving);
                if v.stay || (near && (standing || he_stopped)) {
                    self.stand(now, v)
                } else {
                    let to = if jason_walks {
                        Vec3::new(v.ppos.x + self.dir.x * LEAD_M, v.ppos.y + self.dir.y * LEAD_M, v.ppos.z)
                    } else {
                        v.ppos
                    };
                    let due = if v.moving {
                        age >= NAV_RENEW_MS || (age >= NAV_MIN_MS && self.nav_to.dist(to) > 1.0)
                    } else {
                        age >= if jason_walks { NAV_GAP_MS } else { NAV_MIN_MS }
                    };
                    if walking && !due {
                        return Step::Wait;
                    }
                    self.nav_to = to;
                    Step::Nav { run: v.dist > RUN_DIST_M }
                }
            }
        };
        if step == Step::Wait {
            return step;
        }
        if step == Step::Face {
            self.face_ms = now;
            self.face_at = v.her;
            self.face_off = v.off_rad;
        }
        self.last = step;
        self.last_ms = now;
        step
    }
}

/// Some number of milliseconds within `range`, given in seconds.
fn seconds(now: u64, range: (u64, u64)) -> u64 {
    let x = now.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (range.0 + (x >> 40) % (range.1 - range.0 + 1)) * 1_000
}

/// How far `yaw` is from looking at `to`, in radians.
fn off_angle(yaw: f32, from: Vec3, to: Vec3) -> f32 {
    let want = (-(to.x - from.x)).atan2(to.y - from.y);
    let d = (want - yaw).rem_euclid(std::f32::consts::TAU);
    d.min(std::f32::consts::TAU - d)
}

/// First passenger seat that is free or already hers.
fn free_passenger_seat(seats: u32, ped: usize, occupant: impl Fn(i32) -> Option<usize>) -> Option<i32> {
    (0..seats.min(16) as i32 - 1).find(|&s| occupant(s).is_none_or(|p| p == ped))
}

/// Gives her the next task, if any. Must run on the script thread under the natives lock.
pub unsafe fn pump_locked(
    f: &mut Follow,
    now_ms: u64,
    player: usize,
    ped: usize,
    ppos: Vec3,
    dist: f32,
    jason_veh: Option<usize>,
    her_veh: Option<usize>,
) {
    if !crate::adult::ok(ped, "street follow") {
        return;
    }
    unsafe { drive_locked(f, now_ms, player, ped, ppos, dist, false, jason_veh, her_veh) };
}

/// Keeps her standing where she is, facing Jason. The same rules as above.
pub unsafe fn stand_locked(f: &mut Follow, now_ms: u64, player: usize, ped: usize) {
    let Some(ppos) = entity_world_pos(player) else { return };
    if crate::adult::ok(ped, "talk") {
        unsafe { drive_locked(f, now_ms, player, ped, ppos, 0.0, true, None, None) };
    }
}

unsafe fn drive_locked(
    f: &mut Follow,
    now_ms: u64,
    player: usize,
    ped: usize,
    ppos: Vec3,
    dist: f32,
    stay: bool,
    jason_veh: Option<usize>,
    her_veh: Option<usize>,
) {
    let her = entity_world_pos(ped).unwrap_or(Vec3::ZERO);
    let view = View {
        ppos,
        her,
        dist,
        stay,
        jason_veh,
        her_veh,
        seat: jason_veh.and_then(|v| {
            free_passenger_seat(vehicle_num_seats(v).unwrap_or(2), ped, |s| get_ped_in_vehicle_seat(v, s))
        }),
        entering: unsafe { is_script_task_active_locked(ped, TASK_ID_ENTER_VEHICLE) },
        leaving: unsafe { is_script_task_active_locked(ped, TASK_ID_LEAVE_VEHICLE) },
        moving: is_ped_task_active(ped, TASK_ID_CONTROL_MOVEMENT),
        turning: unsafe { is_script_task_active_locked(ped, TASK_ID_TURN_TO_FACE_ENTITY) },
        idling: unsafe { is_script_task_active_locked(ped, TASK_ID_SCRIPTED_ANIM) },
        idle_ready: unsafe { has_anim_dict_loaded_locked(joaat32(IDLE_DICT)) },
        still: unsafe { is_script_task_active_locked(ped, TASK_ID_STAND_STILL) },
        can_stand: can_stand(),
        off_rad: off_angle(entity_yaw(ped), her, ppos),
    };
    let before = f.last;
    let step = f.decide(now_ms, &view);
    if std::mem::take(&mut f.strayed) {
        if f.stray_said != f.anchor {
            f.stray_said = f.anchor;
            tracing::info!(
                "intimacy/street_follow: ped={ped:#x} was walking off: stopped again (moving={} still={})",
                view.moving,
                view.still
            );
        }
        unsafe { clear_ped_tasks_primary_locked(ped, true, true, true, true) };
    } else if view.idling && matches!(step, Step::Nav { .. } | Step::Enter { .. } | Step::Face | Step::Stand) {
        // Same as after her answer in Flirt: the clip is taken off her before the next order.
        unsafe { clear_ped_tasks_real_locked(ped) };
    }
    let ok = unsafe {
        match step {
            Step::Wait => return,
            Step::Nav { run } => task_follow_nav_mesh_to_coord_locked(
                ped,
                f.nav_to,
                if run {
                    2.0
                } else if dist < CLOSE_M {
                    1.0
                } else {
                    1.55
                },
                -1,
                1.5,
                DEFAULT_NAVMESH_FINAL_HEADING,
            ),
            Step::Face => {
                if !view.idle_ready {
                    request_anim_dict_locked(joaat32(IDLE_DICT));
                }
                task_turn_ped_to_face_entity_locked(ped, player, STAND_TASK_MS)
            }
            Step::Stand => task_stand_still_locked(ped),
            Step::Idle => {
                task_scripted_anim_locked(ped, joaat32(IDLE_DICT), joaat32(IDLE_CLIP), -1, 1, 0, 0.9, 0.6).is_some()
            }
            Step::Gesture => {
                task_scripted_anim_locked(ped, joaat32(IDLE_DICT), joaat32(IDLE_CLIP), -1, 0, 0, 0.9, 0.9).is_some()
            }
            Step::Enter { seat } => {
                jason_veh.is_some_and(|v| task_enter_vehicle_locked(ped, v, 20_000, seat, 2.0, 0x0010))
            }
            Step::Leave { force } => {
                her_veh.is_some_and(|v| task_leave_vehicle_locked(ped, v, if force { 0x10 } else { 0 }))
            }
        }
    };
    if step != before || matches!(step, Step::Enter { .. } | Step::Leave { .. }) {
        tracing::info!(
            "intimacy/street_follow: {step:?} ok={ok} dist={dist:.1}m off={:.2} jveh={} mveh={} door_lock={:?}",
            view.off_rad,
            jason_veh.is_some(),
            her_veh.is_some(),
            jason_veh.and_then(vehicle_door_lock_state),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_foot(dist: f32) -> View {
        View {
            ppos: Vec3::new(dist, 0.0, 0.0),
            her: Vec3::ZERO,
            dist,
            stay: false,
            jason_veh: None,
            her_veh: None,
            seat: None,
            entering: false,
            leaving: false,
            moving: true,
            turning: false,
            idling: false,
            idle_ready: true,
            still: false,
            can_stand: false,
            off_rad: 0.0,
        }
    }

    /// The tests share `TURN_LASTS`.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn turn(lasts: u8) -> std::sync::MutexGuard<'static, ()> {
        let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        TURN_LASTS.store(lasts, Ordering::Relaxed);
        g
    }

    #[test]
    fn follows_on_foot_and_waits_beside_him() {
        let _g = turn(2);
        let mut f = Follow::new();
        assert_eq!(f.decide(1_000, &on_foot(12.0)), Step::Nav { run: true });
        // Same spot, still walking: nothing new until the renewal.
        assert_eq!(f.decide(1_100, &on_foot(12.0)), Step::Wait);
        assert_eq!(f.decide(3_000, &on_foot(12.0)), Step::Nav { run: true });
        assert_eq!(f.decide(5_000, &on_foot(2.0)), Step::Nav { run: false }, "he walked");
        assert_eq!(f.decide(5_300, &on_foot(2.0)), Step::Wait, "not yet still for long");
        assert_eq!(f.decide(5_800, &on_foot(2.0)), Step::Face);
        assert_eq!(f.decide(5_900, &View { turning: true, ..on_foot(2.0) }), Step::Wait);
        assert_eq!(f.decide(6_300, &on_foot(2.0)), Step::Idle);
        // Within the slack she stays put for as long as it takes.
        let idle = View { idling: true, ..on_foot(2.0) };
        assert_eq!(f.decide(7_000, &idle), Step::Wait);
        assert_eq!(f.decide(90_000, &idle), Step::Wait);
        // He walks round her: she turns, once, and idles again.
        assert_eq!(f.decide(91_000, &View { off_rad: 2.0, ..idle }), Step::Face);
        assert_eq!(f.decide(91_100, &View { off_rad: 2.0, ..on_foot(2.0) }), Step::Idle);
        assert_eq!(f.decide(94_000, &View { off_rad: 2.0, ..idle }), Step::Wait, "a turn that did not help is not repeated");
        assert_eq!(f.decide(95_100, &on_foot(3.5)), Step::Nav { run: false }, "off at once");
    }

    #[test]
    fn without_the_idle_the_turn_is_given_again() {
        let _g = turn(2);
        let mut f = Follow::new();
        let v = View { idle_ready: false, ..on_foot(2.0) };
        assert_eq!(f.decide(1_000, &v), Step::Face);
        assert_eq!(f.decide(1_100, &v), Step::Wait);
        assert_eq!(f.decide(1_300, &v), Step::Face);
        // It loads: from then on she idles. A clip that does not start is tried again, and then she turns.
        assert_eq!(f.decide(1_400, &on_foot(2.0)), Step::Idle);
        assert_eq!(f.decide(1_500, &on_foot(2.0)), Step::Wait);
        assert_eq!(f.decide(1_800, &on_foot(2.0)), Step::Idle);
        assert_eq!(f.decide(4_000, &on_foot(2.0)), Step::Face);
    }

    /// 22 December, 16:26:09: a turn and an idle in turns every 0.1 to 0.8 s with Jason close and almost still.
    #[test]
    fn on_the_edge_she_does_not_keep_turning() {
        for lasts in [0, 1, 2] {
            let _g = turn(lasts);
            let mut f = Follow::new();
            let (mut faces, mut playing) = (vec![], None);
            for t in (1_000u64..61_000).step_by(100) {
                // Something cuts whatever she does every half second, and he sways round the limit.
                if t % 500 == 0 {
                    playing = None;
                }
                let off = if t / 300 % 2 == 0 { REFACE_RAD + 0.1 } else { REFACE_RAD - 0.1 };
                let v = View { off_rad: off, turning: playing == Some(Step::Face) && lasts == 1, idling: playing == Some(Step::Idle), ..on_foot(1.6) };
                match f.decide(t, &v) {
                    Step::Wait => {}
                    s => {
                        if s == Step::Face {
                            faces.push(t);
                        }
                        playing = Some(s);
                    }
                }
            }
            if lasts != 1 {
                assert!(faces[2..].windows(2).all(|w| w[1] - w[0] >= 2_500), "{lasts}: {faces:?}");
            }
        }
    }

    /// What the game does with her, for `stand_still`: a turn takes 0.6 s and ends, a clip 4 s.
    struct Her {
        doing: Step,
        since: u64,
        off: f32,
        orders: Vec<(u64, Step)>,
    }
    fn live(f: &mut Follow, her: &mut Her, from: u64, to: u64, turns: bool, holds: bool) {
        for t in (from..to).step_by(50) {
            let age = t.saturating_sub(her.since);
            match her.doing {
                Step::Face if age >= 600 => {
                    if turns {
                        her.off = 0.1;
                    }
                    her.doing = Step::Wait;
                }
                Step::Gesture if age >= 4_000 => her.doing = Step::Wait,
                Step::Stand if !holds && age >= 100 => her.doing = Step::Wait,
                _ => {}
            }
            let v = View {
                turning: her.doing == Step::Face,
                idling: matches!(her.doing, Step::Gesture | Step::Idle),
                still: her.doing == Step::Stand,
                can_stand: STAND_STILL.load(Ordering::Relaxed) == 1,
                off_rad: her.off,
                ..on_foot(1.6)
            };
            match f.decide(t, &v) {
                Step::Wait => {}
                s => {
                    (her.doing, her.since) = (s, t);
                    her.orders.push((t, s));
                }
            }
        }
    }
    fn starts() -> (Follow, Her) {
        STAND_STILL.store(1, Ordering::Relaxed);
        (Follow::new(), Her { doing: Step::Wait, since: 0, off: 2.0, orders: vec![] })
    }

    #[test]
    fn she_stands_with_the_games_posture_and_crosses_her_arms_now_and_then() {
        let _g = turn(2);
        let (mut f, mut her) = starts();
        live(&mut f, &mut her, 1_000, 241_000, true, true);
        assert_eq!(her.orders[0].1, Step::Face);
        assert_eq!(her.orders[1].1, Step::Stand);
        let gestures: Vec<u64> = her.orders.iter().filter(|o| o.1 == Step::Gesture).map(|o| o.0).collect();
        assert!(gestures[0] >= 16_000 && (4..=8).contains(&gestures.len()), "{gestures:?}");
        assert!(gestures.windows(2).all(|w| w[1] - w[0] >= 30_000), "{gestures:?}");
        // Standing again after each one, and nothing else all the time.
        assert_eq!(her.orders.len(), 2 + gestures.len() * 2 - usize::from(her.doing == Step::Gesture));
        assert!(her.orders.iter().all(|o| o.1 != Step::Idle));
        // He walks round her: one turn, and standing.
        her.orders.clear();
        her.off = 2.5;
        f.gesture_ms = u64::MAX;
        her.doing = Step::Stand;
        f.last = Step::Stand;
        live(&mut f, &mut her, 250_000, 260_000, true, true);
        assert_eq!(her.orders.iter().map(|o| o.1).collect::<Vec<_>>(), [Step::Face, Step::Stand]);
    }

    #[test]
    fn standing_still_ends_when_she_drifts_or_he_leaves() {
        let _g = turn(2);
        let (mut f, mut her) = starts();
        live(&mut f, &mut her, 1_000, 5_000, true, true);
        assert_eq!(f.last, Step::Stand);
        let v = View { still: true, can_stand: true, ..on_foot(1.6) };
        assert_eq!(f.decide(5_100, &View { her: Vec3::new(0.9, 0.0, 0.0), ..v }), Step::Stand);
        assert!(std::mem::take(&mut f.strayed), "her walk is taken away");
        assert_eq!(f.decide(5_500, &View { her: Vec3::new(0.9, 0.0, 0.0), ..v }), Step::Wait);
        assert_eq!(f.decide(6_000, &View { dist: 3.5, ..v }), Step::Nav { run: false });
    }

    #[test]
    fn a_turn_that_does_not_help_is_not_given_for_ever() {
        let _g = turn(2);
        let (mut f, mut her) = starts();
        live(&mut f, &mut her, 1_000, 15_000, false, true);
        assert_eq!(her.orders.iter().map(|o| o.1).collect::<Vec<_>>(), [Step::Face, Step::Stand], "once is enough");
        assert_eq!(her.doing, Step::Stand);
    }

    /// Orders from `from` on, looked at every 50 ms, with her standing or turning as told: `(turns, walks taken away)`.
    /// `at` gives where he and she are, and how far off she looks; a turn is over after 0.1 s.
    fn beside(f: &mut Follow, from: u64, ms: u64, moving: bool, mut at: impl FnMut(u64, u32) -> (Vec3, Vec3, f32)) -> (u32, u32) {
        let (mut turns, mut stops, mut turned_at) = (0, 0, 0);
        for t in (from..from + ms).step_by(50) {
            let (ppos, her, off_rad) = at(t - from, turns);
            let v = View {
                ppos,
                her,
                dist: ppos.dist_2d(her),
                off_rad,
                moving,
                turning: f.last == Step::Face && t < turned_at + 100,
                still: f.last == Step::Stand,
                can_stand: true,
                idle_ready: false,
                ..on_foot(0.0)
            };
            let step = f.decide(t, &v);
            if step == Step::Face {
                (turns, turned_at) = (turns + 1, t);
            }
            stops += u32::from(std::mem::take(&mut f.strayed));
            assert!(matches!(step, Step::Wait | Step::Face | Step::Stand), "{step:?} at {t}");
        }
        (turns, stops)
    }
    fn p(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    /// 22 December, 18:22:56 and 18:22:59: two turns, 1.97 off before and after each.
    #[test]
    fn a_turn_in_vain_is_given_again_when_he_or_she_has_moved() {
        let _g = turn(2);
        let (mut f, _) = starts();
        let stays = |him: f32, her: f32| move |_: u64, _: u32| (p(1.0 + him, 0.0), p(0.0, her), 1.97);
        assert_eq!(beside(&mut f, 1_000, 20_000, false, stays(0.0, 0.0)), (1, 0));
        assert_eq!(beside(&mut f, 30_000, 10_000, false, stays(0.4, 0.0)), (0, 0), "a small step");
        assert_eq!(beside(&mut f, 40_000, 10_000, false, stays(0.6, 0.0)), (1, 0), "he has moved");
        // From there it takes more each time, up to 1.5 m.
        assert_eq!(beside(&mut f, 50_000, 10_000, false, stays(1.3, 0.0)), (0, 0));
        assert_eq!(beside(&mut f, 60_000, 10_000, false, stays(1.65, 0.0)), (1, 0));
        // She has room now, and this time it works.
        assert_eq!(beside(&mut f, 70_000, 10_000, false, stays(1.65, 0.2)), (0, 0));
        assert_eq!(beside(&mut f, 80_000, 10_000, false, |_, n| (p(2.65, 0.0), p(0.0, 0.35), if n > 0 { 0.1 } else { 1.97 })), (1, 0));
        assert_eq!((f.vain, f.vain_turns), (None, 0));
        // A turn that gets her part of the way is gone on with, as before.
        let (mut f, _) = starts();
        assert_eq!(beside(&mut f, 1_000, 20_000, false, |_, n| (p(1.0, 0.0), p(0.0, 0.0), 2.6 - 0.4 * n as f32)), (3, 0));
    }

    /// 22 December, 18:23:01.881 to 18:23:02.439: 0.5 m and more four times in half a second, told to stand still.
    #[test]
    fn a_push_is_no_walk() {
        let _g = turn(2);
        for speed in [3.0f32, 3.6, 6.0] {
            let (mut f, _) = starts();
            let pushed = |t: u64, _: u32| {
                let x = -speed * (t.clamp(5_000, 5_560) - 5_000) as f32 / 1_000.0;
                (p(1.0 + 0.6 * x, 0.0), p(0.6 * x, 0.8 * x), 0.1)
            };
            assert_eq!(beside(&mut f, 1_000, 15_000, false, pushed), (1, 0), "{speed}");
            assert_eq!(f.last, Step::Stand);
        }
        // Pushed in the middle of a turn, she still gets to stand.
        let (mut f, _) = starts();
        let r = beside(&mut f, 1_000, 6_000, false, |t, _| (p(1.0, 0.0), p(0.0, if t >= 100 { 0.6 } else { 0.0 }), 0.3));
        assert_eq!((r, f.last), ((1, 0), Step::Stand));
    }

    /// Whatever she is told, a walk of her own is taken away as before.
    #[test]
    fn a_walk_is_still_a_walk() {
        let _g = turn(2);
        // At her pace with or without the game's walking task, running, and a push that never ends.
        for (speed, moving, within) in [(1.5f32, false, 600), (1.5, true, 600), (2.2, false, 500), (4.0, true, 400), (3.0, false, 2_000)] {
            let (mut f, _) = starts();
            let (mut stops, mut y, mut at) = (0, 0.0f32, None);
            assert_eq!(beside(&mut f, 1_000, 5_000, false, |_, _| (p(1.0, 0.0), p(0.0, 0.0), 0.1)), (1, 0));
            for t in (6_000..8_500).step_by(50) {
                y += speed * 0.05;
                let v = View { ppos: p(1.0, y), her: p(0.0, y), off_rad: 0.1, moving, still: true, can_stand: true, ..on_foot(1.0) };
                f.decide(t, &v);
                if std::mem::take(&mut f.strayed) {
                    stops += 1;
                    at.get_or_insert(t - 6_000);
                }
            }
            assert!(stops >= 1 && at.unwrap() <= within, "{speed} {moving}: {stops} {at:?}");
        }
        // Slow steps between pushes add up as well.
        let (mut f, _) = starts();
        beside(&mut f, 1_000, 5_000, false, |_, _| (p(1.0, 0.0), p(0.0, 0.0), 0.1));
        let r = beside(&mut f, 6_000, 3_000, false, |t, _| {
            let y = t as f32 * 0.000_3 + (t / 1_000) as f32 * 0.6;
            (p(1.0, y), p(0.0, y), 0.1)
        });
        assert_eq!(r.1, 1);
    }

    /// The log of 22 December: the turn is over after 0.1 s, whatever she looks at. She may finish turning.
    #[test]
    fn standing_still_does_not_cut_the_turn() {
        let _g = turn(2);
        let (mut f, _) = starts();
        assert_eq!(f.decide(1_000, &View { can_stand: true, off_rad: 2.4, ..on_foot(1.6) }), Step::Face);
        let mut stood = None;
        for t in (1_050..3_000).step_by(50) {
            let off = (2.4 - (t - 1_000) as f32 * 0.002).max(0.1);
            let v = View { can_stand: true, off_rad: off, turning: t < 1_100, still: stood.is_some(), ..on_foot(1.6) };
            match f.decide(t, &v) {
                Step::Wait => {}
                Step::Stand if stood.is_none() => stood = Some(off),
                s => panic!("{s:?} at {t}"),
            }
        }
        assert!(stood.unwrap() < LOOK_RAD);
    }

    #[test]
    fn if_standing_still_does_not_last_it_is_as_before() {
        let _g = turn(2);
        let (mut f, mut her) = starts();
        live(&mut f, &mut her, 1_000, 20_000, true, false);
        assert_eq!(STAND_STILL.load(Ordering::Relaxed), 2);
        assert_eq!(her.orders.iter().filter(|o| o.1 == Step::Stand).count(), usize::from(STILL_TRIES));
        assert_eq!(her.doing, Step::Idle, "{:?}", her.orders);
        assert!(her.orders.len() < 10);
    }

    #[test]
    fn he_circles_her_and_she_turns_at_most_every_few_seconds() {
        let _g = turn(1);
        let mut f = Follow::new();
        let mut faces = vec![];
        for t in (1_000u64..31_000).step_by(100) {
            let v = View { off_rad: 2.5, turning: !faces.is_empty(), idle_ready: false, ..on_foot(1.6) };
            if f.decide(t, &v) == Step::Face {
                faces.push(t);
            }
        }
        assert!(faces.len() > 5 && faces.windows(2).all(|w| w[1] - w[0] >= REFACE_MIN_MS), "{faces:?}");
    }

    #[test]
    fn a_turn_that_lasts_leaves_her_relaxed_with_a_gesture_now_and_then() {
        let _g = turn(0);
        let mut f = Follow::new();
        let (mut turning, mut idling, mut end) = (false, false, 0);
        let mut gestures = vec![];
        for t in (1_000..241_000).step_by(100) {
            if idling && t >= end {
                idling = false;
            }
            match f.decide(t, &View { turning, idling, ..on_foot(2.0) }) {
                Step::Wait => {}
                Step::Face => turning = true,
                Step::Gesture => {
                    (turning, idling, end) = (false, true, t + 4_000);
                    gestures.push(t);
                }
                other => panic!("{other:?} at {t}"),
            }
        }
        assert_eq!(TURN_LASTS.load(Ordering::Relaxed), 1);
        assert!(gestures[0] >= 16_000 && gestures[0] <= 31_100 && (4..=8).contains(&gestures.len()), "{gestures:?}");
        assert!(gestures.windows(2).all(|w| w[1] - w[0] >= 30_000), "{gestures:?}");
    }

    #[test]
    fn while_he_walks_she_never_stops_or_turns_back() {
        for (lasts, speed) in [(1, 1.4), (2, 1.4), (2, 0.9), (1, 2.2)] {
            let _g = turn(lasts);
            let mut f = Follow::new();
            let (mut jason, mut her, mut to, mut pace) = (2.0f32, 0.0f32, None::<f32>, 0.0f32);
            let mut standing = false;
            // Beside him at first; then he walks for 30 s and stops.
            for t in (1_000u64..45_000).step_by(100) {
                if (5_000..35_000).contains(&t) {
                    jason += speed * 0.1;
                }
                if let Some(x) = to {
                    // A route is over 1.5 m before its end.
                    assert!(x - her > -0.5, "back to {x} from {her} at {t}");
                    if x - her <= 1.5 { to = None } else { her += pace * 0.1 }
                }
                let v = View {
                    ppos: Vec3::new(jason, 0.0, 0.0),
                    her: Vec3::new(her, 0.0, 0.0),
                    dist: (jason - her).abs(),
                    moving: to.is_some(),
                    turning: standing && lasts == 1,
                    idling: standing && lasts == 2,
                    ..on_foot(0.0)
                };
                match f.decide(t, &v) {
                    Step::Nav { run } => {
                        to = Some(f.nav_to.x);
                        pace = if run { 3.5 } else if v.dist < CLOSE_M { 1.1 } else { 1.6 };
                        standing = false;
                    }
                    Step::Wait => {}
                    s => {
                        assert!(t < 7_500 || t >= 35_000, "{s:?} at {t} with him walking at {speed}");
                        (to, standing) = (None, true);
                    }
                }
                assert!(v.dist < 9.5, "left behind at {t}: {}", v.dist);
            }
            assert!(standing && (jason - her).abs() <= START_DIST_M, "{speed}: ends beside him");
        }
    }

    #[test]
    fn angle_to_him_wraps() {
        let (a, b) = (Vec3::ZERO, Vec3::new(0.0, 5.0, 0.0));
        assert!(off_angle(0.0, a, b) < 0.01);
        assert!((off_angle(3.0, a, b) - 3.0).abs() < 0.01);
        assert!((off_angle(-3.0 + std::f32::consts::TAU, a, b) - 3.0).abs() < 0.01);
    }

    #[test]
    fn gets_in_once_and_retries_only_when_idle() {
        let mut f = Follow::new();
        let car = View { jason_veh: Some(0x9000), seat: Some(0), ..on_foot(7.0) };
        f.decide(1_000, &on_foot(7.0));
        assert_eq!(f.decide(1_100, &car), Step::Enter { seat: 0 });
        assert_eq!(f.decide(5_000, &View { entering: true, ..car }), Step::Wait);
        assert_eq!(f.decide(5_100, &car), Step::Enter { seat: 0 });
        assert_eq!(f.decide(6_000, &car), Step::Wait);
        // Seated with him: no more orders.
        assert_eq!(f.decide(7_000, &View { her_veh: Some(0x9000), ..car }), Step::Wait);
        assert_eq!(f.last, Step::Wait);
    }

    #[test]
    fn full_or_far_car_is_followed_on_foot() {
        let mut f = Follow::new();
        let full = View { jason_veh: Some(0x9000), seat: None, ..on_foot(7.0) };
        assert_eq!(f.decide(1_000, &full), Step::Nav { run: false });
        let far = View { jason_veh: Some(0x9000), seat: Some(0), ..on_foot(60.0) };
        assert_eq!(f.decide(2_000, &far), Step::Nav { run: true });
        assert_eq!(f.decide(2_100, &View { dist: 30.0, ..far }), Step::Enter { seat: 0 });
    }

    #[test]
    fn gets_out_when_he_does_or_from_another_car() {
        let _g = turn(2);
        let mut f = Follow::new();
        let out = View { her_veh: Some(0x9000), ..on_foot(1.5) };
        assert_eq!(f.decide(1_000, &out), Step::Leave { force: false });
        assert_eq!(f.decide(4_000, &View { leaving: true, ..out }), Step::Wait);
        assert_eq!(f.decide(4_100, &out), Step::Leave { force: false });
        assert_eq!(f.decide(5_700, &out), Step::Leave { force: false });
        assert_eq!(f.decide(7_300, &out), Step::Leave { force: true });
        assert_eq!(f.decide(7_400, &on_foot(1.5)), Step::Face);
        let other = View { jason_veh: Some(0xA000), her_veh: Some(0x9000), seat: Some(0), ..on_foot(9.0) };
        assert_eq!(f.decide(7_500, &other), Step::Leave { force: false });
    }

    #[test]
    fn picks_a_free_passenger_seat_never_the_wheel() {
        assert_eq!(free_passenger_seat(4, 7, |_| None), Some(0));
        assert_eq!(free_passenger_seat(4, 7, |s| (s == 0).then_some(1)), Some(1));
        assert_eq!(free_passenger_seat(4, 7, |s| (s == 0).then_some(7)), Some(0));
        assert_eq!(free_passenger_seat(2, 7, |_| Some(1)), None);
        assert_eq!(free_passenger_seat(1, 7, |_| None), None);
        assert_eq!(free_passenger_seat(0, 7, |_| None), None);
    }
}
