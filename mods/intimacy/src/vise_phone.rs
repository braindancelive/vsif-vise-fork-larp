//! Fork: hands VISF's home screen apps to VISE's phone when `vise_core.dll` is loaded.
//!
//! VISE splits the home screen into pages of 16 tiles, and moving down from the fourth row turns
//! the page. A tile that VISF appends by itself lands at slot 16 or later of page 1: moving onto
//! it turns the page before it can be opened, and the page turn clears it. An app registered with
//! VISE gets a real slot on a page, next to the other mods' apps.
//!
//! - Registration (`phone_app_add` / `phone_app_remove`) runs from `script_tick`: VISE 0.9.5
//!   refuses it unless a game script thread is current. It is only done while the phone is away.
//! - Launches (`phone_app_poll`) are read once per frame from `tick`.
//! - Without VISE, or if it refuses, `place` says `Native` and VISF adds its own tile as upstream.
//!
//! The table layout, the statuses and the app names follow `ui/vise_bridge.rs` of
//! QQxiaoming/VISF-port-vise (GPL-3.0), checked against the table built by VISE 0.9.5.

use std::ffi::{CStr, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

const API_VERSION: u32 = 1;
const OFFSET_APP_ADD: usize = 144;
const OFFSET_APP_REMOVE: usize = 152;
const OFFSET_APP_POLL: usize = 384;
const MIN_API_SIZE: u32 = 392;
const OFFSET_PICTURE_RELEASE: usize = 296;
const OFFSET_PICTURE_RGBA: usize = 592;
const MIN_PICTURE_API_SIZE: u32 = 600;
const API_WORDS: usize = 512;

const OK: i32 = 0;
const NOT_FOUND: i32 = 6;
/// With an id: accepted, shown at the next home screen fill. Without one: not callable from here.
const UNAVAILABLE: i32 = 7;

const PROBE_EVERY_MS: u64 = 1_000;
const RETRY_MS: u64 = 250;
const REFUSED_RETRY_MS: u64 = 5_000;
/// Calls without a usable script thread before the app falls back to VISF's own tile.
const MAX_TRIES: u32 = 40;
/// How long an app may wait for VISE before VISF adds its own tile.
const MAX_WAIT_MS: u64 = 20_000;

type GetApi = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type AppAdd = unsafe extern "C" fn(*mut c_void, *const i8, *const i8, u64, *mut u32) -> i32;
type AppRemove = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type AppPoll = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    Fappages,
    Pester,
    Strangers,
}
const APPS: [App; 3] = [App::Fappages, App::Pester, App::Strangers];

impl App {
    fn id_and_label(self) -> (&'static CStr, &'static CStr) {
        match self {
            App::Fappages => (c"visf.fappages", c"Fappages"),
            App::Pester => (c"visf.pester", c"Pester"),
            App::Strangers => (c"visf.strangers", c"Strangers"),
        }
    }
    /// The icon to register now: the mod's own picture if there is one. `None` while it is being loaded.
    fn icon_now(self, now: u64) -> Option<u64> {
        use crate::photos::{AppIcon, icon};
        match self {
            App::Fappages => icon(AppIcon::Fappages, self.icon(), now),
            App::Pester => icon(AppIcon::Pester, self.icon(), now),
            App::Strangers => Some(self.icon()),
        }
    }
    /// The texture the app's own tile uses. VISE takes any key that is not one of its pictures as is.
    fn icon(self) -> u64 {
        match self {
            App::Fappages => crate::fappages::TEX_APP_ICON_FAPPAGES,
            App::Pester => crate::pester::TEX_APP_ICON_DATING,
            App::Strangers => crate::pester::TEX_APP_ICON_STRANGERS,
        }
    }
}

/// Who draws an app's home screen tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Place {
    /// VISF adds it, as upstream.
    Native = 0,
    /// VISE has it on one of its pages.
    Vise = 1,
    /// VISE is loaded and has not taken it yet: not drawn, since VISF's own tile could not be opened.
    Waiting = 2,
}

