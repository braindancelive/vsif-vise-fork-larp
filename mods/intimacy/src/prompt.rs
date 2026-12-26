//! Native in-game bottom-right `CUiPrompt` interaction button prompts for Mandy's crib hangout
//! (`"Spend Time With Mandy"` on `INPUT_CONTEXT_Y` and `"Send Mandy Home"` on `INPUT_CONTEXT_X`).
//!
//! Uses the game's exact native `CPromptSystem` (`0x09E2_5800`) + `CUiPrompt` (`0xD00` bytes allocated via
//! `rage::operator new` `0x04F9_7130`), zero external overlays and zero `scrThread` dependency.
//! Input activation is read directly from each prompt's own `CStandardPromptMode` (`[prompt + 0xC40]`),
//! updated every frame by the game's `CPromptSystem` (`0x14042D460` -> `0x14042D5D0` -> `0x14042D670`) from
//! live `CControl` state — so whatever keycap or controller button the Xbox title displays (custom `controls.ini`
//! `F`/`E`/`B`/`MOUSE3`, default keyboard, Xbox, or PlayStation DualSense) works natively.
//! Disjoint unique IDs (`0xBEBE_5201..0xBEBE_5202`) avoid any collision with vanilla prompts or `mod-burglary`.

use std::ffi::CString;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::gamepad;
use crate::keybinds::PadBind;
use crate::math::joaat32 as joaat;
use crate::rva::{BASE, check_bytes, detect_external_detour_kind, is_valid_ptr, mission_flag, rd};

// Verified game_scarlett_master.exe (1.0.2.1) CUiPrompt RVAs & prologues (live-proven in `mod-burglary`).
const RVA_PROMPT_SYSTEM_PTR: usize = 0x09E2_5800;
const RVA_CONTROL_HASH_MAP: usize = 0x0AB7_7B90;

const RVA_RAGE_ALLOC: usize = 0x04F9_7130;
const ENTRY_RAGE_ALLOC: &[u8] = &[0xBA, 0x10, 0x00, 0x00, 0x00, 0xE9, 0x36, 0x50, 0xE0, 0xFF];

const RVA_UIPROMPT_PARAMS_CTOR: usize = 0x05A7_4910;
const ENTRY_UIPROMPT_PARAMS_CTOR: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x31, 0xFF, 0x48, 0xC7];

const RVA_UIPROMPT_CTOR: usize = 0x0050_ADA0;
const ENTRY_UIPROMPT_CTOR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const RVA_UIPROMPT_SET_FLAG: usize = 0x0050_8870;
const ENTRY_UIPROMPT_SET_FLAG: &[u8] = &[0x41, 0x89, 0xD1, 0x41, 0xC1, 0xE9, 0x06, 0x4A, 0x8B, 0x84];

const RVA_UIPROMPT_SET_ENABLED: usize = 0x0050_88F0;
const ENTRY_UIPROMPT_SET_ENABLED: &[u8] = &[0xF6, 0x81, 0xC2, 0x00, 0x00, 0x00, 0x20, 0x75, 0x09, 0x48];

const RVA_UIPROMPT_SET_ID: usize = 0x0050_8DB0;
const ENTRY_UIPROMPT_SET_ID: &[u8] = &[0x48, 0x39, 0x91, 0xD0, 0x0B, 0x00, 0x00, 0x75, 0x01, 0xC3];

const RVA_UIPROMPT_ADD_CONTROL: usize = 0x0050_8D50;
const ENTRY_UIPROMPT_ADD_CONTROL: &[u8] = &[0xF6, 0x81, 0x7C, 0x0C, 0x00, 0x00, 0x08, 0x75, 0x09, 0x48];

const RVA_UIPROMPT_SET_STD_MODE: usize = 0x056C_6780;
const ENTRY_UIPROMPT_SET_STD_MODE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xB9];

const RVA_UIPROMPT_SET_TEXT_CSTR: usize = 0x056C_6710;
const ENTRY_UIPROMPT_SET_TEXT_CSTR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const RVA_UIPROMPT_AFTER_SET_TEXT: usize = 0x0050_AC40;
const ENTRY_UIPROMPT_AFTER_SET_TEXT: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0x99];

const RVA_UIPROMPT_REGISTER: usize = 0x0050_A080;
const ENTRY_UIPROMPT_REGISTER: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

const RVA_CONTROL_HASH_TO_INPUT: usize = 0x00B1_B050;
const ENTRY_CONTROL_HASH_TO_INPUT: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const PRIMARY_Y_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_Y", 0xD51B_784F),
    ("INPUT_PICKUP", 0xE636_0A8E),
    ("INPUT_ENTER", 0xCEFD_9220),
    ("INPUT_FRONTEND_Y", 0x7C01_62C0),
];

const SECONDARY_X_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_X", 0xE3BF_959B),
    ("INPUT_JUMP", 0xD9D0_E1C0),
    ("INPUT_RELOAD", 0xE30C_D707),
    ("INPUT_FRONTEND_X", 0x6DB8_C62F),
];

/// Active inside the game's `PHONE` input context on Xbox (`A`), DualSense (`Cross`), and KB+M (`Enter`/`Click`).
const PHONE_ACCEPT_HASHES: &[(&str, u32)] = &[
    ("INPUT_CELLPHONE_SELECT", 0xDC26_4018),
    ("INPUT_FRONTEND_ACCEPT", 0xC7B5_340A),
    ("INPUT_FRONTEND_Y", 0x7C01_62C0),
];

/// Non-exit secondary button for inside-car Backseat prompt (`B` / `Circle` on controller),
/// keeping `Y` / `Triangle` 100% free to enter and exit vehicles cleanly.
const CAR_SECONDARY_B_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_B", 0x3B24_C470),
    ("INPUT_CONTEXT_A", 0x5181_713D),
    ("INPUT_VEH_CIN_CAM", 0xD3D7_6761),
    ("INPUT_FRONTEND_B", 0xECE6_C475),
];

const PROMPT_ID_SPEND_TIME: u64 = 0x0000_0000_BEBE_5201;
const PROMPT_ID_SEND_HOME: u64 = 0x0000_0000_BEBE_5202;
const PROMPT_ID_PHONE_BOOK: u64 = 0x0000_0000_BEBE_5203;
const PROMPT_ID_FURNITURE: u64 = 0x0000_0000_BEBE_5204;
const PROMPT_ID_CAR_PRIMARY: u64 = 0x0000_0000_BEBE_5205;
const PROMPT_ID_CAR_SECONDARY: u64 = 0x0000_0000_BEBE_5206;
const PROMPT_ID_ESCORT_PRIMARY: u64 = 0x0000_0000_BEBE_5207;
const PROMPT_ID_ESCORT_SECONDARY: u64 = 0x0000_0000_BEBE_5208;
const PROMPT_ID_ESCORT_CANCEL: u64 = 0x0000_0000_BEBE_5209;
const PROMPT_ID_FLIRT: u64 = 0x0000_0000_BEBE_520A;
/// Fork: scene controls. Never polled.
/// Fork: the rows on whoever the player focuses.
const PROMPT_ID_FOCUS: [u64; 3] = [0x0000_0000_BEBE_520E, 0x0000_0000_BEBE_5210, 0x0000_0000_BEBE_520F];
/// Fork: the rows inside a parked car: two seats, then two ways and "Back".
const PROMPT_ID_CAR_ROWS: [u64; 5] = [0xBEBE_5211, 0xBEBE_5212, 0xBEBE_5213, 0xBEBE_5214, 0xBEBE_5215];
const PROMPT_ID_SCENE: [u64; 3] = [0x0000_0000_BEBE_520B, 0x0000_0000_BEBE_520C, 0x0000_0000_BEBE_520D];

const UIPROMPT_SIZE: usize = 0xD00;
/// `CUiPrompt::m_controls` (`ControlEntry[4]` at `+0x30..+0x3F`, `count: i32` at `+0x40`),
/// verified directly in `CUiPrompt::AddControl` (`0x140508D50` -> `0x140508EF0`).
const UIPROMPT_CONTROLS_OFF: usize = 0x30;
const UIPROMPT_CONTROL_COUNT_OFF: usize = 0x40;
const UIPROMPT_TEXT_OFF: usize = 0xB50;
const UIPROMPT_DIRTY_OFF: usize = 0x124;
/// `CUiPrompt::m_sortOrder` (`i32`), cached by `FillHudData` (`0x14047E55C`); set to `0x7FFF_FFFF` to force recompute.
const UIPROMPT_SORT_ORDER_CACHE_OFF: usize = 0xBF8;
/// Fork: `f32`, what the game compares when two prompts want the same physical button (`0x006F_A050`): the lower one is
/// not drawn, for reason 3. The game works it out (`0x006F_A110`) except for prompts with `TYPE_NO_CONTROL_CHECK`, which
/// keep what is written here, 0 at first: a row with that type loses to anything on its button.
const UIPROMPT_SCORE_OFF: usize = 0x58;
const SCORE_FIRST: f32 = 1.0e6;
/// The prompts the game knows: `[usize]` and `u16`.
const PROMPT_SYSTEM_LIST_OFF: usize = 0x118;
const PROMPT_SYSTEM_COUNT_OFF: usize = 0x120;
/// The mode that `UI_PROMPT_SET_HOLD_MODE` gives a prompt: it fills the ring round the key while that is down.
const VT_HOLD_MODE: usize = 0x061A_5200;
const HOLD_MODE_SINCE_OFF: usize = 0x30;
const HOLD_MODE_MS_OFF: usize = 0x38;
const HOLD_MODE_STATE_OFF: usize = 0x50;
/// `CUiPrompt::m_explicitSortOrder` (`i32`), read by `FillHudData` (`0x14047E651`) when `[prompt + 0xC04] == 1`.
const UIPROMPT_EXPLICIT_ORDER_OFF: usize = 0xC00;
/// `CUiPrompt::m_useExplicitSortOrder` (`u8`), checked (`== 1`) by `FillHudData` (`0x14047E5FC`).
const UIPROMPT_USE_EXPLICIT_ORDER_OFF: usize = 0xC04;
/// `CUiPrompt::m_mode` (`CStandardPromptMode*`), stored by `CUiPrompt::SetMode` (`0x14050AD72`).
const UIPROMPT_MODE_OFF: usize = 0xC40;
/// `CUiPrompt::m_controlSlotMask` (`u16`), written as `1 << slot_idx` by `CUiPrompt::SetSlot` (`0x140509FB0`)
/// and read by `CPromptSystem::GetControlSlot` (`0x1406F9FE6`) when `FLAG_ALLOW_CONCURRENT_MODES` (bit 13) is set:
/// `1` -> `stack_70[0]` and `2` -> `stack_70[1]` coexist in `ResolveControlBucket` (`0x1406FA844..0x1406FA871`)
/// while cleanly evicting exclusive vanilla prompts in `stack_70[2..3]`.
const UIPROMPT_CONTROL_SLOT_MASK_OFF: usize = 0xC7A;
/// `CUiPrompt::m_runtimeFlags` (`u8`), bit `0x02` triggers `CPromptSystem::BeginFrame` (`0x14097C340` -> `0x1456E1B90`)
/// to rebuild all control buckets cleanly after live control updates.
const UIPROMPT_RUNTIME_FLAGS_OFF: usize = 0xC7C;
const UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS: u8 = 0x02;
const SORT_ORDER_UNSET: i32 = 0x7FFF_FFFF;
/// `CStandardPromptMode::m_controlBits` (`u8`, bit 0 = control 0 pressed in `CControl`, set by `0x14042D744`).
const STD_MODE_PRESSED_BITS_OFF: usize = 0x10;
/// `CStandardPromptMode::m_progress` (`f32`, set to `1.0` on press by `0x14042D5B2`).
const STD_MODE_PROGRESS_OFF: usize = 0x14;
const FLAG_VISIBLE: u32 = 0;
const FLAG_SCRIPT: u32 = 1;
/// Native in-game `CUiPrompt` flag bit 13 (`1ULL << 13 = 0x2000`, `0xC1 & 0x20`), verified in
/// `CPromptSystem::AddCandidate -> 0x1406F9EE0` (`0x1406F9F0B`) & `ResolveControlBucket` (`0x1406FA844..0x1406FA871`):
/// routes the prompt through `GetControlSlot` (`[prompt + 0xC7A]`) so slot `1` and slot `2` coexist natively
/// in the same physical-button bucket while still competing against and evicting conflicting vanilla prompts.
const FLAG_ALLOW_CONCURRENT_MODES: u32 = 13;
const FLAG_IGNORE_DISABLED_CONTROL: u32 = 61;
/// Fork: "Send Home" is drawn as it is, so it gets no type until the game says that its control is off.
const FOCUS_TYPES: [&[u32]; 3] = [&[TYPE_NO_CONTROL_CHECK], &[TYPE_NO_CONTROL_CHECK], &[]];
/// Looks in a row without being drawn before `TYPE_ALWAYS`.
const LOOKS_BEFORE_ALWAYS: u8 = 4;
/// Fork: the game hides other prompts while the player is locked on to somebody.
const FLAGS_LOCK_ON: [u32; 3] = [14, 17, 18];
/// Fork: the 64 flags, and why the game does not draw the prompt (0: it does).
const UIPROMPT_FLAGS_OFF: usize = 0xC0;
const UIPROMPT_HIDDEN_WHY_OFF: usize = 0xBD8;
/// Fork: one bit per type, what `_UI_PROMPT_SET_TYPE` sets. The game reads it each time it decides on a prompt.
const UIPROMPT_TYPES_OFF: usize = 0xC60;
/// Drawn although its control is not in use now. Nothing else is skipped.
const TYPE_NO_CONTROL_CHECK: u32 = 17;
/// Drawn whatever the game thinks of it, so only on screen while this mod is sure of the moment.
const TYPE_ALWAYS: u32 = 18;

