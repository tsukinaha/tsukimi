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

        pub all_raw_items: RefCell<Vec<SimpleListItem>>,
        pub all_tu_items: RefCell<Vec<TuItem>>,
        pub current_page: Cell<usize>,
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

            self.stage.connect_page_requested(glib::clone!(
                #[weak]
                obj,
                move |_, target_page| {
                    obj.go_to_page(target_page as usize);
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
            self.all_raw_items.borrow_mut().clear();
            self.all_tu_items.borrow_mut().clear();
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
            imp.all_raw_items.borrow_mut().clear();
            imp.all_tu_items.borrow_mut().clear();
            imp.current_page.set(0);
            imp.poster_cache.borrow_mut().clear();
            imp.logo_cache.borrow_mut().clear();
            imp.revealer.set_reveal_child(false);
            self.set_visible(false);
            imp.stage.set_page_info(0, 1);
            imp.stage.retain_cached_ids(&[]);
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
        let all_ids: Vec<String> = tu_items.iter().map(|it| it.id()).collect();

        imp.all_raw_items.replace(items);
        imp.all_tu_items.replace(tu_items);
        imp.stage.retain_cached_ids(&all_ids);
        imp.poster_cache
            .borrow_mut()
            .retain(|id, _| all_ids.contains(id));
        imp.logo_cache
            .borrow_mut()
            .retain(|id, _| all_ids.contains(id));

        let page_count = self.page_count();
        let page = imp.current_page.get().min(page_count.saturating_sub(1));
        imp.current_page.set(page);

        self.apply_page(page, 0);
        self.set_visible(true);
        imp.revealer.set_reveal_child(true);
    }

    pub fn remove_item(&self, item_id: &str) {
        let imp = self.imp();
        imp.poster_cache.borrow_mut().remove(item_id);
        imp.logo_cache.borrow_mut().remove(item_id);

        let removed = {
            let mut raw = imp.all_raw_items.borrow_mut();
            let mut tu = imp.all_tu_items.borrow_mut();
            if let Some(pos) = tu.iter().position(|it| it.id() == item_id) {
                tu.remove(pos);
                if pos < raw.len() {
                    raw.remove(pos);
                }
                true
            } else {
                false
            }
        };

        if !removed {
            return;
        }

        let total = imp.all_tu_items.borrow().len();
        if total == 0 {
            imp.current_page.set(0);
            imp.revealer.set_reveal_child(false);
            self.set_visible(false);
            imp.stage.set_page_info(0, 1);
            imp.stage.retain_cached_ids(&[]);
            imp.stage.set_items(Vec::new());
            return;
        }

        let page_count = self.page_count();
        let prev_page = imp.current_page.get();
        let next_page = prev_page.min(page_count - 1);
        imp.current_page.set(next_page);
        let dir = if next_page < prev_page { -1 } else { 0 };
        self.apply_page(next_page, dir);
    }

    fn page_count(&self) -> usize {
        let total = self.imp().all_tu_items.borrow().len();
        total.div_ceil(slice_stage::MAX_CAROUSEL_SLIDES).max(1)
    }

    fn go_to_page(&self, target_page: usize) {
        let imp = self.imp();
        let page_count = self.page_count();
        if page_count <= 1 {
            return;
        }
        let target = target_page.min(page_count - 1);
        let current = imp.current_page.get();
        if target == current {
            return;
        }
        let dir = if (current == page_count - 1 && target == 0)
            || (target > current && !(current == 0 && target == page_count - 1))
        {
            1
        } else {
            -1
        };
        imp.current_page.set(target);
        self.apply_page(target, dir);
    }

    fn apply_page(&self, page: usize, page_dir: i32) {
        let imp = self.imp();
        let page_size = slice_stage::MAX_CAROUSEL_SLIDES;
        let page_count = self.page_count();
        let (page_raw, page_tu, next_page_raw, next_page_tu) = {
            let raw = imp.all_raw_items.borrow();
            let tu = imp.all_tu_items.borrow();
            let start = (page * page_size).min(tu.len());
            let end = (start + page_size).min(tu.len());
            let page_raw = raw.get(start..end).unwrap_or(&[]).to_vec();
            let page_tu = tu[start..end].to_vec();

            let (next_raw, next_tu) = if page_count > 1 {
                let next_p = (page + 1) % page_count;
                let n_start = (next_p * page_size).min(tu.len());
                let n_end = (n_start + page_size).min(tu.len());
                (
                    raw.get(n_start..n_end).unwrap_or(&[]).to_vec(),
                    tu[n_start..n_end].to_vec(),
                )
            } else {
                (Vec::new(), Vec::new())
            };

            (page_raw, page_tu, next_raw, next_tu)
        };

        let keep_ids: Vec<String> = page_tu
            .iter()
            .chain(next_page_tu.iter())
            .map(TuItem::id)
            .collect();
        imp.stage.retain_cached_ids(&keep_ids);
        imp.poster_cache
            .borrow_mut()
            .retain(|id, _| keep_ids.contains(id));
        imp.logo_cache
            .borrow_mut()
            .retain(|id, _| keep_ids.contains(id));

        imp.stage.set_page_info(page, page_count);
        self.preload_hud_images(&page_raw, &page_tu, &next_page_raw, &next_page_tu);
        imp.stage.set_items_with_transition(page_tu, page_dir);
        if !next_page_tu.is_empty() {
            imp.stage.preload_backdrops(&next_page_tu);
        }
        self.sync_active_hud();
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

    fn preload_hud_images(
        &self, raw_items: &[SimpleListItem], tu_items: &[TuItem],
        next_raw_items: &[SimpleListItem], next_tu_items: &[TuItem],
    ) {
        let imp = self.imp();
        let generation = imp.image_generation.get().wrapping_add(1);
        imp.image_generation.set(generation);

        for cancellable in imp.image_cancellables.borrow_mut().drain(..) {
            cancellable.cancel();
        }

        let poster_opts = CardOptions {
            shape: CardShape::Portrait,
            prefer_thumb: false,
            prefer_parent_poster: true,
        };

        for (raw, item) in raw_items
            .iter()
            .zip(tu_items.iter())
            .chain(next_raw_items.iter().zip(next_tu_items.iter()))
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
