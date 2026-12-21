use super::{
    episode_switcher::{
        EpisodeButton,
        EpisodeSwitcher,
    },
    fix::ScrolledWindowFixExt,
    hor_controls::HorControlsExt,
    item_utils::*,
    song_widget::format_duration,
    utils::{
        GlobalToast,
        run_time_ticks_to_label,
    },
    window::Window,
};
use crate::{
    client::{
        error::UserFacingError,
        jellyfin_client::JELLYFIN_CLIENT,
        picture_source::PictureSource,
        structs::*,
    },
    ui::{
        provider::{
            dropdown_factory::{
                DropdownList,
                DropdownListBuilder,
            },
            tu_item::{
                TuItem,
                image_type::BACKDROP,
                item_type::{
                    EPISODE,
                    SERIES,
                },
            },
            tu_object::TuObject,
        },
        widgets::tu_item::{
            select_backdrop_picture_source,
            select_logo_picture_source,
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
use adw::{
    prelude::*,
    subclass::prelude::*,
};
use chrono::{
    DateTime,
    Utc,
};
use gettextrs::gettext;
use glib::Object;
use gtk::{
    ListScrollFlags,
    ListView,
    PositionType,
    ScrolledWindow,
    gio,
    glib,
    template_callbacks,
};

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
        MediaSource,
        SimpleListItem,
    };
    use crate::{
        ui::{
            provider::{
                dropdown_factory::factory,
                tu_item::TuItem,
                tu_object::TuObject,
            },
            widgets::{
                EpisodeSwitcher,
                fix::ScrolledWindowFixExt,
                hor_controls::HorControlsExt,
                horbu_scrolled::HorbuScrolled,
                hortu_scrolled::HortuScrolled,
                item_actionbox::ItemActionsBox,
                item_carousel::ItemCarousel,
                tu_overview_item::imp::ViewGroup,
                utils::TuItemBuildExt,
            },
        },
        utils::spawn_g_timeout,
    };

    // Object holding the state
    #[derive(CompositeTemplate, Default, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/item.ui")]
    #[properties(wrapper_type = super::ItemPage)]
    pub struct ItemPage {
        #[property(get, set, construct_only)]
        pub item: OnceCell<TuItem>,

        #[template_child]
        pub actorhortu: TemplateChild<HortuScrolled>,
        #[template_child]
        pub recommendhortu: TemplateChild<HortuScrolled>,
        #[template_child]
        pub includehortu: TemplateChild<HortuScrolled>,
        #[template_child]
        pub additionalhortu: TemplateChild<HortuScrolled>,
        #[template_child]
        pub seasonshortu: TemplateChild<HortuScrolled>,

        #[template_child]
        pub studioshorbu: TemplateChild<HorbuScrolled>,
        #[template_child]
        pub tagshorbu: TemplateChild<HorbuScrolled>,
        #[template_child]
        pub genreshorbu: TemplateChild<HorbuScrolled>,
        #[template_child]
        pub linkshorbu: TemplateChild<HorbuScrolled>,

        #[template_child]
        pub itemlist: TemplateChild<gtk::ListView>,
        #[template_child]
        pub logo_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub seasonlist: TemplateChild<gtk::DropDown>,

        #[template_child]
        pub mediainfobox: TemplateChild<gtk::Box>,
        #[template_child]
        pub mediainforevealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub scrolled: TemplateChild<gtk::ScrolledWindow>,

        #[template_child]
        pub line1: TemplateChild<gtk::Label>,
        #[template_child]
        pub episode_line: TemplateChild<gtk::Label>,
        #[template_child]
        pub line2: TemplateChild<gtk::Label>,
        #[template_child]
        pub finishes_at: TemplateChild<gtk::Label>,
        #[template_child]
        pub crating: TemplateChild<gtk::Label>,
        #[template_child]
        pub orating: TemplateChild<gtk::Label>,
        #[template_child]
        pub star: TemplateChild<gtk::Image>,

        #[template_child]
        pub playbutton: TemplateChild<gtk::Button>,
        #[template_child]
        pub playbutton_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub namedropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub subdropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub carousel: TemplateChild<ItemCarousel>,
        #[template_child]
        pub actionbox: TemplateChild<ItemActionsBox>,
        #[template_child]
        pub tagline: TemplateChild<gtk::Label>,
        #[template_child]
        pub toolbar: TemplateChild<gtk::Box>,
        #[template_child]
        pub episode_list_bin: TemplateChild<adw::Bin>,

        #[template_child]
        pub spinner: TemplateChild<adw::Spinner>,

        #[template_child]
        pub buttoncontent: TemplateChild<adw::ButtonContent>,

        #[template_child]
        pub indicator: TemplateChild<adw::CarouselIndicatorDots>,

        pub selection: gtk::SingleSelection,
        pub run_time_ticks: Cell<u64>,
        pub position_ticks: Cell<u64>,

        #[property(get, set, construct_only)]
        pub name: RefCell<Option<String>>,

        pub videoselection: gtk::SingleSelection,
        pub subselection: gtk::SingleSelection,
        pub media_sources: RefCell<Vec<MediaSource>>,

        #[template_child]
        pub main_carousel: TemplateChild<adw::Carousel>,

        #[template_child]
        pub left_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub right_button: TemplateChild<gtk::Button>,

        #[template_child]
        pub episode_stack: TemplateChild<gtk::Stack>,

        #[template_child]
        pub episode_switcher: TemplateChild<EpisodeSwitcher>,

        pub show_left_animation: OnceCell<adw::TimedAnimation>,
        pub hide_left_animation: OnceCell<adw::TimedAnimation>,
        pub show_right_animation: OnceCell<adw::TimedAnimation>,
        pub hide_right_animation: OnceCell<adw::TimedAnimation>,
        pub is_hovering: Cell<bool>,

        #[property(get, set, nullable)]
        pub current_item: RefCell<Option<TuItem>>,

        #[property(get, set, nullable)]
        pub current_season: RefCell<Option<String>>,
        #[property(get, set, nullable)]
        pub play_session_id: RefCell<Option<String>>,

        pub season_list_vec: RefCell<Vec<SimpleListItem>>,

        pub episode_list_vec: RefCell<Vec<SimpleListItem>>,

        pub video_version_matcher: RefCell<Option<String>>,

        pub intro_generation: Cell<u64>,
        pub season_generation: Cell<u64>,
        pub season_initialized: Cell<bool>,
        pub syncing_seasons: Cell<bool>,
        pub syncing_dropdowns: Cell<bool>,
        pub loaded_backdrop_tags: RefCell<Vec<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ItemPage {
        const NAME: &'static str = "ItemPage";
        type Type = super::ItemPage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for ItemPage {
        fn constructed(&self) {
            self.parent_constructed();
            self.scrolled.fix();

            self.indicator
                .set_carousel(Some(&self.carousel.imp().carousel));

            let namedropdown = self.namedropdown.get();
            let subdropdown = self.subdropdown.get();
            namedropdown.set_factory(Some(&factory::<true>()));
            namedropdown.set_list_factory(Some(&factory::<false>()));
            subdropdown.set_factory(Some(&factory::<true>()));
            subdropdown.set_list_factory(Some(&factory::<false>()));
            namedropdown.set_model(Some(&self.videoselection));
            subdropdown.set_model(Some(&self.subselection));

            let obj = self.obj();
            namedropdown.connect_selected_item_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    if !obj.imp().syncing_dropdowns.get() {
                        obj.on_video_source_selected();
                    }
                }
            ));

            let store = gtk::gio::ListStore::new::<TuObject>();
            self.selection.set_model(Some(&store));
            self.itemlist.set_model(Some(&self.selection));
            self.itemlist.set_factory(Some(
                gtk::SignalListItemFactory::new()
                    .tu_overview_item(ViewGroup::EpisodesView, Default::default()),
            ));
            obj.connect_scroll_controls();

            if obj.is_series_view() {
                self.toolbar.set_visible(true);
                self.episode_list_bin.set_visible(true);
                self.episode_line.set_visible(true);
            }

            spawn_g_timeout(glib::clone!(
                #[weak]
                obj,
                async move {
                    obj.setup().await;
                }
            ));
        }
    }

    impl WidgetImpl for ItemPage {}

    impl WindowImpl for ItemPage {}

    impl ApplicationWindowImpl for ItemPage {}

    impl adw::subclass::navigation_page::NavigationPageImpl for ItemPage {}
}

