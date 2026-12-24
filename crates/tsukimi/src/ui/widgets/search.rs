use std::{
    cell::Cell,
    sync::atomic::Ordering,
};

use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::{
    CompositeTemplate,
    glib,
    template_callbacks,
};

use super::{
    search_bar::{
        HeaderSearchBar,
        SearchQuery,
    },
    tuview_scrolled::TuViewScrolled,
    utils::GlobalToast,
};
use crate::{
    client::{
        error::UserFacingError,
        jellyfin_client::JELLYFIN_CLIENT,
        structs::List,
    },
    utils::{
        spawn,
        spawn_tokio,
    },
};

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/search.ui")]
    pub struct SearchPage {
        #[template_child]
        pub search_bar: TemplateChild<HeaderSearchBar>,
        #[template_child]
        pub searchscrolled: TemplateChild<TuViewScrolled>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,

        pub search_generation: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SearchPage {
        const NAME: &'static str = "SearchPage";
        type Type = super::SearchPage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            HeaderSearchBar::ensure_type();
            TuViewScrolled::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SearchPage {
        fn constructed(&self) {
            let obj = self.obj();
            self.parent_constructed();
            self.searchscrolled.connect_end_edge_reached(glib::clone!(
                #[weak]
                obj,
                move |scrolled, lock| {
                    spawn(glib::clone!(
                        #[weak]
                        obj,
                        #[weak]
                        scrolled,
                        async move {
                            let generation = obj.imp().search_generation.get();
                            scrolled.reveal_spinner(true);

                            let search_results = obj.get_search_results::<true>().await;

                            if obj.imp().search_generation.get() == generation {
                                scrolled.set_store::<false>(search_results.items);
                            }

                            scrolled.reveal_spinner(false);
                            lock.store(false, Ordering::SeqCst);
                        },
                    ));
                }
            ));
        }
    }

    impl WidgetImpl for SearchPage {}
    impl NavigationPageImpl for SearchPage {}
}

glib::wrapper! {
    pub struct SearchPage(ObjectSubclass<imp::SearchPage>)
        @extends gtk::Widget, adw::NavigationPage,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SearchPage {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl SearchPage {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn new_with_query(query: SearchQuery) -> Self {
        let page = Self::new();
        page.imp().search_bar.apply_query(&query);
        page.run_search();
        page
    }

    pub fn focus_search(&self) {
        self.imp().search_bar.focus_entry();
    }

    pub fn run_search(&self) {
        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                obj.on_search_activate().await;
            }
        ));
    }

    #[template_callback]
    async fn on_search_activate(&self) {
        let imp = self.imp();
        let generation = imp.search_generation.get().wrapping_add(1);
        imp.search_generation.set(generation);

        let search_results = self.get_search_results::<false>().await;
        if imp.search_generation.get() != generation {
            return;
        }

        if search_results.items.is_empty() {
            imp.stack.set_visible_child_name("fallback");
            return;
        }

        imp.searchscrolled.set_store::<true>(search_results.items);
        imp.stack.set_visible_child_name("result");
    }

    pub async fn get_search_results<const LOAD_MORE: bool>(&self) -> List {
        let imp = self.imp();
        let query = imp.search_bar.search_query();

        if query.text.len() < 2 {
            return List::default();
        }

        let search_filter = query.types.to_api_types();
        if search_filter.is_empty() {
            return List::default();
        }

        let n_items = if LOAD_MORE {
            imp.searchscrolled.n_items()
        } else {
            imp.stack.set_visible_child_name("loading");
            0
        };

        let search_content = query.text;
        let filters_list = query.filters;

        match spawn_tokio(async move {
            JELLYFIN_CLIENT
                .search(
                    &search_content,
                    &search_filter,
                    &n_items.to_string(),
                    &filters_list,
                )
                .await
        })
        .await
        {
            Ok(list) => list,
            Err(e) => {
                self.toast(e.to_user_facing());
                List::default()
            }
        }
    }
}
