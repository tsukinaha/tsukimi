mod fraction_cap_bin;
mod hero;
mod media_info;
mod percent_clamp;
mod playback_selectors;
mod sections;

pub use playback_selectors::ItemPlaybackSelectors;
pub use sections::{
    ItemSections,
    SectionSlot,
};

use adw::{
    prelude::*,
    subclass::prelude::*,
};
use chrono::Utc;
use gettextrs::gettext;
use glib::Object;
use gtk::{
    gio,
    glib,
};

use super::{
    song_widget::{
        SongWidget,
        State,
        format_duration,
    },
    utils::{
        GlobalToast,
        run_time_ticks_to_label,
    },
    window::Window,
};
use crate::{
    bing_song_model,
    client::{
        error::UserFacingError,
        jellyfin_client::JELLYFIN_CLIENT,
        picture_source::PictureSource,
        structs::*,
    },
    ui::{
        provider::tu_item::{
            TuItem,
            item_type::{
                ACTOR,
                ADULT_VIDEO,
                AUDIO,
                BOX_SET,
                DIRECTOR,
                EPISODE,
                GUEST_STAR,
                MOVIE,
                MUSIC_ALBUM,
                MUSIC_ARTIST,
                MUSIC_VIDEO,
                PERSON,
                PLAYLIST,
                PRODUCER,
                SEASON,
                SERIES,
                TV_CHANNEL,
                VIDEO,
                WRITER,
            },
        },
        widgets::{
            hero_transition::HeroStage,
            tu_item::{
                CardOptions,
                CardShape,
                select_backdrop_picture_source,
                select_logo_picture_source,
                select_picture_source,
            },
        },
    },
    utils::{
        CacheEvent,
        CachePolicy,
        fetch_with_cache,
        resolve_picture_file,
        spawn,
        spawn_tokio,
    },
};

use fraction_cap_bin::FractionCapBin;
use hero::ItemHero;
use percent_clamp::PercentClamp;
pub(crate) use playback_selectors::subtitle_display_labels;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ItemViewMode {
    Series,
    Season,
    Movie,
    Album,
    Person,
    BoxSet,
    DirectPlay,
    Other,
}

impl ItemViewMode {
    fn from_item(item: &TuItem) -> Self {
        match item.item_type().as_str() {
            SERIES => Self::Series,
            EPISODE if item.series_name().is_some() => Self::Series,
            SEASON => Self::Season,
            MOVIE | VIDEO | MUSIC_VIDEO | ADULT_VIDEO | EPISODE => Self::Movie,
            MUSIC_ALBUM | PLAYLIST => Self::Album,
            PERSON | ACTOR | DIRECTOR | WRITER | PRODUCER | GUEST_STAR | MUSIC_ARTIST => {
                Self::Person
            }
            BOX_SET => Self::BoxSet,
            AUDIO | TV_CHANNEL => Self::DirectPlay,
            _ => Self::Other,
        }
    }

    fn has_episode_panel(self) -> bool {
        matches!(self, Self::Series | Self::Season)
    }

    fn has_video_selectors(self) -> bool {
        matches!(self, Self::Series | Self::Season | Self::Movie)
    }

    fn has_play_button(self) -> bool {
        matches!(
            self,
            Self::Series | Self::Season | Self::Movie | Self::Album | Self::DirectPlay
        )
    }

    fn overview_max_lines(self) -> i32 {
        match self {
            Self::Person | Self::BoxSet | Self::Other => 6,
            _ => 4,
        }
    }
}

pub(crate) mod imp {
    use std::cell::{
        Cell,
        OnceCell,
        RefCell,
    };

    use adw::subclass::prelude::*;
    use glib::subclass::InitializingObject;
    use gtk::{
        CompositeTemplate,
        glib,
        prelude::*,
    };

    use super::{
        FractionCapBin,
        ItemHero,
        ItemSections,
        ItemViewMode,
        PercentClamp,
        SimpleListItem,
        gettext,
    };
    use crate::{
        ui::{
            provider::tu_item::TuItem,
            widgets::{
                EpisodePanel,
                fixed_bin::FixedBin,
                hero_transition::HeroTarget,
                hover_scale::HoverScale,
                item_actionbox::ItemActionsBox,
            },
        },
        utils::spawn,
    };

    #[derive(CompositeTemplate, Default, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/item.ui")]
    #[properties(wrapper_type = super::ItemPage)]
    pub struct ItemPage {
        #[property(get, set, construct_only)]
        pub item: OnceCell<TuItem>,

        #[template_child]
        pub floating_header: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub backdrop_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub detail_scrolled: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub hero_overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub hero_content_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub hero_header_row: TemplateChild<gtk::Box>,
        #[template_child]
        pub hero_info_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub title_row: TemplateChild<gtk::Box>,
        #[template_child]
        pub actions_row: TemplateChild<gtk::Box>,
        #[template_child]
        pub poster_frame: TemplateChild<FixedBin>,
        #[template_child]
        pub poster_target: TemplateChild<HeroTarget>,
        #[template_child]
        pub poster_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub hero_split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub line1: TemplateChild<gtk::Label>,
        #[template_child]
        pub actionbox: TemplateChild<ItemActionsBox>,
        #[template_child]
        pub sections: TemplateChild<ItemSections>,

        #[property(get, set, construct_only)]
        pub name: RefCell<Option<String>>,

        #[property(get, set, nullable)]
        pub current_item: RefCell<Option<TuItem>>,

        #[property(get, set, nullable)]
        pub current_season: RefCell<Option<String>>,
        #[property(get, set, nullable)]
        pub play_session_id: RefCell<Option<String>>,

        pub hero: OnceCell<ItemHero>,
        pub episode_panel: OnceCell<EpisodePanel>,
        pub season_list_vec: RefCell<Vec<SimpleListItem>>,
        pub episode_list_vec: RefCell<Vec<SimpleListItem>>,

