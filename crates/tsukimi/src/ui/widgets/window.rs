use adw::prelude::*;
use gettextrs::gettext;
use gtk::{
    Widget,
    subclass::prelude::*,
};
mod imp {
    use std::cell::{
        Cell,
        OnceCell,
    };

    use adw::subclass::application_window::AdwApplicationWindowImpl;
    use glib::subclass::InitializingObject;
    use gtk::{
        CompositeTemplate,
        glib,
        prelude::{
            ObjectExt,
            StaticTypeExt,
            WidgetExt,
        },
        subclass::prelude::*,
    };

    use crate::{
        ui::{
            SETTINGS,
            mpv::{
                control_sidebar::MPVControlSidebar,
                page::MPVPage,
            },
            provider::{
                account_item::AccountItem,
                tu_object::TuObject,
            },
            widgets::{
                hero_transition::HeroStage,
                media_viewer::MediaViewer,
                player_toolbar::PlayerToolbarBox,
                reorder_box::ReorderBox,
                search_bar::HeaderSearchBar,
                spinner_revealer::SpinnerRevealer,
                tu_overview_item::imp::ViewGroup,
                utils::TuItemBuildExt,
            },
        },
        utils::spawn,
    };

    pub struct AccountStore(pub gtk::gio::ListStore);

    impl Default for AccountStore {
        fn default() -> Self {
            Self(gtk::gio::ListStore::new::<AccountItem>())
        }
    }

    // Object holding the state
    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/window.ui")]
    pub struct Window {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub selectlist: TemplateChild<adw::Sidebar>,
        #[template_child]
        pub insidestack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub backgroundstack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub split_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub navipage: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub nav_toolbar_view: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub nav_header_bar: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub toast: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub rootpic: TemplateChild<gtk::Picture>,
        #[template_child]
        pub serversbox: TemplateChild<ReorderBox>,
        #[template_child]
        pub login_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub namerow: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub player_toolbar_box: TemplateChild<PlayerToolbarBox>,
        #[template_child]
        pub spinner_revealer: TemplateChild<SpinnerRevealer>,
        #[template_child]
        pub mpvpage: TemplateChild<gtk::StackPage>,
        #[template_child]
        pub mpvnav: TemplateChild<MPVPage>,
        #[template_child]
        pub media_viewer: TemplateChild<MediaViewer>,
        #[template_child]
        pub servers_section: TemplateChild<adw::SidebarSection>,
        pub accounts_store: AccountStore,
        pub selection: gtk::SingleSelection,

        #[template_child]
        pub main_toolbar_view: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub hero_stage: TemplateChild<HeroStage>,
        #[template_child]
        pub mainpage: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub mainview: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub homepage: TemplateChild<adw::Bin>,
        #[template_child]
        pub likedpage: TemplateChild<adw::Bin>,
        #[template_child]
        pub header_search_bar: TemplateChild<HeaderSearchBar>,
        #[template_child]
        pub mpv_playlist: TemplateChild<gtk::ListView>,
        #[template_child]
        pub mpv_control_sidebar: TemplateChild<MPVControlSidebar>,

        #[template_child]
        pub mpv_view: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub mpv_view_switcher: TemplateChild<adw::ViewSwitcher>,
        #[template_child]
        pub mpv_view_stack: TemplateChild<adw::ViewStack>,

        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,

        pub last_content_list_selection: Cell<Option<i32>>,

        pub mpv_playlist_selection: gtk::SingleSelection,
        pub mpv_playlist_generation: Cell<u64>,
        pub mpv_switcher_pressed_active_tab: Cell<bool>,
        pub fullscreen_before_playback: Cell<bool>,

        pub suspend_cookie: Cell<Option<u32>>,
        pub reset_generation: Cell<u64>,

        pub player_content_inset_provider: OnceCell<gtk::CssProvider>,

