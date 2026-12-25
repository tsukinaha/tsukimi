use std::{
    ffi::c_void,
    ptr,
    sync::OnceLock,
};

use gtk::gdk::{
    Display,
    GLContext,
};
use libmpv2::render::RenderParam;

#[cfg(target_os = "linux")]
pub(crate) fn default_hwdec() -> &'static str {
    "auto-safe"
}

#[cfg(target_os = "windows")]
pub(crate) fn default_hwdec() -> &'static str {
    "auto-safe,auto-copy-safe"
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) fn default_hwdec() -> &'static str {
    "auto-copy-safe"
}

#[cfg(target_os = "linux")]
pub(crate) fn configure_vo(mpv: &libmpv2::MpvInitializer) -> libmpv2::Result<()> {
    mpv.set_option("vo", "gpu-next")?;

    if crate::gdk_hdr_enabled() {
        mpv.set_option("target-colorspace-hint", "no")?;
        mpv.set_option("target-prim", "bt.2020")?;
        mpv.set_option("target-trc", "pq")?;
    }

    Ok(())
}

#[cfg(target_os = "windows")]
pub(crate) fn configure_vo(mpv: &libmpv2::MpvInitializer) -> libmpv2::Result<()> {
    mpv.set_option("vo", "gpu-next")?;
    mpv.set_option("gpu-api", "d3d11")?;
    mpv.set_option("gpu-context", "d3d11")?;
    mpv.set_option("d3d11-output-mode", "composition")?;
    mpv.set_option("d3d11-composition-size", "1280x720")?;

    if crate::gdk_hdr_enabled() {
        mpv.set_option("d3d11-output-format", "rgb10_a2")?;
        mpv.set_option("d3d11-output-csp", "pq")?;
        mpv.set_option("target-colorspace-hint", "no")?;
        mpv.set_option("target-prim", "bt.2020")?;
        mpv.set_option("target-trc", "pq")?;
    }

    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) fn configure_vo(mpv: &libmpv2::MpvInitializer) -> libmpv2::Result<()> {
    mpv.set_option("vo", "libmpv")?;
    // Fire libmpv render update callbacks right at frame display time instead of
    // up to 50ms early so mpv_render_context_render() never sleeps on the GTK
    // main thread waiting for video PTS (which would cap overlays/danmaku to video FPS).
    mpv.set_option("video-timing-offset", 0.0)?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn prepare_load() {
    // mpv reads WAYLAND_DISPLAY every time a file is loaded.
    super::proxy::arm_mpv_proxy();
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn prepare_load() {}

#[cfg(target_os = "linux")]
pub(crate) fn append_gl_render_params(
    render_params: &mut Vec<RenderParam<GLContext>>, display: &Display,
) {
    use gtk::prelude::Cast;

    // MPV render params to enable hardware decoding on X11 displays.
    // https://github.com/mpv-player/mpv/blob/86e12929aa0bbc61946d3804982acf887786a7cb/include/mpv/render_gl.h#L91
    if let Ok(display_wrapper) = display.clone().downcast::<gdk_x11::X11Display>() {
        render_params.push(RenderParam::X11Display(
            unsafe { display_wrapper.xdisplay() } as *const c_void,
        ));
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn append_gl_render_params(
    _render_params: &mut Vec<RenderParam<GLContext>>, _display: &Display,
) {
}

pub(crate) fn epoxy_library() -> &'static libloading::Library {
    static EPOXY: OnceLock<libloading::Library> = OnceLock::new();

    EPOXY.get_or_init(|| {
        #[cfg(target_os = "macos")]
        let filename = "libepoxy.0.dylib";
        #[cfg(target_os = "android")]
        let filename = "libepoxy.so";
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
        let filename = "libepoxy.so.0";
        #[cfg(windows)]
        let filename = "libepoxy-0.dll";

        // SAFETY: the filename is a compile-time constant.
        let library = unsafe { libloading::Library::new(filename) };

        #[cfg(windows)]
        let library = library.or_else(|_| unsafe { libloading::Library::new("epoxy-0.dll") });

        library.expect("Failed to load libepoxy shared library")
    })
}

/// `epoxy_<name>` symbols are entries in libepoxy's dispatch table, not
/// functions, so they must be dereferenced once to obtain the actual
/// dispatcher for the currently bound GL context.
pub(crate) fn get_proc_address(name: &str) -> *const c_void {
    let library = epoxy_library();
    let symbol = format!("epoxy_{name}");
    unsafe {
        library
            .get::<*const c_void>(&symbol)
            .map(|sym| {
                let entry = sym.try_as_raw_ptr().unwrap() as *const *const c_void;
                *entry
            })
            .unwrap_or(ptr::null())
    }
}
