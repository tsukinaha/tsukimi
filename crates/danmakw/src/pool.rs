use crate::{
    Color,
    Danmaku,
    DanmakuMode,
    DanmakwRenderer,
    Intensity,
};
use gtk::{
    gdk,
    gdk::FrameClock,
    glib,
    prelude::*,
    subclass::prelude::*,
};
use std::cell::{
    Cell,
    RefCell,
};

mod imp {
    use crate::{
        DanmakuClock,
        DanmakwRenderer,
        DanmakwSnapshotExt,
    };

    use super::*;
    use gtk::TickCallbackId;

    type SurfaceScaleHandler = (glib::WeakRef<gdk::Surface>, glib::SignalHandlerId);

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::Danmakw)]
    pub struct Danmakw {
        #[property(get, set = Self::set_speed_factor, default_value = 1.0, explicit_notify)]
        pub speed_factor: Cell<f64>,

        #[property(get, set = Self::set_danmaku_opacity, default_value = 1.0, explicit_notify)]
        pub danmaku_opacity: Cell<f64>,

        #[property(get, set = Self::set_font_family, explicit_notify)]
        pub font_family: RefCell<String>,

        #[property(get, set = Self::set_font_size, default_value = 32.0, explicit_notify)]
        pub font_size: Cell<f64>,

        #[property(get, set = Self::set_font_weight, default_value = 5u32, explicit_notify)]
        pub font_weight: Cell<u32>,

        #[property(get, set = Self::set_intensity, explicit_notify, builder(Intensity::default()))]
        pub intensity: Cell<Intensity>,

        #[property(get, set = Self::set_spacing_factor, default_value = 1.2, explicit_notify)]
        pub spacing_factor: Cell<f64>,

        #[property(get, set = Self::set_outline_px, default_value = 1.0, explicit_notify)]
        pub outline_px: Cell<f64>,

        #[property(get, set = Self::set_shadow_offset, default_value = 1.0, explicit_notify)]
        pub shadow_offset: Cell<f64>,

        #[property(get, set = Self::set_shadow_radius, default_value = 0.0, explicit_notify)]
        pub shadow_radius: Cell<f64>,

        pub renderer: RefCell<DanmakwRenderer>,
        pub clock: RefCell<Option<DanmakuClock>>,
        pub tick_callback_id: RefCell<Option<TickCallbackId>>,
        pub surface_scale_handler: RefCell<Option<SurfaceScaleHandler>>,
        pub pending_seek: Cell<Option<f64>>,
        pub allocation: Cell<(i32, i32)>,
    }

    impl Default for Danmakw {
        fn default() -> Self {
            Self {
                speed_factor: Cell::new(1.0),
                danmaku_opacity: Cell::new(1.0),
                font_family: RefCell::new(String::new()),
                font_size: Cell::new(32.0),
                font_weight: Cell::new(5),
                intensity: Cell::new(Intensity::default()),
                spacing_factor: Cell::new(1.2),
                outline_px: Cell::new(1.0),
                shadow_offset: Cell::new(1.0),
                shadow_radius: Cell::new(0.0),
                renderer: Default::default(),
                clock: Default::default(),
                tick_callback_id: Default::default(),
                surface_scale_handler: Default::default(),
                pending_seek: Default::default(),
                allocation: Default::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Danmakw {
        const NAME: &'static str = "Danmakw";
        type Type = super::Danmakw;
        type ParentType = gtk::Widget;
    }

    #[glib::derived_properties]
    impl ObjectImpl for Danmakw {
        fn constructed(&self) {
            self.parent_constructed();
        }

        fn dispose(&self) {
            self.obj().stop_rendering();
            self.disconnect_surface_scale();
        }
    }

    impl WidgetImpl for Danmakw {
        fn realize(&self) {
            self.parent_realize();

            let obj = self.obj();
            if let Some(native) = obj.native() {
                let mut renderer = self.renderer.borrow_mut();
                renderer.gsk_renderer = native.renderer();
                if let Some(surface) = native.surface() {
                    renderer.set_scale_factor(surface.scale());
                    drop(renderer);

                    let handler_id = surface.connect_scale_notify(glib::clone!(
                        #[weak]
                        obj,
                        move |surface| {
                            let new_scale = surface.scale();
                            let changed = {
                                let mut renderer = obj.imp().renderer.borrow_mut();
                                let old = renderer.scale_factor;
                                renderer.set_scale_factor(new_scale);
                                (old - renderer.scale_factor).abs() > f64::EPSILON
                            };
                            if changed {
                                obj.imp().rebuild_visible_state_now();
                            }
                        }
                    ));
                    let surface_ref = glib::WeakRef::new();
                    surface_ref.set(Some(&surface));
                    self.surface_scale_handler
                        .replace(Some((surface_ref, handler_id)));
                } else {
                    renderer.set_scale_factor(obj.scale_factor() as f64);
                }
            }
        }

        fn unrealize(&self) {
            self.disconnect_surface_scale();
            self.renderer.borrow_mut().gsk_renderer = None;
            self.parent_unrealize();
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);

            let previous = self.allocation.replace((width, height));
            if width <= 0 || height <= 0 {
                return;
            }

            let pending_seek = self.pending_seek.take();
            if previous == (width, height) && pending_seek.is_none() {
                return;
            }

            let time_milis = pending_seek.unwrap_or_else(|| self.current_time_milis());
            self.obj()
                .rebuild_visible_state_at(width, height, time_milis);
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let width = obj.width() as f32;
            let height = obj.height() as f32;
            let mut renderer = self.renderer.borrow_mut();
            obj.ensure_gpu_synced(&mut renderer);
            snapshot.render_danmakw(&mut renderer, width, height);
        }
    }

    impl Danmakw {
        fn disconnect_surface_scale(&self) {
            if let Some((surface_ref, handler_id)) = self.surface_scale_handler.borrow_mut().take()
                && let Some(surface) = surface_ref.upgrade()
            {
                surface.disconnect(handler_id);
            }
        }

        fn current_time_milis(&self) -> f64 {
            self.clock
                .borrow()
                .as_ref()
                .map(DanmakuClock::time_milis)
                .unwrap_or_else(|| self.renderer.borrow().last_time)
        }

        pub fn start_clock(&self) {
            let mut clock = self.clock.borrow_mut();
            if let Some(c) = clock.as_mut() {
                c.resume();
            } else {
                *clock = Some(DanmakuClock::new(1.0));
            }
        }

        pub fn pause_clock(&self) {
            if let Some(clock) = self.clock.borrow_mut().as_mut() {
                clock.pause();
            }
        }

        fn set_speed_factor(&self, v: f64) {
            if (self.speed_factor.get() - v).abs() <= f64::EPSILON {
                return;
            }
            self.speed_factor.set(v);
            self.renderer.borrow_mut().speed_factor = v;
            self.obj().notify_speed_factor();
        }

        fn set_danmaku_opacity(&self, v: f64) {
            let clamped = v.clamp(0.0, 1.0);
            if (self.danmaku_opacity.get() - clamped).abs() <= f64::EPSILON {
                return;
            }
            self.danmaku_opacity.set(clamped);
            self.renderer.borrow_mut().opacity = clamped;
            self.obj().notify_danmaku_opacity();
            self.obj().queue_draw();
        }

        fn set_font_family(&self, v: String) {
            let normalized = v.trim().to_string();
            if *self.font_family.borrow() == normalized {
                return;
            }
            self.font_family.replace(normalized.clone());
            self.renderer.borrow_mut().set_font_family(&normalized);
            self.obj().notify_font_family();
            self.rebuild_visible_state_now();
        }

        pub(super) fn rebuild_visible_state_now(&self) {
            let obj = self.obj();
            let width = obj.width();
            let height = obj.height();
            if width <= 0 || height <= 0 {
                return;
            }
            if self.renderer.borrow().danmaku_queue.is_empty() {
                obj.queue_draw();
                return;
            }
            let time_milis = self
                .pending_seek
                .get()
                .unwrap_or_else(|| self.current_time_milis());
            obj.rebuild_visible_state_at(width, height, time_milis);
        }

        fn set_font_size(&self, v: f64) {
            if (self.font_size.get() - v).abs() <= f64::EPSILON {
                return;
            }
            self.font_size.set(v);
            self.renderer.borrow_mut().set_font_size(v);
            self.obj().notify_font_size();
            self.rebuild_visible_state_now();
        }

        fn set_font_weight(&self, v: u32) {
            if self.font_weight.get() == v {
                return;
            }
            self.font_weight.set(v);
            self.renderer.borrow_mut().set_font_weight_index(v);
            self.obj().notify_font_weight();
            self.rebuild_visible_state_now();
        }

        fn set_intensity(&self, v: Intensity) {
            if self.intensity.get() == v {
                return;
            }
            self.intensity.set(v);
            self.renderer.borrow_mut().set_intensity(v);
            self.obj().notify_intensity();
            self.rebuild_visible_state_now();
        }

        fn set_spacing_factor(&self, v: f64) {
            if (self.spacing_factor.get() - v).abs() <= f64::EPSILON {
                return;
            }
            self.spacing_factor.set(v);
            self.renderer.borrow_mut().set_spacing_factor(v as f32);
            self.obj().notify_spacing_factor();
            self.rebuild_visible_state_now();
        }

        fn set_outline_px(&self, v: f64) {
            if (self.outline_px.get() - v).abs() <= f64::EPSILON {
                return;
            }
            self.outline_px.set(v);
            self.renderer.borrow_mut().set_outline_px(v);
            self.obj().notify_outline_px();
            self.rebuild_visible_state_now();
        }

        fn set_shadow_offset(&self, v: f64) {
            if (self.shadow_offset.get() - v).abs() <= f64::EPSILON {
                return;
            }
            self.shadow_offset.set(v);
            self.renderer.borrow_mut().set_shadow_offset(v);
            self.obj().notify_shadow_offset();
            self.rebuild_visible_state_now();
        }

        fn set_shadow_radius(&self, v: f64) {
            let clamped = v.max(0.0);
            if (self.shadow_radius.get() - clamped).abs() <= f64::EPSILON {
                return;
            }
            self.shadow_radius.set(clamped);
            self.renderer.borrow_mut().set_shadow_radius(clamped);
            self.obj().notify_shadow_radius();
            self.rebuild_visible_state_now();
        }
    }
}

glib::wrapper! {
    pub struct Danmakw(ObjectSubclass<imp::Danmakw>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Danmakw {
    fn default() -> Self {
        Self::new()
    }
}

impl Danmakw {
    pub fn new() -> Self {
        glib::Object::new()
    }

    fn ensure_gpu_synced(&self, renderer: &mut DanmakwRenderer) {
        if renderer.gsk_renderer.is_some() {
            return;
        }
        if let Some(native) = self.native() {
            renderer.gsk_renderer = native.renderer();
            let scale = native
                .surface()
                .map(|s| s.scale())
                .unwrap_or_else(|| self.scale_factor() as f64);
            renderer.set_scale_factor(scale);
        }
    }

    fn rebuild_visible_state_at(&self, width: i32, height: i32, time_milis: f64) {
        let mut renderer = self.imp().renderer.borrow_mut();
        self.ensure_gpu_synced(&mut renderer);
        if renderer.screen_height != height as f32 {
            renderer.screen_height = height as f32;
            renderer.recompute_max_rows();
        }
        renderer.rebuild_visible_state_at(&self.pango_context(), width as f32, time_milis);
        self.queue_draw();
    }

    pub fn clear_danmaku(&self) {
        let mut renderer = self.imp().renderer.borrow_mut();
        renderer.clear_danmaku();
        self.queue_draw();
    }

    pub fn add_danmaku(&self, text: &str) {
        self.add_danmaku_full(text, Color::default(), DanmakuMode::Scroll);
    }

    pub fn add_danmaku_full(&self, text: &str, color: Color, mode: DanmakuMode) {
        let width = self.width() as f32;
        let danmaku = Danmaku {
            content: text.to_string(),
            start: 0.0,
            color,
            mode,
        };
        let mut renderer = self.imp().renderer.borrow_mut();
        self.ensure_gpu_synced(&mut renderer);
        renderer.add_danmaku(&self.pango_context(), width, danmaku);
        self.queue_draw();
    }

    pub fn load_danmaku(&self, danmaku: Vec<Danmaku>) {
        let mut renderer = self.imp().renderer.borrow_mut();
        renderer.danmaku_queue.init(danmaku, 0.0);
        renderer.clear_danmaku();
    }

    pub fn start_rendering(&self) {
        self.start_clock();
        if self.imp().tick_callback_id.borrow().is_some() {
            return;
        }
        let id = self.add_tick_callback(Self::cb);
        self.imp().tick_callback_id.replace(Some(id));
    }

    pub fn stop_rendering(&self) {
        if let Some(id) = self.imp().tick_callback_id.borrow_mut().take() {
            id.remove();
        }
    }

    pub fn start_clock(&self) {
        self.imp().start_clock();
    }

    pub fn pause_clock(&self) {
        self.imp().pause_clock();
    }

    pub fn set_paused(&self, paused: bool) {
        if paused {
            self.pause_clock();
            self.stop_rendering();
        } else {
            self.start_rendering();
        }
    }

    pub fn update(&self, time_milis: f64) {
        let imp = self.imp();
        let width = self.width() as f32;
        if width <= 0.0 || self.height() <= 0 {
            imp.pending_seek.set(Some(time_milis));
            return;
        }
        let mut renderer = imp.renderer.borrow_mut();
        self.ensure_gpu_synced(&mut renderer);
        if renderer.update(&self.pango_context(), width, time_milis) {
            self.queue_draw();
        }
    }

    pub fn preroll_seek(&self, time_milis: f64) {
        let imp = self.imp();
        if let Some(c) = imp.clock.borrow_mut().as_mut() {
            c.seek(time_milis)
        }

        let width = self.width();
        let height = self.height();
        if width <= 0 || height <= 0 {
            imp.pending_seek.set(Some(time_milis));
            return;
        }

        imp.pending_seek.set(None);
        self.rebuild_visible_state_at(width, height, time_milis);
    }

    fn cb(&self, frame_clock: &FrameClock) -> glib::ControlFlow {
        let imp = self.imp();
        let width = self.width() as f32;
        if width <= 0.0 || self.height() <= 0 {
            return glib::ControlFlow::Continue;
        }

        let time = {
            let clock = imp.clock.borrow();
            let Some(clock) = clock.as_ref() else {
                return glib::ControlFlow::Continue;
            };
            clock.time_milis_at(frame_clock.frame_time())
        };

        let mut renderer = imp.renderer.borrow_mut();
        self.ensure_gpu_synced(&mut renderer);
        if renderer.update(&self.pango_context(), width, time) {
            self.queue_draw();
        }
        glib::ControlFlow::Continue
    }
}