        #[template_child]
        pub sidebar_breakpoint: TemplateChild<adw::Breakpoint>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Window {
        const NAME: &'static str = "AppWindow";
        type Type = super::Window;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            HeroStage::ensure_type();
            ReorderBox::ensure_type();
            HeaderSearchBar::ensure_type();
            SpinnerRevealer::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
            klass.install_action("win.relogin", None, move |window, _action, _parameter| {
                window.placeholder();
            });
            klass.install_action("win.sidebar", None, move |window, _action, _parameter| {
                window.sidebar();
            });
            klass.install_action(
                "setting.account",
                None,
                move |window, _action, _parameter| {
                    window.account_settings();
                },
            );
            klass.install_action("win.toggle-fullscreen", None, |obj, _, _| {
                obj.toggle_fullscreen();
            });
            klass.install_action("win.search", None, |obj, _, _| {
                obj.searchpage();
            });
            klass.install_action("win.add-server", None, |obj, _, _| {
                obj.new_account();
            });
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for Window {
        fn constructed(&self) {
            // Call "constructed" on parent
            self.parent_constructed();

            let store = gtk::gio::ListStore::new::<TuObject>();
            self.mpv_playlist_selection.set_model(Some(&store));
            self.mpv_playlist
                .set_model(Some(&self.mpv_playlist_selection));
            self.mpv_playlist.set_factory(Some(
                gtk::SignalListItemFactory::new()
                    .tu_overview_item(ViewGroup::EpisodesView, Default::default()),
            ));
            self.mpv_control_sidebar
                .set_player(Some(&self.mpvnav.imp().video.get()));

            let obj = self.obj();
            self.hero_stage.bind_navigation_view(&self.mainview);

            let player_content_inset_provider = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(
                &obj.display(),
                &player_content_inset_provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
            self.player_content_inset_provider
                .set(player_content_inset_provider)
                .expect("player content inset provider must only be initialized once");
            self.player_toolbar_box
                .bind_property("revealed", &*self.main_toolbar_view, "reveal-bottom-bars")
                .sync_create()
                .build();
            self.main_toolbar_view
                .connect_bottom_bar_height_notify(glib::clone!(
                    #[weak]
                    obj,
                    move |_| obj.update_player_content_inset()
                ));
            obj.update_player_content_inset();

            self.sidebar_breakpoint.connect_apply(glib::clone!(
                #[weak]
                obj,
                move |_breakpoint| {
                    obj.imp().split_view.set_collapsed(true);
                }
            ));
            self.sidebar_breakpoint.connect_unapply(glib::clone!(
                #[weak]
                obj,
                move |_breakpoint| {
                    if !SETTINGS.is_overlay() {
                        obj.imp().split_view.set_collapsed(false);
                    }
                }
            ));

            obj.bind_about_action();
            obj.setup_sidebar_servers();
            obj.setup_mpv_view_switcher();

            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                obj,
                async move {
                    obj.reload_servers();
                    obj.try_auto_select_server().await;
                    obj.set_shortcuts();
                },
            ));
        }

        fn dispose(&self) {
            if let Some(provider) = self.player_content_inset_provider.get() {
                gtk::style_context_remove_provider_for_display(&self.obj().display(), provider);
            }
        }
    }

    impl WidgetImpl for Window {}

    impl WindowImpl for Window {
        // Save window state right before the window will be closed
        fn close_request(&self) -> glib::Propagation {
            // Save window size
            self.obj()
                .save_window_state()
                .expect("Failed to save window state");
            // Allow to invoke other event handlers
            glib::Propagation::Proceed
        }
    }