#[repr(C, align(16))]
struct AlignedPromptParams {
    bytes: [u8; 0xC0],
}

#[inline]
fn effective_crib_pad(slot_idx: usize, bind: PadBind) -> PadBind {
    if bind == PadBind::NONE {
        PadBind::single(if slot_idx == 0 { gamepad::BTN_Y } else { gamepad::BTN_X })
    } else {
        bind
    }
}

/// True when the two simultaneous crib prompts share at least one physical controller button
/// (e.g. `LB+Y` + `LB+X` sharing `LB`, or `LT+Y` + `Y` sharing `Y`), requiring the game's native
/// 2-slot bucket coexistence (`FLAG_ALLOW_CONCURRENT_MODES` bit 13 + `CUiPrompt+0xC7A` = `1`/`2`)
/// so `ResolveControlBucket` renders both full multi-button prompts together while evicting vanilla conflicts.
#[inline]
pub fn slots_share_physical_button(primary: PadBind, secondary: PadBind) -> bool {
    let eff0 = effective_crib_pad(0, primary);
    let eff1 = effective_crib_pad(1, secondary);
    ((eff0.modifier | eff0.button) & (eff1.modifier | eff1.button)) != 0
}

/// Native `CUiPrompt+0xC7A` control slot bitmask (`1` -> `stack_70[0]`, `2` -> `stack_70[1]`, `0` -> exclusive).
#[inline]
fn control_slot_mask(slot_idx: usize, allow_shared: bool) -> u16 {
    if allow_shared && slot_idx < 2 {
        1u16 << slot_idx
    } else {
        0
    }
}

#[derive(Default)]
struct PromptSlot {
    ptr: usize,
    visible: bool,
    prev_pressed: bool,
    /// Requires observing the bound control released at least once after becoming visible so holding
    /// `F`/`Y` to exit a vehicle near Mandy never accidentally fires the prompt on frame 1.
    armed_release: bool,
    last_text: String,
    last_pad_bind: Option<PadBind>,
    /// Whether the game's native 2-slot coexistence (`FLAG_ALLOW_CONCURRENT_MODES` bit 13 + `0xC7A`) is active.
    shared_control: bool,
    /// Number of active controls currently written at `[ptr + 0x30]` (`1` or `2`).
    ctrl_count: u8,
    /// True when `[ptr + 0x30]` enforces the player's full `PadBind`.
    pad_matched: bool,
    /// Fork: only drawn as `TYPE_ALWAYS`. It has that type while it is on screen, and never otherwise.
    always: bool,
    /// Fork: what has been done so that it wins its button: 0 nothing, 1 it goes first, 2 with the other control of the
    /// same key too, 3 nothing helped.
    first: u8,
    /// Written down who had the button.
    won: bool,
    /// The game fills the ring round its key.
    ring: bool,
}

struct PromptManager {
    init_attempted: bool,
    prologues_ok: bool,
    slots: [PromptSlot; 10],
    /// Fork: made the first time the scene controls are shown, so with that switch off nothing is added.
    scene_created: bool,
    scene: [PromptSlot; 3],
    focus: [PromptSlot; 3],
    /// Fork: like `scene`, only made when they are first wanted.
    car: [PromptSlot; 5],
}

impl PromptManager {
    const fn new() -> Self {
        const SCENE_SLOT: PromptSlot = PromptSlot {
            ptr: 0,
            visible: false,
            prev_pressed: false,
            armed_release: false,
            last_text: String::new(),
            last_pad_bind: None,
            shared_control: false,
            ctrl_count: 1,
            pad_matched: true,
            always: false,
            first: 0,
            won: false,
            ring: false,
        };
        Self {
            scene_created: false,
            scene: [SCENE_SLOT; 3],
            focus: [SCENE_SLOT; 3],
            car: [SCENE_SLOT; 5],
            init_attempted: false,
            prologues_ok: false,
            slots: [
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
                PromptSlot {
                    ptr: 0,
                    visible: false,
                    prev_pressed: false,
                    armed_release: false,
                    last_text: String::new(),
                    last_pad_bind: None,
                    shared_control: false,
                    ctrl_count: 1,
                    pad_matched: true,
                    always: false,
                    first: 0,
                    won: false,
                    ring: false,
                },
            ],
        }
    }
}

static PROMPTS: Mutex<PromptManager> = Mutex::new(PromptManager::new());
static READY: AtomicBool = AtomicBool::new(false);

fn verify_prompt_prologues(base: usize) -> bool {
    let checks: &[(&str, usize, &[u8])] = &[
        ("RAGE_ALLOC", RVA_RAGE_ALLOC, ENTRY_RAGE_ALLOC),
        ("UIPROMPT_PARAMS_CTOR", RVA_UIPROMPT_PARAMS_CTOR, ENTRY_UIPROMPT_PARAMS_CTOR),
        ("UIPROMPT_CTOR", RVA_UIPROMPT_CTOR, ENTRY_UIPROMPT_CTOR),
        ("UIPROMPT_SET_FLAG", RVA_UIPROMPT_SET_FLAG, ENTRY_UIPROMPT_SET_FLAG),
        ("UIPROMPT_SET_ENABLED", RVA_UIPROMPT_SET_ENABLED, ENTRY_UIPROMPT_SET_ENABLED),
        ("UIPROMPT_SET_ID", RVA_UIPROMPT_SET_ID, ENTRY_UIPROMPT_SET_ID),
        ("UIPROMPT_ADD_CONTROL", RVA_UIPROMPT_ADD_CONTROL, ENTRY_UIPROMPT_ADD_CONTROL),
        ("UIPROMPT_SET_STD_MODE", RVA_UIPROMPT_SET_STD_MODE, ENTRY_UIPROMPT_SET_STD_MODE),
        ("UIPROMPT_SET_TEXT_CSTR", RVA_UIPROMPT_SET_TEXT_CSTR, ENTRY_UIPROMPT_SET_TEXT_CSTR),
        ("UIPROMPT_AFTER_SET_TEXT", RVA_UIPROMPT_AFTER_SET_TEXT, ENTRY_UIPROMPT_AFTER_SET_TEXT),
        ("UIPROMPT_REGISTER", RVA_UIPROMPT_REGISTER, ENTRY_UIPROMPT_REGISTER),
        ("CONTROL_HASH_TO_INPUT", RVA_CONTROL_HASH_TO_INPUT, ENTRY_CONTROL_HASH_TO_INPUT),
    ];
    let mut ok = true;
    for &(name, rva, expected) in checks {
        let addr = base + rva;
        if check_bytes(addr, expected) {
            continue;
        }
        if let Some((kind, dest)) = detect_external_detour_kind(addr) {
            tracing::info!("intimacy::prompt: {name} (+{rva:#x}) externally detoured ({kind} -> {dest:#x}); accepting");
            continue;
        }
        tracing::error!("intimacy::prompt: prologue mismatch at {name} (+{rva:#x})");
        ok = false;
    }
    ok
}

fn get_prompt_system(base: usize) -> Option<usize> {
    let sys = unsafe { rd::<usize>(base + RVA_PROMPT_SYSTEM_PTR)? };
    if !is_valid_ptr(sys) {
        return None;
    }
    let active = unsafe { rd::<u8>(sys + 0xE8)? };
    (active == 1).then_some(sys)
}

unsafe fn resolve_control_input(base: usize, candidates: &[(&'static str, u32)]) -> Option<(&'static str, u16, u8)> {
    let lookup: unsafe extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(base + RVA_CONTROL_HASH_TO_INPUT) };
    let map_ptr = base + RVA_CONTROL_HASH_MAP;
    for &(name, hash) in candidates {
        let mut out = [0u8; 4];
        unsafe { lookup(map_ptr, &mut out, hash) };
        let input_id = u16::from_le_bytes([out[0], out[1]]);
        let input_flag = out[2];
        if input_id != 0 && input_flag != 0 {
            return Some((name, input_id, input_flag));
        }
    }
    None
}

unsafe fn set_prompt_flag(base: usize, prompt: usize, flag_idx: u32, val: bool) {
    let f: unsafe extern "win64" fn(usize, u32, u8) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_FLAG) };
    unsafe { f(prompt, flag_idx, u8::from(val)) };
}

