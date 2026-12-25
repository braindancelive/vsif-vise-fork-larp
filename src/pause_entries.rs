//! Native **Mod Settings** entry in the executable's pause menu, directly below its "Settings"
//! entry:
//!
//! - **Mod Settings**: opens the executable's own Settings screen filled with the mods' switches
//!   and choices, a tab per mod (see `crate::switches`; added only when a mod registered one).
//!
//! Each entry is a clone of the stock Settings button, made with the executable's own widget
//! clone routine. Every pointer the clone could share with the stock button is checked first
//! (a shared owned buffer would be freed twice when the pause page is torn down): shared owned
//! arrays and buffers are given back empty in the clone, a shared node rejects the clone.
//! Which entry was pressed is read from the sidebar's own focus record when the launch happens
//! (no lookups that could be handed a wrong object); the executable then opens its Settings
//! screen and `crate::native_screen` fills it.
//!
//! Fork: with `intimacy.pause_menu` on, the menu also works when other mods hold the same places
//! (`install_chained`): every hook goes in front of what is there and passes on whatever is not
//! ours, and the press is taken from our own button. Reading the press at the button (its
//! selectable behaviour, then Launch.Run) and placing the row after the ones VISE adds are taken
//! from Custom Radio 1.9.2, `third_party/radio-native/src/pause_entries.rs` (GPL-3.0-or-later).
//!
//! All addresses are offsets in the supported executable; every patched function's first bytes
//! and every patched slot's value are checked before anything is changed.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::switches;

// `the text lookup` (labels of our entries). First 12 bytes, 0 RIP-relative.
const RVA_TEXT_LOOKUP: usize = 0x0375_D280;
const PROLOGUE_TEXT_LOOKUP: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6];

// The title's own path-to-key function (`0x1a3f1e0` uses it before its lookup): writes only
// `out = (path[0], hash(path[1..]))`, the key a widget keeps at `+0x80`/`+0x84` (`0x66a840`).
const RVA_PATH_KEY: usize = 0x01A3_F210;
// The list panel's focus group behaviour: `[+0x78]` = path of the focused child, `[+0x80]` = its
// length (read by the title at `0x230b500`).
const VT_SP_FOCUS_GROUP: usize = 0x061B_9F10;

// The title's own `focusable behaviour::SetFocused` (called, not hooked).
const RVA_FOCUSABLE_SET_FOCUSED: usize = 0x0230_B020;

// Vtable pointer slots & expected targets.
const SLOT_PAGE_HOST_ENTER: u32 = 0x062F_6DA8; // page host enter slot
const EXP_PAGE_HOST_ENTER: usize = 0x057E_5680;
const SLOT_PAGE_HOST_EXIT: u32 = 0x062F_6DB0; // page host exit slot
const EXP_PAGE_HOST_EXIT: usize = 0x057E_5970;
const SLOT_LAUNCH_NODE_EXEC: u32 = 0x0658_E8D0; // launch node execute slot
const EXP_LAUNCH_NODE_EXEC: usize = 0x0403_20F0;

// Fork, chained menu only. The sidebar buttons' selectable behaviour receives Accept from mouse,
// keyboard and pad; Launch.Run opens the app afterwards.
const SLOT_SELECTABLE: u32 = 0x061B_EE38;
const EXP_SELECTABLE: usize = 0x0232_C680;
const SLOT_LAUNCH_RUN: u32 = 0x0658_E8B0;
const EXP_LAUNCH_RUN: usize = 0x0403_20C0;
/// The launch node's `[+0x28]` when the pause menu opens the Settings app.
const ENTRY_FROM_PAUSE: u32 = 0xD174_B801;
/// Labels VISE gives to the rows it adds to the sidebar (256 in a row).
const VISE_ROW_LABELS: std::ops::RangeInclusive<u32> = 0x4C41_5251..=0x4C41_5350;
/// How long a press waits for its launch.
const PRESS_MS: u64 = 5_000;
/// A second launch of the same app this soon after ours is still ours.
const SAME_LAUNCH_MS: u64 = 1_000;

// Fork 12: what the page host's slots really are (the class at `0x062F_6D60`; the Settings app and the launch
// node have the same layout). +0x48 enters and builds the page; +0x50 says that the page is ready, microseconds
// later and with everything in place (it is not the way out that `SLOT_PAGE_HOST_EXIT` is called after); +0x60
// and +0x68 are the way out, +0x78 is another page covering this one and +0x80 this one back in sight.
const SLOT_PAGE_LEAVE_FORCED: u32 = 0x062F_6DC0;
const EXP_PAGE_LEAVE_FORCED: usize = 0x027D_2DF0;
const SLOT_PAGE_LEAVE: u32 = 0x062F_6DC8;
const EXP_PAGE_LEAVE: usize = 0x027D_2E70;
const SLOT_PAGE_COVERED: u32 = 0x062F_6DD8;
const EXP_PAGE_COVERED: usize = 0x027D_2F30;
const SLOT_PAGE_BACK: u32 = 0x062F_6DE0;
const EXP_PAGE_BACK: usize = 0x027D_2FB0;

// `UI` helpers (the title's own sibling clone sequence).
const RVA_RESOLVE_HASH: usize = 0x0001_9DA0;
const RVA_LOOKUP_UIVIEW: usize = 0x0169_DA90;
const RVA_AS_CONTAINER: usize = 0x0059_3240;
const RVA_CLONE_REGISTRY: usize = 0x0697_35F0;
const RVA_DEEP_CLONE: usize = 0x019D_49E0;
const RVA_INIT_WIDGET: usize = 0x0195_C2C0;
const RVA_ASSIGN_UNIQUE_ID: usize = 0x0066_BD60;
const RVA_INSERT_CHILD: usize = 0x0199_8580;
const RVA_DESTROY_WIDGET: usize = 0x006B_9A90;
const RVA_UITEXT_REFRESH: usize = 0x00B8_51E0;

// Vtables & hashes.
const VT_LIST_PANEL: usize = 0x0631_AD00;
const VT_SIDEBAR_BUTTON: usize = 0x0631_0470;
const VT_TEXT: usize = 0x061A_2C90;
const VT_FOCUSABLE_BEH: usize = 0x061B_9AE0;
const VT_BUTTON_ACTION_BEH: usize = 0x061B_ED90;
const PAUSE_LANDING_PAGE_KEY: u32 = 0xEC21_20BE;
const SIDEBAR_STACK_PANEL_ID: u32 = 0x2482_E34C;
const HASH_SETTINGS_LABEL: u32 = 0x2226_FB22;
const APP_HASH_SETTINGS_MENU: u32 = 0x7241_7E17;

// Our label (served by `the text lookup` hook) and our launch id (stamped into the clone's own
// launch data; never a real app's id).
const HASH_MODS: u32 = 0xBEBE_0007;
const APP_MODS: u32 = 0xBEBE_00A2;

/// The entries, top to bottom, directly below Settings: (label, launch id).
const ENTRIES: [(u32, u32); 1] = [(HASH_MODS, APP_MODS)];

/// Frames to keep trying per landing entry while the view is still being built.
const INJECT_MAX_TRIES: u32 = 240;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_TEXT_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAGE_HOST_ENTER: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAGE_HOST_EXIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_LAUNCH_NODE_EXEC: AtomicUsize = AtomicUsize::new(0);

/// Behaviour objects of our entry's subtree (and of stock Settings, for the log), collected right
/// after the entry is inserted; only compared, never dereferenced by the press hook.
const MAX_BEHS: usize = 48;
static ENTRY_BEHS: [[AtomicUsize; MAX_BEHS]; 1] = [const { [const { AtomicUsize::new(0) }; MAX_BEHS] }; 1];
static SETTINGS_BEHS: [AtomicUsize; MAX_BEHS] = [const { AtomicUsize::new(0) }; MAX_BEHS];
/// The button whose focus flag was last seen set while the landing page was up (0 none, 1 Mod
/// Settings, 2 stock Settings, 3 another button) and when (ms since start).
static LAST_FOCUS: AtomicU32 = AtomicU32::new(0);
/// The sidebar's focus group behaviour and the buttons (Mod Settings, then stock Settings), saved
/// at injection, read once when the landing page leaves (before the title tears it down).
static FOCUS_GROUP: AtomicUsize = AtomicUsize::new(0);
static BUTTONS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// The registry keys (`[w+0x80]`, `[w+0x84]`) of every widget in each button's subtree (Mod
/// Settings, stock Settings), taken at injection: plain numbers, so the launch-time comparison
/// never walks widgets that may be gone.
static KEYS: std::sync::Mutex<[Vec<(u32, u32)>; 2]> = std::sync::Mutex::new([Vec::new(), Vec::new()]);
/// Page-host calls logged (to learn the landing page's lifecycle), a few per run.
static HOST_LOGS: AtomicU32 = AtomicU32::new(0);
static LAST_FOCUS_MS: AtomicU64 = AtomicU64::new(0);
static CLOCK: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn now_ms() -> u64 {
    CLOCK.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}
/// Launches traced (call stack + focus flags), a few per run.
static LAUNCH_TRACES: AtomicU32 = AtomicU32::new(0);

static PAUSE_LANDING_ACTIVE: AtomicBool = AtomicBool::new(false);
static INJECT_DONE: AtomicBool = AtomicBool::new(false);
static INJECT_TRIES: AtomicU32 = AtomicU32::new(0);
/// Set for the rest of the run when the clone check finds a shared pointer (never insert again).
static INJECT_DISABLED: AtomicBool = AtomicBool::new(false);

/// Fork: `intimacy.pause_menu`, read once by `install`.
static MENU_ENABLED: AtomicBool = AtomicBool::new(false);
/// Fork: the chained menu is the one installed.
static CHAINED: AtomicBool = AtomicBool::new(false);
static ORIG_SELECTABLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_LAUNCH_RUN: AtomicUsize = AtomicUsize::new(0);
/// The press behaviours of our button and of every other sidebar button: only compared, and read
/// for the log while the game itself is using them. Kept until the next page brings its own: an address in
/// them says nothing by itself, the row it belongs to is looked up in the page at the press (`row_of`).
///
/// A button has more than one behaviour of that class (seen in the game on 22 December: two on every
/// clone), and Accept reaches one of them only. All of them count.
static MODS_ACCEPTS: [AtomicUsize; MAX_ACCEPTS] = [const { AtomicUsize::new(0) }; MAX_ACCEPTS];
const MAX_ACCEPTS: usize = 8;
const MAX_ROWS: usize = 160;
static OTHER_ACCEPTS: [AtomicUsize; MAX_ROWS] = [const { AtomicUsize::new(0) }; MAX_ROWS];
/// The label of the row each of `OTHER_ACCEPTS` belongs to, for the log.
static OTHER_LABELS: [AtomicU32; MAX_ROWS] = [const { AtomicU32::new(0) }; MAX_ROWS];
/// Presses that any row took since the landing page came up.
static PRESSES_SEEN: AtomicU32 = AtomicU32::new(0);
/// Lines about presses and launches written so far.
static PRESS_LOGS: AtomicU32 = AtomicU32::new(0);
const MAX_PRESS_LOGS: u32 = 200;
/// What the clones look like is written down once per run, not at every pause.
static CLONE_NOTED: AtomicBool = AtomicBool::new(false);
/// When our button was pressed (0 = no press waiting for its launch).
static MODS_PRESS: AtomicU64 = AtomicU64::new(0);
static ORIG_LEAVE: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
const LEAVE_NAMES: [&str; 4] = ["+0x60 leaves (forced)", "+0x68 leaves", "+0x78 is covered", "+0x80 is back"];
const BACK: usize = 3;
/// The landing page has left, or is covered, since its last setup.
static LEFT: AtomicBool = AtomicBool::new(true);
/// When it left with the focus on our row and no press of any row seen (0 = it did not).
static FOCUS_LEFT: AtomicU64 = AtomicU64::new(0);
/// When a launch was last taken as ours.
static OUR_LAUNCH: AtomicU64 = AtomicU64::new(0);

