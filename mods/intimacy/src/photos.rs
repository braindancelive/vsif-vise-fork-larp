//! Fork: Pester's portraits and the Pester and Fappages icons, read from PNG files next to the mod and
//! handed to VISE as its own pictures. No game file is touched. Off unless `intimacy.pester_photos` is on.
//!
//! - Files: `mods\intimacy\pester\*_<16 hex digits>.png` (the digits are the profile's `portrait_tex_id`)
//!   and `mods\intimacy\apps\{pester,fappages}.png`.
//! - VISE keeps 64 pictures for every mod together, so only the portrait on screen is loaded, into
//!   `SLOTS` names used in turn. The card on screen and the person in the chat keep theirs.
//! - Reading and decoding (Windows' own WIC) run on a worker thread. Handing the pixels over runs from
//!   `script_tick`: VISE refuses it unless a game script thread is current.
//! - Anything that goes wrong leaves the game's own picture in place and is written to the log once.
//!
//! `picture_rgba` and turning between names follow QQxiaoming/VISF-port-vise (GPL-3.0),
//! `ui/vise_bridge.rs` and `ui/pester.rs`. The table offset was checked in VISE 0.9.5.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_void};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};

const OK: i32 = 0;
/// VISE's 64 pictures are taken.
const FULL: i32 = 5;
/// Not from here or not yet.
const UNAVAILABLE: i32 = 7;

const SLOTS: usize = 4;
const SLOT_NAMES: [&CStr; SLOTS] =
    [c"visf.pester.photo.0", c"visf.pester.photo.1", c"visf.pester.photo.2", c"visf.pester.photo.3"];
const ICON_NAMES: [&CStr; 2] = [c"visf.pester.icon", c"visf.fappages.icon"];
const ICON_FILES: [&str; 2] = ["pester.png", "fappages.png"];

const MAX_FILE: u64 = 4 << 20;
const RETRY_MS: u64 = 100;
const FULL_RETRY_MS: u64 = 30_000;
/// The apps are registered with the game's icon if ours is not ready by then.
const ICON_WAIT_MS: u64 = 5_000;

pub type PictureRgba = unsafe extern "C" fn(*mut c_void, *const i8, u32, u32, *const u8, usize, *mut u64) -> i32;

static ON: AtomicBool = AtomicBool::new(false);
/// `script_tick` has something to do.
static WORK: AtomicBool = AtomicBool::new(false);
static ALBUM: Mutex<Option<Album>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pic {
    Icon(usize),
    Photo(u64),
}

#[derive(Debug, PartialEq)]
struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

type Decoded = (Pic, Result<Image, String>);

#[derive(Clone, Copy, Default)]
struct Slot {
    /// The portrait it holds, 0 when VISE has not been given this name yet.
    tex: u64,
    key: u64,
    used: u64,
}

struct Upload {
    pic: Pic,
    slot: usize,
    image: Image,
}

#[derive(Default)]
struct Album {
    slots: [Slot; SLOTS],
    icons: [u64; 2],
    icons_since: Option<u64>,
    shown: u64,
    next: u64,
    /// The person in the chat and the picture the chat opened with.
    chat: (u64, u64),
    asked: HashSet<Pic>,
    ready: HashMap<Pic, Image>,
    failed: HashSet<Pic>,
    clock: u64,
    retry_at: u64,
    told_full: bool,
    told_later: bool,
}

impl Album {
    fn key(&self, tex: u64) -> Option<u64> {
        self.slots.iter().find(|s| s.tex == tex && tex != 0).map(|s| s.key)
    }

    fn touch(&mut self, tex: u64) {
        self.clock += 1;
        if let Some(s) = self.slots.iter_mut().find(|s| s.tex == tex) {
            s.used = self.clock;
        }
    }

    fn show(&mut self, tex: u64, next: u64) {
        (self.shown, self.next) = (tex, next);
        self.touch(tex);
        // Portraits decoded for cards already passed by.
        self.ready.retain(|p, _| matches!(p, Pic::Icon(_)) || [Pic::Photo(tex), Pic::Photo(next)].contains(p));
    }

