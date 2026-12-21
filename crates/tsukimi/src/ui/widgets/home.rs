use std::collections::HashSet;

use gettextrs::gettext;
use glib::Object;
use gtk::{
    gio,
    glib,
    prelude::*,
    subclass::prelude::*,
    template_callbacks,
};
use tracing::warn;

use super::{
    hortu_scrolled::HortuScrolled,
    single_grid::{
        SingleGrid,
        imp::ListType,
    },
    tu_item::{
        CardOptions,
        CardShape,
    },
    utils::GlobalToast,
    window::Window,
};
use crate::{
    client::{
        error::UserFacingError,
        jellyfin_client::JELLYFIN_CLIENT,
        structs::*,
    },
    fraction,
    fraction_reset,
    ui::{
        SETTINGS,
        provider::tu_item::{
            TuItem,
            collection_type::{
                BOOKS,
                HOME_VIDEOS,
                LIVE_TV,
                MOVIES,
                MUSIC,
                TV_SHOWS,
            },
            item_type::CHANNEL,
        },
    },
    utils::{
        CacheEvent,
        CachePolicy,
        CacheSource,
        fetch_with_cache,
        spawn,
        spawn_g_timeout,
        spawn_tokio,
        write_cache_entry,
    },
};

const TOP_SECTION_LIBRARY: &str = "library";
const TOP_SECTION_RESUME: &str = "resume";
const TOP_SECTION_NEXT_UP: &str = "nextup";
const DEFAULT_TOP_SECTION_ORDER: [&str; 3] =
    [TOP_SECTION_LIBRARY, TOP_SECTION_RESUME, TOP_SECTION_NEXT_UP];
const INITIAL_EAGER_LATEST_SHELVES: usize = 2;
const VIEWPORT_PRELOAD_MARGIN_PX: f64 = 520.0;

fn latest_card_shape(item_type: &str, collection_type: Option<&str>) -> CardShape {
    if item_type == CHANNEL {
        return CardShape::Portrait;
    }
    match collection_type {
        Some(MOVIES | BOOKS | TV_SHOWS) => CardShape::Portrait,
        Some(MUSIC | HOME_VIDEOS) => CardShape::Square,
        _ => CardShape::Backdrop,
    }
}

fn normalize_top_section_order(saved: &[String]) -> Vec<&'static str> {
    let mut order = Vec::with_capacity(DEFAULT_TOP_SECTION_ORDER.len());
    for entry in saved {
        let canonical = match entry.as_str() {
            TOP_SECTION_LIBRARY => Some(TOP_SECTION_LIBRARY),
            TOP_SECTION_RESUME => Some(TOP_SECTION_RESUME),
            TOP_SECTION_NEXT_UP => Some(TOP_SECTION_NEXT_UP),
            _ => None,
        };
        if let Some(key) = canonical
            && !order.contains(&key)
        {
            order.push(key);
        }
    }
    for key in DEFAULT_TOP_SECTION_ORDER {
        if !order.contains(&key) {
            order.push(key);
        }
    }
    order
}

mod imp {
    use std::{
        cell::{
            Cell,
            RefCell,
        },
        collections::HashMap,
    };

    use glib::subclass::InitializingObject;
    use gtk::{
        CompositeTemplate,
        glib::{
            self,
            WeakRef,
        },
        prelude::StaticTypeExt,
        subclass::prelude::*,
    };

    use crate::{
        client::structs::SimpleListItem,
        ui::widgets::{
            hortu_scrolled::HortuScrolled,
            reorder_box::ReorderBox,
        },
    };

    // Object holding the state
    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/home.ui")]
    pub struct HomePage {
        #[template_child]
        pub root: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub top_box: TemplateChild<ReorderBox>,
        #[template_child]
        pub libsbox: TemplateChild<ReorderBox>,
        #[template_child]
        pub hishortu: TemplateChild<HortuScrolled>,
        #[template_child]
        pub nextuphortu: TemplateChild<HortuScrolled>,
        #[template_child]
        pub libhortu: TemplateChild<HortuScrolled>,

