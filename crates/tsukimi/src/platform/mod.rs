#[cfg(target_os = "android")]
mod android;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "android")]
use android as imp;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
use fallback as imp;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "windows")]
use windows as imp;

use crate::ui::Window;

pub fn parse_args() -> crate::Args {
    imp::parse_args()
}

pub fn init_env(xdg_cache_home: Option<&str>) {
    imp::init_env(xdg_cache_home);
}

pub fn default_gsk_renderer() -> Option<&'static str> {
    imp::default_gsk_renderer()
}

pub fn init_i18n() {
    imp::init_i18n();
}

pub fn register_gio_resources() {
    imp::register_gio_resources();
}

pub fn prevent_suspend(window: &Window) {
    imp::prevent_suspend(window);
}

pub fn allow_suspend(window: &Window) {
    imp::allow_suspend(window);
}

pub fn env_proxy() -> Option<String> {
    std::env::var("http_proxy")
        .or_else(|_| std::env::var("https_proxy"))
        .ok()
}

#[cfg(target_os = "android")]
pub fn configure_reqwest_builder(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    android::configure_reqwest_builder(builder)
}

#[cfg(not(target_os = "android"))]
pub fn configure_reqwest_builder(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder
}

#[cfg(target_os = "android")]
pub fn android_log_writer() -> android::AndroidLogMakeWriter {
    android::log_writer()
}

#[cfg(target_os = "windows")]
pub fn bundled_ui_font_family() -> Option<&'static str> {
    windows::bundled_ui_font_family()
}

pub fn log_panic(msg: &str) {
    #[cfg(target_os = "android")]
    android::log_panic(msg);
    #[cfg(not(target_os = "android"))]
    eprintln!("{msg}");
}