    /// Files to read now. Each is asked for once until its result is back.
    fn to_read(&mut self) -> Vec<Pic> {
        let photos = [self.shown, self.next].into_iter().filter(|&t| t != 0 && self.key(t).is_none()).map(Pic::Photo);
        let icons = (0..2).filter(|&i| self.icons[i] == 0).map(Pic::Icon);
        let list: Vec<Pic> = photos
            .chain(icons)
            .filter(|p| !self.asked.contains(p) && !self.ready.contains_key(p) && !self.failed.contains(p))
            .collect();
        self.asked.extend(&list);
        list
    }

    fn decoded(&mut self, (pic, result): Decoded) {
        self.asked.remove(&pic);
        match result {
            Ok(image) => {
                let wanted = match pic {
                    Pic::Icon(_) => true,
                    Pic::Photo(t) => t == self.shown || t == self.next,
                };
                if wanted {
                    self.ready.insert(pic, image);
                }
            }
            Err(why) => self.fail(pic, &why),
        }
    }

    fn fail(&mut self, pic: Pic, why: &str) {
        if self.failed.insert(pic) {
            tracing::warn!("intimacy/photos: {}: {why}; keeping the game's picture", name_of(pic));
        }
    }

    /// The slot a new portrait may take: one VISE does not hold yet, else the one unused for longest.
    /// Never the card on screen, the one before it or the person in the chat.
    fn free_slot(&self) -> Option<usize> {
        if !self.told_full
            && let Some(i) = self.slots.iter().position(|s| s.tex == 0)
        {
            return Some(i);
        }
        let last = self.slots.iter().filter(|s| s.tex != self.shown).map(|s| s.used).max();
        let free = |s: &Slot, spare_last: bool| {
            s.tex != 0 && s.tex != self.shown && s.tex != self.chat.0 && !(spare_last && Some(s.used) == last)
        };
        let pick = |spare_last| {
            (0..SLOTS).filter(|&i| free(&self.slots[i], spare_last)).min_by_key(|&i| self.slots[i].used)
        };
        // Short of slots only when VISE is full: then the previous card gives way.
        pick(true).or_else(|| pick(false)).or_else(|| self.slots.iter().position(|s| s.tex == 0))
    }

    fn next_upload(&mut self, now: u64) -> Option<Upload> {
        if now < self.retry_at {
            return None;
        }
        let photo = Pic::Photo(self.shown);
        let (pic, slot) = if self.ready.contains_key(&photo) {
            (photo, self.free_slot()?)
        } else {
            let i = (0..2).find(|&i| self.ready.contains_key(&Pic::Icon(i)))?;
            (Pic::Icon(i), i)
        };
        Some(Upload { pic, slot, image: self.ready.remove(&pic)? })
    }

    fn uploaded(&mut self, up: Upload, status: i32, key: u64, now: u64) {
        let name = name_of(up.pic);
        match status {
            OK if key != 0 => {
                tracing::info!(
                    "intimacy/photos: loaded {name} ({}x{}, slot {}, key {key:#018x})",
                    up.image.width,
                    up.image.height,
                    up.slot
                );
                match up.pic {
                    Pic::Icon(i) => self.icons[i] = key,
                    Pic::Photo(tex) => {
                        self.clock += 1;
                        self.slots[up.slot] = Slot { tex, key, used: self.clock };
                    }
                }
            }
            FULL => {
                if !self.told_full {
                    self.told_full = true;
                    tracing::warn!("intimacy/photos: VISE has no room for {name}; keeping the game's picture for now");
                }
                match up.pic {
                    // The apps are registered once: too late for an icon afterwards.
                    Pic::Icon(_) => _ = self.failed.insert(up.pic),
                    Pic::Photo(_) => {
                        self.ready.insert(up.pic, up.image);
                        // One of our own names can be filled again without room.
                        let reusable = self.free_slot().is_some_and(|i| self.slots[i].tex != 0);
                        self.retry_at = now + if reusable { RETRY_MS } else { FULL_RETRY_MS };
                    }
                }
            }
            UNAVAILABLE => {
                if !self.told_later {
                    self.told_later = true;
                    tracing::info!("intimacy/photos: VISE cannot take {name} yet; trying again");
                }
                self.ready.insert(up.pic, up.image);
                self.retry_at = now + RETRY_MS;
            }
            _ => self.fail(up.pic, &format!("VISE refused it (status {status})")),
        }
    }