/// Fork: whether the menu is also installed next to other mods. Used at the next start.
pub fn menu_enabled() -> bool {
    MENU_ENABLED.load(Ordering::Acquire)
}

pub fn set_menu_enabled(on: bool) {
    MENU_ENABLED.store(on, Ordering::Release);
}

unsafe fn lookup_live_pause_view(base: usize) -> *mut c_void {
    type ResolveHash = unsafe extern "system" fn(u32, *mut u32);
    type LookupView = unsafe extern "system" fn(u32) -> *mut c_void;
    let resolve: ResolveHash = unsafe { std::mem::transmute(base + RVA_RESOLVE_HASH) };
    let lookup: LookupView = unsafe { std::mem::transmute(base + RVA_LOOKUP_UIVIEW) };
    let mut resolved = 0u32;
    unsafe { resolve(PAUSE_LANDING_PAGE_KEY, &mut resolved) };
    if resolved == 0 {
        return std::ptr::null_mut();
    }
    unsafe { lookup(resolved) }
}

/// Returns the container view of `widget` (`0x593240`, its argument or null).
unsafe fn as_container(base: usize, widget: *mut c_void) -> *mut c_void {
    if widget.is_null() {
        return std::ptr::null_mut();
    }
    type AsContainer = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    let f: AsContainer = unsafe { std::mem::transmute(base + RVA_AS_CONTAINER) };
    unsafe { f(widget) }
}

/// Returns `(child_count, children_ptr)` if `widget` is a `container`, else `None`.
unsafe fn container_children(base: usize, widget: *mut c_void) -> Option<(u32, *mut *mut c_void)> {
    let container = unsafe { as_container(base, widget) };
    if container.is_null() {
        return None;
    }
    let count = unsafe { *((container as usize + 0x16C) as *const u32) };
    let ptr = unsafe { *((container as usize + 0x170) as *const *mut *mut c_void) };
    if count == 0 || count > 256 || ptr.is_null() {
        return None;
    }
    Some((count, ptr))
}

/// Bounded search for the Pause Menu sidebar `list panel` (`vt == 0x0631_AD00`, id `0x2482_E34C`).
/// Checks the vtable before reading `+0x134` so smaller widget types are never over-read.
unsafe fn find_sidebar_stack_panel(base: usize, node: *mut c_void, depth: u32) -> *mut c_void {
    if node.is_null() || depth > 16 {
        return std::ptr::null_mut();
    }
    let vt = unsafe { *(node as *const usize) };
    if vt == base + VT_LIST_PANEL {
        let id = unsafe { *((node as usize + 0x134) as *const u32) };
        if id == SIDEBAR_STACK_PANEL_ID {
            return node;
        }
    }
    let Some((count, children)) = (unsafe { container_children(base, node) }) else {
        return std::ptr::null_mut();
    };
    for i in 0..count as usize {
        let found = unsafe { find_sidebar_stack_panel(base, *children.add(i), depth + 1) };
        if !found.is_null() {
            return found;
        }
    }
    std::ptr::null_mut()
}

/// Bounded search within ONE sidebar button's own subtree for its `text widget` (`vt == 0x061A_2C90`).
unsafe fn find_button_uitext(base: usize, node: *mut c_void, depth: u32) -> *mut c_void {
    if node.is_null() || depth > 8 {
        return std::ptr::null_mut();
    }
    let vt = unsafe { *(node as *const usize) };
    if vt == base + VT_TEXT {
        return node;
    }
    let Some((count, children)) = (unsafe { container_children(base, node) }) else {
        return std::ptr::null_mut();
    };
    for i in 0..count as usize {
        let found = unsafe { find_button_uitext(base, *children.add(i), depth + 1) };
        if !found.is_null() {
            return found;
        }
    }
    std::ptr::null_mut()
}

/// Fork: every press behaviour of a sidebar button, its children's too.
unsafe fn press_behaviours(base: usize, button: *mut c_void) -> Vec<usize> {
    let mut all = Vec::new();
    unsafe { collect_behaviours(base, button, 0, &mut all) };
    all.retain(|&b| unsafe { *(b as *const usize) } == base + VT_BUTTON_ACTION_BEH);
    all
}

/// The button-action and focus behaviours of a sidebar button (`[w+0x78]` = behaviour set:
/// `[set]` = array, `u16 [set+8]` = count), picked by exact vtable.
unsafe fn button_behaviours(base: usize, button: *mut c_void) -> (usize, usize) {
    let bset = unsafe { *((button as usize + 0x78) as *const *const c_void) };
    if bset.is_null() {
        return (0, 0);
    }
    let arr = unsafe { *(bset as *const *const usize) };
    let count = usize::from(unsafe { *((bset as usize + 8) as *const u16) }).min(16);
    if arr.is_null() {
        return (0, 0);
    }
    let (mut action, mut focus) = (0usize, 0usize);
    for i in 0..count {
        let b = unsafe { *arr.add(i) };
        if b == 0 {
            continue;
        }
        let vt = unsafe { *(b as *const usize) };
        if vt == base + VT_BUTTON_ACTION_BEH && action == 0 {
            action = b;
        } else if vt == base + VT_FOCUSABLE_BEH && focus == 0 {
            focus = b;
        }
    }
    (action, focus)
}

// Owned pointer fields freed by the widget destructors. A field shared between clone and source
// would be freed twice when the page is torn down. Measured 2026-12-06 from the destructors:
// widget 0x16a5250 (pointers +0x78 +0x90 +0xB8 +0xE8 +0xF0 +0xF8 +0x100 +0x140), container
// 0x5798e60 (pointers +0x160 +0x170 +0x1B0), text widget 0x22b73e0: owned pointers only +0x168 (freed,
// 0x118 bytes) and +0x1B8 (freed, 0x20 bytes); +0x190/+0x1B0 are its strings (handled by the
// caller). NOT owned: text widget +0x170/+0x180 are EMBEDDED objects whose first qword is a static
// vtable (dtor 0x52fa20 -> 0x52f3130 releases a ref-counted handle at +8), and +0x1C0 is a
// ref-counted handle (0x503e5c0: lock dec [p+8]); clone and source legitimately hold the same
// values there (the first run's check stopped on the +0x170 vtable).
const OWNED_WIDGET_FIELDS: [usize; 8] = [0x78, 0x90, 0xB8, 0xE8, 0xF0, 0xF8, 0x100, 0x140];
const OWNED_CONTAINER_FIELDS: [usize; 3] = [0x160, 0x170, 0x1B0];
const OWNED_TEXT_FIELDS: [usize; 2] = [0x168, 0x1B8];

/// Walks `src` and its detached `clone` together. Returns the first shared owned pointer as
/// `(depth, field offset)`. The text's own string pointers `+0x190`/`+0x1B0` are handled by the
/// caller (plain owned `char*`, cleared in the clone when shared). Registry keys `[+0x80]` that
/// equal the source's are cleared in the clone so it registers itself (h1 §2.3).
unsafe fn clone_alias_check(
    base: usize,
    src: *mut c_void,
    clone: *mut c_void,
    depth: u32,
) -> Option<(u32, usize)> {
    if src.is_null() || clone.is_null() || depth > 8 {
        return None;
    }
    let read = |p: *mut c_void, off: usize| unsafe { *((p as usize + off) as *const usize) };
    for off in OWNED_WIDGET_FIELDS {
        let v = read(clone, off);
        if v != 0 && v == read(src, off) {
            return Some((depth, off));
        }
    }
    let key = read(clone, 0x80);
    if key != 0 && key == read(src, 0x80) {
        unsafe { *((clone as usize + 0x80) as *mut usize) = 0 };
    }
    if let Some(hit) = unsafe { behaviour_alias_check(base, src, clone, depth) } {
        return Some(hit);
    }
    let src_vt = unsafe { *(src as *const usize) };
    let clone_vt = unsafe { *(clone as *const usize) };
    if src_vt != clone_vt {
        return Some((depth, 0));
    }
    for &(off, count_at) in widget_class_fields(base, src_vt) {
        let v = read(clone, off);
        if v != 0 && v == read(src, off) {
            unsafe { empty_field(clone, off, count_at) };
            tracing::info!(
                depth,
                vt = format_args!("{:#x}", src_vt.wrapping_sub(base)),
                field = format_args!("{off:#x}"),
                "pause_menu: clone widget shared an owned field with Settings; the clone's is now its own (empty)"
            );
        }
    }
    if src_vt == base + VT_TEXT {
        for off in OWNED_TEXT_FIELDS {
            let v = read(clone, off);
            if v != 0 && v == read(src, off) {
                return Some((depth, off));
            }
        }
        return None;
    }
    let sc = unsafe { as_container(base, src) };
    let cc = unsafe { as_container(base, clone) };
    if sc.is_null() || cc.is_null() {
        return None;
    }
    for off in OWNED_CONTAINER_FIELDS {
        let v = read(cc, off);
        if v != 0 && v == read(sc, off) {
            return Some((depth, off));
        }
    }
    let (Some((sn, sp)), Some((cn, cp))) =
        (unsafe { container_children(base, src) }, unsafe { container_children(base, clone) })
    else {
        return None;
    };
    for i in 0..sn.min(cn) as usize {
        if let Some(hit) =
            unsafe { clone_alias_check(base, *sp.add(i), *cp.add(i), depth + 1) }
        {
            return Some(hit);
        }
    }
    None
}

/// What each behaviour class on a sidebar button frees in its destructor (measured 2026-12-06
/// from the vtables' slot 0): a field the clone shares with stock Settings would be freed twice
/// when the pause page is torn down, damaging the title's small-object pool (the crashes of 12-06
/// 14:41 and 14:49 followed exactly that pattern). `Clear`: a plain buffer whose free skips null
/// (`0x4fb0750` / a tested pointer), so the clone's copy is cleared; `Reject`: a node, array or
/// list link, so a shared one drops the clone.
#[derive(Clone, Copy)]
enum Owned {
    Clear,
    Reject,
}
const OWNED_BEHAVIOUR_FIELDS: &[(usize, &[(usize, Owned)])] = &[
    // Press behaviour, dtor 0x232c4d0: +0x80 free; +0x60/+0x68/+0x70 virtual delete.
    (0x061B_ED90, &[(0x80, Owned::Clear), (0x60, Owned::Reject), (0x68, Owned::Reject), (0x70, Owned::Reject)]),
    // dtor 0x234cd80: +0x1c0 and +0x80 free; +0xb8 unlinked from a list (lock cmpxchg).
    (0x061B_D1E0, &[(0x80, Owned::Clear), (0x1C0, Owned::Clear), (0xB8, Owned::Reject)]),
    // dtor 0x22faa60 -> 0x22fa550: +0x50 freed when non-null.
    (0x061B_0380, &[(0x50, Owned::Clear)]),
    // dtor 0x22fc200 -> 0x22fc230: +0x70 an array of objects (each deleted), count at +0x78.
    (0x061A_9EF0, &[(0x70, Owned::Reject)]),
    // dtor 0x234f2e0: +0x150 free.
    (0x061B_3B00, &[(0x150, Owned::Clear)]),
];