        pub intro_generation: Cell<u64>,
        pub season_generation: Cell<u64>,
        pub season_initialized: Cell<bool>,
        pub season_episodes_requested: Cell<bool>,
        pub expect_backdrop: Cell<bool>,
        pub setup_started: Cell<bool>,
        pub backdrop_loading: Cell<bool>,
        pub hero_margin_sync_scheduled: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ItemPage {
        const NAME: &'static str = "ItemPage";
        type Type = super::ItemPage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            HeroTarget::ensure_type();
            ItemSections::ensure_type();
            FractionCapBin::ensure_type();
            PercentClamp::ensure_type();
            FixedBin::ensure_type();
            HoverScale::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for ItemPage {
        fn constructed(&self) {
            self.parent_constructed();

            self.hero_overlay
                .set_measure_overlay(&*self.hero_split, true);

            let hero = ItemHero::new(
                self.hero_overlay.get(),
                self.backdrop_bin.get(),
                self.hero_content_box.get(),
                self.hero_info_box.get(),
                self.title_row.get(),
                self.actions_row.get(),
                self.poster_frame.get(),
                self.poster_bin.get(),
            );
            let _ = self.hero.set(hero);

            let obj = self.obj();
            let mode = obj.view_mode();

            let expect_backdrop = super::select_backdrop_picture_source(&obj.item()).is_some()
                || matches!(
                    mode,
                    ItemViewMode::Series | ItemViewMode::Season | ItemViewMode::Movie
                );
            self.expect_backdrop.set(expect_backdrop);

            if let Some(viewport) = self.detail_scrolled.child() {
                viewport.set_overflow(gtk::Overflow::Visible);
            }

            let detail_vadj = self.detail_scrolled.vadjustment();
            detail_vadj.connect_value_changed(glib::clone!(
                #[weak]
                obj,
                move |adj| {
                    obj.sync_header_scroll_state(adj.value());
                }
            ));
            detail_vadj.connect_page_size_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.sync_hero_top_margin();
                    obj.schedule_hero_top_margin_sync();
                }
            ));

            self.hero_header_row.connect_map(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    obj.sync_hero_top_margin();
                    obj.schedule_hero_top_margin_sync();
                }
            ));

            if obj.is_square_poster() {
                obj.hero().set_poster_size(264, 264);
            }

            let item = obj.item();
            if mode == ItemViewMode::Series
                && let Some(series_name) = item.series_name()
            {
                self.line1.set_text(&series_name);
            } else {
                self.line1.set_text(&item.name());
            }
            if !(mode == ItemViewMode::Series && item.item_type() == super::EPISODE) {
                obj.hero().set_poster(&item, obj.poster_card_options());
            }

            if mode.has_play_button() {
                let initial_sensitive = matches!(mode, ItemViewMode::DirectPlay);
                obj.hero().ensure_play_button(
                    initial_sensitive,
                    glib::clone!(
                        #[weak]
                        obj,
                        move || {
                            crate::utils::spawn(async move {
                                obj.play_cb().await;
                            });
                        }
                    ),
                );
            }

            if mode.has_video_selectors() {
                let selectors = obj.hero().ensure_playback_selectors();
                selectors.connect_source_changed(glib::clone!(
                    #[weak]
                    obj,
                    move |source_id| {
                        obj.imp().sections.select_media_source(source_id);
                    }
                ));
            }

            if mode.has_episode_panel() {
                obj.hero().set_episode_line(Some(&gettext("Loading...")));
                obj.ensure_episode_panel(mode == ItemViewMode::Season);
            }

            self.actionbox.set_is_playable(matches!(
                mode,
                ItemViewMode::Series | ItemViewMode::Movie | ItemViewMode::DirectPlay
            ));
        }
    }

    impl WidgetImpl for ItemPage {}
    impl WindowImpl for ItemPage {}
    impl ApplicationWindowImpl for ItemPage {}
    impl adw::subclass::navigation_page::NavigationPageImpl for ItemPage {
        fn shown(&self) {
            self.parent_shown();
            if !self.setup_started.replace(true) {
                let obj = self.obj();
                spawn(glib::clone!(
                    #[weak]
                    obj,
                    async move {
                        obj.setup().await;
                    }
                ));
            }
        }
    }
}