unsafe fn set_prompt_enabled(base: usize, prompt: usize, enabled: bool) {
    let f: unsafe extern "win64" fn(usize, u8) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_ENABLED) };
    unsafe { f(prompt, u8::from(enabled)) };
}

unsafe fn set_prompt_text_cstr(base: usize, prompt: usize, text: &str) {
    let Ok(cs) = CString::new(text.replace('\0', "")) else { return };
    let set_cstr: unsafe extern "win64" fn(usize, *const i8) -> u8 =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_TEXT_CSTR) };
    let after: unsafe extern "win64" fn(usize, usize) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_AFTER_SET_TEXT) };
    let changed = unsafe { set_cstr(prompt + UIPROMPT_TEXT_OFF, cs.as_ptr()) };
    if changed != 0 {
        unsafe {
            let dirty = (prompt + UIPROMPT_DIRTY_OFF) as *mut u8;
            *dirty |= 2;
        }
    }
    unsafe { after(prompt, 0) };
}

unsafe fn create_and_register_slot(
    base: usize,
    sys: usize,
    unique_id: u64,
    candidates: &[(&'static str, u32)],
    initial_label: &str,
    explicit_sort_order: Option<i32>,
) -> usize {
    let Some(control) = (unsafe { resolve_control_input(base, candidates) }) else {
        tracing::warn!("intimacy::prompt: failed to resolve control input for slot {unique_id:#x}");
        return 0;
    };
    unsafe { register_slot(base, sys, unique_id, control, initial_label, explicit_sort_order, &[], &[], false) }
}

/// Everything the prompt needs is set before it is registered. Fork: `flags`, `types`, and whether it is on from the start.
unsafe fn register_slot(
    base: usize,
    sys: usize,
    unique_id: u64,
    (ctrl_name, input_id, input_flag): (&'static str, u16, u8),
    initial_label: &str,
    explicit_sort_order: Option<i32>,
    flags: &[u32],
    types: &[u32],
    shown: bool,
) -> usize {
    let rage_alloc: unsafe extern "win64" fn(usize) -> usize =
        unsafe { std::mem::transmute(base + RVA_RAGE_ALLOC) };
    let prompt = unsafe { rage_alloc(UIPROMPT_SIZE) };
    if !is_valid_ptr(prompt) {
        tracing::error!("intimacy::prompt: RAGE alloc(0xD00) failed for slot {unique_id:#x}");
        return 0;
    }

    let mut params = AlignedPromptParams { bytes: [0u8; 0xC0] };
    let params_ctor: unsafe extern "win64" fn(*mut AlignedPromptParams) -> *mut AlignedPromptParams =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_PARAMS_CTOR) };
    let prompt_ctor: unsafe extern "win64" fn(usize, *const AlignedPromptParams) -> usize =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_CTOR) };
    let set_id: unsafe extern "win64" fn(usize, u64) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_ID) };
    let set_std_mode: unsafe extern "win64" fn(usize) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_STD_MODE) };
    let add_ctrl: unsafe extern "win64" fn(usize, u16, u8) -> u32 =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_ADD_CONTROL) };
    let register: unsafe extern "win64" fn(usize, usize) =
        unsafe { std::mem::transmute(base + RVA_UIPROMPT_REGISTER) };

    unsafe {
        params_ctor(&mut params);
        prompt_ctor(prompt, &params);
        set_prompt_flag(base, prompt, FLAG_VISIBLE, shown);
        set_prompt_flag(base, prompt, FLAG_SCRIPT, true);
        set_prompt_flag(base, prompt, FLAG_IGNORE_DISABLED_CONTROL, true);
        for &f in flags {
            set_prompt_flag(base, prompt, f, true);
        }
        for &t in types {
            set_type(prompt, t, true);
        }
        set_id(prompt, unique_id);
        set_std_mode(prompt);
        let ctrl_idx = add_ctrl(prompt, input_id, input_flag);
        if let Some(order) = explicit_sort_order {
            std::ptr::write_volatile((prompt + UIPROMPT_EXPLICIT_ORDER_OFF) as *mut i32, order);
            std::ptr::write_volatile((prompt + UIPROMPT_USE_EXPLICIT_ORDER_OFF) as *mut u8, 1);
            std::ptr::write_volatile((prompt + UIPROMPT_SORT_ORDER_CACHE_OFF) as *mut i32, SORT_ORDER_UNSET);
        }
        set_prompt_text_cstr(base, prompt, initial_label);
        set_prompt_enabled(base, prompt, shown);
        register(sys, prompt);

        tracing::info!(
            "intimacy::prompt: registered native CUiPrompt slot {unique_id:#x} @ {prompt:#x} ctrl={ctrl_name} (id={input_id:#x}, flag={input_flag:#x}, idx={ctrl_idx}, order={explicit_sort_order:?})"
        );
    }

    prompt
}

fn ensure_initialized(mgr: &mut PromptManager, base: usize) -> bool {
    if mgr.init_attempted {
        return mgr.prologues_ok && mgr.slots[0].ptr != 0;
    }
    let Some(sys) = get_prompt_system(base) else {
        return false;
    };
    mgr.init_attempted = true;
    mgr.prologues_ok = verify_prompt_prologues(base);
    if !mgr.prologues_ok {
        return false;
    }

    unsafe {
        mgr.slots[0].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_SPEND_TIME,
            PRIMARY_Y_HASHES,
            "Spend Time With Mandy",
            Some(0),
        );
        mgr.slots[1].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_SEND_HOME,
            SECONDARY_X_HASHES,
            "Send Mandy Home",
            Some(1),
        );
        mgr.slots[2].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_PHONE_BOOK,
            PHONE_ACCEPT_HASHES,
            "Text to Book",
            None,
        );
        mgr.slots[3].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_FURNITURE,
            PRIMARY_Y_HASHES,
            "Use Bed with Mandy",
            None,
        );
        mgr.slots[4].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_CAR_PRIMARY,
            SECONDARY_X_HASHES,
            "Use Front Seat with Mandy",
            None,
        );
        mgr.slots[5].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_CAR_SECONDARY,
            CAR_SECONDARY_B_HASHES,
            "Use Backseat with Mandy",
            None,
        );
        mgr.slots[6].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_ESCORT_PRIMARY,
            PRIMARY_Y_HASHES,
            "Dance on Pole",
            Some(0),
        );
        mgr.slots[7].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_ESCORT_SECONDARY,
            SECONDARY_X_HASHES,
            "Strip / Restore Outfit",
            Some(1),
        );
        mgr.slots[8].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_ESCORT_CANCEL,
            CAR_SECONDARY_B_HASHES,
            "Stop Dancing",
            Some(2),
        );
        mgr.slots[9].ptr = create_and_register_slot(
            base,
            sys,
            PROMPT_ID_FLIRT,
            PRIMARY_Y_HASHES,
            "Flirt",
            None,
        );
    }

    let ok = mgr.slots[0].ptr != 0;
    READY.store(ok, Ordering::Release);
    ok
}

/// Fork: gives a prompt a type or takes it away.
unsafe fn set_type(prompt: usize, t: u32, on: bool) {
    let types = unsafe { &*((prompt + UIPROMPT_TYPES_OFF) as *const std::sync::atomic::AtomicU32) };
    if on {
        types.fetch_or(1 << t, Ordering::AcqRel);
    } else {
        types.fetch_and(!(1 << t), Ordering::AcqRel);
    }
}

fn apply_slot(base: usize, slot: &mut PromptSlot, text: Option<&str>) {
    let text = if crate::quiet_hud() { None } else { text };
    if slot.ptr == 0 {
        return;
    }
    match text {
        Some(lbl) if !lbl.is_empty() => {
            if slot.last_text != lbl {
                unsafe { set_prompt_text_cstr(base, slot.ptr, lbl) };
                slot.last_text.clear();
                slot.last_text.push_str(lbl);
            }
            if !slot.visible {
                unsafe {
                    set_prompt_flag(base, slot.ptr, FLAG_VISIBLE, true);
                    set_prompt_enabled(base, slot.ptr, true);
                }
                slot.visible = true;
                slot.prev_pressed = false;
                slot.armed_release = false;
            }
        }
        _ => {
            if slot.visible {
                unsafe {
                    set_prompt_enabled(base, slot.ptr, false);
                    set_prompt_flag(base, slot.ptr, FLAG_VISIBLE, false);
                }
                slot.visible = false;
                slot.prev_pressed = false;
                slot.armed_release = false;
            }
        }
    }
}

#[inline]
fn step_slot_latch(prev_pressed: &mut bool, armed_release: &mut bool, down: bool) -> bool {
    if !*armed_release {
        if !down {
            *armed_release = true;
        }
        *prev_pressed = down;
        return false;
    }
    let edge = down && !*prev_pressed;
    *prev_pressed = down;
    edge
}

pub(crate) fn pad_btn_input_candidates(btn: u32) -> &'static [&'static str] {
    match btn {
        gamepad::BTN_A => &["INPUT_CONTEXT_A", "INPUT_FRONTEND_ACCEPT", "INPUT_SPRINT"],
        gamepad::BTN_B => &["INPUT_CONTEXT_B", "INPUT_FRONTEND_CANCEL", "INPUT_MELEE_ATTACK_LIGHT"],
        gamepad::BTN_X => &["INPUT_CONTEXT_X", "INPUT_FRONTEND_X", "INPUT_JUMP", "INPUT_RELOAD"],
        gamepad::BTN_Y => &["INPUT_CONTEXT_Y", "INPUT_FRONTEND_Y", "INPUT_ENTER", "INPUT_PICKUP"],
        gamepad::BTN_LB => &["INPUT_FRONTEND_LB", "INPUT_OPEN_WHEEL_MENU", "INPUT_GAME_MENU_TAB_LEFT"],
        gamepad::BTN_RB => &["INPUT_FRONTEND_RB", "INPUT_COVER", "INPUT_GAME_MENU_TAB_RIGHT"],
        gamepad::BTN_LT => &["INPUT_CONTEXT_LT", "INPUT_FRONTEND_LT", "INPUT_AIM"],
        gamepad::BTN_RT => &["INPUT_CONTEXT_RT", "INPUT_FRONTEND_RT", "INPUT_ATTACK"],
        gamepad::BTN_LTHUMB => &["INPUT_FRONTEND_LS", "INPUT_DUCK", "INPUT_SPECIAL_ABILITY"],
        gamepad::BTN_RTHUMB => &["INPUT_FRONTEND_RS", "INPUT_LOOK_BEHIND", "INPUT_SPECIAL_ABILITY_SECONDARY"],
        gamepad::BTN_DPAD_UP => &["INPUT_FRONTEND_UP", "INPUT_PHONE"],
        gamepad::BTN_DPAD_DOWN => &["INPUT_FRONTEND_DOWN", "INPUT_HUD_SPECIAL"],
        gamepad::BTN_DPAD_LEFT => &["INPUT_FRONTEND_LEFT", "INPUT_SELECT_QUICKSELECT_SIDEARMS_LEFT"],
        gamepad::BTN_DPAD_RIGHT => &["INPUT_FRONTEND_RIGHT", "INPUT_SELECT_QUICKSELECT_SIDEARMS_RIGHT"],
        gamepad::BTN_START => &["INPUT_FRONTEND_PAUSE", "INPUT_FRONTEND_PAUSE_ALTERNATE"],
        gamepad::BTN_BACK => &["INPUT_FRONTEND_SELECT", "INPUT_NEXT_CAMERA"],
        _ => &[],
    }
}