    /// `None` while our icon may still arrive.
    fn icon(&mut self, i: usize, now: u64) -> Option<u64> {
        if self.icons[i] != 0 {
            return Some(self.icons[i]);
        }
        let since = *self.icons_since.get_or_insert(now);
        (self.failed.contains(&Pic::Icon(i)) || now.saturating_sub(since) >= ICON_WAIT_MS).then_some(0)
    }

    fn idle(&self) -> bool {
        // A reading in progress sets `WORK` again when it ends.
        !self.ready.contains_key(&Pic::Photo(self.shown)) && !(0..2).any(|i| self.ready.contains_key(&Pic::Icon(i)))
    }
}

fn name_of(pic: Pic) -> String {
    match pic {
        Pic::Icon(i) => format!("apps\\{}", ICON_FILES[i]),
        Pic::Photo(tex) => format!("portrait {tex:016X}"),
    }
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
    WORK.store(on, Ordering::Release);
}

/// Held for moments only, never across a call into VISE.
fn album() -> MutexGuard<'static, Option<Album>> {
    ALBUM.lock().unwrap_or_else(|e| e.into_inner())
}

/// Only Pester's women have portraits. Lucia's men and Strangers keep the pictures they have.
fn has_portrait(tex: u64) -> bool {
    crate::pester::PESTER_PROFILES.iter().any(|p| p.portrait_tex_id == tex)
}

/// The card shows `tex`; `next` will probably follow. Returns the picture to draw now.
pub fn show(tex: u64, next: u64) -> u64 {
    if enabled() {
        let only = |t| if has_portrait(t) { t } else { 0 };
        album().get_or_insert_default().show(only(tex), only(next));
        WORK.store(true, Ordering::Release);
    }
    picture(tex)
}

/// The picture for `tex`: ours once VISE has it, else the game's.
pub fn picture(tex: u64) -> u64 {
    if !enabled() {
        return tex;
    }
    album().as_ref().and_then(|a| a.key(tex)).unwrap_or(tex)
}

/// A chat with `tex` opens. It keeps the picture it opens with until the next chat.
pub fn open_chat(tex: u64) -> u64 {
    let key = picture(tex);
    if enabled() {
        album().get_or_insert_default().chat = (tex, key);
    }
    key
}

/// The picture of the open chat with `tex`.
pub fn chat_picture(tex: u64) -> u64 {
    match album().as_ref() {
        Some(a) if enabled() && a.chat.0 == tex && a.chat.1 != 0 => a.chat.1,
        _ => tex,
    }
}

#[derive(Clone, Copy)]
pub enum AppIcon {
    Pester = 0,
    Fappages = 1,
}

/// The icon to register an app with: ours, else `stock`. `None`: ask again shortly.
pub fn icon(app: AppIcon, stock: u64, now: u64) -> Option<u64> {
    if !enabled() || crate::vise_phone::picture_api().is_none() {
        return Some(stock);
    }
    WORK.store(true, Ordering::Release);
    let key = album().get_or_insert_default().icon(app as usize, now)?;
    Some(if key == 0 { stock } else { key })
}

/// VISE took a picture but will not show it: it cannot replace game pictures on this build, so a
/// portrait would come out blank. Everything goes back to the game's own.
pub fn icon_refused(status: i32) {
    tracing::warn!("intimacy/photos: VISE does not show our pictures (status {status}); keeping the game's pictures");
    set_enabled(false);
}

/// From natives that game scripts run. Free when idle.
#[inline]
pub fn script_tick() {
    if WORK.load(Ordering::Acquire) {
        run();
    }
}

