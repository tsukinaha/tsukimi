mod slice_stage;

use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::HashMap,
    sync::LazyLock,
};

use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gettextrs::gettext;
use gtk::{
    CompositeTemplate,
    gdk,
    gio,
    glib,
    template_callbacks,
};

pub use slice_stage::ResumeSliceStage;

use crate::{
    client::structs::SimpleListItem,
    ui::{
        provider::tu_item::{
            TuItem,
            item_type::EPISODE,
        },
        widgets::{
            circular_progress_bin::CircularProgressBin,
            fixed_bin::FixedBin,
            hover_scale::HoverScale,
            image_paintable::paintable_from_source,
            song_widget::format_duration,
            tu_item::{
                CardOptions,
                CardShape,
                TuItemAction,
                TuItemBasic,
                TuItemMenuPrelude,
                select_logo_picture_source,
                select_picture_source,
            },
        },
    },
    utils::spawn,
};

const MAX_LOGO_WIDTH: f32 = 300.0;
const MAX_LOGO_HEIGHT: f32 = 88.0;

static HUD_IMAGE_SEMAPHORE: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(4));

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Default, CompositeTemplate)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/resume_carousel.ui")]
    pub struct ResumeCarousel {
        #[template_child]
        pub revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub stage: TemplateChild<ResumeSliceStage>,
        #[template_child]
        pub poster_hover: TemplateChild<HoverScale>,
        #[template_child]
        pub poster_frame: TemplateChild<FixedBin>,
        #[template_child]
        pub poster_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub play_progress: TemplateChild<CircularProgressBin>,
        #[template_child]
        pub play_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub eyebrow_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub rating_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub rating_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub meta_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub hero_logo_frame: TemplateChild<FixedBin>,
        #[template_child]
        pub hero_logo: TemplateChild<gtk::Picture>,
        #[template_child]
        pub hero_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub hero_subtitle: TemplateChild<gtk::Label>,
        #[template_child]
        pub hero_overview: TemplateChild<gtk::Label>,

        pub poster_cache: RefCell<HashMap<String, gdk::Paintable>>,
        pub logo_cache: RefCell<HashMap<String, gdk::Paintable>>,
        pub image_cancellables: RefCell<Vec<gio::Cancellable>>,
        pub image_generation: Cell<u64>,
        pub poster_fade: RefCell<Option<adw::TimedAnimation>>,
        pub logo_fade: RefCell<Option<adw::TimedAnimation>>,
        pub popover: RefCell<Option<gtk::PopoverMenu>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ResumeCarousel {
        const NAME: &'static str = "ResumeCarousel";
        type Type = super::ResumeCarousel;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            CircularProgressBin::ensure_type();
            FixedBin::ensure_type();
            HoverScale::ensure_type();
            ResumeSliceStage::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ResumeCarousel {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            self.stage.connect_slide_changed(glib::clone!(
                #[weak]
                obj,
                move |_, _| {
                    obj.sync_active_hud();
                }
            ));

            self.stage.connect_active_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.open_active_details();
                }
            ));

            obj.add_controller(obj.gesture_click());
        }

        fn dispose(&self) {
            super::ResumeCarousel::stop_animation(&self.poster_fade);
            super::ResumeCarousel::stop_animation(&self.logo_fade);
            if let Some(popover) = self.popover.borrow_mut().take() {
                popover.unparent();
            }
            for cancellable in self.image_cancellables.borrow_mut().drain(..) {
                cancellable.cancel();
            }
            self.poster_cache.borrow_mut().clear();
            self.logo_cache.borrow_mut().clear();
        }
    }

    impl WidgetImpl for ResumeCarousel {}
    impl BinImpl for ResumeCarousel {}
}

