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
        sync::{
            Arc,
            OnceLock,
        },
    };

    use glib::subclass::Signal;
    use glow::HasContext;
    use gtk::{
        gdk::{
            self,
            Display,
            GLContext,
            MemoryFormat,
            RGBA,
            Texture,
        },
        glib,
        graphene,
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

    const GL_FRAME_SLOTS: usize = 3;

    struct GlFrameSlot {
        fbo: glow::Framebuffer,
        tex: glow::Texture,
        sync: Option<glow::Fence>,
        width: i32,
        height: i32,
    }

    #[derive(Default)]
    pub struct MPVGLArea {
        pub mpv: ContextedMPV,
        pub mpv_ctx: RefCell<Option<RenderContext<'static>>>,
        pub gdk_gl_ctx: RefCell<Option<GLContext>>,
        pub gl_ctx: OnceCell<glow::Context>,
        pub cleared: Cell<bool>,
        pub mpv_dirty: Cell<bool>,
        slots: RefCell<[Option<GlFrameSlot>; GL_FRAME_SLOTS]>,
        slot_cursor: Cell<usize>,
        current_texture: RefCell<Option<Texture>>,
        current_size: Cell<(i32, i32)>,
        update_loop_started: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MPVGLArea {
        const NAME: &'static str = "MPVGLArea";
        type Type = super::MPVGLArea;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MPVGLArea {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);
        }

        fn dispose(&self) {
            self.cleanup_gl_resources();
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
            let Some(surface) = obj.native().and_then(|n| n.surface()) else {
                self.throw_error(MutsumiMpvError::AreaNotInitialized);
                return;
            };

            let gl_context = match surface.create_gl_context() {
                Ok(ctx) => ctx,
                Err(err) => {
                    tracing::error!(target: "mutsumi::mpv", %err, "Failed to create GdkGLContext");
                    self.throw_error(MutsumiMpvError::ContextNotInitialized);
                    return;
                }
            };

            if let Err(err) = gl_context.realize() {
                tracing::error!(target: "mutsumi::mpv", %err, "Failed to realize GdkGLContext");
                self.throw_error(MutsumiMpvError::ContextNotInitialized);
                return;
            }

            let prev_ctx = GLContext::current();
            gl_context.make_current();
            self.gdk_gl_ctx.replace(Some(gl_context.clone()));

            self.setup_mpv(gl_context, obj.display());
            Self::restore_gl_context(prev_ctx);

            if !self.update_loop_started.replace(true) {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    obj,
                    async move {
                        while RENDER_UPDATE.rx.recv_async().await.is_ok() {
                            // Coalesce burst notifications before scheduling a single redraw.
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
                                obj.queue_draw();
                            }
                        }
                    }
                ));
            }
        }

        fn unrealize(&self) {
            self.cleanup_gl_resources();
            self.parent_unrealize();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let width = obj.width();
            let height = obj.height();
            if width <= 0 || height <= 0 {
                return;
            }

            let rect = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            if self.cleared.get() {
                snapshot.append_color(&RGBA::BLACK, &rect);
                return;
            }

            let scale = obj
                .native()
                .and_then(|n| n.surface())
                .map(|s| s.scale())
                .unwrap_or_else(|| obj.scale_factor() as f64);
            let pixel_w = ((width as f64 * scale).round() as i32).max(1);
            let pixel_h = ((height as f64 * scale).round() as i32).max(1);

            let needs_render = self.mpv_dirty.get()
                || self.current_size.get() != (pixel_w, pixel_h)
                || self.current_texture.borrow().is_none();

            if needs_render {
                self.render_video_frame(pixel_w, pixel_h);
            }

            if let Some(texture) = self.current_texture.borrow().as_ref() {
                // mpv renders into an OpenGL FBO with bottom-left origin; flip vertically
                // into GSK's top-left coordinate space while keeping the cached texture
                // untouched across 240Hz overlay/danmaku redraws.
                snapshot.save();
                snapshot.translate(&graphene::Point::new(0.0, height as f32));
                snapshot.scale(1.0, -1.0);
                snapshot.append_texture(texture, &rect);
                snapshot.restore();
            } else {
                snapshot.append_color(&RGBA::BLACK, &rect);
            }
        }
    }

    impl MPVGLArea {
        fn restore_gl_context(prev: Option<GLContext>) {
            if let Some(ctx) = prev {
                ctx.make_current();
            } else {
                GLContext::clear_current();
            }
        }

        fn render_video_frame(&self, width: i32, height: i32) {
            let mpv_ref = self.mpv_ctx.borrow();
            let Some(mpv_ctx) = mpv_ref.as_ref() else {
                return;
            };
            let gl_ctx_ref = self.gdk_gl_ctx.borrow();
            let Some(gdk_gl_ctx) = gl_ctx_ref.as_ref() else {
                return;
            };

            let prev_ctx = GLContext::current();
            gdk_gl_ctx.make_current();
            let gl = self.glow_cxt();

            let slot_idx = self.slot_cursor.get() % GL_FRAME_SLOTS;
            let mut slots = self.slots.borrow_mut();

            let Some((fbo_id, tex_id, fence)) = (unsafe {
                self.ensure_slot(gl, &mut slots[slot_idx], width, height)
                    .map(|slot| {
                        if let Some(old_sync) = slot.sync.take() {
                            gl.delete_sync(old_sync);
                        }
                        let _ = mpv_ctx.render::<GLContext>(
                            slot.fbo.0.get() as i32,
                            width,
                            height,
                            true,
                        );
                        let fence = gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0).ok();
                        gl.flush();
                        slot.sync = fence;
                        (slot.fbo.0.get(), slot.tex.0.get(), fence)
                    })
            }) else {
                Self::restore_gl_context(prev_ctx);
                return;
            };
            let _ = fbo_id;
            drop(slots);

            let texture = unsafe {
                gdk::GLTextureBuilder::new()
                    .set_context(Some(gdk_gl_ctx))
                    .set_id(tex_id)
                    .set_format(MemoryFormat::R8g8b8a8Premultiplied)
                    .set_width(width)
                    .set_height(height)
                    .set_sync(fence.map(|f| f.0 as *const libc::c_void))
                    .build()
            };

            self.slot_cursor.set(slot_idx + 1);
            self.current_texture.replace(Some(texture));
            self.current_size.set((width, height));
            self.mpv_dirty.set(false);

            Self::restore_gl_context(prev_ctx);
        }

        unsafe fn ensure_slot<'a>(
            &self, gl: &glow::Context, slot: &'a mut Option<GlFrameSlot>, width: i32, height: i32,
        ) -> Option<&'a mut GlFrameSlot> {
            if let Some(existing) = slot.as_ref()
                && existing.width == width
                && existing.height == height
            {
                return slot.as_mut();
            }

            if let Some(old) = slot.take() {
                unsafe {
                    if let Some(sync) = old.sync {
                        gl.delete_sync(sync);
                    }
                    gl.delete_framebuffer(old.fbo);
                    gl.delete_texture(old.tex);
                }
            }

            let tex = unsafe { gl.create_texture().ok()? };
            let fbo = unsafe {
                match gl.create_framebuffer() {
                    Ok(fbo) => fbo,
                    Err(_) => {
                        gl.delete_texture(tex);
                        return None;
                    }
                }
            };

            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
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
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    gl.delete_framebuffer(fbo);
                    gl.delete_texture(tex);
                    return None;
                }
            }

            *slot = Some(GlFrameSlot {
                fbo,
                tex,
                sync: None,
                width,
                height,
            });
            slot.as_mut()
        }

        fn cleanup_gl_resources(&self) {
            self.current_texture.take();
            self.current_size.set((0, 0));

            let has_gl_state =
                self.mpv_ctx.borrow().is_some() || self.slots.borrow().iter().any(Option::is_some);

            if has_gl_state {
                let prev_ctx = GLContext::current();
                if let Some(gl_ctx) = self.gdk_gl_ctx.borrow().as_ref() {
                    gl_ctx.make_current();
                }

                if let Some(gl) = self.gl_ctx.get() {
                    let mut slots = self.slots.borrow_mut();
                    for slot in slots.iter_mut() {
                        if let Some(s) = slot.take() {
                            unsafe {
                                if let Some(sync) = s.sync {
                                    gl.delete_sync(sync);
                                }
                                gl.delete_framebuffer(s.fbo);
                                gl.delete_texture(s.tex);
                            }
                        }
                    }
                } else {
                    for slot in self.slots.borrow_mut().iter_mut() {
                        *slot = None;
                    }
                }

                self.mpv_ctx.borrow_mut().take();
                Self::restore_gl_context(prev_ctx);
            }

            self.gdk_gl_ctx.borrow_mut().take();
        }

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
                    let Some(gl_ctx) = imp.gdk_gl_ctx.borrow().clone() else {
                        imp.throw_error(MutsumiMpvError::AreaNotInitialized);
                        return;
                    };
                    if !obj.is_realized() {
                        imp.throw_error(MutsumiMpvError::AreaNotInitialized);
                        return;
                    }

                    // Ensure this widget's GL context is current after awaiting the actor reply.
                    let prev_ctx = GLContext::current();
                    gl_ctx.make_current();

                    let mut ctx = match mpv.create_render_context(render_params) {
                        Ok(ctx) => ctx,
                        Err(err) => {
                            Self::restore_gl_context(prev_ctx);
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
                    Self::restore_gl_context(prev_ctx);
                    obj.queue_draw();
                }
            ));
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
        @extends gtk::Widget,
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