    impl ApplicationWindowImpl for Window {}
    impl AdwApplicationWindowImpl for Window {}
}

use super::{
    home::HomePage,
    item::{
        ItemPage,
        SelectedVideoSubInfo,
    },
    liked::LikedPage,
    search::SearchPage,
    server_action_row,
    server_panel::ServerPanel,
    utils::GlobalToast,
};
use crate::{
    client::{
        Account,
        jellyfin_client::JELLYFIN_CLIENT,
    },
    ui::{
        models::SETTINGS,
        provider::{
            IS_ADMIN,
            account_item::AccountItem,
            core_song::CoreSong,
            tu_item::TuItem,
            tu_object::TuObject,
        },
    },
    utils::{
        resolve_picture_file,
        spawn,
        spawn_tokio,
    },
};
use glib::Object;
use gtk::{
    gio,
    glib,
    template_callbacks,
};

glib::wrapper! {
    pub struct Window(ObjectSubclass<imp::Window>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget, gtk::HeaderBar,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

#[template_callbacks]
impl Window {
    fn update_player_content_inset(&self) {
        let imp = self.imp();
        let Some(provider) = imp.player_content_inset_provider.get() else {
            return;
        };
        let inset = imp.main_toolbar_view.bottom_bar_height();

        if inset == 0 {
            provider.load_from_string("");
            return;
        }

        const PLAYER_SCROLL_CONTENT_SELECTOR: &str = r#"
        .player-toolbar-scroll-area scrolledwindow > viewport > box.vertical,
        .player-toolbar-scroll-area scrolledwindow > viewport > reorder-box,
        .player-toolbar-scroll-area scrolledwindow > viewport > clamp,
        .player-toolbar-scroll-area scrolledwindow > viewport > stack,
        .player-toolbar-scroll-area scrolledwindow > viewport > revealer,
        .player-toolbar-scroll-area scrolledwindow > viewport > list,
        .player-toolbar-scroll-area scrolledwindow > viewport > flowbox,
        .player-toolbar-scroll-area scrolledwindow > listview:not(.horizontal-listview),
        .player-toolbar-scroll-area scrolledwindow > gridview,
        .player-toolbar-scroll-area scrolledwindow > columnview
        "#;

        provider.load_from_string(&format!(
            "{PLAYER_SCROLL_CONTENT_SELECTOR} {{\n  padding-bottom: {inset}px;\n}}\n\
             .player-toolbar-scroll-area scrolledwindow > scrollbar.vertical {{\n  margin-bottom: {inset}px;\n}}"
        ));
    }

    pub fn homepage(&self) {
        let imp = self.imp();
        if imp.homepage.child().is_none() {
            imp.homepage.set_child(Some(&HomePage::new()));
        }
        let title = gettext("Home");
        imp.navipage.set_title(&title);
        imp.mainpage.set_title(&title);
        imp.mainview.pop_to_tag("mainpage");
        imp.insidestack.set_visible_child_name("homepage");
        imp.selectlist.set_selected(0);
        imp.last_content_list_selection.replace(Some(0));
        self.sync_home_hero_header();
    }

    pub fn likedpage(&self) {
        let imp = self.imp();
        if imp.likedpage.child().is_none() {
            imp.likedpage.set_child(Some(&LikedPage::new()));
        }
        let title = gettext("Liked");
        imp.navipage.set_title(&title);
        imp.mainpage.set_title(&title);
        imp.mainview.pop_to_tag("mainpage");
        imp.insidestack.set_visible_child_name("likedpage");
        imp.selectlist.set_selected(1);
        imp.last_content_list_selection.replace(Some(1));
        self.sync_home_hero_header();
    }

    pub fn sync_home_hero_header(&self) {
        let imp = self.imp();
        let on_home = imp.insidestack.visible_child_name().as_deref() == Some("homepage");
        let state = if on_home && let Some(home) = imp.homepage.child().and_downcast::<HomePage>() {
            home.hero_header_state()
        } else {
            super::home::HomeHeaderState::default()
        };

        if imp.nav_toolbar_view.is_extend_content_to_top_edge() != state.extend_to_top {
            imp.nav_toolbar_view
                .set_extend_content_to_top_edge(state.extend_to_top);
        }
        if imp.nav_header_bar.shows_title() != state.show_title {
            imp.nav_header_bar.set_show_title(state.show_title);
        }
        if state.hero_transparent != imp.nav_toolbar_view.has_css_class("home-hero-header") {
            if state.hero_transparent {
                imp.nav_toolbar_view.add_css_class("home-hero-header");
            } else {
                imp.nav_toolbar_view.remove_css_class("home-hero-header");
            }
        }
        if state.scrolled != imp.nav_toolbar_view.has_css_class("home-hero-scrolled") {
            if state.scrolled {
                imp.nav_toolbar_view.add_css_class("home-hero-scrolled");
            } else {
                imp.nav_toolbar_view.remove_css_class("home-hero-scrolled");
            }
        }
    }

    pub fn searchpage(&self) {
        let imp = self.imp();
        if let Some(page) = imp.mainview.visible_page().and_downcast::<SearchPage>() {
            page.focus_search();
            return;
        }
        imp.mainview.pop_to_tag("mainpage");
        imp.header_search_bar.focus_entry();
    }

    #[template_callback]
    fn on_header_search_activated(&self) {
        let imp = self.imp();
        let query = imp.header_search_bar.search_query();
        if query.text.len() < 2 {
            return;
        }
        imp.header_search_bar.clear_focus();
        let page = SearchPage::new_with_query(query);
        page.set_title(&gettext("Search"));
        imp.mainview.push(&page);
    }

    #[template_callback]
    fn on_mainview_popped(&self, _page: &adw::NavigationPage) {
        self.refresh_homepage_if_needed();
    }

    pub fn now_page_tag(&self) -> Option<String> {
        let now_page = self.imp().mainview.visible_page()?;

        now_page.tag().map(|s| s.to_string())
    }

    fn setup_sidebar_servers(&self) {
        let imp = self.imp();
        imp.servers_section
            .bind_model(Some(&imp.accounts_store.0), |obj| {
                let account = obj
                    .downcast_ref::<AccountItem>()
                    .expect("accounts_store must contain AccountItem");
                let check = gtk::Image::builder()
                    .icon_name("object-select-symbolic")
                    .valign(gtk::Align::Center)
                    .build();
                account
                    .bind_property("is-active", &check, "visible")
                    .sync_create()
                    .build();

                let suffix = adw::Bin::builder().child(&check).build();
                suffix.connect_map(|widget| {
                    if let Some(row) = widget.ancestor(gtk::ListBoxRow::static_type()) {
                        row.add_css_class("sidebar-server-row");
                    }
                });

                adw::SidebarItem::builder()
                    .title(account.servername())
                    .subtitle(account.username())
                    .icon_name(account.icon_name())
                    .suffix(&suffix)
                    .build()
            });
    }

    pub fn reload_servers(&self) {
        let imp = self.imp();
        let accounts = SETTINGS.accounts();
        let active_account = JELLYFIN_CLIENT.session().account.clone();

        let store_items: Vec<AccountItem> = accounts
            .iter()
            .map(|account| {
                let item = AccountItem::from_simple(account);
                item.set_is_active(
                    !active_account.user_id.is_empty() && *account == active_account,
                );
                item
            })
            .collect();
        imp.accounts_store
            .0
            .splice(0, imp.accounts_store.0.n_items(), &store_items);

        imp.serversbox.remove_all();
        if accounts.is_empty() {
            imp.login_stack.set_visible_child_name("no-server");
            return;
        }
        imp.login_stack.set_visible_child_name("servers");

        for account in accounts {
            let row = server_action_row::ServerActionRow::new(account);
            imp.serversbox.append(&row);
        }
    }

    async fn try_auto_select_server(&self) {
        if !SETTINGS.auto_select_server() || !JELLYFIN_CLIENT.session().account.user_id.is_empty() {
            return;
        }
        let preferred = SETTINGS.preferred_server();
        let Some(account) = SETTINGS
            .accounts()
            .into_iter()
            .find(|account| account.servername == preferred)
        else {
            return;
        };
        self.switch_server(account).await;
    }

    pub async fn switch_server(&self, account: Account) {
        let _ = SETTINGS.set_preferred_server(&account.servername);
        let _ = JELLYFIN_CLIENT.init(&account).await;
        self.update_active_server_indicator();
        self.reset();
    }

    fn update_active_server_indicator(&self) {
        let active_account = JELLYFIN_CLIENT.session().account.clone();
        let has_active = !active_account.user_id.is_empty();
        let store = &self.imp().accounts_store.0;
        for i in 0..store.n_items() {
            if let Some(item) = store.item(i).and_downcast::<AccountItem>() {
                item.set_is_active(has_active && item.account() == active_account);
            }
        }
    }

    #[template_callback]
    fn on_servers_reordered(&self, old_index: u32, new_index: u32) {
        let old_idx = old_index as usize;
        let new_idx = new_index as usize;
        let mut accounts = SETTINGS.accounts();
        if old_idx >= accounts.len() || new_idx >= accounts.len() || old_idx == new_idx {
            return;
        }

        let moved = accounts.remove(old_idx);
        accounts.insert(new_idx, moved);
        if let Err(e) = SETTINGS.set_accounts(accounts) {
            tracing::warn!("Failed to persist reordered servers: {e}");
            return;
        }

        // Sync sidebar ListStore in-place without rebuilding serversbox so the drop animation finishes cleanly.
        let store = &self.imp().accounts_store.0;
        if let Some(item) = store.item(old_index) {
            store.remove(old_index);
            store.insert(new_index, &item);
        }
    }

    pub fn reset(&self) {
        let generation = self.imp().reset_generation.get().wrapping_add(1);
        self.imp().reset_generation.set(generation);

        self.mainpage();
        self.imp().selectlist.set_selected(0);

        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                obj.account_setup().await;
                obj.remove_all();

                // Yield one frame so the window transition and old-page teardown paint
                // before mounting the new HomePage.
                glib::timeout_future(std::time::Duration::from_millis(16)).await;
                if obj.imp().reset_generation.get() != generation {
                    return;
                }

                obj.homepage();

                let source =
                    spawn_tokio(async move { JELLYFIN_CLIENT.get_user_avatar_source().await })
                        .await;
                if obj.imp().reset_generation.get() != generation {
                    return;
                }
                let source = match source {
                    Ok(source) => source,
                    Err(e) => {
                        obj.toast(e.to_string());
                        return;
                    }
                };
                if let Some(source) = source
                    && let Ok(avatar) = resolve_picture_file(source).await
                    && let Ok(paintable) =
                        super::image_paintable::paintable_from_file(avatar, None).await
                {
                    if obj.imp().reset_generation.get() != generation {
                        return;
                    }
                    obj.imp().avatar.set_custom_image(Some(&paintable));
                } else if obj.imp().reset_generation.get() == generation {
                    obj.imp()
                        .avatar
                        .set_custom_image(None::<&gtk::gdk::Paintable>);
                }
            }
        ));
    }