#[cold]
fn run() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if !enabled() {
        WORK.store(false, Ordering::Release);
        return;
    }
    let Some((ctx, upload)) = crate::vise_phone::picture_api() else {
        note_no_vise();
        return;
    };
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let now = crate::now_ms();
    WORK.store(false, Ordering::Release);
    let job = {
        let mut guard = album();
        let a = guard.get_or_insert_default();
        let worker = worker();
        if let Ok(results) = worker.results.try_lock() {
            results.try_iter().for_each(|r| a.decoded(r));
        }
        for pic in a.to_read() {
            if worker.jobs.lock().map_or(true, |j| j.send(pic).is_err()) {
                a.fail(pic, "the reading thread is gone");
            }
        }
        let job = a.next_upload(now);
        if !a.idle() {
            WORK.store(true, Ordering::Release);
        }
        job
    };
    if let Some(job) = job {
        let name = match job.pic {
            Pic::Icon(i) => ICON_NAMES[i],
            Pic::Photo(_) => SLOT_NAMES[job.slot],
        };
        let mut key = 0;
        let img = &job.image;
        // SAFETY: entry checked against the table's size; VISE copies the pixels during the call.
        let status = unsafe {
            upload(ctx as *mut c_void, name.as_ptr(), img.width, img.height, img.rgba.as_ptr(), img.rgba.len(), &mut key)
        };
        album().get_or_insert_default().uploaded(job, status, key, now);
        WORK.store(true, Ordering::Release);
    }
    BUSY.store(false, Ordering::Release);
}

fn note_no_vise() {
    static TOLD: AtomicBool = AtomicBool::new(false);
    // Asked again by the next card. VISE may still be starting, so only a card counts.
    WORK.store(false, Ordering::Release);
    let shown = album().as_ref().is_some_and(|a| a.shown != 0);
    if shown && !TOLD.swap(true, Ordering::Relaxed) {
        tracing::info!("intimacy/photos: no VISE that takes pictures; keeping the game's pictures");
    }
}

struct Worker {
    jobs: Mutex<Sender<Pic>>,
    results: Mutex<Receiver<Decoded>>,
}

fn worker() -> &'static Worker {
    static WORKER: OnceLock<Worker> = OnceLock::new();
    WORKER.get_or_init(|| {
        let (jobs, inbox) = channel::<Pic>();
        let (out, results) = channel();
        let spawned = std::thread::Builder::new().name("intimacy-photos".into()).spawn(move || {
            let folder = Folder::open(root());
            let wic = Wic::new();
            for pic in inbox {
                let result = folder.path(pic).and_then(|p| read_png(&p)).and_then(|png| {
                    let (w, h) = check_png(&png, pic)?;
                    wic.as_ref().map_err(|e| e.clone())?.decode(&png, w, h)
                });
                if out.send((pic, result)).is_err() {
                    return;
                }
                WORK.store(true, Ordering::Release);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("intimacy/photos: no reading thread ({e})");
        }
        Worker { jobs: Mutex::new(jobs), results: Mutex::new(results) }
    })
}

fn root() -> Option<PathBuf> {
    #[cfg(test)]
    return tests::ROOT.lock().unwrap().clone();
    #[cfg(not(test))]
    bbc_mods::switches::launcher_root().map(|r| r.join("mods").join("intimacy"))
}

struct Folder {
    root: PathBuf,
    photos: HashMap<u64, PathBuf>,
}

impl Folder {
    fn open(root: Option<PathBuf>) -> Folder {
        let root = root.unwrap_or_default();
        let dir = root.join("pester");
        let photos: HashMap<u64, PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((tex_of_file(&e.path())?, e.path())))
            .collect();
        tracing::info!("intimacy/photos: {} portraits in {}", photos.len(), dir.display());
        Folder { root, photos }
    }

    fn path(&self, pic: Pic) -> Result<PathBuf, String> {
        match pic {
            Pic::Icon(i) => Ok(self.root.join("apps").join(ICON_FILES[i])),
            Pic::Photo(tex) => self.photos.get(&tex).cloned().ok_or_else(|| "no file".to_owned()),
        }
    }
}