#[derive(Clone, Copy)]
struct Api {
    ctx: usize,
    add: AppAdd,
    remove: AppRemove,
    poll: AppPoll,
}

#[derive(Clone, Copy)]
enum Link {
    /// `vise_core.dll` is not loaded.
    Absent,
    /// Loaded, table not published yet.
    NotReady,
    Unsupported,
    Ready(Api),
}

#[derive(Clone, Copy)]
struct Tile {
    id: u32,
    tries: u32,
    next_try: u64,
    waiting_since: Option<u64>,
    refused: bool,
}
impl Tile {
    const NEW: Tile = Tile { id: 0, tries: 0, next_try: 0, waiting_since: None, refused: false };
}

struct Home {
    link: Link,
    next_probe: u64,
    want: [bool; 3],
    tiles: [Tile; 3],
}

static HOME: Mutex<Home> = Mutex::new(Home::new());
/// Set when `script_tick` has something to register or remove.
static SCRIPT_WORK: AtomicBool = AtomicBool::new(false);
static PLACES: [AtomicU8; 3] = [const { AtomicU8::new(Place::Native as u8) }; 3];
static WANTED: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];
static LOGGED_REFRESHES: AtomicU32 = AtomicU32::new(0);
/// `picture_rgba` of the table, 0 without a VISE that has it.
static PICTURE_FN: AtomicUsize = AtomicUsize::new(0);
static PICTURE_CTX: AtomicUsize = AtomicUsize::new(0);
static PICTURE_RELEASE_FN: AtomicUsize = AtomicUsize::new(0);

pub type PictureRelease = unsafe extern "C" fn(*mut c_void, u64) -> i32;

/// Takes a picture of ours out of VISE by its key.
pub fn picture_release_api() -> Option<(usize, PictureRelease)> {
    let f = PICTURE_RELEASE_FN.load(Ordering::Acquire);
    // SAFETY: the entry of VISE's table at `OFFSET_PICTURE_RELEASE`, inside the size it declares.
    (f != 0).then(|| (PICTURE_CTX.load(Ordering::Relaxed), unsafe { std::mem::transmute::<usize, PictureRelease>(f) }))
}

pub fn picture_api() -> Option<(usize, crate::photos::PictureRgba)> {
    let f = PICTURE_FN.load(Ordering::Acquire);
    // SAFETY: the entry of VISE's table at `OFFSET_PICTURE_RGBA`, inside the size it declares.
    (f != 0).then(|| (PICTURE_CTX.load(Ordering::Relaxed), unsafe { std::mem::transmute::<usize, crate::photos::PictureRgba>(f) }))
}

impl Home {
    const fn new() -> Self {
        Home { link: Link::Absent, next_probe: 0, want: [false; 3], tiles: [Tile::NEW; 3] }
    }

    fn pending(&self, i: usize, now: u64) -> bool {
        self.want[i] != (self.tiles[i].id != 0) && now >= self.tiles[i].next_try
    }

    /// Per-frame part. Returns the app the player opened, if any.
    fn frame(&mut self, want: [bool; 3], phone_open: bool, now: u64) -> (Option<App>, bool) {
        self.want = want;
        for (tile, want) in self.tiles.iter_mut().zip(want) {
            if !want || tile.id != 0 {
                tile.waiting_since = None;
            } else if tile.waiting_since.is_none() {
                tile.waiting_since = Some(now);
            }
        }
        let Link::Ready(api) = self.link else {
            return (None, false);
        };
        let mut opened = None;
        for (tile, app) in self.tiles.iter_mut().zip(APPS) {
            // Each accepted press counts once; several in one go open the app once.
            for _ in 0..8 {
                if tile.id == 0 {
                    break;
                }
                let mut id = 0;
                let status = unsafe { (api.poll)(api.ctx as *mut c_void, tile.id, &mut id) };
                if status != OK {
                    tracing::warn!("intimacy/vise_phone: VISE lost {app:?} (id {:#010x}, status {status}); registering it again", tile.id);
                    *tile = Tile { next_try: now + RETRY_MS, ..Tile::NEW };
                    break;
                }
                if id != tile.id {
                    break;
                }
                opened = Some(app);
            }
        }
        // Adding or removing with the phone out would change the page under the player's selection.
        let work = !phone_open && (0..APPS.len()).any(|i| self.pending(i, now));
        (opened, work)
    }