unsafe fn resolve_control_by_names(base: usize, names: &[&'static str]) -> Option<(&'static str, u16, u8)> {
    let lookup: unsafe extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(base + RVA_CONTROL_HASH_TO_INPUT) };
    let map_ptr = base + RVA_CONTROL_HASH_MAP;
    for &name in names {
        let hash = joaat(name);
        let mut out = [0u8; 4];
        unsafe { lookup(map_ptr, &mut out, hash) };
        let input_id = u16::from_le_bytes([out[0], out[1]]);
        let input_flag = out[2];
        if input_id != 0 && input_flag != 0 {
            return Some((name, input_id, input_flag));
        }
    }
    None
}

/// Live-updates `CUiPrompt::m_controls` (`[prompt + 0x30..0x44]`) to match the player's
/// full native `PadBind` (or restores the default `INPUT_CONTEXT_Y`/`X` when `PadBind::NONE`),
/// configures the game's native 2-slot bucket coexistence (`FLAG_ALLOW_CONCURRENT_MODES` bit 13 +
/// `[prompt + 0xC7A] = 1`/`2`) whenever both crib prompts share a physical button, refreshes
/// explicit HUD sort order, and marks `[prompt + 0xC7C] |= 0x02` so `CPromptSystem::BeginFrame`
/// rebuilds control buckets cleanly.
unsafe fn sync_slot_controls(
    base: usize,
    slot: &mut PromptSlot,
    slot_idx: usize,
    pad_bind: PadBind,
    allow_shared: bool,
) {
    if slot.ptr == 0 || (slot.last_pad_bind == Some(pad_bind) && slot.shared_control == allow_shared) {
        return;
    }
    let default_cands = if slot_idx == 0 { PRIMARY_Y_HASHES } else { SECONDARY_X_HASHES };
    let mut resolved: Vec<(&'static str, u16, u8)> = Vec::new();
    let mut matched = true;

    if pad_bind == PadBind::NONE {
        if let Some(c) = unsafe { resolve_control_input(base, default_cands) } {
            resolved.push(c);
        }
    } else {
        if pad_bind.modifier != 0 {
            if let Some(c) = unsafe { resolve_control_by_names(base, pad_btn_input_candidates(pad_bind.modifier)) } {
                resolved.push(c);
            } else {
                matched = false;
            }
        }
        let names = pad_btn_input_candidates(pad_bind.button);
        if let Some(c) = unsafe { resolve_control_by_names(base, names) } {
            resolved.push(c);
        } else {
            matched = false;
        }
        if resolved.is_empty() {
            matched = false;
            if let Some(c) = unsafe { resolve_control_input(base, default_cands) } {
                resolved.push(c);
            }
        }
    }

    if resolved.is_empty() {
        return;
    }

    let slot_mask = control_slot_mask(slot_idx, allow_shared);
    unsafe {
        if slot_mask != 0 {
            std::ptr::write_volatile((slot.ptr + UIPROMPT_CONTROL_SLOT_MASK_OFF) as *mut u16, slot_mask);
            set_prompt_flag(base, slot.ptr, FLAG_ALLOW_CONCURRENT_MODES, true);
        } else {
            set_prompt_flag(base, slot.ptr, FLAG_ALLOW_CONCURRENT_MODES, false);
            std::ptr::write_volatile((slot.ptr + UIPROMPT_CONTROL_SLOT_MASK_OFF) as *mut u16, 0);
        }

        let base_entries = (slot.ptr + UIPROMPT_CONTROLS_OFF) as *mut u8;
        std::ptr::write_bytes(base_entries, 0, 16);
        for (i, &(_, id, flag)) in resolved.iter().take(4).enumerate() {
            let entry = base_entries.add(i * 4);
            std::ptr::write_unaligned(entry as *mut u16, id);
            *entry.add(2) = flag;
            *entry.add(3) = 0;
        }
        let count_ptr = (slot.ptr + UIPROMPT_CONTROL_COUNT_OFF) as *mut i32;
        std::ptr::write_volatile(count_ptr, resolved.len().min(4) as i32);

        // Invalidate cached `sort_order` so `FillHudData` (`0x14047E55C`) recomputes from explicit `0xC00`.
        std::ptr::write_volatile((slot.ptr + UIPROMPT_SORT_ORDER_CACHE_OFF) as *mut i32, SORT_ORDER_UNSET);

        // Trigger `CPromptSystem::BeginFrame` (`0x14097C340` -> `0x1456E1B90`) to rebuild control buckets.
        let rt_flags = (slot.ptr + UIPROMPT_RUNTIME_FLAGS_OFF) as *mut u8;
        let prev_rt = std::ptr::read_volatile(rt_flags);
        std::ptr::write_volatile(rt_flags, prev_rt | UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS);

        if let Some(mode) = rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF)
            && is_valid_ptr(mode)
        {
            std::ptr::write_volatile((mode + STD_MODE_PRESSED_BITS_OFF) as *mut u16, 0);
            std::ptr::write_volatile((mode + STD_MODE_PROGRESS_OFF) as *mut f32, 0.0);
        }

        let dirty = (slot.ptr + UIPROMPT_DIRTY_OFF) as *mut u8;
        *dirty |= 2;
        let after: unsafe extern "win64" fn(usize, usize) =
            std::mem::transmute(base + RVA_UIPROMPT_AFTER_SET_TEXT);
        after(slot.ptr, 0);
        if slot.visible {
            set_prompt_enabled(base, slot.ptr, false);
            set_prompt_flag(base, slot.ptr, FLAG_VISIBLE, false);
            slot.visible = false;
        }
    }

    let names: Vec<&str> = resolved.iter().map(|(n, _, _)| *n).collect();
    tracing::info!(
        "intimacy::prompt: slot {slot_idx} controls -> [{}] (bind={}, matched={matched}, concurrent_f13={}, slot_mask={slot_mask:#x})",
        names.join(" + "),
        pad_bind.format_ini(),
        slot_mask != 0
    );
    if slot.first != 0 {
        // Another key: that one may be free.
        unsafe { std::ptr::write_volatile((slot.ptr + UIPROMPT_SCORE_OFF) as *mut f32, 0.0) };
        (slot.first, slot.won) = (0, false);
    }
    slot.last_pad_bind = Some(pad_bind);
    slot.shared_control = allow_shared;
    slot.ctrl_count = resolved.len().min(4) as u8;
    slot.pad_matched = matched;
    slot.prev_pressed = false;
    slot.armed_release = false;
}

#[inline]
fn eval_slot_down(ctrl_count: u8, bits: u8, progress: f32, kb_active: bool) -> bool {
    if ctrl_count >= 2 {
        if kb_active {
            // Physical keyboard key active with default Game Prompt (`spend_time = None`):
            // the Xbox title maps control[1] (e.g. `INPUT_CONTEXT_Y` -> `F`, `INPUT_CONTEXT_X` -> `Space`).
            let action_bit: u8 = 1u8 << (ctrl_count - 1);
            (bits & action_bit) != 0
        } else {
            // Controller / idle: require ALL bound controls simultaneously (e.g. `LB + Y` => bits & 0x3 == 0x3)
            // so a bare `Y`/`X` press or 1-frame release lag (`bits = 0x2, progress = 0.00`) NEVER fires.
            let req_mask: u8 = (1u8 << ctrl_count) - 1;
            (bits & req_mask) == req_mask
        }
    } else {
        (bits & 1) != 0 || progress > 0.5
    }
}

fn poll_slot_triggered(slot: &mut PromptSlot, label: &str, kb_active: bool) -> bool {
    if !slot.visible || !is_valid_ptr(slot.ptr) {
        slot.prev_pressed = false;
        slot.armed_release = false;
        return false;
    }
    let Some(mode) = (unsafe { rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF) }) else {
        return false;
    };
    if !is_valid_ptr(mode) {
        return false;
    }
    let bits = unsafe { rd::<u8>(mode + STD_MODE_PRESSED_BITS_OFF) }.unwrap_or(0);
    let progress = unsafe { rd::<f32>(mode + STD_MODE_PROGRESS_OFF) }.unwrap_or(0.0);
    let down = eval_slot_down(slot.ctrl_count, bits, progress, kb_active);
    let triggered = step_slot_latch(&mut slot.prev_pressed, &mut slot.armed_release, down);
    if triggered {
        let log_lbl = if slot.last_text.is_empty() { label } else { slot.last_text.as_str() };
        tracing::info!(
            "intimacy::prompt: native CUiPrompt '{log_lbl}' triggered (slot={:#x}, mode={mode:#x}, bits={bits:#x}, progress={progress:.2}, kb_active={kb_active})",
            slot.ptr
        );
    }
    triggered
}

/// True when `slot_idx` (`0` = Spend Time, `1` = Send Home) successfully applied the player's
/// rebound controller `PadBind` onto the game's native `CUiPrompt::m_controls`.
pub fn slot_pad_matched(slot_idx: usize) -> bool {
    if !READY.load(Ordering::Acquire) || slot_idx >= 2 {
        return false;
    }
    PROMPTS.try_lock().map(|m| m.slots[slot_idx].pad_matched).unwrap_or(false)
}

/// Polls the game's native `CStandardPromptMode` input state for both registered crib prompts.
/// `kb_active` must be true ONLY when a physical keyboard key (not a controller button or its
/// release-lag frame) is actively driving input.
/// Returns `(primary_triggered, secondary_triggered)` on a clean rising edge after release.
pub fn poll_triggered(kb_active: bool) -> (bool, bool) {
    if !READY.load(Ordering::Acquire) {
        return (false, false);
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return (false, false);
    };
    let primary = poll_slot_triggered(&mut mgr.slots[0], "Spend Time With Mandy", kb_active);
    let secondary = poll_slot_triggered(&mut mgr.slots[1], "Send Mandy Home", kb_active);
    (primary, secondary)
}

