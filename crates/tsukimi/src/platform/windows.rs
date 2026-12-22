use std::sync::OnceLock;

use clap::Parser;
use gettextrs::{
    LocaleCategory,
    bind_textdomain_codeset,
    bindtextdomain,
    setlocale,
    textdomain,
};
use gtk::{
    graphene,
    gsk,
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

pub fn parse_args() -> crate::Args {
    crate::Args::parse()
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
}

fn enable_high_res_timer() {
    // Windows defaults to a 15.625ms (64Hz) timer tick, which caps GLib's
    // Win32 poll / GdkFrameClockIdle timeouts far below 120-240Hz displays.
    let res = unsafe { timeBeginPeriod(1) };
    if res != 0 {
        warn!("Windows: timeBeginPeriod(1) failed with code {res}");
    }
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
    // `GDK_DEBUG=dcomp`, while both the GL and Vulkan Win32 backends require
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
    Some("gl")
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

pub fn hover_scale_transform(
    w: f32, h: f32, scale: f32, _tilt_x_deg: f32, _tilt_y_deg: f32, _perspective_depth: f32,
) -> gsk::Transform {
    // Windows GSK has issues with 3-D perspective transform nodes; fall back to 2-D scale.
    gsk::Transform::new()
        .translate(&graphene::Point::new(w / 2.0, h / 2.0))
        .scale(scale, scale)
        .translate(&graphene::Point::new(-w / 2.0, -h / 2.0))
}
