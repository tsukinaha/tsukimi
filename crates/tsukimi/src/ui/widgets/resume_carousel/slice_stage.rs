use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        HashMap,
        HashSet,
    },
    sync::LazyLock,
};

use gettextrs::gettext;
use gtk::{
    gdk,
    gio,
    glib,
    graphene,
    gsk,
    pango,
    prelude::*,
    subclass::prelude::*,
};

use crate::{
    client::picture_source::PictureSource,
    ui::{
        provider::tu_item::{
            TuItem,
            item_type::EPISODE,
        },
        widgets::{
            image_paintable::paintable_from_source,
            tu_item::{
                CardOptions,
                CardShape,
                select_backdrop_picture_source,
                select_picture_source,
            },
        },
    },
    utils::spawn,
};

pub const MAX_CAROUSEL_SLIDES: usize = 6;

const MIN_HEIGHT: i32 = 460;
const DEFAULT_HEIGHT: i32 = 540;
const MAX_HEIGHT: i32 = 620;
const MAX_SLANT_PX: f32 = 200.0;

// Critically-damped spring for slice width transitions.
const WIDTH_STIFFNESS: f64 = 220.0;
const WIDTH_DAMPING: f64 = 29.7;
const VISUAL_RATE: f64 = 7.5;
const HUD_RISE_PX: f32 = 10.0;
const HUD_FADE_IN_SECS: f64 = 0.28;
const HUD_FADE_OUT_SECS: f64 = 0.22;
const IMAGE_FADE_RATE: f64 = 7.0;
const PAGE_TRANS_SECS: f64 = 0.34;
const PAGE_SLIDE_PX: f32 = 72.0;
const DOT_ACTIVE_W: f32 = 22.0;
const DOT_IDLE_W: f32 = 6.0;
const DOT_HEIGHT: f32 = 6.0;
const DOT_GAP: f32 = 8.0;
const DOTS_BOTTOM_MARGIN: f32 = 11.0;
const DOTS_HIT_PAD_X: f32 = 10.0;
const DOTS_HIT_HEIGHT: f32 = 28.0;
const SCROLL_PAGE_THRESHOLD: f64 = 0.6;
const SCROLL_PAGE_COOLDOWN_US: i64 = 320_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DotsHit {
    Page(usize),
    Strip,
}

static CAROUSEL_IMAGE_SEMAPHORE: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(4));

#[derive(Clone)]
struct SliceState {
    item: TuItem,
    /// Current animated normalized width fraction in [0, 1].
    frac: f64,
    frac_vel: f64,
    /// Animated active emphasis in [0, 1].
    active_t: f64,
    /// Animated hover emphasis in [0, 1].
    hover_t: f64,
    /// Artwork texture/paintable once loaded.
    paintable: Option<gdk::Paintable>,
    /// Fade-in alpha in [0, 1] once paintable arrives.
    image_alpha: f64,
    cancellable: Option<gio::Cancellable>,
}

impl SliceState {
    fn new(item: TuItem, initial_frac: f64, is_active: bool) -> Self {
        Self {
            item,
            frac: initial_frac,
            frac_vel: 0.0,
            active_t: if is_active { 1.0 } else { 0.0 },
            hover_t: 0.0,
            paintable: None,
            image_alpha: 0.0,
            cancellable: None,
        }
    }

    fn cancel_load(&mut self) {
        if let Some(c) = self.cancellable.take() {
            c.cancel();
        }
    }
}

#[derive(Clone, Copy)]
struct SliceQuad {
    top_l: f32,
    top_r: f32,
    bot_l: f32,
    bot_r: f32,
}

impl SliceQuad {
    fn path(&self, h: f32, right_overlap: f32) -> gsk::Path {
        let builder = gsk::PathBuilder::new();
        builder.move_to(self.top_l, 0.0);
        builder.line_to(self.top_r + right_overlap, 0.0);
        builder.line_to(self.bot_r + right_overlap, h);
        builder.line_to(self.bot_l, h);
        builder.close();
        builder.to_path()
    }
}

fn target_fractions(count: usize, active: usize, focused: bool) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![1.0];
    }

    let base_active = if focused {
        match count {
            2 => 0.76,
            3 => 0.67,
            4 => 0.60,
            5 => 0.55,
            _ => 0.51,
        }
    } else {
        match count {
            2 => 0.68,
            3 => 0.58,
            4 => 0.50,
            5 => 0.46,
            _ => 0.42,
        }
    };

    let collapsed_count = (count - 1) as f64;
    let base_collapsed = (1.0 - base_active) / collapsed_count;

    let mut out = vec![base_collapsed; count];
    if active < count {
        out[active] = base_active;
    }

    out
}

fn compute_slant(w: f32, h: f32, count: usize) -> f32 {
    if count <= 1 || w <= 1.0 || h <= 1.0 {
        return 0.0;
    }
    let avg_w = w / count as f32;
    (h * 0.24).min(avg_w * 0.72).clamp(0.0, MAX_SLANT_PX)
}

fn compute_quads(w: f32, h: f32, fracs: &[f64]) -> Vec<SliceQuad> {
    let n = fracs.len();
    if n == 0 {
        return Vec::new();
    }
    let total: f64 = fracs.iter().sum();
    let scale = if total > 1e-6 { w as f64 / total } else { 0.0 };
    let half_s = compute_slant(w, h, n) * 0.5;

    let mut edges_top = Vec::with_capacity(n + 1);
    let mut edges_bot = Vec::with_capacity(n + 1);
    edges_top.push(0.0_f32);
    edges_bot.push(0.0_f32);

    let mut acc = 0.0_f64;
    for (idx, frac) in fracs.iter().enumerate() {
        acc += frac * scale;
        if idx + 1 < n {
            let x = (acc as f32).clamp(0.0, w);
            // Taper slant near outer edges so slices stay within bounds.
            let local_half = half_s.min(x).min(w - x);
            let prev_top = *edges_top.last().unwrap_or(&0.0);
            let prev_bot = *edges_bot.last().unwrap_or(&0.0);
            edges_top.push((x + local_half).clamp(prev_top, w));
            edges_bot.push((x - local_half).clamp(prev_bot, w));
        } else {
            edges_top.push(w);
            edges_bot.push(w);
        }
    }

    (0..n)
        .map(|i| SliceQuad {
            top_l: edges_top[i],
            top_r: edges_top[i + 1],
            bot_l: edges_bot[i],
            bot_r: edges_bot[i + 1],
        })
        .collect()
}

fn select_carousel_image(item: &TuItem) -> Option<PictureSource> {
    select_backdrop_picture_source(item).or_else(|| {
        select_picture_source(
            item,
            CardOptions {
                shape: CardShape::Backdrop,
                prefer_thumb: true,
                ..Default::default()
            },
        )
    })
}

fn collapsed_title_text(item: &TuItem) -> String {
    if item.item_type() == EPISODE {
        item.series_name().unwrap_or_else(|| item.name())
    } else {
        item.name()
    }
}

#[derive(Clone, Copy)]
struct RibbonGeom {
    top_l: f32,
    bot_l: f32,
    ry: f32,
    rh: f32,
    text_x: f32,
    text_y: f32,
}

fn compute_ribbon_geom(w: f32, h: f32, n: usize, label_w: f32, label_h: f32) -> RibbonGeom {
    let rh = label_h + 12.0;
    let ry = 64.0_f32;
    let slope = if n > 1 && h > 1.0 {
        (compute_slant(w, h, n) / h).max(0.24)
    } else {
        0.24
    };
    let skew = (rh * slope).max(11.0);
    let pad_l = 16.0_f32;
    let pad_r = 22.0_f32;
    let total_w = skew + pad_l + label_w + pad_r;
    let bot_l = (w - total_w).max(0.0);
    let top_l = (bot_l + skew).min(w);
    let text_x = top_l + pad_l;
    let text_y = ry + (rh - label_h) * 0.5;
    RibbonGeom {
        top_l,
        bot_l,
        ry,
        rh,
        text_x,
        text_y,
    }
}

#[derive(Clone)]
struct DotsGeom {
    cy: f32,
    left: f32,
    right: f32,
    dots: Vec<(f32, f32)>,
}