/// Polls the game's native `CStandardPromptMode` for the Fappages phone booking prompt (`slot[2]`).
pub fn poll_phone_book_triggered() -> bool {
    if !READY.load(Ordering::Acquire) {
        return false;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return false;
    };
    poll_slot_triggered(&mut mgr.slots[2], "Text to Book", false)
}

/// Clears trigger latch on the Fappages phone booking prompt (`slot[2]`).
pub fn reset_phone_book_latch() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        mgr.slots[2].prev_pressed = false;
        mgr.slots[2].armed_release = false;
    }
}

/// Shows or hides the Fappages phone booking `CUiPrompt` (`slot[2]`, bound to `INPUT_CELLPHONE_SELECT`).
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
pub fn set_phone_book_prompt(label: Option<&str>) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return;
    };
    if label.is_none() {
        if !READY.load(Ordering::Acquire) {
            return;
        }
    } else if !ensure_initialized(&mut mgr, base) {
        return;
    }
    apply_slot(base, &mut mgr.slots[2], label);
}

/// Clears trigger edge latches while prompts are inactive/occluded so stale presses never fire later.
pub fn reset_trigger_latches() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        for slot in &mut mgr.slots[..2] {
            slot.prev_pressed = false;
            slot.armed_release = false;
        }
    }
}

/// Polls the game's native `CStandardPromptMode` for the context-specific furniture/wall/car prompts:
/// - On-foot furniture/wall (`slot[3]`, `[Y / E]`)
/// - Parked car primary (`slot[4]`, `[X / G]`: Front Seat / Car Hood / Car Trunk / Car Side)
/// - Parked car secondary (`slot[5]`, `[B]`: Backseat)
pub fn poll_furniture_triggered() -> (bool, bool) {
    if !READY.load(Ordering::Acquire) {
        return (false, false);
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return (false, false);
    };
    let primary = poll_slot_triggered(&mut mgr.slots[3], "Use Furniture", false)
        || poll_slot_triggered(&mut mgr.slots[4], "Use Car", false);
    let secondary = poll_slot_triggered(&mut mgr.slots[5], "Use Backseat", false);
    (primary, secondary)
}

/// Clears trigger latches on all context-specific furniture/wall/car prompts (`slot[3..6]`).
pub fn reset_furniture_latch() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        for slot in &mut mgr.slots[3..6] {
            slot.prev_pressed = false;
            slot.armed_release = false;
        }
    }
}

/// Shows or hides context-specific furniture/wall/car `CUiPrompt` slots:
/// - `is_car == false`: shows `slot[3]` (`[Y / E]`) for Bed/Couch/Chair/Table/Counter/Wall, and
///   optionally keeps `slot[1]` (`Send <Name> Home`, `dismiss_opt`) visible right underneath so
///   players can immediately dismiss their date after finishing a truck-bed, wall, or furniture scene.
/// - `is_car == true`: shows `slot[4]` (`[X / G]`) + optional `slot[5]` (`[B]`) so `[Y]` ALWAYS
///   enters/exits vehicles cleanly with zero conflict.
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
pub fn set_furniture_prompts(
    primary: Option<&str>,
    secondary: Option<&str>,
    is_car: bool,
    dismiss_opt: Option<(&str, PadBind)>,
) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return;
    };
    if primary.is_none() && secondary.is_none() && dismiss_opt.is_none() {
        if !mgr.init_attempted {
            return;
        }
        apply_slot(base, &mut mgr.slots[3], None);
        apply_slot(base, &mut mgr.slots[4], None);
        apply_slot(base, &mut mgr.slots[5], None);
        return;
    }
    if !ensure_initialized(&mut mgr, base) {
        return;
    }
    // Always hide base primary standing prompt while a real furniture/wall/car prompt is active.
    apply_slot(base, &mut mgr.slots[0], None);
    if is_car {
        apply_slot(base, &mut mgr.slots[1], None);
        apply_slot(base, &mut mgr.slots[3], None);
        apply_slot(base, &mut mgr.slots[4], primary);
        apply_slot(base, &mut mgr.slots[5], secondary);
    } else {
        apply_slot(base, &mut mgr.slots[4], None);
        apply_slot(base, &mut mgr.slots[5], None);
        apply_slot(base, &mut mgr.slots[3], primary);
        if let Some((d_lbl, d_pad)) = dismiss_opt {
            unsafe { sync_slot_controls(base, &mut mgr.slots[1], 1, d_pad, false) };
            apply_slot(base, &mut mgr.slots[1], Some(d_lbl));
        } else {
            apply_slot(base, &mut mgr.slots[1], None);
        }
    }
}

/// Updates the game's native bottom-right `CUiPrompt` slots (must be called on the script thread under `RVA_NATIVES_LOCK`),
/// dynamically syncing each slot's native button glyphs (`[prompt + 0x30]`) to the player's rebound `PadBind`
/// and hiding any active furniture/wall/car slots (`slot[3..6]`).
pub fn set_prompts_with_binds(
    primary: Option<&str>,
    primary_pad: PadBind,
    secondary: Option<&str>,
    secondary_pad: PadBind,
) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else { return };
    if primary.is_none() && secondary.is_none() {
        if !mgr.init_attempted {
            return;
        }
    } else if !ensure_initialized(&mut mgr, base) {
        return;
    }
    apply_slot(base, &mut mgr.slots[3], None);
    apply_slot(base, &mut mgr.slots[4], None);
    apply_slot(base, &mut mgr.slots[5], None);
    let allow_shared = primary.is_some()
        && secondary.is_some()
        && slots_share_physical_button(primary_pad, secondary_pad);
    if primary.is_some() {
        unsafe { sync_slot_controls(base, &mut mgr.slots[0], 0, primary_pad, allow_shared) };
    }
    if secondary.is_some() {
        unsafe { sync_slot_controls(base, &mut mgr.slots[1], 1, secondary_pad, allow_shared) };
    }
    apply_slot(base, &mut mgr.slots[0], primary);
    apply_slot(base, &mut mgr.slots[1], secondary);
}

/// Immediately hides all crib & furniture native bottom-right `CUiPrompt` slots (leaving Fappages `slot[2]` untouched).
pub fn hide_all() {
    set_prompts_with_binds(None, PadBind::NONE, None, PadBind::NONE);
}

/// Returns `true` if any Escort / Strip Club prompt slot (`slot[6..9]`) is currently visible.
pub fn has_visible_escort_prompts() -> bool {
    let Ok(mgr) = PROMPTS.try_lock() else {
        return false;
    };
    mgr.slots[6..9].iter().any(|s| s.visible)
}

/// Shows or hides native bottom-right `CUiPrompt` slots for Lucia's Pole Dance, Street Twerk,
/// and Street Escort loops (`slot[6]` `[Y/E]`, `slot[7]` `[X/G]`, `slot[8]` `[B]`).
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
/// Returns `false` if `PROMPTS` mutex was transiently busy so the caller can retry next tick.
pub fn set_escort_prompts(primary: Option<&str>, secondary: Option<&str>, cancel: Option<&str>) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return true;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return false;
    };
    if primary.is_none() && secondary.is_none() && cancel.is_none() {
        if !mgr.init_attempted {
            return true;
        }
        apply_slot(base, &mut mgr.slots[6], None);
        apply_slot(base, &mut mgr.slots[7], None);
        apply_slot(base, &mut mgr.slots[8], None);
        return true;
    }
    if !ensure_initialized(&mut mgr, base) {
        return true;
    }
    apply_slot(base, &mut mgr.slots[6], primary);
    apply_slot(base, &mut mgr.slots[7], secondary);
    apply_slot(base, &mut mgr.slots[8], cancel);
    true
}

/// Polls the game's native `CStandardPromptMode` for the Escort / Dance prompts (`slot[6..9]`):
/// returns `(primary_y, secondary_x, cancel_b)`.
pub fn poll_escort_triggered() -> (bool, bool, bool) {
    if !READY.load(Ordering::Acquire) {
        return (false, false, false);
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return (false, false, false);
    };
    let p = poll_slot_triggered(&mut mgr.slots[6], "Escort Primary", false);
    let s = poll_slot_triggered(&mut mgr.slots[7], "Escort Secondary", false);
    let c = poll_slot_triggered(&mut mgr.slots[8], "Escort Cancel", false);
    (p, s, c)
}

/// Clears trigger latches on all Escort / Dance prompt slots (`slot[6..9]`).
pub fn reset_escort_latches() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        for slot in &mut mgr.slots[6..9] {
            slot.prev_pressed = false;
            slot.armed_release = false;
        }
    }
}

/// Shows or hides Jason's native Club / Street Flirt `CUiPrompt` (`slot[9]`, bound to `INPUT_CONTEXT_Y`).
/// Must be called on the script thread under `RVA_NATIVES_LOCK`.
pub fn set_flirt_prompt(label: Option<&str>) {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return;
    };
    if label.is_none() {
        if !mgr.init_attempted {
            return;
        }
        apply_slot(base, &mut mgr.slots[9], None);
        return;
    }
    if !ensure_initialized(&mut mgr, base) {
        return;
    }
    apply_slot(base, &mut mgr.slots[9], label);
}

/// Polls the game's native `CStandardPromptMode` for Jason's Club / Street Flirt prompt (`slot[9]`).
pub fn poll_flirt_triggered() -> bool {
    if !READY.load(Ordering::Acquire) {
        return false;
    }
    let Ok(mut mgr) = PROMPTS.try_lock() else {
        return false;
    };
    poll_slot_triggered(&mut mgr.slots[9], "Flirt", false)
}

/// Clears trigger latch on Jason's Flirt prompt (`slot[9]`).
pub fn reset_flirt_latch() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if let Ok(mut mgr) = PROMPTS.try_lock() {
        mgr.slots[9].prev_pressed = false;
        mgr.slots[9].armed_release = false;
    }
}

