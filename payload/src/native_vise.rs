//! Public VISE plugin entry points for the native build.
//!
//! VISE 0.9.10 exposes ABI 1.10 with only `init` and `shutdown` entry points;
//! `vise_plugin_start_early` belongs to later VISE code and is deliberately not
//! used here. This bridge calls only the stable `log` and `target_image` host
//! slots from inside `vise_plugin_init`.

use std::ffi::{c_char, c_void};

use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
    GetModuleHandleW,
};

const VISE_OK: i32 = 0;
const VISE_ERR_INVALID_ARG: i32 = 1;
const VISE_ERR_ABI_MISMATCH: i32 = 2;
const VISE_ERR_UNAVAILABLE: i32 = 7;
const VISE_ERR_INTERNAL: i32 = 8;
const VISE_ABI_MAJOR: u16 = 1;
const VISE_ABI_MINOR: u16 = 10;
const VISE_HOST_API_SIZE: u32 = 240;
const PLUGIN_NAME: &str = "VISF Native VISE";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const PLUGIN_AUTHOR: &str = "fxceless / FrouDump / native VISE adaptation";

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ViseStrView {
    data: *const c_char,
    len: usize,
}

#[repr(C)]
pub(crate) struct VisePluginInfo {
    size: u32,
    abi_major: u16,
    abi_minor: u16,
    name: ViseStrView,
    version: ViseStrView,
    author: ViseStrView,
}

#[repr(C)]
pub(crate) struct ViseTargetImageInfo {
    size: u32,
    coff_timestamp: u32,
    base_address: u64,
    image_size: u64,
    build: ViseStrView,
}

type ViseLogFn = unsafe extern "C" fn(*mut c_void, i32, ViseStrView);
type ViseTargetImageFn =
    unsafe extern "C" fn(*mut c_void, *mut ViseTargetImageInfo) -> i32;

/// Prefix through `target_image` of VISE's size-tagged host table. Later slots may
/// grow in ABI 1.x and are deliberately not part of this FFI declaration.
#[repr(C)]
pub(crate) struct ViseHostApi {
    size: u32,
    abi_major: u16,
    abi_minor: u16,
    ctx: *mut c_void,
    log: Option<ViseLogFn>,
    register_tick: *const c_void,
    unregister_tick: *const c_void,
    query_capability: *const c_void,
    register_ui: *const c_void,
    unregister_ui: *const c_void,
    invoke_native: *const c_void,
    invoke_interface: *const c_void,
    resolve_native_name: *const c_void,
    is_menu_open: *const c_void,
    target_image: Option<ViseTargetImageFn>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartupReport {
    pub total_hooks: usize,
    pub placed_hooks: usize,
    pub settings_ready: bool,
    pub dormant: bool,
}

fn static_view(text: &'static str) -> ViseStrView {
    ViseStrView { data: text.as_ptr().cast::<c_char>(), len: text.len() }
}

unsafe fn view_bytes<'a>(view: ViseStrView) -> Option<&'a [u8]> {
    if view.len == 0 {
        return Some(&[]);
    }
    if view.data.is_null() || view.len > 1024 * 1024 {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(view.data.cast::<u8>(), view.len) })
}

fn host_log(host: *const ViseHostApi, level: i32, text: &str) {
    let Some(host) = (unsafe { host.as_ref() }) else { return };
    let Some(log) = host.log else { return };
    let view = ViseStrView { data: text.as_ptr().cast::<c_char>(), len: text.len() };
    unsafe { log(host.ctx, level, view) };
}

fn host_compatible(host: &ViseHostApi) -> bool {
    host.size >= VISE_HOST_API_SIZE
        && host.abi_major == VISE_ABI_MAJOR
        && host.abi_minor >= VISE_ABI_MINOR
}

/// Keeps process-lifetime detours mapped even if VISE later unloads or quarantines
/// the plugin. This mirrors VISE's own treatment of code that owns long-lived hooks.
fn pin_this_module() -> bool {
    let mut module = std::ptr::null_mut();
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            pin_this_module as *const () as *const u16,
            &mut module,
        )
    };
    ok != 0 && !module.is_null()
}

pub(crate) fn dependency_summary(names: &[&str]) -> String {
    let mut out = String::new();
    for name in names {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let present = unsafe { !GetModuleHandleW(wide.as_ptr()).is_null() };
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(name);
        out.push('=');
        out.push_str(if present { "present" } else { "absent" });
    }
    out
}