/// `01_D89CEA28CDE78996.png` -> the 16 digits. The number in front is not used.
fn tex_of_file(path: &Path) -> Option<u64> {
    if !path.extension()?.eq_ignore_ascii_case("png") {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let hex = stem.rsplit('_').next()?;
    (hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u64::from_str_radix(hex, 16).ok())?
}

fn read_png(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("cannot be read ({e})"))?;
    let mut data = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut data).map_err(|e| format!("cannot be read ({e})"))?;
    if data.len() as u64 > MAX_FILE {
        return Err(format!("larger than {} MB", MAX_FILE >> 20));
    }
    Ok(data)
}

/// Looks at the header before anything is decoded. Portraits are 1:2, icons square.
fn check_png(data: &[u8], pic: Pic) -> Result<(u32, u32), String> {
    let head = data.get(..24).filter(|h| h.starts_with(b"\x89PNG\r\n\x1a\n") && &h[12..16] == b"IHDR");
    let Some(head) = head else { return Err("not a PNG".into()) };
    let int = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (w, h) = (int(16), int(20));
    let fits = match pic {
        Pic::Icon(_) => (32..=512).contains(&w) && h == w,
        Pic::Photo(_) => (64..=1024).contains(&w) && h == w * 2,
    };
    if !fits {
        return Err(format!("unsuitable size {w}x{h}"));
    }
    if !is_whole(data) {
        return Err("damaged or cut short".into());
    }
    Ok((w, h))
}

/// Every part of the PNG is there and matches its checksum. WIC decodes a file that was cut short
/// without complaint and leaves the rest blank.
fn is_whole(data: &[u8]) -> bool {
    let mut rest = &data[8..];
    while let Some((len, _)) = rest.split_first_chunk::<4>() {
        let len = u32::from_be_bytes(*len) as usize;
        let (Some(body), Some(sum)) = (rest.get(4..8 + len), rest.get(8 + len..12 + len)) else { return false };
        if crc32(body).to_be_bytes() != sum {
            return false;
        }
        if &body[..4] == b"IEND" {
            return true;
        }
        rest = &rest[12 + len..];
    }
    false
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |c, &x| (0..8).fold(c ^ x as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
}

struct Wic(windows::Win32::Graphics::Imaging::IWICImagingFactory);

impl Wic {
    /// On the worker thread, which keeps COM for as long as it lives.
    fn new() -> Result<Wic, String> {
        use windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory;
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(|e| format!("Windows' decoder failed ({e})"))?;
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map(Wic)
                .map_err(|e| format!("Windows' decoder failed ({e})"))
        }
    }

    fn decode(&self, png: &[u8], width: u32, height: u32) -> Result<Image, String> {
        self.pixels(png, width, height).map_err(|e| format!("damaged ({e})"))
    }

    fn pixels(&self, png: &[u8], width: u32, height: u32) -> windows::core::Result<Image> {
        use windows::Win32::Graphics::Imaging::{
            GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
            WICDecodeMetadataCacheOnDemand,
        };
        unsafe {
            let stream = self.0.CreateStream()?;
            stream.InitializeFromMemory(png)?;
            let decoder = self.0.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let frame = decoder.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            if (w, h) != (width, height) {
                return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG));
            }
            let rgba = self.0.CreateFormatConverter()?;
            rgba.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let mut out = vec![0; (w * h * 4) as usize];
            rgba.CopyPixels(std::ptr::null(), w * 4, &mut out)?;
            Ok(Image { width: w, height: h, rgba: out })
        }
    }
}