glib::wrapper! {
    pub struct ResumeCarousel(ObjectSubclass<imp::ResumeCarousel>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ResumeCarousel {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl ResumeCarousel {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_items(&self, items: Vec<SimpleListItem>) {
        let imp = self.imp();
        if items.is_empty() {
            for cancellable in imp.image_cancellables.borrow_mut().drain(..) {
                cancellable.cancel();
            }
            imp.poster_cache.borrow_mut().clear();
            imp.logo_cache.borrow_mut().clear();
            imp.revealer.set_reveal_child(false);
            self.set_visible(false);
            imp.stage.set_items(Vec::new());
            return;
        }

        let tu_items: Vec<TuItem> = items
            .iter()
            .cloned()
            .map(|raw| {
                let tu = TuItem::from_simple(raw);
                tu.set_is_resume(true);
                tu
            })
            .collect();
        self.preload_hud_images(&items, &tu_items);
        imp.stage.set_items(tu_items);

        self.sync_active_hud();
        self.set_visible(true);
        imp.revealer.set_reveal_child(true);
    }

    pub fn remove_item(&self, item_id: &str) {
        let imp = self.imp();
        imp.poster_cache.borrow_mut().remove(item_id);
        imp.logo_cache.borrow_mut().remove(item_id);
        if !imp.stage.remove_item(item_id) {
            imp.revealer.set_reveal_child(false);
            self.set_visible(false);
        }
    }

    pub fn active_item_id(&self) -> Option<String> {
        self.imp().stage.active_item().map(|item| item.id())
    }

    pub fn hero_cover_widget(&self, item_id: &str) -> Option<gtk::Widget> {
        let imp = self.imp();
        if self.active_item_id().as_deref() != Some(item_id) {
            return None;
        }
        if !imp.poster_hover.is_visible() || !imp.poster_frame.is_mapped() {
            return None;
        }
        Some(imp.poster_frame.get().upcast())
    }

    pub fn reset_hover_for_hero(&self) {
        self.imp().poster_hover.reset_hover();
    }

    fn preload_hud_images(&self, raw_items: &[SimpleListItem], tu_items: &[TuItem]) {
        let imp = self.imp();
        let generation = imp.image_generation.get().wrapping_add(1);
        imp.image_generation.set(generation);

        for cancellable in imp.image_cancellables.borrow_mut().drain(..) {
            cancellable.cancel();
        }

        let active_ids: Vec<String> = tu_items
            .iter()
            .take(slice_stage::MAX_CAROUSEL_SLIDES)
            .map(|it| it.id())
            .collect();
        imp.poster_cache
            .borrow_mut()
            .retain(|id, _| active_ids.contains(id));
        imp.logo_cache
            .borrow_mut()
            .retain(|id, _| active_ids.contains(id));

        let poster_opts = CardOptions {
            shape: CardShape::Portrait,
            prefer_thumb: false,
            prefer_parent_poster: true,
        };

        for (raw, item) in raw_items
            .iter()
            .zip(tu_items.iter())
            .take(slice_stage::MAX_CAROUSEL_SLIDES)
        {
            let item_id = item.id();

            if !imp.poster_cache.borrow().contains_key(&item_id)
                && let Some(source) = select_picture_source(item, poster_opts)
            {
                let cancellable = gio::Cancellable::new();
                imp.image_cancellables
                    .borrow_mut()
                    .push(cancellable.clone());
                let poster_id = item_id.clone();

                spawn(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        let Ok(paintable) = paintable_from_source(
                            source,
                            None,
                            Some(cancellable),
                            &HUD_IMAGE_SEMAPHORE,
                        )
                        .await
                        else {
                            return;
                        };
                        let imp = obj.imp();
                        if imp.image_generation.get() != generation {
                            return;
                        }
                        imp.poster_cache
                            .borrow_mut()
                            .insert(poster_id.clone(), paintable);
                        if imp
                            .stage
                            .active_item()
                            .is_some_and(|active| active.id() == poster_id)
                        {
                            obj.sync_active_poster(&poster_id, true);
                        }
                    }
                ));
            }

            if !imp.logo_cache.borrow().contains_key(&item_id)
                && let Some(logo_source) = select_logo_picture_source(raw)
            {
                let cancellable = gio::Cancellable::new();
                imp.image_cancellables
                    .borrow_mut()
                    .push(cancellable.clone());
                let logo_id = item_id;

                spawn(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        let Ok(paintable) = paintable_from_source(
                            logo_source,
                            None,
                            Some(cancellable),
                            &HUD_IMAGE_SEMAPHORE,
                        )
                        .await
                        else {
                            return;
                        };
                        let imp = obj.imp();
                        if imp.image_generation.get() != generation {
                            return;
                        }
                        imp.logo_cache
                            .borrow_mut()
                            .insert(logo_id.clone(), paintable);
                        if imp
                            .stage
                            .active_item()
                            .is_some_and(|active| active.id() == logo_id)
                        {
                            obj.sync_active_logo(&logo_id, true);
                        }
                    }
                ));
            }
        }
    }

    fn stop_animation(slot: &RefCell<Option<adw::TimedAnimation>>) {
        if let Some(prev) = slot.borrow_mut().take() {
            prev.skip();
        }
    }

    fn fade_in_widget(
        slot: &RefCell<Option<adw::TimedAnimation>>, widget: &gtk::Widget, duration_ms: u32,
    ) {
        Self::stop_animation(slot);
        widget.set_opacity(0.0);
        let target = adw::PropertyAnimationTarget::new(widget, "opacity");
        let anim = adw::TimedAnimation::new(widget, 0.0, 1.0, duration_ms, target);
        anim.set_easing(adw::Easing::EaseOutCubic);
        anim.play();
        slot.replace(Some(anim));
    }

    fn sync_active_poster(&self, item_id: &str, animate_in: bool) {
        let imp = self.imp();
        if let Some(paintable) = imp.poster_cache.borrow().get(item_id).cloned() {
            let was_visible = imp.poster_hover.is_visible();
            imp.poster_picture.set_paintable(Some(&paintable));
            imp.poster_hover.set_visible(true);
            if animate_in && !was_visible {
                Self::fade_in_widget(
                    &imp.poster_fade,
                    imp.poster_picture.upcast_ref::<gtk::Widget>(),
                    220,
                );
            } else {
                Self::stop_animation(&imp.poster_fade);
                imp.poster_picture.set_opacity(1.0);
            }
        } else {
            Self::stop_animation(&imp.poster_fade);
            imp.poster_picture.set_paintable(None::<&gdk::Paintable>);
            imp.poster_hover.set_visible(false);
        }
    }

    fn sync_active_logo(&self, item_id: &str, animate_in: bool) {
        let imp = self.imp();
        if let Some(paintable) = imp.logo_cache.borrow().get(item_id).cloned() {
            let was_visible = imp.hero_logo_frame.is_visible();
            let iw = paintable.intrinsic_width().max(1) as f32;
            let ih = paintable.intrinsic_height().max(1) as f32;
            let scale = (MAX_LOGO_WIDTH / iw).min(MAX_LOGO_HEIGHT / ih).min(1.0);
            let w = (iw * scale).round().max(1.0) as i32;
            let h = (ih * scale).round().max(1.0) as i32;
            imp.hero_logo_frame.set_fixed_size(w, h);
            imp.hero_logo.set_paintable(Some(&paintable));
            imp.hero_logo_frame.set_visible(true);
            imp.hero_title.set_visible(false);
            if animate_in && !was_visible {
                Self::fade_in_widget(
                    &imp.logo_fade,
                    imp.hero_logo.upcast_ref::<gtk::Widget>(),
                    240,
                );
            } else {
                Self::stop_animation(&imp.logo_fade);
                imp.hero_logo.set_opacity(1.0);
            }
        } else {
            Self::stop_animation(&imp.logo_fade);
            imp.hero_logo.set_paintable(None::<&gdk::Paintable>);
            imp.hero_logo_frame.set_visible(false);
            imp.hero_title.set_visible(true);
        }
    }

    fn sync_active_hud(&self) {
        let imp = self.imp();
        let Some(item) = imp.stage.active_item() else {
            return;
        };

        let item_id = item.id();
        self.sync_active_poster(&item_id, false);

        let is_episode = item.item_type() == EPISODE;
        let pos_secs = item.playback_position_ticks() / 10_000_000;
        let run_secs = item.run_time_ticks() / 10_000_000;
        let progress = (item.played_percentage() / 100.0).clamp(0.0, 1.0);

        if is_episode {
            let series_title = item.series_name().unwrap_or_else(|| item.name());
            imp.hero_title.set_label(&series_title);

            let episode_name = item.name();
            let show_sub = !episode_name.trim().is_empty() && episode_name != series_title;
            imp.hero_subtitle.set_label(&episode_name);
            imp.hero_subtitle.set_visible(show_sub);
        } else {
            imp.hero_title.set_label(&item.name());
            let sub = if pos_secs > 0 {
                format!("{} {}", gettext("Resume"), format_duration(pos_secs as i64))
            } else if let Some(tagline) = item
                .tagline()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
            {
                tagline
            } else if item.production_year() > 0 {
                item.production_year().to_string()
            } else {
                String::new()
            };
            imp.hero_subtitle.set_label(&sub);
            imp.hero_subtitle.set_visible(!sub.is_empty());
        }

        self.sync_active_logo(&item_id, false);

        let rating = item
            .rating()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty() && r != "0.0");
        if let Some(rating) = rating {
            imp.rating_label.set_label(&rating);
            imp.rating_box.set_visible(true);
        } else {
            imp.rating_box.set_visible(false);
        }

        let meta = if pos_secs > 0 && run_secs > pos_secs {
            let rem = (run_secs - pos_secs) as i64;
            format!("{} {}", format_duration(rem), gettext("left"))
        } else if pos_secs > 0 {
            format!("{} {}", gettext("Resume"), format_duration(pos_secs as i64))
        } else if progress > 0.005 {
            format!("{}%", (progress * 100.0).round() as i32)
        } else if run_secs > 0 {
            format_duration(run_secs as i64)
        } else {
            String::new()
        };
        imp.meta_label.set_label(&meta);
        imp.meta_label.set_visible(!meta.is_empty());
        imp.eyebrow_box
            .set_visible(imp.rating_box.is_visible() || imp.meta_label.is_visible());

        let overview = item
            .overview()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        imp.hero_overview.set_label(&overview);
        imp.hero_overview.set_visible(!overview.is_empty());

        if progress > 0.005 {
            imp.play_progress.animate_to(progress);
        } else {
            imp.play_progress.clear();
        }

        let tooltip = if pos_secs > 0 {
            format!("{} {}", gettext("Resume"), format_duration(pos_secs as i64))
        } else {
            gettext("Play")
        };
        imp.play_button.set_tooltip_text(Some(&tooltip));
    }

    fn open_active_details(&self) {
        if let Some(item) = self.imp().stage.active_item() {
            item.activate(self);
        }
    }

    #[template_callback]
    fn on_play_clicked(&self) {
        let Some(item) = self.imp().stage.active_item() else {
            return;
        };
        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                item.play_video(&obj).await;
            }
        ));
    }
}

impl TuItemBasic for ResumeCarousel {
    fn item(&self) -> TuItem {
        self.imp().stage.active_item().unwrap_or_default()
    }
}

impl TuItemMenuPrelude for ResumeCarousel {
    fn popover(&self) -> &RefCell<Option<gtk::PopoverMenu>> {
        &self.imp().popover
    }
}