/// Fork: shows the scene controls in `hints`, or hides them all with `None`. They have their own prompts,
/// apart from `slots[0..=9]`. Returns how many are visible, or `None` when the prompt lock was busy and
/// the caller must try again. Must be called under `RVA_NATIVES_LOCK`.
pub fn set_scene_hints(hints: Option<&[Option<crate::scene_prompts::Hint>; 3]>) -> Option<usize> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return Some(0);
    }
    let mut mgr = PROMPTS.try_lock().ok()?;
    let Some(hints) = hints else {
        for slot in &mut mgr.scene {
            apply_slot(base, slot, None);
        }
        return Some(0);
    };
    if !ensure_initialized(&mut mgr, base) {
        return Some(0);
    }
    if !mgr.scene_created {
        let Some(sys) = get_prompt_system(base) else { return Some(0) };
        mgr.scene_created = true;
        const FIRST: [&[(&str, u32)]; 3] = [CAR_SECONDARY_B_HASHES, PRIMARY_Y_HASHES, SECONDARY_X_HASHES];
        for (i, slot) in mgr.scene.iter_mut().enumerate() {
            slot.ptr = unsafe {
                create_and_register_slot(base, sys, PROMPT_ID_SCENE[i], FIRST[i], "Scene", Some(i as i32))
            };
        }
    }
    for (i, (slot, hint)) in mgr.scene.iter_mut().zip(hints).enumerate() {
        let Some(hint) = hint else {
            apply_slot(base, slot, None);
            continue;
        };
        unsafe { sync_slot_controls(base, slot, 10 + i, PadBind::single(hint.button), false) };
        // Without its own button it would show another one's icon.
        let text = (slot.pad_matched && slot.last_pad_bind.is_some()).then_some(hint.text.as_str());
        apply_slot(base, slot, text);
    }
    Some(mgr.scene.iter().filter(|s| s.visible).count())
}

/// Fork: what became of one of the focus rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// Asked for. Whether the game draws it is `why`: 0 it does, anything else is its reason not to.
    pub on: bool,
    pub why: u8,
    pub flags: u64,
    pub control: u16,
    pub types: u32,
    /// Its place in the game's list, once drawn.
    pub place: i32,
}

fn focus_row(slot: &PromptSlot) -> Row {
    let on = slot.visible && slot.ptr != 0;
    let at = |off| on.then_some(slot.ptr + off);
    Row {
        on,
        why: at(UIPROMPT_HIDDEN_WHY_OFF).and_then(|p| unsafe { rd::<u8>(p) }).unwrap_or(0xFF),
        flags: at(UIPROMPT_FLAGS_OFF).and_then(|p| unsafe { rd::<u64>(p) }).unwrap_or(0),
        control: at(UIPROMPT_CONTROLS_OFF).and_then(|p| unsafe { rd::<u16>(p) }).unwrap_or(0),
        types: at(UIPROMPT_TYPES_OFF).and_then(|p| unsafe { rd::<u32>(p) }).unwrap_or(0),
        place: at(UIPROMPT_SORT_ORDER_CACHE_OFF).and_then(|p| unsafe { rd::<i32>(p) }).unwrap_or(SORT_ORDER_UNSET),
    }
}

/// The game's reasons not to draw a prompt, as far as they are known.
pub fn why_hidden(why: u8) -> &'static str {
    match why {
        0 => "drawn",
        1 | 2 => "not registered yet",
        3 | 36 => "another option has its button",
        9 | 10 => "left out by the game's prompt filter",
        12 => "input is off",
        13 => "its control is not in use right now",
        16 | 38 => "out of range",
        19 => "switched off",
        33 => "waiting for its picture",
        34 => "not in the group on screen",
        39 => "its control is switched off",
        _ => "not known",
    }
}

/// Fork: shows the rows on whoever the player focuses, `(text, button)` each, or hides them. `None` when the
/// prompt lock was busy. Must be called under `RVA_NATIVES_LOCK`.
///
/// Fork 5 registered its row with another control and set the flags and its own control afterwards; it only
/// showed once the lock-on was over. In the two mods whose rows do show, all of it is set before.
pub fn set_focus_prompts(want: [Option<(&str, u32)>; 3]) -> Option<[Row; 3]> {
    let want = if crate::quiet_hud() { [None; 3] } else { want };
    const NONE: Row = Row { on: false, why: 0xFF, flags: 0, control: 0, types: 0, place: SORT_ORDER_UNSET };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return Some([NONE; 3]);
    }
    let mut mgr = PROMPTS.try_lock().ok()?;
    if want.iter().any(|w| w.is_some()) && !ensure_initialized(&mut mgr, base) {
        return Some([NONE; 3]);
    }
    for (i, want) in want.into_iter().enumerate() {
        let slot = &mut mgr.focus[i];
        // Never of that type while it is not wanted, or while it is not known that no mission is on.
        let always = slot.always && want.is_some() && mission_flag() == Some(false);
        if slot.ptr != 0 && !always {
            unsafe { set_type(slot.ptr, TYPE_ALWAYS, false) };
        }
        let Some((text, button)) = want else {
            apply_slot(base, slot, None);
            continue;
        };
        if slot.ptr == 0 {
            let Some(sys) = get_prompt_system(base) else { continue };
            // Without its own button it would show another key's icon.
            let Some(control) = (unsafe { resolve_control_by_names(base, pad_btn_input_candidates(button)) }) else { continue };
            slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_FOCUS[i], control, text, None, &FLAGS_LOCK_ON, FOCUS_TYPES[i], true) };
            if slot.ptr != 0 {
                slot.visible = true;
                slot.last_text = text.to_owned();
                slot.last_pad_bind = Some(PadBind::single(button));
            }
            continue;
        }
        unsafe { sync_slot_controls(base, slot, 13 + i, PadBind::single(button), false) };
        let text = (slot.pad_matched && slot.last_pad_bind.is_some()).then_some(text);
        apply_slot(base, slot, text);
        if always && slot.visible {
            unsafe { set_type(slot.ptr, TYPE_ALWAYS, true) };
        }
    }
    Some([0, 1, 2].map(|i| focus_row(&mgr.focus[i])))
}

/// Whether the game draws focus row `i` now. `None` when that cannot be told.
pub fn focus_drawn(i: usize) -> Option<bool> {
    let m = PROMPTS.try_lock().ok()?;
    let row = focus_row(&m.focus[i]);
    Some(row.on && row.why == 0)
}

/// Focus row `i` was not drawn. Tells the game to pass over the control's state if that is why, or, when that
/// did not help for `looks` looks, over everything. Says which, when something changed.
pub fn help_focus_row(i: usize, row: Row, looks: u8) -> Option<&'static str> {
    let mut m = PROMPTS.try_lock().ok()?;
    let slot = &mut m.focus[i];
    if slot.ptr == 0 || !slot.visible {
        return None;
    }
    if row.why == 0 {
        note_won(slot);
        return None;
    }
    if i < 2 && crate::focus::direct() && matches!(row.why, 3 | 36) {
        return win_button(slot, looks);
    }
    if row.types & 1 << TYPE_NO_CONTROL_CHECK == 0 {
        // Only for a control that is off. Any other reason is the game's own.
        if !matches!(row.why, 12 | 13 | 39) {
            return None;
        }
        unsafe { set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true) };
        return Some("its control's state is not looked at any more (type 17)");
    }
    if looks < LOOKS_BEFORE_ALWAYS || slot.always || mission_flag() != Some(false) {
        return None;
    }
    slot.always = true;
    unsafe { set_type(slot.ptr, TYPE_ALWAYS, true) };
    Some("from now on it is drawn without the game's checks while it is on offer (type 18)")
}

/// The text of a prompt, for the log.
fn text_of(prompt: usize) -> String {
    let at = prompt + UIPROMPT_TEXT_OFF;
    // Short ones are kept in place, and the last byte says so.
    let inline = unsafe { rd::<u8>(at + 0xF) }.is_some_and(|b| b & 0x80 != 0);
    let from = if inline { at } else { unsafe { rd::<usize>(at) }.unwrap_or(0) };
    if !is_valid_ptr(from) {
        return "?".to_owned();
    }
    (0..if inline { 15 } else { 48 })
        .map_while(|i| unsafe { rd::<u8>(from + i) }.filter(|&b| b != 0))
        .map(|b| if (0x20..0x7F).contains(&b) { b as char } else { '.' })
        .collect()
}

/// Writes down the game's options that are drawn, or that lost their button, `why`. At most `RIVAL_LINES` a session.
fn log_others(base: usize, ours: usize, when: &str, why: &[u8]) {
    const RIVAL_LINES: u32 = 30;
    static LINES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let Some(sys) = get_prompt_system(base) else { return };
    let list = unsafe { rd::<usize>(sys + PROMPT_SYSTEM_LIST_OFF) }.unwrap_or(0);
    let count = unsafe { rd::<u16>(sys + PROMPT_SYSTEM_COUNT_OFF) }.unwrap_or(0).min(256) as usize;
    if !is_valid_ptr(list) {
        return;
    }
    for i in 0..count {
        let Some(p) = unsafe { rd::<usize>(list + i * 8) }.filter(|&p| is_valid_ptr(p) && p != ours) else { continue };
        let on = unsafe { rd::<u64>(p + UIPROMPT_FLAGS_OFF) }.is_some_and(|f| f & 1 << FLAG_VISIBLE != 0);
        let reason = unsafe { rd::<u8>(p + UIPROMPT_HIDDEN_WHY_OFF) }.unwrap_or(0xFF);
        if !on || !why.contains(&reason) || LINES.fetch_add(1, Ordering::Relaxed) >= RIVAL_LINES {
            continue;
        }
        tracing::info!(
            "intimacy/prompt: {when}: '{}' control={:#x} score={:.1} reason={reason}",
            text_of(p),
            unsafe { rd::<u16>(p + UIPROMPT_CONTROLS_OFF) }.unwrap_or(0),
            unsafe { rd::<f32>(p + UIPROMPT_SCORE_OFF) }.unwrap_or(0.0),
        );
    }
}

fn note_won(slot: &mut PromptSlot) {
    if slot.first != 0 && !slot.won {
        slot.won = true;
        log_others(BASE.load(Ordering::Acquire), slot.ptr, "gave its button to a row of the mod", &[3, 36]);
    }
}

/// Another prompt has the row's button. It goes first from now on; if that is not enough, with the other control that
/// is on the same key. Says what was done.
fn win_button(slot: &mut PromptSlot, looks: u8) -> Option<&'static str> {
    let base = BASE.load(Ordering::Acquire);
    match slot.first {
        0 => log_others(base, slot.ptr, "on screen with a row that lost its button", &[0]),
        1 | 2 if looks >= 3 => {}
        _ => return None,
    }
    slot.first += 1;
    let button = slot.last_pad_bind.map_or(0, |b| b.button);
    let names = pad_btn_input_candidates(button);
    unsafe {
        set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true);
        std::ptr::write_volatile((slot.ptr + UIPROMPT_SCORE_OFF) as *mut f32, SCORE_FIRST);
        if slot.first == 2
            && let Some((_, id, flag)) = names.get(1..).and_then(|n| resolve_control_by_names(base, n))
        {
            let entry = (slot.ptr + UIPROMPT_CONTROLS_OFF) as *mut u8;
            std::ptr::write_unaligned(entry as *mut u16, id);
            *entry.add(2) = flag;
        }
        // Has the game decide on the buttons again.
        let rt = (slot.ptr + UIPROMPT_RUNTIME_FLAGS_OFF) as *mut u8;
        std::ptr::write_volatile(rt, std::ptr::read_volatile(rt) | UIPROMPT_RUNTIME_FLAG_DIRTY_BUCKETS);
        *((slot.ptr + UIPROMPT_DIRTY_OFF) as *mut u8) |= 2;
    }
    Some(match slot.first {
        1 => "another option had its button: from now on the row goes first",
        2 => "still not drawn: the other control on the same key is tried",
        _ => "GIVEN UP: its key cannot be won here, choose another one in VISF Settings",
    })
}