pub(crate) fn phone_bridge_summary() -> &'static str {
    // The phone module probes vise_core_get_gameui_api lazily at runtime. Its own
    // log lines report table version and each tile registration/fallback.
    if dependency_summary(&["vise_core.dll", "vise-luau.asi"]).contains("vise-luau.asi=present") {
        "native VISE core present; phone table will be validated lazily by vise_phone"
    } else {
        "VISE core present; vise-luau.asi absent, so VISE phone tiles are unavailable"
    }
}

fn validate_target(image: &ViseTargetImageInfo) -> Result<(usize, String), String> {
    if image.size as usize != std::mem::size_of::<ViseTargetImageInfo>() {
        return Err(format!(
            "target image view has {} bytes, expected {}",
            image.size,
            std::mem::size_of::<ViseTargetImageInfo>()
        ));
    }
    let build = unsafe { view_bytes(image.build) }
        .ok_or_else(|| "target build string is null or implausibly large".to_owned())?;
    let build = std::str::from_utf8(build)
        .map_err(|_| "target build string is not UTF-8".to_owned())?
        .to_owned();
    if build != "1.0.2.1" {
        return Err(format!("unsupported game build '{build}' (VISF addresses require 1.0.2.1)"));
    }
    let base = usize::try_from(image.base_address)
        .map_err(|_| "target base address does not fit this process".to_owned())?;
    if base < 0x1_0000 || image.image_size < 0x0A00_0000 {
        return Err(format!(
            "target image looks invalid (base={base:#x}, image_size={:#x})",
            image.image_size
        ));
    }
    Ok((base, build))
}

pub(crate) fn run_initialization(
    install: impl FnOnce() -> Result<StartupReport, String>,
) -> Result<StartupReport, String> {
    install()
}

fn initialize_from_target(image: &ViseTargetImageInfo) -> Result<StartupReport, String> {
    crate::init_logging();
    let (base, build) = validate_target(image)?;
    if !pin_this_module() {
        return Err("could not pin visf.asi for the process lifetime".to_owned());
    }
    tracing::info!(
        "native VISE init target: build={build}, base={base:#x}, image_size={:#x}, \
         coff_timestamp={:#010x}",
        image.image_size,
        image.coff_timestamp
    );
    // The port records this value but has no call site that reads it. VISE keeps
    // title TLS private, so use its sentinel meaning "not supplied".
    crate::initialize_for_vise(base, u32::MAX, "vise_plugin_init")
}

