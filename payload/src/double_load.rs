//! Fork: decides at the title's entry whether VISF may start when another mod already detoured
//! the text lookup.
//!
//! Upstream refused to start, silently, whenever that function began with `0xE9`, taking any
//! detour for a second copy of VISF. Here the jump is followed to the module that owns it, and
//! only a real second copy stops the start:
//! - the owner exports `bbc_mod_init` (another VISF / BBC Mods DLL), or
//! - the owner is the host exe and it also detoured the three settings-screen functions
//!   (a runner with these mods compiled in, which exports nothing).

use std::ffi::c_void;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW, GetProcAddress,
};

use crate::larp_loader::{is_committed_exec, is_committed_read};

const MAX_HOPS: usize = 8;

/// Who holds the first jump found at a function's entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Detour {
    /// Where the function's own first instruction jumps.
    pub first: usize,
    /// Module the chain of jumps ends in (0 = none found).
    pub owner: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The entry does not start with a jump.
    NotHooked,
    /// Another mod's detour: start and chain in front of it.
    Foreign(Detour),
    /// These mods are already active in this process: do not start again.
    AlreadyActive(Detour),
}

/// Destination of the absolute or relative jump at `addr`, if there is one.
unsafe fn jump_target(addr: usize) -> Option<usize> {
    if !is_committed_exec(addr, 5) {
        return None;
    }
    let b = unsafe { std::slice::from_raw_parts(addr as *const u8, 5) };
    if b[0] == 0xE9 {
        let rel = i32::from_le_bytes([b[1], b[2], b[3], b[4]]);
        return Some((addr + 5).wrapping_add_signed(rel as isize));
    }
    if b[0] == 0xFF && b[1] == 0x25 && is_committed_exec(addr, 6) {
        let disp = unsafe { ((addr + 2) as *const i32).read_unaligned() };
        let cell = (addr + 6).wrapping_add_signed(disp as isize);
        return is_committed_read(cell, 8).then(|| unsafe { (cell as *const usize).read_unaligned() });
    }
    if b[0] == 0x48 && b[1] == 0xB8 && is_committed_exec(addr, 12) {
        let tail = unsafe { ((addr + 10) as *const u16).read_unaligned() };
        if tail == 0xE0FF {
            return Some(unsafe { ((addr + 2) as *const usize).read_unaligned() });
        }
    }
    None
}

fn module_of(addr: usize) -> usize {
    let mut h: HMODULE = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let ok = unsafe { GetModuleHandleExW(flags, addr as *const u16, &mut h) };
    if ok == 0 { 0 } else { h as usize }
}

/// Follows the jumps from `entry` to the first loaded module other than `title`.
unsafe fn follow(entry: usize, title: usize) -> Option<Detour> {
    let first = unsafe { jump_target(entry) }?;
    let mut at = first;
    for _ in 0..MAX_HOPS {
        let owner = module_of(at);
        if owner != 0 && owner != title {
            return Some(Detour { first, owner });
        }
        match unsafe { jump_target(at) } {
            Some(next) if next != at => at = next,
            _ => break,
        }
    }
    Some(Detour { first, owner: 0 })
}

fn exports_mod_init(module: usize) -> bool {
    unsafe { GetProcAddress(module as HMODULE, c"bbc_mod_init".as_ptr().cast()) }.is_some()
}

/// `settings_hooked`: how many of the three settings-screen functions no longer hold stock bytes.
pub(crate) unsafe fn inspect(entry: usize, title: usize, settings_hooked: usize) -> Verdict {
    unsafe { inspect_with(entry, title, settings_hooked, exports_mod_init) }
}

unsafe fn inspect_with(entry: usize, title: usize, settings_hooked: usize, is_copy: fn(usize) -> bool) -> Verdict {
    let Some(d) = (unsafe { follow(entry, title) }) else {
        return Verdict::NotHooked;
    };
    let host = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if d.owner != 0 && (is_copy(d.owner) || (d.owner == host && settings_hooked == 3)) {
        Verdict::AlreadyActive(d)
    } else {
        Verdict::Foreign(d)
    }
}

