//! Fork: the chained "Mod Settings" menu against a small stand-in of the game's pause menu, with a
//! stand-in of Custom Radio hooking the same places before or after VISF. Each case runs in its own
//! process, because the menu keeps its state in statics.

use std::ffi::{CStr, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bbc_mods::{host, pause_entries, switches};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

type Ptr = *mut c_void;
type F1 = unsafe extern "system" fn(Ptr);
type F2 = unsafe extern "system" fn(Ptr, *const u32);
type F4 = unsafe extern "system" fn(Ptr, usize, usize, usize) -> usize;
type Lookup = unsafe extern "system" fn(Ptr, u32, u32) -> usize;

const TEXT: usize = 0x0375_D280;
const TABS: usize = 0x023A_5590;
const ROWS: usize = 0x0239_D470;
const UPDATE: usize = 0x023A_5BF0;
const PAGE_ENTER: usize = 0x062F_6DA8;
/// Says that the page is ready, microseconds after `PAGE_ENTER`. The way out is `PAGE_LEAVE`.
const PAGE_EXIT: usize = 0x062F_6DB0;
const PAGE_LEAVE_FORCED: usize = 0x062F_6DC0;
const PAGE_LEAVE: usize = 0x062F_6DC8;
const PAGE_COVERED: usize = 0x062F_6DD8;
const PAGE_BACK: usize = 0x062F_6DE0;
const SELECT: usize = 0x061B_EE38;
const RUN: usize = 0x0658_E8B0;
const CLOSED: usize = 0x0658_E8D0;
const APP_EXIT: usize = 0x061B_3240;
const SLOTS: [(usize, usize, F4); 10] = [
    (PAGE_ENTER, 0x057E_5680, game_page_enter),
    (PAGE_EXIT, 0x057E_5970, game_page_ready),
    (PAGE_LEAVE_FORCED, 0x027D_2DF0, game_page_leave),
    (PAGE_LEAVE, 0x027D_2E70, game_page_leave),
    (PAGE_COVERED, 0x027D_2F30, game_page_ready),
    (PAGE_BACK, 0x027D_2FB0, game_page_ready),
    (SELECT, 0x0232_C680, game_select),
    (RUN, 0x0403_20C0, game_run),
    (CLOSED, 0x0403_20F0, game_closed),
    (APP_EXIT, 0x0235_0EC0, game_app_exit),
];
const VT_PANEL: usize = 0x0631_AD00;
const VT_BUTTON: usize = 0x0631_0470;
const VT_TEXT: usize = 0x061A_2C90;
const VT_FOCUS: usize = 0x061B_9AE0;
const VT_ACTION: usize = 0x061B_ED90;
const VT_GROUP: usize = 0x061B_9F10;
const LANDING: u32 = 0xEC21_20BE;
const SETTINGS: u32 = 0x2226_FB22;
const MODS: u32 = 0xBEBE_0007;
const VISE_ROW: u32 = 0x4C41_5251;
const OTHER_ROW: u32 = 0x1111_2222;
const TITLE: u32 = 0x7021_D371;
const CR_TITLE: usize = 4444;
const ACCEPT: usize = 1;

const P_TEXT: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6];
const P_TABS: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE, 0x48, 0x81, 0xC1, 0xD8, 0x0E, 0x00, 0x00];
const P_ROWS: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xB8, 0x01, 0x00, 0x00];
const P_UPDATE: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x80, 0xB9, 0x8C, 0x1B, 0x00, 0x00, 0x01, 0x48, 0x89, 0xCE];
/// Undo each prologue, then on to the stand-in.
const E_TEXT: &[u8] = &[0x42, 0x8D, 0x04, 0x02, 0x48, 0x83, 0xC4, 0x40, 0x5B, 0x5F, 0x5E, 0xC3];
const E_TABS: &[u8] = &[0x48, 0x89, 0xF1, 0x48, 0x83, 0xC4, 0x58, 0x5F, 0x5E];
const E_ROWS: &[u8] = &[0x48, 0x81, 0xC4, 0xB8, 0x01, 0x00, 0x00, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F];
const E_UPDATE: &[u8] = &[0x48, 0x83, 0xC4, 0x20, 0x5E];

static BASE: AtomicUsize = AtomicUsize::new(0);
static PANEL: AtomicUsize = AtomicUsize::new(0);
static LOG: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
static CATS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static SECTIONS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn log(what: &'static str) {
    LOG.lock().unwrap().push(what);
}
fn logged() -> Vec<&'static str> {
    std::mem::take(&mut LOG.lock().unwrap())
}
fn base() -> usize {
    BASE.load(Ordering::Acquire)
}
unsafe fn put(at: usize, bytes: &[u8]) {
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) }
}
unsafe fn r64(at: usize) -> usize {
    unsafe { (at as *const usize).read_unaligned() }
}
unsafe fn w64(at: usize, v: usize) {
    unsafe { (at as *mut usize).write_unaligned(v) }
}
unsafe fn r32(at: usize) -> u32 {
    unsafe { (at as *const u32).read_unaligned() }
}
unsafe fn w32(at: usize, v: u32) {
    unsafe { (at as *mut u32).write_unaligned(v) }
}
fn mem(bytes: usize) -> usize {
    Box::leak(vec![0u64; bytes / 8].into_boxed_slice()).as_mut_ptr() as usize
}
fn abs_jump(to: usize) -> Vec<u8> {
    let mut v = vec![0xFF, 0x25, 0, 0, 0, 0];
    v.extend_from_slice(&(to as u64).to_le_bytes());
    v
}
fn rel_jump(from: usize, to: usize) -> Vec<u8> {
    let mut v = vec![0xE9];
    v.extend_from_slice(&i32::try_from(to as i64 - (from as i64 + 5)).unwrap().to_le_bytes());
    v
}

