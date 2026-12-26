//! Versioned control surface for the optional `visf-automode.asi` companion.
//! Render overrides use a short heartbeat lease and expire if the companion stops.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

const LEASE_MS: u64 = 500;
const HIDE_UI: u8 = 1;
const FORCE_ORBIT: u8 = 2;
static LEASE_AT: AtomicU64 = AtomicU64::new(0);
static LEASE_FLAGS: AtomicU8 = AtomicU8::new(0);

#[repr(C)]
pub struct Status {
    pub size: u32,
    pub version: u32,
    pub scene_active: u32,
    pub interrupted: u32,
    pub pack_index: u32,
    pub pack_count: u32,
    pub stage_index: u32,
    pub stage_count: u32,
    pub session: u64,
}

#[repr(C)]
pub struct Api {
    pub size: u32,
    pub version: u32,
    pub get_status: Option<unsafe extern "C" fn(*mut Status) -> u32>,
    pub advance: Option<unsafe extern "C" fn() -> u32>,
    pub retreat: Option<unsafe extern "C" fn() -> u32>,
    pub heartbeat: Option<unsafe extern "C" fn(u32, u32)>,
    pub clear_lease: Option<unsafe extern "C" fn()>,
    pub end_now: Option<unsafe extern "C" fn()>,
}

unsafe extern "C" fn get_status(out: *mut Status) -> u32 {
    if out.is_null() {
        return 0;
    }
    let active = crate::is_scene_active();
    let interrupted = active && (crate::rva::is_game_paused() || !crate::game_is_foreground());
    let (pack_idx, stage_idx, anchor_filter) = match crate::SESSION.lock() {
        Ok(s) => (s.pack_idx, s.stage_idx, s.anchor_filter),
        Err(_) => return 0,
    };
    let (pack_pos, pack_count, stage_count) = match crate::packs().lock() {
        Ok(packs) => {
            let matching: Vec<usize> = packs
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    (crate::pack_matches_anchor(p, anchor_filter) && !p.stages.is_empty())
                        .then_some(i)
                })
                .collect();
            let pos = matching.iter().position(|&i| i == pack_idx).unwrap_or(0);
            (
                if matching.is_empty() { 0 } else { pos + 1 },
                matching.len(),
                packs.get(pack_idx).map_or(0, |p| p.stages.len()),
            )
        }
        Err(_) => return 0,
    };
    unsafe {
        out.write(Status {
            size: std::mem::size_of::<Status>() as u32,
            version: 1,
            scene_active: u32::from(active),
            interrupted: u32::from(interrupted),
            pack_index: pack_pos as u32,
            pack_count: pack_count as u32,
            stage_index: (stage_idx + 1) as u32,
            stage_count: stage_count as u32,
            session: crate::scene_generation(),
        });
    }
    1
}

fn step(delta: isize) -> u32 {
    if !crate::is_scene_active() || !crate::is_enabled() {
        return 0;
    }
    let before = crate::SESSION
        .lock()
        .map(|s| (s.pack_idx, s.stage_idx))
        .unwrap_or((usize::MAX, usize::MAX));
    crate::switch_stage(delta, false);
    let after = crate::SESSION
        .lock()
        .map(|s| (s.pack_idx, s.stage_idx))
        .unwrap_or(before);
    u32::from(after != before)
}

unsafe extern "C" fn advance() -> u32 {
    step(1)
}

unsafe extern "C" fn retreat() -> u32 {
    step(-1)
}

unsafe extern "C" fn heartbeat(hide_ui: u32, force_orbit: u32) {
    let mut flags = 0u8;
    if hide_ui != 0 {
        flags |= HIDE_UI;
    }
    if force_orbit != 0 {
        flags |= FORCE_ORBIT;
    }
    LEASE_FLAGS.store(flags, Ordering::Release);
    LEASE_AT.store(crate::now_ms().max(1), Ordering::Release);
}

unsafe extern "C" fn api_clear_lease() {
    clear_lease();
}

pub(crate) fn clear_lease() {
    LEASE_AT.store(0, Ordering::Release);
    LEASE_FLAGS.store(0, Ordering::Release);
}

unsafe extern "C" fn end_now() {
    if crate::is_scene_active() {
        // Same cleanup semantics as VISF's native Backspace path.
        crate::stop_scene("user exit");
    }
}

fn live(now: u64) -> bool {
    let at = LEASE_AT.load(Ordering::Acquire);
    at != 0 && now.saturating_sub(at) < LEASE_MS
}

pub fn ui_hidden_at(now: u64) -> bool {
    crate::quiet_hud() || (live(now) && LEASE_FLAGS.load(Ordering::Acquire) & HIDE_UI != 0)
}

pub fn orbit_forced_at(now: u64) -> bool {
    live(now) && LEASE_FLAGS.load(Ordering::Acquire) & FORCE_ORBIT != 0
}

static API: Api = Api {
    size: std::mem::size_of::<Api>() as u32,
    version: 2,
    get_status: Some(get_status),
    advance: Some(advance),
    retreat: Some(retreat),
    heartbeat: Some(heartbeat),
    clear_lease: Some(api_clear_lease),
    end_now: Some(end_now),
};

pub fn api() -> *const c_void {
    (&API as *const Api).cast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_is_versioned_and_expires() {
        assert_eq!(API.version, 2);
        assert_eq!(API.size as usize, std::mem::size_of::<Api>());
        clear_lease();
        assert!(!ui_hidden_at(100));
        unsafe { heartbeat(1, 1) };
        let at = crate::now_ms().max(1);
        assert!(ui_hidden_at(at));
        assert!(orbit_forced_at(at));
        assert!(!ui_hidden_at(at + LEASE_MS));
        clear_lease();
        assert!(!orbit_forced_at(at));
    }
}
