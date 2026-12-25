use std::{
    cell::{
        Cell,
        RefCell,
    },
    ffi::c_void,
    ptr::{
        self,
        NonNull,
    },
    sync::OnceLock,
};

use flume::{
    Receiver,
    Sender,
    unbounded,
};
use glib::Object;
use gtk::{
    gdk,
    glib::{
        self,
        object::ObjectType,
    },
    graphene,
    gsk,
    prelude::*,
    subclass::prelude::*,
};
use once_cell::sync::Lazy;

use crate::{
    PlayParams,
    video::{
        MpvValue,
        backend::{
            TrackKind,
            TrackSelection,
        },
        mpv::contexted::ContextedMPV,
    },
};

const DCOMP_HOLE_NODE_MESSAGE: &str = "gdk-win32-dcomp-hole";

type SetDcompUnderlayFn = unsafe extern "C" fn(
    surface: *mut c_void,
    dcomp_content: *mut c_void,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(lp_module_name: *const u8) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
}

fn set_dcomp_underlay_fn() -> Option<SetDcompUnderlayFn> {
    static FN: OnceLock<Option<SetDcompUnderlayFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let module = GetModuleHandleA(b"libgtk-4-1.dll\0".as_ptr());
        if module.is_null() {
            tracing::warn!(
                target: "mutsumi::mpv",
                "libgtk-4-1.dll module handle not found for Win32 DirectComposition underlay"
            );
            return None;
        }
        let proc = GetProcAddress(module, b"gdk_win32_surface_set_dcomp_underlay\0".as_ptr());
        if proc.is_null() {
            tracing::warn!(
                target: "mutsumi::mpv",
                "gdk_win32_surface_set_dcomp_underlay is not exported by libgtk-4-1.dll"
            );
            return None;
        }
        Some(std::mem::transmute::<*const c_void, SetDcompUnderlayFn>(
            proc,
        ))
    })
}

/// Owned, COM-refcounted handle to an `IDXGISwapChain` obtained from mpv's
/// `display-swapchain` property in `--d3d11-output-mode=composition`.
pub(crate) struct ComSwapChain(NonNull<c_void>);

// SAFETY: DXGI swapchain COM interfaces are free-threaded and safe to transfer
// across threads while holding a COM reference count.
unsafe impl Send for ComSwapChain {}

impl ComSwapChain {
    /// Increments the COM reference count of a borrowed `IUnknown` /
    /// `IDXGISwapChain` pointer immediately so it remains valid across threads.
    ///
    /// # Safety
    /// `ptr` must be null or point to a valid COM interface whose vtable begins
    /// with `IUnknown` (`QueryInterface`, `AddRef`, `Release`).
    pub(crate) unsafe fn from_borrowed(ptr: *mut c_void) -> Option<Self> {
        let nn = NonNull::new(ptr)?;
        unsafe {
            let vtbl = *(nn.as_ptr() as *const *const *const c_void);
            let add_ref = std::mem::transmute::<
                *const c_void,
                unsafe extern "system" fn(*mut c_void) -> u32,
            >(*vtbl.add(1));
            add_ref(nn.as_ptr());
        }
        Some(Self(nn))
    }

    pub(crate) fn as_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }
}

impl Drop for ComSwapChain {
    fn drop(&mut self) {
        unsafe {
            let vtbl = *(self.0.as_ptr() as *const *const *const c_void);
            let release = std::mem::transmute::<
                *const c_void,
                unsafe extern "system" fn(*mut c_void) -> u32,
            >(*vtbl.add(2));
            release(self.0.as_ptr());
        }
    }
}

pub(crate) enum Win32SwapChainUpdate {
    Attached(ComSwapChain),
    Detached,
}

pub(crate) struct Win32SwapChainChannel {
    pub tx: Sender<Win32SwapChainUpdate>,
    pub rx: Receiver<Win32SwapChainUpdate>,
}

pub(crate) static WIN32_SWAPCHAIN_CHANNEL: Lazy<Win32SwapChainChannel> = Lazy::new(|| {
    let (tx, rx) = unbounded();
    Win32SwapChainChannel { tx, rx }
});

mod imp {
    use glib::subclass::Signal;

    use super::*;