glib::wrapper! {
    pub struct ItemPage(ObjectSubclass<imp::ItemPage>)
        @extends gtk::ApplicationWindow, gtk::Window, gtk::Widget ,adw::NavigationPage,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

#[template_callbacks]
impl ItemPage {
    pub fn new(item: &TuItem) -> Self {
        Object::builder().property("item", item).build()
    }

    fn is_series_view(&self) -> bool {
        let item = self.item();
        let item_type = item.item_type();
        item_type == SERIES || (item_type == EPISODE && item.series_name().is_some())
    }

    pub async fn setup(&self) {
        let item = self.item();
        let type_ = item.item_type();
        let backdrop_source = select_backdrop_picture_source(&item);
        let imp = self.imp();

        if let Some(series_name) = item.series_name() {
            imp.line1.set_text(&series_name);
        } else {
            imp.line1.set_text(&item.name());
        }

        if type_ == SERIES {
            let series_id = item.id();

            imp.actionbox.set_id(Some(series_id.to_owned()));
            imp.actionbox.set_item_type(type_);
            futures_util::join!(self.setup_item(&series_id, backdrop_source), async {
                if let Some(next_up) = self.fetch_shows_next_up(&series_id).await {
                    // Ensure current_item is available before seasons load so we
                    // select the matching season directly.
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
                } else {
                    imp.playbutton.set_sensitive(false);
                }
                self.setup_seasons(&series_id).await;
            },);
        } else if self.is_series_view() {
            let series_id = item.series_id().unwrap_or(item.id());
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
            );
        } else {
            let id = item.id();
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

        if self.is_series_view() {
            self.set_intro::<false>(&current_item).await;
            if let Some(season_id) = current_item.season_id()
                && self.current_season().as_deref() != Some(season_id.as_str())
                && let Some(idx) = self.season_index_by_id(&season_id)
            {
                self.select_season_silently(idx as u32);
            }
            self.load_selected_season().await;
            return;
        }

        self.set_intro::<true>(&current_item).await;
    }

    async fn setup_item(&self, id: &str, backdrop_source: Option<PictureSource>) {
        futures_util::join!(
            async {
                if let Some(backdrop_source) = backdrop_source {
                    self.setup_background(backdrop_source).await;
                }
            },
            self.set_overview(id),
            self.set_lists(id),
        );
    }

    fn set_no_episode_selected(&self) {
        let imp = self.imp();
        self.set_current_item(None::<TuItem>);
        imp.episode_line.set_text(&gettext("No episode selected"));
        imp.buttoncontent.set_label(&gettext("Select an episode"));
        imp.playbutton.set_sensitive(false);
        imp.spinner.set_visible(false);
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
        let imp = self.imp();
        let play_button = imp.playbutton.get();
        let spinner = imp.spinner.get();

        self.set_current_item(Some(intro));
        self.set_now_item::<IS_VIDEO>(intro);

        play_button.set_sensitive(false);
        spinner.set_visible(true);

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
                    spinner.set_visible(false);
                    self.toast(e.to_user_facing());
                }
                return;
            }
        };

        if self.imp().intro_generation.get() != generation {
            return;
        }

        self.set_dropdown(&playback);
        self.set_play_session_id(playback.play_session_id.to_owned());

        play_button.set_sensitive(true);
        spinner.set_visible(false);

        self.createmediabox(playback.media_sources, None).await;
    }

    #[template_callback]
    async fn on_season_selected(&self, _param: Option<glib::ParamSpec>, _dropdown: gtk::DropDown) {
        if self.imp().syncing_seasons.get() {
            return;
        }
        self.load_selected_season().await;
    }

    fn season_index_by_id(&self, season_id: &str) -> Option<usize> {
        self.imp()
            .season_list_vec
            .borrow()
            .iter()
            .position(|season| season.id == season_id)
    }

    fn select_season_silently(&self, index: u32) {
        let imp = self.imp();
        imp.syncing_seasons.set(true);
        imp.seasonlist.set_selected(index);
        imp.syncing_seasons.set(false);
    }

    async fn load_selected_season(&self) {
        if !self.is_series_view() {
            return;
        }

        let item = self.item();
        let imp = self.imp();
        let generation = self.next_season_generation();
        let position = imp.seasonlist.selected() as usize;

        let season_id = {
            let season_list = imp.season_list_vec.borrow();
            let Some(season) = season_list.get(position) else {
                drop(season_list);
                self.set_current_season(None::<String>);
                self.set_episode_list(Vec::new(), 0);
                imp.episode_switcher.clear();
                if self.current_item().is_none() {
                    self.set_no_episode_selected();
                }
                return;
            };
            season.id.to_owned()
        };

        imp.episode_stack.set_visible_child_name("loading");
        self.set_current_season(Some(season_id.to_owned()));

        let series_id = item.series_id().unwrap_or(item.id());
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

                    let current_item = self.current_item();
                    let start_idx = if let Some(current_item) = current_item.as_ref()
                        && self.current_season() == current_item.season_id()
                    {
                        Self::search_episode_index(&items, current_item)
                            .map(|found_idx| {
                                let group_basis = items[found_idx]
                                    .index_number
                                    .map(|n| n.saturating_sub(1) as usize)
                                    .unwrap_or(found_idx);
                                group_basis / EpisodeSwitcher::EPISODES_PER_GROUP
                                    * EpisodeSwitcher::EPISODES_PER_GROUP
                            })
                            .unwrap_or_default()
                    } else {
                        0
                    };

                    let max_episode_number = items
                        .iter()
                        .filter_map(|episode| episode.index_number)
                        .max()
                        .map(|n| n as usize)
                        .unwrap_or(items.len());

                    self.set_episode_list(items, start_idx);
                    self.imp().episode_switcher.load_from_range(
                        max_episode_number,
                        glib::clone!(
                            #[weak(rename_to = obj)]
                            self,
                            move |btn| {
                                spawn(glib::clone!(
                                    #[weak]
                                    obj,
                                    #[weak]
                                    btn,
                                    async move {
                                        obj.on_episode_switcher_clicked(&btn).await;
                                    }
                                ))
                            }
                        ),
                    );
                }
                CacheEvent::Error(e) => {
                    if !loaded_any {
                        self.imp().episode_stack.set_visible_child_name("fallback");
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

    fn set_episode_list(&self, list: Vec<SimpleListItem>, start_index: usize) {
        let imp = self.imp();
        imp.episode_list_vec.replace(list);
        self.set_episode_list_range(start_index);
    }

    fn set_episode_list_range(&self, start_index: usize) {
        let imp = self.imp();
        let store_model = imp.selection.model();
        let Some(store) = store_model.and_downcast_ref::<gio::ListStore>() else {
            return;
        };
        let list = imp.episode_list_vec.borrow();
        if list.is_empty() {
            store.splice(0, store.n_items(), &[] as &[TuObject]);
            imp.episode_stack.set_visible_child_name("fallback");
            return;
        }

        let (start_episode, end_episode) = (
            start_index as u32 + 1,
            start_index as u32 + EpisodeSwitcher::EPISODES_PER_GROUP as u32,
        );
        let all_numbered_and_sorted = list.iter().all(|item| item.index_number.is_some())
            && list
                .windows(2)
                .all(|w| w[0].index_number <= w[1].index_number);

        let slice = if all_numbered_and_sorted {
            let left = list.partition_point(|item| item.index_number.unwrap_or(0) < start_episode);
            let right = list.partition_point(|item| item.index_number.unwrap_or(0) <= end_episode);
            &list[left..right]
        } else {
            let left = start_index.min(list.len());
            let right = (start_index + EpisodeSwitcher::EPISODES_PER_GROUP).min(list.len());
            &list[left..right]
        };

        let scroll_to = self
            .current_item()
            .and_then(|item| {
                if self.current_season() != item.season_id() {
                    return None;
                }
                Self::search_episode_index(slice, &item)
            })
            .or_else(|| {
                // If the current item is not in this range, reset the list to its first item.
                (!self.is_at_lower() || imp.selection.selected() != 0).then_some(0)
            });

        let items = slice
            .iter()
            .map(|item| TuObject::from_simple(item.to_owned()))
            .collect::<Vec<_>>();
        store.splice(0, store.n_items(), &items);
        imp.episode_stack.set_visible_child_name("view");

        if let Some(scroll_index) = scroll_to
            && scroll_index < items.len()
        {
            let itemlist = imp.itemlist.get();
            // Wait one frame so GtkListView can allocate rows before scrolling
            itemlist.add_tick_callback(move |itemlist, _| {
                let itemlist = itemlist.clone();
                glib::idle_add_local_once(move || {
                    itemlist.scroll_to(scroll_index as u32, ListScrollFlags::all(), None);
                });
                glib::ControlFlow::Break
            });
        }
    }

    fn search_episode_index(list: &[SimpleListItem], current_item: &TuItem) -> Option<usize> {
        let target_id = current_item.id();
        if let Some(pos) = list.iter().position(|item| item.id == target_id) {
            return Some(pos);
        }
        let index_number = current_item.index_number();
        list.iter()
            .position(|item| item.index_number == Some(index_number))
    }

    async fn on_episode_switcher_clicked(&self, btn: &EpisodeButton) {
        let start_index = btn.start_index();
        self.set_episode_list_range(start_index as usize);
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
        let imp = self.imp();

        if IS_VIDEO {
            imp.episode_line.set_text(&item.name());
        } else {
            imp.episode_line.set_text(&format!(
                "S{}E{}: {}",
                item.parent_index_number(),
                item.index_number(),
                item.name()
            ));
        }

        let sec = item.playback_position_ticks() / 10000000;
        if sec > 10 {
            imp.buttoncontent.set_label(&format!(
                "{} {}",
                gettext("Resume"),
                format_duration(sec as i64)
            ));
        } else {
            imp.buttoncontent.set_label(&gettext("Play"));
        }

        self.set_finishes_at(item.run_time_ticks(), item.playback_position_ticks());
    }

    fn on_video_source_selected(&self) {
        let imp = self.imp();
        let namedropdown = imp.namedropdown.get();
        let subdropdown = imp.subdropdown.get();

        let Some(entry) = namedropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
        else {
            imp.subselection
                .set_model(Some(&gtk::gio::ListStore::new::<glib::BoxedAnyObject>()));
            return;
        };

        let dl: std::cell::Ref<DropdownList> = entry.borrow();
        let selected = dl.id.as_deref();

        let sstore = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
        let mut objects = Vec::new();
        let mut subtitle_choice = None;

        for media in imp.media_sources.borrow().iter() {
            if selected.is_some_and(|id| id == media.id) {
                let mut lang_list = Vec::new();
                for stream in &media.media_streams {
                    if stream.stream_type == "Subtitle" {
                        let Ok(sub_dl) = DropdownListBuilder::default()
                            .line1(stream.display_title.to_owned())
                            .line2(stream.title.to_owned())
                            .sub_lang(stream.language.to_owned())
                            .index(Some(stream.index))
                            .build()
                        else {
                            continue;
                        };

                        lang_list.push((stream.index, sub_dl.line1.to_owned().unwrap_or_default()));
                        objects.push(glib::BoxedAnyObject::new(sub_dl));
                    }
                }
                subtitle_choice = make_subtitle_version_choice(lang_list);
                break;
            }
        }

        sstore.splice(0, 0, &objects);
        imp.subselection.set_model(Some(&sstore));
        if let Some(u) = subtitle_choice {
            subdropdown.set_selected(u.1 as u32);
        }

        imp.video_version_matcher.replace(dl.line1.to_owned());
    }

    pub fn set_dropdown(&self, playbackinfo: &Media) {
        let imp = self.imp();
        let namedropdown = imp.namedropdown.get();
        let matcher = imp.video_version_matcher.borrow().to_owned();

        imp.media_sources
            .replace(playbackinfo.media_sources.to_owned());

        let vstore = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
        let mut v_dl = Vec::new();
        let mut objects = Vec::new();

        for media in &playbackinfo.media_sources {
            let line2 = media
                .bit_rate
                .map(|bit_rate| format!("{:.2} Kbps", bit_rate as f64 / 1_000.0))
                .unwrap_or_default();
            let Ok(dl) = DropdownListBuilder::default()
                .line1(Some(media.name.to_owned()))
                .line2(Some(line2))
                .id(Some(media.id.to_owned()))
                .build()
            else {
                continue;
            };

            v_dl.push(dl.line1.to_owned().unwrap_or_default());
            objects.push(glib::BoxedAnyObject::new(dl));
        }

        vstore.extend_from_slice(&objects);
        imp.syncing_dropdowns.set(true);
        imp.videoselection.set_model(Some(&vstore));

        if let Some(matcher) = matcher {
            if let Some(p) = make_video_version_choice_from_matcher(v_dl, &matcher) {
                namedropdown.set_selected(p as u32);
            }
        } else if let Some(p) = make_video_version_choice_from_filter(v_dl) {
            namedropdown.set_selected(p as u32);
        }
        imp.syncing_dropdowns.set(false);

        self.on_video_source_selected();
    }

    pub async fn setup_background(&self, source: PictureSource) {
        let imp = self.imp();

        let backdrop = imp.carousel.imp().backdrop.get();
        if let Ok(file) = resolve_picture_file(source).await {
            backdrop.set_file(Some(&file));
            self.imp()
                .carousel
                .imp()
                .backrevealer
                .set_reveal_child(true);
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    if let Some(window) = obj.root().and_downcast::<super::window::Window>() {
                        window.set_rootpic(file);
                    }
                }
            ));
        }
    }

    pub async fn add_backdrops(&self, image_tags: Vec<String>, id: &str) {
        let imp = self.imp();
        if *imp.loaded_backdrop_tags.borrow() == image_tags {
            return;
        }
        let expected_tags = image_tags.clone();
        imp.loaded_backdrop_tags.replace(expected_tags.clone());

        let carousel = imp.carousel.imp().carousel.get();
        while carousel.n_pages() > 1 {
            let page = carousel.nth_page(carousel.n_pages() - 1);
            carousel.remove(&page);
        }

        for (tag_num, tag) in image_tags.into_iter().enumerate().skip(1) {
            let source = PictureSource::Item {
                id: id.to_string(),
                tag,
                image_type: BACKDROP,
                image_index: Some(tag_num as u8),
            };
            if let Ok(file) = resolve_picture_file(source).await {
                if *imp.loaded_backdrop_tags.borrow() != expected_tags {
                    return;
                }
                let picture = gtk::Picture::builder()
                    .halign(gtk::Align::Fill)
                    .valign(gtk::Align::Fill)
                    .content_fit(gtk::ContentFit::Cover)
                    .file(&file)
                    .build();
                carousel.append(&picture);
            }
        }
    }

    pub async fn setup_seasons(&self, id: &str) {
        let imp = self.imp();
        let id = id.to_string();

        let Some(season_list_store) = imp.seasonlist.model().and_downcast::<gtk::StringList>()
        else {
            return;
        };

        let mut events = fetch_with_cache(
            &format!("season_{}", id),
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

                    imp.seasonshortu.set_items(season_list.to_owned());
                    imp.season_list_vec.replace(season_list);

                    {
                        let season_list = imp.season_list_vec.borrow();
                        let names = season_list
                            .iter()
                            .map(|season| season.name.as_str())
                            .collect::<Vec<_>>();

                        imp.syncing_seasons.set(true);
                        season_list_store.splice(0, season_list_store.n_items(), &names);
                        if let Some(index) = target_index {
                            imp.seasonlist.set_selected(index as u32);
                        }
                        imp.season_initialized.set(true);
                        imp.syncing_seasons.set(false);
                    }

                    if !was_initialized || previous_season_id != next_season_id {
                        spawn(glib::clone!(
                            #[weak(rename_to = obj)]
                            self,
                            async move {
                                obj.load_selected_season().await;
                            }
                        ));
                    }
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    #[template_callback]
    async fn on_item_activated(&self, position: u32, view: &ListView) {
        let Some(model) = view.model() else {
            return;
        };
        let Some(item) = model.item(position).and_downcast::<TuObject>() else {
            return;
        };
        self.set_intro::<false>(&item.item()).await;
    }

    pub async fn set_logo(&self, item: &SimpleListItem) {
        let logo_bin = self.imp().logo_bin.get();
        let logo_source = select_logo_picture_source(item);

        if let Some(logo_source) = logo_source {
            let logo = super::logo::set_logo(logo_source).await;
            logo_bin.set_child(Some(&logo));
        } else {
            logo_bin.set_child(None::<&gtk::Widget>);
        }
    }

    pub async fn set_overview(&self, id: &str) {
        let id = id.to_string();

        let mut events = fetch_with_cache(
            &format!("item_{}", id),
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
                        obj.set_logo(&item).await;
                        {
                            let mut str = String::new();
                            if let Some(communityrating) = item.community_rating {
                                let formatted_rating = format!("{communityrating:.1}");
                                let crating = obj.imp().crating.get();
                                crating.set_text(&formatted_rating);
                                crating.set_visible(true);
                                obj.imp().star.get().set_visible(true);
                            }
                            if let Some(rating) = item.official_rating {
                                let orating = obj.imp().orating.get();
                                orating.set_text(&rating);
                                orating.set_visible(true);
                            }
                            if let Some(year) = item.production_year {
                                str.push_str(&year.to_string());
                                str.push_str("  ");
                            }
                            if let Some(runtime) = item.run_time_ticks {
                                let time_string = run_time_ticks_to_label(runtime);
                                str.push_str(&time_string);
                                str.push_str("  ");
                            }
                            if let Some(genres) = &item.genres {
                                for genre in genres {
                                    str.push_str(&genre.name);
                                    str.push(',');
                                }
                                str.pop();
                            }
                            obj.imp().line2.get().set_text(&str);

                            if let Some(taglines) = item.taglines
                                && let Some(tagline) = taglines.first()
                            {
                                obj.imp().tagline.set_text(tagline);
                                obj.imp().tagline.set_visible(true);
                            }
                        }
                        if let Some(links) = item.external_urls {
                            obj.set_flowlinks(links);
                        }
                        if let Some(actor) = item.people {
                            obj.setactorscrolled(actor).await;
                        }
                        if let Some(studios) = item.studios {
                            obj.set_flowbuttons(studios, "Studios");
                        }
                        if let Some(tags) = item.tags {
                            obj.set_flowbuttons(tags, "Tags");
                        }
                        if let Some(genres) = item.genres {
                            obj.set_flowbuttons(genres, "Genres");
                        }
                        if let Some(image_tags) = item.backdrop_image_tags {
                            obj.add_backdrops(image_tags, &item.id).await;
                        }
                        if let Some(part_count) = item.part_count
                            && part_count > 1
                        {
                            obj.sets("Additional Parts", &item.id).await;
                        }
                        if let Some(ref user_data) = item.user_data {
                            let imp = obj.imp();
                            if let Some(is_favourite) = user_data.is_favorite {
                                imp.actionbox.set_btn_active(is_favourite);
                            }
                            imp.actionbox.set_played(user_data.played);
                            imp.actionbox.bind_edit();
                        }
                    }
                )),
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    fn set_finishes_at(&self, run_time_ticks: u64, position_ticks: u64) {
        let imp = self.imp();
        imp.run_time_ticks.set(run_time_ticks);
        imp.position_ticks.set(position_ticks);
    }

    #[template_callback]
    fn on_playbutton_motion_enter(&self) {
        self.show_finishes_at();
    }

    #[template_callback]
    fn on_playbutton_motion_leave(&self) {
        let imp = self.imp();
        imp.playbutton_stack
            .set_visible_child(&imp.buttoncontent.get());
    }

    // Shows a "Finishes at" tip over the play button while it is hovered,
    // computed at hover time so no polling is needed.
    fn show_finishes_at(&self) {
        let imp = self.imp();
        let run_time_ticks = imp.run_time_ticks.get();
        let position_ticks = imp.position_ticks.get();
        if run_time_ticks == 0 || run_time_ticks <= position_ticks {
            return;
        }
        let Some(remaining_ns) = (run_time_ticks - position_ticks)
            .checked_mul(100)
            .and_then(|ns| i64::try_from(ns).ok())
        else {
            return;
        };
        let remaining_seconds = chrono::Duration::nanoseconds(remaining_ns).num_seconds();
        let finishes_at = chrono::Local::now() + chrono::Duration::seconds(remaining_seconds);
        imp.finishes_at.set_text(
            &gettext("Finishes at {time}")
                .replace("{time}", &finishes_at.format("%H:%M").to_string()),
        );
        let finishes_at_label = imp.finishes_at.get();
        imp.playbutton_stack.set_visible_child(&finishes_at_label);
    }

    pub async fn createmediabox(
        &self, media_sources: Vec<MediaSource>, date_created: Option<DateTime<Utc>>,
    ) {
        let imp = self.imp();
        let mediainfobox = imp.mediainfobox.get();
        let mediainforevealer = imp.mediainforevealer.get();

        while let Some(child) = mediainfobox.last_child() {
            mediainfobox.remove(&child)
        }

        for mediasource in media_sources {
            let singlebox = gtk::Box::new(gtk::Orientation::Vertical, 5);
            let info = format!(
                "{}\n{} {} {}\n{}",
                mediasource.path.unwrap_or_default(),
                mediasource.container.unwrap_or_default().to_uppercase(),
                bytefmt::format(mediasource.size.unwrap_or_default()),
                dt(date_created),
                mediasource.name
            );
            let label = gtk::Label::builder()
                .label(&info)
                .halign(gtk::Align::Start)
                .margin_start(15)
                .valign(gtk::Align::Start)
                .margin_top(5)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            label.add_css_class("caption-heading");
            singlebox.append(&label);

            let mediascrolled = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Automatic)
                .vscrollbar_policy(gtk::PolicyType::Never)
                .margin_start(15)
                .margin_end(15)
                .overlay_scrolling(true)
                .build();

            let mediascrolled = mediascrolled.fix();

            let mediabox = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .halign(gtk::Align::Start)
                .spacing(5)
                .build();
            for mediapart in mediasource.media_streams {
                if mediapart.stream_type == "Attachment" {
                    continue;
                }
                let mediapartbox = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(0)
                    .width_request(300)
                    .build();
                let icon = gtk::Image::builder().margin_end(5).build();
                if mediapart.stream_type == "Video" {
                    icon.set_icon_name(Some("video-x-generic-symbolic"))
                } else if mediapart.stream_type == "Audio" {
                    icon.set_icon_name(Some("audio-x-generic-symbolic"))
                } else if mediapart.stream_type == "Subtitle" {
                    icon.set_icon_name(Some("media-view-subtitles-symbolic"))
                } else {
                    icon.set_icon_name(Some("text-x-generic-symbolic"))
                }
                let typebox = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .spacing(5)
                    .build();
                typebox.append(&icon);
                let label = gtk::Label::builder()
                    .label(gettext(mediapart.stream_type))
                    .attributes(
                        &gtk::pango::AttrList::from_string("0 4294967295 weight bold")
                            .expect("Failed to create attribute list"),
                    )
                    .build();
                typebox.append(&label);
                let mut str: String = Default::default();
                if let Some(codec) = mediapart.codec {
                    str.push_str(format!("{}: {}", gettext("Codec"), codec).as_str());
                }
                if let Some(language) = mediapart.display_language {
                    str.push_str(format!("\n{}: {}", gettext("Language"), language).as_str());
                }
                if let Some(title) = mediapart.title {
                    str.push_str(format!("\n{}: {}", gettext("Title"), title).as_str());
                }
                if let Some(bitrate) = mediapart.bit_rate {
                    str.push_str(
                        format!("\n{}: {}it/s", gettext("Bitrate"), bytefmt::format(bitrate))
                            .as_str(),
                    );
                }
                if let Some(bitdepth) = mediapart.bit_depth {
                    str.push_str(format!("\n{}: {} bit", gettext("BitDepth"), bitdepth).as_str());
                }
                if let Some(samplerate) = mediapart.sample_rate {
                    str.push_str(
                        format!("\n{}: {} Hz", gettext("SampleRate"), samplerate).as_str(),
                    );
                }
                if let Some(height) = mediapart.height {
                    str.push_str(format!("\n{}: {}", gettext("Height"), height).as_str());
                }
                if let Some(width) = mediapart.width {
                    str.push_str(format!("\n{}: {}", gettext("Width"), width).as_str());
                }
                if let Some(colorspace) = mediapart.color_space {
                    str.push_str(format!("\n{}: {}", gettext("ColorSpace"), colorspace).as_str());
                }
                if let Some(displaytitle) = mediapart.display_title {
                    str.push_str(
                        format!("\n{}: {}", gettext("DisplayTitle"), displaytitle).as_str(),
                    );
                }
                if let Some(channel) = mediapart.channels {
                    str.push_str(format!("\n{}: {}", gettext("Channel"), channel).as_str());
                }
                if let Some(channellayout) = mediapart.channel_layout {
                    str.push_str(
                        format!("\n{}: {}", gettext("ChannelLayout"), channellayout).as_str(),
                    );
                }
                if let Some(averageframerate) = mediapart.average_frame_rate {
                    str.push_str(
                        format!("\n{}: {}", gettext("AverageFrameRate"), averageframerate).as_str(),
                    );
                }
                if let Some(pixelformat) = mediapart.pixel_format {
                    str.push_str(format!("\n{}: {}", gettext("PixelFormat"), pixelformat).as_str());
                }
                let inscription = gtk::Inscription::builder()
                    .text(&str)
                    .min_lines(14)
                    .hexpand(true)
                    .margin_start(15)
                    .margin_end(15)
                    .yalign(0.0)
                    .build();
                mediapartbox.append(&typebox);
                mediapartbox.append(&inscription);
                mediapartbox.add_css_class("card");
                mediapartbox.add_css_class("sbackground");
                mediabox.append(&mediapartbox);
            }

            mediascrolled.set_child(Some(&mediabox));
            singlebox.append(mediascrolled);
            mediainfobox.append(&singlebox);
        }
        mediainforevealer.set_reveal_child(true);
    }

    pub async fn setactorscrolled(&self, actors: Vec<SimpleListItem>) {
        let hortu = self.imp().actorhortu.get();
        hortu.set_items(actors);
    }

    pub async fn set_lists(&self, id: &str) {
        futures_util::join!(self.sets("Recommend", id), self.sets("Included In", id));
    }

    pub async fn sets(&self, types: &str, id: &str) {
        let hortu = match types {
            "Recommend" => self.imp().recommendhortu.get(),
            "Included In" => self.imp().includehortu.get(),
            "Additional Parts" => self.imp().additionalhortu.get(),
            _ => return,
        };

        let id = id.to_string();
        let types = types.to_string();

        let mut events = fetch_with_cache(
            &format!("item_{types}_{id}"),
            CachePolicy::ReadCacheAndRefresh,
            async move {
                match types.as_str() {
                    "Recommend" => JELLYFIN_CLIENT.get_similar(&id).await,
                    "Included In" => JELLYFIN_CLIENT.get_included(&id).await,
                    "Additional Parts" => JELLYFIN_CLIENT.get_additional(&id).await,
                    _ => Ok(List::default()),
                }
            },
        )
        .await;

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data, .. } => {
                    hortu.set_items(data.items);
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                }
            }
        }
    }

    pub fn set_flowbuttons(&self, infos: Vec<SGTitem>, type_: &str) {
        let imp = self.imp();
        let horbu = match type_ {
            "Genres" => imp.genreshorbu.get(),
            "Studios" => imp.studioshorbu.get(),
            "Tags" => imp.tagshorbu.get(),
            _ => return,
        };

        horbu.set_items(&infos, type_);
    }

    pub fn set_flowlinks(&self, links: Vec<Urls>) {
        self.imp().linkshorbu.set_links(&links);
    }

    pub fn window(&self) -> Window {
        self.root().unwrap().downcast::<Window>().unwrap()
    }

    #[template_callback]
    fn edge_overshot_cb(&self, pos: PositionType, _window: &ScrolledWindow) {
        if pos != gtk::PositionType::Top {
            return;
        }

        let carousel = self.imp().main_carousel.get();
        carousel.scroll_to(&carousel.nth_page(0), true);
    }

    #[template_callback]
    async fn play_cb(&self) {
        let video_dropdown = self.imp().namedropdown.get();
        let sub_dropdown = self.imp().subdropdown.get();

        let Some(video_object) = video_dropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
        else {
            self.toast(gettext("No video source found"));
            return;
        };

        let sub_dl = sub_dropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
            .map(|obj| obj.borrow::<DropdownList>().to_owned());

        let video_dl: std::cell::Ref<DropdownList> = video_object.borrow();
        let (sub_index, sub_lang) = sub_dl
            .map(|sub_dl| {
                (
                    sub_dl.index.unwrap_or_default(),
                    sub_dl.sub_lang.to_owned().unwrap_or_default(),
                )
            })
            .unwrap_or_default();

        let info = SelectedVideoSubInfo {
            sub_index,
            video_index: video_dl.index.unwrap_or_default(),
            sub_lang,
            media_source_id: video_dl.id.to_owned().unwrap_or_default(),
        };

        let Some(item) = self
            .current_item()
            .or_else(|| (!self.is_series_view()).then(|| self.item()))
        else {
            return;
        };
        let start_seconds = item.playback_position_ticks() as f64 / 10_000_000.0;

        let episode_list = self.imp().episode_list_vec.borrow();
        let episode_list: Vec<TuItem> = episode_list
            .iter()
            .map(|item| TuItem::from_simple(item.to_owned()))
            .collect();

        let matcher = self.imp().video_version_matcher.borrow().to_owned();

        self.window()
            .play_media(Some(info), item, episode_list, matcher, start_seconds);
    }

    #[template_callback]
    fn on_rightbutton_clicked(&self) {
        self.scroll_controls_anime::<true>();
    }

    #[template_callback]
    fn on_enter_focus(&self) {
        self.on_enter_scroll_controls();
    }

    #[template_callback]
    fn on_leave_focus(&self) {
        self.on_leave_scroll_controls();
    }

    #[template_callback]
    fn on_leftbutton_clicked(&self) {
        self.scroll_controls_anime::<false>();
    }

    #[template_callback]
    async fn on_season_view_more_clicked(&self) {
        let selected = self.imp().seasonlist.selected() as usize;
        let season = self.imp().season_list_vec.borrow().get(selected).cloned();
        let Some(season) = season else {
            return;
        };

        let item = TuItem::from_simple(season);
        item.activate(self);
    }
}