    /// Script-thread part: brings VISE's list in line with what VISF wants shown.
    fn sync(&mut self, now: u64) {
        let Link::Ready(api) = self.link else { return };
        let ctx = api.ctx as *mut c_void;
        for (i, app) in APPS.into_iter().enumerate() {
            if !self.pending(i, now) {
                continue;
            }
            let tile = &mut self.tiles[i];
            if !self.want[i] {
                let status = unsafe { (api.remove)(ctx, tile.id) };
                if status == OK || status == NOT_FOUND {
                    tracing::info!("intimacy/vise_phone: removed {app:?} from VISE's phone (id {:#010x})", tile.id);
                    *tile = Tile::NEW;
                } else {
                    tile.next_try = now + RETRY_MS;
                }
                continue;
            }
            let Some(icon) = app.icon_now(now) else {
                tile.next_try = now + RETRY_MS;
                continue;
            };
            let (name, label) = app.id_and_label();
            let mut id = 0;
            let status = unsafe { (api.add)(ctx, name.as_ptr(), label.as_ptr(), icon, &mut id) };
            if id != 0 && (status == OK || status == UNAVAILABLE) {
                tracing::info!(
                    "intimacy/vise_phone: {app:?} registered with VISE's phone (id {id:#010x}, status {status}, after {} failed tries)",
                    tile.tries
                );
                *tile = Tile { id, ..Tile::NEW };
                continue;
            }
            if status != UNAVAILABLE && icon != app.icon() {
                crate::photos::icon_refused(status);
                tile.next_try = now + RETRY_MS;
                continue;
            }
            tile.tries += 1;
            if status == UNAVAILABLE && tile.tries < MAX_TRIES {
                tile.next_try = now + RETRY_MS;
                continue;
            }
            if !tile.refused {
                tracing::warn!("intimacy/vise_phone: VISE refused {app:?} (status {status}, {} tries); using VISF's own tile", tile.tries);
            }
            tile.refused = true;
            tile.next_try = now + REFUSED_RETRY_MS;
        }
    }

    fn place(&self, i: usize, now: u64) -> Place {
        let tile = &self.tiles[i];
        if tile.id != 0 {
            return Place::Vise;
        }
        let waited = tile.waiting_since.map_or(0, |t| now.saturating_sub(t));
        match self.link {
            Link::Absent | Link::Unsupported => Place::Native,
            _ if tile.refused || waited >= MAX_WAIT_MS => Place::Native,
            _ => Place::Waiting,
        }
    }
}

fn read_link() -> Link {
    let name: Vec<u16> = "vise_core.dll\0".encode_utf16().collect();
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return Link::Absent;
    }
    let Some(f) = (unsafe { GetProcAddress(module, c"vise_core_get_gameui_api".as_ptr().cast()) }) else {
        tracing::warn!("intimacy/vise_phone: this VISE has no game UI table; using VISF's own tiles");
        return Link::Unsupported;
    };
    let get_api: GetApi = unsafe { std::mem::transmute(f) };
    let mut table = [0u64; API_WORDS];
    if unsafe { get_api(table.as_mut_ptr().cast(), size_of_val(&table) as u32) } == 0 {
        return Link::NotReady;
    }
    parse_table(&table)
}