    pub fn reveal_spinner(&self, reveal: bool) {
        self.imp().spinner_revealer.reveal(reveal);
    }

    pub async fn account_setup(&self) {
        let imp = self.imp();
        let s = JELLYFIN_CLIENT.session();
        imp.namerow.set_title(&s.account.username);
        imp.namerow.set_subtitle(&s.account.servername);
    }

    pub fn account_settings(&self) {
        let window_clone = self.clone();
        let ac = crate::ui::widgets::account_settings::AccountSettings::new(window_clone);
        ac.set_transient_for(Some(self));
        ac.set_application(Some(&self.application().unwrap()));
        ac.present();
    }

    pub fn save_window_state(&self) -> Result<(), glib::BoolError> {
        let (width, height) = self.default_size();
        SETTINGS.set_window_dismension(width, height)?;

        SETTINGS.set_is_maximized(self.is_maximized())?;
        SETTINGS.set_is_fullscreen(self.is_fullscreen())?;

        Ok(())
    }

    pub fn load_window_state(&self) {
        let (width, height) = SETTINGS.window_dismension();
        self.set_default_size(width, height);

        if SETTINGS.is_maximized() {
            self.maximize();
        }

        if SETTINGS.is_fullscreen() {
            self.fullscreen();
        }

        self.overlay_sidebar(SETTINGS.is_overlay());
    }