/// The five rows inside a car: whether each is drawn, and its key down.
pub const CAR_BUTTONS: [u32; 5] = [gamepad::BTN_X, gamepad::BTN_B, gamepad::BTN_X, gamepad::BTN_A, gamepad::BTN_B];

/// Gives a prompt the game's own hold mode. False: it has the usual one, without a ring.
unsafe fn give_ring(base: usize, prompt: usize, ms: u32) -> bool {
    if !crate::rva::hold_mode_ok() {
        return false;
    }
    let hold: unsafe extern "win64" fn(usize, u32) = unsafe { std::mem::transmute(base + crate::rva::RVA_PROMPT_HOLD_MODE) };
    unsafe { hold(prompt, ms) };
    let mode = unsafe { rd::<usize>(prompt + UIPROMPT_MODE_OFF) }.filter(|&m| is_valid_ptr(m));
    let ok = mode.is_some_and(|m| unsafe {
        rd::<usize>(m) == Some(base + VT_HOLD_MODE) && rd::<u32>(m + HOLD_MODE_MS_OFF) == Some(ms)
    });
    if !ok {
        let std_mode: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(base + RVA_UIPROMPT_SET_STD_MODE) };
        unsafe { std_mode(prompt) };
    }
    ok
}

/// Fork: shows the rows inside a parked car. The first two are held for `hold_ms`. As `set_focus_prompts`.
pub fn set_car_rows(want: [Option<&str>; 5], hold_ms: u32) -> Option<[Row; 5]> {
    let base = BASE.load(Ordering::Acquire);
    let mut mgr = PROMPTS.try_lock().ok()?;
    if base != 0 && (want.iter().any(|w| w.is_some()) && ensure_initialized(&mut mgr, base) || mgr.car.iter().any(|s| s.visible)) {
        for (i, want) in want.into_iter().enumerate() {
            let slot = &mut mgr.car[i];
            if slot.ptr == 0 {
                let (Some(text), Some(sys)) = (want, get_prompt_system(base)) else { continue };
                let button = CAR_BUTTONS[i];
                let Some(control) = (unsafe { resolve_control_by_names(base, pad_btn_input_candidates(button)) }) else { continue };
                slot.ptr = unsafe { register_slot(base, sys, PROMPT_ID_CAR_ROWS[i], control, text, Some(i as i32), &[], &[], false) };
                slot.last_pad_bind = Some(PadBind::single(button));
                if slot.ptr != 0 && i < 2 {
                    slot.ring = unsafe { give_ring(base, slot.ptr, hold_ms) };
                    if slot.ring {
                        tracing::info!("intimacy/car: the ring round the key fills in {hold_ms} ms");
                    } else {
                        tracing::warn!("intimacy/car: no ring round the key: the game's hold mode is not the expected one");
                    }
                }
            }
            if want.is_some() && !slot.visible {
                empty_ring(slot);
            }
            apply_slot(base, slot, want);
        }
    }
    Some([0, 1, 2, 3, 4].map(|i| focus_row(&mgr.car[i])))
}

fn empty_ring(slot: &PromptSlot) {
    let Some(mode) = slot.ring.then(|| unsafe { rd::<usize>(slot.ptr + UIPROMPT_MODE_OFF) }).flatten().filter(|&m| is_valid_ptr(m)) else {
        return;
    };
    unsafe {
        std::ptr::write_volatile((mode + HOLD_MODE_STATE_OFF) as *mut u32, 0);
        std::ptr::write_volatile((mode + HOLD_MODE_SINCE_OFF) as *mut u64, 0);
        std::ptr::write_volatile((mode + STD_MODE_PROGRESS_OFF) as *mut f32, 0.0);
        *((slot.ptr + UIPROMPT_DIRTY_OFF) as *mut u8) |= 2;
    }
}

/// Let go too soon: the ring is empty at once instead of running back.
pub fn car_row_let_go(i: usize) {
    if let Ok(m) = PROMPTS.try_lock() {
        empty_ring(&m.car[i]);
    }
}

/// `(drawn, its key down)` for each row inside the car. `None` when that cannot be told now.
pub fn car_rows_now() -> Option<[(bool, bool); 5]> {
    let m = PROMPTS.try_lock().ok()?;
    Some([0, 1, 2, 3, 4].map(|i| {
        let row = focus_row(&m.car[i]);
        let mode = if row.on { unsafe { rd::<usize>(m.car[i].ptr + UIPROMPT_MODE_OFF) }.filter(|&p| is_valid_ptr(p)) } else { None };
        // Only the key itself: a ring that fills or empties is no press.
        let down = mode.and_then(|p| unsafe { rd::<u8>(p + STD_MODE_PRESSED_BITS_OFF) }).is_some_and(|b| b & 1 != 0);
        (row.on && row.why == 0, down)
    }))
}

/// As `help_focus_row`, for row `i` inside the car.
pub fn help_car_row(i: usize, row: Row, looks: u8) -> Option<&'static str> {
    let mut m = PROMPTS.try_lock().ok()?;
    let slot = &mut m.car[i];
    if slot.ptr == 0 || !slot.visible {
        return None;
    }
    match row.why {
        0 => note_won(slot),
        3 | 36 => return win_button(slot, looks),
        12 | 13 | 39 if row.types & 1 << TYPE_NO_CONTROL_CHECK == 0 => {
            unsafe { set_type(slot.ptr, TYPE_NO_CONTROL_CHECK, true) };
            return Some("its control's state is not looked at any more (type 17)");
        }
        _ => {}
    }
    None
}

/// Takes `TYPE_ALWAYS` off at once, from any thread: only memory of the prompt's own is written. The script
/// thread, which may be standing still in a menu, takes the rows away when it runs again.
pub fn focus_rows_yield() {
    let Ok(m) = PROMPTS.try_lock() else { return };
    for slot in m.focus.iter().filter(|s| s.ptr != 0 && s.always) {
        unsafe { set_type(slot.ptr, TYPE_ALWAYS, false) };
    }
}

/// The first row's button. The others are read from the keyboard or the controller alone.
pub fn poll_focus_triggered() -> bool {
    PROMPTS.try_lock().is_ok_and(|mut m| poll_slot_triggered(&mut m.focus[0], "Focus", false))
}

/// A press only counts after the button has been seen up.
pub fn reset_focus_latch() {
    if let Ok(mut m) = PROMPTS.try_lock() {
        m.focus[0].prev_pressed = false;
        m.focus[0].armed_release = false;
    }
}

/// Fork, tests only: the prompt side of the simulated game.
#[cfg(test)]
pub mod sim_prompts {
    use super::*;

    extern "win64" fn alloc(n: usize) -> usize {
        crate::sim::mem(n)
    }
    extern "win64" fn lookup(_map: usize, out: *mut [u8; 4], hash: u32) {
        let id = (hash as u16) | 1;
        unsafe { *out = [id as u8, (id >> 8) as u8, 1, 0] };
    }

    /// As the game keeps them.
    extern "win64" fn set_flag(p: usize, bit: u32, on: u8) {
        unsafe {
            let f = (p + UIPROMPT_FLAGS_OFF) as *mut u64;
            *f = if on != 0 { *f | 1 << bit } else { *f & !(1 << bit) };
        }
    }
    extern "win64" fn add_control(p: usize, id: u16, flag: u8) -> u32 {
        unsafe {
            crate::sim::put(p + UIPROMPT_CONTROLS_OFF, [id, u16::from(flag)]);
            crate::sim::put(p + UIPROMPT_CONTROL_COUNT_OFF, 1i32);
        }
        0
    }
    /// What each prompt was like when it was registered: `(address, flags, control)`.
    pub static REGISTERED: Mutex<Vec<(usize, u64, u16)>> = Mutex::new(Vec::new());
    extern "win64" fn register(_sys: usize, p: usize) {
        let now = unsafe { ((p + UIPROMPT_FLAGS_OFF) as *const u64).read() };
        let control = unsafe { ((p + UIPROMPT_CONTROLS_OFF) as *const u16).read() };
        REGISTERED.lock().unwrap().push((p, now, control));
        BORN_TYPES.lock().unwrap().push((p, unsafe { ((p + UIPROMPT_TYPES_OFF) as *const u32).read() }));
    }

    pub fn install() {
        crate::sim::plant(RVA_UIPROMPT_SET_FLAG, set_flag as usize);
        crate::sim::plant(RVA_UIPROMPT_ADD_CONTROL, add_control as usize);
        crate::sim::plant(RVA_UIPROMPT_REGISTER, register as usize);
        crate::sim::plant(RVA_RAGE_ALLOC, alloc as usize);
        crate::sim::plant(RVA_CONTROL_HASH_TO_INPUT, lookup as usize);
        let sys = crate::sim::mem(0x1000);
        unsafe {
            crate::sim::put(sys + 0xE8, 1u8);
            crate::sim::put(BASE.load(Ordering::Relaxed) + RVA_PROMPT_SYSTEM_PTR, sys);
        }
    }

    pub fn scene_texts() -> Vec<String> {
        let m = PROMPTS.lock().unwrap();
        m.scene.iter().filter(|s| s.visible).map(|s| s.last_text.clone()).collect()
    }

    /// Scene prompts that share a control in memory, or any of the other ten that are on screen.
    pub fn clashes() -> usize {
        let m = PROMPTS.lock().unwrap();
        let ctl: Vec<u32> = m
            .scene
            .iter()
            .filter(|s| s.visible)
            .map(|s| unsafe { *((s.ptr + UIPROMPT_CONTROLS_OFF) as *const u32) })
            .collect();
        let same = (0..ctl.len()).filter(|&i| ctl[..i].contains(&ctl[i])).count();
        same + m.slots.iter().filter(|s| s.visible).count()
    }