/// Widget classes inside the Settings button (logged 12-06 14:58) and the fields their own
/// destructors free beyond the generic widget / container / text widget ones (measured from slot 0):
/// 0x63100A0 (dtor 0x2a43b80): arrays +0x1C8 (count +0x1C0) and +0x1D8 (count +0x1D0);
/// 0x61A0F90 (dtor 0x22bf500 -> 0x22bf480): +0x178, then 0x22b9b60: +0x170, +0x168;
/// 0x61A7660 (dtor 0x22cbb30 -> 0x22b9b60): +0x170, +0x168. 0x619DBA0 frees nothing of its own.
/// Run of 12-06 15:05 (check in reject mode): the clone's 0x63100A0 SHARED its +0x1C8 array with
/// Settings (deep clone copies the array's address, not the array) -> freed twice at teardown, the
/// crash. Every free above skips null, so a shared field is given back as EMPTY in the clone:
/// pointer 0, and for the two arrays their count and capacity dwords 0 too (`(field, count)`,
/// count 0 = no count field). The clone then frees nothing of Settings'.
const OWNED_WIDGET_CLASS_FIELDS: &[(usize, &[(usize, usize)])] = &[
    (0x0631_00A0, &[(0x1C8, 0x1C0), (0x1D8, 0x1D0)]),
    (0x061A_0F90, &[(0x178, 0), (0x170, 0), (0x168, 0)]),
    (0x061A_7660, &[(0x170, 0), (0x168, 0)]),
];

fn widget_class_fields(base: usize, vt: usize) -> &'static [(usize, usize)] {
    OWNED_WIDGET_CLASS_FIELDS.iter().find(|(v, _)| base + v == vt).map_or(&[], |(_, f)| *f)
}

/// Empties a shared owned field of a widget: pointer 0 and, for an array, count + capacity 0.
unsafe fn empty_field(node: *mut c_void, off: usize, count_at: usize) {
    unsafe { *((node as usize + off) as *mut usize) = 0 };
    if count_at != 0 {
        unsafe { *((node as usize + count_at) as *mut u64) = 0 };
    }
}

fn owned_fields(base: usize, vt: usize) -> &'static [(usize, Owned)] {
    OWNED_BEHAVIOUR_FIELDS.iter().find(|(v, _)| base + v == vt).map_or(&[], |(_, f)| *f)
}

/// Compares the behaviour objects of `clone` with stock's, pairwise (same place in the set, same
/// vtable). A shared press-behaviour buffer (`+0x80`) is cleared in the clone (its destructor
/// skips a null one); a shared node aborts the clone. Any other shared heap pointer in the first
/// 0x100 bytes of a behaviour is logged (evidence, no change).
unsafe fn behaviour_alias_check(base: usize, src: *mut c_void, clone: *mut c_void, depth: u32) -> Option<(u32, usize)> {
    let mut sb = Vec::new();
    let mut cb = Vec::new();
    unsafe { collect_own_behaviours(src, &mut sb) };
    unsafe { collect_own_behaviours(clone, &mut cb) };
    if sb.len() != cb.len() {
        tracing::warn!(depth, stock = sb.len(), clone = cb.len(), "pause_menu: clone has a different behaviour count");
        return None;
    }
    let image = base..base + 0x0B00_0000;
    for (&s, &c) in sb.iter().zip(&cb) {
        if s == c {
            tracing::warn!(depth, beh = format_args!("{s:#x}"), "pause_menu: clone SHARES a behaviour object with Settings");
            return Some((depth, 0x78));
        }
        let svt = unsafe { *(s as *const usize) };
        let cvt = unsafe { *(c as *const usize) };
        if svt != cvt {
            continue;
        }
        let read = |p: usize, off: usize| unsafe { *((p + off) as *const usize) };
        for &(off, policy) in owned_fields(base, svt) {
            let v = read(c, off);
            if v == 0 || v != read(s, off) {
                continue;
            }
            match policy {
                Owned::Clear => {
                    unsafe { *((c + off) as *mut usize) = 0 };
                    tracing::warn!(
                        depth,
                        vt = format_args!("{:#x}", svt.wrapping_sub(base)),
                        field = format_args!("{off:#x}"),
                        "pause_menu: clone behaviour shared an owned buffer with Settings; cleared in the clone"
                    );
                }
                Owned::Reject => {
                    tracing::warn!(
                        depth,
                        vt = format_args!("{:#x}", svt.wrapping_sub(base)),
                        field = format_args!("{off:#x}"),
                        "pause_menu: clone behaviour shares an owned node with Settings; entry not added"
                    );
                    return Some((depth, off));
                }
            }
        }
        if CLONE_NOTED.load(Ordering::Acquire) {
            continue;
        }
        for off in (0x30..0x100).step_by(8) {
            let v = read(c, off);
            if v != 0 && v == read(s, off) && v % 8 == 0 && v >= 0x1_0000_0000 && v < 0x8_0000_0000 && !image.contains(&v) {
                tracing::info!(
                    depth,
                    vt = format_args!("{:#x}", svt.wrapping_sub(base)),
                    field = format_args!("{off:#x}"),
                    value = format_args!("{v:#x}"),
                    "pause_menu: clone behaviour field equal to Settings' (shared heap pointer?)"
                );
            }
        }
    }
    None
}

/// Clones stock Settings once, relabels it, checks it, and inserts it at `dst_idx`.
/// Returns the inserted clone, or null (the clone is destroyed on every failure).
unsafe fn clone_settings_button(
    base: usize,
    stack_panel: *mut c_void,
    settings_btn: *mut c_void,
    settings_text: *mut c_void,
    label_hash: u32,
    dst_idx: u32,
) -> *mut c_void {
    type GetCloneDesc = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type DeepCloneFn =
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void, *mut c_void) -> u8;
    type InitWidgetFn = unsafe extern "system" fn(*mut c_void);
    type AssignIdFn = unsafe extern "system" fn(*mut c_void, *mut c_void, u32);
    type InsertChildFn = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> u8;
    type DestroyWidget = unsafe extern "system" fn(*mut c_void);
    type RefreshText = unsafe extern "system" fn(*mut c_void) -> u8;
    type SetFocused = unsafe extern "system" fn(*mut c_void, u8) -> u8;

    let btn_vt = unsafe { *(settings_btn as *const *const usize) };
    if btn_vt.is_null() {
        return std::ptr::null_mut();
    }
    let get_clone_desc: GetCloneDesc = unsafe { std::mem::transmute(*btn_vt.add(2)) };
    let clone_desc = unsafe { get_clone_desc(settings_btn) };
    let clone_registry = unsafe { *((base + RVA_CLONE_REGISTRY) as *const *mut c_void) };
    if clone_desc.is_null() || clone_registry.is_null() {
        return std::ptr::null_mut();
    }
    let deep_clone: DeepCloneFn = unsafe { std::mem::transmute(base + RVA_DEEP_CLONE) };
    let init_widget: InitWidgetFn = unsafe { std::mem::transmute(base + RVA_INIT_WIDGET) };
    let assign_unique_id: AssignIdFn =
        unsafe { std::mem::transmute(base + RVA_ASSIGN_UNIQUE_ID) };
    let insert_child: InsertChildFn = unsafe { std::mem::transmute(base + RVA_INSERT_CHILD) };
    let destroy_widget: DestroyWidget = unsafe { std::mem::transmute(base + RVA_DESTROY_WIDGET) };
    let refresh_text: RefreshText = unsafe { std::mem::transmute(base + RVA_UITEXT_REFRESH) };

    // The same sequence as the title's own sibling clone `0x2a37a00` (minus its list-item step).
    let mut cloned: *mut c_void = std::ptr::null_mut();
    let ok = unsafe { deep_clone(settings_btn, clone_desc, &mut cloned, clone_registry) };
    if ok == 0 || cloned.is_null() {
        tracing::warn!("pc_settings: deep clone of the Settings button failed");
        return std::ptr::null_mut();
    }
    unsafe { init_widget(cloned) };

    let cloned_text = unsafe { find_button_uitext(base, cloned, 0) };
    if cloned_text.is_null() {
        tracing::warn!("pc_settings: cloned button has no text widget; destroying clone");
        unsafe { destroy_widget(cloned) };
        return std::ptr::null_mut();
    }

    unsafe {
        // The text's own string pointers: never share the Settings button's; `+0x190` null so
        // the GXT hash at `+0x198` is used (`0x00B8_53F0`).
        let orig_190 = *((settings_text as usize + 0x190) as *const usize);
        let orig_1b0 = *((settings_text as usize + 0x1B0) as *const usize);
        let c190 = (cloned_text as usize + 0x190) as *mut usize;
        let c1b0 = (cloned_text as usize + 0x1B0) as *mut usize;
        if c190.read() != 0 && (c190.read() == orig_190 || orig_190 == 0) {
            c190.write(0);
        }
        if c1b0.read() != 0 && c1b0.read() == orig_1b0 {
            c1b0.write(0);
        }
    }

    // F3: no other owned pointer may be shared with the live Settings button.
    let shared = unsafe { clone_alias_check(base, settings_btn, cloned, 0) };
    CLONE_NOTED.store(true, Ordering::Release);
    if let Some((depth, off)) = shared {
        tracing::warn!(
            depth,
            field = format_args!("{off:#x}"),
            "pc_settings: clone shares an owned pointer with Settings; entry NOT added (disabled for this run)"
        );
        // Zero every shared field in the clone so destroying it cannot free Settings' memory.
        unsafe { destroy_after_unshare(base, settings_btn, cloned) };
        INJECT_DISABLED.store(true, Ordering::Release);
        return std::ptr::null_mut();
    }

    unsafe {
        *((cloned_text as usize + 0x198) as *mut u32) = label_hash;
    }
    let Some((count_now, _)) = (unsafe { container_children(base, stack_panel) }) else {
        unsafe { destroy_widget(cloned) };
        return std::ptr::null_mut();
    };
    unsafe { assign_unique_id(stack_panel, cloned, count_now) };
    let inserted = unsafe { insert_child(stack_panel, cloned, dst_idx as i32) };
    if inserted == 0 {
        tracing::warn!("pc_settings: child insert failed; destroying clone");
        unsafe { destroy_widget(cloned) };
        return std::ptr::null_mut();
    }
    let _ = unsafe { refresh_text(cloned_text) };

    // F4: a focus flag copied from Settings is cleared through the title's own SetFocused,
    // now that the clone is attached (the focus manager's bookkeeping stays right).
    let (_, focus) = unsafe { button_behaviours(base, cloned) };
    if focus != 0 && unsafe { *((focus + 0x40) as *const u8) } != 0 {
        let set_focused: SetFocused = unsafe { std::mem::transmute(base + RVA_FOCUSABLE_SET_FOCUSED) };
        let _ = unsafe { set_focused(focus as *mut c_void, 0) };
    }
    cloned
}