    pub fn new(app: &crate::Application) -> Self {
        Object::builder().property("application", app).build()
    }

    pub fn set_title(&self, title: &str) {
        self.imp().navipage.set_title(title);
        self.imp().mainpage.set_title(title);
    }

    pub fn mainpage(&self) {
        self.imp().stack.set_visible_child_name("main");
    }

    pub fn refresh_homepage_if_needed(&self) {
        if self.now_page_tag() == Some("mainpage".into())
            && SETTINGS.is_refresh()
            && let Some(homepage) = self.imp().homepage.child().and_downcast_ref::<HomePage>()
        {
            homepage.update(false);
        }
    }

    fn placeholder(&self) {
        self.imp().stack.set_visible_child_name("placeholder");
    }

    fn sidebar(&self) {
        let imp = self.imp();
        imp.split_view
            .set_show_sidebar(!imp.split_view.shows_sidebar());
    }

    pub fn overlay_sidebar(&self, overlay: bool) {
        self.imp().split_view.set_collapsed(overlay);
    }

    pub fn add_toast(&self, toast: adw::Toast) {
        self.imp().toast.add_toast(toast);
    }

    pub fn current_view_name(&self) -> String {
        self.imp()
            .insidestack
            .visible_child_name()
            .unwrap()
            .to_string()
    }

    pub fn set_rootpic(&self, file: gio::File) {
        const BACKGROUND_OPACITY: f64 = 0.20;

        let backgroundstack = &self.imp().backgroundstack;
        let paintable = crate::ui::provider::background_paintable::BackgroundPaintable::default();
        paintable.set_pic(file);
        let pic = gtk::Picture::builder()
            .paintable(&paintable)
            .halign(gtk::Align::Fill)
            .valign(gtk::Align::Fill)
            .hexpand(true)
            .vexpand(true)
            .content_fit(gtk::ContentFit::Cover)
            .opacity(BACKGROUND_OPACITY)
            .build();
        backgroundstack.add_child(&pic);
        backgroundstack.set_visible_child(&pic);

        if backgroundstack.observe_children().n_items() > 2
            && let Some(child) = backgroundstack.first_child()
        {
            backgroundstack.remove(&child);
        }
    }

    pub fn new_account(&self) {
        let dialog = crate::ui::widgets::account_add::AccountWindow::new();
        dialog.present(Some(self));
    }

    pub fn new_account_with_type(&self, server_type: crate::client::account::ServerType) {
        let dialog = crate::ui::widgets::account_add::AccountWindow::with_server_type(server_type);
        dialog.present(Some(self));
    }

    pub fn reveal_image(&self, source_widget: &impl IsA<gtk::Widget>) {
        let imp = self.imp();
        imp.media_viewer.reveal(source_widget);
    }

    pub fn media_viewer_show_paintable(&self, paintable: Option<gtk::gdk::Paintable>) {
        let Some(paintable) = paintable else {
            return;
        };

        self.imp().media_viewer.view_image(paintable);
    }

    #[template_callback]
    fn on_add_emby_server(&self) {
        self.new_account_with_type(crate::client::account::ServerType::Emby);
    }

    #[template_callback]
    fn on_add_jellyfin_server(&self) {
        self.new_account_with_type(crate::client::account::ServerType::Jellyfin);
    }

    pub async fn bind_song_model(&self, active_model: gio::ListStore, active_core_song: CoreSong) {
        self.imp()
            .player_toolbar_box
            .bind_song_model(active_model, active_core_song)
            .await;
    }

