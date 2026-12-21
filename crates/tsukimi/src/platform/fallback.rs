use clap::Parser;
use gettextrs::{
    LocaleCategory,
    bind_textdomain_codeset,
    bindtextdomain,
    setlocale,
    textdomain,
};
use gtk::{
    gsk,
    prelude::*,
    subclass::prelude::*,
};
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
    crate::Args::parse()
}

pub fn init_env(xdg_cache_home: Option<&str>) {
    if let Some(xdg_cache_home) = xdg_cache_home {
        info!("Setting XDG_CACHE_HOME to {xdg_cache_home}");
        unsafe { std::env::set_var("XDG_CACHE_HOME", xdg_cache_home) };
    }
}

pub fn default_gsk_renderer() -> Option<&'static str> {
    Some("gl")
}

pub fn init_i18n() {
    unsafe { setlocale(LocaleCategory::LcAll, String::new()) };
    if let Err(err) = bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8") {
        warn!("Failed to set textdomain codeset: {err}");
    }
    if let Err(err) = bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR) {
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

pub fn prevent_suspend(window: &Window) {
    let Some(app) = window.application() else {
        return;
    };
    let cookie = app.inhibit(
        Some(window),
        gtk::ApplicationInhibitFlags::LOGOUT
            | gtk::ApplicationInhibitFlags::IDLE
            | gtk::ApplicationInhibitFlags::SUSPEND,
        Some("Playing media"),
    );
    if cookie != 0 {
        window.imp().suspend_cookie.replace(Some(cookie));
    }
}

pub fn allow_suspend(window: &Window) {
    let Some(app) = window.application() else {
        return;
    };
    if let Some(cookie) = window.imp().suspend_cookie.take() {
        app.uninhibit(cookie);
    }
}

pub fn hover_scale_transform(
    w: f32, h: f32, scale: f32, tilt_x_deg: f32, tilt_y_deg: f32, perspective_depth: f32,
) -> gsk::Transform {
    super::default_3d_hover_transform(w, h, scale, tilt_x_deg, tilt_y_deg, perspective_depth)
}