// ---- the game

unsafe extern "system" fn game_page_enter(_: Ptr, _: usize, _: usize, _: usize) -> usize {
    0
}
unsafe extern "system" fn game_page_ready(_: Ptr, _: usize, _: usize, _: usize) -> usize {
    0
}
unsafe extern "system" fn game_page_leave(_: Ptr, _: usize, _: usize, _: usize) -> usize {
    log("landing closes");
    PANEL.store(0, Ordering::Release);
    0
}
unsafe extern "system" fn game_select(behaviour: Ptr, message: usize, _: usize, _: usize) -> usize {
    usize::from(message == unsafe { r32(behaviour as usize + 0x98) } as usize)
}
unsafe extern "system" fn path_key(path: usize, _: usize, out: *mut [u32; 2]) {
    unsafe { *out = [r32(path), 0] };
}
unsafe extern "system" fn game_run(_: Ptr, _: usize, _: usize, _: usize) -> usize {
    log("app opens");
    1
}
unsafe extern "system" fn game_closed(_: Ptr, _: usize, _: usize, _: usize) -> usize {
    1
}
unsafe extern "system" fn game_app_exit(_: Ptr, _: usize, _: usize, _: usize) -> usize {
    log("app closes");
    0
}
unsafe extern "system" fn game_tabs(_: Ptr) {
    log("game tabs");
    CATS.lock().unwrap().push(5);
}
unsafe extern "system" fn game_rows(_: Ptr, cat: *const u32) {
    log(if unsafe { *cat } == 0 { "game clears rows" } else { "game rows" });
}
unsafe extern "system" fn game_update(_: Ptr) {
    log("game update");
}
unsafe extern "system" fn resolve_hash(_: u32, out: *mut u32) {
    unsafe { *out = 1 };
}
unsafe extern "system" fn live_view(_: u32) -> usize {
    PANEL.load(Ordering::Acquire)
}
unsafe extern "system" fn as_container(w: usize) -> usize {
    let vt = unsafe { r64(w) } - base();
    if vt == VT_PANEL || vt == VT_BUTTON { w } else { 0 }
}
unsafe extern "system" fn clone_desc(_: usize) -> usize {
    1
}
unsafe extern "system" fn deep_clone(src: usize, _: usize, out: *mut usize, _: usize) -> u8 {
    unsafe { *out = button(r32(r64(r64(src + 0x170)) + 0x198)) };
    1
}
unsafe extern "system" fn nothing(_: usize) -> usize {
    0
}
unsafe extern "system" fn insert_child(panel: usize, child: usize, at: i32) -> u8 {
    unsafe {
        let mut kids = children(panel);
        kids.insert(at as usize, child);
        set_children(panel, &kids);
    }
    1
}
unsafe extern "system" fn add_category(_: usize, cat: *const u32, _: u32, _: u32, _: u32) {
    CATS.lock().unwrap().push(unsafe { *cat });
}
unsafe extern "system" fn new_section(_: usize, _: usize) -> usize {
    let s = mem(0x40);
    SECTIONS.lock().unwrap().push(s);
    s
}
unsafe extern "system" fn grow(section: usize, cap: u32) {
    unsafe {
        let (count, old, new) = (r32(section + 4) as usize, r64(section + 8), mem(cap as usize * 8));
        std::ptr::copy_nonoverlapping(old as *const u8, new as *mut u8, count * 8);
        w32(section, cap);
        w64(section + 8, new);
    }
}