    pub fn play_media(
        &self, selected: Option<SelectedVideoSubInfo>, item: TuItem, episode_list: Vec<TuItem>,
        matcher: Option<String>, start_seconds: f64,
    ) {
        let imp = self.imp();
        imp.fullscreen_before_playback.set(self.is_fullscreen());
        let playlist_gen = imp.mpv_playlist_generation.get().wrapping_add(1);
        imp.mpv_playlist_generation.set(playlist_gen);
        imp.stack.set_visible_child_name("mpv");
        self.prevent_suspend();

        let should_load_season_playlist = episode_list.is_empty()
            && item.item_type() == crate::ui::provider::tu_item::item_type::EPISODE;
        let episode_for_playlist = should_load_season_playlist.then(|| item.clone());

        self.set_mpv_playlist(&episode_list);
        imp.mpvnav
            .play(selected, item, episode_list, matcher, start_seconds);

        if let Some(episode) = episode_for_playlist {
            self.load_season_playlist_for_episode(episode, playlist_gen);
        }
    }

    pub fn exit_mpv(&self) {
        let imp = self.imp();
        imp.mpv_playlist_generation
            .set(imp.mpv_playlist_generation.get().wrapping_add(1));
        imp.mpv_view.set_show_sidebar(false);
        imp.stack.set_visible_child_name("main");
        if self.is_fullscreen() && !imp.fullscreen_before_playback.get() {
            self.unfullscreen();
        }
        self.allow_suspend();
        self.refresh_homepage_if_needed();
    }