/// After a failed alias check: zero every owned field of the clone that equals the source's,
/// over the whole subtree, then destroy the clone (so nothing of Settings is freed).
unsafe fn destroy_after_unshare(base: usize, src: *mut c_void, clone: *mut c_void) {
    unsafe fn unshare(base: usize, src: *mut c_void, clone: *mut c_void, depth: u32) {
        if src.is_null() || clone.is_null() || depth > 8 {
            return;
        }
        let zero_if_shared = |s: *mut c_void, c: *mut c_void, off: usize| unsafe {
            let cp = (c as usize + off) as *mut usize;
            if cp.read() != 0 && cp.read() == *((s as usize + off) as *const usize) {
                cp.write(0);
            }
        };
        for off in OWNED_WIDGET_FIELDS {
            zero_if_shared(src, clone, off);
        }
        let node_vt = unsafe { *(clone as *const usize) };
        if node_vt == unsafe { *(src as *const usize) } {
            for &(off, count_at) in widget_class_fields(base, node_vt) {
                let (c, sv) = unsafe { (*((clone as usize + off) as *const usize), *((src as usize + off) as *const usize)) };
                if c != 0 && c == sv {
                    unsafe { empty_field(clone, off, count_at) };
                }
            }
        }
        // Behaviours: a behaviour object shared with Settings is dropped from the clone's set; a
        // shared press-behaviour node or buffer is cleared in the clone's behaviour.
        let (cset, sset) = unsafe { (*((clone as usize + 0x78) as *const usize), *((src as usize + 0x78) as *const usize)) };
        if cset != 0 && sset != 0 && cset != sset {
            let (carr, sarr) = unsafe { (*(cset as *const usize), *(sset as *const usize)) };
            let n = usize::from(unsafe { *((cset + 8) as *const u16) }).min(usize::from(unsafe { *((sset + 8) as *const u16) })).min(16);
            if carr != 0 && sarr != 0 && carr != sarr {
                for i in 0..n {
                    let (c, sb) = unsafe { (*((carr + i * 8) as *const usize), *((sarr + i * 8) as *const usize)) };
                    if c == 0 {
                        continue;
                    }
                    if c == sb {
                        unsafe { *((carr + i * 8) as *mut usize) = 0 };
                        continue;
                    }
                    let cvt = unsafe { *(c as *const usize) };
                    if sb != 0 && unsafe { *(sb as *const usize) } == cvt {
                        for &(off, _) in owned_fields(base, cvt) {
                            let cp = (c + off) as *mut usize;
                            if unsafe { cp.read() } != 0 && unsafe { cp.read() } == unsafe { *((sb + off) as *const usize) } {
                                unsafe { cp.write(0) };
                            }
                        }
                    }
                }
            }
        }
        let src_vt = unsafe { *(src as *const usize) };
        if src_vt == base + VT_TEXT {
            for off in OWNED_TEXT_FIELDS {
                zero_if_shared(src, clone, off);
            }
            return;
        }
        let sc = unsafe { as_container(base, src) };
        let cc = unsafe { as_container(base, clone) };
        if sc.is_null() || cc.is_null() {
            return;
        }
        let kids = (unsafe { container_children(base, src) }, unsafe { container_children(base, clone) });
        if let (Some((sn, sp)), Some((cn, cp))) = kids {
            for i in 0..sn.min(cn) as usize {
                unsafe { unshare(base, *sp.add(i), *cp.add(i), depth + 1) };
            }
        }
        for off in OWNED_CONTAINER_FIELDS {
            zero_if_shared(sc, cc, off);
        }
    }
    unsafe { unshare(base, src, clone, 0) };
    type DestroyWidget = unsafe extern "system" fn(*mut c_void);
    let destroy_widget: DestroyWidget = unsafe { std::mem::transmute(base + RVA_DESTROY_WIDGET) };
    unsafe { destroy_widget(clone) };
}


/// Every behaviour object of `node`'s subtree (`[w+0x78]` = behaviour set: `[set]` array,
/// `u16 [set+8]` count), in order, at most `out.len()`.
unsafe fn collect_behaviours(base: usize, node: *mut c_void, depth: u32, out: &mut Vec<usize>) {
    if node.is_null() || depth > 8 || out.len() >= MAX_BEHS {
        return;
    }
    let bset = unsafe { *((node as usize + 0x78) as *const usize) };
    if bset != 0 {
        let arr = unsafe { *(bset as *const usize) };
        let count = usize::from(unsafe { *((bset + 8) as *const u16) }).min(16);
        if arr != 0 {
            for i in 0..count {
                let b = unsafe { *((arr + i * 8) as *const usize) };
                if b != 0 && out.len() < MAX_BEHS && !out.contains(&b) {
                    out.push(b);
                }
            }
        }
    }
    if let Some((n, kids)) = unsafe { container_children(base, node) } {
        for i in 0..n as usize {
            unsafe { collect_behaviours(base, *kids.add(i), depth + 1, out) };
        }
    }
}

/// The behaviour objects of one widget itself (not its children).
unsafe fn collect_own_behaviours(node: *mut c_void, out: &mut Vec<usize>) {
    let bset = unsafe { *((node as usize + 0x78) as *const usize) };
    if bset == 0 {
        return;
    }
    let arr = unsafe { *(bset as *const usize) };
    let count = usize::from(unsafe { *((bset + 8) as *const u16) }).min(16);
    if arr == 0 {
        return;
    }
    for i in 0..count {
        let b = unsafe { *((arr + i * 8) as *const usize) };
        if b != 0 {
            out.push(b);
        }
    }
}

/// The widget classes (vtable offsets) of `node`'s subtree, by depth, for the log.
unsafe fn subtree_classes(base: usize, node: *mut c_void, depth: u32, out: &mut Vec<String>) {
    if node.is_null() || depth > 8 || out.len() >= 32 {
        return;
    }
    let vt = unsafe { *(node as *const usize) }.wrapping_sub(base);
    out.push(format!("d{depth}:{vt:#x}"));
    if let Some((n, kids)) = unsafe { container_children(base, node) } {
        for i in 0..n as usize {
            unsafe { subtree_classes(base, *kids.add(i), depth + 1, out) };
        }
    }
}

/// The registry keys of every widget in `node`'s subtree (keys of 0 skipped).
unsafe fn collect_keys(base: usize, node: *mut c_void, depth: u32, out: &mut Vec<(u32, u32)>) {
    if node.is_null() || depth > 8 || out.len() >= 64 {
        return;
    }
    let a = unsafe { *((node as usize + 0x80) as *const u32) };
    let b = unsafe { *((node as usize + 0x84) as *const u32) };
    if a != 0 {
        out.push((a, b));
    }
    if let Some((n, kids)) = unsafe { container_children(base, node) } {
        for i in 0..n as usize {
            unsafe { collect_keys(base, *kids.add(i), depth + 1, out) };
        }
    }
}

/// Reads the sidebar's focused-child path from its focus group and turns it into the widget key
/// with the title's own pure function; then finds which saved button holds that key.
/// Returns (focus code as `LAST_FOCUS`, the path's ids for the log).
unsafe fn focused_button(base: usize) -> (u32, String) {
    let group = FOCUS_GROUP.load(Ordering::Acquire);
    if group == 0 || unsafe { *(group as *const usize) } != base + VT_SP_FOCUS_GROUP {
        return (0, "no focus group".into());
    }
    let path = unsafe { *((group + 0x78) as *const usize) };
    let count = unsafe { *((group + 0x80) as *const usize) };
    if path == 0 || count == 0 || count > 32 {
        return (0, format!("path {path:#x} count {count}"));
    }
    let ids: Vec<String> = (0..count).map(|i| format!("{:#x}", unsafe { *((path + i * 4) as *const u32) })).collect();
    type PathKey = unsafe extern "system" fn(usize, usize, *mut [u32; 2]);
    let path_key: PathKey = unsafe { std::mem::transmute(base + RVA_PATH_KEY) };
    let mut key = [0u32; 2];
    unsafe { path_key(path, count, &mut key) };
    let key = (key[0], key[1]);
    let keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    for (k, code) in [(0usize, 1u32), (1, 2)] {
        if keys[k].contains(&key) {
            return (code, format!("path [{}] key {:#x}/{:#x}", ids.join(" "), key.0, key.1));
        }
    }
    (3, format!("path [{}] key {:#x}/{:#x} (mods {:?}, settings {:?})", ids.join(" "), key.0, key.1, keys[0], keys[1]))
}

fn store_behaviours(slots: &[AtomicUsize; MAX_BEHS], list: &[usize]) {
    for (i, slot) in slots.iter().enumerate() {
        slot.store(list.get(i).copied().unwrap_or(0), Ordering::Release);
    }
}

fn clear_behaviours() {
    for set in &ENTRY_BEHS {
        store_behaviours(set, &[]);
    }
    store_behaviours(&SETTINGS_BEHS, &[]);
}

