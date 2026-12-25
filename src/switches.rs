//! The "Mod Settings" screen's contents: every mod's live on/off switches, registered by the
//! mods themselves at start. A switch acts at once (the mod's own `set`) and the choices are kept
//! in `mods.ini`, read back at the next start. The file is `BBC_MODS_INI` if set, else
//! `mods.ini` in the folder above the launcher's executable.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};

/// One switch of a mod.
#[derive(Clone, Copy)]
pub struct Switch {
    /// The mod's name: its tab on the screen.
    pub group: &'static str,
    /// Unique key, also its `mods.ini` key (e.g. `free_combat.on`).
    pub key: &'static str,
    pub label: &'static str,
    /// One line of help.
    pub help: &'static str,
    /// The switch's value now.
    pub get: fn() -> bool,
    /// Turns it on or off; the mod reacts at once.
    pub set: fn(bool),
}

/// C-ABI callback variant for external plugin DLLs (`mods/*.dll`).
#[derive(Clone, Copy)]
pub enum SwitchKind {
    Rust { get: fn() -> bool, set: fn(bool) },
    C { get: extern "C" fn() -> bool, set: extern "C" fn(bool) },
}

#[derive(Clone, Copy)]
pub struct SwitchEntry {
    pub group: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: SwitchKind,
}

impl SwitchEntry {
    pub fn get(self) -> bool {
        match self.kind {
            SwitchKind::Rust { get, .. } => get(),
            SwitchKind::C { get, .. } => get(),
        }
    }

    pub fn set(self, v: bool) {
        match self.kind {
            SwitchKind::Rust { set, .. } => set(v),
            SwitchKind::C { set, .. } => set(v),
        }
    }
}

static SWITCHES: Mutex<Vec<SwitchEntry>> = Mutex::new(Vec::new());

/// One multi-value row of a mod (a selector: Left / Right step through `values`). The mod keeps its own value (it is
/// not written to `mods.ini`, but for `register_saved_choice`); the screen reads `values` and `get` each time it is built, so the list may change.
#[derive(Clone, Copy)]
pub struct Choice {
    /// The mod's name: its tab on the screen (shared with its switches, if any).
    pub group: &'static str,
    /// Unique key.
    pub key: &'static str,
    pub label: &'static str,
    /// One line of help.
    pub help: &'static str,
    /// The values shown, in order.
    pub values: fn() -> Vec<String>,
    /// The index of the value now.
    pub get: fn() -> usize,
    /// Sets the value by index; the mod reacts at once.
    pub set: fn(usize),
}

pub type CValuesPush = extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);
pub type CValuesFn = extern "C" fn(ctx: *mut c_void, push: CValuesPush);

#[derive(Clone, Copy)]
pub enum ChoiceKind {
    Rust {
        values: fn() -> Vec<String>,
        get: fn() -> usize,
        set: fn(usize),
    },
    C {
        values: CValuesFn,
        get: extern "C" fn() -> usize,
        set: extern "C" fn(usize),
    },
}

#[derive(Clone, Copy)]
pub struct ChoiceEntry {
    pub group: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub kind: ChoiceKind,
}

impl ChoiceEntry {
    pub fn values(self) -> Vec<String> {
        match self.kind {
            ChoiceKind::Rust { values, .. } => values(),
            ChoiceKind::C { values, .. } => {
                extern "C" fn push_str(ctx: *mut c_void, ptr: *const u8, len: usize) {
                    if ctx.is_null() || ptr.is_null() {
                        return;
                    }
                    // SAFETY: `ctx` is `&mut Vec<String>` created below; `ptr..ptr+len` is UTF-8 from the plugin.
                    let out = unsafe { &mut *(ctx as *mut Vec<String>) };
                    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
                    if let Ok(s) = std::str::from_utf8(bytes) {
                        out.push(s.to_owned());
                    }
                }
                let mut out: Vec<String> = Vec::new();
                values((&mut out as *mut Vec<String>).cast(), push_str);
                out
            }
        }
    }

    pub fn get(self) -> usize {
        match self.kind {
            ChoiceKind::Rust { get, .. } => get(),
            ChoiceKind::C { get, .. } => get(),
        }
    }

    pub fn set(self, idx: usize) {
        match self.kind {
            ChoiceKind::Rust { set, .. } => set(idx),
            ChoiceKind::C { set, .. } => set(idx),
        }
    }
}

static CHOICES: Mutex<Vec<ChoiceEntry>> = Mutex::new(Vec::new());
/// The groups (tabs) in the order their first switch or choice was registered.
static ORDER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn note_group(group: &'static str) {
    let mut order = ORDER.lock().unwrap_or_else(|e| e.into_inner());
    if !order.contains(&group) {
        order.push(group);
    }
}