fn parse_table(table: &[u64; API_WORDS]) -> Link {
    let (size, version) = (table[0] as u32, (table[0] >> 32) as u32);
    let (available, ctx) = (table[1] as u32, table[2] as usize);
    if version == API_VERSION && (available == 0 || ctx == 0) {
        return Link::NotReady;
    }
    let slot = |offset: usize| table[offset / 8] as usize;
    let (add, remove, poll) = (slot(OFFSET_APP_ADD), slot(OFFSET_APP_REMOVE), slot(OFFSET_APP_POLL));
    if version != API_VERSION || size < MIN_API_SIZE || add == 0 || remove == 0 || poll == 0 {
        tracing::warn!("intimacy/vise_phone: VISE's game UI table is not usable (version {version}, {size} bytes); using VISF's own tiles");
        return Link::Unsupported;
    }
    tracing::info!("intimacy/vise_phone: VISE's phone found (table version {version}, {size} bytes)");
    let picture = if size >= MIN_PICTURE_API_SIZE { slot(OFFSET_PICTURE_RGBA) } else { 0 };
    PICTURE_CTX.store(ctx, Ordering::Relaxed);
    PICTURE_RELEASE_FN.store(slot(OFFSET_PICTURE_RELEASE), Ordering::Release);
    PICTURE_FN.store(picture, Ordering::Release);
    // SAFETY: append-only v1 table; `size` covers the three entries.
    unsafe {
        Link::Ready(Api {
            ctx,
            add: std::mem::transmute::<usize, AppAdd>(add),
            remove: std::mem::transmute::<usize, AppRemove>(remove),
            poll: std::mem::transmute::<usize, AppPoll>(poll),
        })
    }
}

/// Once per frame, after the apps updated whether they are shown. Returns the app to open.
pub fn tick(want: [bool; 3], phone_open: bool) -> Option<App> {
    let now = crate::now_ms();
    let Ok(mut home) = HOME.try_lock() else { return None };
    if matches!(home.link, Link::Absent | Link::NotReady) && now >= home.next_probe {
        home.next_probe = now + PROBE_EVERY_MS;
        home.link = read_link();
    }
    let (opened, work) = home.frame(want, phone_open, now);
    for (shown, want) in WANTED.iter().zip(want) {
        shown.store(want, Ordering::Release);
    }
    if let Some(app) = opened {
        tracing::info!("intimacy/vise_phone: {app:?} opened from VISE's home screen");
    }
    publish(&home, now);
    SCRIPT_WORK.store(work, Ordering::Release);
    opened
}

fn publish(home: &Home, now: u64) {
    for (i, place) in PLACES.iter().enumerate() {
        place.store(home.place(i, now) as u8, Ordering::Release);
    }
}

/// Called from natives that game scripts run, so a script thread is current. Free when idle.
#[inline]
pub fn script_tick() {
    crate::photos::script_tick();
    crate::scene_panel::script_tick();
    if SCRIPT_WORK.load(Ordering::Acquire) {
        run_script_work();
    }
}

#[cold]
fn run_script_work() {
    let Ok(mut home) = HOME.try_lock() else { return };
    if !SCRIPT_WORK.swap(false, Ordering::AcqRel) {
        return;
    }
    let now = crate::now_ms();
    home.sync(now);
    publish(&home, now);
}

pub fn place(app: App) -> Place {
    match PLACES[app as usize].load(Ordering::Acquire) {
        0 => Place::Native,
        1 => Place::Vise,
        _ => Place::Waiting,
    }
}

/// One line per home screen refresh (the first 40), with who draws each app.
pub fn log_refresh(tiles_before: u32, tiles_after: u32) {
    if LOGGED_REFRESHES.fetch_add(1, Ordering::Relaxed) < 40 {
        let who = |app: App| if WANTED[app as usize].load(Ordering::Acquire) { format!("{:?}", place(app)) } else { "Off".to_owned() };
        tracing::info!(
            "intimacy/vise_phone: home screen filled ({tiles_before} tiles, {tiles_after} after VISF): Fappages={} Pester={} Strangers={}",
            who(App::Fappages),
            who(App::Pester),
            who(App::Strangers)
        );
    }
}

#[cfg(test)]
pub fn set_picture_api(f: Option<crate::photos::PictureRgba>) {
    PICTURE_FN.store(f.map_or(0, |f| f as *const () as usize), Ordering::Release);
}