    /// The focus rows on screen: text and control.
    pub fn focus() -> Vec<(String, u16)> {
        let m = PROMPTS.lock().unwrap();
        m.focus.iter().filter(|s| s.visible).map(|s| (s.last_text.clone(), focus_row(s).control)).collect()
    }
    /// The game does not draw row `i`, for reason `why`.
    pub fn hide_focus(i: usize, why: u8) {
        let m = PROMPTS.lock().unwrap();
        unsafe { crate::sim::put(m.focus[i].ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }
    pub fn focus_at_birth(i: usize) -> (u64, u16) {
        let p = PROMPTS.lock().unwrap().focus[i].ptr;
        REGISTERED.lock().unwrap().iter().find(|r| r.0 == p).map(|r| (r.1, r.2)).unwrap()
    }

    pub fn focus_types(i: usize) -> u32 {
        let m = PROMPTS.lock().unwrap();
        unsafe { rd::<u32>(m.focus[i].ptr + UIPROMPT_TYPES_OFF) }.unwrap()
    }
    /// The type each prompt had when it was registered.
    pub fn types_at_birth(i: usize) -> u32 {
        let p = PROMPTS.lock().unwrap().focus[i].ptr;
        BORN_TYPES.lock().unwrap().iter().find(|r| r.0 == p).map(|r| r.1).unwrap()
    }
    static BORN_TYPES: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

    pub fn focus_created() -> bool {
        PROMPTS.lock().unwrap().focus.iter().any(|s| s.ptr != 0)
    }

    /// Of the ten others, those on screen.
    pub fn others() -> Vec<String> {
        PROMPTS.lock().unwrap().slots.iter().filter(|s| s.visible).map(|s| s.last_text.clone()).collect()
    }

    /// The control `button` is drawn with.
    pub fn control_of(button: u32) -> u16 {
        (joaat(pad_btn_input_candidates(button)[0]) as u16) | 1
    }

    pub fn press_focus(down: bool) {
        let m = PROMPTS.lock().unwrap();
        unsafe {
            if rd::<usize>(m.focus[0].ptr + UIPROMPT_MODE_OFF).unwrap_or(0) == 0 {
                crate::sim::put(m.focus[0].ptr + UIPROMPT_MODE_OFF, crate::sim::mem(0x100));
            }
            let mode = rd::<usize>(m.focus[0].ptr + UIPROMPT_MODE_OFF).unwrap();
            crate::sim::put(mode + STD_MODE_PRESSED_BITS_OFF, u8::from(down));
        }
    }

    pub fn focus_score(i: usize) -> f32 {
        let m = PROMPTS.lock().unwrap();
        unsafe { rd::<f32>(m.focus[i].ptr + UIPROMPT_SCORE_OFF) }.unwrap()
    }

    pub fn car() -> Vec<String> {
        PROMPTS.lock().unwrap().car.iter().filter(|s| s.visible).map(|s| s.last_text.clone()).collect()
    }
    pub fn car_controls() -> Vec<u16> {
        PROMPTS.lock().unwrap().car.iter().filter(|s| s.visible).map(|s| focus_row(s).control).collect()
    }
    pub fn hide_car(i: usize, why: u8) {
        let m = PROMPTS.lock().unwrap();
        unsafe { crate::sim::put(m.car[i].ptr + UIPROMPT_HIDDEN_WHY_OFF, why) };
    }
    fn mode_of(p: usize) -> usize {
        unsafe {
            if rd::<usize>(p + UIPROMPT_MODE_OFF).unwrap_or(0) == 0 {
                crate::sim::put(p + UIPROMPT_MODE_OFF, crate::sim::mem(0x100));
            }
            rd::<usize>(p + UIPROMPT_MODE_OFF).unwrap()
        }
    }
    /// The buttons that are down now: every row on one of them sees it, on screen or not.
    pub fn hold_buttons(buttons: &[u32]) {
        let m = PROMPTS.lock().unwrap();
        for (slot, button) in m.car.iter().zip(CAR_BUTTONS).filter(|(s, _)| s.ptr != 0) {
            unsafe { crate::sim::put(mode_of(slot.ptr) + STD_MODE_PRESSED_BITS_OFF, u8::from(buttons.contains(&button))) };
        }
    }
    /// The game's hold mode for row `i`: state and how full the ring is, put there or read.
    pub fn ring(i: usize, set: Option<(u32, f32)>) -> Option<(u32, f32)> {
        let m = PROMPTS.lock().unwrap();
        let mode = m.car[i].ring.then(|| mode_of(m.car[i].ptr))?;
        unsafe {
            if let Some((state, full)) = set {
                crate::sim::put(mode + HOLD_MODE_STATE_OFF, state);
                crate::sim::put(mode + STD_MODE_PROGRESS_OFF, full);
            }
            Some((rd(mode + HOLD_MODE_STATE_OFF)?, rd(mode + STD_MODE_PROGRESS_OFF)?))
        }
    }
    extern "win64" fn hold_mode(p: usize, ms: u32) {
        let mode = crate::sim::mem(0x100);
        unsafe {
            crate::sim::put(mode, BASE.load(Ordering::Relaxed) + VT_HOLD_MODE);
            crate::sim::put(mode + HOLD_MODE_MS_OFF, ms);
            crate::sim::put(p + UIPROMPT_MODE_OFF, mode);
        }
    }
    /// The next time they are made again.
    pub fn forget_car() {
        for s in &mut PROMPTS.lock().unwrap().car {
            (s.ptr, s.visible, s.ring) = (0, false, false);
        }
    }
    pub fn install_hold_mode() {
        crate::sim::plant(crate::rva::RVA_PROMPT_HOLD_MODE, hold_mode as *const () as usize);
    }

    pub fn created() -> bool {
        PROMPTS.lock().unwrap().scene_created
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_params_is_16_byte_aligned() {
        assert_eq!(std::mem::align_of::<AlignedPromptParams>(), 16);
        assert!(std::mem::size_of::<AlignedPromptParams>() >= 0xB4);
    }

    #[test]
    fn prompt_ids_are_disjoint_from_burglary() {
        assert_ne!(PROMPT_ID_SPEND_TIME, PROMPT_ID_SEND_HOME);
        assert_ne!(PROMPT_ID_SPEND_TIME, PROMPT_ID_PHONE_BOOK);
        assert_ne!(PROMPT_ID_SEND_HOME, PROMPT_ID_PHONE_BOOK);
        assert_ne!(PROMPT_ID_FURNITURE, PROMPT_ID_SPEND_TIME);
        assert_ne!(PROMPT_ID_FURNITURE, PROMPT_ID_SEND_HOME);
        assert_ne!(PROMPT_ID_FURNITURE, PROMPT_ID_PHONE_BOOK);
        assert_ne!(PROMPT_ID_CAR_PRIMARY, PROMPT_ID_FURNITURE);
        assert_ne!(PROMPT_ID_CAR_PRIMARY, PROMPT_ID_SPEND_TIME);
        assert_ne!(PROMPT_ID_CAR_PRIMARY, PROMPT_ID_SEND_HOME);
        assert_ne!(PROMPT_ID_CAR_SECONDARY, PROMPT_ID_CAR_PRIMARY);
        assert_ne!(PROMPT_ID_CAR_SECONDARY, PROMPT_ID_FURNITURE);
        assert!(PROMPT_ID_SPEND_TIME > 0xBEBE_5000);
        assert!(PROMPT_ID_SEND_HOME > 0xBEBE_5000);
        assert!(PROMPT_ID_PHONE_BOOK > 0xBEBE_5000);
        assert!(PROMPT_ID_FURNITURE > 0xBEBE_5000);
        assert!(PROMPT_ID_CAR_PRIMARY > 0xBEBE_5000);
        assert!(PROMPT_ID_CAR_SECONDARY > 0xBEBE_5000);
    }

    #[test]
    fn prompt_latch_requires_release_before_firing_rising_edge() {
        let mut prev = false;
        let mut armed = false;
        // Button already held when prompt first appears (e.g. exiting car with F/Y) -> must not fire.
        assert!(!step_slot_latch(&mut prev, &mut armed, true));
        assert!(!armed);
        assert!(!step_slot_latch(&mut prev, &mut armed, true));
        // Release arms the latch.
        assert!(!step_slot_latch(&mut prev, &mut armed, false));
        assert!(armed);
        // Next fresh press fires once, held frame does not re-fire.
        assert!(step_slot_latch(&mut prev, &mut armed, true));
        assert!(!step_slot_latch(&mut prev, &mut armed, true));
        assert!(!step_slot_latch(&mut prev, &mut armed, false));
        assert!(step_slot_latch(&mut prev, &mut armed, true));
    }

    #[test]
    fn combo_slot_blocks_bare_y_release_lag_and_allows_kb_default() {
        // Exact live regression from `bbc-mods.log` line 385: `LB+Y` bound (`ctrl_count=2`),
        // controller tapped bare `Y` and released (`bits=0x2, progress=0.00, kb_active=false`).
        assert!(!eval_slot_down(2, 0x02, 0.0, false));
        // Bare `LB` alone (`bits=0x01`) must also never fire on controller.
        assert!(!eval_slot_down(2, 0x01, 0.0, false));
        // Full `LB+Y` combo (`bits=0x03` / `0x33`) fires cleanly on controller.
        assert!(eval_slot_down(2, 0x03, 1.0, false));
        assert!(eval_slot_down(2, 0x33, 1.0, false));
        // Default keyboard `F` / `Space` (`bits=0x02`, physical KB key active) still fires cleanly.
        assert!(eval_slot_down(2, 0x02, 0.0, true));
        // Single-control prompt (`ctrl_count=1`) fires on bit 0 or progress > 0.5.
        assert!(eval_slot_down(1, 0x01, 0.0, false));
        assert!(!eval_slot_down(1, 0x02, 0.0, false));
    }

    #[test]
    fn shared_physical_button_detection_enables_native_concurrent_slots_when_needed() {
        use gamepad::{BTN_LB, BTN_LT, BTN_RB, BTN_X, BTN_Y};

        // Disjoint pairs keep standard exclusive bucket behavior (slot mask = 0).
        assert!(!slots_share_physical_button(PadBind::NONE, PadBind::NONE));
        assert!(!slots_share_physical_button(PadBind::single(BTN_Y), PadBind::combo(BTN_LT, BTN_X)));
        assert!(!slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::combo(BTN_RB, BTN_X)));
        assert!(!slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::NONE));
        assert_eq!(control_slot_mask(0, false), 0);
        assert_eq!(control_slot_mask(1, false), 0);

        // Shared-modifier and shared-action pairs assign distinct native `0xC7A` slot masks (`1` & `2`).
        assert!(slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::combo(BTN_LB, BTN_X)));
        assert!(slots_share_physical_button(PadBind::combo(BTN_LT, BTN_Y), PadBind::combo(BTN_LT, BTN_X)));
        assert!(slots_share_physical_button(PadBind::combo(BTN_LT, BTN_Y), PadBind::single(BTN_Y)));
        assert!(slots_share_physical_button(PadBind::single(BTN_Y), PadBind::combo(BTN_LT, BTN_Y)));
        assert!(slots_share_physical_button(PadBind::combo(BTN_LB, BTN_Y), PadBind::combo(BTN_RB, BTN_Y)));
        assert!(slots_share_physical_button(PadBind::single(BTN_Y), PadBind::single(BTN_Y)));
        assert_eq!(control_slot_mask(0, true), 1);
        assert_eq!(control_slot_mask(1, true), 2);
        assert_eq!(control_slot_mask(2, true), 0);
    }
}