#[cfg(test)]
pub use tests::{sim, use_test_folder, wait_for};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pester::PESTER_PROFILES;
    use crate::sim::isolated;

    pub static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

    /// VISE's picture store as its code has it: a name keeps its key, a new name needs room.
    struct FakeVise {
        script_thread: bool,
        room: usize,
        refuse: bool,
        /// Name -> what it shows, told apart by the first pixel.
        held: Vec<(String, [u8; 4])>,
        calls: usize,
    }
    static VISE: Mutex<FakeVise> =
        Mutex::new(FakeVise { script_thread: true, room: 64, refuse: false, held: Vec::new(), calls: 0 });
    const KEY: u64 = 0xABCD_0000_0000_0000;

    unsafe extern "C" fn picture_rgba(_: *mut c_void, name: *const i8, w: u32, h: u32, px: *const u8, len: usize, key: *mut u64) -> i32 {
        let mut v = VISE.lock().unwrap();
        v.calls += 1;
        assert_eq!(len, (w * h * 4) as usize);
        if !v.script_thread {
            return UNAVAILABLE;
        }
        if v.refuse {
            return 1;
        }
        let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap().to_owned();
        let first = unsafe { *px.cast::<[u8; 4]>() };
        let at = match v.held.iter().position(|h| h.0 == name) {
            Some(i) => i,
            None if v.held.len() >= v.room => return FULL,
            None => {
                v.held.push((name, first));
                v.held.len() - 1
            }
        };
        v.held[at].1 = first;
        unsafe { *key = KEY | at as u64 };
        OK
    }

    fn fake_vise() -> MutexGuard<'static, FakeVise> {
        VISE.lock().unwrap()
    }

    /// First pixel of the picture `tex` is drawn with, `None` for the game's own.
    fn drawn(key: u64) -> Option<[u8; 4]> {
        (key >> 48 == KEY >> 48).then(|| fake_vise().held[(key & 0xFFFF) as usize].1)
    }

    /// Script ticks until `done`. False after two seconds.
    pub fn wait_for(mut done: impl FnMut() -> bool) -> bool {
        for _ in 0..400 {
            script_tick();
            if done() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    /// Uncompressed RGB PNG whose first pixel is `rgb` and the rest black.
    fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut raw = vec![0u8; ((w * 3 + 1) * h) as usize];
        raw[1..4].copy_from_slice(&rgb);
        let mut z = vec![0x78, 0x01];
        let blocks = raw.chunks(65535).count();
        for (i, c) in raw.chunks(65535).enumerate() {
            z.push((i + 1 == blocks) as u8);
            z.extend((c.len() as u16).to_le_bytes());
            z.extend((!(c.len() as u16)).to_le_bytes());
            z.extend(c);
        }
        let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &x| ((a + x as u32) % 65521, (b + (a + x as u32) % 65521) % 65521));
        z.extend((b << 16 | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            let body = [kind, data].concat();
            let crc = crc32(&body);
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(body);
            out.extend(crc.to_be_bytes());
        };
        chunk(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat());
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        out
    }

    fn colour(i: usize) -> [u8; 3] {
        [i as u8 + 1, 100, 200 - i as u8]
    }

    fn tex(i: usize) -> u64 {
        PESTER_PROFILES[i].portrait_tex_id
    }

    fn photo_file(i: usize) -> PathBuf {
        // Numbered the other way round: only the digits count.
        ROOT.lock().unwrap().clone().unwrap().join("pester").join(format!("{:02}_{:016X}.png", 99 - i, tex(i)))
    }

    /// Small pictures for every portrait and both icons, except those in `without`.
    pub fn use_test_folder(without: &[&str]) {
        static N: AtomicBool = AtomicBool::new(false);
        assert!(!N.swap(true, Ordering::Relaxed), "one per process");
        let root = std::env::temp_dir().join(format!("visf-photos-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("pester")).unwrap();
        std::fs::create_dir_all(root.join("apps")).unwrap();
        *ROOT.lock().unwrap() = Some(root.clone());
        (0..PESTER_PROFILES.len()).for_each(|i| std::fs::write(photo_file(i), png(64, 128, colour(i))).unwrap());
        for name in ICON_FILES.into_iter().filter(|n| !without.contains(n)) {
            std::fs::write(root.join("apps").join(name), png(32, 32, [9, 9, 9])).unwrap();
        }
    }

    fn start() {
        use_test_folder(&[]);
        crate::vise_phone::set_picture_api(Some(picture_rgba));
        set_enabled(true);
    }

    /// Runs `body` and clears the folder of the child process.
    pub fn sim(name: &str, body: fn()) {
        isolated(name, body);
        if let Some(root) = ROOT.lock().unwrap().take() {
            _ = std::fs::remove_dir_all(root);
        }
    }

    fn rgba(i: usize) -> Option<[u8; 4]> {
        let [r, g, b] = colour(i);
        Some([r, g, b, 255])
    }

    fn view(i: usize) {
        show(tex(i), tex((i + 1) % PESTER_PROFILES.len()));
    }

    fn loads(i: usize) -> bool {
        view(i);
        wait_for(|| picture(tex(i)) != tex(i))
    }

    #[test]
    fn every_profile_gets_its_own_photo_in_few_slots() {
        sim("photos::tests::every_profile_gets_its_own_photo_in_few_slots", || {
            start();
            let mut before = 0;
            for i in 0..PESTER_PROFILES.len() {
                assert!(loads(i), "profile {i}");
                assert_eq!(drawn(picture(tex(i))), rgba(i), "profile {i}");
                assert_ne!(picture(tex(i)), before, "another key, or the phone would not redraw");
                before = picture(tex(i));
            }
            let photos = fake_vise().held.iter().filter(|h| h.0.starts_with("visf.pester.photo.")).count();
            assert_eq!(photos, SLOTS);
            assert!(fake_vise().held.len() <= SLOTS + 2);
        });
    }

    #[test]
    fn photo_of_the_chat_stays_while_cards_pass() {
        sim("photos::tests::photo_of_the_chat_stays_while_cards_pass", || {
            start();
            assert!(loads(7));
            let key = open_chat(tex(7));
            for i in 8..30 {
                assert!(loads(i));
                assert_eq!((chat_picture(tex(7)), drawn(key)), (key, rgba(7)), "after card {i}");
            }
        });
    }

    #[test]
    fn bad_files_keep_the_game_picture() {
        sim("photos::tests::bad_files_keep_the_game_picture", || {
            start();
            let good = png(64, 128, [1, 2, 3]);
            std::fs::remove_file(photo_file(0)).unwrap();
            std::fs::write(photo_file(1), b"hello").unwrap();
            std::fs::write(photo_file(2), &good[..20_000]).unwrap();
            std::fs::write(photo_file(3), png(128, 128, [1, 2, 3])).unwrap();
            std::fs::write(photo_file(4), vec![0; MAX_FILE as usize + 1]).unwrap();
            std::fs::write(photo_file(5), b"").unwrap();
            let mut lying = good.clone();
            lying[16..24].copy_from_slice(&[0, 0, 0xFF, 0xFF, 0, 1, 0xFF, 0xFE]);
            std::fs::write(photo_file(6), lying).unwrap();
            let mut broken = good;
            broken[45] ^= 0xFF; // inside the pixels' header
            std::fs::write(photo_file(7), broken).unwrap();
            for i in 0..8 {
                view(i);
                assert!(wait_for(|| album().as_ref().unwrap().failed.contains(&Pic::Photo(tex(i)))), "file {i}");
                assert_eq!(picture(tex(i)), tex(i), "file {i}");
            }
            assert!(loads(8), "the rest still work");
        });
    }

    #[test]
    fn no_vise_and_switch_off_change_nothing() {
        sim("photos::tests::no_vise_and_switch_off_change_nothing", || {
            start();
            crate::vise_phone::set_picture_api(None);
            view(0);
            assert!(!wait_for(|| picture(tex(0)) != tex(0)));
            assert!(!WORK.load(Ordering::Relaxed), "nothing left running");
            assert_eq!(open_chat(tex(0)), tex(0));
            crate::vise_phone::set_picture_api(Some(picture_rgba));
            set_enabled(false);
            *album() = None;
            for i in 0..5 {
                assert_eq!(show(tex(i), tex(i + 1)), tex(i));
                assert_eq!((open_chat(tex(i)), chat_picture(tex(i))), (tex(i), tex(i)));
                script_tick();
            }
            assert!(album().is_none());
            assert_eq!(fake_vise().calls, 0);
        });
    }

    #[test]
    fn full_store_keeps_the_game_picture_and_reuses_our_own() {
        sim("photos::tests::full_store_keeps_the_game_picture_and_reuses_our_own", || {
            start();
            fake_vise().room = 0;
            view(0);
            assert!(wait_for(|| album().as_ref().unwrap().told_full));
            assert_eq!(picture(tex(0)), tex(0));
            let calls = fake_vise().calls;
            (0..200).for_each(|_| script_tick());
            assert!(fake_vise().calls <= calls + 2, "not asked again and again");
            // One of our names fits: it is used for one card after the other.
            fake_vise().room = 1;
            album().as_mut().unwrap().retry_at = 0;
            for i in 1..6 {
                assert!(loads(i), "card {i}");
                assert_eq!(drawn(picture(tex(i))), rgba(i));
            }
        });
    }

    #[test]
    fn the_only_slot_is_not_taken_from_the_chat() {
        sim("photos::tests::the_only_slot_is_not_taken_from_the_chat", || {
            start();
            wait_for(|| fake_vise().held.len() == 2);
            fake_vise().room = 3;
            assert!(loads(0));
            let key = open_chat(tex(0));
            view(1);
            assert!(!wait_for(|| picture(tex(1)) != tex(1)));
            assert_eq!(drawn(key), rgba(0));
        });
    }

    #[test]
    fn waits_for_a_script_thread_and_gives_up_on_a_refusal() {
        sim("photos::tests::waits_for_a_script_thread_and_gives_up_on_a_refusal", || {
            start();
            fake_vise().script_thread = false;
            view(0);
            assert!(wait_for(|| fake_vise().calls >= 2));
            assert_eq!(picture(tex(0)), tex(0));
            fake_vise().script_thread = true;
            assert!(wait_for(|| picture(tex(0)) != tex(0)));
            assert!(wait_for(|| fake_vise().held.len() == 3), "the icons too");
            fake_vise().refuse = true;
            view(1);
            assert!(wait_for(|| album().as_ref().unwrap().failed.contains(&Pic::Photo(tex(1)))));
            let calls = fake_vise().calls;
            (0..50).for_each(|_| view(1));
            wait_for(|| false);
            assert_eq!(fake_vise().calls, calls);
        });
    }

    #[test]
    fn men_and_strangers_are_not_looked_up() {
        sim("photos::tests::men_and_strangers_are_not_looked_up", || {
            start();
            wait_for(|| fake_vise().held.len() == 2);
            for p in crate::pester::PESTER_MALE_PROFILES.iter() {
                assert_eq!(show(p.portrait_tex_id, p.portrait_tex_id), p.portrait_tex_id);
            }
            assert_eq!(show(0x1234, 0x5678), 0x1234);
            wait_for(|| false);
            assert_eq!(fake_vise().held.len(), 2, "only the icons");
            assert!(album().as_ref().unwrap().failed.is_empty());
        });
    }

    /// The pictures handed over with this build, when `VISF_PHOTOS` names their folder.
    #[test]
    fn delivered_pictures_decode() {
        let Some(root) = std::env::var_os("VISF_PHOTOS").map(PathBuf::from) else { return };
        let folder = Folder::open(Some(root));
        assert_eq!(folder.photos.len(), PESTER_PROFILES.len());
        let wic = Wic::new().unwrap();
        let pics = PESTER_PROFILES.iter().map(|p| Pic::Photo(p.portrait_tex_id)).chain([Pic::Icon(0), Pic::Icon(1)]);
        let since = std::time::Instant::now();
        for pic in pics {
            let data = read_png(&folder.path(pic).unwrap()).unwrap();
            let (w, h) = check_png(&data, pic).unwrap();
            let img = wic.decode(&data, w, h).unwrap();
            assert_eq!((img.width, img.height), if matches!(pic, Pic::Icon(_)) { (128, 128) } else { (512, 1024) });
            if let Some(out) = std::env::var_os("VISF_PHOTOS_OUT") {
                std::fs::write(Path::new(&out).join(format!("{}.rgba", name_of(pic).replace('\\', "_"))), &img.rgba).unwrap();
            }
        }
        println!("52 pictures in {:?}", since.elapsed());
    }
}