/// Registers a mod's multi-value row (call from the mod's install).
pub fn register_choice(choice: Choice) {
    register_choice_entry(ChoiceEntry {
        group: choice.group,
        key: choice.key,
        label: choice.label,
        help: choice.help,
        kind: ChoiceKind::Rust { values: choice.values, get: choice.get, set: choice.set },
    });
}

/// Registers a C-ABI multi-value row from an external plugin DLL.
pub fn register_c_choice(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
) {
    register_choice_entry(ChoiceEntry {
        group,
        key,
        label,
        help,
        kind: ChoiceKind::C { values, get, set },
    });
}

fn register_choice_entry(entry: ChoiceEntry) {
    note_group(entry.group);
    let mut list = CHOICES.lock().unwrap_or_else(|e| e.into_inner());
    if !list.iter().any(|c| c.key == entry.key) {
        list.push(entry);
    }
}

/// Fork: a multi-value row whose choice is kept in `mods.ini` as one of `ids` (one for each value, in
/// order). Any other text in the file means the default, and stays there until the row is changed.
pub fn register_saved_choice(choice: Choice, ids: &'static [&'static str]) {
    if let Some(i) = saved_text(choice.key).and_then(|v| ids.iter().position(|id| v.eq_ignore_ascii_case(id))) {
        (choice.set)(i);
    }
    let mut saved = SAVED_CHOICES.lock().unwrap_or_else(|e| e.into_inner());
    if !saved.iter().any(|(k, _)| *k == choice.key) {
        saved.push((choice.key, ids));
    }
    drop(saved);
    register_choice(choice);
    start_saver();
}

static SAVED_CHOICES: Mutex<Vec<(&'static str, &'static [&'static str])>> = Mutex::new(Vec::new());

/// The text `mods.ini` gets for a kept choice.
fn choice_text(key: &str) -> Option<&'static str> {
    let ids = SAVED_CHOICES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key)?.1;
    let c = CHOICES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.key == key).copied()?;
    ids.get(c.get()).copied()
}

fn mark_changed(key: &'static str) {
    let mut changed = CHANGED.lock().unwrap_or_else(|e| e.into_inner());
    if !changed.contains(&key) {
        changed.push(key);
    }
    drop(changed);
    wake_saver();
}

/// Every tab: (group, its switches, its choices), groups in registration order.
pub fn tabs() -> Vec<(&'static str, Vec<SwitchEntry>, Vec<ChoiceEntry>)> {
    let order = ORDER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let switches = switches().clone();
    let choices = CHOICES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    order
        .into_iter()
        .map(|g| {
            (
                g,
                switches.iter().filter(|s| s.group == g).copied().collect(),
                choices.iter().filter(|c| c.group == g).copied().collect(),
            )
        })
        .collect()
}

/// Sets a choice by key; false for an unknown key or index.
pub fn set_choice(key: &str, index: usize) -> bool {
    let found = CHOICES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.key == key).copied();
    let Some(c) = found else {
        return false;
    };
    if index >= c.values().len() {
        return false;
    }
    if c.get() != index {
        c.set(index);
        tracing::info!("mod settings: {key} = {index}");
        if choice_text(c.key).is_some() {
            mark_changed(c.key);
        }
    }
    true
}

fn switches() -> std::sync::MutexGuard<'static, Vec<SwitchEntry>> {
    SWITCHES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers a mod's switch (call from the mod's install), applying its `mods.ini` value if any.
pub fn register(switch: Switch) {
    register_entry(SwitchEntry {
        group: switch.group,
        key: switch.key,
        label: switch.label,
        help: switch.help,
        kind: SwitchKind::Rust { get: switch.get, set: switch.set },
    });
}

/// Registers a C-ABI switch from an external plugin DLL, applying its `mods.ini` value if any.
pub fn register_c_switch(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
) {
    register_entry(SwitchEntry {
        group,
        key,
        label,
        help,
        kind: SwitchKind::C { get, set },
    });
}

fn register_entry(entry: SwitchEntry) {
    note_group(entry.group);
    if let Some(on) = saved_value(entry.key) {
        entry.set(on);
    }
    let mut list = switches();
    if !list.iter().any(|s| s.key == entry.key) {
        list.push(entry);
    }
    start_saver();
}

/// The switches, grouped by mod in registration order: (mod name, its switches).
pub fn groups() -> Vec<(&'static str, Vec<SwitchEntry>)> {
    let mut out: Vec<(&'static str, Vec<SwitchEntry>)> = Vec::new();
    for s in switches().iter() {
        match out.iter_mut().find(|(g, _)| *g == s.group) {
            Some((_, v)) => v.push(*s),
            None => out.push((s.group, vec![*s])),
        }
    }
    out
}

/// Sets a switch by key; false for an unknown key. Cheap: the file is written later, off this thread.
pub fn set(key: &str, on: bool) -> bool {
    let found = switches().iter().find(|s| s.key == key).copied();
    let Some(s) = found else {
        return false;
    };
    if s.get() != on {
        s.set(on);
        tracing::info!("mod settings: {key} = {}", if on { "on" } else { "off" });
        mark_changed(s.key);
    }
    true
}

fn launcher_root_from_exe(exe: &std::path::Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
        dir.parent().map(PathBuf::from).or_else(|| Some(dir.to_path_buf()))
    } else {
        Some(dir.to_path_buf())
    }
}

