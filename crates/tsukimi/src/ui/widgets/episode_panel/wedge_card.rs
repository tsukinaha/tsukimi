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
    glib::{
        self,
        subclass::Signal,
    },
    graphene,
    subclass::prelude::*,
    template_callbacks,
};

use crate::{
    client::structs::SimpleListItem,
    ui::{
        provider::tu_item::TuItem,
        widgets::{
            fixed_bin::FixedBin,
            hover_scale::HoverScale,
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

pub const DEFAULT_CARD_WIDTH: i32 = 360;
const HOVER_SLIDE_X: f64 = -4.0;
const SELECTED_SLIDE_X: f64 = -7.0;

pub fn thumb_size_for_card_width(card_width: i32) -> (i32, i32) {
    let w = ((card_width as f64 * 0.45).round() as i32).max(96);
    let h = ((w as f64 * 9.0 / 16.0).round() as i32).max(54);
    (w, h)
}

pub fn card_height_for_width(card_width: i32) -> i32 {
    let (_, thumb_h) = thumb_size_for_card_width(card_width);
    thumb_h + 96
}

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/episode_wedge_card.ui")]
    pub struct EpisodeWedgeCard {
        #[template_child]
        pub(super) root: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) thumb_frame: TemplateChild<FixedBin>,
        #[template_child]
        pub(super) thumb_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub(super) title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) watched_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub(super) meta_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) overview_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) progress_bar: TemplateChild<gtk::ProgressBar>,

        pub(super) card_height: Cell<i32>,
        pub(super) item: RefCell<TuItem>,
        pub(super) popover: RefCell<Option<gtk::PopoverMenu>>,
        pub(super) played_binding: RefCell<Option<glib::Binding>>,

        pub(super) episode_id: RefCell<String>,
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
            FixedBin::ensure_type();
            HoverScale::ensure_type();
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
            self.card_height
                .set(card_height_for_width(DEFAULT_CARD_WIDTH));
            let obj = self.obj();
            obj.set_cursor_from_name(Some("pointer"));
            obj.add_controller(obj.gesture_click());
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
                gtk::Orientation::Vertical => {
                    let h = self.card_height.get();
                    (h, h, -1, -1)
                }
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
            let tx = self.anim_offset_x.get() as f32;
            let ty = self.anim_offset_y.get() as f32;

            snapshot.save();
            if opacity < 0.999 {
                snapshot.push_opacity(opacity);
            }
            if tx.abs() > 0.01 || ty.abs() > 0.01 {
                snapshot.translate(&graphene::Point::new(tx, ty));
            }
            self.obj().snapshot_child(&*self.root, snapshot);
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

    pub fn set_card_metrics(&self, thumb_w: i32, thumb_h: i32, card_height: i32) {
        let imp = self.imp();
        imp.card_height.set(card_height);
        imp.thumb_frame.set_fixed_size(thumb_w, thumb_h);
    }

    pub fn bind_episode(&self, episode: &SimpleListItem, selected: bool) {
        let imp = self.imp();
        *imp.episode_id.borrow_mut() = episode.id.clone();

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

        if in_progress && pct > 0.0 {
            imp.progress_bar.set_fraction((pct / 100.0).clamp(0.0, 1.0));
            imp.progress_bar.set_visible(true);
        } else {
            imp.progress_bar.set_visible(false);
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
            if let Some(loader) = imp.thumb_bin.child().and_downcast::<PictureLoader>() {
                loader.reload_source(source);
            } else {
                let loader = PictureLoader::new_for_source(source);
                imp.thumb_bin.set_child(Some(&loader));
            }
        } else if let Some(loader) = imp.thumb_bin.child().and_downcast::<PictureLoader>() {
            loader.reset();
        }

        self.set_selected(selected, false);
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
        imp.interactive_x.set(0.0);
        imp.anim_offset_x.set(0.0);
        imp.anim_offset_y.set(0.0);
        imp.anim_opacity.set(1.0);
        imp.root.remove_css_class("is-selected");
        imp.root.remove_css_class("is-hovered");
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