        pub libs_hortu: RefCell<HashMap<String, WeakRef<HortuScrolled>>>,
        pub library_views: RefCell<Vec<SimpleListItem>>,
        pub pending_latest_views: RefCell<HashMap<String, (SimpleListItem, bool)>>,
        pub next_up_date_cutoff: RefCell<String>,
        pub last_merge_resume_and_next_up: Cell<Option<bool>>,
        pub sync_views_generation: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HomePage {
        const NAME: &'static str = "HomePage";
        type Type = super::HomePage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            ReorderBox::ensure_type();
            HortuScrolled::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HomePage {
        fn constructed(&self) {
            self.parent_constructed();

            self.top_box
                .set_drag_handle(&*self.libhortu, Some(&self.libhortu.drag_handle()));
            self.top_box
                .set_drag_handle(&*self.hishortu, Some(&self.hishortu.drag_handle()));
            self.top_box
                .set_drag_handle(&*self.nextuphortu, Some(&self.nextuphortu.drag_handle()));

            let obj = self.obj();
            obj.apply_top_sections_order();
            obj.setup_next_up_morebutton();
            obj.connect_viewport_lazy_loading();
            obj.init_load();
        }
    }

    impl WidgetImpl for HomePage {}

    impl WindowImpl for HomePage {}

    impl ApplicationWindowImpl for HomePage {}

    impl adw::subclass::navigation_page::NavigationPageImpl for HomePage {}
}

glib::wrapper! {
    pub struct HomePage(ObjectSubclass<imp::HomePage>)
        @extends gtk::ApplicationWindow, gtk::Window, gtk::Widget ,adw::NavigationPage,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl Default for HomePage {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl HomePage {
    pub fn new() -> Self {
        Object::builder().build()
    }

    pub fn init_load(&self) {
        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                obj.setup(true).await;
            }
        ));
    }