fn compute_dots_geom(w: f32, h: f32, page_count: usize, weights: &[f64]) -> Option<DotsGeom> {
    if page_count <= 1 || w <= 1.0 || h <= DOTS_HIT_HEIGHT {
        return None;
    }

    let mut widths = Vec::with_capacity(page_count);
    let mut total_w = 0.0_f32;
    for i in 0..page_count {
        let weight = weights.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
        let dw = DOT_IDLE_W + (DOT_ACTIVE_W - DOT_IDLE_W) * weight;
        widths.push(dw);
        total_w += dw;
    }
    total_w += (page_count.saturating_sub(1) as f32) * DOT_GAP;

    let start_x = (w - total_w) * 0.5;
    let mut dots = Vec::with_capacity(page_count);
    let mut cur_x = start_x;
    for dw in widths {
        dots.push((cur_x, dw));
        cur_x += dw + DOT_GAP;
    }

    Some(DotsGeom {
        cy: h - DOTS_BOTTOM_MARGIN,
        left: start_x - DOTS_HIT_PAD_X,
        right: start_x + total_w + DOTS_HIT_PAD_X,
        dots,
    })
}

fn hit_test_dots(mx: f32, my: f32, h: f32, geom: &DotsGeom) -> Option<DotsHit> {
    if my < h - DOTS_HIT_HEIGHT || my > h || mx < geom.left || mx > geom.right {
        return None;
    }
    let half_gap = DOT_GAP * 0.5;
    for (idx, &(dx, dw)) in geom.dots.iter().enumerate() {
        if mx >= dx - half_gap && mx <= dx + dw + half_gap {
            return Some(DotsHit::Page(idx));
        }
    }
    Some(DotsHit::Strip)
}

fn draw_cover_paintable(
    snapshot: &gtk::Snapshot, paintable: &gdk::Paintable, target_rect: &graphene::Rect, zoom: f32,
    parallax_x: f32,
) {
    let iw = paintable.intrinsic_width() as f32;
    let ih = paintable.intrinsic_height() as f32;
    let tw = target_rect.width();
    let th = target_rect.height();
    if tw <= 1.0 || th <= 1.0 {
        return;
    }

    let (draw_w, draw_h) = if iw > 0.0 && ih > 0.0 {
        let scale = (tw / iw).max(th / ih) * zoom;
        (iw * scale, ih * scale)
    } else {
        (tw * zoom, th * zoom)
    };

    let cx = target_rect.x() + tw * 0.5 + parallax_x;
    let cy = target_rect.y() + th * 0.5;
    let x = cx - draw_w * 0.5;
    let y = cy - draw_h * 0.5;

    snapshot.save();
    snapshot.translate(&graphene::Point::new(x, y));
    paintable.snapshot(snapshot, draw_w as f64, draw_h as f64);
    snapshot.restore();
}

mod imp {
    use std::sync::OnceLock;

