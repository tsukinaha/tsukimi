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

use gtk::gsk;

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

pub fn hover_scale_transform(
    w: f32, h: f32, scale: f32, tilt_x_deg: f32, tilt_y_deg: f32, perspective_depth: f32,
) -> gsk::Transform {
    imp::hover_scale_transform(w, h, scale, tilt_x_deg, tilt_y_deg, perspective_depth)
}

pub fn env_proxy() -> Option<String> {
    std::env::var("http_proxy")
        .or_else(|_| std::env::var("https_proxy"))
        .ok()
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn default_3d_hover_transform(
    w: f32, h: f32, scale: f32, tilt_x_deg: f32, tilt_y_deg: f32, perspective_depth: f32,
) -> gsk::Transform {
    use gtk::graphene;

    gsk::Transform::new()
        .translate_3d(&graphene::Point3D::new(w / 2.0, h / 2.0, 0.0))
        .perspective(perspective_depth)
        .rotate_3d(tilt_y_deg, &graphene::Vec3::y_axis())
        .rotate_3d(tilt_x_deg, &graphene::Vec3::x_axis())
        .scale(scale, scale)
        .translate_3d(&graphene::Point3D::new(-w / 2.0, -h / 2.0, 0.0))
}
