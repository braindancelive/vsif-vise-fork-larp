//! What the host launcher hands to the mods: its inline-detour helper (as in bbc-wardrobe) and
//! a writer for pointer slots in the mapped executable (vtable slots), done here with
//! `VirtualProtect`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// The host's inline detour: patch `target` (whose first bytes must equal `entry`, with
/// `rip_rel` listing RIP-relative instruction offsets inside them) to jump to `hook`, and store a
/// trampoline to the original in `original`.
pub type DetourFn = fn(target: usize, entry: &[u8], rip_rel: &[usize], hook: usize, original: &AtomicUsize) -> Result<(), String>;

static DETOUR: OnceLock<DetourFn> = OnceLock::new();
/// Fork: says whether `DetourFn` could hook `target` (stock bytes, or a jump it can chain), changing nothing.
pub type DetourCheckFn = fn(target: usize, entry: &[u8]) -> Result<(), String>;
static DETOUR_CHECK: OnceLock<DetourCheckFn> = OnceLock::new();
static TITLE_TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

/// Stores the host's detour helper (once; later calls keep the first).
pub fn set_detour(detour: DetourFn) {
    let _ = DETOUR.set(detour);
}

/// Fork: stores the host's check for `detour_check` (once; later calls keep the first).
pub fn set_detour_check(check: DetourCheckFn) {
    let _ = DETOUR_CHECK.set(check);
}

/// Fork: whether `detour` would accept `target`. Without a host check only stock bytes pass.
pub(crate) fn detour_check(target: usize, entry: &[u8]) -> Result<(), String> {
    if let Some(check) = DETOUR_CHECK.get() {
        return check(target, entry);
    }
    // SAFETY: the callers pass addresses inside the mapped executable.
    let same = unsafe { std::slice::from_raw_parts(target as *const u8, entry.len()) } == entry;
    if same { Ok(()) } else { Err(format!("unexpected bytes at {target:#x}")) }
}

/// Fork: whether `addr` is committed executable memory.
pub(crate) fn is_code(addr: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, VirtualQuery,
    };
    let mut m = std::mem::MaybeUninit::<MEMORY_BASIC_INFORMATION>::zeroed();
    // SAFETY: VirtualQuery only reports on the address; it accepts any value.
    let m = unsafe {
        if addr < 0x1_0000
            || VirtualQuery(addr as *const _, m.as_mut_ptr(), std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) == 0
        {
            return false;
        }
        m.assume_init()
    };
    let exec = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
    m.State == MEM_COMMIT && m.Protect & PAGE_GUARD == 0 && m.Protect & exec != 0
}

/// Stores the mapped title's TLS slot index (provided by `xinput1_4.dll` or `larp-loader`).
pub fn set_title_tls_index(index: u32) {
    TITLE_TLS_INDEX.store(index, Ordering::Release);
}

/// Returns the mapped title's TLS slot index, if provided by the host.
pub fn title_tls_index() -> Option<u32> {
    let idx = TITLE_TLS_INDEX.load(Ordering::Acquire);
    (idx != u32::MAX).then_some(idx)
}

/// Places an inline detour through the host's helper (see `set_detour`).
pub fn detour(target: usize, entry: &[u8], hook: usize, original: &AtomicUsize) -> Result<(), String> {
    detour_rip(target, entry, &[], hook, original)
}

/// Places an inline detour with optional RIP-relative displacement offsets inside `entry`.
pub fn detour_rip(
    target: usize,
    entry: &[u8],
    rip_rel: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    match DETOUR.get() {
        Some(d) => d(target, entry, rip_rel, hook, original),
        None => Err("no detour helper was given (bbc_mods::host::set_detour)".to_owned()),
    }
}

/// Reads a pointer-sized slot at `addr`.
///
/// # Safety
/// `addr` must be readable (inside the mapped executable).
pub(crate) unsafe fn read_slot(addr: usize) -> usize {
    unsafe { std::ptr::read_volatile(addr as *const usize) }
}

/// Writes a pointer-sized slot at `addr` (read-only pages are unprotected for the write).
///
/// # Safety
/// `addr` must be a pointer slot inside the mapped executable, written before other threads use it.
pub unsafe fn write_slot(addr: usize, value: usize) -> Result<(), String> {
    use windows_sys::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    let size = std::mem::size_of::<usize>();
    if unsafe { VirtualProtect(addr as *const _, size, PAGE_READWRITE, &mut old) } == 0 {
        return Err(format!("VirtualProtect failed at {addr:#x}"));
    }
    unsafe { std::ptr::write_volatile(addr as *mut usize, value) };
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    unsafe { VirtualProtect(addr as *const _, size, old, &mut ignored) };
    Ok(())
}
