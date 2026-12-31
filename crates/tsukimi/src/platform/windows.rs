use std::sync::OnceLock;

use clap::Parser;
use gettextrs::{
    LocaleCategory,
    bind_textdomain_codeset,
    bindtextdomain,
    setlocale,
    textdomain,
};
use tracing::{
    info,
    warn,
};
use windows::Win32::System::Power::{
    ES_CONTINUOUS,
    ES_DISPLAY_REQUIRED,
    ES_SYSTEM_REQUIRED,
    EXECUTION_STATE,
    SetThreadExecutionState,
};

use crate::{
    config::{
        GETTEXT_PACKAGE,
        LOCALEDIR,
    },
    ui::Window,
};

const WINDOWS_LOCALEDIR: &str = "share\\locale";
const BUNDLED_UI_FONT_FILE: &str = "LXGWWenKaiScreen.ttf";
const BUNDLED_MONO_FONT_FILE: &str = "LXGWWenKaiMonoScreen.ttf";
const BUNDLED_UI_FONT_FAMILY: &str = "LXGW WenKai Screen";

pub fn parse_args() -> crate::Args {
    crate::Args::parse()
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn AddFontResourceExW(name: *const u16, fl: u32, res: *const std::ffi::c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetModuleHandleA(lpModuleName: *const u8) -> *mut std::ffi::c_void;
    fn GetProcAddress(
        hModule: *mut std::ffi::c_void, lpProcName: *const u8,
    ) -> *const std::ffi::c_void;
}

#[repr(C)]
struct ProcessPowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

fn enable_high_res_timer() {
    // Windows defaults to a 15.625ms (64Hz) timer tick, which caps GLib's
    // Win32 poll / GdkFrameClockIdle timeouts far below 120-240Hz displays.
    let res = unsafe { timeBeginPeriod(1) };
    if res != 0 {
        warn!("Windows: timeBeginPeriod(1) failed with code {res}");
    }

    // Request 0.5ms kernel timer resolution (5000 x 100ns) via ntdll so 240Hz
    // (4.17ms) frame-clock sleeps do not overshoot into 120Hz or lower.
    unsafe {
        let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
        if !ntdll.is_null() {
            let proc = GetProcAddress(ntdll, b"NtSetTimerResolution\0".as_ptr());
            if !proc.is_null() {
                type NtSetTimerResolutionFn = unsafe extern "system" fn(u32, u8, *mut u32) -> i32;
                let func: NtSetTimerResolutionFn = std::mem::transmute(proc);
                let mut current_res: u32 = 0;
                let status = func(5000, 1, &mut current_res);
                if status == 0 {
                    info!(
                        "Windows: NtSetTimerResolution active ({:.2} ms)",
                        current_res as f64 / 10_000.0
                    );
                }
            }
        }

        // Windows 11 22H2+ may ignore high-res timer requests under power
        // throttling unless PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION (0x4)
        // is explicitly cleared via SetProcessInformation.
        let kernel32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if !kernel32.is_null() {
            let proc = GetProcAddress(kernel32, b"SetProcessInformation\0".as_ptr());
            if !proc.is_null() {
                type SetProcessInformationFn = unsafe extern "system" fn(
                    *mut std::ffi::c_void,
                    u32,
                    *const std::ffi::c_void,
                    u32,
                ) -> i32;
                let func: SetProcessInformationFn = std::mem::transmute(proc);
                const PROCESS_POWER_THROTTLING: u32 = 4;
                const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
                const PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION: u32 = 0x4;
                let state = ProcessPowerThrottlingState {
                    version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    control_mask: PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
                    state_mask: 0,
                };
                let _ = func(
                    GetCurrentProcess(),
                    PROCESS_POWER_THROTTLING,
                    (&raw const state).cast(),
                    std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
                );
            }
        }
    }
}

fn app_root_dir() -> Option<std::path::PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.ancestors().nth(2).map(std::path::Path::to_path_buf))
}

fn bundled_fonts_dir() -> Option<std::path::PathBuf> {
    app_root_dir().map(|root| root.join("share").join("fonts"))
}

pub fn bundled_ui_font_family() -> Option<&'static str> {
    let fonts_dir = bundled_fonts_dir()?;
    fonts_dir
        .join(BUNDLED_UI_FONT_FILE)
        .is_file()
        .then_some(BUNDLED_UI_FONT_FAMILY)
}

fn register_bundled_fonts() {
    use std::os::windows::ffi::OsStrExt;

    const FR_PRIVATE: u32 = 0x10;
    let Some(fonts_dir) = bundled_fonts_dir() else {
        return;
    };

    for file_name in [BUNDLED_UI_FONT_FILE, BUNDLED_MONO_FONT_FILE] {
        let path = fonts_dir.join(file_name);
        if !path.is_file() {
            continue;
        }
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let added = unsafe { AddFontResourceExW(wide.as_ptr(), FR_PRIVATE, std::ptr::null()) };
        if added > 0 {
            info!("Windows: Registered bundled font {}", path.display());
        } else {
            warn!(
                "Windows: Failed to register bundled font {}",
                path.display()
            );
        }
    }
}

