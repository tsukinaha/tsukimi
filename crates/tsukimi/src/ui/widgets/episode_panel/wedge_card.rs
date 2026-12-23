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
    CompositeTemplate,
    gdk,
    glib::{
        self,
        subclass::Signal,
    },
    graphene,
    gsk,
    subclass::prelude::*,
    template_callbacks,
};

use super::{
    feathered_thumb::FeatheredThumb,
    range_slider::tonal_accent_color,
};
use crate::{
    client::structs::SimpleListItem,
    ui::{
        provider::tu_item::TuItem,
        widgets::{
            circular_progress_bin::CircularProgressBin,
            picture_loader::PictureLoader,
            tu_item::{
                CardOptions,
                TuItemAction,
                TuItemBasic,
                TuItemMenuPrelude,
                select_picture_source,
            },
            utils::run_time_ticks_to_label,
        },
    },
};

pub const CARD_HEIGHT: i32 = 86;
const CARD_CORNER_RADIUS: f32 = 10.0;
const HOVER_SLIDE_X: f64 = -8.0;
const SELECTED_SLIDE_X: f64 = -18.0;

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/episode_wedge_card.ui")]
    pub struct EpisodeWedgeCard {
        #[template_child]
        pub(super) root: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub(super) feathered_thumb: TemplateChild<FeatheredThumb>,
        #[template_child]
        pub(super) bg_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub(super) accent_probe: TemplateChild<adw::Bin>,
        #[template_child]
        pub(super) title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) watched_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub(super) meta_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) overview_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) progress_ring: TemplateChild<CircularProgressBin>,

        pub(super) item: RefCell<TuItem>,
        pub(super) popover: RefCell<Option<gtk::PopoverMenu>>,
        pub(super) played_binding: RefCell<Option<glib::Binding>>,

        pub(super) episode_id: RefCell<String>,
        pub(super) color_t: Cell<f32>,
        pub(super) hovered: Cell<bool>,
        pub(super) selected: Cell<bool>,

        pub(super) interactive_x: Cell<f64>,
        pub(super) anim_offset_x: Cell<f64>,
        pub(super) anim_offset_y: Cell<f64>,
        pub(super) anim_opacity: Cell<f64>,
        pub(super) slide_anim: RefCell<Option<SpringAnimation>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EpisodeWedgeCard {
        const NAME: &'static str = "EpisodeWedgeCard";
        type Type = super::EpisodeWedgeCard;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            CircularProgressBin::ensure_type();
            FeatheredThumb::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for EpisodeWedgeCard {
        fn constructed(&self) {
            self.parent_constructed();
            self.anim_opacity.set(1.0);
            let obj = self.obj();
            obj.set_cursor_from_name(Some("pointer"));
            obj.add_controller(obj.gesture_click());

            let style_manager = adw::StyleManager::default();
            style_manager.connect_dark_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.queue_draw();
                }
            ));

            self.watched_icon.connect_visible_notify(glib::clone!(
                #[weak]
                obj,
                move |icon| {
                    if icon.is_visible() {
                        obj.imp().progress_ring.set_visible(false);
                    }
                }
            ));
        }

        fn dispose(&self) {
            if let Some(anim) = self.slide_anim.borrow_mut().take() {
                anim.skip();
            }
            if let Some(binding) = self.played_binding.borrow_mut().take() {
                binding.unbind();
            }
            if let Some(popover) = self.popover.borrow_mut().take() {
                popover.unparent();
            }
            self.dispose_template();
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("activated")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("play-requested")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for EpisodeWedgeCard {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Vertical => (CARD_HEIGHT, CARD_HEIGHT, -1, -1),
                gtk::Orientation::Horizontal => (120, 320, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.root.allocate(width, height, baseline, None);
            if let Some(popover) = self.popover.borrow().as_ref() {
                popover.present();
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let opacity = self.anim_opacity.get();
            if opacity <= 0.001 {
                return;
            }
            let obj = self.obj();
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            let tx = self.anim_offset_x.get() as f32;
            let ty = self.anim_offset_y.get() as f32;

            snapshot.save();
            if opacity < 0.999 {
                snapshot.push_opacity(opacity);
            }
            if tx.abs() > 0.01 || ty.abs() > 0.01 {
                snapshot.translate(&graphene::Point::new(tx, ty));
            }

            obj.snapshot_child(&*self.root, snapshot);

            if w > 4.0 && h > 4.0 {
                let is_dark = adw::StyleManager::default().is_dark();
                let accent = self.accent_probe.color();
                let selected = self.selected.get();
                let hovered = self.hovered.get();
                let tier_color = tonal_accent_color(self.color_t.get(), accent, is_dark);

                let card_rect = graphene::Rect::new(0.0, 0.0, w, h);
                let card_rr = gsk::RoundedRect::from_rect(card_rect, CARD_CORNER_RADIUS);

                snapshot.push_rounded_clip(&card_rr);

                // Smooth left-to-right highlight glow over the text area when hovered or selected
                if selected {
                    let glow_stops = [
                        gsk::ColorStop::new(
                            0.0,
                            gdk::RGBA::new(
                                accent.red(),
                                accent.green(),
                                accent.blue(),
                                if is_dark { 0.24 } else { 0.20 },
                            ),
                        ),
                        gsk::ColorStop::new(
                            0.42,
                            gdk::RGBA::new(
                                accent.red(),
                                accent.green(),
                                accent.blue(),
                                if is_dark { 0.11 } else { 0.08 },
                            ),
                        ),
                        gsk::ColorStop::new(
                            0.72,
                            gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 0.0),
                        ),
                    ];
                    snapshot.append_linear_gradient(
                        &card_rect,
                        &graphene::Point::new(0.0, 0.0),
                        &graphene::Point::new(w, 0.0),
                        &glow_stops,
                    );
                } else if hovered {
                    let glow_stops = [
                        gsk::ColorStop::new(
                            0.0,
                            gdk::RGBA::new(
                                tier_color.red(),
                                tier_color.green(),
                                tier_color.blue(),
                                if is_dark { 0.12 } else { 0.09 },
                            ),
                        ),
                        gsk::ColorStop::new(
                            0.55,
                            gdk::RGBA::new(
                                tier_color.red(),
                                tier_color.green(),
                                tier_color.blue(),
                                0.0,
                            ),
                        ),
                    ];
                    snapshot.append_linear_gradient(
                        &card_rect,
                        &graphene::Point::new(0.0, 0.0),
                        &graphene::Point::new(w, 0.0),
                        &glow_stops,
                    );
                }

                // Wide left tonal-to-accent progression bar (osu!-inspired, Adwaita-native)
                let bar_w = if selected { 15.0 } else { 13.0 };
                let bar_color = if selected {
                    gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 1.0)
                } else {
                    gdk::RGBA::new(
                        tier_color.red(),
                        tier_color.green(),
                        tier_color.blue(),
                        if hovered { 0.98 } else { 0.92 },
                    )
                };
                snapshot.append_color(&bar_color, &graphene::Rect::new(0.0, 0.0, bar_w, h));
                snapshot.pop();
            }

            if opacity < 0.999 {
                snapshot.pop();
            }
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    pub struct EpisodeWedgeCard(ObjectSubclass<imp::EpisodeWedgeCard>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for EpisodeWedgeCard {
    fn default() -> Self {
        Self::new()
    }
}

impl TuItemBasic for EpisodeWedgeCard {
    fn item(&self) -> TuItem {
        self.imp().item.borrow().clone()
    }
}

impl TuItemMenuPrelude for EpisodeWedgeCard {
    fn popover(&self) -> &RefCell<Option<gtk::PopoverMenu>> {
        &self.imp().popover
    }
}

#[template_callbacks]
impl EpisodeWedgeCard {
    pub fn new() -> Self {
        glib::Object::new()
    }

    #[template_callback]
    fn on_motion_enter(&self) {
        self.set_hovered(true);
    }

    #[template_callback]
    fn on_motion_leave(&self) {
        self.set_hovered(false);
    }

    #[template_callback]
    fn on_card_clicked(&self, n_press: i32, x: f64, y: f64, gesture: &gtk::GestureClick) {
        if !self.contains(x, y) {
            return;
        }
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let id = self.imp().episode_id.borrow().clone();
        if id.is_empty() {
            return;
        }
        if n_press >= 2 {
            self.emit_by_name::<()>("play-requested", &[&id]);
        } else {
            self.emit_by_name::<()>("activated", &[&id]);
        }
    }

    pub fn bind_episode(&self, episode: &SimpleListItem, selected: bool, color_t: f32) {
        let imp = self.imp();
        *imp.episode_id.borrow_mut() = episode.id.clone();
        imp.color_t.set(color_t.clamp(0.0, 1.0));

        let title = match (episode.parent_index_number, episode.index_number) {
            (Some(s), Some(e)) => format!("S{s}E{e}: {}", episode.name),
            (None, Some(e)) => format!("E{e}: {}", episode.name),
            _ => episode.name.clone(),
        };
        imp.title_label.set_text(&title);

        let played = episode.user_data.as_ref().is_some_and(|u| u.played);
        let pct = episode
            .user_data
            .as_ref()
            .and_then(|u| u.played_percentage)
            .unwrap_or(0.0);
        let pos_ticks = episode
            .user_data
            .as_ref()
            .and_then(|u| u.playback_position_ticks)
            .unwrap_or(0);
        let in_progress = !played && (pct > 0.5 || pos_ticks > 100_000_000);

        imp.watched_icon.set_visible(played);

        let mut meta_parts = Vec::with_capacity(2);
        if let Some(date) = &episode.premiere_date {
            meta_parts.push(date.format("%Y-%m-%d").to_string());
        }
        if let Some(ticks) = episode.run_time_ticks
            && ticks > 0
        {
            meta_parts.push(run_time_ticks_to_label(ticks));
        }
        imp.meta_label.set_text(&meta_parts.join("  "));
        imp.meta_label.set_visible(!meta_parts.is_empty());

        let clean = episode
            .overview
            .as_deref()
            .unwrap_or("")
            .replace(['\n', '\r'], " ");
        let trimmed = clean.trim();
        imp.overview_label.set_text(trimmed);
        imp.overview_label.set_visible(!trimmed.is_empty());
        imp.overview_label
            .set_tooltip_text((!trimmed.is_empty()).then_some(trimmed));

        let fraction = if pct > 0.0 {
            (pct / 100.0).clamp(0.0, 1.0)
        } else if let Some(total) = episode.run_time_ticks
            && total > 0
            && pos_ticks > 0
        {
            (pos_ticks as f64 / total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };

        if in_progress && fraction > 0.0 {
            imp.progress_ring.set_fraction(fraction);
            imp.progress_ring.set_visible(true);
        } else {
            imp.progress_ring.clear();
            imp.progress_ring.set_visible(false);
        }

        let tu_item = TuItem::from_simple(episode.clone());
        if let Some(binding) = imp.played_binding.borrow_mut().take() {
            binding.unbind();
        }
        let binding = tu_item
            .bind_property("played", &*imp.watched_icon, "visible")
            .sync_create()
            .build();
        *imp.played_binding.borrow_mut() = Some(binding);
        imp.item.replace(tu_item.clone());

        if let Some(source) = select_picture_source(&tu_item, CardOptions::default()) {
            if let Some(loader) = imp.bg_bin.child().and_downcast::<PictureLoader>() {
                loader.reload_source(source);
            } else {
                let loader = PictureLoader::new_for_source(source);
                imp.bg_bin.set_child(Some(&loader));
            }
        } else if let Some(loader) = imp.bg_bin.child().and_downcast::<PictureLoader>() {
            loader.reset();
        }

        self.set_selected(selected, false);
        self.queue_draw();
    }

    pub fn set_selected(&self, selected: bool, animate: bool) {
        let imp = self.imp();
        let changed = imp.selected.replace(selected) != selected;
        if selected {
            imp.root.add_css_class("is-selected");
        } else {
            imp.root.remove_css_class("is-selected");
        }
        if changed || !animate {
            self.update_interactive_slide(animate);
            imp.feathered_thumb
                .set_zoomed(imp.selected.get() || imp.hovered.get(), animate);
            self.queue_draw();
        }
    }

    fn set_hovered(&self, hovered: bool) {
        let imp = self.imp();
        if imp.hovered.replace(hovered) == hovered {
            return;
        }
        if hovered {
            imp.root.add_css_class("is-hovered");
        } else {
            imp.root.remove_css_class("is-hovered");
        }
        self.update_interactive_slide(true);
        imp.feathered_thumb
            .set_zoomed(imp.selected.get() || hovered, true);
        self.queue_draw();
    }

    fn update_interactive_slide(&self, animate: bool) {
        let imp = self.imp();
        let target = if imp.selected.get() {
            SELECTED_SLIDE_X
        } else if imp.hovered.get() {
            HOVER_SLIDE_X
        } else {
            0.0
        };

        if let Some(prev) = imp.slide_anim.borrow_mut().take() {
            prev.skip();
        }

        if !animate {
            imp.interactive_x.set(target);
            self.notify_viewport_layout();
            return;
        }

        let from = imp.interactive_x.get();
        if (from - target).abs() < 0.2 {
            imp.interactive_x.set(target);
            self.notify_viewport_layout();
            return;
        }

        let cb_target = CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |val| {
                obj.imp().interactive_x.set(val);
                obj.notify_viewport_layout();
            }
        ));
        let params = SpringParams::new(0.76, 1.0, 380.0);
        let anim = SpringAnimation::new(self, from, target, params, cb_target);
        anim.set_clamp(false);
        anim.play();
        *imp.slide_anim.borrow_mut() = Some(anim);
    }

    fn notify_viewport_layout(&self) {
        if let Some(parent) = self.parent() {
            parent.queue_allocate();
        } else {
            self.queue_draw();
        }
    }

    pub fn interactive_x(&self) -> f64 {
        self.imp().interactive_x.get()
    }

    pub fn set_anim_transform(&self, offset_x: f64, offset_y: f64, opacity: f64) {
        let imp = self.imp();
        imp.anim_offset_x.set(offset_x);
        imp.anim_offset_y.set(offset_y);
        imp.anim_opacity.set(opacity.clamp(0.0, 1.0));
        self.queue_draw();
    }

    pub fn reset_for_recycle(&self) {
        let imp = self.imp();
        if let Some(anim) = imp.slide_anim.borrow_mut().take() {
            anim.skip();
        }
        if let Some(binding) = imp.played_binding.borrow_mut().take() {
            binding.unbind();
        }
        if let Some(popover) = imp.popover.borrow_mut().take() {
            popover.popdown();
            popover.unparent();
        }
        imp.hovered.set(false);
        imp.selected.set(false);
        imp.color_t.set(0.0);
        imp.interactive_x.set(0.0);
        imp.anim_offset_x.set(0.0);
        imp.anim_offset_y.set(0.0);
        imp.anim_opacity.set(1.0);
        imp.root.remove_css_class("is-selected");
        imp.root.remove_css_class("is-hovered");
        imp.feathered_thumb.set_zoomed(false, false);
        imp.progress_ring.clear();
        imp.progress_ring.set_visible(false);
        self.set_sensitive(true);
    }

    pub fn connect_activated<F: Fn(&Self, &str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "activated",
            false,
            glib::closure_local!(move |card: &Self, id: &str| {
                f(card, id);
            }),
        )
    }

    pub fn connect_play_requested<F: Fn(&Self, &str) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "play-requested",
            false,
            glib::closure_local!(move |card: &Self, id: &str| {
                f(card, id);
            }),
        )
    }
}
