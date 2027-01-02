use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        HashMap,
        HashSet,
    },
    ops::Range,
    rc::Rc,
    sync::OnceLock,
    time::Duration,
};

use adw::{
    CallbackAnimationTarget,
    Easing,
    TimedAnimation,
    prelude::*,
};
use gtk::{
    Adjustment,
    ScrollablePolicy,
    ScrolledWindow,
    glib::{
        self,
        signal::SignalHandlerId,
        subclass::Signal,
    },
    graphene,
    gsk,
    subclass::prelude::*,
};

use super::wedge_card::{
    CARD_HEIGHT,
    EpisodeWedgeCard,
};
use crate::client::structs::SimpleListItem;

const ROW_SPACING: i32 = 6;
const TOP_PAD: i32 = 14;
const BOTTOM_PAD: i32 = 10;
const TOP_FADE_EPSILON_PX: f64 = 0.5;
const TOP_FADE_RAMP_PX: f64 = 24.0;
const TOP_FADE_PX: f32 = 28.0;
const LEFT_REST_PAD: f64 = 24.0;
const ARC_DEPTH: f64 = 28.0;
const RIGHT_PAD: f64 = 8.0;
const BUFFER_ROWS: usize = 3;
const RECYCLE_LIMIT: usize = 48;

const INSERT_DURATION_MS: u32 = 270;
const REMOVE_DURATION_MS: u32 = 210;
const REORDER_DURATION_MS: u32 = 250;
const SCROLL_DURATION_MS: u32 = 280;