/// One injection attempt on the live landing view. Returns true when done (inserted, already
/// present, or given up for good), false to try again next frame.
unsafe fn inject_entries(base: usize) -> bool {
    let view = unsafe { lookup_live_pause_view(base) };
    if view.is_null() {
        return false;
    }
    let stack_panel = unsafe { find_sidebar_stack_panel(base, view, 0) };
    if stack_panel.is_null() {
        return false;
    }
    let Some((count, children)) = (unsafe { container_children(base, stack_panel) }) else {
        return false;
    };
    let mut settings: Option<(u32, *mut c_void, *mut c_void)> = None;
    let mut present = [std::ptr::null_mut::<c_void>(); ENTRIES.len()];
    let chained = CHAINED.load(Ordering::Acquire);
    let (mut last_vise, mut vise_rows) = (None, 0u32);
    let mut others: Vec<(usize, u32)> = Vec::new();
    for i in 0..count as usize {
        let child = unsafe { *children.add(i) };
        if child.is_null() || unsafe { *(child as *const usize) } != base + VT_SIDEBAR_BUTTON {
            continue;
        }
        let text = unsafe { find_button_uitext(base, child, 0) };
        if text.is_null() {
            continue;
        }
        let label = unsafe { *((text as usize + 0x198) as *const u32) };
        if label == HASH_SETTINGS_LABEL {
            settings = Some((i as u32, child, text));
        }
        if VISE_ROW_LABELS.contains(&label) {
            last_vise = Some(i as u32);
            vise_rows += 1;
        }
        for (k, (hash, _)) in ENTRIES.iter().enumerate() {
            if label == *hash {
                present[k] = child;
            }
        }
        if chained && label != HASH_MODS {
            others.extend(unsafe { press_behaviours(base, child) }.into_iter().map(|b| (b, label)));
        }
    }
    let Some((settings_idx, settings_btn, settings_text)) = settings else {
        return false;
    };
    if chained {
        // VISE finds its rows again by their place after Settings, so ours goes behind them.
        let at = settings_idx.max(last_vise.unwrap_or(0)) + 1;
        unsafe { bind_button(base, stack_panel, settings_btn, settings_text, present[0], at, vise_rows, &others) };
        return true;
    }
    // The sidebar's focus group behaviour (the list panel's own behaviour set, exact vtable).
    let mut panel_behs = Vec::new();
    unsafe { collect_own_behaviours(stack_panel, &mut panel_behs) };
    let group = panel_behs.iter().copied().find(|&b| unsafe { *(b as *const usize) } == base + VT_SP_FOCUS_GROUP).unwrap_or(0);
    FOCUS_GROUP.store(group, Ordering::Release);
    BUTTONS[1].store(settings_btn as usize, Ordering::Release);
    let mut settings_behs = Vec::new();
    unsafe { collect_behaviours(base, settings_btn, 0, &mut settings_behs) };
    store_behaviours(&SETTINGS_BEHS, &settings_behs);
    BUTTONS[0].store(0, Ordering::Release);
    let mut slot = settings_idx + 1;
    let mut added = 0u32;
    let mut counts = [0usize; 1];
    for (k, (hash, app)) in ENTRIES.iter().enumerate() {
        if *app == APP_MODS && switches::groups().is_empty() {
            continue;
        }
        let button = if !present[k].is_null() {
            present[k]
        } else {
            if INJECT_DISABLED.load(Ordering::Acquire) {
                break;
            }
            let b = unsafe { clone_settings_button(base, stack_panel, settings_btn, settings_text, *hash, slot) };
            if b.is_null() {
                break;
            }
            added += 1;
            b
        };
        BUTTONS[k].store(button as usize, Ordering::Release);
        let mut behs = Vec::new();
        unsafe { collect_behaviours(base, button, 0, &mut behs) };
        // A behaviour shared with stock Settings would route Settings' presses to us: drop it.
        behs.retain(|b| !settings_behs.contains(b));
        counts[k] = behs.len();
        store_behaviours(&ENTRY_BEHS[k], &behs);
        slot += 1;
    }
    LAST_FOCUS.store(0, Ordering::Release);
    {
        let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        for (k, slot) in keys.iter_mut().enumerate() {
            slot.clear();
            let button = BUTTONS[k].load(Ordering::Acquire);
            if button != 0 {
                unsafe { collect_keys(base, button as *mut c_void, 0, slot) };
            }
        }
    }
    let key_counts = {
        let keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
        (keys[0].len(), keys[1].len())
    };
    {
        let mut classes = Vec::new();
        unsafe { subtree_classes(base, settings_btn, 0, &mut classes) };
        tracing::info!(widgets = %classes.join(" "), "pause_menu: widget classes inside the Settings button (and its copies)");
    }
    let focusables = |set: &[AtomicUsize; MAX_BEHS]| focus_flags(base, set).2;
    tracing::info!(
        added,
        settings_idx,
        focusable = ?(focusables(&ENTRY_BEHS[0]), focusables(&SETTINGS_BEHS)),
        focus_group = format_args!("{group:#x}"),
        keys = ?key_counts,
        settings_behaviours = settings_behs.len(),
        mod_entry_behaviours = counts[0],
        "pause_menu: Mod Settings entry ready below Settings"
    );
    true
}

/// Fork, chained menu: adds our button at `at` unless it is there, and learns the press behaviours.
#[allow(clippy::too_many_arguments)]
unsafe fn bind_button(
    base: usize,
    stack_panel: *mut c_void,
    settings_btn: *mut c_void,
    settings_text: *mut c_void,
    present: *mut c_void,
    at: u32,
    vise_rows: u32,
    others: &[(usize, u32)],
) {
    let mut button = present;
    if button.is_null() {
        if switches::groups().is_empty() || INJECT_DISABLED.load(Ordering::Acquire) {
            return;
        }
        button = unsafe { clone_settings_button(base, stack_panel, settings_btn, settings_text, HASH_MODS, at) };
        if button.is_null() {
            return;
        }
    }
    let mut ours = unsafe { press_behaviours(base, button) };
    let found = ours.len();
    // One that another row has too would take that row's presses.
    ours.retain(|b| !others.iter().any(|o| o.0 == *b));
    ours.truncate(MAX_ACCEPTS);
    for i in 0..MAX_ROWS {
        // Not one row's behaviour with another row's label.
        OTHER_ACCEPTS[i].store(0, Ordering::Release);
        OTHER_LABELS[i].store(others.get(i).map_or(0, |o| o.1), Ordering::Release);
        OTHER_ACCEPTS[i].store(others.get(i).map_or(0, |o| o.0), Ordering::Release);
    }
    // The same page asked again keeps its press; a new one, also at the addresses of the last, starts clean.
    let same = !LEFT.swap(false, Ordering::AcqRel) && ours.first().is_some_and(|&b| b == MODS_ACCEPTS[0].load(Ordering::Acquire));
    if !same {
        MODS_PRESS.store(0, Ordering::Release);
        FOCUS_LEFT.store(0, Ordering::Release);
        PRESSES_SEEN.store(0, Ordering::Release);
    }
    for (i, slot) in MODS_ACCEPTS.iter().enumerate() {
        slot.store(ours.get(i).copied().unwrap_or(0), Ordering::Release);
    }
    // For when no press is seen at all: what the sidebar has the focus on when it closes.
    unsafe { note_focus(base, stack_panel, settings_btn, button) };
    if same {
        return;
    }
    if ours.is_empty() {
        tracing::warn!(found, "pause_menu: the Mod Settings button has no press of its own; only the sidebar's focus can tell it");
        return;
    }
    tracing::info!(
        row = at,
        vise_rows,
        presses = ours.len(),
        found,
        other_presses = others.len(),
        focus_group = FOCUS_GROUP.load(Ordering::Acquire) != 0,
        "pause_menu: Mod Settings button ready after the other settings rows"
    );
}

/// Fork: learns what `focused_button` needs to tell our row from the others.
unsafe fn note_focus(base: usize, stack_panel: *mut c_void, settings_btn: *mut c_void, button: *mut c_void) {
    let mut panel = Vec::new();
    unsafe { collect_own_behaviours(stack_panel, &mut panel) };
    FOCUS_GROUP.store(focus_group_of(base, panel), Ordering::Release);
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    for (slot, b) in keys.iter_mut().zip([button, settings_btn]) {
        slot.clear();
        unsafe { collect_keys(base, b, 0, slot) };
    }
    // A key both have tells nothing.
    let [ours, stock] = &mut *keys;
    ours.retain(|k| !stock.contains(k));
}

fn focus_group_of(base: usize, behaviours: Vec<usize>) -> usize {
    behaviours.into_iter().find(|&b| unsafe { *(b as *const usize) } == base + VT_SP_FOCUS_GROUP).unwrap_or(0)
}

/// Fork: the row the sidebar has the focus on, in the page as it is now. None = the page is not there.
unsafe fn focus_now(base: usize) -> Option<(u32, String)> {
    let view = unsafe { lookup_live_pause_view(base) };
    let panel = unsafe { find_sidebar_stack_panel(base, view, 0) };
    if panel.is_null() {
        return None;
    }
    let mut own = Vec::new();
    unsafe { collect_own_behaviours(panel, &mut own) };
    FOCUS_GROUP.store(focus_group_of(base, own), Ordering::Release);
    Some(unsafe { focused_button(base) })
}

/// Fork: whose press behaviour an address is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Row {
    /// There is no landing page to look in.
    NoPage,
    /// The page has no row with it.
    None,
    Labelled(u32),
}

/// Fork: looks the behaviour up in the page as it is now, so an address used again by another button is that one's.
unsafe fn row_of(base: usize, behaviour: usize) -> Row {
    let view = unsafe { lookup_live_pause_view(base) };
    let panel = unsafe { find_sidebar_stack_panel(base, view, 0) };
    if panel.is_null() {
        return Row::NoPage;
    }
    let Some((count, children)) = (unsafe { container_children(base, panel) }) else { return Row::None };
    for i in 0..count as usize {
        let child = unsafe { *children.add(i) };
        if child.is_null()
            || unsafe { *(child as *const usize) } != base + VT_SIDEBAR_BUTTON
            || !unsafe { press_behaviours(base, child) }.contains(&behaviour)
        {
            continue;
        }
        let text = unsafe { find_button_uitext(base, child, 0) };
        return Row::Labelled(if text.is_null() { 0 } else { unsafe { *((text as usize + 0x198) as *const u32) } });
    }
    Row::None
}

const FOCUS_NAMES: [&str; 4] = ["none", "Mod Settings", "stock Settings", "another row"];

/// Fork: the landing page leaves or is covered. If no row took a press that was seen, the row in focus is the one
/// that was used, if any was: kept for a launch right after. Nothing here takes a press away.
unsafe fn note_leave(which: usize) {
    if which == BACK {
        // The same rows again, and a new choice.
        MODS_PRESS.store(0, Ordering::Release);
        FOCUS_LEFT.store(0, Ordering::Release);
        PRESSES_SEEN.store(0, Ordering::Release);
        LEFT.store(false, Ordering::Release);
        if press_log() {
            tracing::info!(slot = LEAVE_NAMES[which], "pause_menu: the landing page is in sight again");
        }
        return;
    }
    let seen = PRESSES_SEEN.load(Ordering::Acquire);
    let focus = unsafe { focus_now(IMAGE_BASE.load(Ordering::Acquire)) };
    if seen == 0 && focus.as_ref().is_some_and(|f| f.0 == 1) {
        FOCUS_LEFT.store(now_ms().max(1), Ordering::Release);
    }
    LEFT.store(true, Ordering::Release);
    INJECT_TRIES.store(0, Ordering::Release);
    if press_log() {
        let (code, detail) = focus.unwrap_or((0, "the page is not there".into()));
        tracing::info!(
            slot = LEAVE_NAMES[which],
            presses_seen = seen,
            our_press_waiting = MODS_PRESS.load(Ordering::Acquire) != 0,
            focus = FOCUS_NAMES[code as usize],
            detail = %detail,
            "pause_menu: the landing page goes"
        );
    }
}

fn press_log() -> bool {
    PRESS_LOGS.fetch_add(1, Ordering::AcqRel) < MAX_PRESS_LOGS
}

/// Texts mods serve through the game's own text lookup: their own label hashes, or a stock key a mod overrides for
/// a while (e.g. a prompt). Set with [`set_label`]; read without waiting by the lookup hook.
static LABELS: std::sync::Mutex<Vec<(u32, &'static std::ffi::CStr)>> = std::sync::Mutex::new(Vec::new());

/// Dynamic UTF-8 texts (e.g. live radio station / song / artist names), stored in a fixed static ring buffer so
/// pointers handed to the game's UI stay valid across many updates with zero heap leaks or use-after-free.
const DYN_RING_SLOTS: usize = 64;
const DYN_BUF_LEN: usize = 256;

struct DynRing {
    ring: Box<[[u8; DYN_BUF_LEN]; DYN_RING_SLOTS]>,
    next: usize,
    entries: Vec<(u32, *const c_char)>,
}

// SAFETY: pointers in `entries` always point into the leaked/heap-pinned `ring` buffer which lives for `'static`.
unsafe impl Send for DynRing {}

static DYN_LABELS: std::sync::OnceLock<std::sync::Mutex<DynRing>> = std::sync::OnceLock::new();

fn dyn_labels() -> &'static std::sync::Mutex<DynRing> {
    DYN_LABELS.get_or_init(|| {
        std::sync::Mutex::new(DynRing {
            ring: Box::new([[0u8; DYN_BUF_LEN]; DYN_RING_SLOTS]),
            next: 0,
            entries: Vec::new(),
        })
    })
}