unsafe fn children(w: usize) -> Vec<usize> {
    unsafe { (0..r32(w + 0x16C) as usize).map(|i| r64(r64(w + 0x170) + i * 8)).collect() }
}
unsafe fn set_children(w: usize, kids: &[usize]) {
    unsafe {
        let list = mem(kids.len() * 8);
        for (i, k) in kids.iter().enumerate() {
            w64(list + i * 8, *k);
        }
        w32(w + 0x16C, kids.len() as u32);
        w64(w + 0x170, list);
    }
}
/// A sidebar button with a text, a key and its own focus and press behaviours. As in the game there are two of the
/// press class, and Accept is the second one's.
fn button(label: u32) -> usize {
    static KEY: AtomicUsize = AtomicUsize::new(0x5000);
    unsafe {
        let (b, text, set, list) = (mem(0x200), mem(0x200), mem(0x10), mem(0x18));
        w32(b + 0x80, KEY.fetch_add(1, Ordering::AcqRel) as u32);
        w64(b, base() + VT_BUTTON);
        w64(text, base() + VT_TEXT);
        w32(text + 0x198, label);
        for (i, (vt, message)) in [(VT_FOCUS, 0), (VT_ACTION, 9), (VT_ACTION, ACCEPT)].into_iter().enumerate() {
            let beh = mem(0x200);
            w64(beh, base() + vt);
            w32(beh + 0x98, message as u32);
            w64(list + i * 8, beh);
        }
        w64(set, list);
        w32(set + 8, 3);
        w64(b + 0x78, set);
        set_children(b, &[text]);
        b
    }
}
unsafe fn action(button: usize) -> usize {
    unsafe { r64(r64(r64(button + 0x78)) + 16) }
}
fn labels() -> Vec<u32> {
    unsafe { children(PANEL.load(Ordering::Acquire)).iter().map(|b| r32(r64(r64(b + 0x170)) + 0x198)).collect() }
}
fn row(label: u32) -> usize {
    let at = labels().iter().position(|l| *l == label).unwrap_or_else(|| panic!("no row {label:#x}"));
    unsafe { children(PANEL.load(Ordering::Acquire))[at] }
}