    pub fn update(&self, enable_cache: bool) {
        spawn_g_timeout(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                obj.setup(enable_cache).await;
            }
        ));
    }

    fn is_merged_resume_next_up(&self) -> bool {
        SETTINGS.merge_resume_and_next_up() && JELLYFIN_CLIENT.is_jellyfin()
    }

    fn apply_top_sections_order(&self) {
        let imp = self.imp();
        let merged = self.is_merged_resume_next_up();
        let saved = SETTINGS.home_top_sections_order();
        let order = normalize_top_section_order(&saved);

        let mut widgets: Vec<gtk::Widget> = Vec::with_capacity(3);
        let mut nextup_placed = false;

        for key in order {
            match key {
                TOP_SECTION_LIBRARY => widgets.push(imp.libhortu.get().upcast()),
                TOP_SECTION_RESUME => {
                    if merged {
                        if !nextup_placed {
                            widgets.push(imp.nextuphortu.get().upcast());
                            nextup_placed = true;
                        }
                    } else {
                        widgets.push(imp.hishortu.get().upcast());
                    }
                }
                TOP_SECTION_NEXT_UP
                    if !merged && !nextup_placed => {
                        widgets.push(imp.nextuphortu.get().upcast());
                        nextup_placed = true;
                    }
                _ => {}
            }
        }

        imp.top_box.set_order(&widgets, false);
    }

    #[template_callback]
    fn on_top_sections_reordered(&self, _old_index: u32, _new_index: u32) {
        let imp = self.imp();
        let merged = self.is_merged_resume_next_up();
        let is_jellyfin = JELLYFIN_CLIENT.is_jellyfin();
        let lib_widget: gtk::Widget = imp.libhortu.get().upcast();
        let his_widget: gtk::Widget = imp.hishortu.get().upcast();
        let nextup_widget: gtk::Widget = imp.nextuphortu.get().upcast();

        let mut order: Vec<&str> = Vec::with_capacity(3);
        for widget in imp.top_box.children_widgets() {
            let key = if widget == lib_widget {
                Some(TOP_SECTION_LIBRARY)
            } else if widget == his_widget {
                (!merged).then_some(TOP_SECTION_RESUME)
            } else if widget == nextup_widget {
                if merged {
                    Some(TOP_SECTION_RESUME)
                } else if is_jellyfin {
                    Some(TOP_SECTION_NEXT_UP)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(key) = key
                && !order.contains(&key)
            {
                order.push(key);
            }
        }

        for key in DEFAULT_TOP_SECTION_ORDER {
            if !order.contains(&key) {
                order.push(key);
            }
        }

        if let Err(e) = SETTINGS.set_home_top_sections_order(&order) {
            warn!("Failed to save local home top section order: {e}");
        }
    }

    #[template_callback]
    fn on_latest_reordered(&self, _old_index: u32, _new_index: u32) {
        let imp = self.imp();
        let libs_hortu = imp.libs_hortu.borrow();

        let new_ids: Vec<String> = imp
            .libsbox
            .children_widgets()
            .into_iter()
            .filter_map(|widget| {
                libs_hortu
                    .iter()
                    .find(|(_, weak)| {
                        weak.upgrade()
                            .is_some_and(|w| w.upcast::<gtk::Widget>() == widget)
                    })
                    .map(|(id, _)| id.clone())
            })
            .collect();
        drop(libs_hortu);

        if new_ids.is_empty() {
            return;
        }

        let prev_views = imp.library_views.borrow().clone();
        let prev_ids: Vec<&str> = prev_views.iter().map(|v| v.id.as_str()).collect();
        let new_id_refs: Vec<&str> = new_ids.iter().map(|s| s.as_str()).collect();
        if prev_ids == new_id_refs {
            return;
        }

        let mut remaining = prev_views;
        let mut reordered = Vec::with_capacity(remaining.len());
        for id in &new_ids {
            if let Some(pos) = remaining.iter().position(|v| &v.id == id) {
                reordered.push(remaining.remove(pos));
            }
        }
        reordered.append(&mut remaining);

        imp.library_views.replace(reordered.clone());
        imp.libhortu.set_items(reordered.clone());
        self.sync_ordered_views(reordered);
    }

    fn sync_ordered_views(&self, reordered_views: Vec<SimpleListItem>) {
        let imp = self.imp();
        let generation = imp.sync_views_generation.get().wrapping_add(1);
        imp.sync_views_generation.set(generation);

        let ordered_ids: Vec<String> = reordered_views.iter().map(|v| v.id.clone()).collect();

        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                let result =
                    spawn_tokio(
                        async move { JELLYFIN_CLIENT.update_ordered_views(&ordered_ids).await },
                    )
                    .await;

                if obj.imp().sync_views_generation.get() != generation {
                    return;
                }

                match result {
                    Ok(()) => {
                        let list = List {
                            total_record_count: reordered_views.len() as u32,
                            items: reordered_views,
                        };
                        if let Err(e) = write_cache_entry("library", list).await {
                            warn!("Failed to update library cache: {e}");
                        }
                    }
                    Err(e) => {
                        obj.toast(e.to_user_facing());
                    }
                }
            }
        ));
    }

    pub async fn setup(&self, enable_cache: bool) {
        fraction_reset!(self);
        let merge_resume_and_next_up = SETTINGS.merge_resume_and_next_up();
        let merge_resume_and_next_up_changed = self
            .imp()
            .last_merge_resume_and_next_up
            .replace(Some(merge_resume_and_next_up))
            .is_some_and(|previous| previous != merge_resume_and_next_up);
        self.apply_top_sections_order();
        futures_util::join!(
            self.setup_history(enable_cache, merge_resume_and_next_up_changed),
            self.setup_next_up(enable_cache, merge_resume_and_next_up_changed),
            self.setup_library(enable_cache)
        );
        fraction!(self);
    }

    pub async fn setup_history(&self, enable_cache: bool, force_cache_emit: bool) {
        let hortu = self.imp().hishortu.get();

        if self.is_merged_resume_next_up() {
            // if merged, next up will contain resume items, so hide history
            hortu.set_visible(false);
            return;
        }
        hortu.set_visible(true);

        let mut events = fetch_with_cache(
            "history",
            if enable_cache {
                CachePolicy::ReadCacheAndRefresh
            } else if force_cache_emit {
                CachePolicy::RefreshAndEmitLatest
            } else {
                CachePolicy::RefreshIfChanged
            },
            async { JELLYFIN_CLIENT.get_resume(12).await },
        )
        .await;

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data, .. } => {
                    hortu.set_items(data.items);
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    pub async fn setup_next_up(&self, enable_cache: bool, force_cache_emit: bool) {
        let hortu = self.imp().nextuphortu.get();

        if !JELLYFIN_CLIENT.is_jellyfin() {
            hortu.set_visible(false);
            return;
        }

        if SETTINGS.merge_resume_and_next_up() {
            // if merged, next up will contain resume items, so change title to continue watching
            hortu.set_title(gettext("Continue Watching"));
        } else {
            hortu.set_title(gettext("Next Up"));
        }

        hortu.set_visible(true);

        let next_up_date_cutoff = JELLYFIN_CLIENT.next_up_date_cutoff();
        self.imp()
            .next_up_date_cutoff
            .replace(next_up_date_cutoff.clone());

        let cache_policy = if enable_cache {
            CachePolicy::ReadCacheAndRefresh
        } else if force_cache_emit {
            CachePolicy::RefreshAndEmitLatest
        } else {
            CachePolicy::RefreshIfChanged
        };

        let mut events = if SETTINGS.merge_resume_and_next_up() {
            fetch_with_cache("next_up_merged", cache_policy, async move {
                JELLYFIN_CLIENT
                    .get_next_up_merged(12, &next_up_date_cutoff)
                    .await
            })
            .await
        } else {
            fetch_with_cache("next_up", cache_policy, async move {
                JELLYFIN_CLIENT.get_next_up(12, &next_up_date_cutoff).await
            })
            .await
        };

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data, .. } => {
                    hortu.set_items(data.items);
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    fn setup_next_up_morebutton(&self) {
        let hortu = self.imp().nextuphortu.get();
        hortu.set_moreview(true);
        hortu.connect_morebutton(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| {
                let Some(window) = obj.root().and_downcast::<Window>() else {
                    return;
                };
                let next_up_date_cutoff = obj.imp().next_up_date_cutoff.borrow().clone();

                let page = SingleGrid::new();

                page.set_list_type(ListType::NextUp);
                page.set_card_options(CardOptions {
                    shape: CardShape::Backdrop,
                    prefer_thumb: true,
                    ..Default::default()
                });

                let title = if SETTINGS.merge_resume_and_next_up() {
                    page.set_is_resume(true);
                    page.connect_sort_changed_tokio(move |_, _, _| {
                        let next_up_date_cutoff_initial = next_up_date_cutoff.clone();
                        async move {
                            JELLYFIN_CLIENT
                                .get_next_up_merged(100, &next_up_date_cutoff_initial)
                                .await
                        }
                    });
                    gettext("Continue Watching")
                } else {
                    page.connect_sort_changed_tokio(move |_, _, _| {
                        let next_up_date_cutoff_initial = next_up_date_cutoff.clone();
                        async move {
                            JELLYFIN_CLIENT
                                .get_next_up(100, &next_up_date_cutoff_initial)
                                .await
                        }
                    });
                    gettext("Next Up")
                };

                window.push_page(&page, "next_up", &title);
            }
        ));
    }

    pub async fn setup_library(&self, enable_cache: bool) {
        let hortu = self.imp().libhortu.get();

        let mut events = fetch_with_cache(
            "library",
            if enable_cache {
                CachePolicy::ReadCacheAndRefresh
            } else {
                CachePolicy::RefreshAndEmitLatest
            },
            async { JELLYFIN_CLIENT.get_library().await },
        )
        .await;

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data, source } => {
                    self.imp().library_views.replace(data.items.clone());
                    if enable_cache || matches!(source, CacheSource::Network) {
                        hortu.set_items(data.items.clone());
                    }
                    self.setup_libsview(data.items, enable_cache);
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }

    fn connect_viewport_lazy_loading(&self) {
        let vadj = self.imp().root.vadjustment();
        vadj.connect_value_changed(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| {
                obj.load_visible_latest_shelves();
            }
        ));
        vadj.connect_page_size_notify(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| {
                obj.load_visible_latest_shelves();
            }
        ));
    }

    fn load_visible_latest_shelves(&self) {
        let imp = self.imp();
        if imp.pending_latest_views.borrow().is_empty() {
            return;
        }

        let root = imp.root.get();
        let vadj = root.vadjustment();
        let scroll_y = vadj.value();
        let page_size = vadj.page_size();
        let preload_bottom = scroll_y + page_size + VIEWPORT_PRELOAD_MARGIN_PX;

        let ordered_ids: Vec<String> = imp
            .library_views
            .borrow()
            .iter()
            .map(|v| v.id.clone())
            .collect();

        let mut to_load: Vec<(SimpleListItem, bool)> = Vec::new();
        let mut pending = imp.pending_latest_views.borrow_mut();

        for (index, id) in ordered_ids.iter().enumerate() {
            if !pending.contains_key(id) {
                continue;
            }

            let near_viewport = if page_size <= 1.0 {
                index < INITIAL_EAGER_LATEST_SHELVES
            } else if index < INITIAL_EAGER_LATEST_SHELVES {
                true
            } else {
                imp.libs_hortu
                    .borrow()
                    .get(id)
                    .and_then(|w| w.upgrade())
                    .and_then(|hortu| {
                        hortu
                            .compute_point(&root, &gtk::graphene::Point::zero())
                            .map(|pt| f64::from(pt.y()) <= page_size + VIEWPORT_PRELOAD_MARGIN_PX)
                    })
                    .unwrap_or(false)
                    || (vadj.upper() <= preload_bottom)
            };

            if near_viewport && let Some(entry) = pending.remove(id) {
                to_load.push(entry);
                // Avoid triggering too many shelves at once when collapsed shelves stack at the same Y.
                if page_size > 1.0 && index >= INITIAL_EAGER_LATEST_SHELVES && to_load.len() >= 2 {
                    break;
                }
            }
        }
        drop(pending);

        for (view, enable_cache) in to_load {
            spawn(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                async move {
                    obj.setup_libview(view, enable_cache).await;
                }
            ));
        }
    }

    pub fn setup_libsview(&self, items: Vec<SimpleListItem>, enable_cache: bool) {
        let imp = self.imp();
        let current_ids = items
            .iter()
            .map(|view| view.id.as_str())
            .collect::<HashSet<_>>();
        let removed_ids = imp
            .libs_hortu
            .borrow()
            .keys()
            .filter(|id| !current_ids.contains(id.as_str()))
            .cloned()
            .collect::<Vec<_>>();

        for id in removed_ids {
            imp.pending_latest_views.borrow_mut().remove(&id);
            if let Some(hortu) = imp.libs_hortu.borrow_mut().remove(&id)
                && let Some(hortu) = hortu.upgrade()
            {
                imp.libsbox.remove(&hortu);
            }
        }

        let mut ordered_widgets: Vec<gtk::Widget> = Vec::with_capacity(items.len());
        let mut pending = imp.pending_latest_views.borrow_mut();
        for view in items {
            let existing = imp
                .libs_hortu
                .borrow()
                .get(&view.id)
                .and_then(|w| w.upgrade());
            let hortu = existing.unwrap_or_else(|| self.setup_hortu(view.clone()));
            ordered_widgets.push(hortu.upcast());
            pending.insert(view.id.clone(), (view, enable_cache));
        }
        drop(pending);
        imp.libsbox.set_order(&ordered_widgets, false);

        self.load_visible_latest_shelves();
    }

    fn setup_hortu(&self, ac_view: SimpleListItem) -> HortuScrolled {
        let hortu = HortuScrolled::new();

        hortu.set_moreview(true);
        hortu.set_reorderable(true);

        hortu.set_card_options(CardOptions {
            shape: latest_card_shape(&ac_view.item_type, ac_view.collection_type.as_deref()),
            prefer_parent_poster: true,
            ..Default::default()
        });

        hortu.set_title(format!("{} {}", gettext("Latest"), ac_view.name));

        let ac_view_id = ac_view.id.to_owned();

        hortu.connect_morebutton(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| {
                let list_item = TuItem::default();
                list_item.set_id(ac_view.id.to_owned());
                list_item.set_name(ac_view.name.to_owned());
                list_item.set_item_type(ac_view.item_type.to_owned());
                list_item.set_collection_type(ac_view.collection_type.to_owned());
                list_item.activate(&obj);
            }
        ));

        let imp = self.imp();
        imp.libsbox.append(&hortu);
        imp.libsbox
            .set_drag_handle(&hortu, Some(&hortu.drag_handle()));

        imp.libs_hortu
            .borrow_mut()
            .insert(ac_view_id, hortu.downgrade());

        hortu
    }

    async fn setup_libview(&self, view: SimpleListItem, enable_cache: bool) {
        let hortu = self
            .imp()
            .libs_hortu
            .borrow()
            .get(&view.id)
            .and_then(|w| w.upgrade());

        let view_id = view.id.clone();
        let collection_type = view.collection_type.clone();

        let hortu = hortu.unwrap_or_else(|| self.setup_hortu(view));

        let mut events = fetch_with_cache(
            &format!("library_{}", view_id),
            if enable_cache {
                CachePolicy::ReadCacheAndRefresh
            } else {
                CachePolicy::RefreshIfChanged
            },
            async move {
                if collection_type.as_deref() == Some(LIVE_TV) {
                    JELLYFIN_CLIENT.get_channels().await.map(|x| x.items)
                } else {
                    JELLYFIN_CLIENT.get_latest(&view_id).await
                }
            },
        )
        .await;

        while let Some(event) = events.recv().await {
            match event {
                CacheEvent::Data { data, .. } => {
                    hortu.set_items(data);
                    // Once this shelf expands (or stays empty), check if the next pending shelf is now in view.
                    glib::idle_add_local_once(glib::clone!(
                        #[weak(rename_to = obj)]
                        self,
                        move || {
                            obj.load_visible_latest_shelves();
                        }
                    ));
                }
                CacheEvent::Error(e) => {
                    self.toast(e.to_user_facing());
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_top_section_order_dedups_and_fills_defaults() {
        assert_eq!(
            normalize_top_section_order(&["resume".into(), "library".into()]),
            vec![TOP_SECTION_RESUME, TOP_SECTION_LIBRARY, TOP_SECTION_NEXT_UP]
        );
        assert_eq!(
            normalize_top_section_order(&["unknown".into(), "nextup".into(), "nextup".into()]),
            vec![TOP_SECTION_NEXT_UP, TOP_SECTION_LIBRARY, TOP_SECTION_RESUME]
        );
        assert_eq!(
            normalize_top_section_order(&[]),
            DEFAULT_TOP_SECTION_ORDER.to_vec()
        );
    }
}
