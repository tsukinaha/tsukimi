use glib::Object;
use gtk::{
    glib,
    prelude::*,
    subclass::prelude::*,
};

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

use super::{
    RENDER_UPDATE,
    platform::{
        append_gl_render_params,
        get_proc_address as epoxy_get_proc_address,
    },
};

mod imp {
    use std::{
        cell::{
            Cell,
            RefCell,
        },
        ffi::c_void,
        num::NonZeroU32,
        sync::{
            Arc,
            OnceLock,
        },
    };

    use glib::subclass::Signal;
    use glow::HasContext;
    use gtk::{
        gdk::{
            Display,
            GLContext,
        },
        glib,
    };
    use libmpv2::{
        Mpv,
        render::{
            OpenGLInitParams,
            RenderContext,
            RenderParam,
            RenderParamApiType,
        },
    };
    use once_cell::sync::OnceCell;
    use tokio::sync::oneshot;

    use crate::video::{
        MPV_CTRL,
        MpvMessage,
        MutsumiMpvError,
        mpv::contexted::ContextedMPV,
    };

    use super::*;

    #[derive(Default)]
    pub struct MPVGLArea {
        pub mpv: ContextedMPV,
        pub mpv_ctx: RefCell<Option<RenderContext<'static>>>,
        pub gl_ctx: OnceCell<glow::Context>,
        pub cleared: Cell<bool>,
        pub mpv_dirty: Cell<bool>,
        pub cached_fbo: Cell<Option<glow::Framebuffer>>,
        pub cached_tex: Cell<Option<glow::Texture>>,
        pub cached_size: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MPVGLArea {
        const NAME: &'static str = "MPVGLArea";
        type Type = super::MPVGLArea;
        type ParentType = gtk::GLArea;
    }

    impl ObjectImpl for MPVGLArea {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);
        }