glib::wrapper! {
    pub struct ItemPage(ObjectSubclass<imp::ItemPage>)
        @extends gtk::ApplicationWindow, gtk::Window, gtk::Widget, adw::NavigationPage,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl ItemPage {
    pub fn new(item: &TuItem) -> Self {
        Object::builder().property("item", item).build()
    }

    pub fn poster_hero_target(&self) -> crate::ui::widgets::hero_transition::HeroTarget {
        self.imp().poster_target.get()
    }

    fn hero(&self) -> &ItemHero {
        self.imp()
            .hero
            .get()
            .expect("ItemHero initialized in constructed")
    }

    fn view_mode(&self) -> ItemViewMode {
        ItemViewMode::from_item(&self.item())
    }

    fn is_square_poster(&self) -> bool {
        matches!(
            self.item().item_type().as_str(),
            MUSIC_ALBUM | PLAYLIST | AUDIO
        )
    }

    fn poster_card_options(&self) -> CardOptions {
        CardOptions {
            shape: if self.is_square_poster() {
                CardShape::Square
            } else {
                CardShape::Portrait
            },
            ..Default::default()
        }
    }

    fn song_view_type(&self) -> SongWidgetView {
        if self.item().item_type() == MUSIC_ALBUM {
            SongWidgetView::MusicAlbumItem
        } else {
            SongWidgetView::PlaylistItem
        }
    }

    fn ensure_episode_panel(&self, single_season: bool) {
        let imp = self.imp();
        let panel = imp.episode_panel.get_or_init(|| {
            let panel = crate::ui::widgets::EpisodePanel::new();
            let obj = self.clone();

            panel.connect_season_changed(glib::clone!(
                #[weak]
                obj,
                move |_, _| {
                    spawn(async move {
                        obj.load_selected_season().await;
                    });
                }
            ));

            panel.connect_season_view_more(glib::clone!(
                #[weak]
                obj,
                move |_, idx| {
                    obj.on_season_view_more_clicked(idx as usize);
                }
            ));

            panel.connect_episode_activated(glib::clone!(
                #[weak]
                obj,
                move |_, ep_id| {
                    let ep_id = ep_id.to_string();
                    spawn(async move {
                        obj.on_episode_activated(&ep_id, false).await;
                    });
                }
            ));

            panel.connect_episode_play_requested(glib::clone!(
                #[weak]
                obj,
                move |_, ep_id| {
                    let ep_id = ep_id.to_string();
                    spawn(async move {
                        obj.on_episode_activated(&ep_id, true).await;
                    });
                }
            ));

            imp.hero_split.set_sidebar(Some(&panel));
            imp.hero_split.set_show_sidebar(true);
            imp.sections
                .set_right_fade_boundary(Some(panel.upcast_ref()));
            panel
        });

        panel.set_season_selector_visible(!single_season);
    }

    fn episode_panel(&self) -> Option<&crate::ui::widgets::EpisodePanel> {
        self.imp().episode_panel.get()
    }

    pub async fn setup(&self) {
        let item = self.item();
        let mode = self.view_mode();
        let type_ = item.item_type();
        let backdrop_source = select_backdrop_picture_source(&item);
        let imp = self.imp();

        match mode {
            ItemViewMode::Series => {
                if let Some(series_name) = item.series_name() {
                    imp.line1.set_text(&series_name);
                } else {
                    imp.line1.set_text(&item.name());
                }

                if type_ != EPISODE {
                    self.hero().set_poster(&item, self.poster_card_options());
                }

                if type_ == SERIES {
                    let series_id = item.id();
                    imp.actionbox.set_id(Some(series_id.to_owned()));
                    imp.actionbox.set_item_type(type_);
                    futures_util::join!(
                        self.setup_item(&series_id, backdrop_source),
                        self.setup_seasons(&series_id),
                        self.setup_series_next_up(&series_id),
                    );
                } else {
                    let series_id = item.series_id().unwrap_or(item.id());
                    let initial_season_id = item.season_id();
                    self.set_current_item(Some(&item));
                    spawn(glib::clone!(
                        #[weak(rename_to = obj)]
                        self,
                        #[weak]
                        item,
                        async move {
                            obj.set_intro::<false>(&item).await;
                        }
                    ));

                    imp.actionbox.set_id(Some(series_id.to_owned()));
                    imp.actionbox.set_item_type(SERIES);
                    futures_util::join!(
                        self.setup_item(&series_id, backdrop_source),
                        self.setup_seasons(&series_id),
                        async {
                            if let Some(season_id) = initial_season_id
                                && !season_id.is_empty()
                            {
                                let generation = self.next_season_generation();
                                self.load_season_episodes_by_id(&season_id, generation)
                                    .await;
                            }
                        },
                    );
                }
            }
            ItemViewMode::Season => {
                let season_id = item.id();
                imp.line1.set_text(&item.name());
                if let Some(series_name) = item.series_name() {
                    self.hero().set_tagline(Some(&series_name));
                }
                self.hero().set_poster(&item, self.poster_card_options());

                imp.actionbox.set_id(Some(season_id.to_owned()));
                imp.actionbox.set_item_type(SEASON);
                imp.actionbox.set_btn_active(item.is_favorite());

                let series_id = item.series_id();
                futures_util::join!(
                    self.setup_background_and_overview(&season_id, backdrop_source),
                    async {
                        if let Some(series_id) = series_id {
                            self.load_single_season(&series_id, &season_id).await;
                        }
                    },
                );
            }
            ItemViewMode::Movie => {
                let id = item.id();
                imp.line1.set_text(&item.name());
                self.hero().set_poster(&item, self.poster_card_options());
                self.set_current_item(Some(&item));

                spawn(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        obj.set_intro::<true>(&item).await;
                    }
                ));

                imp.actionbox.set_id(Some(id.to_owned()));
                imp.actionbox.set_item_type(type_);
                self.setup_item(&id, backdrop_source).await;
            }
            ItemViewMode::Album => {
                let id = item.id();
                imp.line1.set_text(&item.name());
                imp.actionbox.set_id(Some(id.to_owned()));
                imp.actionbox.set_item_type(type_);
                imp.actionbox.set_btn_active(item.is_favorite());

                self.hero().set_poster(&item, self.poster_card_options());
                self.setup_album_header(&item);

                futures_util::join!(
                    async {
                        if let Some(backdrop_source) = backdrop_source {
                            self.setup_background(backdrop_source).await;
                        } else {
                            self.set_rootpic_from_poster(&item).await;
                        }
                    },
                    self.set_overview(&id),
                    self.load_album_songs(&id),
                    self.load_album_lists(&id),
                );
            }
            ItemViewMode::Person => {
                let id = item.id();
                imp.line1.set_text(&item.name());
                imp.actionbox.set_id(Some(id.to_owned()));
                imp.actionbox.set_item_type(type_);
                imp.actionbox.set_btn_active(item.is_favorite());
                self.hero().set_poster(&item, self.poster_card_options());

                futures_util::join!(
                    self.setup_background_and_overview(&id, backdrop_source),
                    self.load_actor_list(&id, "Movie", SectionSlot::Movies),
                    self.load_actor_list(&id, "Series", SectionSlot::Series),
                    self.load_actor_list(&id, "Episode", SectionSlot::Episodes),
                    self.load_actor_list(&id, "Video", SectionSlot::Videos),
                );
            }
            ItemViewMode::BoxSet => {
                let id = item.id();
                imp.line1.set_text(&item.name());
                imp.actionbox.set_id(Some(id.to_owned()));
                imp.actionbox.set_item_type(type_);
                imp.actionbox.set_btn_active(item.is_favorite());
                self.hero().set_poster(&item, self.poster_card_options());

                futures_util::join!(
                    self.setup_background_and_overview(&id, backdrop_source),
                    self.load_boxset_items(&id),
                );
            }
            ItemViewMode::DirectPlay | ItemViewMode::Other => {
                let id = item.id();
                imp.line1.set_text(&item.name());
                imp.actionbox.set_id(Some(id.to_owned()));
                imp.actionbox.set_item_type(type_);
                imp.actionbox.set_btn_active(item.is_favorite());
                self.hero().set_poster(&item, self.poster_card_options());

                self.setup_background_and_overview(&id, backdrop_source)
                    .await;
            }
        }
    }

    pub async fn update_intro(&self, current_item: TuItem) {
        let id = current_item.id();
        let current_item =
            match spawn_tokio(async move { JELLYFIN_CLIENT.get_item_info(&id).await }).await {
                Ok(item) => TuItem::from_simple(item),
                Err(e) => {
                    self.toast(e.to_user_facing());
                    current_item
                }
            };

        match self.view_mode() {
            ItemViewMode::Series => {
                self.set_intro::<false>(&current_item).await;
                if let Some(season_id) = current_item.season_id()
                    && self.current_season().as_deref() != Some(season_id.as_str())
                    && let Some(idx) = self.season_index_by_id(&season_id)
                {
                    self.select_season_silently(idx as u32);
                }
                self.load_selected_season().await;
            }
            ItemViewMode::Season => {
                self.set_intro::<false>(&current_item).await;
                let season_id = self.item().id();
                if let Some(series_id) =
                    self.item().series_id().or_else(|| current_item.series_id())
                {
                    self.load_single_season(&series_id, &season_id).await;
                }
            }
            ItemViewMode::Movie => {
                self.set_intro::<true>(&current_item).await;
            }
            _ => {}
        }
    }

    async fn setup_background_and_overview(
        &self, id: &str, backdrop_source: Option<PictureSource>,
    ) {
        futures_util::join!(
            async {
                if let Some(backdrop_source) = backdrop_source {
                    self.setup_background(backdrop_source).await;
                }
            },
            self.set_overview(id),
        );
    }

    async fn setup_item(&self, id: &str, backdrop_source: Option<PictureSource>) {
        futures_util::join!(
            self.setup_background_and_overview(id, backdrop_source),
            self.set_lists(id),
        );
    }

    fn set_no_episode_selected(&self) {
        self.set_current_item(None::<TuItem>);
        let hero = self.hero();
        hero.set_episode_line(Some(&gettext("No episode selected")));
        hero.set_play_label(&gettext("Select an episode"));
        hero.set_play_sensitive(false);
        hero.set_loading(false);
    }

    fn next_intro_generation(&self) -> u64 {
        let generation = self.imp().intro_generation.get().wrapping_add(1);
        self.imp().intro_generation.set(generation);
        generation
    }

    fn next_season_generation(&self) -> u64 {
        let generation = self.imp().season_generation.get().wrapping_add(1);
        self.imp().season_generation.set(generation);
        generation
    }

    async fn set_intro<const IS_VIDEO: bool>(&self, intro: &TuItem) {
        let generation = self.next_intro_generation();
        let intro_id = intro.id();
        let hero = self.hero();

        self.set_current_item(Some(intro));
        if let Some(panel) = self.episode_panel() {
            panel.set_selected_episode_id(Some(&intro_id));
        }
        self.set_now_item::<IS_VIDEO>(intro);

        hero.set_play_sensitive(false);
        hero.set_loading(true);

        let intro_id_clone = intro_id.to_owned();
        let playback = match spawn_tokio(async move {
            JELLYFIN_CLIENT
                .get_playbackinfo(&intro_id_clone, None, None, false)
                .await
        })
        .await
        {
            Ok(playback) => playback,
            Err(e) => {
                if self.imp().intro_generation.get() == generation {
                    hero.set_loading(false);
                    self.toast(e.to_user_facing());
                }
                return;
            }
        };

        if self.imp().intro_generation.get() != generation {
            return;
        }

        HeroStage::wait_for_widget_transition(self).await;
        if self.imp().intro_generation.get() != generation {
            return;
        }

        if let Some(selectors) = hero.playback_selectors() {
            selectors.set_playback_info(&playback);
        }
        self.set_play_session_id(playback.play_session_id.to_owned());

        hero.set_play_sensitive(true);
        hero.set_loading(false);

        self.imp()
            .sections
            .set_media_info(playback.media_sources, None);
        if let Some(source_id) = hero
            .playback_selectors()
            .and_then(|selectors| selectors.selected_source_id())
        {
            self.imp().sections.select_media_source(&source_id);
        }
        self.schedule_hero_top_margin_sync();
    }

    fn season_index_by_id(&self, season_id: &str) -> Option<usize> {
        self.imp()
            .season_list_vec
            .borrow()
            .iter()
            .position(|season| season.id == season_id)
    }

    fn select_season_silently(&self, index: u32) {
        if let Some(panel) = self.episode_panel() {
            panel.select_season_silently(index);
        }
    }

    async fn load_single_season(&self, series_id: &str, season_id: &str) {
        let Some(panel) = self.episode_panel() else {
            return;
        };
        let imp = self.imp();
        imp.season_episodes_requested.set(true);
        let generation = self.next_season_generation();

        if imp.episode_list_vec.borrow().is_empty() {
            panel.set_loading();
        }
        self.set_current_season(Some(season_id.to_owned()));

        let series_id = series_id.to_owned();
        let season_id_owned = season_id.to_owned();
        let mut events = fetch_with_cache(
            &format!("season_{season_id_owned}"),
            CachePolicy::ReadCacheAndRefresh,
            async move {
                JELLYFIN_CLIENT
                    .get_episodes_all(&series_id, &season_id_owned)
                    .await
            },
        )
        .await;

        let mut loaded_any = false;
        while let Some(event) = events.recv().await {
            HeroStage::wait_for_widget_transition(self).await;
            if self.imp().season_generation.get() != generation {
                return;
            }
            match event {
                CacheEvent::Data { data, .. } => {
                    loaded_any = true;
                    let items = data.items;
                    if self.current_item().is_none() {
                        if let Some(first) = first_episode_item(&items) {
                            let first_item = TuItem::from_simple(first.clone());
                            self.set_current_item(Some(&first_item));
                            spawn(glib::clone!(
                                #[weak(rename_to = obj)]
                                self,
                                #[strong]
                                first_item,
                                async move {
                                    obj.set_intro::<false>(&first_item).await;
                                }
                            ));
                        } else {
                            self.set_no_episode_selected();
                        }
                    }

                    let selected_id = self.current_item().map(|item| item.id());
                    imp.episode_list_vec.replace(items.clone());
                    panel.set_episodes(items, selected_id.as_deref(), false);
                }
                CacheEvent::Error(e) => {
                    if !loaded_any {
                        panel.set_fallback();
                        if self.current_item().is_none() {
                            self.set_no_episode_selected();
                        }
                    }
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    async fn load_selected_season(&self) {
        if self.view_mode() != ItemViewMode::Series {
            return;
        }
        let Some(panel) = self.episode_panel() else {
            return;
        };

        let imp = self.imp();
        let generation = self.next_season_generation();
        let position = panel.selected_season_index();

        let season_id = {
            let season_list = imp.season_list_vec.borrow();
            let Some(season) = season_list.get(position) else {
                drop(season_list);
                self.set_current_season(None::<String>);
                imp.episode_list_vec.replace(Vec::new());
                panel.set_fallback();
                if self.current_item().is_none() {
                    self.set_no_episode_selected();
                }
                return;
            };
            season.id.to_owned()
        };

        self.load_season_episodes_by_id(&season_id, generation)
            .await;
    }

    async fn load_season_episodes_by_id(&self, season_id: &str, generation: u64) {
        let Some(panel) = self.episode_panel() else {
            return;
        };
        let item = self.item();
        let imp = self.imp();
        imp.season_episodes_requested.set(true);

        let season_changed = self.current_season().as_deref() != Some(season_id);
        if season_changed && !imp.episode_list_vec.borrow().is_empty() {
            panel.set_loading();
        }
        self.set_current_season(Some(season_id.to_owned()));

        let series_id = item.series_id().unwrap_or(item.id());
        let season_id = season_id.to_owned();
        let mut events = fetch_with_cache(
            &format!("season_{season_id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move {
                JELLYFIN_CLIENT
                    .get_episodes_all(&series_id, &season_id)
                    .await
            },
        )
        .await;

        let mut loaded_any = false;
        while let Some(event) = events.recv().await {
            HeroStage::wait_for_widget_transition(self).await;
            if self.imp().season_generation.get() != generation {
                return;
            }
            match event {
                CacheEvent::Data { data, .. } => {
                    let is_initial_batch = !loaded_any;
                    loaded_any = true;
                    let items = data.items;
                    if self.current_item().is_none() {
                        if let Some(first) = first_episode_item(&items) {
                            let first_item = TuItem::from_simple(first.clone());
                            self.set_current_item(Some(&first_item));
                            spawn(glib::clone!(
                                #[weak(rename_to = obj)]
                                self,
                                #[strong]
                                first_item,
                                async move {
                                    obj.set_intro::<false>(&first_item).await;
                                }
                            ));
                        } else {
                            self.set_no_episode_selected();
                        }
                    }

                    let selected_id = self.current_item().and_then(|current_item| {
                        (self.current_season() == current_item.season_id())
                            .then(|| current_item.id())
                    });

                    imp.episode_list_vec.replace(items.clone());
                    panel.set_episodes(
                        items,
                        selected_id.as_deref(),
                        season_changed && is_initial_batch,
                    );
                }
                CacheEvent::Error(e) => {
                    if !loaded_any {
                        panel.set_fallback();
                        if self.current_item().is_none() {
                            self.set_no_episode_selected();
                        }
                    }
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    async fn on_episode_activated(&self, episode_id: &str, auto_play: bool) {
        if auto_play
            && self
                .current_item()
                .is_some_and(|cur| cur.id() == episode_id)
            && self.hero().is_play_sensitive()
        {
            self.play_cb().await;
            return;
        }

        let episode = self
            .imp()
            .episode_list_vec
            .borrow()
            .iter()
            .find(|ep| ep.id == episode_id)
            .cloned();
        let Some(episode) = episode else {
            return;
        };

        let item = TuItem::from_simple(episode);
        self.set_intro::<false>(&item).await;

        if auto_play
            && self
                .current_item()
                .is_some_and(|cur| cur.id() == episode_id)
            && self.hero().is_play_sensitive()
        {
            self.play_cb().await;
        }
    }

    async fn setup_series_next_up(&self, series_id: &str) {
        let Some(next_up) = self.fetch_shows_next_up(series_id).await else {
            if self.current_item().is_none() {
                self.hero().set_play_sensitive(false);
            }
            return;
        };

        self.set_current_item(Some(&next_up));
        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            #[strong]
            next_up,
            async move {
                obj.set_intro::<false>(&next_up).await;
            }
        ));

        if let Some(target_season_id) = next_up.season_id()
            && !target_season_id.is_empty()
            && self.imp().season_initialized.get()
            && self.current_season().as_deref() != Some(target_season_id.as_str())
            && let Some(idx) = self.season_index_by_id(&target_season_id)
        {
            let generation = self.next_season_generation();
            let target_for_load = target_season_id.clone();
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    obj.load_season_episodes_by_id(&target_for_load, generation)
                        .await;
                }
            ));
            HeroStage::wait_for_widget_transition(self).await;
            if self.current_season().as_deref() == Some(target_season_id.as_str()) {
                self.select_season_silently(idx as u32);
            }
        }
    }

    async fn fetch_shows_next_up(&self, id: &str) -> Option<TuItem> {
        let id = id.to_string();
        let next_up =
            match spawn_tokio(async move { JELLYFIN_CLIENT.get_shows_next_up(&id).await }).await {
                Ok(next_up) => next_up,
                Err(e) => {
                    self.toast(e.to_user_facing());
                    return None;
                }
            };

        let next_up_item = next_up.items.into_iter().next()?;
        Some(TuItem::from_simple(next_up_item))
    }

    fn set_now_item<const IS_VIDEO: bool>(&self, item: &TuItem) {
        let hero = self.hero();

        if !IS_VIDEO {
            hero.set_episode_line(Some(&format!(
                "S{}E{}: {}",
                item.parent_index_number(),
                item.index_number(),
                item.name()
            )));
        }

        let sec = item.playback_position_ticks() / 10_000_000;
        if sec > 10 {
            hero.set_play_label(&format!(
                "{} {}",
                gettext("Resume"),
                format_duration(sec as i64)
            ));
        } else {
            hero.set_play_label(&gettext("Play"));
        }

        hero.set_finishes_at(item.run_time_ticks(), item.playback_position_ticks());
    }

    fn setup_album_header(&self, item: &TuItem) {
        let hero = self.hero();
        if self.song_view_type() == SongWidgetView::MusicAlbumItem {
            let artist = item.albumartist_name();
            if !artist.is_empty() {
                hero.set_tagline(Some(&artist));
            }
            let mut summary = String::new();
            let year = item.production_year();
            if year > 0 {
                summary.push_str(&year.to_string());
                summary.push_str("  ");
            }
            let duration = item.run_time_ticks() / 10_000_000;
            if duration > 0 {
                summary.push_str(&format_duration(duration as i64));
            }
            hero.set_meta(None, None, summary.trim());
        } else {
            let duration = item.run_time_ticks();
            if duration > 0 {
                let label = run_time_ticks_to_label(duration);
                hero.set_meta(None, None, &label);
            }
        }
    }

    async fn set_rootpic_from_poster(&self, item: &TuItem) {
        let Some(source) = select_picture_source(item, self.poster_card_options()) else {
            return;
        };
        let Ok(file) = resolve_picture_file(source).await else {
            return;
        };
        HeroStage::wait_for_widget_transition(self).await;
        if !self.hero().has_backdrop()
            && let Some(window) = self.root().and_downcast::<Window>()
        {
            window.set_rootpic(file);
        }
    }

    async fn load_album_songs(&self, id: &str) {
        let view_type = self.song_view_type();
        let id = id.to_owned();

        let mut events = fetch_with_cache(
            &format!("audio_{id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move { JELLYFIN_CLIENT.get_songs(&id).await },
        )
        .await;

        while let Some(event) = events.recv().await {
            HeroStage::wait_for_widget_transition(self).await;
            match event {
                CacheEvent::Data { data: songs, .. } => {
                    let count = songs.items.len();
                    if view_type == SongWidgetView::PlaylistItem {
                        self.hero()
                            .set_tagline(Some(&format!("{count} {}", gettext("Songs"))));
                    }
                    self.hero().set_play_sensitive(count > 0);
                    self.imp().sections.set_songs(
                        view_type,
                        songs.items,
                        glib::clone!(
                            #[weak(rename_to = obj)]
                            self,
                            move |song_widget| {
                                obj.song_activated(song_widget);
                            }
                        ),
                    );
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    fn song_activated(&self, song_widget: SongWidget) {
        song_widget.set_state(State::Playing);
        let active_model = self.imp().sections.song_model();
        let active_core_song = song_widget.coresong();
        bing_song_model!(self, active_model, active_core_song);
    }

    async fn load_album_lists(&self, id: &str) {
        let artist_id = self.item().albumartist_id();
        let artist_name = self.item().albumartist_name();
        let more_from_fut = async {
            if self.song_view_type() != SongWidgetView::MusicAlbumItem || artist_id.is_empty() {
                return;
            }
            let id_owned = id.to_owned();
            let artist_id_owned = artist_id.clone();
            let title = format!("{} {}", gettext("More From"), artist_name);
            let mut events = fetch_with_cache(
                &format!("item_More From_{id_owned}"),
                CachePolicy::ReadCacheAndRefresh,
                async move {
                    JELLYFIN_CLIENT
                        .get_artist_albums(&id_owned, &artist_id_owned)
                        .await
                },
            )
            .await;

            while let Some(event) = events.recv().await {
                HeroStage::wait_for_widget_transition(self).await;
                match event {
                    CacheEvent::Data { data, .. } => {
                        self.imp().sections.set_hortu(
                            SectionSlot::MoreFromArtist,
                            &title,
                            CardShape::Auto,
                            data.items,
                            None,
                        );
                    }
                    CacheEvent::Error(e) => {
                        self.toast(e.to_user_facing());
                    }
                }
            }
        };

        futures_util::join!(
            self.sets(SectionSlot::Recommend, "Recommend", id),
            more_from_fut
        );
    }

    async fn load_actor_list(&self, id: &str, type_: &str, slot: SectionSlot) {
        let type_owned = type_.to_owned();
        let id_owned = id.to_owned();

        let mut events = fetch_with_cache(
            &format!("other_{type_owned}_{id_owned}"),
            CachePolicy::ReadCacheAndRefresh,
            async move {
                JELLYFIN_CLIENT
                    .get_actor_item_list(&id_owned, &type_owned)
                    .await
            },
        )
        .await;

        let title = gettext(type_);
        while let Some(event) = events.recv().await {
            HeroStage::wait_for_widget_transition(self).await;
            match event {
                CacheEvent::Data { data, .. } => {
                    let type_for_more = type_.to_owned();
                    let on_more: Box<dyn Fn(&gtk::Button) + 'static> = Box::new(glib::clone!(
                        #[weak(rename_to = obj)]
                        self,
                        move |_| {
                            obj.open_actor_more_grid(&type_for_more);
                        }
                    ));
                    self.imp().sections.set_hortu(
                        slot,
                        &title,
                        CardShape::Auto,
                        data.items,
                        Some(on_more),
                    );
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                }
            }
        }
    }

    fn open_actor_more_grid(&self, item_type: &str) {
        let id = self.item().id();
        let tag = format!("{item_type} of {}", self.item().name());
        let page = crate::ui::widgets::single_grid::SingleGrid::new();

        let type1 = item_type.to_owned();
        let id1 = id.to_owned();
        page.connect_sort_changed_tokio(move |sort_by, sort_order, filters_list| {
            let id = id1.to_owned();
            let item_type = type1.to_owned();
            async move {
                JELLYFIN_CLIENT
                    .get_person_large_list(&id, &item_type, &sort_by, &sort_order, 0, &filters_list)
                    .await
            }
        });

        let type2 = item_type.to_owned();
        let id2 = id.to_owned();
        page.connect_end_edge_overshot_tokio(move |sort_by, sort_order, n_items, filters_list| {
            let id = id2.to_owned();
            let item_type = type2.to_owned();
            async move {
                JELLYFIN_CLIENT
                    .get_person_large_list(
                        &id,
                        &item_type,
                        &sort_by,
                        &sort_order,
                        n_items,
                        &filters_list,
                    )
                    .await
            }
        });

        push_page_with_tag(self, page, &tag, &tag);
    }

    async fn load_boxset_items(&self, id: &str) {
        let id = id.to_owned();
        let mut events = fetch_with_cache(
            &format!("boxset_{id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move { JELLYFIN_CLIENT.get_includedby(&id).await },
        )
        .await;

        while let Some(event) = events.recv().await {
            HeroStage::wait_for_widget_transition(self).await;
            match event {
                CacheEvent::Data { data, .. } => {
                    let mut movies = Vec::new();
                    let mut series = Vec::new();
                    let mut episodes = Vec::new();
                    for item in data.items {
                        match item.item_type.as_str() {
                            MOVIE => movies.push(item),
                            SERIES => series.push(item),
                            EPISODE => episodes.push(item),
                            _ => {}
                        }
                    }
                    let sections = &self.imp().sections;
                    sections.set_hortu(
                        SectionSlot::Movies,
                        &gettext("Movie"),
                        CardShape::Auto,
                        movies,
                        None,
                    );
                    sections.set_hortu(
                        SectionSlot::Series,
                        &gettext("Series"),
                        CardShape::Auto,
                        series,
                        None,
                    );
                    sections.set_hortu(
                        SectionSlot::Episodes,
                        &gettext("Episode"),
                        CardShape::Auto,
                        episodes,
                        None,
                    );
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    pub async fn setup_background(&self, source: PictureSource) {
        let imp = self.imp();
        imp.expect_backdrop.set(true);
        imp.backdrop_loading.set(true);
        let decoded = match resolve_picture_file(source).await {
            Ok(file) => {
                let paintable = super::image_paintable::paintable_from_file(file.clone(), None)
                    .await
                    .ok();
                Some((file, paintable))
            }
            Err(_) => None,
        };
        HeroStage::wait_for_widget_transition(self).await;
        imp.backdrop_loading.set(false);

        if let Some((file, Some(paintable))) = decoded {
            self.hero().set_backdrop_paintable(&paintable);
            self.schedule_hero_top_margin_sync();
            if self.episode_panel().is_some()
                && let Some(path) = file.path()
            {
                spawn(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        let tint = spawn_tokio(async move {
                            tokio::task::spawn_blocking(move || extract_backdrop_tint(&path))
                                .await
                                .ok()
                                .flatten()
                        })
                        .await;
                        if let Some((r, g, b)) = tint
                            && let Some(panel) = obj.episode_panel()
                        {
                            panel.set_backdrop_tint(r, g, b);
                        }
                    }
                ));
            }
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    if let Some(window) = obj.root().and_downcast::<Window>() {
                        window.set_rootpic(file);
                    }
                }
            ));
        } else if !self.hero().has_backdrop() {
            imp.expect_backdrop.set(false);
            self.schedule_hero_top_margin_sync();
        }
    }

    pub async fn setup_seasons(&self, id: &str) {
        let Some(panel) = self.episode_panel() else {
            return;
        };
        let imp = self.imp();
        let id = id.to_string();

        let mut events = fetch_with_cache(
            &format!("season_{id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move { JELLYFIN_CLIENT.get_season_list(&id).await },
        )
        .await;

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data, .. } => {
                    let season_list = data.items;
                    let was_initialized = imp.season_initialized.get();
                    let previous_season_id = self.current_season();

                    let target_index = if was_initialized {
                        previous_season_id
                            .as_deref()
                            .and_then(|sid| season_list.iter().position(|s| s.id == sid))
                    } else {
                        None
                    }
                    .or_else(|| {
                        self.current_item()
                            .and_then(|item| item.season_id())
                            .and_then(|sid| season_list.iter().position(|s| s.id == sid))
                    })
                    .or_else(|| first_season_index(&season_list));

                    let next_season_id =
                        target_index.and_then(|idx| season_list.get(idx).map(|s| s.id.clone()));

                    imp.season_list_vec.replace(season_list.clone());
                    imp.season_initialized.set(true);

                    let should_load_episodes = (!was_initialized
                        && !imp.season_episodes_requested.get())
                        || previous_season_id != next_season_id;
                    if should_load_episodes && let Some(next_season_id) = next_season_id.clone() {
                        let generation = self.next_season_generation();
                        spawn(glib::clone!(
                            #[weak(rename_to = obj)]
                            self,
                            async move {
                                obj.load_season_episodes_by_id(&next_season_id, generation)
                                    .await;
                            }
                        ));
                    }

                    HeroStage::wait_for_widget_transition(self).await;
                    let selected_index = self
                        .current_season()
                        .as_deref()
                        .and_then(|sid| season_list.iter().position(|s| s.id == sid))
                        .or(target_index);
                    panel.set_seasons(&season_list, selected_index.map(|i| i as u32));
                    if should_load_episodes && next_season_id.is_none() {
                        self.set_current_season(None::<String>);
                        imp.episode_list_vec.replace(Vec::new());
                        panel.set_fallback();
                        if self.current_item().is_none() {
                            self.set_no_episode_selected();
                        }
                    }
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    pub async fn set_logo(&self, item: &SimpleListItem) {
        if let Some(logo_source) = select_logo_picture_source(item) {
            let logo = super::logo::set_logo(logo_source).await;
            self.hero().set_logo(Some(logo.upcast()));
        } else {
            self.hero().set_logo(None);
        }
        self.schedule_hero_top_margin_sync();
    }

    fn schedule_hero_top_margin_sync(&self) {
        let imp = self.imp();
        if !imp.hero_content_box.is_mapped() {
            return;
        }
        if imp.hero_margin_sync_scheduled.replace(true) {
            return;
        }
        imp.hero_content_box.add_tick_callback(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move |_, _| {
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    obj,
                    move || {
                        obj.imp().hero_margin_sync_scheduled.set(false);
                        obj.sync_hero_top_margin();
                    }
                ));
                glib::ControlFlow::Break
            }
        ));
    }

    fn sync_header_scroll_state(&self, scroll_y: f64) {
        let header = self.imp().floating_header.get();
        let scrolled = scroll_y > 16.0;
        if scrolled != header.has_css_class("item-header-scrolled") {
            if scrolled {
                header.add_css_class("item-header-scrolled");
            } else {
                header.remove_css_class("item-header-scrolled");
            }
        }
        self.hero().set_backdrop_scroll_offset(scroll_y);
    }

    fn sync_hero_top_margin(&self) {
        let imp = self.imp();
        let adj = imp.detail_scrolled.vadjustment();
        let page_h = adj.page_size().round() as i32;
        let has_backdrop = self.hero().has_backdrop() || imp.expect_backdrop.get();

        if !has_backdrop {
            if imp.hero_content_box.margin_top() != 72 {
                imp.hero_content_box.set_margin_top(72);
            }
            return;
        }

        if page_h > 0 {
            let fallback_backdrop_h = (page_h as f64 * 0.75 - 46.0).round() as i32;
            let backdrop_h = if adj.value() <= 1.0
                && let Some(bounds) = imp.actions_row.compute_bounds(&*imp.hero_overlay)
                && bounds.y() > 120.0
            {
                bounds.y().round() as i32
            } else {
                fallback_backdrop_h
            };
            self.hero().set_backdrop_height(backdrop_h.max(220));
        }

        // Once the user has scrolled down the left page, stop re-aligning the hero margin.
        if adj.value() > 1.0 || page_h <= 0 {
            return;
        }
        let target_bottom = (page_h as f64 * 0.75).round() as i32;
        let current_margin = imp.hero_content_box.margin_top();
        let desired_margin_top = if let Some(bounds) =
            imp.poster_bin.compute_bounds(&*imp.hero_overlay)
            && bounds.height() > 1.0
        {
            let current_poster_bottom = (bounds.y() + bounds.height()).round() as i32;
            (current_margin + (target_bottom - current_poster_bottom)).max(56)
        } else {
            let poster_h = if self.is_square_poster() { 264 } else { 342 };
            let row_h = imp.hero_header_row.height().max(poster_h);
            (target_bottom - row_h).max(56)
        };
        if (current_margin - desired_margin_top).abs() >= 2 {
            imp.hero_content_box.set_margin_top(desired_margin_top);
            self.hero().queue_backdrop_draw();
            self.schedule_hero_top_margin_sync();
        }
    }

    pub async fn set_overview(&self, id: &str) {
        let id = id.to_string();

        let mut events = fetch_with_cache(
            &format!("item_{id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move { JELLYFIN_CLIENT.get_item_info(&id).await },
        )
        .await;

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data: item, .. } => spawn(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    async move {
                        obj.apply_item_overview(item).await;
                    }
                )),
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    async fn apply_item_overview(&self, item: SimpleListItem) {
        let mode = self.view_mode();
        let hero = self.hero();
        let tu_item = TuItem::from_simple(item.clone());

        if !hero.has_backdrop()
            && let Some(backdrop_source) = select_backdrop_picture_source(&tu_item)
        {
            self.imp().expect_backdrop.set(true);
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    obj.setup_background(backdrop_source).await;
                }
            ));
        }

        if mode == ItemViewMode::Season
            && !self.imp().season_episodes_requested.get()
            && let Some(series_id) = item.series_id.clone()
        {
            let season_id = item.id.clone();
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    obj.load_single_season(&series_id, &season_id).await;
                }
            ));
        }

        HeroStage::wait_for_widget_transition(self).await;

        hero.set_poster(&tu_item, self.poster_card_options());

        if !hero.has_backdrop()
            && select_backdrop_picture_source(&tu_item).is_none()
            && !self.imp().backdrop_loading.get()
        {
            self.imp().expect_backdrop.set(false);
            self.schedule_hero_top_margin_sync();
        }

        self.set_logo(&item).await;

        if mode != ItemViewMode::Album {
            let mut summary = String::new();
            if let Some(year) = item.production_year {
                summary.push_str(&year.to_string());
                summary.push_str("  ");
            }
            if let Some(runtime) = item.run_time_ticks {
                summary.push_str(&run_time_ticks_to_label(runtime));
                summary.push_str("  ");
            }
            if let Some(genres) = &item.genres
                && !genres.is_empty()
            {
                let genre_str: Vec<&str> = genres.iter().map(|g| g.name.as_str()).collect();
                summary.push_str(&genre_str.join(", "));
            }
            hero.set_meta(
                item.community_rating,
                item.official_rating.as_deref(),
                summary.trim(),
            );

            if let Some(tagline) = item.taglines.as_deref().and_then(|t| t.first()) {
                hero.set_tagline(Some(tagline));
            } else if mode == ItemViewMode::Season
                && let Some(series_name) = item.series_name.as_deref()
            {
                hero.set_tagline(Some(series_name));
            }
        }

        hero.set_overview(item.overview.as_deref(), mode.overview_max_lines());
        self.schedule_hero_top_margin_sync();

        let sections = &self.imp().sections;
        if let Some(links) = item.external_urls {
            sections.set_links(&links);
        }
        if let Some(actors) = item.people {
            sections.set_hortu(
                SectionSlot::Actors,
                &gettext("Actors"),
                CardShape::Portrait,
                actors,
                None,
            );
        }
        if let Some(studios) = item.studios {
            sections.set_horbu_items(
                SectionSlot::Studios,
                &gettext("Studios"),
                "Studios",
                &studios,
            );
        }
        if let Some(tags) = item.tags {
            sections.set_horbu_items(SectionSlot::Tags, &gettext("Tags"), "Tags", &tags);
        }
        if let Some(genres) = item.genres {
            sections.set_horbu_items(SectionSlot::Genres, &gettext("Genres"), "Genres", &genres);
        }
        if let Some(part_count) = item.part_count
            && part_count > 1
        {
            self.sets(SectionSlot::AdditionalParts, "Additional Parts", &item.id)
                .await;
        }
        if !mode.has_video_selectors()
            && let Some(media_sources) = item.media_sources
        {
            sections.set_media_info(media_sources, item.date_created);
        }
        if let Some(ref user_data) = item.user_data {
            let imp = self.imp();
            if let Some(is_favourite) = user_data.is_favorite {
                imp.actionbox.set_btn_active(is_favourite);
            }
            imp.actionbox.set_played(user_data.played);
            imp.actionbox.bind_edit();
        }
    }

    pub async fn set_lists(&self, id: &str) {
        futures_util::join!(
            self.sets(SectionSlot::Recommend, "Recommend", id),
            self.sets(SectionSlot::IncludedIn, "Included In", id),
        );
    }

    async fn sets(&self, slot: SectionSlot, types: &str, id: &str) {
        let id = id.to_string();
        let types_owned = types.to_string();
        let title = gettext(types);

        let mut events = fetch_with_cache(
            &format!("item_{types_owned}_{id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move {
                match types_owned.as_str() {
                    "Recommend" => JELLYFIN_CLIENT.get_similar(&id).await,
                    "Included In" => JELLYFIN_CLIENT.get_included(&id).await,
                    "Additional Parts" => JELLYFIN_CLIENT.get_additional(&id).await,
                    _ => Ok(List::default()),
                }
            },
        )
        .await;

        while let Some(event) = events.recv().await {
            HeroStage::wait_for_widget_transition(self).await;
            match event {
                CacheEvent::Data { data, .. } => {
                    self.imp()
                        .sections
                        .set_hortu(slot, &title, CardShape::Auto, data.items, None);
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                }
            }
        }
    }

    pub fn window(&self) -> Window {
        self.root().unwrap().downcast::<Window>().unwrap()
    }

    async fn play_cb(&self) {
        match self.view_mode() {
            ItemViewMode::Album => {
                let active_model = self.imp().sections.song_model();
                let Some(active_core_song) = self.imp().sections.first_core_song() else {
                    return;
                };
                bing_song_model!(self, active_model, active_core_song);
                return;
            }
            ItemViewMode::DirectPlay => {
                match self.item().item_type().as_str() {
                    AUDIO => self.item().play_single_audio(self),
                    TV_CHANNEL => self.item().play_tvchannel(self),
                    _ => {}
                }
                return;
            }
            _ => {}
        }

        let Some(selectors) = self.hero().playback_selectors() else {
            return;
        };
        let Some(info) = selectors.selected_info() else {
            self.toast(gettext("No video source found"));
            return;
        };

        let Some(item) = self
            .current_item()
            .or_else(|| (!self.view_mode().has_episode_panel()).then(|| self.item()))
        else {
            return;
        };
        let start_seconds = item.playback_position_ticks() as f64 / 10_000_000.0;

        let episode_list: Vec<TuItem> = self
            .imp()
            .episode_list_vec
            .borrow()
            .iter()
            .map(|item| TuItem::from_simple(item.to_owned()))
            .collect();

        let matcher = selectors.video_version_matcher();

        self.window()
            .play_media(Some(info), item, episode_list, matcher, start_seconds);
    }

    fn on_season_view_more_clicked(&self, index: usize) {
        let Some(season) = self.imp().season_list_vec.borrow().get(index).cloned() else {
            return;
        };
        let item = TuItem::from_simple(season);
        item.activate(self);
    }
}