pub fn launcher_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    launcher_root_from_exe(&exe)
}

fn ini_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BBC_MODS_INI").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    Some(launcher_root()?.join("mods.ini"))
}

/// Returns the resolved `mods.ini` path used to load and save Mod Settings switches.
pub fn resolved_ini_path() -> Option<PathBuf> {
    ini_path()
}

fn saved_value(key: &str) -> Option<bool> {
    saved_text(key).map(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true"))
}

/// Read a boolean without registering a switch. Native hosts use this to stay
/// completely dormant until VISF is explicitly enabled in mods.ini.
pub fn configured_bool(key: &str) -> Option<bool> {
    saved_value(key)
}

fn saved_text(key: &str) -> Option<String> {
    let bytes = std::fs::read(ini_path()?).ok()?;
    // Fork: a comment in another encoding or a mark at the start must not hide the keys.
    let text = String::from_utf8_lossy(&bytes);
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim().to_owned());
        }
    }
    None
}

fn text() -> String {
    let mut out = String::from("; VISF Settings (pause menu > VISF Settings). 1 = on, 0 = off. Written by the game.\n");
    for (group, list) in groups() {
        out.push_str(&format!("\n; {group}\n"));
        for s in list {
            out.push_str(&format!("{} = {}\n", s.key, u8::from(s.get())));
        }
    }
    let kept: Vec<&str> = SAVED_CHOICES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, _)| *k).collect();
    for key in kept {
        if let Some(v) = choice_text(key) {
            out.push_str(&format!("{key} = {v}\n"));
        }
    }
    out
}

/// Fork: the switches changed from the menu in this run: the only values a save writes.
static CHANGED: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Which line counts when a key is in the file twice, and how its name is compared.
#[derive(Clone, Copy, PartialEq)]
pub enum Repeated {
    /// `mods.ini`: the first one, by its exact name.
    First,
    /// `intimacy-keys.ini`: the last one, in capitals or not.
    Last,
}

/// Fork: `old` with the values of `changed` put in. Every other byte stays: comments, blank lines,
/// unknown keys, order and line ends. A key that is not in the file goes at the end.
pub fn merged(old: &[u8], changed: &[(&str, &str)], repeated: Repeated) -> Vec<u8> {
    const MARK: &[u8] = b"\xEF\xBB\xBF";
    let eol: &[u8] = if old.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let lines: Vec<&[u8]> = old.split_inclusive(|&b| b == b'\n').collect();
    // For each line that has to change: where its `=` is, and the new value.
    let mut puts: Vec<Option<(usize, &str)>> = vec![None; lines.len()];
    let mut left = Vec::new();
    for &(key, value) in changed {
        let has = |n: usize| -> Option<usize> {
            let line = lines[n];
            let mark = if n == 0 && line.starts_with(MARK) { MARK.len() } else { 0 };
            let body = line[mark..].trim_ascii();
            if body.starts_with(b";") || body.starts_with(b"#") {
                return None;
            }
            let eq = line.iter().position(|&b| b == b'=')?;
            let name = line[mark..eq].trim_ascii();
            let same = match repeated {
                Repeated::First => name == key.as_bytes(),
                Repeated::Last => name.eq_ignore_ascii_case(key.as_bytes()),
            };
            same.then_some(eq)
        };
        let mut found = (0..lines.len()).filter_map(|n| has(n).map(|eq| (n, eq)));
        match if repeated == Repeated::First { found.next() } else { found.last() } {
            Some((n, eq)) => puts[n] = Some((eq, value)),
            None => left.push((key, value)),
        }
    }
    let mut out = Vec::with_capacity(old.len() + 64);
    for (line, put) in lines.into_iter().zip(puts) {
        let Some((eq, value)) = put else {
            out.extend_from_slice(line);
            continue;
        };
        let rest = &line[eq + 1..];
        let start = rest.len() - rest.trim_ascii_start().len();
        out.extend_from_slice(&line[..=eq]);
        out.extend_from_slice(if rest.trim_ascii().is_empty() { b" " } else { &rest[..start] });
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(&line[line.trim_ascii_end().len()..]);
    }
    for (key, value) in left {
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.extend_from_slice(eol);
        }
        out.extend_from_slice(format!("{key} = {value}").as_bytes());
        out.extend_from_slice(eol);
    }
    out
}