    #[derive(Default)]
    pub struct MPVWin32Area {
        pub mpv: ContextedMPV,
        pub(super) swapchain: RefCell<Option<ComSwapChain>>,
        attached_surface: glib::WeakRef<gdk::Surface>,
        underlay_attached: Cell<bool>,
        pub(super) cleared: Cell<bool>,
        last_dcomp_state: Cell<(usize, i32, i32, i32, i32)>,
        last_mpv_size: Cell<(i32, i32)>,
        loop_started: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MPVWin32Area {
        const NAME: &'static str = "MPVWin32Area";
        type Type = super::MPVWin32Area;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MPVWin32Area {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);
            self.ensure_swapchain_loop();
        }

        fn dispose(&self) {
            self.detach_underlay();
            self.swapchain.replace(None);
            self.mpv.shutdown();
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("mutsumi-error")
                        .param_types([glib::Type::I32])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for MPVWin32Area {
        fn realize(&self) {
            self.parent_realize();
            self.ensure_swapchain_loop();
        }

        fn map(&self) {
            self.parent_map();
            self.sync_underlay();
            self.obj().queue_draw();
        }

        fn unmap(&self) {
            self.detach_underlay();
            self.parent_unmap();
        }

        fn unrealize(&self) {
            self.detach_underlay();
            self.parent_unrealize();
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.sync_underlay();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.sync_underlay();

            let obj = self.obj();
            let width = obj.width() as f32;
            let height = obj.height() as f32;
            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let rect = graphene::Rect::new(0.0, 0.0, width, height);
            if self.underlay_attached.get() && !self.cleared.get() {
                // Punch a transparent hole through GTK's premultiplied D3D12
                // swapchain backbuffer so DirectComposition composites mpv's
                // D3D11 gpu-next swapchain strictly underneath GTK overlays.
                let child = gsk::ColorNode::new(&gdk::RGBA::TRANSPARENT, &rect);
                let hole =
                    gsk::DebugNode::new(&child, glib::GString::from(DCOMP_HOLE_NODE_MESSAGE));
                snapshot.append_node(&hole);
            } else {
                snapshot.append_color(&gdk::RGBA::BLACK, &rect);
            }
        }
    }

    impl MPVWin32Area {
        fn ensure_swapchain_loop(&self) {
            if self.loop_started.replace(true) {
                return;
            }

            glib::spawn_future_local(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    while let Ok(update) = WIN32_SWAPCHAIN_CHANNEL.rx.recv_async().await {
                        match update {
                            Win32SwapChainUpdate::Attached(swapchain) => {
                                let changed =
                                    imp.swapchain.borrow().as_ref().map(ComSwapChain::as_ptr)
                                        != Some(swapchain.as_ptr());
                                if changed {
                                    tracing::info!(
                                        target: "mutsumi::mpv",
                                        swapchain = ?swapchain.as_ptr(),
                                        "Windows DComp: attaching mpv gpu-next swapchain underlay"
                                    );
                                }
                                imp.swapchain.replace(Some(swapchain));
                                imp.cleared.set(false);
                                imp.obj().queue_draw();
                            }
                            Win32SwapChainUpdate::Detached => {
                                tracing::debug!(
                                    target: "mutsumi::mpv",
                                    "Windows DComp: detaching mpv swapchain underlay"
                                );
                                imp.detach_underlay();
                                imp.swapchain.replace(None);
                                imp.obj().queue_draw();
                            }
                        }
                    }
                }
            ));
        }