fn fill_info(info: *mut VisePluginInfo) -> Result<(), i32> {
    let Some(info) = (unsafe { info.as_mut() }) else { return Err(VISE_ERR_INVALID_ARG) };
    info.size = std::mem::size_of::<VisePluginInfo>() as u32;
    info.abi_major = VISE_ABI_MAJOR;
    info.abi_minor = VISE_ABI_MINOR;
    info.name = static_view(PLUGIN_NAME);
    info.version = static_view(PLUGIN_VERSION);
    info.author = static_view(PLUGIN_AUTHOR);
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vise_plugin_init(
    host: *const ViseHostApi,
    info: *mut VisePluginInfo,
) -> i32 {
    if fill_info(info).is_err() {
        return VISE_ERR_INVALID_ARG;
    }
    let Some(host_ref) = (unsafe { host.as_ref() }) else { return VISE_ERR_INVALID_ARG };
    if !host_compatible(host_ref) {
        host_log(
            host,
            4,
            &format!(
                "VISF native VISE: incompatible host ABI {}.{} size {}; need 1.10+",
                host_ref.abi_major, host_ref.abi_minor, host_ref.size
            ),
        );
        return VISE_ERR_ABI_MISMATCH;
    }
    host_log(
        host,
        2,
        &format!(
            "VISF Native VISE {PLUGIN_VERSION}: init (host ABI {}.{})",
            host_ref.abi_major, host_ref.abi_minor
        ),
    );

    let Some(target_image) = host_ref.target_image else {
        host_log(
            host,
            4,
            "VISF native VISE: host ABI does not expose target_image; no hooks were placed",
        );
        return VISE_ERR_UNAVAILABLE;
    };
    let mut image = ViseTargetImageInfo {
        size: std::mem::size_of::<ViseTargetImageInfo>() as u32,
        coff_timestamp: 0,
        base_address: 0,
        image_size: 0,
        build: ViseStrView { data: std::ptr::null(), len: 0 },
    };
    let image_status = unsafe { target_image(host_ref.ctx, &mut image) };
    if image_status != VISE_OK {
        host_log(
            host,
            4,
            &format!(
                "VISF native VISE: target_image failed (status {image_status}); no target matched"
            ),
        );
        return VISE_ERR_UNAVAILABLE;
    }
    let result = run_initialization(|| initialize_from_target(&image));

    match result {
        Ok(report) => {
            if report.dormant {
                host_log(
                    host,
                    2,
                    &format!(
                        "VISF Native VISE {PLUGIN_VERSION}: loaded dormant; no hooks placed. \
                         Set intimacy.enabled = 1 in mods.ini and restart to activate. \
                         Diagnostics: logs\\visf.log"
                    ),
                );
            } else {
                host_log(
                    host,
                    2,
                    &format!(
                        "VISF Native VISE {PLUGIN_VERSION}: ready; gameplay hooks {}/{}, \
                         settings={}; diagnostics: logs\\visf.log",
                        report.placed_hooks,
                        report.total_hooks,
                        if report.settings_ready { "ready" } else { "unavailable" }
                    ),
                );
            }
            VISE_OK
        }
        Err(why) => {
            tracing::error!("VISF Native VISE initialization failed: {why}");
            host_log(host, 4, &format!("VISF Native VISE: initialization failed: {why}"));
            VISE_ERR_INTERNAL
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vise_plugin_shutdown(host: *const ViseHostApi) {
    host_log(
        host,
        2,
        "VISF Native VISE: shutdown observed; process-lifetime hooks remain mapped until exit",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_layouts_match_vise_0_9_10_c() {
        assert_eq!(std::mem::size_of::<ViseStrView>(), 16);
        assert_eq!(std::mem::size_of::<VisePluginInfo>(), 56);
        assert_eq!(std::mem::size_of::<ViseTargetImageInfo>(), 40);
        assert_eq!(std::mem::size_of::<ViseHostApi>(), 104);
        assert_eq!(std::mem::offset_of!(ViseHostApi, log), 16);
        assert_eq!(std::mem::offset_of!(ViseHostApi, target_image), 96);
    }

    #[test]
    fn host_compatibility_is_size_tagged_and_append_only() {
        let mut host = ViseHostApi {
            size: VISE_HOST_API_SIZE,
            abi_major: 1,
            abi_minor: 10,
            ctx: std::ptr::null_mut(),
            log: None,
            register_tick: std::ptr::null(),
            unregister_tick: std::ptr::null(),
            query_capability: std::ptr::null(),
            register_ui: std::ptr::null(),
            unregister_ui: std::ptr::null(),
            invoke_native: std::ptr::null(),
            invoke_interface: std::ptr::null(),
            resolve_native_name: std::ptr::null(),
            is_menu_open: std::ptr::null(),
            target_image: None,
        };
        assert!(host_compatible(&host));
        host.abi_minor = 9;
        assert!(!host_compatible(&host));
        host.abi_minor = 10;
        host.abi_major = 2;
        assert!(!host_compatible(&host));
        host.abi_major = 1;
        host.size = VISE_HOST_API_SIZE - 1;
        assert!(!host_compatible(&host));
    }

    #[test]
    fn target_validation_rejects_wrong_build_and_implausible_images() {
        let build = static_view("1.0.2.1");
        let mut image = ViseTargetImageInfo {
            size: std::mem::size_of::<ViseTargetImageInfo>() as u32,
            coff_timestamp: 1,
            base_address: 0x7ff6_0000_0000,
            image_size: 0x0b00_0000,
            build,
        };
        assert!(validate_target(&image).is_ok());
        image.build = static_view("1.0.1.0");
        assert!(validate_target(&image).unwrap_err().contains("unsupported game build"));
        image.build = build;
        image.base_address = 0;
        assert!(validate_target(&image).unwrap_err().contains("looks invalid"));
        image.base_address = 0x7ff6_0000_0000;
        image.size = 0;
        assert!(validate_target(&image).unwrap_err().contains("expected 40"));
    }

    #[test]
    fn initialization_results_propagate() {
        let first = run_initialization(|| Ok(StartupReport {
            total_hooks: 45,
            placed_hooks: 45,
            settings_ready: true,
            dormant: false,
        }));
        assert_eq!(first.unwrap().placed_hooks, 45);
        let second = run_initialization(|| Err("should not run twice".to_owned()));
        assert!(second.unwrap_err().contains("should not run twice"));
    }
}
