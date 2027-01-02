use std::{
    cell::{
        Cell,
        RefCell,
    },
    sync::OnceLock,
};

use adw::{
    CallbackAnimationTarget,
    SpringAnimation,
    SpringParams,
    prelude::*,
};
use gtk::{
    gdk,
    glib::{
        self,
        subclass::Signal,
    },
    graphene,
    gsk,
    pango,
    subclass::prelude::*,
};

fn lerp_rgba(a: gdk::RGBA, b: gdk::RGBA, t: f32) -> gdk::RGBA {
    let t = t.clamp(0.0, 1.0);
    gdk::RGBA::new(
        a.red() + (b.red() - a.red()) * t,
        a.green() + (b.green() - a.green()) * t,
        a.blue() + (b.blue() - a.blue()) * t,
        a.alpha() + (b.alpha() - a.alpha()) * t,
    )
}

/// Evaluates the GTK tonal-to-accent progression at `t` in `[0.0, 1.0]`.
/// Transitions smoothly from the current GTK light/dark neutral surface tone
/// into `@accent_bg_color` and a luminous highlight peak at the high end.
pub(super) fn tonal_accent_color(t: f32, accent: gdk::RGBA, is_dark: bool) -> gdk::RGBA {
    let t = t.clamp(0.0, 1.0);
    let surface = if is_dark {
        gdk::RGBA::new(0.20, 0.21, 0.24, 1.0)
    } else {
        gdk::RGBA::new(0.84, 0.85, 0.88, 1.0)
    };
    let peak = if is_dark {
        lerp_rgba(accent, gdk::RGBA::new(1.0, 1.0, 1.0, 1.0), 0.24)
    } else {
        lerp_rgba(accent, gdk::RGBA::new(0.08, 0.09, 0.11, 1.0), 0.18)
    };

    let c0 = lerp_rgba(surface, accent, if is_dark { 0.22 } else { 0.18 });
    let c1 = lerp_rgba(surface, accent, if is_dark { 0.58 } else { 0.56 });
    let c2 = gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 1.0);

    if t < 0.45 {
        lerp_rgba(c0, c1, t / 0.45)
    } else if t < 0.82 {
        lerp_rgba(c1, c2, (t - 0.45) / 0.37)
    } else {
        lerp_rgba(c2, peak, (t - 0.82) / 0.18)
    }
}

fn tonal_gradient_stops(accent: gdk::RGBA, is_dark: bool, alpha: f32) -> [gsk::ColorStop; 4] {
    let with_a = |c: gdk::RGBA| gdk::RGBA::new(c.red(), c.green(), c.blue(), alpha);
    [
        gsk::ColorStop::new(0.00, with_a(tonal_accent_color(0.00, accent, is_dark))),
        gsk::ColorStop::new(0.45, with_a(tonal_accent_color(0.45, accent, is_dark))),
        gsk::ColorStop::new(0.82, with_a(tonal_accent_color(0.82, accent, is_dark))),
        gsk::ColorStop::new(1.00, with_a(tonal_accent_color(1.00, accent, is_dark))),
    ]
}