        pub(super) fn sync_underlay(&self) {
            let obj = self.obj();
            if !obj.is_mapped() || !obj.is_visible() {
                self.detach_underlay();
                return;
            }

            let Some(native) = obj.native() else {
                self.detach_underlay();
                return;
            };
            let Some(surface) = native.surface() else {
                self.detach_underlay();
                return;
            };
            let Some(bounds) = obj.compute_bounds(&native) else {
                self.detach_underlay();
                return;
            };

            let (sx, sy) = native.surface_transform();
            let scale = surface.scale();
            let phys_x = ((sx + bounds.x() as f64) * scale).round() as i32;
            let phys_y = ((sy + bounds.y() as f64) * scale).round() as i32;
            let phys_w = (bounds.width() as f64 * scale).round() as i32;
            let phys_h = (bounds.height() as f64 * scale).round() as i32;

            if phys_w <= 0 || phys_h <= 0 {
                self.detach_underlay();
                return;
            }

            // Keep mpv's composition swapchain size in sync with physical device
            // pixels even before the first video starts loading.
            if self.last_mpv_size.get() != (phys_w, phys_h) {
                self.last_mpv_size.set((phys_w, phys_h));
                self.mpv
                    .mpv
                    .set_property("d3d11-composition-size", format!("{phys_w}x{phys_h}"));
            }

            if self.cleared.get() {
                self.detach_underlay();
                return;
            }

            let sc_ptr = {
                let borrow = self.swapchain.borrow();
                let Some(sc) = borrow.as_ref() else {
                    self.detach_underlay();
                    return;
                };
                sc.as_ptr()
            };

            let Some(set_underlay) = set_dcomp_underlay_fn() else {
                return;
            };

            // If the widget moved to a different toplevel surface, clear the old one.
            if let Some(prev_surface) = self.attached_surface.upgrade()
                && prev_surface != surface
            {
                unsafe {
                    set_underlay(
                        prev_surface.as_ptr() as *mut c_void,
                        ptr::null_mut(),
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                    );
                }
                self.underlay_attached.set(false);
                self.last_dcomp_state.set((0, 0, 0, 0, 0));
            }

            let next_state = (sc_ptr as usize, phys_x, phys_y, phys_w, phys_h);
            if self.underlay_attached.get() && self.last_dcomp_state.get() == next_state {
                return;
            }

            let ok = unsafe {
                set_underlay(
                    surface.as_ptr() as *mut c_void,
                    sc_ptr,
                    phys_x as f32,
                    phys_y as f32,
                    phys_w as f32,
                    phys_h as f32,
                ) != 0
            };

            if ok {
                let first_attach = !self.underlay_attached.get();
                self.attached_surface.set(Some(&surface));
                self.underlay_attached.set(true);
                self.last_dcomp_state.set(next_state);
                if first_attach {
                    tracing::info!(
                        target: "mutsumi::mpv",
                        phys_x,
                        phys_y,
                        phys_w,
                        phys_h,
                        "Windows DComp: underlay active"
                    );
                }
            } else {
                tracing::warn!(
                    target: "mutsumi::mpv",
                    phys_x,
                    phys_y,
                    phys_w,
                    phys_h,
                    "Windows DComp: gdk_win32_surface_set_dcomp_underlay returned FALSE"
                );
                self.underlay_attached.set(false);
                self.last_dcomp_state.set((0, 0, 0, 0, 0));
            }
        }

        pub(super) fn detach_underlay(&self) {
            let was_attached = self.underlay_attached.replace(false);
            if let Some(surface) = self.attached_surface.upgrade()
                && was_attached
                && let Some(set_underlay) = set_dcomp_underlay_fn()
            {
                unsafe {
                    set_underlay(
                        surface.as_ptr() as *mut c_void,
                        ptr::null_mut(),
                        0.0,
                        0.0,
                        0.0,
                        0.0,
                    );
                }
            }
            self.attached_surface.set(None);
            self.last_dcomp_state.set((0, 0, 0, 0, 0));
        }
    }
}