fn enable_fontconfig_if_bundled() {
    // MSYS2's default Pango backend on Windows (`win32` / GDI+DirectWrite) is
    // dramatically slower than FreeType+Fontconfig (`fc`) when rasterizing glyphs
    // into Cairo image surfaces for GTK4's GPU glyph atlas. Use `fc` by default
    // whenever our portable `etc/fonts/fonts.conf` is bundled (still overridable
    // via `PANGOCAIRO_BACKEND=win32`).
    if std::env::var_os("PANGOCAIRO_BACKEND").is_some() {
        return;
    }

    let Some(fonts_dir) = app_root_dir().map(|root| root.join("etc").join("fonts")) else {
        return;
    };
    if !fonts_dir.join("fonts.conf").is_file() {
        return;
    }

    if std::env::var_os("FONTCONFIG_PATH").is_none() {
        unsafe { std::env::set_var("FONTCONFIG_PATH", &fonts_dir) };
    }
    info!(
        "Windows: Enabling FreeType/Fontconfig Pango backend via PANGOCAIRO_BACKEND=fc (FONTCONFIG_PATH={})",
        fonts_dir.display()
    );
    unsafe { std::env::set_var("PANGOCAIRO_BACKEND", "fc") };
}

fn env_has_flag(var: &str, flag: &str) -> bool {
    std::env::var(var).is_ok_and(|value| {
        value
            .split(|c: char| c == ':' || c == ',' || c.is_whitespace())
            .any(|token| token.eq_ignore_ascii_case(flag))
    })
}

fn enable_dcomp_if_needed() {
    // GTK 4.24+ (GNOME/gtk!9593) made Win32 DirectComposition opt-in via
    // `GDK_DEBUG=dcomp`, while the D3D12, GL, and Vulkan Win32 backends require
    // DirectComposition and silently fall back to CPU Cairo rendering without it.
    let using_cairo =
        std::env::var("GSK_RENDERER").is_ok_and(|renderer| renderer.eq_ignore_ascii_case("cairo"));
    if using_cairo || env_has_flag("GDK_DISABLE", "dcomp") || env_has_flag("GDK_DEBUG", "dcomp") {
        return;
    }

    let next = match std::env::var("GDK_DEBUG") {
        Ok(existing) if !existing.trim().is_empty() => format!("{existing},dcomp"),
        _ => "dcomp".to_owned(),
    };
    info!("Windows: Enabling DirectComposition via GDK_DEBUG={next}");
    unsafe { std::env::set_var("GDK_DEBUG", next) };
}

pub fn init_env(xdg_cache_home: Option<&str>) {
    enable_high_res_timer();
    enable_dcomp_if_needed();
    register_bundled_fonts();
    enable_fontconfig_if_bundled();

    if let Some(xdg_cache_home) = xdg_cache_home {
        info!("Windows: Setting XDG_CACHE_HOME to {xdg_cache_home}");
        unsafe { std::env::set_var("XDG_CACHE_HOME", xdg_cache_home) };
        return;
    }

    if std::env::var_os("XDG_CACHE_HOME").is_none()
        && let Some(local_app_data) = std::env::var_os("LOCALAPPDATA")
    {
        info!("Windows: Falling back to default XDG_CACHE_HOME: %LOCALAPPDATA%");
        unsafe { std::env::set_var("XDG_CACHE_HOME", local_app_data) };
    }
}

pub fn default_gsk_renderer() -> Option<&'static str> {
    Some("d3d12")
}

fn locale_dir() -> &'static str {
    static LOCALE_DIR: OnceLock<String> = OnceLock::new();
    LOCALE_DIR.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| {
                exe.ancestors()
                    .nth(2)
                    .map(|root| root.join(WINDOWS_LOCALEDIR))
            })
            .and_then(|path| path.to_str().map(str::to_owned))
            .unwrap_or_else(|| LOCALEDIR.to_owned())
    })
}

pub fn init_i18n() {
    unsafe { setlocale(LocaleCategory::LcAll, String::new()) };
    if let Err(err) = bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8") {
        warn!("Failed to set textdomain codeset: {err}");
    }
    if let Err(err) = bindtextdomain(GETTEXT_PACKAGE, locale_dir()) {
        warn!("Failed to bindtextdomain: {err}");
    }
    if let Err(err) = textdomain(GETTEXT_PACKAGE) {
        warn!("Failed to set textdomain: {err}");
    }
}

pub fn register_gio_resources() {
    gtk::gio::resources_register_include!("tsukimi.gresource")
        .expect("Failed to register embedded resources.");
}

pub fn prevent_suspend(_window: &Window) {
    let state = unsafe {
        SetThreadExecutionState(ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED | ES_CONTINUOUS)
    };
    if state == EXECUTION_STATE(0) {
        warn!("Failed to inhibit system suspend via SetThreadExecutionState");
    } else {
        info!("System suspend inhibited");
    }
}

pub fn allow_suspend(_window: &Window) {
    let state = unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    if state == EXECUTION_STATE(0) {
        warn!("Failed to clear suspend inhibition via SetThreadExecutionState");
    } else {
        info!("System suspend uninhibited");
    }
}