impl HorControlsExt for ItemPage {
    fn scroll_widget(&self) -> gtk::ScrolledWindow {
        self.imp().scrolled.get()
    }

    fn left_button(&self) -> gtk::Button {
        self.imp().left_button.get()
    }

    fn right_button(&self) -> gtk::Button {
        self.imp().right_button.get()
    }

    fn show_left_animation_cell(&self) -> &std::cell::OnceCell<adw::TimedAnimation> {
        &self.imp().show_left_animation
    }

    fn hide_left_animation_cell(&self) -> &std::cell::OnceCell<adw::TimedAnimation> {
        &self.imp().hide_left_animation
    }

    fn show_right_animation_cell(&self) -> &std::cell::OnceCell<adw::TimedAnimation> {
        &self.imp().show_right_animation
    }

    fn hide_right_animation_cell(&self) -> &std::cell::OnceCell<adw::TimedAnimation> {
        &self.imp().hide_right_animation
    }

    fn is_hovering(&self) -> &std::cell::Cell<bool> {
        &self.imp().is_hovering
    }
}

pub fn dt(date: Option<chrono::DateTime<Utc>>) -> String {
    let Some(date) = date else {
        return "".to_string();
    };
    date.naive_local().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[derive(Debug, Clone)]
pub struct SelectedVideoSubInfo {
    pub sub_lang: String,
    pub sub_index: i64,
    pub video_index: i64,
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