glib::wrapper! {
    pub struct MPVWin32Area(ObjectSubclass<imp::MPVWin32Area>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MPVWin32Area {
    fn default() -> Self {
        Self::new()
    }
}

impl MPVWin32Area {
    pub fn new() -> Self {
        Object::builder().build()
    }

    pub fn mpv(&self) -> &ContextedMPV {
        &self.imp().mpv
    }

    pub fn play(&self, source: &PlayParams) {
        let url = source.url().into_owned();
        let start_time = source.start_time;

        self.imp().detach_underlay();
        self.imp().swapchain.replace(None);
        self.imp().cleared.set(false);
        self.queue_draw();

        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                let mpv = obj.mpv();

                tracing::info!(target: "mutsumi::mpv", source = url, "loading media");
                mpv.load_video(&url);

                if let Some(start_time) = start_time {
                    mpv.set_start_time(start_time);
                }

                mpv.pause(false);
            }
        ));
    }

    pub fn push_an_empty_texture(&self) {
        self.imp().cleared.set(true);
        self.imp().detach_underlay();
        self.queue_draw();
    }

    pub fn set_loop_playlist(&self, loop_: &str) {
        self.mpv().set_loop_playlist(loop_);
    }

    pub fn set_loop_file(&self, loop_: &str) {
        self.mpv().set_loop_file(loop_);
    }

    pub fn playlist_shuffle(&self) {
        self.mpv().playlist_shuffle();
    }

    pub fn playlist_unshuffle(&self) {
        self.mpv().playlist_unshuffle();
    }

    pub fn set_playlist(&self, urls: &[String]) {
        self.imp().detach_underlay();
        self.imp().swapchain.replace(None);
        self.imp().cleared.set(false);
        self.queue_draw();
        self.mpv().set_playlist(urls);
    }

    pub fn set_playlist_pos(&self, pos: i64) {
        self.mpv().set_playlist_pos(pos);
    }

    pub fn playlist_add(&self, url: &str, index: i64) {
        self.mpv().playlist_add(url, index);
    }

    pub fn playlist_remove(&self, index: i64) {
        self.mpv().playlist_remove(index);
    }

    pub fn playlist_move(&self, from: i64, to: i64) {
        self.mpv().playlist_move(from, to);
    }

    pub fn press_key(&self, key: u32, state: gtk::gdk::ModifierType) {
        self.mpv().press_key(key, state)
    }

    pub fn release_key(&self, key: u32, state: gtk::gdk::ModifierType) {
        self.mpv().release_key(key, state)
    }

    pub fn volume_scroll(&self, value: f64) {
        self.mpv().volume_scroll(value)
    }

    pub fn set_slang(&self, value: String) {
        self.mpv().set_slang(value)
    }

    pub fn shutdown(&self) {
        self.imp().detach_underlay();
        self.imp().swapchain.replace(None);
        self.mpv().shutdown();
    }

    pub fn stop(&self) {
        self.imp().cleared.set(true);
        self.imp().detach_underlay();
        self.mpv().stop();
        self.queue_draw();
    }

    pub fn load_video(&self, url: &str) {
        self.imp().detach_underlay();
        self.imp().swapchain.replace(None);
        self.imp().cleared.set(false);
        self.queue_draw();
        self.mpv().load_video(url);
    }

    pub fn pause(&self, pause: bool) {
        self.mpv().pause(pause);
    }

    pub fn command_pause(&self) {
        self.mpv().command_pause();
    }

    pub fn set_percent_position(&self, value: f64) {
        self.mpv().set_percent_position(value);
    }

    pub fn set_start_time(&self, second: u64) {
        self.mpv().set_start_time(second);
    }

    pub fn set_start(&self, second: f64) {
        self.mpv().set_start(second);
    }

    pub fn set_aid(&self, value: TrackSelection) {
        self.mpv().set_aid(value);
    }

    pub fn set_sid(&self, value: TrackSelection) {
        self.mpv().set_sid(value);
    }

    pub fn disable_aid(&self) {
        self.mpv().set_aid(TrackSelection::None);
    }

    pub fn disable_sid(&self) {
        self.mpv().set_sid(TrackSelection::None);
    }

    pub fn set_brightness(&self, value: f64) {
        self.mpv().mpv.set_property("brightness", value);
    }

    pub fn set_contrast(&self, value: f64) {
        self.mpv().mpv.set_property("contrast", value);
    }

    pub fn set_gamma(&self, value: f64) {
        self.mpv().mpv.set_property("gamma", value);
    }

    pub fn set_hue(&self, value: f64) {
        self.mpv().mpv.set_property("hue", value);
    }

    pub fn set_saturation(&self, value: f64) {
        self.mpv().mpv.set_property("saturation", value);
    }

    pub fn set_sub_pos(&self, value: f64) {
        self.mpv().mpv.set_property("sub-pos", value);
    }

    pub fn set_sub_font_size(&self, value: f64) {
        self.mpv().mpv.set_property("sub-font-size", value);
    }

    pub fn set_sub_scale(&self, value: f64) {
        self.mpv().mpv.set_property("sub-scale", value);
    }

    pub fn set_sub_speed(&self, value: f64) {
        self.mpv().mpv.set_property("sub-speed", value);
    }

    pub fn set_sub_delay(&self, value: f64) {
        self.mpv().mpv.set_property("sub-delay", value);
    }

    pub fn set_sub_justify(&self, value: &str) {
        self.mpv().mpv.set_property("sub-justify", value.to_owned());
    }

    pub fn set_sub_bold(&self, value: bool) {
        self.mpv().mpv.set_property("sub-bold", value);
    }

    pub fn set_sub_italic(&self, value: bool) {
        self.mpv().mpv.set_property("sub-italic", value);
    }

    pub fn set_sub_font(&self, value: &str) {
        self.mpv().mpv.set_property("sub-font", value.to_owned());
    }

    pub fn set_sub_color(&self, value: &str) {
        self.mpv().mpv.set_property("sub-color", value.to_owned());
    }

    pub fn set_sub_border_color(&self, value: &str) {
        self.mpv()
            .mpv
            .set_property("sub-border-color", value.to_owned());
    }

    pub fn set_sub_back_color(&self, value: &str) {
        self.mpv()
            .mpv
            .set_property("sub-back-color", value.to_owned());
    }

    pub fn set_sub_border_style(&self, value: &str) {
        self.mpv()
            .mpv
            .set_property("sub-border-style", value.to_owned());
    }

    pub fn set_sub_border_size(&self, value: f64) {
        self.mpv().mpv.set_property("sub-border-size", value);
    }

    pub fn set_sub_shadow_offset(&self, value: f64) {
        self.mpv().mpv.set_property("sub-shadow-offset", value);
    }

    pub fn set_audio_delay(&self, value: f64) {
        self.mpv().mpv.set_property("audio-delay", value);
    }

    pub fn set_audio_channels(&self, value: &str) {
        self.mpv()
            .mpv
            .set_property("audio-channels", value.to_owned());
    }

    pub fn set_audio_pan(&self, value: &str) {
        self.mpv().mpv.set_property("af", value.to_owned());
    }

    pub fn clear_audio_pan(&self) {
        self.mpv().mpv.set_property("af", String::new());
    }

    pub fn set_scale(&self, value: &str) {
        self.mpv().mpv.set_property("scale", value.to_owned());
    }

    pub fn set_deband(&self, value: bool) {
        self.mpv().mpv.set_property("deband", value);
    }

    pub fn set_deband_iterations(&self, value: i64) {
        self.mpv().mpv.set_property("deband-iterations", value);
    }

    pub fn set_deband_threshold(&self, value: i64) {
        self.mpv().mpv.set_property("deband-threshold", value);
    }

    pub fn set_deband_range(&self, value: i64) {
        self.mpv().mpv.set_property("deband-range", value);
    }

    pub fn set_deband_grain(&self, value: i64) {
        self.mpv().mpv.set_property("deband-grain", value);
    }

    pub fn set_deinterlace(&self, value: bool) {
        self.mpv().mpv.set_property("deinterlace", value);
    }

    pub fn set_hwdec(&self, value: &str) {
        self.mpv().mpv.set_property("hwdec", value.to_owned());
    }

    pub fn set_panscan(&self, value: f64) {
        self.mpv().mpv.set_property("panscan", value);
    }

    pub fn set_stretch_image_subs_to_screen(&self, value: bool) {
        self.mpv()
            .mpv
            .set_property("stretch-image-subs-to-screen", value);
    }

    pub fn set_demuxer_max_bytes(&self, value: &str) {
        self.mpv()
            .mpv
            .set_property("demuxer-max-bytes", value.to_owned());
    }

    pub fn set_cache_secs(&self, value: f64) {
        self.mpv().mpv.set_property("cache-secs", value);
    }

    pub fn set_property<V>(&self, property: &str, value: V)
    where
        V: Into<MpvValue>,
    {
        self.mpv().mpv.set_property(property, value);
    }

    pub fn display_stats_toggle(&self) {
        self.mpv().display_stats_toggle();
    }

    pub fn add_sub(&self, url: &str) {
        self.mpv().add_sub(url);
    }

    pub fn set_position(&self, position: f64) {
        self.mpv().set_position(position);
    }

    pub fn set_volume(&self, volume: f64) {
        self.mpv().set_volume(volume);
    }

    pub fn seek_forward(&self, seconds: i64) {
        self.mpv().seek_forward(seconds);
    }

    pub fn seek_backward(&self, seconds: i64) {
        self.mpv().seek_backward(seconds);
    }

    pub fn set_speed(&self, speed: f64) {
        self.mpv().set_speed(speed);
    }

    pub fn set_keep_aspect_ratio(&self, value: bool) {
        self.mpv().mpv.set_property("keepaspect", value);
    }

    pub async fn position(&self) -> f64 {
        self.mpv().position().await
    }

    pub async fn paused(&self) -> bool {
        self.mpv().paused().await
    }

    pub async fn duration(&self) -> f64 {
        self.mpv().duration().await
    }

    pub async fn get_track_id(&self, kind: TrackKind) -> i64 {
        let type_ = match kind {
            TrackKind::Video => "vid",
            TrackKind::Audio => "aid",
            TrackKind::Subtitle => "sid",
        };

        self.mpv().get_track_id(type_).await
    }
}