    use glib::subclass::Signal;

    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::ResumeSliceStage)]
    pub struct ResumeSliceStage {
        #[property(get, set = Self::set_hud, explicit_notify, nullable)]
        pub hud: RefCell<Option<gtk::Widget>>,
        #[property(get, set = Self::set_logo, explicit_notify, nullable)]
        pub logo: RefCell<Option<gtk::Widget>>,
        #[property(get, set = Self::set_active_index, explicit_notify, default = 0)]
        pub active_index: Cell<u32>,

        pub(super) slices: RefCell<Vec<SliceState>>,
        pub(super) backdrop_cache: RefCell<HashMap<String, gdk::Paintable>>,
        pub(super) preload_cancellables: RefCell<Vec<gio::Cancellable>>,
        pub(super) preload_generation: Cell<u64>,
        pub hovered_index: Cell<Option<usize>>,
        pub last_hover_switch_us: Cell<i64>,
        pub generation: Cell<u64>,
        pub hud_progress: Cell<f64>,
        pub outgoing_progress: Cell<f64>,
        pub last_overlay_node: RefCell<Option<gsk::RenderNode>>,
        pub outgoing_overlay_node: RefCell<Option<gsk::RenderNode>>,
        pub last_stage_node: RefCell<Option<gsk::RenderNode>>,
        pub outgoing_page_node: RefCell<Option<gsk::RenderNode>>,
        pub page_trans_progress: Cell<f64>,
        pub page_trans_dir: Cell<f32>,
        pub page_count: Cell<usize>,
        pub current_page: Cell<usize>,
        pub slash_weights: RefCell<Vec<f64>>,
        pub(super) dots_hover: Cell<Option<DotsHit>>,
        pub scroll_accum_x: Cell<f64>,
        pub last_scroll_page_us: Cell<i64>,
        pub accent_probe: gtk::Box,
        pub ribbon_label: gtk::Label,
        pub dark_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub tick_id: RefCell<Option<gtk::TickCallbackId>>,
        pub last_frame_us: Cell<Option<i64>>,
    }

    impl Default for ResumeSliceStage {
        fn default() -> Self {
            let accent_probe = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            accent_probe.set_can_target(false);
            accent_probe.add_css_class("resume-carousel-accent-probe");

            let ribbon_label = gtk::Label::new(Some(&gettext("Continue Watching")));
            ribbon_label.set_can_target(false);
            ribbon_label.set_halign(gtk::Align::Start);
            ribbon_label.set_valign(gtk::Align::Center);
            ribbon_label.add_css_class("resume-carousel-ribbon-label");

            Self {
                hud: RefCell::new(None),
                logo: RefCell::new(None),
                active_index: Cell::new(0),
                slices: RefCell::new(Vec::new()),
                backdrop_cache: RefCell::new(HashMap::new()),
                preload_cancellables: RefCell::new(Vec::new()),
                preload_generation: Cell::new(0),
                hovered_index: Cell::new(None),
                last_hover_switch_us: Cell::new(0),
                generation: Cell::new(0),
                hud_progress: Cell::new(1.0),
                outgoing_progress: Cell::new(0.0),
                last_overlay_node: RefCell::new(None),
                outgoing_overlay_node: RefCell::new(None),
                last_stage_node: RefCell::new(None),
                outgoing_page_node: RefCell::new(None),
                page_trans_progress: Cell::new(0.0),
                page_trans_dir: Cell::new(1.0),
                page_count: Cell::new(1),
                current_page: Cell::new(0),
                slash_weights: RefCell::new(Vec::new()),
                dots_hover: Cell::new(None),
                scroll_accum_x: Cell::new(0.0),
                last_scroll_page_us: Cell::new(0),
                accent_probe,
                ribbon_label,
                dark_handler: RefCell::new(None),
                tick_id: RefCell::new(None),
                last_frame_us: Cell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ResumeSliceStage {
        const NAME: &'static str = "ResumeSliceStage";
        type Type = super::ResumeSliceStage;
        type ParentType = gtk::Widget;
    }

    #[glib::derived_properties]
    impl ObjectImpl for ResumeSliceStage {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.set_hexpand(true);
            obj.set_vexpand(false);
            obj.set_focusable(true);

            self.accent_probe.set_parent(&*obj);
            self.ribbon_label.set_parent(&*obj);

            let dark_handler = adw::StyleManager::default().connect_dark_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.queue_draw();
                }
            ));
            self.dark_handler.replace(Some(dark_handler));

            let motion = gtk::EventControllerMotion::new();
            motion.connect_enter(glib::clone!(
                #[weak]
                obj,
                move |_, x, y| {
                    obj.imp().update_pointer(x as f32, y as f32);
                }
            ));
            motion.connect_motion(glib::clone!(
                #[weak]
                obj,
                move |_, x, y| {
                    obj.imp().update_pointer(x as f32, y as f32);
                }
            ));
            motion.connect_leave(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    let imp = obj.imp();
                    let cleared_dots = imp.dots_hover.replace(None).is_some();
                    let cleared_slice = imp.hovered_index.replace(None).is_some();
                    if cleared_dots || cleared_slice {
                        obj.set_cursor_from_name(None);
                        if cleared_slice {
                            imp.ensure_ticking();
                        } else {
                            obj.queue_draw();
                        }
                    }
                }
            ));
            obj.add_controller(motion);

            let click = gtk::GestureClick::new();
            click.set_button(1);
            click.connect_released(glib::clone!(
                #[weak]
                obj,
                move |gesture, _, x, y| {
                    let imp = obj.imp();
                    if let Some(hit) = imp.hit_test_dots(x as f32, y as f32) {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        let page_count = imp.page_count.get();
                        let cur = imp.current_page.get();
                        if let DotsHit::Page(target) = hit
                            && target != cur
                            && target < page_count
                        {
                            obj.emit_by_name::<()>("page-requested", &[&(target as u32)]);
                        }
                        return;
                    }
                    if let Some(idx) = imp.hit_test(x as f32, y as f32) {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        if idx == imp.active_index.get() as usize {
                            obj.emit_by_name::<()>("active-clicked", &[]);
                        } else {
                            obj.set_active_index(idx as u32);
                        }
                    }
                }
            ));
            obj.add_controller(click);

            let scroll =
                gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
            scroll.connect_scroll(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |ctrl, dx, dy| {
                    let imp = obj.imp();
                    let page_count = imp.page_count.get();
                    if page_count <= 1 {
                        return glib::Propagation::Proceed;
                    }
                    let shift = ctrl.current_event().is_some_and(|e| {
                        e.modifier_state()
                            .contains(gtk::gdk::ModifierType::SHIFT_MASK)
                    });
                    let delta = if dx.abs() > dy.abs() && dx.abs() >= 0.01 {
                        dx
                    } else if shift && dy.abs() >= 0.01 {
                        dy
                    } else {
                        return glib::Propagation::Proceed;
                    };
                    let now_us = glib::monotonic_time();
                    if now_us - imp.last_scroll_page_us.get() < SCROLL_PAGE_COOLDOWN_US {
                        return glib::Propagation::Stop;
                    }
                    let accum = imp.scroll_accum_x.get() + delta;
                    if accum.abs() >= SCROLL_PAGE_THRESHOLD {
                        imp.scroll_accum_x.set(0.0);
                        imp.last_scroll_page_us.set(now_us);
                        let cur = imp.current_page.get();
                        let next = if accum > 0.0 {
                            (cur + 1) % page_count
                        } else {
                            (cur + page_count - 1) % page_count
                        };
                        obj.emit_by_name::<()>("page-requested", &[&(next as u32)]);
                    } else {
                        imp.scroll_accum_x.set(accum);
                    }
                    glib::Propagation::Stop
                }
            ));
            scroll.connect_scroll_end(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.imp().scroll_accum_x.set(0.0);
                }
            ));
            obj.add_controller(scroll);

            let key = gtk::EventControllerKey::new();
            key.connect_key_pressed(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, keyval, _, _| {
                    let imp = obj.imp();
                    let count = imp.slices.borrow().len();
                    if count == 0 {
                        return glib::Propagation::Proceed;
                    }
                    let page_count = imp.page_count.get();
                    let cur_page = imp.current_page.get();
                    match keyval {
                        gdk::Key::Left => {
                            if page_count > 1 && obj.active_index() == 0 {
                                let prev = (cur_page + page_count - 1) % page_count;
                                obj.emit_by_name::<()>("page-requested", &[&(prev as u32)]);
                            } else {
                                obj.step(-1);
                            }
                            glib::Propagation::Stop
                        }
                        gdk::Key::Right => {
                            if page_count > 1 && obj.active_index() as usize + 1 >= count {
                                let next = (cur_page + 1) % page_count;
                                obj.emit_by_name::<()>("page-requested", &[&(next as u32)]);
                            } else {
                                obj.step(1);
                            }
                            glib::Propagation::Stop
                        }
                        gdk::Key::Page_Up if page_count > 1 => {
                            let prev = (cur_page + page_count - 1) % page_count;
                            obj.emit_by_name::<()>("page-requested", &[&(prev as u32)]);
                            glib::Propagation::Stop
                        }
                        gdk::Key::Page_Down if page_count > 1 => {
                            let next = (cur_page + 1) % page_count;
                            obj.emit_by_name::<()>("page-requested", &[&(next as u32)]);
                            glib::Propagation::Stop
                        }
                        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                            obj.emit_by_name::<()>("active-clicked", &[]);
                            glib::Propagation::Stop
                        }
                        _ => glib::Propagation::Proceed,
                    }
                }
            ));
            obj.add_controller(key);
        }

        fn dispose(&self) {
            if let Some(id) = self.dark_handler.borrow_mut().take() {
                adw::StyleManager::default().disconnect(id);
            }
            if let Some(id) = self.tick_id.borrow_mut().take() {
                id.remove();
            }
            for slice in self.slices.borrow_mut().iter_mut() {
                slice.cancel_load();
            }
            for cancellable in self.preload_cancellables.borrow_mut().drain(..) {
                cancellable.cancel();
            }
            self.backdrop_cache.borrow_mut().clear();
            self.last_overlay_node.borrow_mut().take();
            self.outgoing_overlay_node.borrow_mut().take();
            self.last_stage_node.borrow_mut().take();
            self.outgoing_page_node.borrow_mut().take();
            self.accent_probe.unparent();
            self.ribbon_label.unparent();
            if let Some(hud) = self.hud.borrow_mut().take() {
                hud.unparent();
            }
            if let Some(logo) = self.logo.borrow_mut().take() {
                logo.unparent();
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("active-clicked").build(),
                    Signal::builder("slide-changed")
                        .param_types([u32::static_type()])
                        .build(),
                    Signal::builder("page-requested")
                        .param_types([u32::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for ResumeSliceStage {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let measure_child = |child: &gtk::Widget| {
                if !child.should_layout() {
                    return (0, 0);
                }
                let child_for = if for_size >= 0 {
                    let opposite = match orientation {
                        gtk::Orientation::Horizontal => gtk::Orientation::Vertical,
                        _ => gtk::Orientation::Horizontal,
                    };
                    let (min_opp, _, _, _) = child.measure(opposite, -1);
                    for_size.max(min_opp)
                } else {
                    -1
                };
                let (min, nat, _, _) = child.measure(orientation, child_for);
                (min, nat)
            };

            let _ = self.accent_probe.measure(orientation, -1);
            let _ = self.ribbon_label.measure(orientation, -1);

            let (hud_min, _) = self
                .hud
                .borrow()
                .as_ref()
                .map(measure_child)
                .unwrap_or((0, 0));
            let (logo_min, _) = self
                .logo
                .borrow()
                .as_ref()
                .map(measure_child)
                .unwrap_or((0, 0));

            match orientation {
                gtk::Orientation::Horizontal => {
                    let min_w = 320.max(hud_min).max(logo_min);
                    (min_w, 960.max(min_w), -1, -1)
                }
                gtk::Orientation::Vertical => {
                    let h = if for_size > 0 {
                        ((for_size as f32 * 0.43).round() as i32).clamp(MIN_HEIGHT, MAX_HEIGHT)
                    } else {
                        DEFAULT_HEIGHT
                    };
                    let h = h.max(hud_min).max(logo_min);
                    (h, h, -1, -1)
                }
                _ => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let hud = self.hud.borrow().clone();
            let logo = self.logo.borrow().clone();
            if hud.is_none() && logo.is_none() {
                return;
            }
            let w = width as f32;
            let h = height as f32;
            if w <= 1.0 || h <= 1.0 {
                return;
            }

            let slices = self.slices.borrow();
            if slices.is_empty() {
                return;
            }

            let n = slices.len();
            let (lbl_min_w, lbl_nat_w, _, _) =
                self.ribbon_label.measure(gtk::Orientation::Horizontal, -1);
            let lbl_w = lbl_nat_w.max(lbl_min_w);
            let (lbl_min_h, lbl_nat_h, _, _) =
                self.ribbon_label.measure(gtk::Orientation::Vertical, lbl_w);
            let lbl_h = lbl_nat_h.max(lbl_min_h);
            let geom = compute_ribbon_geom(w, h, n, lbl_w as f32, lbl_h as f32);
            let ribbon_transform =
                gsk::Transform::new().translate(&graphene::Point::new(geom.text_x, geom.text_y));
            self.ribbon_label
                .allocate(lbl_w, lbl_h, baseline, Some(ribbon_transform));

            let active = (self.active_index.get() as usize).min(n - 1);
            let fracs: Vec<f64> = slices.iter().map(|s| s.frac).collect();
            let quads = compute_quads(w, h, &fracs);
            let quad = quads[active];

            if let Some(logo) = logo
                && logo.should_layout()
            {
                let logo_y = 64.0_f32;
                let t_top = (logo_y / h).clamp(0.0, 1.0);
                let edge_l = quad.top_l * (1.0 - t_top) + quad.bot_l * t_top;
                let edge_r = quad.top_r * (1.0 - t_top) + quad.bot_r * t_top;
                let max_w = (edge_r - edge_l - 64.0).max(1.0);
                let (min_w, nat_w, _, _) = logo.measure(gtk::Orientation::Horizontal, -1);
                let logo_w = (nat_w as f32).min(max_w).round().max(min_w as f32) as i32;
                let (min_h, nat_h, _, _) = logo.measure(gtk::Orientation::Vertical, logo_w);
                let logo_h = nat_h.min((height / 3).max(min_h)).max(min_h);
                let logo_x = (edge_l + 32.0).clamp(16.0, (w - logo_w as f32 - 16.0).max(16.0));
                let transform =
                    gsk::Transform::new().translate(&graphene::Point::new(logo_x, logo_y));
                logo.allocate(logo_w, logo_h, baseline, Some(transform));
            }

            if let Some(hud) = hud
                && hud.should_layout()
            {
                let pad_x = 32.0_f32;
                let pad_bottom = 36.0_f32;
                let safe_left = quad.bot_l.max(0.0) + pad_x;
                let safe_right = quad.bot_r.min(w) - 24.0;
                let max_hud_w: f32 = if self.hovered_index.get().is_some() {
                    720.0
                } else {
                    600.0
                };
                let (min_w, _, _, _) = hud.measure(gtk::Orientation::Horizontal, -1);
                let avail_w =
                    (safe_right - safe_left).clamp(min_w as f32, max_hud_w.max(min_w as f32));
                let hud_w = (avail_w.round() as i32).max(min_w);
                let (min_h, nat_h, _, _) = hud.measure(gtk::Orientation::Vertical, hud_w);
                let hud_h = nat_h.min((height - 68).max(min_h)).max(min_h);
                let hud_x = safe_left.clamp(12.0, (w - hud_w as f32 - 12.0).max(12.0));
                let hud_y = (h - pad_bottom - hud_h as f32).max(56.0);

                let transform =
                    gsk::Transform::new().translate(&graphene::Point::new(hud_x, hud_y));
                hud.allocate(hud_w, hud_h, baseline, Some(transform));
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            if w <= 1.0 || h <= 1.0 {
                return;
            }

            let slices = self.slices.borrow();
            if slices.is_empty() {
                return;
            }

            let n = slices.len();
            let fracs: Vec<f64> = slices.iter().map(|s| s.frac).collect();
            let quads = compute_quads(w, h, &fracs);

            let is_dark = adw::StyleManager::default().is_dark();
            let scrim_rgb = if is_dark {
                (0.02_f32, 0.02_f32, 0.04_f32)
            } else {
                (0.98_f32, 0.98_f32, 0.99_f32)
            };

            let outer_bounds = graphene::Rect::new(0.0, 0.0, w, h);

            // Render all diagonal slices into a borderless full-bleed canvas,
            // then dissolve the bottom edge seamlessly into the page background
            // (matching ItemPage's FadedBackdrop).
            let stage_snap = gtk::Snapshot::new();
            stage_snap.push_clip(&outer_bounds);

            for (i, slice) in slices.iter().enumerate() {
                let quad = quads[i];
                let min_x = quad.top_l.min(quad.bot_l);
                let max_x = quad.top_r.max(quad.bot_r);
                let span_w = max_x - min_x;
                if span_w <= 0.5 {
                    continue;
                }
                let active_t = slice.active_t as f32;
                let hover_t = slice.hover_t as f32;

                let src = gtk::Snapshot::new();

                // Subtle placeholder gradient per slice before artwork arrives.
                let placeholder_rect = graphene::Rect::new(min_x, 0.0, span_w + 1.0, h);
                let shade = if is_dark {
                    0.11 + (i as f32 * 0.02)
                } else {
                    0.86 - (i as f32 * 0.02)
                };
                src.append_linear_gradient(
                    &placeholder_rect,
                    &graphene::Point::new(min_x, 0.0),
                    &graphene::Point::new(max_x, h),
                    &[
                        gsk::ColorStop::new(
                            0.0,
                            gdk::RGBA::new(shade + 0.04, shade + 0.04, shade + 0.06, 1.0),
                        ),
                        gsk::ColorStop::new(1.0, gdk::RGBA::new(shade, shade, shade + 0.02, 1.0)),
                    ],
                );

                // Cover-fit artwork with horizontal parallax & subtle zoom on hover/collapse.
                if let Some(paintable) = slice.paintable.as_ref() {
                    let virtual_w = span_w.max(w * 0.56);
                    let slice_center = (quad.top_l + quad.top_r + quad.bot_l + quad.bot_r) * 0.25;
                    let art_rect =
                        graphene::Rect::new(slice_center - virtual_w * 0.5, 0.0, virtual_w, h);
                    let zoom = 1.04 - 0.03 * active_t + 0.018 * hover_t;
                    let parallax = ((slice_center / w) - 0.5) * -28.0 * (1.0 - active_t);

                    let alpha = slice.image_alpha;
                    if alpha < 0.999 {
                        src.push_opacity(alpha);
                    }
                    draw_cover_paintable(&src, paintable, &art_rect, zoom, parallax);
                    if alpha < 0.999 {
                        src.pop();
                    }
                }

                // Directional vignette on collapsed slices: keep upper artwork vivid,
                // adapt bottom veil to dark or light theme for crisp title readability.
                let collapsed_vis = (1.0 - active_t).clamp(0.0, 1.0);
                if collapsed_vis > 0.005 {
                    let top_dim =
                        collapsed_vis * (if is_dark { 0.16 } else { 0.08 } - 0.06 * hover_t);
                    let mid_dim =
                        collapsed_vis * (if is_dark { 0.24 } else { 0.18 } - 0.10 * hover_t);
                    let bot_dim =
                        collapsed_vis * (if is_dark { 0.68 } else { 0.80 } - 0.16 * hover_t);
                    src.append_linear_gradient(
                        &placeholder_rect,
                        &graphene::Point::new(min_x, 0.0),
                        &graphene::Point::new(min_x, h),
                        &[
                            gsk::ColorStop::new(
                                0.00,
                                gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, top_dim),
                            ),
                            gsk::ColorStop::new(
                                0.50,
                                gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, mid_dim),
                            ),
                            gsk::ColorStop::new(
                                1.00,
                                gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, bot_dim),
                            ),
                        ],
                    );
                }

                // Soft feathered depth shadow along the overlapping left diagonal edge.
                if i > 0 && quad.top_l > 1.0 && quad.bot_l < w - 1.0 {
                    let dx = quad.bot_l - quad.top_l;
                    let dy = h;
                    let len = dx.hypot(dy);
                    if len > 1.0 {
                        let nx = dy / len;
                        let ny = -dx / len;
                        let edge_vis = (quad.top_l / 32.0).clamp(0.0, 1.0);
                        let shadow_w = 24.0_f32;
                        let shadow_peak = if is_dark { 0.40 } else { 0.24 };
                        src.append_linear_gradient(
                            &placeholder_rect,
                            &graphene::Point::new(quad.top_l, 0.0),
                            &graphene::Point::new(quad.top_l + nx * shadow_w, ny * shadow_w),
                            &[
                                gsk::ColorStop::new(
                                    0.0,
                                    gdk::RGBA::new(0.0, 0.0, 0.0, shadow_peak * edge_vis),
                                ),
                                gsk::ColorStop::new(
                                    0.45,
                                    gdk::RGBA::new(0.0, 0.0, 0.0, shadow_peak * 0.35 * edge_vis),
                                ),
                                gsk::ColorStop::new(1.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)),
                            ],
                        );
                    }
                }

                // Subtle readability gradient behind the active poster + HUD, kept light
                // and lifting further on hover so highlighted artwork stays vivid.
                if active_t > 0.01 {
                    let scrim_alpha = active_t * (1.0 - 0.35 * hover_t);
                    let mid_a = if is_dark { 0.20 } else { 0.26 };
                    let bot_a = if is_dark { 0.56 } else { 0.66 };
                    let side_a = if is_dark { 0.28 } else { 0.34 };
                    src.append_linear_gradient(
                        &placeholder_rect,
                        &graphene::Point::new(min_x, h * 0.44),
                        &graphene::Point::new(min_x, h),
                        &[
                            gsk::ColorStop::new(
                                0.00,
                                gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, 0.00),
                            ),
                            gsk::ColorStop::new(
                                0.55,
                                gdk::RGBA::new(
                                    scrim_rgb.0,
                                    scrim_rgb.1,
                                    scrim_rgb.2,
                                    mid_a * scrim_alpha,
                                ),
                            ),
                            gsk::ColorStop::new(
                                1.00,
                                gdk::RGBA::new(
                                    scrim_rgb.0,
                                    scrim_rgb.1,
                                    scrim_rgb.2,
                                    bot_a * scrim_alpha,
                                ),
                            ),
                        ],
                    );
                    src.append_linear_gradient(
                        &placeholder_rect,
                        &graphene::Point::new(min_x, h * 0.72),
                        &graphene::Point::new(min_x + span_w * 0.56, h * 0.72),
                        &[
                            gsk::ColorStop::new(
                                0.0,
                                gdk::RGBA::new(
                                    scrim_rgb.0,
                                    scrim_rgb.1,
                                    scrim_rgb.2,
                                    side_a * scrim_alpha,
                                ),
                            ),
                            gsk::ColorStop::new(
                                0.55,
                                gdk::RGBA::new(
                                    scrim_rgb.0,
                                    scrim_rgb.1,
                                    scrim_rgb.2,
                                    side_a * 0.40 * scrim_alpha,
                                ),
                            ),
                            gsk::ColorStop::new(
                                1.0,
                                gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, 0.0),
                            ),
                        ],
                    );
                }

                // Clean show/movie title on collapsed slices, fading smoothly as slivers narrow.
                if collapsed_vis > 0.08 && (quad.bot_r - quad.bot_l) > 54.0 {
                    let title_text = collapsed_title_text(&slice.item);
                    if !title_text.trim().is_empty() {
                        let title_layout = obj.create_pango_layout(Some(&title_text));
                        let mut title_font = pango::FontDescription::new();
                        title_font.set_weight(pango::Weight::Bold);
                        title_font.set_size(11 * pango::SCALE);
                        title_layout.set_font_description(Some(&title_font));
                        title_layout.set_ellipsize(pango::EllipsizeMode::End);
                        title_layout.set_single_paragraph_mode(true);
                        let (_, th) = title_layout.pixel_size();

                        let title_y = h * 0.74 - th as f32 * 0.5;
                        let t_y = ((title_y + th as f32) / h).clamp(0.0, 1.0);
                        let edge_l = quad.top_l * (1.0 - t_y) + quad.bot_l * t_y;
                        let edge_r = quad.top_r * (1.0 - t_y) + quad.bot_r * t_y;
                        let inner_x = edge_l + 16.0;
                        let avail_w = (edge_r - inner_x - 14.0).max(0.0);
                        let width_vis = ((avail_w - 56.0) / 40.0).clamp(0.0, 1.0);

                        if width_vis > 0.02 {
                            let opacity = collapsed_vis as f64
                                * width_vis as f64
                                * (0.86 + 0.14 * hover_t as f64);
                            let (shadow_rgba, text_rgba) = if is_dark {
                                (
                                    gdk::RGBA::new(0.0, 0.0, 0.0, 0.65),
                                    gdk::RGBA::new(1.0, 1.0, 1.0, 0.95),
                                )
                            } else {
                                (
                                    gdk::RGBA::new(1.0, 1.0, 1.0, 0.65),
                                    gdk::RGBA::new(0.08, 0.08, 0.11, 0.92),
                                )
                            };
                            title_layout.set_width((avail_w * pango::SCALE as f32) as i32);
                            src.push_opacity(opacity);
                            src.save();
                            src.translate(&graphene::Point::new(inner_x, title_y + 1.0));
                            src.append_layout(&title_layout, &shadow_rgba);
                            src.restore();
                            src.save();
                            src.translate(&graphene::Point::new(inner_x, title_y));
                            src.append_layout(&title_layout, &text_rgba);
                            src.restore();
                            src.pop();
                        }
                    }
                }

                let Some(src_node) = src.to_node() else {
                    continue;
                };

                if n == 1 {
                    stage_snap.append_node(src_node);
                } else {
                    let overlap = if i + 1 < n { 1.0 } else { 0.0 };
                    let mask = gtk::Snapshot::new();
                    let path = quad.path(h, overlap);
                    mask.append_fill(&path, gsk::FillRule::Winding, &gdk::RGBA::WHITE);
                    if let Some(mask_node) = mask.to_node() {
                        stage_snap.append_node(gsk::MaskNode::new(
                            src_node,
                            mask_node,
                            gsk::MaskMode::Alpha,
                        ));
                    }
                }
            }

            // Top scrim for seamless floating headerbar legibility in both light and dark themes.
            let top_scrim_h = 88.0_f32.min(h * 0.28);
            let top_scrim_rect = graphene::Rect::new(0.0, 0.0, w, top_scrim_h);
            let (top_a0, top_a1) = if is_dark { (0.42, 0.14) } else { (0.46, 0.16) };
            stage_snap.append_linear_gradient(
                &top_scrim_rect,
                &graphene::Point::new(0.0, 0.0),
                &graphene::Point::new(0.0, top_scrim_h),
                &[
                    gsk::ColorStop::new(
                        0.00,
                        gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, top_a0),
                    ),
                    gsk::ColorStop::new(
                        0.55,
                        gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, top_a1),
                    ),
                    gsk::ColorStop::new(
                        1.00,
                        gdk::RGBA::new(scrim_rgb.0, scrim_rgb.1, scrim_rgb.2, 0.00),
                    ),
                ],
            );

            stage_snap.pop(); // outer_bounds clip

            if let Some(stage_node) = stage_snap.to_node() {
                let fade_mask = gtk::Snapshot::new();
                let fade_stops = [
                    gsk::ColorStop::new(0.00, gdk::RGBA::new(1.0, 1.0, 1.0, 0.98)),
                    gsk::ColorStop::new(0.48, gdk::RGBA::new(1.0, 1.0, 1.0, 0.94)),
                    gsk::ColorStop::new(0.68, gdk::RGBA::new(1.0, 1.0, 1.0, 0.64)),
                    gsk::ColorStop::new(0.84, gdk::RGBA::new(1.0, 1.0, 1.0, 0.26)),
                    gsk::ColorStop::new(0.94, gdk::RGBA::new(1.0, 1.0, 1.0, 0.06)),
                    gsk::ColorStop::new(1.00, gdk::RGBA::new(1.0, 1.0, 1.0, 0.00)),
                ];
                fade_mask.append_linear_gradient(
                    &outer_bounds,
                    &graphene::Point::new(0.0, 0.0),
                    &graphene::Point::new(0.0, h),
                    &fade_stops,
                );
                let faded_stage = if let Some(fade_mask_node) = fade_mask.to_node() {
                    gsk::MaskNode::new(stage_node, fade_mask_node, gsk::MaskMode::Alpha).upcast()
                } else {
                    stage_node
                };
                self.last_stage_node.replace(Some(faded_stage.clone()));

                let trans_rem = self.page_trans_progress.get().clamp(0.0, 1.0);
                if trans_rem > 0.001
                    && let Some(out_page) = self.outgoing_page_node.borrow().as_ref()
                {
                    let p = 1.0 - trans_rem;
                    let eased = 1.0 - (1.0 - p).powi(3);
                    let dir = self.page_trans_dir.get();

                    snapshot.push_clip(&outer_bounds);

                    let out_alpha = (1.0 - eased).clamp(0.0, 1.0);
                    let out_dx = -dir * PAGE_SLIDE_PX * eased as f32;
                    if out_alpha > 0.001 {
                        snapshot.save();
                        snapshot.push_opacity(out_alpha);
                        snapshot.translate(&graphene::Point::new(out_dx, 0.0));
                        snapshot.append_node(out_page.clone());
                        snapshot.pop();
                        snapshot.restore();
                    }

                    let in_alpha = eased.clamp(0.0, 1.0);
                    let in_dx = dir * PAGE_SLIDE_PX * (1.0 - eased as f32);
                    if in_alpha > 0.001 {
                        snapshot.save();
                        snapshot.push_opacity(in_alpha);
                        snapshot.translate(&graphene::Point::new(in_dx, 0.0));
                        snapshot.append_node(faded_stage);
                        snapshot.pop();
                        snapshot.restore();
                    }

                    snapshot.pop();
                } else {
                    snapshot.append_node(faded_stage);
                }
            }

            // Top-right slanted accent ribbon ("Continue Watching") flush to the right edge.
            let accent = self.accent_probe.color();
            {
                let lbl_w = self.ribbon_label.width().max(1) as f32;
                let lbl_h = self.ribbon_label.height().max(1) as f32;
                let geom = compute_ribbon_geom(w, h, n, lbl_w, lbl_h);

                let ribbon_path = |dy: f32| {
                    let b = gsk::PathBuilder::new();
                    b.move_to(geom.top_l, geom.ry + dy);
                    b.line_to(w, geom.ry + dy);
                    b.line_to(w, geom.ry + geom.rh + dy);
                    b.line_to(geom.bot_l, geom.ry + geom.rh + dy);
                    b.close();
                    b.to_path()
                };

                let shadow_alpha = if is_dark { 0.36 } else { 0.20 };
                snapshot.append_fill(
                    &ribbon_path(3.0),
                    gsk::FillRule::Winding,
                    &gdk::RGBA::new(0.0, 0.0, 0.0, shadow_alpha),
                );
                snapshot.append_fill(&ribbon_path(0.0), gsk::FillRule::Winding, &accent);
                if is_dark {
                    let edge_stroke = gsk::Stroke::new(1.0);
                    let edge_path = {
                        let b = gsk::PathBuilder::new();
                        b.move_to(geom.bot_l + 0.5, geom.ry + geom.rh - 0.5);
                        b.line_to(geom.top_l + 0.5, geom.ry + 0.5);
                        b.line_to(w, geom.ry + 0.5);
                        b.to_path()
                    };
                    snapshot.append_stroke(
                        &edge_path,
                        &edge_stroke,
                        &gdk::RGBA::new(1.0, 1.0, 1.0, 0.16),
                    );
                }
                obj.snapshot_child(&self.ribbon_label, snapshot);
            }

            // Minimal centered page indicator dots in the dissolved bottom margin.
            {
                let weights = self.slash_weights.borrow();
                if let Some(dots_geom) = compute_dots_geom(w, h, self.page_count.get(), &weights) {
                    let hovered = self.dots_hover.get();
                    let active_rgba = if is_dark {
                        gdk::RGBA::new(
                            (accent.red() * 0.65 + 0.35).min(1.0),
                            (accent.green() * 0.65 + 0.35).min(1.0),
                            (accent.blue() * 0.65 + 0.35).min(1.0),
                            0.95,
                        )
                    } else {
                        accent
                    };
                    let idle_rgba = if is_dark {
                        gdk::RGBA::new(1.0, 1.0, 1.0, 0.30)
                    } else {
                        gdk::RGBA::new(0.08, 0.08, 0.12, 0.22)
                    };
                    let hover_rgba = if is_dark {
                        gdk::RGBA::new(1.0, 1.0, 1.0, 0.62)
                    } else {
                        gdk::RGBA::new(0.08, 0.08, 0.12, 0.48)
                    };

                    let radius = DOT_HEIGHT * 0.5;
                    for (idx, &(dx, dw)) in dots_geom.dots.iter().enumerate() {
                        let w_act = weights.get(idx).copied().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
                        let base = if hovered == Some(DotsHit::Page(idx)) {
                            hover_rgba
                        } else {
                            idle_rgba
                        };
                        let rgba = gdk::RGBA::new(
                            base.red() + (active_rgba.red() - base.red()) * w_act,
                            base.green() + (active_rgba.green() - base.green()) * w_act,
                            base.blue() + (active_rgba.blue() - base.blue()) * w_act,
                            base.alpha() + (active_rgba.alpha() - base.alpha()) * w_act,
                        );
                        let rect = graphene::Rect::new(dx, dots_geom.cy - radius, dw, DOT_HEIGHT);
                        let rounded = gsk::RoundedRect::from_rect(rect, radius);
                        snapshot.push_rounded_clip(&rounded);
                        snapshot.append_color(&rgba, &rect);
                        snapshot.pop();
                    }
                }
            }

            // Capture active logo + HUD at full opacity so slice transitions can smoothly
            // crossfade the outgoing overlay out while fading the incoming overlay in.
            let overlay_snap = gtk::Snapshot::new();
            if let Some(logo) = self.logo.borrow().as_ref()
                && logo.should_layout()
            {
                obj.snapshot_child(logo, &overlay_snap);
            }
            if let Some(hud) = self.hud.borrow().as_ref() {
                obj.snapshot_child(hud, &overlay_snap);
            }
            let current_overlay = overlay_snap.to_node();
            self.last_overlay_node.replace(current_overlay.clone());

            let out_p = self.outgoing_progress.get().clamp(0.0, 1.0);
            if out_p > 0.001
                && let Some(out_node) = self.outgoing_overlay_node.borrow().as_ref()
            {
                let out_alpha = out_p * out_p * (3.0 - 2.0 * out_p);
                let out_dy = -8.0_f32 * (1.0 - out_alpha as f32);
                snapshot.save();
                snapshot.push_opacity(out_alpha);
                snapshot.translate(&graphene::Point::new(0.0, out_dy));
                snapshot.append_node(out_node.clone());
                snapshot.pop();
                snapshot.restore();
            }

            if let Some(cur_node) = current_overlay {
                let in_p = self.hud_progress.get().clamp(0.0, 1.0);
                let in_alpha = in_p * in_p * (3.0 - 2.0 * in_p);
                let rise_eased = 1.0 - (1.0 - in_p).powi(3);
                let in_dy = HUD_RISE_PX * (1.0 - rise_eased as f32);
                snapshot.save();
                if in_alpha < 0.999 {
                    snapshot.push_opacity(in_alpha);
                }
                if in_dy.abs() > 0.05 {
                    snapshot.translate(&graphene::Point::new(0.0, in_dy));
                }
                snapshot.append_node(cur_node);
                if in_alpha < 0.999 {
                    snapshot.pop();
                }
                snapshot.restore();
            }
        }
    }

    impl ResumeSliceStage {
        fn set_hud(&self, hud: Option<&gtk::Widget>) {
            if self.hud.borrow().as_ref() == hud {
                return;
            }
            if let Some(old) = self.hud.borrow_mut().take() {
                old.unparent();
            }
            if let Some(hud) = hud {
                hud.set_parent(&*self.obj());
                self.hud.replace(Some(hud.clone()));
            }
            self.obj().notify_hud();
            self.obj().queue_resize();
        }

        fn set_logo(&self, logo: Option<&gtk::Widget>) {
            if self.logo.borrow().as_ref() == logo {
                return;
            }
            if let Some(old) = self.logo.borrow_mut().take() {
                old.unparent();
            }
            if let Some(logo) = logo {
                logo.set_parent(&*self.obj());
                self.logo.replace(Some(logo.clone()));
            }
            self.obj().notify_logo();
            self.obj().queue_resize();
        }

        fn set_active_index(&self, index: u32) {
            let count = self.slices.borrow().len();
            if count == 0 {
                self.active_index.set(0);
                return;
            }
            let clamped = (index as usize).min(count - 1) as u32;
            if self.active_index.replace(clamped) != clamped {
                if let Some(prev_node) = self.last_overlay_node.borrow().clone() {
                    let cur_vis = self.hud_progress.get().clamp(0.0, 1.0);
                    if cur_vis > 0.02 {
                        self.outgoing_overlay_node.replace(Some(prev_node));
                        self.outgoing_progress.set(cur_vis);
                    }
                }
                self.hud_progress.set(0.0);
                self.obj().notify_active_index();
                self.obj().emit_by_name::<()>("slide-changed", &[&clamped]);
                self.ensure_ticking();
            }
        }

        fn hit_test(&self, mx: f32, my: f32) -> Option<usize> {
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            if w <= 1.0 || h <= 1.0 || mx < 0.0 || mx > w || my < 0.0 || my > h {
                return None;
            }
            let slices = self.slices.borrow();
            if slices.is_empty() {
                return None;
            }
            let fracs: Vec<f64> = slices.iter().map(|s| s.frac).collect();
            let quads = compute_quads(w, h, &fracs);
            let t = (my / h).clamp(0.0, 1.0);

            for (i, quad) in quads.iter().enumerate() {
                let left = quad.top_l * (1.0 - t) + quad.bot_l * t;
                let right = quad.top_r * (1.0 - t) + quad.bot_r * t;
                if mx >= left && (mx < right || i + 1 == quads.len()) {
                    return Some(i);
                }
            }
            None
        }

        fn hit_test_dots(&self, mx: f32, my: f32) -> Option<DotsHit> {
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            let weights = self.slash_weights.borrow();
            let geom = compute_dots_geom(w, h, self.page_count.get(), &weights)?;
            hit_test_dots(mx, my, h, &geom)
        }

        fn update_pointer(&self, x: f32, y: f32) {
            if let Some(hit) = self.hit_test_dots(x, y) {
                let prev = self.dots_hover.replace(Some(hit));
                let interactive = matches!(hit, DotsHit::Page(_));
                self.obj()
                    .set_cursor_from_name(if interactive { Some("pointer") } else { None });
                if prev != Some(hit) {
                    self.obj().queue_draw();
                }
                return;
            }

            if self.dots_hover.replace(None).is_some() {
                self.obj().queue_draw();
            }

            let Some(hit) = self.hit_test(x, y) else {
                return;
            };
            let prev = self.hovered_index.get();
            if prev == Some(hit) {
                return;
            }
            // Brief cooldown when gliding between sibling slivers prevents boundary flicker.
            let now_us = glib::monotonic_time();
            if prev.is_some() && now_us - self.last_hover_switch_us.get() < 110_000 {
                return;
            }
            self.last_hover_switch_us.set(now_us);
            self.hovered_index.set(Some(hit));
            self.obj().set_cursor_from_name(Some("pointer"));
            self.obj().set_active_index(hit as u32);
            self.ensure_ticking();
        }

        pub(super) fn ensure_ticking(&self) {
            if self.tick_id.borrow().is_some() {
                return;
            }
            self.last_frame_us.set(None);
            let obj = self.obj();
            let id = obj.add_tick_callback(move |widget, clock| {
                let imp = widget.imp();
                let now = clock.frame_time();
                let dt = imp
                    .last_frame_us
                    .replace(Some(now))
                    .map(|prev| ((now - prev) as f64 / 1_000_000.0).clamp(0.001, 0.05))
                    .unwrap_or(1.0 / 60.0);

                let still_moving = imp.step_physics(dt);
                widget.queue_allocate();
                widget.queue_draw();

                if still_moving {
                    glib::ControlFlow::Continue
                } else {
                    imp.tick_id.borrow_mut().take();
                    imp.last_frame_us.set(None);
                    glib::ControlFlow::Break
                }
            });
            self.tick_id.replace(Some(id));
        }

        fn step_physics(&self, dt: f64) -> bool {
            let mut slices = self.slices.borrow_mut();
            let count = slices.len();
            if count == 0 {
                return false;
            }

            let active = (self.active_index.get() as usize).min(count - 1);
            let hovered = self.hovered_index.get();
            let targets = target_fractions(count, active, hovered.is_some());
            let exp_visual = 1.0 - (-VISUAL_RATE * dt).exp();
            let exp_image = 1.0 - (-IMAGE_FADE_RATE * dt).exp();

            let mut moving = false;

            for (i, slice) in slices.iter_mut().enumerate() {
                let target_w = targets[i];
                let disp = slice.frac - target_w;
                let acc = -WIDTH_STIFFNESS * disp - WIDTH_DAMPING * slice.frac_vel;
                slice.frac_vel += acc * dt;
                slice.frac = (slice.frac + slice.frac_vel * dt).clamp(0.0, 1.0);

                if (slice.frac - target_w).abs() < 0.0004 && slice.frac_vel.abs() < 0.0008 {
                    slice.frac = target_w;
                    slice.frac_vel = 0.0;
                } else {
                    moving = true;
                }

                let target_active = if i == active { 1.0 } else { 0.0 };
                let da = target_active - slice.active_t;
                if da.abs() < 0.002 {
                    slice.active_t = target_active;
                } else {
                    slice.active_t += da * exp_visual;
                    moving = true;
                }

                let target_hover = if hovered == Some(i) { 1.0 } else { 0.0 };
                let dh = target_hover - slice.hover_t;
                if dh.abs() < 0.002 {
                    slice.hover_t = target_hover;
                } else {
                    slice.hover_t += dh * exp_visual;
                    moving = true;
                }

                if slice.paintable.is_some() && slice.image_alpha < 1.0 {
                    let di = 1.0 - slice.image_alpha;
                    if di < 0.004 {
                        slice.image_alpha = 1.0;
                    } else {
                        slice.image_alpha += di * exp_image;
                        moving = true;
                    }
                }
            }

            // Re-normalize animated fractions to sum strictly to 1.0 so right edge never jitters.
            let sum: f64 = slices.iter().map(|s| s.frac).sum();
            if sum > 1e-6 {
                for s in slices.iter_mut() {
                    s.frac /= sum;
                }
            }

            let out_p = self.outgoing_progress.get();
            if out_p > 0.0 {
                let next_out = (out_p - dt / HUD_FADE_OUT_SECS).max(0.0);
                self.outgoing_progress.set(next_out);
                if next_out > 0.001 {
                    moving = true;
                } else {
                    self.outgoing_progress.set(0.0);
                    self.outgoing_overlay_node.borrow_mut().take();
                }
            }

            let hud_p = self.hud_progress.get();
            if hud_p < 1.0 {
                let next_p = (hud_p + dt / HUD_FADE_IN_SECS).min(1.0);
                self.hud_progress.set(next_p);
                if next_p < 0.999 {
                    moving = true;
                } else {
                    self.hud_progress.set(1.0);
                }
            }

            let trans_rem = self.page_trans_progress.get();
            if trans_rem > 0.0 {
                let next_rem = (trans_rem - dt / PAGE_TRANS_SECS).max(0.0);
                self.page_trans_progress.set(next_rem);
                if next_rem > 0.001 {
                    moving = true;
                } else {
                    self.page_trans_progress.set(0.0);
                    self.outgoing_page_node.borrow_mut().take();
                }
            }

            let cur_page = self.current_page.get();
            let mut weights = self.slash_weights.borrow_mut();
            let exp_slash = 1.0 - (-12.0 * dt).exp();
            for (idx, weight) in weights.iter_mut().enumerate() {
                let target = if idx == cur_page { 1.0 } else { 0.0 };
                let diff = target - *weight;
                if diff.abs() < 0.002 {
                    *weight = target;
                } else {
                    *weight += diff * exp_slash;
                    moving = true;
                }
            }

            moving
        }
    }
}