const WHEEL_DECAY: f64 = 7.2;
const WHEEL_IMPULSE_PER_NOTCH: f64 = 1050.0;
const WHEEL_MAX_VELOCITY: f64 = 9000.0;
const WHEEL_STOP_VELOCITY: f64 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum InsertOrigin {
    Top,
    Bottom,
    Middle,
    SeasonWave,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RemoveDirection {
    Top,
    Bottom,
    Right,
}

#[derive(Clone)]
struct ViewportSlot {
    card: EpisodeWedgeCard,
    y: Cell<f64>,
}

mod viewport_imp {
    use super::*;

    pub struct WedgeViewport {
        pub(super) slots: RefCell<Vec<ViewportSlot>>,
        pub(super) row_height: Cell<i32>,
        pub(super) content_height: Cell<i32>,
        pub(super) allocated_width: Cell<i32>,
        pub(super) allocated_height: Cell<i32>,
        pub(super) hadjustment: RefCell<Adjustment>,
        pub(super) vadjustment: RefCell<Adjustment>,
        pub(super) vadjustment_handler: RefCell<Option<SignalHandlerId>>,
        pub(super) hscroll_policy: Cell<ScrollablePolicy>,
        pub(super) vscroll_policy: Cell<ScrollablePolicy>,
    }

    impl Default for WedgeViewport {
        fn default() -> Self {
            Self {
                slots: RefCell::new(Vec::new()),
                row_height: Cell::new(CARD_HEIGHT),
                content_height: Cell::new(0),
                allocated_width: Cell::new(0),
                allocated_height: Cell::new(0),
                hadjustment: RefCell::new(Adjustment::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0)),
                vadjustment: RefCell::new(Adjustment::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0)),
                vadjustment_handler: RefCell::new(None),
                hscroll_policy: Cell::new(ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(ScrollablePolicy::Minimum),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WedgeViewport {
        const NAME: &'static str = "EpisodeWedgeViewport";
        type Type = super::WedgeViewport;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);
    }

    impl ObjectImpl for WedgeViewport {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
            self.obj().connect_vadjustment();
        }

        fn dispose(&self) {
            if let Some(h) = self.vadjustment_handler.borrow_mut().take() {
                self.vadjustment.borrow().disconnect(h);
            }
            for slot in self.slots.borrow_mut().drain(..) {
                slot.card.unparent();
            }
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPS: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPS.get_or_init(|| {
                vec![
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hscroll-policy"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vscroll-policy"),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "hadjustment" => {
                    let adj = value
                        .get::<Option<Adjustment>>()
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| Adjustment::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
                    *self.hadjustment.borrow_mut() = adj;
                }
                "vadjustment" => {
                    let adj = value
                        .get::<Option<Adjustment>>()
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| Adjustment::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
                    self.obj().set_vadjustment_impl(adj);
                }
                "hscroll-policy" => self.hscroll_policy.set(value.get().unwrap()),
                "vscroll-policy" => self.vscroll_policy.set(value.get().unwrap()),
                name => unreachable!("unknown property {name}"),
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "hadjustment" => self.hadjustment.borrow().to_value(),
                "vadjustment" => self.vadjustment.borrow().to_value(),
                "hscroll-policy" => self.hscroll_policy.get().to_value(),
                "vscroll-policy" => self.vscroll_policy.get().to_value(),
                name => unreachable!("unknown property {name}"),
            }
        }
    }

    impl WidgetImpl for WedgeViewport {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (120, 360, -1, -1),
                gtk::Orientation::Vertical => (120, 400, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            self.allocated_width.set(width);
            self.allocated_height.set(height);
            self.obj().update_adjustment();

            let scroll_y = self.vadjustment.borrow().value();
            let card_h = self.row_height.get();
            let half_h = (height as f64 * 0.5).max(1.0);

            for slot in self.slots.borrow().iter() {
                let rel_y = slot.y.get() - scroll_y;
                let center_y = rel_y + card_h as f64 * 0.5;
                let norm = ((center_y - half_h) / half_h).clamp(-1.3, 1.3);
                let arc_x = ARC_DEPTH * norm * norm;
                let left_x = (LEFT_REST_PAD + arc_x + slot.card.interactive_x()).max(4.0);
                let alloc_w = (width as f64 - left_x - RIGHT_PAD).max(160.0) as i32;

                slot.card.allocate(
                    alloc_w,
                    card_h,
                    -1,
                    Some(
                        gsk::Transform::new()
                            .translate(&graphene::Point::new(left_x as f32, rel_y as f32)),
                    ),
                );
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            let scroll_y = self.vadjustment.borrow().value();

            if w <= 1.0 || h <= 1.0 || scroll_y <= TOP_FADE_EPSILON_PX {
                self.parent_snapshot(snapshot);
                return;
            }

            let source_snapshot = gtk::Snapshot::new();
            self.parent_snapshot(&source_snapshot);
            let Some(source_node) = source_snapshot.to_node() else {
                return;
            };

            let strength =
                ((scroll_y - TOP_FADE_EPSILON_PX) / TOP_FADE_RAMP_PX).clamp(0.0, 1.0) as f32;
            let fade_h = (TOP_FADE_PX * strength).clamp(1.0, (h * 0.25).max(1.0));
            let fade_t = (fade_h / h).clamp(0.0, 1.0);

            let clear = gtk::gdk::RGBA::new(1.0, 1.0, 1.0, 0.0);
            let opaque = gtk::gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
            let stops_buf = [
                gsk::ColorStop::new(0.0, clear),
                gsk::ColorStop::new(fade_t, opaque),
                gsk::ColorStop::new(1.0, opaque),
            ];
            let stops: &[gsk::ColorStop] = if fade_t > 1e-4 && fade_t < 1.0 - 1e-4 {
                &stops_buf
            } else {
                &[
                    gsk::ColorStop::new(0.0, clear),
                    gsk::ColorStop::new(1.0, opaque),
                ]
            };

            let mask_snapshot = gtk::Snapshot::new();
            let bounds = graphene::Rect::new(0.0, 0.0, w, h);
            mask_snapshot.append_linear_gradient(
                &bounds,
                &graphene::Point::new(0.0, 0.0),
                &graphene::Point::new(0.0, h),
                stops,
            );
            let Some(mask_node) = mask_snapshot.to_node() else {
                snapshot.append_node(&source_node);
                return;
            };

            snapshot.append_node(gsk::MaskNode::new(
                source_node,
                mask_node,
                gsk::MaskMode::Alpha,
            ));
        }
    }

    impl ScrollableImpl for WedgeViewport {}
}

glib::wrapper! {
    pub struct WedgeViewport(ObjectSubclass<viewport_imp::WedgeViewport>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl WedgeViewport {
    fn new() -> Self {
        glib::Object::new()
    }

    fn set_vadjustment_impl(&self, adj: Adjustment) {
        let imp = self.imp();
        if let Some(h) = imp.vadjustment_handler.borrow_mut().take() {
            imp.vadjustment.borrow().disconnect(h);
        }
        *imp.vadjustment.borrow_mut() = adj;
        self.connect_vadjustment();
        self.update_adjustment();
    }

    fn connect_vadjustment(&self) {
        let imp = self.imp();
        let handler = imp.vadjustment.borrow().connect_value_changed(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| {
                obj.queue_allocate();
                obj.queue_draw();
            }
        ));
        *imp.vadjustment_handler.borrow_mut() = Some(handler);
    }

    fn set_content_height(&self, height: i32) {
        let imp = self.imp();
        if imp.content_height.replace(height.max(0)) != height.max(0) {
            self.update_adjustment();
            self.queue_allocate();
        }
    }

    fn update_adjustment(&self) {
        let imp = self.imp();
        let page = imp.allocated_height.get().max(0) as f64;
        let upper = (imp.content_height.get() as f64).max(page);
        let adj = imp.vadjustment.borrow();
        let clamped_val = adj.value().clamp(0.0, (upper - page).max(0.0));
        adj.configure(clamped_val, 0.0, upper, 36.0, (page * 0.85).max(36.0), page);
    }

    fn add_card(&self, card: &EpisodeWedgeCard, y: f64) {
        card.set_parent(self);
        self.imp().slots.borrow_mut().push(ViewportSlot {
            card: card.clone(),
            y: Cell::new(y),
        });
        self.queue_allocate();
    }

    fn move_card(&self, card: &EpisodeWedgeCard, y: f64) {
        let mut changed = false;
        for slot in self.imp().slots.borrow().iter() {
            if slot.card == *card {
                if (slot.y.get() - y).abs() > 0.01 {
                    slot.y.set(y);
                    changed = true;
                }
                break;
            }
        }
        if changed {
            self.queue_allocate();
        }
    }

    fn remove_card(&self, card: &EpisodeWedgeCard) {
        let mut slots = self.imp().slots.borrow_mut();
        if let Some(pos) = slots.iter().position(|s| s.card == *card) {
            let slot = slots.remove(pos);
            slot.card.unparent();
        }
    }
}

struct ActiveRow {
    card: EpisodeWedgeCard,
    animations: RefCell<Vec<TimedAnimation>>,
}

impl ActiveRow {
    fn new(card: EpisodeWedgeCard) -> Rc<Self> {
        Rc::new(Self {
            card,
            animations: RefCell::new(Vec::new()),
        })
    }

    fn stop_animations(&self) {
        for anim in self.animations.borrow_mut().drain(..) {
            anim.pause();
        }
    }

    fn play_insert(&self, origin: InsertOrigin, stagger_index: usize) {
        self.stop_animations();
        let (start_dx, start_dy) = match origin {
            InsertOrigin::Top => (0.0, -28.0),
            InsertOrigin::Bottom => (0.0, 28.0),
            InsertOrigin::Middle => (20.0, 0.0),
            InsertOrigin::SeasonWave => (0.0, 20.0),
        };
        self.card.set_anim_transform(start_dx, start_dy, 0.0);

        let delay_ms = ((stagger_index.min(8)) as u64) * 16;
        let card = self.card.clone();
        let anims = self.animations.clone();
        let start_fn = move || {
            let card_c = card.clone();
            let target = CallbackAnimationTarget::new(move |t| {
                let inv = 1.0 - t;
                card_c.set_anim_transform(start_dx * inv, start_dy * inv, t);
            });
            let anim = TimedAnimation::new(&card, 0.0, 1.0, INSERT_DURATION_MS, target);
            anim.set_easing(Easing::EaseOutCubic);
            anim.play();
            anims.borrow_mut().push(anim);
        };

        if delay_ms == 0 {
            start_fn();
        } else {
            glib::timeout_add_local_once(Duration::from_millis(delay_ms), start_fn);
        }
    }

    fn play_reorder(&self, from_dy: f64) {
        self.stop_animations();
        self.card.set_anim_transform(0.0, from_dy, 1.0);
        let card = self.card.clone();
        let target = CallbackAnimationTarget::new(move |t| {
            card.set_anim_transform(0.0, from_dy * (1.0 - t), 1.0);
        });
        let anim = TimedAnimation::new(&self.card, 0.0, 1.0, REORDER_DURATION_MS, target);
        anim.set_easing(Easing::EaseOutCubic);
        anim.play();
        self.animations.borrow_mut().push(anim);
    }

    fn play_remove(&self, dir: RemoveDirection) {
        self.stop_animations();
        self.card.set_sensitive(false);
        let (end_dx, end_dy) = match dir {
            RemoveDirection::Top => (0.0, -24.0),
            RemoveDirection::Bottom => (0.0, 24.0),
            RemoveDirection::Right => (24.0, 0.0),
        };
        let card = self.card.clone();
        let target = CallbackAnimationTarget::new(move |t| {
            card.set_anim_transform(end_dx * t, end_dy * t, 1.0 - t);
        });
        let anim = TimedAnimation::new(&self.card, 0.0, 1.0, REMOVE_DURATION_MS, target);
        anim.set_easing(Easing::EaseOutCubic);
        anim.play();
        self.animations.borrow_mut().push(anim);
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct EpisodeWedgeView {
        pub(super) scroll: RefCell<Option<ScrolledWindow>>,
        pub(super) viewport: RefCell<Option<WedgeViewport>>,
        pub(super) items: RefCell<Vec<SimpleListItem>>,
        pub(super) active_rows: RefCell<HashMap<String, Rc<ActiveRow>>>,
        pub(super) removing_rows: RefCell<Vec<Rc<ActiveRow>>>,
        pub(super) recycled_cards: RefCell<Vec<EpisodeWedgeCard>>,
        pub(super) selected_id: RefCell<Option<String>>,
        pub(super) scroll_anim: RefCell<Option<TimedAnimation>>,
        pub(super) wheel_velocity: Cell<f64>,
        pub(super) wheel_last_frame_us: Cell<i64>,
        pub(super) wheel_expected_y: Cell<f64>,
        pub(super) wheel_tick: RefCell<Option<gtk::TickCallbackId>>,
        pub(super) remove_generation: Cell<u64>,
        pub(super) min_ep: Cell<u32>,
        pub(super) max_ep: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EpisodeWedgeView {
        const NAME: &'static str = "EpisodeWedgeView";
        type Type = super::EpisodeWedgeView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for EpisodeWedgeView {
        fn constructed(&self) {
            self.parent_constructed();
            self.min_ep.set(1);
            self.max_ep.set(1);
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);

            let viewport = WedgeViewport::new();
            let scroll = ScrolledWindow::builder()
                .child(&viewport)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vscrollbar_policy(gtk::PolicyType::Automatic)
                .overlay_scrolling(true)
                .kinetic_scrolling(true)
                .hexpand(true)
                .vexpand(true)
                .build();
            scroll.set_parent(&*obj);

            scroll.vadjustment().connect_value_changed(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.sync_visible_rows(&HashMap::new(), &HashMap::new(), false);
                }
            ));

            let wheel_controller =
                gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            wheel_controller.set_propagation_phase(gtk::PropagationPhase::Capture);
            wheel_controller.connect_scroll(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |ctrl, _dx, dy| obj.on_wheel_scroll(ctrl, dy)
            ));
            scroll.add_controller(wheel_controller);

            *self.viewport.borrow_mut() = Some(viewport);
            *self.scroll.borrow_mut() = Some(scroll);
        }

        fn dispose(&self) {
            self.obj().stop_wheel_kinetic();
            if let Some(anim) = self.scroll_anim.borrow_mut().take() {
                anim.pause();
            }
            if let Some(scroll) = self.scroll.borrow_mut().take() {
                scroll.unparent();
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("episode-activated")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("episode-play-requested")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for EpisodeWedgeView {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.scroll
                .borrow()
                .as_ref()
                .map(|s| s.measure(orientation, for_size))
                .unwrap_or((0, 0, -1, -1))
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(scroll) = self.scroll.borrow().as_ref() {
                scroll.allocate(width, height, baseline, None);
            }
            self.obj()
                .sync_visible_rows(&HashMap::new(), &HashMap::new(), false);
        }
    }
}

glib::wrapper! {
    pub struct EpisodeWedgeView(ObjectSubclass<imp::EpisodeWedgeView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for EpisodeWedgeView {
    fn default() -> Self {
        Self::new()
    }
}

impl EpisodeWedgeView {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_episode_bounds(&self, min_ep: u32, max_ep: u32) {
        let imp = self.imp();
        imp.min_ep.set(min_ep.max(1));
        imp.max_ep.set(max_ep.max(min_ep.max(1)));
    }

    pub fn set_episodes(&self, new_items: Vec<SimpleListItem>, season_wave: bool) {
        let imp = self.imp();

        self.flush_removing_rows();

        let old_items = imp.items.borrow().clone();
        let old_index_map: HashMap<String, usize> = old_items
            .iter()
            .enumerate()
            .map(|(i, ep)| (ep.id.clone(), i))
            .collect();
        let new_index_map: HashMap<String, usize> = new_items
            .iter()
            .enumerate()
            .map(|(i, ep)| (ep.id.clone(), i))
            .collect();

        let min_kept_old = old_items
            .iter()
            .enumerate()
            .find(|(_, ep)| new_index_map.contains_key(&ep.id))
            .map(|(i, _)| i);
        let max_kept_old = old_items
            .iter()
            .enumerate()
            .rev()
            .find(|(_, ep)| new_index_map.contains_key(&ep.id))
            .map(|(i, _)| i);
        let min_kept_new = new_items
            .iter()
            .enumerate()
            .find(|(_, ep)| old_index_map.contains_key(&ep.id))
            .map(|(i, _)| i);
        let max_kept_new = new_items
            .iter()
            .enumerate()
            .rev()
            .find(|(_, ep)| old_index_map.contains_key(&ep.id))
            .map(|(i, _)| i);

        let mut removed_any = false;
        {
            let mut active = imp.active_rows.borrow_mut();
            let mut removing = imp.removing_rows.borrow_mut();
            let keys_to_remove: Vec<String> = active
                .keys()
                .filter(|k| season_wave || !new_index_map.contains_key(*k))
                .cloned()
                .collect();

            for key in keys_to_remove {
                if let Some(row) = active.remove(&key) {
                    let old_idx = old_index_map.get(&key).copied().unwrap_or(0);
                    let dir = if season_wave {
                        RemoveDirection::Right
                    } else if min_kept_old.is_some_and(|m| old_idx < m) {
                        RemoveDirection::Top
                    } else if max_kept_old.is_some_and(|m| old_idx > m) {
                        RemoveDirection::Bottom
                    } else {
                        RemoveDirection::Right
                    };
                    row.play_remove(dir);
                    removing.push(row);
                    removed_any = true;
                }
            }
        }

        let pitch = self.row_pitch();
        let mut reorder_offsets = HashMap::new();
        let mut insert_origins = HashMap::new();
        for (new_idx, ep) in new_items.iter().enumerate() {
            if !season_wave && let Some(&old_idx) = old_index_map.get(&ep.id) {
                let dy = (old_idx as f64 - new_idx as f64) * pitch as f64;
                if dy.abs() >= 1.0 {
                    reorder_offsets.insert(ep.id.clone(), dy);
                }
            } else {
                let origin = if season_wave || old_items.is_empty() {
                    InsertOrigin::SeasonWave
                } else if min_kept_new.is_some_and(|m| new_idx < m) {
                    InsertOrigin::Top
                } else if max_kept_new.is_some_and(|m| new_idx > m) {
                    InsertOrigin::Bottom
                } else {
                    InsertOrigin::Middle
                };
                insert_origins.insert(ep.id.clone(), origin);
            }
        }

        let new_len = new_items.len();
        imp.items.replace(new_items);

        let content_h = if new_len == 0 {
            0
        } else {
            TOP_PAD + BOTTOM_PAD + new_len as i32 * pitch - ROW_SPACING
        };
        if let Some(viewport) = imp.viewport.borrow().as_ref() {
            viewport.set_content_height(content_h);
        }

        self.sync_visible_rows(&reorder_offsets, &insert_origins, true);

        if removed_any {
            let generation = imp.remove_generation.get().wrapping_add(1);
            imp.remove_generation.set(generation);
            glib::timeout_add_local_once(
                Duration::from_millis((REMOVE_DURATION_MS + 25) as u64),
                glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    move || {
                        if obj.imp().remove_generation.get() == generation {
                            obj.flush_removing_rows();
                        }
                    }
                ),
            );
        }
    }

    pub fn set_selected_id(&self, selected_id: Option<&str>, animate: bool) {
        let imp = self.imp();
        *imp.selected_id.borrow_mut() = selected_id.map(ToOwned::to_owned);
        for (id, row) in imp.active_rows.borrow().iter() {
            row.card
                .set_selected(selected_id == Some(id.as_str()), animate);
        }
    }

    pub fn scroll_to_episode(&self, target_id: &str, animate: bool) {
        let imp = self.imp();
        self.stop_wheel_kinetic();
        let idx = imp.items.borrow().iter().position(|ep| ep.id == target_id);
        let Some(idx) = idx else {
            return;
        };
        let Some(scroll) = imp.scroll.borrow().clone() else {
            return;
        };

        let adj = scroll.vadjustment();
        let page = adj.page_size();
        let upper = adj.upper();
        let max_scroll = (upper - page).max(0.0);
        let row_h = self.row_height();
        let target_y = (self.row_y(idx) + row_h as f64 * 0.5 - page * 0.5).clamp(0.0, max_scroll);

        if let Some(prev) = imp.scroll_anim.borrow_mut().take() {
            prev.pause();
        }

        if !animate || page <= 1.0 {
            adj.set_value(target_y);
            return;
        }

        let from = adj.value();
        if (from - target_y).abs() < 1.0 {
            return;
        }
        let target = CallbackAnimationTarget::new(glib::clone!(
            #[weak]
            adj,
            move |val| adj.set_value(val)
        ));
        let anim = TimedAnimation::new(&scroll, from, target_y, SCROLL_DURATION_MS, target);
        anim.set_easing(Easing::EaseOutCubic);
        anim.play();
        *imp.scroll_anim.borrow_mut() = Some(anim);
    }

    fn on_wheel_scroll(
        &self, controller: &gtk::EventControllerScroll, dy: f64,
    ) -> glib::Propagation {
        if controller.unit() == gtk::gdk::ScrollUnit::Surface {
            self.stop_wheel_kinetic();
            return glib::Propagation::Proceed;
        }

        if dy.abs() < f64::EPSILON {
            return glib::Propagation::Stop;
        }

        let imp = self.imp();
        let Some(scroll) = imp.scroll.borrow().clone() else {
            return glib::Propagation::Stop;
        };

        if let Some(anim) = imp.scroll_anim.borrow_mut().take() {
            anim.pause();
        }

        let adj = scroll.vadjustment();
        let max_scroll = (adj.upper() - adj.page_size()).max(0.0);
        if max_scroll <= 0.5 {
            self.stop_wheel_kinetic();
            return glib::Propagation::Stop;
        }

        let impulse = dy * WHEEL_IMPULSE_PER_NOTCH;
        let cur_v = imp.wheel_velocity.get();
        let next_v = if cur_v * impulse < 0.0 {
            impulse
        } else {
            (cur_v + impulse).clamp(-WHEEL_MAX_VELOCITY, WHEEL_MAX_VELOCITY)
        };
        imp.wheel_velocity.set(next_v);
        imp.wheel_expected_y.set(adj.value());

        if imp.wheel_tick.borrow().is_none() {
            let now_us = scroll.frame_clock().map(|c| c.frame_time()).unwrap_or(0);
            imp.wheel_last_frame_us.set(now_us);

            let tick_id = scroll.add_tick_callback(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move |scroll, clock| obj.step_wheel_kinetic(scroll, clock)
            ));
            *imp.wheel_tick.borrow_mut() = Some(tick_id);
        }

        glib::Propagation::Stop
    }

    fn step_wheel_kinetic(
        &self, scroll: &ScrolledWindow, clock: &gtk::gdk::FrameClock,
    ) -> glib::ControlFlow {
        let imp = self.imp();
        let adj = scroll.vadjustment();
        let cur_y = adj.value();

        // Stop coasting immediately if user dragged the scrollbar externally.
        if (cur_y - imp.wheel_expected_y.get()).abs() > 2.5 {
            imp.wheel_velocity.set(0.0);
            *imp.wheel_tick.borrow_mut() = None;
            return glib::ControlFlow::Break;
        }

        let now_us = clock.frame_time();
        let last_us = imp.wheel_last_frame_us.replace(now_us);
        let dt = if last_us > 0 && now_us > last_us {
            ((now_us - last_us) as f64 / 1_000_000.0).clamp(0.0, 0.05)
        } else {
            1.0 / 120.0
        };

        let v = imp.wheel_velocity.get();
        if v.abs() < WHEEL_STOP_VELOCITY {
            imp.wheel_velocity.set(0.0);
            *imp.wheel_tick.borrow_mut() = None;
            return glib::ControlFlow::Break;
        }

        let decay = (-WHEEL_DECAY * dt).exp();
        let disp = v * (1.0 - decay) / WHEEL_DECAY;
        let next_v = v * decay;

        let max_scroll = (adj.upper() - adj.page_size()).max(0.0);
        let next_y = (cur_y + disp).clamp(0.0, max_scroll);
        adj.set_value(next_y);
        imp.wheel_expected_y.set(next_y);

        let hit_wall = (next_y <= 0.0 && next_v < 0.0) || (next_y >= max_scroll && next_v > 0.0);
        if hit_wall || next_v.abs() < WHEEL_STOP_VELOCITY {
            imp.wheel_velocity.set(0.0);
            *imp.wheel_tick.borrow_mut() = None;
            return glib::ControlFlow::Break;
        }

        imp.wheel_velocity.set(next_v);
        glib::ControlFlow::Continue
    }

    fn stop_wheel_kinetic(&self) {
        let imp = self.imp();
        imp.wheel_velocity.set(0.0);
        if let Some(tick_id) = imp.wheel_tick.borrow_mut().take() {
            tick_id.remove();
        }
    }

    fn flush_removing_rows(&self) {
        let imp = self.imp();
        let Some(viewport) = imp.viewport.borrow().clone() else {
            return;
        };
        let mut recycled = imp.recycled_cards.borrow_mut();
        for row in imp.removing_rows.borrow_mut().drain(..) {
            row.stop_animations();
            viewport.remove_card(&row.card);
            row.card.reset_for_recycle();
            if recycled.len() < RECYCLE_LIMIT {
                recycled.push(row.card.clone());
            }
        }
    }

    fn row_height(&self) -> i32 {
        CARD_HEIGHT
    }

    fn row_pitch(&self) -> i32 {
        self.row_height() + ROW_SPACING
    }

    fn row_y(&self, index: usize) -> f64 {
        TOP_PAD as f64 + index as f64 * self.row_pitch() as f64
    }

    fn episode_color_t(&self, ep: &SimpleListItem, fallback_idx: usize) -> f32 {
        let imp = self.imp();
        let min = imp.min_ep.get();
        let max = imp.max_ep.get();
        if max <= min {
            return 0.75;
        }
        let num = ep.index_number.unwrap_or((fallback_idx + 1) as u32).max(1);
        ((num.clamp(min, max) - min) as f32 / (max - min) as f32).clamp(0.0, 1.0)
    }

    fn visible_range(&self) -> Range<usize> {
        let imp = self.imp();
        let len = imp.items.borrow().len();
        if len == 0 {
            return 0..0;
        }
        let Some(scroll) = imp.scroll.borrow().clone() else {
            return 0..len.min(12);
        };
        let pitch = self.row_pitch();
        let adj = scroll.vadjustment();
        let scroll_y = adj.value().max(0.0);
        let page = adj.page_size().max((pitch * 6) as f64);

        let first = ((scroll_y - TOP_PAD as f64).max(0.0) / pitch as f64).floor() as usize;
        let last = (((scroll_y + page) / pitch as f64).ceil() as usize + 1).min(len);
        let start = first.saturating_sub(BUFFER_ROWS);
        let end = (last + BUFFER_ROWS).min(len);
        start..end
    }

    fn sync_visible_rows(
        &self, reorder_offsets: &HashMap<String, f64>,
        insert_origins: &HashMap<String, InsertOrigin>, rebind_existing: bool,
    ) {
        let imp = self.imp();
        let Some(viewport) = imp.viewport.borrow().clone() else {
            return;
        };

        let range = self.visible_range();
        let visible_ids: HashSet<String> = {
            let items = imp.items.borrow();
            range.clone().map(|i| items[i].id.clone()).collect()
        };

        {
            let mut active = imp.active_rows.borrow_mut();
            let mut recycled = imp.recycled_cards.borrow_mut();
            let stale: Vec<String> = active
                .keys()
                .filter(|k| !visible_ids.contains(*k))
                .cloned()
                .collect();
            for key in stale {
                if let Some(row) = active.remove(&key) {
                    row.stop_animations();
                    viewport.remove_card(&row.card);
                    row.card.reset_for_recycle();
                    if recycled.len() < RECYCLE_LIMIT {
                        recycled.push(row.card.clone());
                    }
                }
            }
        }

        let selected_id = imp.selected_id.borrow().clone();
        let mut insert_stagger = 0usize;

        for idx in range {
            let ep = imp.items.borrow()[idx].clone();
            let y = self.row_y(idx);
            let is_selected = selected_id.as_deref() == Some(ep.id.as_str());
            let color_t = self.episode_color_t(&ep, idx);

            let existing = imp.active_rows.borrow().get(&ep.id).cloned();
            if let Some(row) = existing {
                if rebind_existing {
                    row.card.bind_episode(&ep, is_selected, color_t);
                }
                viewport.move_card(&row.card, y);
                if let Some(&dy) = reorder_offsets.get(&ep.id) {
                    row.play_reorder(dy);
                }
            } else {
                let card = imp
                    .recycled_cards
                    .borrow_mut()
                    .pop()
                    .unwrap_or_else(|| self.create_card());
                card.reset_for_recycle();
                card.bind_episode(&ep, is_selected, color_t);
                viewport.add_card(&card, y);

                let row = ActiveRow::new(card);
                if let Some(&origin) = insert_origins.get(&ep.id) {
                    row.play_insert(origin, insert_stagger);
                    insert_stagger += 1;
                }
                imp.active_rows.borrow_mut().insert(ep.id.clone(), row);
            }
        }
    }

    fn create_card(&self) -> EpisodeWedgeCard {
        let card = EpisodeWedgeCard::new();
        card.connect_activated(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, id| {
                obj.set_selected_id(Some(id), true);
                obj.emit_by_name::<()>("episode-activated", &[&id]);
            }
        ));
        card.connect_play_requested(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, id| {
                obj.set_selected_id(Some(id), true);
                obj.emit_by_name::<()>("episode-play-requested", &[&id]);
            }
        ));
        card
    }

    pub fn connect_episode_activated<F: Fn(&Self, &str) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "episode-activated",
            false,
            glib::closure_local!(move |view: &Self, id: &str| {
                f(view, id);
            }),
        )
    }

    pub fn connect_episode_play_requested<F: Fn(&Self, &str) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "episode-play-requested",
            false,
            glib::closure_local!(move |view: &Self, id: &str| {
                f(view, id);
            }),
        )
    }
}