fn extract_backdrop_tint(path: &std::path::Path) -> Option<(u8, u8, u8)> {
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 32, 32, false).ok()?;
    let width = pixbuf.width().max(0) as usize;
    let height = pixbuf.height().max(0) as usize;
    let n_channels = pixbuf.n_channels().max(0) as usize;
    let rowstride = pixbuf.rowstride().max(0) as usize;
    if width == 0 || height == 0 || n_channels < 3 {
        return None;
    }

    let pixels = pixbuf.read_pixel_bytes();
    let data = pixels.as_ref();
    let mut sum_r = 0.0_f64;
    let mut sum_g = 0.0_f64;
    let mut sum_b = 0.0_f64;
    let mut sum_w = 0.0_f64;

    for y in 0..height {
        let row_start = y * rowstride;
        for x in 0..width {
            let idx = row_start + x * n_channels;
            if idx + 2 >= data.len() {
                break;
            }
            if n_channels >= 4 && data[idx + 3] < 128 {
                continue;
            }
            let r = data[idx] as f64 / 255.0;
            let g = data[idx + 1] as f64 / 255.0;
            let b = data[idx + 2] as f64 / 255.0;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let chroma = max - min;
            let w = 0.35 + 1.4 * chroma;
            sum_r += r * w;
            sum_g += g * w;
            sum_b += b * w;
            sum_w += w;
        }
    }

    if sum_w <= f64::EPSILON {
        return None;
    }

    let mut r = sum_r / sum_w;
    let mut g = sum_g / sum_w;
    let mut b = sum_b / sum_w;

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    const MAX_CHROMA: f64 = 0.55;
    if chroma > MAX_CHROMA {
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let factor = MAX_CHROMA / chroma;
        r = luma + (r - luma) * factor;
        g = luma + (g - luma) * factor;
        b = luma + (b - luma) * factor;
    }

    Some((
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ))
}

pub fn dt(date: Option<chrono::DateTime<Utc>>) -> String {
    let Some(date) = date else {
        return String::new();
    };
    date.naive_local().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[derive(Debug, Clone)]
pub struct SelectedVideoSubInfo {
    pub sub_lang: String,
    pub sub_index: Option<i64>,
    pub video_index: Option<usize>,
    pub media_source_id: String,
}

fn first_season_index(season_list: &[SimpleListItem]) -> Option<usize> {
    season_list
        .iter()
        .position(|season| season.index_number == Some(1))
        .or_else(|| {
            season_list
                .iter()
                .position(|season| season.index_number.is_some_and(|n| n > 0))
        })
        .or_else(|| (!season_list.is_empty()).then_some(0))
}

fn first_episode_item(episodes: &[SimpleListItem]) -> Option<&SimpleListItem> {
    episodes
        .iter()
        .find(|episode| episode.index_number == Some(1))
        .or_else(|| episodes.first())
}