/// Serves a dynamic runtime UTF-8 string for `hash` (`None` removes the override). Truncates safely at UTF-8 char
/// boundaries to fit the 255-byte slot and strips interior NUL bytes.
pub fn set_dynamic_label(hash: u32, text: Option<&str>) {
    let mut d = dyn_labels().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = text {
        let cleaned: String = s.chars().filter(|&c| c != '\0').collect();
        let mut end = cleaned.len().min(DYN_BUF_LEN - 1);
        while end > 0 && !cleaned.is_char_boundary(end) {
            end -= 1;
        }
        let bytes = &cleaned.as_bytes()[..end];
        // If this hash already points to identical bytes, avoid consuming a ring slot.
        if let Some(&(_, ptr)) = d.entries.iter().find(|(h, _)| *h == hash) {
            // SAFETY: `ptr` points into our NUL-terminated `ring` slot.
            let cur = unsafe { std::ffi::CStr::from_ptr(ptr) }.to_bytes();
            if cur == bytes {
                return;
            }
        }
        let slot = d.next;
        d.next = (d.next + 1) % DYN_RING_SLOTS;
        let buf = &mut d.ring[slot];
        buf[..bytes.len()].copy_from_slice(bytes);
        buf[bytes.len()] = 0;
        let ptr = buf.as_ptr() as *const c_char;
        d.entries.retain(|(h, _)| *h != hash);
        d.entries.push((hash, ptr));
    } else {
        d.entries.retain(|(h, _)| *h != hash);
    }
}

/// Serves `text` for the game text key `hash` (None stops serving it, the game's own text returns).
/// Needs the pause entries installed (they place the text-lookup hook).
pub fn set_label(hash: u32, text: Option<&'static std::ffi::CStr>) {
    let mut l = LABELS.lock().unwrap_or_else(|e| e.into_inner());
    l.retain(|(h, _)| *h != hash);
    if let Some(t) = text {
        l.push((hash, t));
    }
}

unsafe extern "system" fn hook_text_lookup(ctx: *mut c_void, hash: u32, flag: u32) -> *const c_char {
    if let Some(m) = DYN_LABELS.get()
        && let Ok(d) = m.try_lock()
        && let Some(&(_, ptr)) = d.entries.iter().find(|(h, _)| *h == hash)
    {
        return ptr;
    }
    if let Ok(l) = LABELS.try_lock()
        && let Some((_, t)) = l.iter().find(|(h, _)| *h == hash)
    {
        return t.as_ptr();
    }
    // Our menu's own texts, only while the menu is ours (see `install_labels_only`).
    if IMAGE_BASE.load(Ordering::Acquire) != 0 {
        if hash == HASH_MODS {
            // Fork 13: upstream says "Mod Settings".
            return c"VISF Settings".as_ptr();
        }
        if let Some(text) = crate::native_screen::text_for(hash) {
            return text;
        }
    }
    type Orig = unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_TEXT_LOOKUP.load(Ordering::Acquire)) };
    unsafe { orig(ctx, hash, flag) }
}

/// `page host enter slot` (ticks every frame while a page is up).
unsafe extern "system" fn hook_page_enter(host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    type Orig = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_PAGE_HOST_ENTER.load(Ordering::Acquire)) };
    let ret = unsafe { orig(host, a1, a2, a3) };
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 || host.is_null() {
        return ret;
    }
    let page = unsafe { *((host as usize + 0x188) as *const u32) };
    if page == PAUSE_LANDING_PAGE_KEY && HOST_LOGS.fetch_add(1, Ordering::AcqRel) < 40 {
        tracing::info!(host = format_args!("{:#x}", host as usize), "pause_menu: landing page host +0x48");
    }
    if page != PAUSE_LANDING_PAGE_KEY {
        return ret;
    }
    if CHAINED.load(Ordering::Acquire) {
        // Each setup of the landing page can bring new widgets: look every time, add only once.
        let setup_done = unsafe { *((host as usize + 0x181) as *const u8) } != 0;
        if setup_done && INJECT_TRIES.load(Ordering::Acquire) < INJECT_MAX_TRIES {
            if unsafe { inject_entries(base) } {
                INJECT_TRIES.store(0, Ordering::Release);
            } else if INJECT_TRIES.fetch_add(1, Ordering::AcqRel) == 0 {
                tracing::warn!("pause_menu: Settings row not found on the landing page; Mod Settings not added yet");
            }
        }
        return ret;
    }
    if !PAUSE_LANDING_ACTIVE.swap(true, Ordering::AcqRel) {
        INJECT_DONE.store(false, Ordering::Release);
        INJECT_TRIES.store(0, Ordering::Release);
    }
    // Only after the host finished its setup (`[host+0x181]`, set at `0x57e5774`), once per entry.
    let setup_done = unsafe { *((host as usize + 0x181) as *const u8) } != 0;
    if setup_done && !INJECT_DONE.load(Ordering::Acquire) {
        let tries = INJECT_TRIES.fetch_add(1, Ordering::AcqRel);
        if tries >= INJECT_MAX_TRIES {
            INJECT_DONE.store(true, Ordering::Release);
            tracing::warn!("pause_menu: sidebar not found on the landing page; entries not added");
        } else if unsafe { inject_entries(base) } {
            INJECT_DONE.store(true, Ordering::Release);
        }
    }
    ret
}

/// `page host exit slot`: the landing page leaves.
unsafe extern "system" fn hook_page_exit(host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    if CHAINED.load(Ordering::Acquire) {
        if IMAGE_BASE.load(Ordering::Acquire) != 0
            && !host.is_null()
            && unsafe { *((host as usize + 0x188) as *const u32) } == PAUSE_LANDING_PAGE_KEY
        {
            // Not the way out: the page is ready, with its buttons just made. Nothing is forgotten. If they were
            // not all there a moment ago, they are now.
            if INJECT_TRIES.load(Ordering::Acquire) != 0 && unsafe { inject_entries(IMAGE_BASE.load(Ordering::Acquire)) } {
                INJECT_TRIES.store(0, Ordering::Release);
            }
            if HOST_LOGS.fetch_add(1, Ordering::AcqRel) < 40 {
                tracing::info!(
                    button = MODS_ACCEPTS[0].load(Ordering::Acquire) != 0,
                    "pause_menu: landing page ready (+0x50); the buttons are kept"
                );
            }
        }
    } else if !host.is_null() && unsafe { *((host as usize + 0x188) as *const u32) } == PAUSE_LANDING_PAGE_KEY {
        if HOST_LOGS.fetch_add(1, Ordering::AcqRel) < 40 {
            tracing::info!(host = format_args!("{:#x}", host as usize), "pause_menu: landing page host +0x50");
        }
        let base = IMAGE_BASE.load(Ordering::Acquire);
        if base != 0 && INJECT_DONE.load(Ordering::Acquire) {
            // The press that leads to a launch closes this page first (run of 12-06 14:12), so the
            // sidebar's focus, read now while the page is whole, says which button was pressed.
            let (focus, detail) = unsafe { focused_button(base) };
            LAST_FOCUS.store(focus, Ordering::Release);
            LAST_FOCUS_MS.store(now_ms().max(1), Ordering::Release);
            tracing::info!(
                focus = ["none", "Mod Settings", "stock Settings", "another button"][focus as usize],
                detail = %detail,
                "pause_menu: landing page leaves"
            );
        }
        PAUSE_LANDING_ACTIVE.store(false, Ordering::Release);
        INJECT_DONE.store(false, Ordering::Release);
        INJECT_TRIES.store(0, Ordering::Release);
        clear_behaviours();
    }
    type Orig = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_PAGE_HOST_EXIT.load(Ordering::Acquire)) };
    unsafe { orig(host, a1, a2, a3) }
}

/// The focus flags (`[fb+0x40]`, the byte the title's SetFocused `0x230b020` writes; `+0x41`
/// hover) of every focusable behaviour (exact vtable `0x061B_9AE0`) in a set: (focused, hovered).
fn focus_flags(base: usize, set: &[AtomicUsize; MAX_BEHS]) -> (bool, bool, usize) {
    let (mut focused, mut hovered, mut n) = (false, false, 0);
    for slot in set {
        let b = slot.load(Ordering::Acquire);
        if b == 0 {
            continue;
        }
        // SAFETY: `b` is a live behaviour of a button on the landing page (the sets are cleared
        // when the page leaves, and this runs only while it is up); vtable checked first.
        unsafe {
            if *(b as *const usize) != base + VT_FOCUSABLE_BEH {
                continue;
            }
            n += 1;
            focused |= *((b + 0x40) as *const u8) != 0;
            hovered |= *((b + 0x41) as *const u8) != 0;
        }
    }
    (focused, hovered, n)
}


/// `launch node execute slot`. Every sidebar button shares one launch node (run of 12-06
/// 13:56), so which button it is comes from the buttons' own focus flags at this moment: one of
/// our entries focused (and stock Settings not) opens our screen and returns 1, as the title
/// does for an app that is already open (`0x4032105`). The first launches are traced in the log.
unsafe extern "system" fn hook_launch_node_exec(node: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if !node.is_null() && base != 0 {
        let app = unsafe { *((node as usize + 0x20) as *const u32) };
        if app == APP_HASH_SETTINGS_MENU {
            let landing = PAUSE_LANDING_ACTIVE.load(Ordering::Acquire);
            let (mods, stock) = if landing {
                (focus_flags(base, &ENTRY_BEHS[0]), focus_flags(base, &SETTINGS_BEHS))
            } else {
                ((false, false, 0), (false, false, 0))
            };
            if LAUNCH_TRACES.fetch_add(1, Ordering::AcqRel) < 10 {
                tracing::info!(
                    landing,
                    node = format_args!("{:#x}", node as usize),
                    mod_entry = ?mods,
                    stock_settings = ?stock,
                    "pause_menu: Settings launch (focused, hovered, focus behaviours)"
                );
            }
            // The landing page leaves before this launch (run of 12-06 14:12: landing=false every time),
            // so the focus seen on its last frames decides, if that was within the last two seconds.
            // The sidebar's focus now (its focus group object vtable-checked; the page may have
            // been closed: then the focus read when it closed, if within two seconds).
            let (now_focus, detail) = unsafe { focused_button(base) };
            let last = LAST_FOCUS.load(Ordering::Acquire);
            let fresh = now_ms().saturating_sub(LAST_FOCUS_MS.load(Ordering::Acquire)) <= 2_000;
            let decided = match now_focus {
                1..=2 => now_focus,
                _ if fresh => last,
                _ => 0,
            };
            let pick_mods = decided == 1;
            if LAUNCH_TRACES.load(Ordering::Acquire) <= 10 {
                tracing::info!(now_focus, detail = %detail, last_focus = last, fresh, pick_mods, "pause_menu: launch decision");
            }
            if pick_mods {
                // The title opens its own Settings screen; `native_screen` fills it with Mod Settings.
                tracing::info!("pause_menu: opening the native Mod Settings screen");
                crate::native_screen::request(crate::native_screen::SCREEN_MODS);
            }
        }
    }
    type Orig = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_LAUNCH_NODE_EXEC.load(Ordering::Acquire)) };
    unsafe { orig(node, a1, a2, a3) }
}