/// Fork: saves the changes made from the menu into the user's file. Without a file, the whole list
/// is written as before. A file that cannot be read is left alone.
fn save(path: &std::path::Path) -> Result<bool, std::io::Error> {
    let new = match std::fs::read(path) {
        Ok(old) => {
            let keys = CHANGED.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let list = switches().clone();
            let changed: Vec<(&str, &str)> = keys
                .iter()
                .filter_map(|k| match list.iter().find(|s| s.key == *k) {
                    Some(s) => Some((*k, if s.get() { "1" } else { "0" })),
                    None => choice_text(k).map(|v| (*k, v)),
                })
                .collect();
            let new = merged(&old, &changed, Repeated::First);
            if new == old {
                return Ok(false);
            }
            new
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => text().into_bytes(),
        Err(e) => return Err(e),
    };
    // Whole new file first, then swapped in, so a crash never leaves half a file.
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, &new)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(true)
}

struct Saver {
    dirty: Mutex<bool>,
    wake: Condvar,
}

static SAVER: OnceLock<&'static Saver> = OnceLock::new();

fn start_saver() {
    SAVER.get_or_init(|| {
        let saver: &'static Saver = Box::leak(Box::new(Saver { dirty: Mutex::new(false), wake: Condvar::new() }));
        let _ = std::thread::Builder::new().name("bbc-mods-save".into()).spawn(move || {
            loop {
                let mut dirty = saver.dirty.lock().unwrap_or_else(|e| e.into_inner());
                while !*dirty {
                    dirty = saver.wake.wait(dirty).unwrap_or_else(|e| e.into_inner());
                }
                *dirty = false;
                drop(dirty);
                // A burst of changes is written once.
                std::thread::sleep(std::time::Duration::from_millis(300));
                if let Some(path) = ini_path() {
                    match save(&path) {
                        Ok(false) => {}
                        Ok(true) => tracing::info!("mod settings: saved {}", path.display()),
                        Err(e) => tracing::warn!("mod settings: {} not saved: {e}", path.display()),
                    }
                }
            }
        });
        saver
    });
}

fn wake_saver() {
    if let Some(saver) = SAVER.get() {
        // try_lock: the UI thread never waits on the saver.
        if let Ok(mut d) = saver.dirty.try_lock() {
            *d = true;
            saver.wake.notify_one();
        } else {
            let _ = std::thread::Builder::new().name("bbc-mods-mark".into()).spawn(|| {
                if let Some(s) = SAVER.get() {
                    *s.dirty.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    s.wake.notify_one();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_save_keeps_comments_unknown_keys_and_order() {
        let old = "; my notes = 1\r\n\r\n[x]\r\nintimacy.flirt = 1\r\n  other.mod =  si \r\n# intimacy.enabled = 0\r\nintimacy.enabled=on\r\nempty =\r\nintimacy.enabled = 1";
        assert_eq!(merged(old.as_bytes(), &[], Repeated::First), old.as_bytes());
        let new = merged(old.as_bytes(), &[("intimacy.enabled", "0"), ("empty", "1"), ("added", "1")], Repeated::First);
        let expect = "; my notes = 1\r\n\r\n[x]\r\nintimacy.flirt = 1\r\n  other.mod =  si \r\n# intimacy.enabled = 0\r\nintimacy.enabled=0\r\nempty = 1\r\nintimacy.enabled = 1\r\nadded = 1\r\n";
        assert_eq!(String::from_utf8(new).unwrap(), expect);
    }

    #[test]
    fn a_save_keeps_bytes_it_cannot_read_as_text() {
        let old = b"\xEF\xBB\xBFa.b = 0\n; caf\xE9\nc = 1\n";
        assert_eq!(merged(old, &[("a.b", "1")], Repeated::First), b"\xEF\xBB\xBFa.b = 1\n; caf\xE9\nc = 1\n");
        assert_eq!(merged(b"", &[("a.b", "1")], Repeated::First), b"a.b = 1\n");
    }

    #[test]
    fn launcher_root_supports_vodka_flat_and_larp_bin_layouts() {
        let vodka_exe = Path::new(r"C:\Games\XboxTitle\test-builds\vodka-fappages-test\vodka.exe");
        assert_eq!(
            launcher_root_from_exe(vodka_exe),
            Some(PathBuf::from(r"C:\Games\XboxTitle\test-builds\vodka-fappages-test"))
        );

        let larp_exe = Path::new(r"C:\Games\XboxTitle\test-builds\visf-fappages-test\Larp\bin\larp.exe");
        assert_eq!(
            launcher_root_from_exe(larp_exe),
            Some(PathBuf::from(r"C:\Games\XboxTitle\test-builds\visf-fappages-test\Larp"))
        );
    }
}