fn contrasting_text_color(bg: gdk::RGBA, alpha: f32) -> gdk::RGBA {
    let lum = 0.2126 * bg.red() + 0.7152 * bg.green() + 0.0722 * bg.blue();
    if lum > 0.56 {
        gdk::RGBA::new(0.08, 0.09, 0.11, alpha)
    } else {
        gdk::RGBA::new(1.0, 1.0, 1.0, alpha)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    None,
    StartThumb {
        grab_offset: f64,
    },
    EndThumb {
        grab_offset: f64,
    },
    RangeBand {
        anchor_x: f64,
        orig_start: u32,
        orig_end: u32,
        orig_t0: f64,
        orig_t1: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoverTarget {
    None,
    StartThumb,
    EndThumb,
    Band,
}

const WIDGET_HEIGHT: f32 = 38.0;
const THUMB_MIN_WIDTH: f32 = 34.0;
const CORNER_RADIUS: f32 = 6.0;

mod imp {
    use super::*;

    pub struct EpisodeRangeSlider {
        pub(super) min_ep: Cell<u32>,
        pub(super) max_ep: Cell<u32>,
        pub(super) start_ep: Cell<u32>,
        pub(super) end_ep: Cell<u32>,
        pub(super) visual_t0: Cell<f64>,
        pub(super) visual_t1: Cell<f64>,
        pub(super) snap_anim_t0: RefCell<Option<SpringAnimation>>,
        pub(super) snap_anim_t1: RefCell<Option<SpringAnimation>>,
        pub(super) drag_mode: Cell<DragMode>,
        pub(super) hover_target: Cell<HoverTarget>,
        pub(super) dark_handler: RefCell<Option<glib::SignalHandlerId>>,
    }

    impl Default for EpisodeRangeSlider {
        fn default() -> Self {
            Self {
                min_ep: Cell::new(1),
                max_ep: Cell::new(1),
                start_ep: Cell::new(1),
                end_ep: Cell::new(1),
                visual_t0: Cell::new(0.0),
                visual_t1: Cell::new(1.0),
                snap_anim_t0: RefCell::new(None),
                snap_anim_t1: RefCell::new(None),
                drag_mode: Cell::new(DragMode::None),
                hover_target: Cell::new(HoverTarget::None),
                dark_handler: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EpisodeRangeSlider {
        const NAME: &'static str = "EpisodeRangeSlider";
        type Type = super::EpisodeRangeSlider;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for EpisodeRangeSlider {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.add_css_class("episode-range-slider");
            obj.set_cursor_from_name(Some("pointer"));
            obj.setup_controllers();

            let style_manager = adw::StyleManager::default();
            let dark_handler = style_manager.connect_dark_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.queue_draw();
                }
            ));
            self.dark_handler.replace(Some(dark_handler));
        }

        fn dispose(&self) {
            if let Some(handler) = self.dark_handler.borrow_mut().take() {
                adw::StyleManager::default().disconnect(handler);
            }
            if let Some(anim) = self.snap_anim_t0.borrow_mut().take() {
                anim.skip();
            }
            if let Some(anim) = self.snap_anim_t1.borrow_mut().take() {
                anim.skip();
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("range-changed")
                        .param_types([u32::static_type(), u32::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for EpisodeRangeSlider {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (80, 200, -1, -1),
                gtk::Orientation::Vertical => (WIDGET_HEIGHT as i32, WIDGET_HEIGHT as i32, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().render(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct EpisodeRangeSlider(ObjectSubclass<imp::EpisodeRangeSlider>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for EpisodeRangeSlider {
    fn default() -> Self {
        Self::new()
    }
}

impl EpisodeRangeSlider {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_bounds(&self, min_ep: u32, max_ep: u32) {
        let min_ep = min_ep.max(1);
        let max_ep = max_ep.max(min_ep);
        let imp = self.imp();
        self.stop_snap_animations();
        imp.min_ep.set(min_ep);
        imp.max_ep.set(max_ep);
        imp.start_ep.set(min_ep);
        imp.end_ep.set(max_ep);
        imp.visual_t0.set(0.0);
        imp.visual_t1.set(1.0);
        self.queue_draw();
    }

    pub fn reset_range(&self) {
        let imp = self.imp();
        let min = imp.min_ep.get();
        let max = imp.max_ep.get();
        self.apply_range_and_emit(min, max, true);
    }

    pub fn range(&self) -> (u32, u32) {
        let imp = self.imp();
        (imp.start_ep.get(), imp.end_ep.get())
    }

    pub fn bounds(&self) -> (u32, u32) {
        let imp = self.imp();
        (imp.min_ep.get(), imp.max_ep.get())
    }

    pub fn is_filtered(&self) -> bool {
        let imp = self.imp();
        imp.start_ep.get() > imp.min_ep.get() || imp.end_ep.get() < imp.max_ep.get()
    }

    pub fn connect_range_changed<F: Fn(&Self, u32, u32) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "range-changed",
            false,
            glib::closure_local!(move |slider: &Self, start: u32, end: u32| {
                f(slider, start, end);
            }),
        )
    }

    fn stop_snap_animations(&self) {
        let imp = self.imp();
        if let Some(anim) = imp.snap_anim_t0.borrow_mut().take() {
            anim.skip();
        }
        if let Some(anim) = imp.snap_anim_t1.borrow_mut().take() {
            anim.skip();
        }
    }

    fn episode_to_norm(&self, ep: u32) -> f64 {
        let imp = self.imp();
        let min = imp.min_ep.get();
        let max = imp.max_ep.get();
        if max <= min {
            return 0.0;
        }
        ((ep.clamp(min, max) - min) as f64 / (max - min) as f64).clamp(0.0, 1.0)
    }

    fn animate_visual_to_snapped(&self) {
        let imp = self.imp();
        let min = imp.min_ep.get();
        let max = imp.max_ep.get();
        let target_t0 = if max <= min {
            0.0
        } else {
            self.episode_to_norm(imp.start_ep.get())
        };
        let target_t1 = if max <= min {
            1.0
        } else {
            self.episode_to_norm(imp.end_ep.get())
        };

        self.stop_snap_animations();

        let from_t0 = imp.visual_t0.get();
        if (from_t0 - target_t0).abs() > 0.001 {
            let target = CallbackAnimationTarget::new(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |v| {
                    obj.imp().visual_t0.set(v.clamp(0.0, 1.0));
                    obj.queue_draw();
                }
            ));
            let anim = SpringAnimation::new(
                self,
                from_t0,
                target_t0,
                SpringParams::new(0.86, 1.0, 440.0),
                target,
            );
            anim.set_clamp(true);
            anim.play();
            *imp.snap_anim_t0.borrow_mut() = Some(anim);
        } else {
            imp.visual_t0.set(target_t0);
        }

        let from_t1 = imp.visual_t1.get();
        if (from_t1 - target_t1).abs() > 0.001 {
            let target = CallbackAnimationTarget::new(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |v| {
                    obj.imp().visual_t1.set(v.clamp(0.0, 1.0));
                    obj.queue_draw();
                }
            ));
            let anim = SpringAnimation::new(
                self,
                from_t1,
                target_t1,
                SpringParams::new(0.86, 1.0, 440.0),
                target,
            );
            anim.set_clamp(true);
            anim.play();
            *imp.snap_anim_t1.borrow_mut() = Some(anim);
        } else {
            imp.visual_t1.set(target_t1);
        }
        self.queue_draw();
    }

    fn apply_range_and_emit(&self, start: u32, end: u32, animate_visual: bool) {
        let imp = self.imp();
        let min = imp.min_ep.get();
        let max = imp.max_ep.get();
        let start = start.clamp(min, max);
        let end = end.clamp(start, max);
        let changed = imp.start_ep.get() != start || imp.end_ep.get() != end;
        imp.start_ep.set(start);
        imp.end_ep.set(end);
        if animate_visual {
            self.animate_visual_to_snapped();
        } else {
            self.queue_draw();
        }
        if changed {
            self.emit_by_name::<()>("range-changed", &[&start, &end]);
        }
    }

    fn setup_controllers(&self) {
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, x, _| {
                if obj.imp().drag_mode.get() != DragMode::None {
                    return;
                }
                let target = obj.hit_test(x as f32);
                if obj.imp().hover_target.replace(target) != target {
                    obj.queue_draw();
                }
            }
        ));
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| {
                if obj.imp().drag_mode.get() == DragMode::None
                    && obj.imp().hover_target.replace(HoverTarget::None) != HoverTarget::None
                {
                    obj.queue_draw();
                }
            }
        ));
        self.add_controller(motion);

        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, n_press, _, _| {
                if n_press == 2 {
                    obj.reset_range();
                }
            }
        ));
        self.add_controller(click);

        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, start_x, _| {
                let imp = obj.imp();
                if imp.max_ep.get() <= imp.min_ep.get() {
                    return;
                }
                obj.stop_snap_animations();
                let (x0, x1, thumb_w) = obj.thumb_positions();
                let hit = obj.hit_test(start_x as f32);
                match hit {
                    HoverTarget::StartThumb => imp.drag_mode.set(DragMode::StartThumb {
                        grab_offset: start_x - x0 as f64,
                    }),
                    HoverTarget::EndThumb => imp.drag_mode.set(DragMode::EndThumb {
                        grab_offset: start_x - x1 as f64,
                    }),
                    HoverTarget::Band => {
                        imp.drag_mode.set(DragMode::RangeBand {
                            anchor_x: start_x,
                            orig_start: imp.start_ep.get(),
                            orig_end: imp.end_ep.get(),
                            orig_t0: imp.visual_t0.get(),
                            orig_t1: imp.visual_t1.get(),
                        });
                    }
                    HoverTarget::None => {
                        let start_center = x0 as f64 + thumb_w as f64 * 0.5;
                        let end_center = x1 as f64 + thumb_w as f64 * 0.5;
                        let half_w = thumb_w as f64 * 0.5;
                        let start = imp.start_ep.get();
                        let end = imp.end_ep.get();
                        if (start_x - start_center).abs() <= (start_x - end_center).abs() {
                            imp.drag_mode.set(DragMode::StartThumb {
                                grab_offset: half_w,
                            });
                            let norm = obj
                                .start_edge_to_norm(start_x - half_w)
                                .min(imp.visual_t1.get());
                            imp.visual_t0.set(norm);
                            let ep = obj.norm_to_episode(norm);
                            obj.apply_range_and_emit(ep.min(end), end, false);
                        } else {
                            imp.drag_mode.set(DragMode::EndThumb {
                                grab_offset: half_w,
                            });
                            let norm = obj
                                .end_edge_to_norm(start_x - half_w)
                                .max(imp.visual_t0.get());
                            imp.visual_t1.set(norm);
                            let ep = obj.norm_to_episode(norm);
                            obj.apply_range_and_emit(start, ep.max(start), false);
                        }
                    }
                }
                obj.queue_draw();
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |gesture, offset_x, _| {
                let Some((start_x, _)) = gesture.start_point() else {
                    return;
                };
                let cur_x = start_x + offset_x;
                let imp = obj.imp();
                match imp.drag_mode.get() {
                    DragMode::StartThumb { grab_offset } => {
                        let max_t = imp.visual_t1.get();
                        let norm = obj
                            .start_edge_to_norm(cur_x - grab_offset)
                            .clamp(0.0, max_t);
                        imp.visual_t0.set(norm);
                        let ep = obj.norm_to_episode(norm);
                        let end = imp.end_ep.get();
                        obj.apply_range_and_emit(ep.min(end), end, false);
                    }
                    DragMode::EndThumb { grab_offset } => {
                        let min_t = imp.visual_t0.get();
                        let norm = obj.end_edge_to_norm(cur_x - grab_offset).clamp(min_t, 1.0);
                        imp.visual_t1.set(norm);
                        let ep = obj.norm_to_episode(norm);
                        let start = imp.start_ep.get();
                        obj.apply_range_and_emit(start, ep.max(start), false);
                    }
                    DragMode::RangeBand {
                        anchor_x,
                        orig_start,
                        orig_end,
                        orig_t0,
                        orig_t1,
                    } => {
                        let span = orig_end.saturating_sub(orig_start);
                        let min = imp.min_ep.get();
                        let max = imp.max_ep.get();
                        let total = max.saturating_sub(min) as f64;
                        let usable = obj.usable_span() as f64;
                        if usable <= 1.0 || total <= 0.0 {
                            return;
                        }
                        let delta_x = (start_x + offset_x) - anchor_x;
                        let delta_t = delta_x / usable;
                        let span_t = (orig_t1 - orig_t0).clamp(0.0, 1.0);
                        let next_t0 = (orig_t0 + delta_t).clamp(0.0, 1.0 - span_t);
                        imp.visual_t0.set(next_t0);
                        imp.visual_t1.set(next_t0 + span_t);

                        let delta_ep = (delta_t * total).round() as i64;
                        let max_start = max.saturating_sub(span) as i64;
                        let next_start =
                            (orig_start as i64 + delta_ep).clamp(min as i64, max_start) as u32;
                        obj.apply_range_and_emit(next_start, next_start + span, false);
                    }
                    DragMode::None => {}
                }
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, _, _| {
                obj.imp().drag_mode.set(DragMode::None);
                obj.animate_visual_to_snapped();
            }
        ));
        self.add_controller(drag);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, dy| {
                let imp = obj.imp();
                let min = imp.min_ep.get();
                let max = imp.max_ep.get();
                if max <= min || !obj.is_filtered() {
                    return glib::Propagation::Proceed;
                }
                let start = imp.start_ep.get();
                let end = imp.end_ep.get();
                let span = end.saturating_sub(start);
                let step: i64 = if dy > 0.0 { 1 } else { -1 };
                let next_start =
                    (start as i64 + step).clamp(min as i64, max.saturating_sub(span) as i64) as u32;
                obj.apply_range_and_emit(next_start, next_start + span, true);
                glib::Propagation::Stop
            }
        ));
        self.add_controller(scroll);
    }

    fn thumb_width(&self) -> f32 {
        let digits = self.imp().max_ep.get().to_string().len();
        (THUMB_MIN_WIDTH + (digits.saturating_sub(2) as f32 * 6.5)).min(48.0)
    }

    fn usable_span(&self) -> f32 {
        let w = self.width() as f32;
        (w - self.thumb_width() * 2.0).max(1.0)
    }

    fn thumb_positions(&self) -> (f32, f32, f32) {
        let imp = self.imp();
        let thumb_w = self.thumb_width();
        let span = self.usable_span();

        if imp.max_ep.get() <= imp.min_ep.get() {
            return (0.0, span + thumb_w, thumb_w);
        }

        let t0 = imp.visual_t0.get() as f32;
        let t1 = imp.visual_t1.get() as f32;
        let x0 = t0 * span;
        let x1 = thumb_w + t1 * span;
        (x0, x1, thumb_w)
    }

    fn start_edge_to_norm(&self, left_edge_x: f64) -> f64 {
        let span = self.usable_span() as f64;
        (left_edge_x / span).clamp(0.0, 1.0)
    }

    fn end_edge_to_norm(&self, left_edge_x: f64) -> f64 {
        let thumb_w = self.thumb_width() as f64;
        let span = self.usable_span() as f64;
        ((left_edge_x - thumb_w) / span).clamp(0.0, 1.0)
    }

    fn norm_to_episode(&self, norm: f64) -> u32 {
        let imp = self.imp();
        let min = imp.min_ep.get();
        let max = imp.max_ep.get();
        if max <= min {
            return min;
        }
        let ep = min + (norm.clamp(0.0, 1.0) * (max - min) as f64).round() as u32;
        ep.clamp(min, max)
    }

    fn hit_test(&self, x: f32) -> HoverTarget {
        let (x0, x1, thumb_w) = self.thumb_positions();
        let in_start = x >= x0 - 4.0 && x <= x0 + thumb_w + 4.0;
        let in_end = x >= x1 - 4.0 && x <= x1 + thumb_w + 4.0;
        if in_start && in_end {
            if (x - (x0 + thumb_w * 0.5)).abs() <= (x - (x1 + thumb_w * 0.5)).abs() {
                HoverTarget::StartThumb
            } else {
                HoverTarget::EndThumb
            }
        } else if in_start {
            HoverTarget::StartThumb
        } else if in_end {
            HoverTarget::EndThumb
        } else if x > x0 + thumb_w && x < x1 {
            HoverTarget::Band
        } else {
            HoverTarget::None
        }
    }

    fn render(&self, snapshot: &gtk::Snapshot) {
        let w = self.width() as f32;
        let h = self.height() as f32;
        if w <= 4.0 || h <= 4.0 {
            return;
        }

        let imp = self.imp();
        let start = imp.start_ep.get();
        let end = imp.end_ep.get();
        let (x0, x1, thumb_w) = self.thumb_positions();

        let is_dark = adw::StyleManager::default().is_dark();
        // Resolved directly from CSS `color: @accent_bg_color;` so Tsukimi's custom theme syncs 1:1
        let accent = self.color();
        let fg = self.parent().map(|p| p.color()).unwrap_or_else(|| {
            if is_dark {
                gdk::RGBA::new(1.0, 1.0, 1.0, 1.0)
            } else {
                gdk::RGBA::new(0.0, 0.0, 0.0, 0.87)
            }
        });

        // Outer Adwaita linked surface: top corners 6px, bottom corners square to join Row 2
        let track_rect = graphene::Rect::new(0.0, 0.0, w, h);
        let zero = graphene::Size::new(0.0, 0.0);
        let corner = graphene::Size::new(CORNER_RADIUS, CORNER_RADIUS);
        let track_rr = gsk::RoundedRect::new(track_rect, corner, corner, zero, zero);

        let track_bg = gdk::RGBA::new(
            fg.red(),
            fg.green(),
            fg.blue(),
            if is_dark { 0.08 } else { 0.07 },
        );
        snapshot.push_rounded_clip(&track_rr);
        snapshot.append_color(&track_bg, &track_rect);

        // Subtle dimmed tonal-to-accent track preview across full width
        let dim_stops = tonal_gradient_stops(accent, is_dark, if is_dark { 0.16 } else { 0.12 });
        snapshot.append_linear_gradient(
            &track_rect,
            &graphene::Point::new(0.0, 0.0),
            &graphene::Point::new(w, 0.0),
            &dim_stops,
        );

        // Active selected range slice mapped to the same full-width tonal-to-accent ramp
        let cap_h = (h - 1.0).max(16.0);
        let cap_x = x0;
        let cap_w = (x1 + thumb_w - x0).max(thumb_w);
        let cap_rect = graphene::Rect::new(cap_x, 0.0, cap_w, cap_h);

        let at_left_edge = cap_x <= 0.5;
        let at_right_edge = (cap_x + cap_w) >= (w - 0.5);
        let bl = if at_left_edge { zero } else { corner };
        let br = if at_right_edge { zero } else { corner };
        let cap_rr = gsk::RoundedRect::new(cap_rect, corner, corner, br, bl);

        let hover = imp.hover_target.get();
        let dragging = imp.drag_mode.get();
        let band_active =
            matches!(dragging, DragMode::RangeBand { .. }) || hover == HoverTarget::Band;

        let active_alpha = if band_active {
            if is_dark { 0.72 } else { 0.64 }
        } else if is_dark {
            0.56
        } else {
            0.48
        };
        let active_stops = tonal_gradient_stops(accent, is_dark, active_alpha);
        snapshot.push_rounded_clip(&cap_rr);
        snapshot.append_linear_gradient(
            &track_rect,
            &graphene::Point::new(0.0, 0.0),
            &graphene::Point::new(w, 0.0),
            &active_stops,
        );

        let t0_center = ((x0 + thumb_w * 0.5) / w).clamp(0.0, 1.0);
        let t1_center = ((x1 + thumb_w * 0.5) / w).clamp(0.0, 1.0);

        self.draw_endpoint(
            snapshot,
            x0,
            0.0,
            thumb_w,
            cap_h,
            &start.to_string(),
            tonal_accent_color(t0_center, accent, is_dark),
            active_alpha,
            is_dark,
            hover == HoverTarget::StartThumb,
            matches!(dragging, DragMode::StartThumb { .. }),
        );
        self.draw_endpoint(
            snapshot,
            x1,
            0.0,
            thumb_w,
            cap_h,
            &end.to_string(),
            tonal_accent_color(t1_center, accent, is_dark),
            active_alpha,
            is_dark,
            hover == HoverTarget::EndThumb,
            matches!(dragging, DragMode::EndThumb { .. }),
        );
        snapshot.pop();

        // Delicate Adwaita accent enclosing outline wrapping the entire dual-thumb range
        let rim_alpha = if band_active || dragging != DragMode::None {
            if is_dark { 0.85 } else { 0.78 }
        } else if is_dark {
            0.58
        } else {
            0.52
        };
        let rim_color = gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), rim_alpha);
        snapshot.append_border(&cap_rr, &[1.25; 4], &[rim_color; 4]);

        // Subtle horizontal linked divider joining with Row 2 below
        let divider_color = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.10);
        snapshot.append_color(&divider_color, &graphene::Rect::new(0.0, h - 1.0, w, 1.0));

        snapshot.pop();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_endpoint(
        &self, snapshot: &gtk::Snapshot, x: f32, y: f32, width: f32, height: f32, text: &str,
        stop_color: gdk::RGBA, band_alpha: f32, is_dark: bool, hovered: bool, dragged: bool,
    ) {
        let inset = 4.0;
        let pill_rect = graphene::Rect::new(
            x + inset,
            y + inset,
            (width - inset * 2.0).max(16.0),
            (height - inset * 2.0).max(16.0),
        );
        let pill_rr = gsk::RoundedRect::from_rect(pill_rect, 4.5);

        let base_surface = if is_dark {
            gdk::RGBA::new(0.14, 0.15, 0.17, 1.0)
        } else {
            gdk::RGBA::new(0.94, 0.94, 0.95, 1.0)
        };
        let mut effective_bg = lerp_rgba(base_surface, stop_color, band_alpha);

        if dragged || hovered {
            let overlay = if is_dark {
                gdk::RGBA::new(1.0, 1.0, 1.0, if dragged { 0.24 } else { 0.14 })
            } else {
                gdk::RGBA::new(0.0, 0.0, 0.0, if dragged { 0.14 } else { 0.08 })
            };
            snapshot.push_rounded_clip(&pill_rr);
            snapshot.append_color(&overlay, &pill_rect);
            snapshot.pop();
            effective_bg = lerp_rgba(
                effective_bg,
                gdk::RGBA::new(overlay.red(), overlay.green(), overlay.blue(), 1.0),
                overlay.alpha(),
            );
        }

        let text_color =
            contrasting_text_color(effective_bg, if dragged || hovered { 1.0 } else { 0.95 });

        let layout = self.create_pango_layout(Some(text));
        let mut font_desc = pango::FontDescription::new();
        font_desc.set_weight(pango::Weight::Bold);
        font_desc.set_size(9 * pango::SCALE);
        layout.set_font_description(Some(&font_desc));
        let (tw, th) = layout.pixel_size();
        let tx = x + (width - tw as f32) * 0.5;
        let ty = y + (height - th as f32) * 0.5;

        snapshot.save();
        snapshot.translate(&graphene::Point::new(tx, ty));
        snapshot.append_layout(&layout, &text_color);
        snapshot.restore();
    }
}