/// Fork: the ways out of the page host (`ORIG_LEAVE`, `LEAVE_NAMES`).
unsafe fn leave(which: usize, host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    if IMAGE_BASE.load(Ordering::Acquire) != 0
        && !host.is_null()
        && unsafe { *((host as usize + 0x188) as *const u32) } == PAUSE_LANDING_PAGE_KEY
    {
        unsafe { note_leave(which) };
    }
    type Orig = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_LEAVE[which].load(Ordering::Acquire)) };
    unsafe { orig(host, a1, a2, a3) }
}
unsafe extern "system" fn hook_leave_forced(host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    unsafe { leave(0, host, a1, a2, a3) }
}
unsafe extern "system" fn hook_leave(host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    unsafe { leave(1, host, a1, a2, a3) }
}
unsafe extern "system" fn hook_covered(host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    unsafe { leave(2, host, a1, a2, a3) }
}
unsafe extern "system" fn hook_back(host: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    unsafe { leave(BACK, host, a1, a2, a3) }
}

/// Marks or clears our press around the button's own handling: the launch can happen inside it or
/// later. A message the button does not take (returns 0) leaves things as they were.
fn dispatch_press(press: &AtomicU64, mods: bool, dispatch: impl FnOnce() -> u32) -> u32 {
    let mark = if mods { now_ms().max(1) } else { 0 };
    let prev = press.swap(mark, Ordering::AcqRel);
    let handled = dispatch();
    if handled == 0 {
        let _ = press.compare_exchange(mark, prev, Ordering::AcqRel, Ordering::Acquire);
    }
    handled
}

/// Fork: `selectable slot`: a sidebar button receives a message (Accept among them).
unsafe extern "system" fn hook_selectable(action: *mut c_void, message: *mut c_void, a2: usize, a3: usize) -> u32 {
    type Orig = unsafe extern "system" fn(*mut c_void, *mut c_void, usize, usize) -> u32;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_SELECTABLE.load(Ordering::Acquire)) };
    let a = action as usize;
    if a == 0 {
        return unsafe { orig(action, message, a2, a3) };
    }
    let base = IMAGE_BASE.load(Ordering::Acquire);
    if base == 0 {
        return unsafe { orig(action, message, a2, a3) };
    }
    let mut mine = MODS_ACCEPTS.iter().position(|s| s.load(Ordering::Acquire) == a);
    let mut other = if mine.is_some() { None } else { OTHER_ACCEPTS.iter().position(|s| s.load(Ordering::Acquire) == a) };
    if mine.is_some() {
        // The address was ours when the page was made. It counts if it still is.
        let row = unsafe { row_of(base, a) };
        let ours = row == Row::Labelled(HASH_MODS) || (row == Row::NoPage && !LEFT.load(Ordering::Acquire));
        if !ours {
            mine = None;
            if press_log() {
                tracing::info!(?row, "pause_menu: a button at the address of ours is not ours any more");
            }
        }
    } else if other.is_some() && LEFT.load(Ordering::Acquire) {
        // The page is on its way out: what its rows still get, or a button made since at that address, is no choice.
        other = None;
    }
    if mine.is_none() && other.is_none() {
        let handled = unsafe { orig(action, message, a2, a3) };
        // A row the page made after we looked: found in the page itself.
        if handled != 0 && !LEFT.load(Ordering::Acquire) {
            let row = unsafe { row_of(base, a) };
            if let Row::Labelled(label) = row {
                PRESSES_SEEN.fetch_add(1, Ordering::AcqRel);
                MODS_PRESS.store(if label == HASH_MODS { now_ms().max(1) } else { 0 }, Ordering::Release);
            }
            if press_log() {
                tracing::info!(?row, handled, "pause_menu: a button we had not noted took a message");
            }
        }
        return handled;
    }
    // Which message it waits for and what it sends on: read before, as the press may close the page.
    let (waits_for, sends) = unsafe { (*((a + 0x98) as *const u32), *((a + 0xA0) as *const u32)) };
    let label = other.map_or(HASH_MODS, |i| OTHER_LABELS[i].load(Ordering::Acquire));
    let handled = dispatch_press(&MODS_PRESS, mine.is_some(), || unsafe { orig(action, message, a2, a3) });
    if handled != 0 {
        PRESSES_SEEN.fetch_add(1, Ordering::AcqRel);
        if press_log() {
            if let Some(i) = mine {
                tracing::info!(
                    behaviour = i,
                    message = format_args!("{waits_for:#x}"),
                    sends = format_args!("{sends:#x}"),
                    handled,
                    "pause_menu: Mod Settings pressed"
                );
            } else {
                tracing::info!(
                    row = format_args!("{label:#x}"),
                    settings = label == HASH_SETTINGS_LABEL,
                    vise = VISE_ROW_LABELS.contains(&label),
                    message = format_args!("{waits_for:#x}"),
                    sends = format_args!("{sends:#x}"),
                    handled,
                    "pause_menu: another row pressed: not ours"
                );
            }
        }
    }
    handled
}

fn take_press(press: &AtomicU64, app: u32, entry: u32, now: u64) -> bool {
    let at = press.swap(0, Ordering::AcqRel);
    app == APP_HASH_SETTINGS_MENU && entry == ENTRY_FROM_PAUSE && at != 0 && now.saturating_sub(at) <= PRESS_MS
}

/// Fork: whether the sidebar has the focus on our row, now or, if it is gone already, when it left (`left`).
unsafe fn used_by_focus(base: usize, left: u64, now: u64) -> bool {
    match unsafe { focus_now(base) } {
        Some((code @ 1..=3, _)) => code == 1,
        _ => left != 0 && now.saturating_sub(left) <= PRESS_MS,
    }
}

/// Fork: `Launch.Run slot`: an app opens. Only our own request is set or cleared; another mod's
/// stays as that mod left it.
unsafe extern "system" fn hook_launch_run(node: *mut c_void, a1: usize, a2: usize, a3: usize) -> usize {
    if !node.is_null() && IMAGE_BASE.load(Ordering::Acquire) != 0 {
        let app = unsafe { *((node as usize + 0x20) as *const u32) };
        let entry = unsafe { *((node as usize + 0x28) as *const u32) };
        let (at, now) = (MODS_PRESS.load(Ordering::Acquire), now_ms());
        let seen = PRESSES_SEEN.load(Ordering::Acquire);
        let mut mods = take_press(&MODS_PRESS, app, entry, now);
        let mut why = "its button was pressed";
        if app == APP_HASH_SETTINGS_MENU && entry == ENTRY_FROM_PAUSE {
            use crate::native_screen as ns;
            let left = FOCUS_LEFT.swap(0, Ordering::AcqRel);
            if !mods && seen == 0 && unsafe { used_by_focus(IMAGE_BASE.load(Ordering::Acquire), left, now) } {
                (mods, why) = (true, "no press of any row was seen and the focus is on ours");
            }
            let before = OUR_LAUNCH.load(Ordering::Acquire);
            if !mods && before != 0 && now.saturating_sub(before) <= SAME_LAUNCH_MS && at == 0 && ns::waiting() {
                (mods, why) = (true, "the same launch again");
            }
            // Used: another launch needs a choice of its own.
            PRESSES_SEEN.store(0, Ordering::Release);
            OUR_LAUNCH.store(if mods { now.max(1) } else { 0 }, Ordering::Release);
        }
        if mods {
            tracing::info!(why, our_press_ms_ago = ?(at != 0).then(|| now.saturating_sub(at)), "pause_menu: opening the native Mod Settings screen");
        } else if (app == APP_HASH_SETTINGS_MENU || at != 0) && press_log() {
            tracing::info!(
                presses_seen = seen,
                app = format_args!("{app:#x}"),
                entry = format_args!("{entry:#x}"),
                from_pause = entry == ENTRY_FROM_PAUSE,
                our_press_ms_ago = ?(at != 0).then(|| now.saturating_sub(at)),
                "pause_menu: an app opens as it is: no press of ours is waiting for it"
            );
        }
        if app == APP_HASH_SETTINGS_MENU {
            use crate::native_screen as ns;
            ns::request(if mods { ns::SCREEN_MODS } else { ns::SCREEN_NONE });
        }
    }
    type Orig = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_LAUNCH_RUN.load(Ordering::Acquire)) };
    unsafe { orig(node, a1, a2, a3) }
}

/// Fork: how many of the three settings-screen functions no longer hold their stock bytes.
pub fn settings_functions_hooked(base: usize) -> usize {
    use crate::native_screen as ns;
    [
        (ns::RVA_FILL_TABS, ns::PROLOGUE_FILL_TABS),
        (ns::RVA_FILL_ROWS, ns::PROLOGUE_FILL_ROWS),
        (ns::RVA_SCREEN_UPDATE, ns::PROLOGUE_SCREEN_UPDATE),
    ]
    .iter()
    // SAFETY: the executable is mapped at `base`; reading its code bytes.
    .filter(|(rva, stock)| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, stock.len()) } != *stock)
    .count()
}

fn hook_text(base: usize) -> Result<(), String> {
    crate::host::detour(base + RVA_TEXT_LOOKUP, PROLOGUE_TEXT_LOOKUP, hook_text_lookup as *const () as usize, &ORIG_TEXT_LOOKUP)
}

/// Fork: another mod holds part of the pause menu, so ours is left out, but the texts that the
/// gameplay mods register (`set_label`: phone apps, prompts) still need the text lookup.
fn install_labels_only(base: usize) -> bool {
    match hook_text(base) {
        Ok(()) => tracing::info!("pause entries: Mod Settings menu left out; the mods' own texts are active"),
        Err(e) => tracing::warn!("pause entries: Mod Settings menu left out and the mods' own texts are missing: {e}"),
    }
    false
}