glib::wrapper! {
    pub struct ResumeSliceStage(ObjectSubclass<imp::ResumeSliceStage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ResumeSliceStage {
    fn default() -> Self {
        Self::new()
    }
}

impl ResumeSliceStage {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_page_info(&self, current_page: usize, page_count: usize) {
        let imp = self.imp();
        let page_count = page_count.max(1);
        let current_page = current_page.min(page_count - 1);
        let prev_count = imp.page_count.replace(page_count);
        let prev_page = imp.current_page.replace(current_page);

        {
            let mut weights = imp.slash_weights.borrow_mut();
            if weights.len() != page_count {
                *weights = (0..page_count)
                    .map(|i| if i == current_page { 1.0 } else { 0.0 })
                    .collect();
            }
        }

        if prev_count != page_count || prev_page != current_page {
            imp.ensure_ticking();
            self.queue_draw();
        }
    }

    pub fn retain_cached_ids(&self, ids: &[String]) {
        let keep: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.imp()
            .backdrop_cache
            .borrow_mut()
            .retain(|id, _| keep.contains(id.as_str()));
    }

    pub fn preload_backdrops(&self, items: &[TuItem]) {
        let imp = self.imp();
        let preload_gen = imp.preload_generation.get().wrapping_add(1);
        imp.preload_generation.set(preload_gen);
        for cancellable in imp.preload_cancellables.borrow_mut().drain(..) {
            cancellable.cancel();
        }

        for item in items {
            let item_id = item.id();
            if imp.backdrop_cache.borrow().contains_key(&item_id) {
                continue;
            }
            let Some(source) = select_carousel_image(item) else {
                continue;
            };
            let cancellable = gio::Cancellable::new();
            imp.preload_cancellables
                .borrow_mut()
                .push(cancellable.clone());
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    let Ok(paintable) = paintable_from_source(
                        source,
                        None,
                        Some(cancellable),
                        &CAROUSEL_IMAGE_SEMAPHORE,
                    )
                    .await
                    else {
                        return;
                    };
                    let imp = obj.imp();
                    if imp.preload_generation.get() != preload_gen {
                        return;
                    }
                    imp.backdrop_cache.borrow_mut().insert(item_id, paintable);
                }
            ));
        }
    }

    pub fn set_items(&self, items: Vec<TuItem>) {
        self.set_items_with_transition(items, 0);
    }

    pub fn set_items_with_transition(&self, items: Vec<TuItem>, page_dir: i32) {
        let imp = self.imp();
        let capped: Vec<TuItem> = items.into_iter().take(MAX_CAROUSEL_SLIDES).collect();
        let new_ids: Vec<String> = capped.iter().map(|it| it.id()).collect();

        // Keep existing textures & smooth state when the exact same slice list refreshes.
        {
            let mut slices = imp.slices.borrow_mut();
            let same_order = slices.len() == capped.len()
                && slices
                    .iter()
                    .zip(new_ids.iter())
                    .all(|(s, id)| s.item.id() == *id);
            if same_order {
                for (slice, item) in slices.iter_mut().zip(capped) {
                    slice.item = item;
                }
                self.queue_draw();
                return;
            }
            for s in slices.iter_mut() {
                s.cancel_load();
            }
        }

        let generation = imp.generation.get().wrapping_add(1);
        imp.generation.set(generation);

        if page_dir != 0 {
            if let Some(prev_stage) = imp.last_stage_node.borrow().clone() {
                imp.outgoing_page_node.replace(Some(prev_stage));
                imp.page_trans_progress.set(1.0);
                imp.page_trans_dir
                    .set(if page_dir > 0 { 1.0 } else { -1.0 });
            }
            if let Some(prev_overlay) = imp.last_overlay_node.borrow().clone() {
                let cur_vis = imp.hud_progress.get().clamp(0.0, 1.0);
                if cur_vis > 0.02 {
                    imp.outgoing_overlay_node.replace(Some(prev_overlay));
                    imp.outgoing_progress.set(cur_vis);
                }
            }
        } else {
            imp.outgoing_page_node.borrow_mut().take();
            imp.page_trans_progress.set(0.0);
            imp.outgoing_progress.set(0.0);
            imp.outgoing_overlay_node.borrow_mut().take();
        }

        let count = capped.len();
        let active = if count == 0 || page_dir != 0 {
            0
        } else {
            (imp.active_index.get() as usize).min(count - 1)
        };
        imp.active_index.set(active as u32);
        imp.hovered_index.set(None);
        imp.hud_progress.set(0.0);

        let initial_fracs = target_fractions(count, active, false);
        let mut new_slices = Vec::with_capacity(count);
        for (i, item) in capped.into_iter().enumerate() {
            let item_id = item.id();
            let mut slice = SliceState::new(item, initial_fracs[i], i == active);
            if let Some(cached) = imp.backdrop_cache.borrow().get(&item_id).cloned() {
                slice.paintable = Some(cached);
                slice.image_alpha = 1.0;
            } else if let Some(source) = select_carousel_image(&slice.item) {
                let cancellable = gio::Cancellable::new();
                slice.cancellable = Some(cancellable.clone());
                let cache_id = item_id;
                spawn(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        let Ok(paintable) = paintable_from_source(
                            source,
                            None,
                            Some(cancellable),
                            &CAROUSEL_IMAGE_SEMAPHORE,
                        )
                        .await
                        else {
                            return;
                        };
                        let imp = obj.imp();
                        imp.backdrop_cache
                            .borrow_mut()
                            .insert(cache_id, paintable.clone());
                        if imp.generation.get() != generation {
                            return;
                        }
                        if let Some(slot) = imp.slices.borrow_mut().get_mut(i) {
                            slot.paintable = Some(paintable);
                            slot.image_alpha = 0.0;
                            slot.cancellable = None;
                        }
                        imp.ensure_ticking();
                    }
                ));
            }
            new_slices.push(slice);
        }

        imp.slices.replace(new_slices);
        self.notify_active_index();
        self.emit_by_name::<()>("slide-changed", &[&(active as u32)]);
        imp.ensure_ticking();
        self.queue_resize();
        self.queue_draw();
    }

    pub fn active_item(&self) -> Option<TuItem> {
        let slices = self.imp().slices.borrow();
        let idx = self.active_index() as usize;
        slices.get(idx).map(|s| s.item.clone())
    }

    pub fn step(&self, delta: i32) {
        let count = self.imp().slices.borrow().len();
        if count <= 1 {
            return;
        }
        let cur = self.active_index() as i32;
        let next = (cur + delta).rem_euclid(count as i32) as u32;
        if self.imp().hovered_index.get().is_some() {
            self.imp().hovered_index.set(Some(next as usize));
        }
        self.set_active_index(next);
    }

    pub fn connect_active_clicked<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "active-clicked",
            false,
            glib::closure_local!(move |obj: Self| f(&obj)),
        )
    }

    pub fn connect_slide_changed<F: Fn(&Self, u32) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "slide-changed",
            false,
            glib::closure_local!(move |obj: Self, idx: u32| f(&obj, idx)),
        )
    }

    pub fn connect_page_requested<F: Fn(&Self, u32) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "page-requested",
            false,
            glib::closure_local!(move |obj: Self, page: u32| f(&obj, page)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_centered_dots_layout_and_hit_testing() {
        assert!(compute_dots_geom(1280.0, 540.0, 1, &[1.0]).is_none());

        let geom = compute_dots_geom(1280.0, 540.0, 3, &[1.0, 0.0, 0.0]).expect("dots for 3 pages");
        let first_x = geom.dots[0].0;
        let last_end = geom.dots[2].0 + geom.dots[2].1;
        assert!(((first_x + last_end) * 0.5 - 640.0).abs() < 0.01);

        for (idx, &(dx, dw)) in geom.dots.iter().enumerate() {
            assert_eq!(
                hit_test_dots(dx + dw * 0.5, geom.cy, 540.0, &geom),
                Some(DotsHit::Page(idx))
            );
        }
        assert_eq!(hit_test_dots(640.0, 200.0, 540.0, &geom), None);

        // Morphing between pages keeps the centered strip width constant.
        let mid = compute_dots_geom(1280.0, 540.0, 3, &[0.35, 0.65, 0.0]).expect("mid-morph");
        assert!(((geom.right - geom.left) - (mid.right - mid.left)).abs() < 0.01);
    }
}