/// The pieces of the game the menu touches, at their places.
fn game() -> usize {
    let b = unsafe { VirtualAlloc(std::ptr::null(), 0x0698_0000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
    assert_ne!(b, 0);
    BASE.store(b, Ordering::Release);
    unsafe {
        for (rva, prologue, rest, to) in [
            (TEXT, P_TEXT, E_TEXT, 0),
            (TABS, P_TABS, E_TABS, game_tabs as *const () as usize),
            (ROWS, P_ROWS, E_ROWS, game_rows as *const () as usize),
            (UPDATE, P_UPDATE, E_UPDATE, game_update as *const () as usize),
        ] {
            put(b + rva, prologue);
            put(b + rva + prologue.len(), rest);
            put(b + rva + prologue.len() + rest.len(), &abs_jump(to));
        }
        for (slot, function, to) in SLOTS {
            put(b + function, &abs_jump(to as *const () as usize));
            w64(b + slot, b + function);
        }
        let ret = nothing as *const () as usize;
        for (rva, to) in [
            (0x0001_9DA0, resolve_hash as *const () as usize),
            (0x0169_DA90, live_view as *const () as usize),
            (0x0059_3240, as_container as *const () as usize),
            (0x019D_49E0, deep_clone as *const () as usize),
            (0x0199_8580, insert_child as *const () as usize),
            (0x023A_5790, add_category as *const () as usize),
            (0x0239_E120, new_section as *const () as usize),
            (0x022B_E480, grow as *const () as usize),
            (0x0000_4380, ret), // no-op method of the items
            (0x0000_4810, ret), // method that returns 0
            (0x0195_C2C0, ret), // init widget
            (0x0066_BD60, ret), // unique id
            (0x006B_9A90, ret), // destroy widget
            (0x00B8_51E0, ret), // refresh text
            (0x01A3_F210, path_key as *const () as usize),
            (0x0599_9FC0, ret), // clear categories
            (0x0078_7A40, ret), // binding context
            (0x0038_AB60, ret), // bind categories
            (0x0239_E0A0, ret), // sort and count
            (0x0230_F020, ret), // row count
            (0x05A0_ECA0, ret), // visible count
        ] {
            put(b + rva, &abs_jump(to));
        }
        w64(b + 0x0697_35F0, 1); // clone registry
        w64(b + VT_BUTTON + 16, clone_desc as *const () as usize);
    }
    b
}

fn slot(rva: usize) -> F4 {
    unsafe { std::mem::transmute(r64(base() + rva)) }
}
fn host_page() -> usize {
    static HOST: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *HOST.get_or_init(|| {
        let h = mem(0x200);
        unsafe {
            w32(h + 0x188, LANDING);
            put(h + 0x181, &[1]);
        }
        h
    })
}
fn host_call(which: usize) {
    unsafe { slot(which)(host_page() as Ptr, 0, 0, 0) };
}
/// The pause menu comes up with these rows: made, and ready at once, as in the log of 22 December.
fn landing(rows: &[u32]) {
    let panel = mem(0x200);
    unsafe {
        w64(panel, base() + VT_PANEL);
        w32(panel + 0x134, 0x2482_E34C);
        let (set, list, group, path) = (mem(0x10), mem(8), mem(0x200), mem(8));
        w64(group, base() + VT_GROUP);
        w64(group + 0x78, path);
        w64(group + 0x80, 1);
        w64(list, group);
        w64(set, list);
        w32(set + 8, 1);
        w64(panel + 0x78, set);
        PATH.store(path, Ordering::Release);
        set_children(panel, &rows.iter().map(|l| button(*l)).collect::<Vec<_>>());
        PANEL.store(panel, Ordering::Release);
    }
    host_call(PAGE_ENTER);
    host_call(PAGE_EXIT);
}
static PATH: AtomicUsize = AtomicUsize::new(0);
/// The sidebar has its focus on this row.
fn focus(label: u32) {
    unsafe { w32(PATH.load(Ordering::Acquire), r32(row(label) + 0x80)) };
}
fn press(label: u32) -> usize {
    unsafe { slot(SELECT)(action(row(label)) as Ptr, ACCEPT, 0, 0) & 0xFFFF_FFFF }
}
fn launch(app: u32) {
    let node = mem(0x40);
    unsafe {
        w32(node + 0x20, app);
        w32(node + 0x28, 0xD174_B801);
        slot(RUN)(node as Ptr, 0, 0, 0);
    }
}
fn title() -> usize {
    unsafe { std::mem::transmute::<usize, Lookup>(base() + TEXT)(std::ptr::null_mut(), TITLE, 0) }
}
fn game_title() -> usize {
    TITLE as usize
}
fn is_our_title(t: usize) -> bool {
    t != game_title() && t != CR_TITLE && unsafe { CStr::from_ptr(t as *const _) } == c"VISF Settings"
}

/// The Settings app from its launch to its last frame before closing: the page and what happened.
fn settings_screen() -> (usize, Vec<&'static str>) {
    static MENU: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let menu = *MENU.get_or_init(|| mem(0x4000));
    CATS.lock().unwrap().clear();
    SECTIONS.lock().unwrap().clear();
    logged();
    if PANEL.load(Ordering::Acquire) != 0 {
        host_call(PAGE_LEAVE);
    }
    launch(0x7241_7E17);
    filled(menu)
}
/// The game fills the Settings screen.
fn filled(menu: usize) -> (usize, Vec<&'static str>) {
    unsafe {
        std::mem::transmute::<usize, F1>(base() + TABS)(menu as Ptr);
        let cats = CATS.lock().unwrap().clone();
        for cat in cats {
            std::mem::transmute::<usize, F2>(base() + ROWS)((menu + 0x1008) as Ptr, &cat);
        }
        std::mem::transmute::<usize, F1>(base() + UPDATE)(menu as Ptr);
    }
    (title(), logged())
}
fn close_settings() {
    unsafe { slot(APP_EXIT)(1 as Ptr, 0, 0, 0) };
}

// ---- Custom Radio

static CR_PENDING: AtomicBool = AtomicBool::new(false);
static CR_ACTIVE: AtomicBool = AtomicBool::new(false);
static CR_ORIG: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
fn cr_orig(i: usize) -> usize {
    CR_ORIG[i].load(Ordering::Acquire)
}
unsafe extern "system" fn cr_text(c: Ptr, hash: u32, flag: u32) -> usize {
    if hash == TITLE && CR_ACTIVE.load(Ordering::Acquire) {
        return CR_TITLE;
    }
    unsafe { std::mem::transmute::<usize, Lookup>(cr_orig(0))(c, hash, flag) }
}
unsafe extern "system" fn cr_tabs(this: Ptr) {
    if CR_PENDING.swap(false, Ordering::AcqRel) {
        CR_ACTIVE.store(true, Ordering::Release);
        log("radio tabs");
        CATS.lock().unwrap().push(0xC6AD_0010);
        return;
    }
    unsafe { std::mem::transmute::<usize, F1>(cr_orig(1))(this) }
}
unsafe extern "system" fn cr_rows(page: Ptr, cat: *const u32) {
    if unsafe { *cat } & 0xFFFF_F000 == 0xC6AD_0000 {
        return log("radio rows");
    }
    unsafe { std::mem::transmute::<usize, F2>(cr_orig(2))(page, cat) }
}
unsafe extern "system" fn cr_update(this: Ptr) {
    log("radio update");
    unsafe { std::mem::transmute::<usize, F1>(cr_orig(3))(this) }
}
unsafe extern "system" fn cr_page_enter(h: Ptr, a: usize, b: usize, c: usize) -> usize {
    unsafe { std::mem::transmute::<usize, F4>(cr_orig(4))(h, a, b, c) }
}
unsafe extern "system" fn cr_app_exit(h: Ptr, a: usize, b: usize, c: usize) -> usize {
    CR_ACTIVE.store(false, Ordering::Release);
    log("radio closes");
    unsafe { std::mem::transmute::<usize, F4>(cr_orig(5))(h, a, b, c) }
}
unsafe extern "system" fn cr_select(h: Ptr, a: usize, b: usize, c: usize) -> usize {
    unsafe { std::mem::transmute::<usize, F4>(cr_orig(6))(h, a, b, c) }
}
unsafe extern "system" fn cr_run(h: Ptr, a: usize, b: usize, c: usize) -> usize {
    unsafe { std::mem::transmute::<usize, F4>(cr_orig(7))(h, a, b, c) }
}

/// Hooks as Custom Radio does with VISE; with `buttons`, also the two slots it uses without VISE.
fn radio(buttons: bool) {
    let b = base();
    unsafe {
        for (i, (rva, prologue, hook)) in [
            (TEXT, P_TEXT, cr_text as *const () as usize),
            (TABS, P_TABS, cr_tabs as *const () as usize),
            (ROWS, P_ROWS, cr_rows as *const () as usize),
            (UPDATE, P_UPDATE, cr_update as *const () as usize),
        ]
        .into_iter()
        .enumerate()
        {
            let room = b + 0x4_0000 + i * 0x80;
            let at = b + rva;
            if *(at as *const u8) == 0xE9 {
                let to = (at + 5).wrapping_add_signed(r32(at + 1) as i32 as isize);
                CR_ORIG[i].store(to, Ordering::Release);
            } else {
                put(room, prologue);
                put(room + prologue.len(), &abs_jump(at + prologue.len()));
                CR_ORIG[i].store(room, Ordering::Release);
            }
            put(room + 0x40, &abs_jump(hook));
            put(at, &rel_jump(at, room + 0x40));
        }
        let slots = [
            (PAGE_ENTER, cr_page_enter as *const () as usize),
            (APP_EXIT, cr_app_exit as *const () as usize),
            (SELECT, cr_select as *const () as usize),
            (RUN, cr_run as *const () as usize),
        ];
        for (i, (slot, hook)) in slots.into_iter().take(if buttons { 4 } else { 2 }).enumerate() {
            CR_ORIG[4 + i].store(r64(b + slot), Ordering::Release);
            w64(b + slot, hook);
        }
    }
}

// ---- VISF

static FAIL_AT: AtomicUsize = AtomicUsize::new(0);
fn detour(t: usize, e: &[u8], r: &[usize], h: usize, o: &AtomicUsize) -> Result<(), String> {
    if t == FAIL_AT.load(Ordering::Acquire) {
        return Err("test".into());
    }
    crate::detour_bridge(t, e, r, h, o)
}
const LABEL: u32 = 0x1234_5678;
static ONE: AtomicBool = AtomicBool::new(true);
static TWO: AtomicBool = AtomicBool::new(false);
static PICK: AtomicUsize = AtomicUsize::new(2);
static SETS: AtomicUsize = AtomicUsize::new(0);

fn visf(on: bool) {
    host::set_detour(detour);
    host::set_detour_check(crate::detour_check_bridge);
    switches::register(switches::Switch {
        group: "Test", key: "t.one", label: "One", help: "",
        get: || ONE.load(Ordering::Acquire),
        set: |v| { ONE.store(v, Ordering::Release); SETS.fetch_add(1, Ordering::AcqRel); },
    });
    switches::register(switches::Switch {
        group: "Test", key: "t.two", label: "Two", help: "",
        get: || TWO.load(Ordering::Acquire),
        set: |v| { TWO.store(v, Ordering::Release); SETS.fetch_add(1, Ordering::AcqRel); },
    });
    switches::register_choice(switches::Choice {
        group: "Test", key: "t.key_x", label: "Key", help: "",
        values: || vec!["F7".into(), "F8".into(), "Custom (F12)".into()],
        get: || PICK.load(Ordering::Acquire),
        set: |i| { PICK.store(i, Ordering::Release); SETS.fetch_add(1, Ordering::AcqRel); },
    });
    SETS.store(0, Ordering::Release);
    pause_entries::set_label(LABEL, Some(c"VISF label"));
    pause_entries::set_menu_enabled(on);
    pause_entries::install(base());
}
fn text(hash: u32) -> usize {
    unsafe { std::mem::transmute::<usize, Lookup>(base() + TEXT)(std::ptr::null_mut(), hash, 0) }
}
fn assert_texts_only() {
    assert_eq!(unsafe { CStr::from_ptr(text(LABEL) as *const _) }, c"VISF label");
    assert_eq!(text(MODS), MODS as usize, "our menu's label is not claimed");
}
type Places = (Vec<Vec<u8>>, Vec<usize>);
/// The bytes of the three screen functions and every slot.
fn places() -> Places {
    let b = base();
    unsafe {
        (
            [TABS, ROWS, UPDATE].iter().map(|r| std::slice::from_raw_parts((b + r) as *const u8, 24).to_vec()).collect(),
            SLOTS.iter().map(|(s, _, _)| r64(b + s)).collect(),
        )
    }
}

fn alone(name: &str, ini: &str, case: impl FnOnce()) {
    if std::env::var("VISF_MENU_CASE").as_deref() == Ok(name) {
        return case();
    }
    let path = std::env::temp_dir().join(format!("visf-menu-{}-{name}.ini", std::process::id()));
    std::fs::write(&path, ini).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([&format!("pause_menu_tests::{name}"), "--exact", "--test-threads=1", "--nocapture"])
        .env("VISF_MENU_CASE", name)
        .env("BBC_MODS_INI", &path)
        .env_remove("BBC_PAUSE_ENTRIES")
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}\n{}", String::from_utf8_lossy(&out.stderr));
}

const ROWS_BEFORE: [u32; 4] = [0x8860_E613, SETTINGS, VISE_ROW, OTHER_ROW];
const ROWS_AFTER: [u32; 5] = [0x8860_E613, SETTINGS, VISE_ROW, MODS, OTHER_ROW];

/// Every row opened in turn, twice: each screen is filled by the mod that owns the row.
fn every_screen_is_its_owners(radio_there: bool) {
    let up = |list: &[&'static str]| -> Vec<&'static str> {
        list.iter().copied().filter(|l| radio_there || !l.starts_with("radio")).collect()
    };
    for _ in 0..2 {
        landing(&ROWS_BEFORE);
        assert_eq!(labels(), ROWS_AFTER, "ours goes behind the rows of VISE");
        unsafe { slot(PAGE_ENTER)(host_page() as Ptr, 0, 0, 0) };
        assert_eq!(labels(), ROWS_AFTER, "added once");
        // Fork 13: its name, and nobody else's.
        for l in ROWS_AFTER {
            if l == MODS {
                assert_eq!(unsafe { CStr::from_ptr(text(l) as *const _) }, c"VISF Settings");
            } else {
                assert_eq!(text(l), l as usize, "{l:#x}: as the game or the other mod has it");
            }
        }

        assert_eq!(press(MODS), 1);
        let (title, what) = settings_screen();
        assert!(is_our_title(title));
        assert!(pause_menu_is_ours());
        assert_eq!(what, up(&["landing closes", "app opens", "game clears rows", "radio update", "game update"]));
        assert!(CATS.lock().unwrap().iter().all(|c| c & 0xFFFF_F000 == 0xBEBE_0000));
        let rows: u32 = SECTIONS.lock().unwrap().iter().map(|s| unsafe { r32(s + 4) }).sum();
        assert_eq!(rows, 3);
        close_settings();
        assert!(!pause_menu_is_ours());
        assert_eq!(self::title(), game_title(), "closing gives the title back");
        assert_eq!(logged(), up(&["radio closes", "app closes"]));

        landing(&ROWS_BEFORE);
        press(SETTINGS);
        let (title, what) = settings_screen();
        assert_eq!(title, game_title());
        assert_eq!(what, up(&["landing closes", "app opens", "game tabs", "game rows", "radio update", "game update"]));
        close_settings();

        if radio_there {
            landing(&ROWS_BEFORE);
            // A press of ours that never opened anything must not take the next row's place.
            press(MODS);
            press(VISE_ROW);
            CR_PENDING.store(true, Ordering::Release);
            let (title, what) = settings_screen();
            assert_eq!(title, CR_TITLE);
            assert_eq!(what, ["landing closes", "app opens", "radio tabs", "radio rows", "radio update", "game update"]);
            assert!(!pause_menu_is_ours());
            close_settings();
            assert_eq!(self::title(), game_title());
        }
    }
    // Another app after our press, or a message that is no press, leaves the game's Settings alone.
    landing(&ROWS_BEFORE);
    press(MODS);
    launch(0x9999);
    assert_eq!(settings_screen().0, game_title());
    close_settings();
    landing(&ROWS_BEFORE);
    assert_eq!(unsafe { slot(SELECT)(action(row(MODS)) as Ptr, 7, 0, 0) } & 0xFFFF_FFFF, 0);
    assert_eq!(settings_screen().0, game_title());
    close_settings();
}
fn pause_menu_is_ours() -> bool {
    bbc_mods::native_screen::showing_mods()
}

#[test]
fn radio_first() {
    alone("radio_first", "", || {
        game();
        radio(false);
        visf(true);
        every_screen_is_its_owners(true);
    });
}

#[test]
fn radio_first_with_its_own_button_hooks() {
    alone("radio_first_with_its_own_button_hooks", "", || {
        game();
        radio(true);
        visf(true);
        every_screen_is_its_owners(true);
    });
}

#[test]
fn radio_after() {
    alone("radio_after", "", || {
        game();
        visf(true);
        radio(true);
        every_screen_is_its_owners(true);
    });
}

#[test]
fn nobody_else() {
    alone("nobody_else", "", || {
        game();
        visf(true);
        every_screen_is_its_owners(false);
    });
}

/// The press goes some way the hook does not see: the row in focus when the sidebar closes decides.
#[test]
fn a_press_nobody_saw_is_told_by_the_focus() {
    alone("a_press_nobody_saw_is_told_by_the_focus", "", || {
        game();
        radio(false);
        visf(true);
        for _ in 0..2 {
            for (in_focus, seen, ours) in [
                (MODS, None, true),
                (SETTINGS, None, false),
                (VISE_ROW, None, false),
                (MODS, Some(SETTINGS), false),
                (SETTINGS, Some(MODS), true),
            ] {
                landing(&ROWS_BEFORE);
                focus(in_focus);
                if let Some(row) = seen {
                    assert_eq!(press(row), 1);
                }
                let (title, _) = settings_screen();
                assert_eq!(is_our_title(title), ours, "{in_focus:#x} {seen:x?}");
                close_settings();
            }
            // Closed without opening anything, and then the game's own.
            landing(&ROWS_BEFORE);
            focus(MODS);
            host_call(PAGE_LEAVE);
            landing(&ROWS_BEFORE);
            focus(SETTINGS);
            press(SETTINGS);
            assert_eq!(settings_screen().0, game_title());
            close_settings();
        }
    });
}

fn wait(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
/// The Settings app is launched and filled, whatever the page does.
fn launched() -> usize {
    launch(0x7241_7E17);
    filled(mem(0x4000)).0
}
fn set_label(button: usize, label: u32) {
    unsafe { w32(r64(r64(button + 0x170)) + 0x198, label) };
}

/// The order in the log of 22 December: made, ready 10 us later, and the press seconds after. Fork 11 forgot its
/// button at "ready" and never knew its own press.
#[test]
fn the_press_comes_seconds_after_the_page_is_ready() {
    alone("the_press_comes_seconds_after_the_page_is_ready", "", || {
        game();
        radio(false);
        visf(true);
        for round in 0..6 {
            for mouse in [true, false] {
                for (label, ours) in [(MODS, true), (SETTINGS, false), (MODS, true), (OTHER_ROW, false), (VISE_ROW, false)] {
                    // The launch before the page goes, after it, or after it went by both ways out.
                    for order in 0..3 {
                        landing(&ROWS_BEFORE);
                        assert_eq!(labels(), ROWS_AFTER);
                        wait(if round == 0 && order == 0 && label == MODS { 2_300 } else { 1 });
                        // The mouse presses without the sidebar's focus; the keys walk down to the row.
                        if !mouse {
                            for l in ROWS_AFTER {
                                focus(l);
                                if l == label {
                                    break;
                                }
                            }
                        }
                        assert_eq!(press(label), 1);
                        if order > 0 {
                            if order == 2 {
                                host_call(PAGE_COVERED);
                                host_call(PAGE_LEAVE_FORCED);
                            }
                            host_call(PAGE_LEAVE);
                        }
                        assert_eq!(is_our_title(launched()), ours, "{round} mouse {mouse} {label:#x} order {order}");
                        close_settings();
                        assert_eq!(title(), game_title());
                    }
                }
            }
        }
    });
}

#[test]
fn an_address_used_again_is_not_ours() {
    alone("an_address_used_again_is_not_ours", "", || {
        game();
        visf(true);
        // The page is still there and the button at that address is another row now.
        landing(&ROWS_BEFORE);
        let ours = row(MODS);
        set_label(ours, OTHER_ROW);
        unsafe { slot(SELECT)(action(ours) as Ptr, ACCEPT, 0, 0) };
        assert_eq!(launched(), game_title());
        close_settings();
        // The page went, and something else presses at the address.
        landing(&ROWS_BEFORE);
        let ours = row(MODS);
        host_call(PAGE_LEAVE);
        unsafe { slot(SELECT)(action(ours) as Ptr, ACCEPT, 0, 0) };
        assert_eq!(launched(), game_title());
        close_settings();
        // The other way about: a row the game made again after we looked is found in the page.
        landing(&ROWS_BEFORE);
        let again = button(MODS);
        unsafe {
            let panel = PANEL.load(Ordering::Acquire);
            let mut kids = children(panel);
            kids[3] = again;
            set_children(panel, &kids);
        }
        assert_eq!(press(MODS), 1);
        host_call(PAGE_LEAVE);
        assert!(is_our_title(launched()));
        close_settings();
        // And a new page wipes a press that opened nothing.
        landing(&ROWS_BEFORE);
        press(MODS);
        host_call(PAGE_LEAVE);
        landing(&ROWS_BEFORE);
        assert_eq!(launched(), game_title());
    });
}

#[test]
fn what_happens_between_the_press_and_the_screen() {
    alone("what_happens_between_the_press_and_the_screen", "", || {
        game();
        visf(true);
        // Other rows get messages while the page goes.
        landing(&ROWS_BEFORE);
        let other = unsafe { action(row(OTHER_ROW)) };
        press(MODS);
        host_call(PAGE_LEAVE);
        unsafe { slot(SELECT)(other as Ptr, ACCEPT, 0, 0) };
        assert!(is_our_title(launched()));
        close_settings();
        // The launch runs twice before the screen is filled; and once more later, which is the game's.
        landing(&ROWS_BEFORE);
        press(MODS);
        host_call(PAGE_LEAVE);
        launch(0x7241_7E17);
        assert!(is_our_title(launched()));
        close_settings();
        assert_eq!(launched(), game_title());
        close_settings();
        // The screen takes its time.
        landing(&ROWS_BEFORE);
        press(MODS);
        wait(2_500);
        host_call(PAGE_LEAVE);
        launch(0x7241_7E17);
        wait(3_500);
        assert!(is_our_title(filled(mem(0x4000)).0));
        close_settings();
        // Covered by the screen and back in sight with the same rows, with the press seen and not.
        landing(&ROWS_BEFORE);
        for _ in 0..3 {
            for (label, ours) in [(SETTINGS, false), (MODS, true)] {
                for seen in [true, false] {
                    focus(label);
                    if seen {
                        assert_eq!(press(label), 1);
                    }
                    host_call(PAGE_COVERED);
                    assert_eq!(is_our_title(launched()), ours, "{label:#x} seen {seen}");
                    close_settings();
                    host_call(PAGE_BACK);
                }
            }
        }
    });
}

#[test]
fn off_is_fork_7() {
    alone("off_is_fork_7", "", || {
        // Next to the radio: texts only, nothing else touched.
        game();
        radio(false);
        let before = places();
        visf(false);
        assert_eq!(places(), before);
        assert_texts_only();
        landing(&ROWS_BEFORE);
        assert_eq!(labels(), ROWS_BEFORE);
        // Alone: the original menu with the original launch slot, none of the new hooks.
        game();
        let before = places().1;
        pause_entries::install(base());
        let now = places().1;
        let changed: Vec<usize> = (0..SLOTS.len()).filter(|&i| now[i] != before[i]).map(|i| SLOTS[i].0).collect();
        assert_eq!(changed, [PAGE_ENTER, PAGE_EXIT, CLOSED, APP_EXIT]);
    });
}

#[test]
fn a_failure_half_way_leaves_only_the_texts() {
    alone("a_failure_half_way_leaves_only_the_texts", "", || {
        game();
        radio(false);
        let slots = places().1;
        FAIL_AT.store(base() + UPDATE, Ordering::Release);
        visf(true);
        assert_eq!(places().1, slots, "the slots are given back");
        assert_texts_only();
        landing(&ROWS_BEFORE);
        assert_eq!(labels(), ROWS_BEFORE);
        press(SETTINGS);
        let (title, what) = settings_screen();
        assert_eq!(title, game_title());
        assert_eq!(what, ["landing closes", "app opens", "game tabs", "game rows", "radio update", "game update"]);
        close_settings();
        CR_PENDING.store(true, Ordering::Release);
        assert_eq!(settings_screen().0, CR_TITLE);
    });
}

#[test]
fn anything_unknown_is_found_before_the_first_change() {
    alone("anything_unknown_is_found_before_the_first_change", "", || {
        // Bytes that are neither the game's nor a jump.
        game();
        radio(false);
        unsafe { put(base() + ROWS, &[0xCC; 8]) };
        let before = places();
        visf(true);
        assert_eq!(places(), before);
        assert_texts_only();
        // A slot that does not hold code.
        game();
        unsafe { w64(base() + RUN, mem(0x10)) };
        let before = places();
        pause_entries::install(base());
        assert_eq!(places(), before);
        assert_texts_only();
        // Everything held by others: nothing shows which game version this is.
        game();
        radio(true);
        for at in [PAGE_EXIT, PAGE_LEAVE_FORCED, PAGE_LEAVE, PAGE_COVERED, PAGE_BACK] {
            unsafe { w64(base() + at, cr_run as *const () as usize) };
        }
        let before = places();
        pause_entries::install(base());
        assert_eq!(places(), before);
        assert_texts_only();
    });
}

const INI: &str = "; my notes\r\n\r\nt.one = 1\r\nother.mod = si\r\n";

#[test]
fn looking_changes_nothing_and_a_change_keeps_the_file() {
    alone("looking_changes_nothing_and_a_change_keeps_the_file", INI, || {
        let path = std::env::var("BBC_MODS_INI").unwrap();
        let read = || std::fs::read_to_string(&path).unwrap();
        let written = || std::fs::metadata(&path).unwrap().modified().unwrap();
        let wait = || std::thread::sleep(std::time::Duration::from_millis(900));
        game();
        radio(false);
        visf(true);
        landing(&ROWS_BEFORE);
        press(MODS);
        settings_screen();
        let stamp = written();
        // Every item reports the value it already shows.
        let items: Vec<usize> = SECTIONS
            .lock()
            .unwrap()
            .iter()
            .flat_map(|s| unsafe { (0..r32(s + 4) as usize).map(|i| r64(r64(s + 8) + i * 8)).collect::<Vec<_>>() })
            .collect();
        let slider = |item: usize| unsafe { r32(item + 0x34) } == 0xE870_16BD;
        let apply = |item: usize| unsafe {
            let iface = item + if slider(item) { 0x60 } else { 0x48 };
            let f: F4 = std::mem::transmute(r64(r64(iface) + 8));
            f(iface as Ptr, 0, 0, iface + 0x0C);
        };
        assert_eq!(items.len(), 3);
        items.iter().for_each(|i| apply(*i));
        let key = *items.iter().find(|i| slider(**i)).unwrap();
        assert_eq!(unsafe { r32(key + 0x68) }, 2, "the value set by hand is the one shown");
        wait();
        assert_eq!(SETS.load(Ordering::Acquire), 0);
        assert_eq!((read(), written()), (INI.to_owned(), stamp));
        // One switch turned off: only its value changes.
        let one = *items.iter().find(|i| !slider(**i)).unwrap();
        unsafe { put(one + 0x54, &[0]) };
        apply(one);
        wait();
        assert_eq!(SETS.load(Ordering::Acquire), 1);
        assert_eq!(read(), INI.replace("t.one = 1", "t.one = 0"));
        assert_eq!(PICK.load(Ordering::Acquire), 2);
    });
}