/// Fork: installs the menu in front of whatever holds its places. Everything is checked before the
/// first change, the hooks do nothing until all of them are in, and a failure takes them out again.
fn install_chained(base: usize) -> bool {
    use crate::native_screen as ns;
    let slots: [(&str, u32, usize, usize, &AtomicUsize); 9] = [
        ("page enter", SLOT_PAGE_HOST_ENTER, EXP_PAGE_HOST_ENTER, hook_page_enter as *const () as usize, &ORIG_PAGE_HOST_ENTER),
        ("page ready", SLOT_PAGE_HOST_EXIT, EXP_PAGE_HOST_EXIT, hook_page_exit as *const () as usize, &ORIG_PAGE_HOST_EXIT),
        ("page leaves (forced)", SLOT_PAGE_LEAVE_FORCED, EXP_PAGE_LEAVE_FORCED, hook_leave_forced as *const () as usize, &ORIG_LEAVE[0]),
        ("page leaves", SLOT_PAGE_LEAVE, EXP_PAGE_LEAVE, hook_leave as *const () as usize, &ORIG_LEAVE[1]),
        ("page covered", SLOT_PAGE_COVERED, EXP_PAGE_COVERED, hook_covered as *const () as usize, &ORIG_LEAVE[2]),
        ("page back", SLOT_PAGE_BACK, EXP_PAGE_BACK, hook_back as *const () as usize, &ORIG_LEAVE[BACK]),
        ("button press", SLOT_SELECTABLE, EXP_SELECTABLE, hook_selectable as *const () as usize, &ORIG_SELECTABLE),
        ("app launch", SLOT_LAUNCH_RUN, EXP_LAUNCH_RUN, hook_launch_run as *const () as usize, &ORIG_LAUNCH_RUN),
        ("settings-app exit", ns::SLOT_SETTINGS_APP_EXIT, ns::EXP_SETTINGS_APP_EXIT, ns::hook_settings_app_exit as *const () as usize, &ns::ORIG_SETTINGS_APP_EXIT),
    ];
    let functions: [(&str, usize, &[u8], usize, &AtomicUsize); 3] = [
        ("settings tabs", ns::RVA_FILL_TABS, ns::PROLOGUE_FILL_TABS, ns::hook_fill_tabs as *const () as usize, &ns::ORIG_FILL_TABS),
        ("settings rows", ns::RVA_FILL_ROWS, ns::PROLOGUE_FILL_ROWS, ns::hook_fill_rows as *const () as usize, &ns::ORIG_FILL_ROWS),
        ("settings update", ns::RVA_SCREEN_UPDATE, ns::PROLOGUE_SCREEN_UPDATE, ns::hook_screen_update as *const () as usize, &ns::ORIG_SCREEN_UPDATE),
    ];

    let mut taken: Vec<&str> = Vec::new();
    for (name, slot, expected, hook, _) in slots {
        // SAFETY: the slot lies inside the mapped executable.
        let now = unsafe { crate::host::read_slot(base + slot as usize) };
        if now == hook || !crate::host::is_code(now) {
            tracing::warn!("pause entries: {name} slot holds {now:#x}, which cannot be chained");
            return install_labels_only(base);
        }
        if now != base + expected {
            taken.push(name);
        }
    }
    for (name, rva, entry, _, _) in functions {
        if let Err(e) = crate::host::detour_check(base + rva, entry) {
            tracing::warn!("pause entries: {name} cannot be chained: {e}");
            return install_labels_only(base);
        }
        // SAFETY: the executable is mapped at `base`; reading its code bytes.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, entry.len()) } != entry {
            taken.push(name);
        }
    }
    if taken.len() == slots.len() + functions.len() {
        // Nothing left that proves this is the supported executable.
        tracing::warn!("pause entries: every place is held by other mods, the game version cannot be checked");
        return install_labels_only(base);
    }

    if let Err(e) = hook_text(base) {
        tracing::warn!("pause entries: failed to hook the text lookup: {e}; nothing installed");
        return false;
    }
    let undo = |swapped: &[(u32, usize, usize)], detoured: &[(usize, &'static [u8], usize)]| {
        for &(rva, entry, before) in detoured.iter().rev() {
            // A second detour on the same function repoints ours: straight to what was there.
            if let Err(e) = crate::host::detour(base + rva, entry, before, &AtomicUsize::new(0)) {
                tracing::warn!("pause entries: {rva:#x} keeps an inactive hook: {e}");
            }
        }
        for &(slot, before, hook) in swapped.iter().rev() {
            let at = base + slot as usize;
            // SAFETY: a checked slot of the mapped executable.
            unsafe {
                if crate::host::read_slot(at) == hook {
                    let _ = crate::host::write_slot(at, before);
                }
            }
        }
        tracing::warn!("pause entries: Mod Settings menu left out; the mods' own texts are active");
        false
    };
    let mut swapped: Vec<(u32, usize, usize)> = Vec::new();
    let mut detoured: Vec<(usize, &'static [u8], usize)> = Vec::new();
    for (name, slot, _, hook, orig) in slots {
        let at = base + slot as usize;
        // SAFETY: checked above; the original is stored before the hook can run.
        let before = unsafe { crate::host::read_slot(at) };
        orig.store(before, Ordering::Release);
        if let Err(e) = unsafe { crate::host::write_slot(at, hook) } {
            tracing::warn!("pause entries: failed to hook {name}: {e}");
            return undo(&swapped, &detoured);
        }
        swapped.push((slot, before, hook));
    }
    for (name, rva, entry, hook, orig) in functions {
        if let Err(e) = crate::host::detour(base + rva, entry, hook, orig) {
            tracing::warn!("pause entries: failed to hook {name}: {e}");
            return undo(&swapped, &detoured);
        }
        detoured.push((rva, entry, orig.load(Ordering::Acquire)));
    }
    CHAINED.store(true, Ordering::Release);
    ns::init(base);
    IMAGE_BASE.store(base, Ordering::Release);
    tracing::info!(
        mod_tabs = switches::groups().len(),
        shared = %if taken.is_empty() { "none".to_owned() } else { taken.join(", ") },
        "pause entries: Mod Settings menu on, 13/13 hooks placed"
    );
    true
}

/// Installs the pause-menu entries for the executable mapped at `base` (call once, after the
/// host's detour helper was given with `crate::host::set_detour`, before the executable runs).
/// `BBC_PAUSE_ENTRIES=0` turns them off.
pub fn install(base: usize) -> bool {
    if std::env::var_os("BBC_PAUSE_ENTRIES").is_some_and(|v| v == "0") {
        return false;
    }
    if menu_enabled() {
        return install_chained(base);
    }
    // SAFETY: the executable is mapped at `base`; reading its code bytes.
    let actual = unsafe { std::slice::from_raw_parts((base + RVA_TEXT_LOOKUP) as *const u8, PROLOGUE_TEXT_LOOKUP.len()) };
    if actual != PROLOGUE_TEXT_LOOKUP {
        // Fork: a known kind of detour is chained; `detour` refuses anything else.
        tracing::info!("pause entries: text lookup already changed ({actual:02x?}); chaining in front of it");
    }
    let slots: [(&str, u32, usize, usize, &AtomicUsize); 3] = [
        ("page enter", SLOT_PAGE_HOST_ENTER, EXP_PAGE_HOST_ENTER, hook_page_enter as *const () as usize, &ORIG_PAGE_HOST_ENTER),
        ("page exit", SLOT_PAGE_HOST_EXIT, EXP_PAGE_HOST_EXIT, hook_page_exit as *const () as usize, &ORIG_PAGE_HOST_EXIT),
        ("app launch", SLOT_LAUNCH_NODE_EXEC, EXP_LAUNCH_NODE_EXEC, hook_launch_node_exec as *const () as usize, &ORIG_LAUNCH_NODE_EXEC),
    ];
    for (name, slot, expected, _, _) in slots {
        // SAFETY: the slot lies inside the mapped executable.
        let v = unsafe { crate::host::read_slot(base + slot as usize) };
        if v != base + expected {
            tracing::warn!("pause entries: {name} slot holds {v:#x}, not the expected function");
            return install_labels_only(base);
        }
    }
    use crate::native_screen as ns;
    let screen_detours: [(&str, usize, &[u8], usize, &AtomicUsize); 3] = [
        ("settings tabs", ns::RVA_FILL_TABS, ns::PROLOGUE_FILL_TABS, ns::hook_fill_tabs as *const () as usize, &ns::ORIG_FILL_TABS),
        ("settings rows", ns::RVA_FILL_ROWS, ns::PROLOGUE_FILL_ROWS, ns::hook_fill_rows as *const () as usize, &ns::ORIG_FILL_ROWS),
        ("settings update", ns::RVA_SCREEN_UPDATE, ns::PROLOGUE_SCREEN_UPDATE, ns::hook_screen_update as *const () as usize, &ns::ORIG_SCREEN_UPDATE),
    ];
    for (name, rva, expected, _, _) in screen_detours {
        // SAFETY: the executable is mapped at `base`; reading its code bytes.
        let actual = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if actual != expected {
            tracing::warn!("pause entries: {name} entry bytes differ");
            return install_labels_only(base);
        }
    }
    // SAFETY: the slot lies inside the mapped executable.
    let exit_slot = unsafe { crate::host::read_slot(base + ns::SLOT_SETTINGS_APP_EXIT as usize) };
    if exit_slot != base + ns::EXP_SETTINGS_APP_EXIT {
        tracing::warn!("pause entries: settings-app exit slot holds {exit_slot:#x}");
        return install_labels_only(base);
    }
    // Fork: before the other hooks, so a text lookup that cannot be chained leaves nothing half placed.
    if let Err(e) = hook_text(base) {
        tracing::warn!("pause entries: failed to hook the text lookup: {e}; nothing installed");
        return false;
    }
    IMAGE_BASE.store(base, Ordering::Release);
    ns::init(base);
    for (name, rva, entry, hook, orig) in screen_detours {
        if let Err(e) = crate::host::detour(base + rva, entry, hook, orig) {
            tracing::warn!("pause entries: failed to hook {name}: {e}");
            return false;
        }
    }
    ns::ORIG_SETTINGS_APP_EXIT.store(base + ns::EXP_SETTINGS_APP_EXIT, Ordering::Release);
    // SAFETY: verified slot above; no executable threads run yet.
    if let Err(e) = unsafe { crate::host::write_slot(base + ns::SLOT_SETTINGS_APP_EXIT as usize, ns::hook_settings_app_exit as *const () as usize) } {
        tracing::warn!("pause entries: failed to hook the settings-app exit: {e}");
        return false;
    }
    let mut placed = 5;
    let mut swapped: Vec<(u32, usize)> = Vec::new();
    for (name, slot, expected, hook, orig) in slots {
        orig.store(base + expected, Ordering::Release);
        // SAFETY: verified slot above; no executable threads run yet.
        if let Err(e) = unsafe { crate::host::write_slot(base + slot as usize, hook) } {
            tracing::warn!("pause entries: failed to hook {name}: {e}");
            for (s, a) in swapped {
                let _ = unsafe { crate::host::write_slot(base + s as usize, a) };
            }
            return false;
        }
        swapped.push((slot, base + expected));
        placed += 1;
    }
    tracing::info!(mod_tabs = switches::groups().len(), "pause entries: {placed}/8 hooks placed");
    true
}

/// Native VISE always shares the pause menu. Use the checked, chaining path
/// regardless of the historical VODKA-only `intimacy.pause_menu` default.
pub fn install_for_vise(base: usize) -> bool {
    install_chained(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_kept_only_for_its_own_launch() {
        let press = AtomicU64::new(0);
        assert_eq!(dispatch_press(&press, true, || 0), 0);
        assert_eq!(press.load(Ordering::Acquire), 0, "a message that is no press leaves no mark");
        dispatch_press(&press, true, || 1);
        let at = press.load(Ordering::Acquire);
        assert_ne!(at, 0);
        dispatch_press(&press, false, || 0);
        assert_eq!(press.load(Ordering::Acquire), at);
        assert!(take_press(&press, APP_HASH_SETTINGS_MENU, ENTRY_FROM_PAUSE, at + PRESS_MS));
        assert!(!take_press(&press, APP_HASH_SETTINGS_MENU, ENTRY_FROM_PAUSE, at), "used once");
        for (app, entry, late) in [(1, ENTRY_FROM_PAUSE, 0), (APP_HASH_SETTINGS_MENU, 1, 0), (APP_HASH_SETTINGS_MENU, ENTRY_FROM_PAUSE, PRESS_MS + 1)] {
            press.store(at, Ordering::Release);
            assert!(!take_press(&press, app, entry, at + late));
        }
        dispatch_press(&press, true, || 1);
        dispatch_press(&press, false, || 1);
        assert_eq!(press.load(Ordering::Acquire), 0, "another row's press replaces ours");
    }
}