    fn load_season_playlist_for_episode(&self, item: TuItem, generation: u64) {
        let item_id = item.id();
        let series_id = item.series_id();
        let season_id = item.season_id();

        spawn(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let (series_id, season_id) = match (series_id, season_id) {
                    (Some(series_id), Some(season_id))
                        if !series_id.is_empty() && !season_id.is_empty() =>
                    {
                        (series_id, season_id)
                    }
                    _ => {
                        let id_clone = item_id.clone();
                        let Ok(info) =
                            spawn_tokio(
                                async move { JELLYFIN_CLIENT.get_item_info(&id_clone).await },
                            )
                            .await
                        else {
                            return;
                        };
                        let (Some(series_id), Some(season_id)) = (info.series_id, info.season_id)
                        else {
                            return;
                        };
                        if series_id.is_empty() || season_id.is_empty() {
                            return;
                        }
                        (series_id, season_id)
                    }
                };

                let mut events = crate::utils::fetch_with_cache(
                    &format!("season_{season_id}"),
                    crate::utils::CachePolicy::ReadCacheAndRefresh,
                    async move {
                        JELLYFIN_CLIENT
                            .get_episodes_all(&series_id, &season_id)
                            .await
                    },
                )
                .await;

                while let Some(event) = events.recv().await {
                    if window.imp().mpv_playlist_generation.get() != generation
                        || !window.is_on_mpv_stack()
                    {
                        return;
                    }
                    if let crate::utils::CacheEvent::Data { data, .. } = event {
                        let episodes: Vec<TuItem> =
                            data.items.into_iter().map(TuItem::from_simple).collect();
                        if !episodes.is_empty() {
                            window.set_mpv_playlist(&episodes);
                            window.imp().mpvnav.set_episode_list(episodes);
                        }
                    }
                }
            }
        ));
    }

    pub fn push_page<T>(&self, page: &T, tag: &str, name: &str)
    where
        T: NavigationPageExt,
    {
        let imp = self.imp();
        let title = if name.trim().is_empty() {
            crate::CLIENT_ID
        } else {
            name
        };
        page.set_title(title);
        if imp.mainview.find_page(tag).is_some() {
            imp.mainview.pop_to_tag(tag);
            return;
        }
        page.set_tag(Some(tag));
        imp.mainview.push(page);
    }

    pub fn push_page_with_hero(
        &self, page: &ItemPage, tag: &str, name: &str,
        source: crate::ui::widgets::hero_transition::HeroSource,
    ) {
        let imp = self.imp();
        let title = if name.trim().is_empty() {
            crate::CLIENT_ID
        } else {
            name
        };
        NavigationPageExt::set_title(page, title);
        if imp.mainview.find_page(tag).is_some() {
            imp.mainview.pop_to_tag(tag);
            return;
        }
        NavigationPageExt::set_tag(page, Some(tag));
        let target = page.poster_hero_target();
        imp.hero_stage
            .push_with_hero(&imp.mainview, source, page, &target);
    }

    #[template_callback]
    pub fn on_home_update(&self) {
        if let Some(homepage) = self.imp().homepage.child().and_downcast::<HomePage>() {
            homepage.update(false);
        }
        self.homepage();
    }

    #[template_callback]
    pub fn on_liked_update(&self) {
        if let Some(likedpage) = self.imp().likedpage.child().and_downcast::<LikedPage>() {
            likedpage.update();
        }
        self.likedpage();
    }

    pub fn remove_all(&self) {
        self.imp().homepage.set_child(None::<&Widget>);
        self.imp().likedpage.set_child(None::<&Widget>);
        self.imp().header_search_bar.reset();
        self.imp().player_toolbar_box.on_stop_button_clicked();
    }

    #[template_callback]
    fn avatar_pressed_cb(&self) {
        if !IS_ADMIN.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }

        let page = ServerPanel::new();
        let tag = gettext("Server Panel");
        page.set_tag(Some(&tag));
        self.push_page(&page, &tag, &tag);
    }

    fn is_on_mpv_stack(&self) -> bool {
        self.imp().stack.visible_child_name() == Some("mpv".into())
    }

    pub fn toggle_fullscreen(&self) {
        if self.is_fullscreen() {
            self.unfullscreen();
        } else {
            self.fullscreen();
        }
    }

    #[template_callback]
    fn key_pressed_cb(
        &self, key: gtk::gdk::Key, _code: u32, state: gtk::gdk::ModifierType,
    ) -> bool {
        if self.is_on_mpv_stack() {
            return self.imp().mpvnav.key_pressed_cb(key, state);
        }

        false
    }

    #[template_callback]
    fn key_released_cb(&self, key: gtk::gdk::Key, _code: u32, state: gtk::gdk::ModifierType) {
        if self.is_on_mpv_stack() {
            self.imp().mpvnav.key_released_cb(key, state);
        }
    }

    #[template_callback]
    fn on_sidebar_activated(&self, index: u32) {
        let imp = self.imp();
        let sidebar = imp.selectlist.get();
        let Some(item) = sidebar.item(index) else {
            return;
        };
        let Some(section) = item.section() else {
            return;
        };

        if section == *imp.servers_section {
            let section_idx = item.section_index();
            let Some(account_item) = imp
                .accounts_store
                .0
                .item(section_idx)
                .and_downcast::<AccountItem>()
            else {
                return;
            };
            let account = account_item.account();
            if account == JELLYFIN_CLIENT.session().account {
                let restore = imp.last_content_list_selection.get().unwrap_or(0).max(0) as u32;
                imp.selectlist.set_selected(restore);
                return;
            }
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    obj.switch_server(account).await;
                }
            ));
            return;
        }

        let pos = item.section_index() as i32;
        let last_pos = imp.last_content_list_selection.get();
        if last_pos == Some(pos) {
            self.update_view(pos);
            return;
        }
        self.select_view(pos);
    }

    fn select_view(&self, pos: i32) {
        match pos {
            0 => self.homepage(),
            1 => self.likedpage(),
            _ => {}
        }
    }

    fn update_view(&self, pos: i32) {
        match pos {
            0 => self.on_home_update(),
            1 => self.on_liked_update(),
            _ => {}
        }
    }

    pub fn set_shortcuts(&self) {
        let shortcuts_action = gtk::gio::ActionEntry::builder("show-help-overlay")
            .activate(|window: &Window, _, _| {
                let Some(dialog) =
                    gtk::Builder::from_resource("/moe/tsuna/tsukimi/ui/mpv_shortcuts_window.ui")
                        .object::<adw::ShortcutsDialog>("shortcuts_dialog")
                else {
                    eprintln!("Failed to load shortcuts dialog");
                    return;
                };
                dialog.present(Some(window));
            })
            .build();
        self.add_action_entries([shortcuts_action]);
    }

    pub fn set_mpv_playlist(&self, episode_list: &[TuItem]) {
        let model = self.imp().mpv_playlist_selection.model();
        let Some(store) = model.and_downcast_ref::<gio::ListStore>() else {
            return;
        };
        let items = episode_list
            .iter()
            .map(|item| TuObject::new(item.to_owned()))
            .collect::<Vec<_>>();

        store.splice(0, store.n_items(), &items);
    }

    fn setup_mpv_view_switcher(&self) {
        let switcher = self.imp().mpv_view_switcher.get();
        let gesture = gtk::GestureClick::builder()
            .button(1)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        gesture.connect_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _, x, y| {
                let imp = window.imp();
                let on_active = is_active_switcher_tab_at(&imp.mpv_view_switcher, x, y);
                imp.mpv_switcher_pressed_active_tab.set(on_active);
            }
        ));
        gesture.connect_released(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _, x, y| {
                let imp = window.imp();
                let was_active = imp.mpv_switcher_pressed_active_tab.replace(false);
                if was_active && is_active_switcher_tab_at(&imp.mpv_view_switcher, x, y) {
                    imp.mpv_view.set_show_sidebar(false);
                }
            }
        ));
        switcher.add_controller(gesture);
    }

    fn toggle_mpv_sidebar_tab(&self, tab: &str) {
        let imp = self.imp();
        if imp.mpv_view.shows_sidebar()
            && imp.mpv_view_stack.visible_child_name().as_deref() == Some(tab)
        {
            imp.mpv_view.set_show_sidebar(false);
        } else {
            imp.mpv_view_stack.set_visible_child_name(tab);
            imp.mpv_view.set_show_sidebar(true);
        }
    }

    pub fn view_playlist(&self) {
        self.toggle_mpv_sidebar_tab("playlist");
    }

    pub fn view_control_sidebar(&self) {
        self.toggle_mpv_sidebar_tab("control-bar");
    }

    #[template_callback]
    async fn on_playlist_item_activated(&self, position: u32, view: &gtk::ListView) {
        let Some(model) = view.model() else {
            return;
        };

        let Some(item) = model.item(position).and_downcast::<TuObject>() else {
            return;
        };

        self.imp().mpvnav.in_play_item(item.item()).await;
    }

    fn prevent_suspend(&self) {
        crate::platform::prevent_suspend(self);
    }

    pub fn allow_suspend(&self) {
        crate::platform::allow_suspend(self);
    }

    pub async fn update_item_page(&self, current_item: TuItem) {
        let nav = self.imp().mainview.visible_page();
        let Some(now_page) = nav.and_downcast_ref::<ItemPage>() else {
            return;
        };
        now_page.update_intro(current_item).await;
    }

    pub fn close_on_error(&self, description: String) {
        let alert_dialog = adw::AlertDialog::builder()
            .heading(gettext("Fatal Error"))
            .body(gettext(&description))
            .build();
        alert_dialog.add_response("close", &gettext("Copy Error & Close"));
        alert_dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        alert_dialog.connect_response(
            Some("close"),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| {
                    let clipboard = window.clipboard();
                    clipboard.set_text(&description);
                    window.close();
                }
            ),
        );
        alert_dialog.present(Some(self));
    }

    pub fn alert_dialog(&self, alert_dialog: adw::AlertDialog) {
        alert_dialog.present(Some(self));
    }

    pub fn bind_about_action(&self) {
        let about_action = gtk::gio::ActionEntry::builder("about")
            .activate(|window, _, _| {
                let about = adw::AboutDialog::builder()
                    .application_name("Tsukimi")
                    .version(crate::config::version())
                    .comments("A simple third-party Jellyfin client.")
                    // TRANSLATORS: 'Name <email@domain.com>' or 'Name https://website.example'
                    .translator_credits(gettext("translator-credits"))
                    .website("https://github.com/tsukinaha/tsukimi")
                    .application_icon("moe.tsuna.tsukimi")
                    .license_type(gtk::License::Gpl30)
                    .copyright("© MutsumiUniverse")
                    .issue_url("https://github.com/tsukinaha/tsukimi/issues")
                    .build();
                about.set_debug_info(&format!(
                    "Version: {}\nArchitecture: {}\nGTK Version: {}.{}.{}\nADW Version: {}.{}.{}\nOS: {}\n",
                    crate::config::version(),
                    std::env::consts::ARCH,
                    gtk::major_version(),
                    gtk::minor_version(),
                    gtk::micro_version(),
                    adw::major_version(),
                    adw::minor_version(),
                    adw::micro_version(),
                    std::env::consts::OS
                ));
                about.add_acknowledgement_section(Some("Code"), &["Inaha", "amtoaer", "Kosette"]);
                about.add_acknowledgement_section(
                    Some("Special Thanks"),
                    &["Qound", "Eikano"],
                );
                about.add_other_app("io.github.mutsumiuniverse.fughetta", "Fughetta", "A GTK4 frontend for MPV, embedded by wl-proxy, written in Rust.");
                about.present(Some(window));
            })
            .build();

        self.add_action_entries([about_action]);
    }
}

fn is_active_switcher_tab_at(switcher: &adw::ViewSwitcher, x: f64, y: f64) -> bool {
    let Some(mut widget) = switcher.pick(x, y, gtk::PickFlags::DEFAULT) else {
        return false;
    };
    let switcher_widget = switcher.upcast_ref::<gtk::Widget>();
    loop {
        if widget == *switcher_widget {
            return false;
        }
        if widget.state_flags().contains(gtk::StateFlags::CHECKED) {
            return true;
        }
        let Some(parent) = widget.parent() else {
            return false;
        };
        widget = parent;
    }
}
