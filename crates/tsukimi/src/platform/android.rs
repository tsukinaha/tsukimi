use std::ffi::{
    c_char,
    c_int,
};

use clap::Parser;
use gettextrs::{
    LocaleCategory,
    bind_textdomain_codeset,
    bindtextdomain,
    setlocale,
    textdomain,
};
use gtk::gsk;
use tracing::{
    info,
    warn,
};

use crate::{
    config::{
        GETTEXT_PACKAGE,
        LOCALEDIR,
    },
    ui::Window,
};

pub fn parse_args() -> crate::Args {
    // Android launches through the JVM/GDK glue rather than a CLI; tolerate any
    // unexpected argv instead of exiting the process.
    crate::Args::try_parse().unwrap_or_default()
}

pub fn init_env(xdg_cache_home: Option<&str>) {
    if let Some(xdg_cache_home) = xdg_cache_home {
        info!("Android: Setting XDG_CACHE_HOME to {xdg_cache_home}");
        unsafe { std::env::set_var("XDG_CACHE_HOME", xdg_cache_home) };
    }
}

pub fn default_gsk_renderer() -> Option<&'static str> {
    // Let GTK4's Android backend select its native GLES renderer.
    None
}

pub fn init_i18n() {
    unsafe { setlocale(LocaleCategory::LcAll, String::new()) };
    if let Err(err) = bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8") {
        warn!("Failed to set textdomain codeset on Android: {err}");
    }
    if let Err(err) = bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR) {
        warn!("Failed to bindtextdomain on Android: {err}");
    }
    if let Err(err) = textdomain(GETTEXT_PACKAGE) {
        warn!("Failed to set textdomain on Android: {err}");
    }
}

pub fn register_gio_resources() {
    gtk::gio::resources_register_include!("tsukimi.gresource")
        .expect("Failed to register embedded resources.");
}

pub fn prevent_suspend(_window: &Window) {}

pub fn allow_suspend(_window: &Window) {}

pub fn hover_scale_transform(
    w: f32, h: f32, scale: f32, tilt_x_deg: f32, tilt_y_deg: f32, perspective_depth: f32,
) -> gsk::Transform {
    super::default_3d_hover_transform(w, h, scale, tilt_x_deg, tilt_y_deg, perspective_depth)
}

/// C-ABI entry point invoked by the Android Pixiewood `main()` shim (`android/src/main.c`).
#[unsafe(no_mangle)]
pub extern "C" fn tsukimi_android_main(_argc: c_int, _argv: *mut *mut c_char) -> c_int {
    let code: u8 = crate::run().into();
    c_int::from(code)
}