/// File name of `module`, for the log.
pub(crate) fn module_name(module: usize) -> String {
    if module == 0 {
        return "unknown module".to_owned();
    }
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(module as *mut c_void, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unknown module".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::larp_loader::detour;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    /// First 12 bytes of the title's text lookup.
    const PROLOGUE: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6];

    /// Stand-in with that prologue and the same shape: returns `hash + flag` (edx + r8d).
    const FUNCTION: [u8; 24] = [
        0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6, // the prologue
        0x42, 0x8D, 0x04, 0x02, // lea eax, [rdx + r8]
        0x48, 0x83, 0xC4, 0x40, 0x5B, 0x5F, 0x5E, 0xC3, // add rsp, 0x40; pop rbx, rdi, rsi; ret
    ];
    type Lookup = unsafe extern "system" fn(*mut c_void, u32, u32) -> usize;

    fn page() -> usize {
        let p = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        assert!(!p.is_null());
        unsafe { std::ptr::copy_nonoverlapping(FUNCTION.as_ptr(), p as *mut u8, FUNCTION.len()) };
        p as usize
    }
    unsafe fn put(at: usize, bytes: &[u8]) {
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) }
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
    /// The other mod's MinHook layout seen live: `E9` -> relay (`FF 25`) right behind a
    /// trampoline holding 7 moved bytes, i.e. slot + 0x15.
    unsafe fn minhook(f: usize, hook: usize) -> usize {
        let slot = f + 0xF00;
        unsafe {
            put(slot, &FUNCTION[..7]);
            put(slot + 7, &abs_jump(f + 7));
            put(slot + 0x15, &abs_jump(hook));
            put(f, &rel_jump(f, slot + 0x15));
        }
        slot
    }
    fn never(_: usize) -> bool {
        false
    }
    fn always(_: usize) -> bool {
        true
    }

    #[test]
    fn untouched_function_is_not_hooked() {
        let f = page();
        assert_eq!(unsafe { inspect_with(f, 0, 0, always) }, Verdict::NotHooked);
    }

    static E9_THEIRS: AtomicUsize = AtomicUsize::new(0);
    static E9_OURS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn e9_theirs(c: *mut c_void, hash: u32, flag: u32) -> usize {
        if hash == 50 {
            return 5000;
        }
        let orig: Lookup = unsafe { std::mem::transmute(E9_THEIRS.load(Ordering::Acquire)) };
        unsafe { orig(c, hash, flag) }
    }
    unsafe extern "system" fn e9_ours(c: *mut c_void, hash: u32, flag: u32) -> usize {
        if hash == 60 {
            return 6000;
        }
        let orig: Lookup = unsafe { std::mem::transmute(E9_OURS.load(Ordering::Acquire)) };
        unsafe { orig(c, hash, flag) }
    }

    #[test]
    fn near_e9_stub_is_foreign_and_every_mod_keeps_its_texts() {
        let f = page();
        unsafe {
            let slot = minhook(f, e9_theirs as *const () as usize);
            E9_THEIRS.store(slot, Ordering::Release);
            let Verdict::Foreign(d) = inspect_with(f, 0, 0, never) else { panic!("must start") };
            assert_eq!(d.first, slot + 0x15);
            assert_eq!(d.owner, module_of(e9_theirs as *const () as usize));
            assert_ne!(module_name(d.owner), "unknown module");

            detour(f, &PROLOGUE, &[], e9_ours as *const () as usize, &E9_OURS).unwrap();
            assert_eq!(E9_OURS.load(Ordering::Acquire), slot + 0x15);
            let call: Lookup = std::mem::transmute(f);
            let null = std::ptr::null_mut();
            assert_eq!(call(null, 60, 1), 6000, "ours");
            assert_eq!(call(null, 50, 1), 5000, "the other mod's");
            assert_eq!(call(null, 7, 2), 9, "the game's");
        }
    }

    static FF_THEIRS: AtomicUsize = AtomicUsize::new(0);
    static FF_OURS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn ff_theirs(c: *mut c_void, hash: u32, flag: u32) -> usize {
        let orig: Lookup = unsafe { std::mem::transmute(FF_THEIRS.load(Ordering::Acquire)) };
        unsafe { orig(c, hash, flag) + 100 }
    }
    unsafe extern "system" fn ff_ours(c: *mut c_void, hash: u32, flag: u32) -> usize {
        let orig: Lookup = unsafe { std::mem::transmute(FF_OURS.load(Ordering::Acquire)) };
        unsafe { orig(c, hash, flag) + 1000 }
    }

    #[test]
    fn ff25_entry_is_foreign_and_chains() {
        let (f, untouched) = (page(), page());
        FF_THEIRS.store(untouched, Ordering::Release);
        unsafe {
            put(f, &abs_jump(ff_theirs as *const () as usize));
            assert!(matches!(inspect_with(f, 0, 0, never), Verdict::Foreign(_)));
            detour(f, &PROLOGUE, &[], ff_ours as *const () as usize, &FF_OURS).unwrap();
            let call: Lookup = std::mem::transmute(f);
            assert_eq!(call(std::ptr::null_mut(), 7, 2), 1109);
        }
    }

    #[test]
    fn second_copy_is_refused() {
        let f = page();
        unsafe {
            minhook(f, e9_theirs as *const () as usize);
            // Owner exports `bbc_mod_init`: another VISF DLL.
            assert!(matches!(inspect_with(f, 0, 0, always), Verdict::AlreadyActive(_)));
            // Owner is the host exe (this test exe) with the whole settings screen taken: compiled in.
            assert!(matches!(inspect_with(f, 0, 3, never), Verdict::AlreadyActive(_)));
            // The host exe hooking only the text lookup is not a copy.
            assert!(matches!(inspect_with(f, 0, 0, never), Verdict::Foreign(_)));
        }
    }

    #[test]
    fn another_dll_owning_the_whole_settings_screen_is_not_a_copy() {
        // What the custom radio does: text lookup plus the three settings functions, no
        // `bbc_mod_init`. Any system DLL stands in for the owner; its code is never called.
        let k32: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        let f = page();
        unsafe {
            let k = GetModuleHandleW(k32.as_ptr());
            let owner_fn = GetProcAddress(k, c"GetTickCount64".as_ptr().cast()).unwrap() as usize;
            minhook(f, owner_fn);
            let Verdict::Foreign(d) = inspect(f, 0, 3) else { panic!("must start") };
            assert_ne!(d.owner, GetModuleHandleW(std::ptr::null()) as usize);
        }
    }

    #[test]
    fn jump_to_unowned_code_starts_with_unknown_owner() {
        let f = page();
        unsafe { put(f, &rel_jump(f, f + 0x200)) };
        let Verdict::Foreign(d) = (unsafe { inspect_with(f, 0, 0, always) }) else { panic!("must start") };
        assert_eq!((d.first, d.owner), (f + 0x200, 0));
        assert_eq!(module_name(d.owner), "unknown module");
    }

    /// `pause_entries::install` against a blank image with only the bytes and slots it checks.
    #[test]
    fn labels_survive_when_another_mod_holds_the_settings_screen() {
        const TEXT: usize = 0x0375_D280;
        const SCREEN: [(usize, &[u8]); 3] = [
            (0x023A_5590, &TABS),
            (0x0239_D470, &ROWS),
            (0x023A_5BF0, &UPDATE),
        ];
        const SLOTS: [(usize, usize); 4] = [
            (0x062F_6DA8, 0x057E_5680),
            (0x062F_6DB0, 0x057E_5970),
            (0x0658_E8D0, 0x0403_20F0),
            (0x061B_3240, 0x0235_0EC0),
        ];
        const MOD_SETTINGS: u32 = 0xBEBE_0007;
        const LABEL: u32 = 0x1234_5678;
        fn image() -> usize {
            let base = unsafe { VirtualAlloc(std::ptr::null(), 0x0660_0000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
            assert_ne!(base, 0);
            unsafe {
                put(base + TEXT, &FUNCTION);
                for (rva, bytes) in SCREEN {
                    put(base + rva, bytes);
                }
                for (slot, function) in SLOTS {
                    put(base + slot, &(base + function).to_le_bytes());
                }
            }
            base
        }
        let null = std::ptr::null_mut();
        let install = |base| {
            bbc_mods::host::set_detour(crate::detour_bridge);
            bbc_mods::pause_entries::install(base);
            unsafe { std::mem::transmute::<usize, Lookup>(base + TEXT) }
        };
        let label = c"VISF label";
        bbc_mods::pause_entries::set_label(LABEL, Some(label));

        // Another mod holds the text lookup, the three functions and two of the slots.
        let base = image();
        unsafe {
            let relay = base + TEXT + 0x100;
            put(relay, &abs_jump(radio as *const () as usize));
            put(base + TEXT, &rel_jump(base + TEXT, relay));
            for (rva, _) in SCREEN {
                put(base + rva, &rel_jump(base + rva, relay));
            }
            put(base + SLOTS[0].0, &relay.to_le_bytes());
            put(base + SLOTS[3].0, &relay.to_le_bytes());
            assert_eq!(bbc_mods::pause_entries::settings_functions_hooked(base), 3);
            let before: Vec<[u8; 16]> = SCREEN.iter().map(|(r, _)| ((base + r) as *const [u8; 16]).read()).collect();
            let slots: Vec<usize> = SLOTS.iter().map(|(s, _)| ((base + s) as *const usize).read()).collect();
            let call = install(base);
            assert_eq!(call(null, LABEL, 0), label.as_ptr() as usize, "VISF's own label");
            assert_eq!(call(null, 7, 2), 7777, "everything else reaches the other mod");
            assert_eq!(call(null, MOD_SETTINGS, 0), 7777, "our menu's title is not claimed");
            let after: Vec<[u8; 16]> = SCREEN.iter().map(|(r, _)| ((base + r) as *const [u8; 16]).read()).collect();
            assert_eq!(before, after, "the other mod's menu is untouched");
            let now: Vec<usize> = SLOTS.iter().map(|(s, _)| ((base + s) as *const usize).read()).collect();
            assert_eq!(slots, now);
        }

        // Nobody else: the whole menu, as upstream.
        let base = image();
        assert_eq!(bbc_mods::pause_entries::settings_functions_hooked(base), 0);
        let call = install(base);
        unsafe {
            assert_eq!(call(null, LABEL, 0), label.as_ptr() as usize);
            assert_eq!(call(null, 7, 2), 9, "the game's text");
            assert_eq!(std::ffi::CStr::from_ptr(call(null, MOD_SETTINGS, 0) as *const _), c"VISF Settings");
            assert_eq!(bbc_mods::pause_entries::settings_functions_hooked(base), 3);
            for (slot, function) in SLOTS {
                assert_ne!(((base + slot) as *const usize).read(), base + function);
            }
        }
    }
    unsafe extern "system" fn radio(_: *mut c_void, _: u32, _: u32) -> usize {
        7777
    }
    const TABS: [u8; 16] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE, 0x48, 0x81, 0xC1, 0xD8, 0x0E, 0x00, 0x00];
    const ROWS: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xB8, 0x01, 0x00, 0x00];
    const UPDATE: [u8; 15] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x80, 0xB9, 0x8C, 0x1B, 0x00, 0x00, 0x01, 0x48, 0x89, 0xCE];
}