        fn dispose(&self) {
            if self.mpv_ctx.borrow().is_some()
                || self.cached_fbo.get().is_some()
                || self.cached_tex.get().is_some()
            {
                if self.obj().is_realized() {
                    self.obj().make_current();
                }
                self.cleanup_gl_cache();
                self.mpv_ctx.borrow_mut().take();
            }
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

    impl WidgetImpl for MPVGLArea {
        fn realize(&self) {
            self.parent_realize();

            let obj = self.obj();
            if obj.error().is_some() {
                self.throw_error(MutsumiMpvError::AreaNotInitialized);
                return;
            }

            obj.make_current();
            let Some(gl_context) = obj.context() else {
                self.throw_error(MutsumiMpvError::ContextNotInitialized);
                return;
            };

            self.setup_mpv(gl_context, obj.display());

            glib::spawn_future_local(glib::clone!(
                #[weak]
                obj,
                async move {
                    while RENDER_UPDATE.rx.recv_async().await.is_ok() {
                        // Coalesce burst notifications before scheduling a single render.
                        while RENDER_UPDATE.rx.try_recv().is_ok() {}
                        let imp = obj.imp();
                        let should_render = imp
                            .mpv_ctx
                            .borrow()
                            .as_ref()
                            .and_then(|ctx| ctx.update().ok())
                            .is_none_or(|flags| {
                                (flags & libmpv2::render::mpv_render_update::Frame) != 0
                            });
                        if should_render {
                            imp.cleared.set(false);
                            imp.mpv_dirty.set(true);
                            obj.queue_render();
                        }
                    }
                }
            ));
        }

        fn unrealize(&self) {
            if self.mpv_ctx.borrow().is_some()
                || self.cached_fbo.get().is_some()
                || self.cached_tex.get().is_some()
            {
                self.obj().make_current();
                self.cleanup_gl_cache();
                self.mpv_ctx.borrow_mut().take();
            }
            self.parent_unrealize();
        }
    }

    impl GLAreaImpl for MPVGLArea {
        fn render(&self, _context: &GLContext) -> glib::Propagation {
            let gl = self.glow_cxt();
            if self.cleared.get() {
                unsafe {
                    gl.clear_color(0.0, 0.0, 0.0, 1.0);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
                return glib::Propagation::Stop;
            }

            let ctx_ref = self.mpv_ctx.borrow();
            let Some(ctx) = ctx_ref.as_ref() else {
                unsafe {
                    gl.clear_color(0.0, 0.0, 0.0, 1.0);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
                return glib::Propagation::Stop;
            };

            let factor = self.obj().scale_factor();
            let width = self.obj().width() * factor;
            let height = self.obj().height() * factor;
            if width <= 0 || height <= 0 {
                return glib::Propagation::Stop;
            }

            unsafe {
                let target_fbo_id = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
                let target_fbo = NonZeroU32::new(target_fbo_id as u32).map(glow::NativeFramebuffer);

                if let Some((cache_fbo, resized)) = self.ensure_cached_fbo(gl, width, height) {
                    if self.mpv_dirty.replace(false) || resized {
                        ctx.render::<GLContext>(cache_fbo.0.get() as i32, width, height, true)
                            .ok();
                    }

                    let scissor_enabled = gl.is_enabled(glow::SCISSOR_TEST);
                    if scissor_enabled {
                        gl.disable(glow::SCISSOR_TEST);
                    }
                    gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(cache_fbo));
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                    gl.blit_framebuffer(
                        0,
                        0,
                        width,
                        height,
                        0,
                        0,
                        width,
                        height,
                        glow::COLOR_BUFFER_BIT,
                        glow::NEAREST,
                    );
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target_fbo);
                    if scissor_enabled {
                        gl.enable(glow::SCISSOR_TEST);
                    }
                } else {
                    self.mpv_dirty.set(false);
                    gl.bind_framebuffer(glow::FRAMEBUFFER, target_fbo);
                    ctx.render::<GLContext>(target_fbo_id, width, height, true)
                        .ok();
                }
            }
            glib::Propagation::Stop
        }
    }

    impl MPVGLArea {
        fn setup_mpv(&self, gl_context: GLContext, display: Display) {
            let mut render_params = vec![
                RenderParam::ApiType(RenderParamApiType::OpenGl),
                RenderParam::InitParams(OpenGLInitParams {
                    get_proc_address,
                    ctx: gl_context,
                }),
            ];

            append_gl_render_params(&mut render_params, &display);

            let (arc_tx, arc_rx) = oneshot::channel::<Arc<Mpv>>();

            MPV_CTRL
                .tx
                .send(MpvMessage::InitRenderContext(arc_tx))
                .expect("Init render context failed");

            glib::spawn_future_local(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                async move {
                    let Ok(mpv) = arc_rx.await else {
                        tracing::error!(target: "mutsumi::mpv", "Actor dropped InitRenderContext sender");
                        return;
                    };

                    let obj = imp.obj();
                    if !obj.is_realized() || obj.error().is_some() {
                        imp.throw_error(MutsumiMpvError::AreaNotInitialized);
                        return;
                    }

                    // Ensure this widget's GL context is current after awaiting the actor reply.
                    obj.make_current();

                    let mut ctx = match mpv.create_render_context(render_params) {
                        Ok(ctx) => ctx,
                        Err(err) => {
                            tracing::error!(target: "mutsumi::mpv", %err, "Failed creating mpv GL render context");
                            imp.throw_error(MutsumiMpvError::ContextNotInitialized);
                            return;
                        }
                    };
                    ctx.set_update_callback(|| {
                        let _ = RENDER_UPDATE.tx.send(true);
                    });
                    // SAFETY: Mpv is kept alive by the actor's Arc for the program lifetime.
                    let ctx = unsafe {
                        std::mem::transmute::<RenderContext<'_>, RenderContext<'static>>(ctx)
                    };
                    imp.mpv_ctx.replace(Some(ctx));
                    imp.mpv_dirty.set(true);
                    obj.queue_render();
                }
            ));
        }

        unsafe fn ensure_cached_fbo(
            &self, gl: &glow::Context, width: i32, height: i32,
        ) -> Option<(glow::Framebuffer, bool)> {
            if self.cached_size.get() == (width, height)
                && let Some(fbo) = self.cached_fbo.get()
            {
                return Some((fbo, false));
            }

            let tex = match self.cached_tex.get() {
                Some(tex) => tex,
                None => {
                    let tex = unsafe { gl.create_texture().ok()? };
                    self.cached_tex.set(Some(tex));
                    tex
                }
            };

            let fbo = match self.cached_fbo.get() {
                Some(fbo) => fbo,
                None => {
                    let fbo = unsafe { gl.create_framebuffer().ok()? };
                    self.cached_fbo.set(Some(fbo));
                    fbo
                }
            };

            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::NEAREST as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::NEAREST as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    width,
                    height,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                gl.bind_texture(glow::TEXTURE_2D, None);

                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(tex),
                    0,
                );
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    self.cleanup_gl_cache();
                    return None;
                }
            }

            self.cached_size.set((width, height));
            Some((fbo, true))
        }

        fn cleanup_gl_cache(&self) {
            if let Some(gl) = self.gl_ctx.get() {
                unsafe {
                    if let Some(fbo) = self.cached_fbo.take() {
                        gl.delete_framebuffer(fbo);
                    }
                    if let Some(tex) = self.cached_tex.take() {
                        gl.delete_texture(tex);
                    }
                }
            } else {
                self.cached_fbo.set(None);
                self.cached_tex.set(None);
            }
            self.cached_size.set((0, 0));
        }

        fn glow_cxt(&self) -> &glow::Context {
            self.gl_ctx.get_or_init(|| unsafe {
                glow::Context::from_loader_function(epoxy_get_proc_address)
            })
        }

        fn throw_error(&self, code: MutsumiMpvError) {
            self.obj().emit_by_name::<()>("mutsumi-error", &[&code]);
        }
    }

    fn get_proc_address(_ctx: &GLContext, name: &str) -> *mut c_void {
        epoxy_get_proc_address(name) as *mut c_void
    }
}

glib::wrapper! {
    pub struct MPVGLArea(ObjectSubclass<imp::MPVGLArea>)
        @extends gtk::Widget, gtk::GLArea,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MPVGLArea {
    fn default() -> Self {
        Self::new()
    }
}

impl MPVGLArea {
    pub fn new() -> Self {
        Object::builder().build()
    }

    pub fn mpv(&self) -> &ContextedMPV {
        &self.imp().mpv
    }

    pub fn play(&self, source: &PlayParams) {
        let url = source.url().into_owned();
        let start_time = source.start_time;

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
        self.queue_render();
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
        self.mpv().shutdown();
    }

    pub fn stop(&self) {
        self.mpv().stop();
    }

    pub fn load_video(&self, url: &str) {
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
