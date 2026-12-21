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
use tracing::info;

use crate::{
    GRESOURCE_FILE,
    config::{
        GETTEXT_PACKAGE,
        LOCALEDIR,
        PKGDATADIR,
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
    // gl renderer will glitch on fractional scaling
    // vulkan renderer has poor performance
    Some("gl")
}

pub fn init_i18n() {
    unsafe { setlocale(LocaleCategory::LcAll, String::new()) };
    bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8").expect("Failed to set textdomain codeset");
    bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR).expect("Invalid argument passed to bindtextdomain");
    textdomain(GETTEXT_PACKAGE).expect("Invalid string passed to textdomain");
}

pub fn register_gio_resources() {
    let path = std::path::Path::new(PKGDATADIR).join(GRESOURCE_FILE);
    let resources = gtk::gio::Resource::load(path).expect("Failed to load resources.");
    gtk::gio::resources_register(&resources);
}

pub fn prevent_suspend(window: &Window) {
    let app = window.application().expect("No application found");
    let cookie = app.inhibit(
        Some(window),
        gtk::ApplicationInhibitFlags::LOGOUT
            | gtk::ApplicationInhibitFlags::IDLE
            | gtk::ApplicationInhibitFlags::SUSPEND,
        Some("Playing media"),
    );
    window.imp().suspend_cookie.replace(Some(cookie));
}

pub fn allow_suspend(window: &Window) {
    let app = window.application().expect("No application found");
    if let Some(cookie) = window.imp().suspend_cookie.take() {
        app.uninhibit(cookie);
    }
}

pub fn hover_scale_transform(
    w: f32, h: f32, scale: f32, tilt_x_deg: f32, tilt_y_deg: f32, perspective_depth: f32,
) -> gsk::Transform {
    super::default_3d_hover_transform(w, h, scale, tilt_x_deg, tilt_y_deg, perspective_depth)
}