#[cfg(test)]
pub fn set_picture_release(f: Option<PictureRelease>) {
    PICTURE_RELEASE_FN.store(f.map_or(0, |f| f as *const () as usize), Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: usize = 16;
    const COLUMNS: usize = 4;

    /// Model of VISE's phone as seen in its log and code: pages of 16, moving down from the fourth
    /// row turns the page and refills the grid, registering needs a script thread, and a press on
    /// a registered tile is counted until it is polled.
    struct Fake {
        others: usize,
        apps: Vec<(u32, String, u64, u32)>, // id, name, icon, presses
        next_id: u32,
        script_thread: bool,
        room: usize,
        phone_out: bool,
        page: usize,
        slot: usize,
        changes_with_phone_out: usize,
    }

    unsafe extern "C" fn fake_add(ctx: *mut c_void, name: *const i8, _label: *const i8, icon: u64, id: *mut u32) -> i32 {
        let f = unsafe { &mut *ctx.cast::<Fake>() };
        unsafe { *id = 0 };
        if !f.script_thread {
            return UNAVAILABLE;
        }
        if f.apps.len() >= f.room {
            return 5;
        }
        f.changes_with_phone_out += f.phone_out as usize;
        let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap().to_owned();
        let at = f.apps.iter().position(|a| a.1 == name).unwrap_or_else(|| {
            f.apps.push((f.next_id, name, icon, 0));
            f.next_id += 1;
            f.apps.len() - 1
        });
        unsafe { *id = f.apps[at].0 };
        if f.phone_out { OK } else { UNAVAILABLE }
    }
    unsafe extern "C" fn fake_remove(ctx: *mut c_void, id: u32) -> i32 {
        let f = unsafe { &mut *ctx.cast::<Fake>() };
        if !f.script_thread {
            return UNAVAILABLE;
        }
        f.changes_with_phone_out += f.phone_out as usize;
        match f.apps.iter().position(|a| a.0 == id) {
            Some(i) => {
                f.apps.remove(i);
                OK
            }
            None => NOT_FOUND,
        }
    }
    unsafe extern "C" fn fake_poll(ctx: *mut c_void, id: u32, opened: *mut u32) -> i32 {
        let f = unsafe { &mut *ctx.cast::<Fake>() };
        unsafe { *opened = 0 };
        match f.apps.iter_mut().find(|a| a.0 == id) {
            Some(a) => {
                if a.3 > 0 {
                    a.3 -= 1;
                    unsafe { *opened = id };
                }
                OK
            }
            None => NOT_FOUND,
        }
    }

    impl Fake {
        fn new(others: usize) -> Box<Fake> {
            Box::new(Fake {
                others,
                apps: Vec::new(),
                next_id: 0x4C41_5001,
                script_thread: true,
                room: 32,
                phone_out: false,
                page: 0,
                slot: 0,
                changes_with_phone_out: 0,
            })
        }
        fn api(&mut self) -> Api {
            Api { ctx: self as *mut Fake as usize, add: fake_add, remove: fake_remove, poll: fake_poll }
        }
        fn total(&self) -> usize {
            self.others + self.apps.len()
        }
        fn pages(&self) -> usize {
            self.total().div_ceil(PAGE)
        }
        fn tiles_on(&self, page: usize) -> usize {
            self.total().saturating_sub(page * PAGE).min(PAGE)
        }
        fn take_out(&mut self) {
            (self.phone_out, self.page, self.slot) = (true, 0, 0);
        }
        fn turn(&mut self, page: usize, slot: usize) {
            self.page = page;
            self.slot = slot.min(self.tiles_on(page) - 1);
        }
        fn down(&mut self) {
            if self.slot + COLUMNS < self.tiles_on(self.page) {
                self.slot += COLUMNS;
            } else if self.page + 1 < self.pages() {
                self.turn(self.page + 1, self.slot % COLUMNS);
            }
        }
        fn up(&mut self) {
            if self.slot >= COLUMNS {
                self.slot -= COLUMNS;
            } else if self.page > 0 {
                let last_row = (self.tiles_on(self.page - 1) - 1) / COLUMNS * COLUMNS;
                self.turn(self.page - 1, last_row + self.slot % COLUMNS);
            }
        }
        fn sideways(&mut self, column: usize) {
            self.slot = (self.slot / COLUMNS * COLUMNS + column).min(self.tiles_on(self.page) - 1);
        }
        /// Name of the selected tile, or "other".
        fn selected(&self) -> &str {
            let i = self.page * PAGE + self.slot;
            if i < self.others { "other" } else { &self.apps[i - self.others].1 }
        }
        fn press(&mut self) {
            let i = self.page * PAGE + self.slot;
            if i >= self.others {
                self.apps[i - self.others].3 += 1;
            }
        }
        /// Goes down from the first tile until `name` can be selected.
        fn go_to(&mut self, name: &str) {
            self.take_out();
            for _ in 0..40 {
                for column in 0..COLUMNS {
                    self.sideways(column);
                    if self.selected() == name {
                        return;
                    }
                }
                self.sideways(0);
                self.down();
            }
            panic!("{name} cannot be reached");
        }
    }

    fn ready(f: &mut Fake) -> Home {
        Home { link: Link::Ready(f.api()), ..Home::new() }
    }
    /// A frame plus the script work it asked for.
    fn step(h: &mut Home, f: &Fake, want: [bool; 3], now: u64) -> Option<App> {
        let (opened, work) = h.frame(want, f.phone_out, now);
        if work {
            h.sync(now);
        }
        opened
    }

    #[test]
    fn every_app_can_be_selected_and_opened_next_to_any_number_of_others() {
        for others in [15, 16, 17, 32] {
            for want in [[true, true, false], [true, true, true]] {
                let mut f = Fake::new(others);
                let mut h = ready(&mut f);
                assert_eq!(step(&mut h, &f, want, 0), None);
                let shown: Vec<App> = APPS.into_iter().filter(|&a| want[a as usize]).collect();
                assert_eq!(f.total(), others + shown.len(), "nobody's tile is lost");
                let mut now = 10;
                for app in &shown {
                    assert_eq!(h.place(*app as usize, now), Place::Vise);
                    f.go_to(app.id_and_label().0.to_str().unwrap());
                    assert!(f.slot < PAGE, "a real slot of the page");
                    assert_eq!(step(&mut h, &f, want, now), None, "selecting does not open");
                    f.press();
                    assert_eq!(step(&mut h, &f, want, now + 1), Some(*app));
                    assert_eq!(step(&mut h, &f, want, now + 2), None, "opens once");
                    // Back to the home screen, then through every page and back, twice.
                    f.take_out();
                    for _ in 0..2 {
                        (0..20).for_each(|_| f.down());
                        assert_eq!(f.page, f.pages() - 1);
                        (0..20).for_each(|_| f.up());
                        assert_eq!((f.page, f.slot / COLUMNS), (0, 0));
                    }
                    assert_eq!(f.total(), others + shown.len());
                    assert_eq!(h.place(*app as usize, now), Place::Vise);
                    now += 10;
                }
                assert_eq!(f.changes_with_phone_out, 0);
            }
        }
    }

    #[test]
    fn from_the_last_row_of_page_one_down_reaches_the_apps() {
        let mut f = Fake::new(16);
        let mut h = ready(&mut f);
        step(&mut h, &f, [true, true, false], 0);
        f.take_out();
        f.slot = 12;
        f.down();
        assert_eq!((f.page, f.selected()), (1, "visf.fappages"));
        f.sideways(1);
        assert_eq!(f.selected(), "visf.pester");
        f.up();
        assert_eq!((f.page, f.slot), (0, 13), "back to page one, same column");
    }

    #[test]
    fn phone_out_postpones_adding_and_removing() {
        let mut f = Fake::new(20);
        let mut h = ready(&mut f);
        f.take_out();
        step(&mut h, &f, [true, true, false], 0);
        assert!(f.apps.is_empty());
        assert_eq!(h.place(0, 0), Place::Waiting, "no tile that turns the page");
        f.phone_out = false;
        step(&mut h, &f, [true, true, false], 10);
        assert_eq!(f.apps.len(), 2);
        f.take_out();
        step(&mut h, &f, [false; 3], 20);
        assert_eq!(f.apps.len(), 2, "a mission starts with the phone out");
        f.phone_out = false;
        step(&mut h, &f, [false; 3], 30);
        assert!(f.apps.is_empty());
        step(&mut h, &f, [true, true, false], 40);
        assert_eq!(f.apps.len(), 2);
        assert_eq!(f.changes_with_phone_out, 0);
    }

    #[test]
    fn waits_for_a_script_thread_and_falls_back_if_there_is_none() {
        let mut f = Fake::new(16);
        let mut h = ready(&mut f);
        f.script_thread = false;
        step(&mut h, &f, [true, false, false], 0);
        assert_eq!(h.place(0, 0), Place::Waiting);
        f.script_thread = true;
        step(&mut h, &f, [true, false, false], RETRY_MS);
        assert_eq!(h.place(0, RETRY_MS), Place::Vise);

        let mut f = Fake::new(16);
        let mut h = ready(&mut f);
        f.script_thread = false;
        let mut now = 0;
        while !h.tiles[0].refused {
            step(&mut h, &f, [true, false, false], now);
            now += RETRY_MS;
            assert!(now < 60_000);
        }
        assert_eq!(h.place(0, now), Place::Native);
        f.script_thread = true;
        step(&mut h, &f, [true, false, false], now + REFUSED_RETRY_MS);
        assert_eq!(h.place(0, now + REFUSED_RETRY_MS), Place::Vise, "taken over once VISE accepts");
    }

    #[test]
    fn a_full_or_forgetful_vise_keeps_the_apps_available() {
        let mut f = Fake::new(16);
        f.room = 1;
        let mut h = ready(&mut f);
        step(&mut h, &f, [true, true, false], 0);
        assert_eq!((h.place(0, 0), h.place(1, 0)), (Place::Vise, Place::Native));
        f.apps.clear();
        assert_eq!(step(&mut h, &f, [true, false, false], 10), None);
        assert_eq!(h.tiles[0].id, 0);
        step(&mut h, &f, [true, false, false], 10 + RETRY_MS);
        assert_eq!(h.place(0, 300), Place::Vise);
    }

    #[test]
    fn without_vise_the_tiles_are_visfs_own() {
        let mut h = Home::new();
        for now in [0, 1_000, 60_000] {
            assert_eq!(h.frame([true; 3], false, now), (None, false));
            assert!((0..3).all(|i| h.place(i, now) == Place::Native));
        }
        h.link = Link::Unsupported;
        assert_eq!(h.place(0, 60_000), Place::Native);
        // Loaded but never ready: VISF's own tiles after a while.
        let mut h = Home { link: Link::NotReady, ..Home::new() };
        h.frame([true; 3], false, 0);
        assert_eq!(h.place(0, 100), Place::Waiting);
        assert_eq!(h.place(0, MAX_WAIT_MS), Place::Native);
        assert!(matches!(read_link(), Link::Absent), "no vise_core.dll in this process");
    }

    #[test]
    fn table_of_vise_0_9_5() {
        let mut t = [0u64; API_WORDS];
        t[0] = 0x2F0 | (1 << 32); // 752 bytes, version 1
        t[1] = 1;
        t[2] = 0x1000;
        t[OFFSET_APP_ADD / 8] = fake_add as *const () as u64;
        t[OFFSET_APP_REMOVE / 8] = fake_remove as *const () as u64;
        t[OFFSET_APP_POLL / 8] = fake_poll as *const () as u64;
        t[OFFSET_PICTURE_RGBA / 8] = 0x2000;
        t[OFFSET_PICTURE_RELEASE / 8] = 0x3000;
        assert!(matches!(parse_table(&t), Link::Ready(a) if a.ctx == 0x1000));
        assert!(picture_api().is_some_and(|(ctx, f)| ctx == 0x1000 && f as *const () as usize == 0x2000));
        assert!(picture_release_api().is_some_and(|(ctx, f)| ctx == 0x1000 && f as *const () as usize == 0x3000));
        for size in [392, 599] {
            let mut old = t;
            old[0] = size | (1 << 32);
            assert!(matches!(parse_table(&old), Link::Ready(_)), "the phone still works");
            assert!(picture_api().is_none(), "the table is too short for pictures");
        }
        let mut short = t;
        short[0] = 384 | (1 << 32);
        assert!(matches!(parse_table(&short), Link::Unsupported));
        let mut other = t;
        other[0] = 0x2F0 | (2 << 32);
        assert!(matches!(parse_table(&other), Link::Unsupported));
        let mut early = t;
        early[1] = 0;
        assert!(matches!(parse_table(&early), Link::NotReady));
    }

    static REFUSE_PICTURE: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" fn add_without_override(ctx: *mut c_void, name: *const i8, label: *const i8, icon: u64, id: *mut u32) -> i32 {
        if REFUSE_PICTURE.load(Ordering::Relaxed) && icon >> 48 == 0x7777 {
            unsafe { *id = 0 };
            return 2;
        }
        unsafe { fake_add(ctx, name, label, icon, id) }
    }
    unsafe extern "C" fn upload(_: *mut c_void, name: *const i8, _: u32, _: u32, _: *const u8, _: usize, key: *mut u64) -> i32 {
        let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap();
        unsafe { *key = 0x7777_0000_0000_0000 | name.len() as u64 };
        OK
    }
    /// The icons of [Fappages, Pester, Strangers] once everything is registered.
    fn registered_icons(on: bool, pictures: bool, files: bool) -> Vec<u64> {
        crate::photos::use_test_folder(if files { &[] } else { &["pester.png", "fappages.png"] });
        set_picture_api(pictures.then_some(upload));
        crate::photos::set_enabled(on);
        let mut f = Fake::new(3);
        let mut api = f.api();
        api.add = add_without_override;
        let mut h = Home { link: Link::Ready(api), ..Home::new() };
        for i in 0..200 {
            crate::photos::script_tick();
            step(&mut h, &f, [true; 3], i * 50);
            if f.apps.len() == 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(f.apps.len(), 3, "the apps are on the phone whatever happens to the icons");
        ["visf.fappages", "visf.pester", "visf.strangers"].map(|n| f.apps.iter().find(|a| a.1.contains(n.trim_start_matches("visf."))).unwrap().2).to_vec()
    }
    const STOCK: fn() -> Vec<u64> = || APPS.map(App::icon).to_vec();

    #[test]
    fn own_icons_when_loaded() {
        crate::photos::sim("vise_phone::tests::own_icons_when_loaded", || {
            let icons = registered_icons(true, true, true);
            assert_eq!(icons.iter().map(|i| i >> 48 == 0x7777).collect::<Vec<_>>(), [true, true, false]);
            assert_ne!(icons[0], icons[1]);
            assert_eq!(icons[2], STOCK()[2]);
        });
    }
    #[test]
    fn stock_icons_when_off() {
        crate::photos::sim("vise_phone::tests::stock_icons_when_off", || assert_eq!(registered_icons(false, true, true), STOCK()));
    }
    #[test]
    fn stock_icons_when_vise_has_no_pictures() {
        crate::photos::sim("vise_phone::tests::stock_icons_when_vise_has_no_pictures", || {
            assert_eq!(registered_icons(true, false, true), STOCK());
        });
    }
    #[test]
    fn stock_icons_when_files_are_missing() {
        crate::photos::sim("vise_phone::tests::stock_icons_when_files_are_missing", || {
            assert_eq!(registered_icons(true, true, false), STOCK());
        });
    }
    #[test]
    fn stock_icons_and_no_photos_when_vise_refuses_ours() {
        crate::photos::sim("vise_phone::tests::stock_icons_and_no_photos_when_vise_refuses_ours", || {
            REFUSE_PICTURE.store(true, Ordering::Relaxed);
            assert_eq!(registered_icons(true, true, true), STOCK());
            assert!(!crate::photos::enabled());
        });
    }
}
