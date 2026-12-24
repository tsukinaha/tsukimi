use std::{
    cell::{
        Cell,
        RefCell,
    },
    sync::OnceLock,
};

use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::{
    CompositeTemplate,
    glib::{
        self,
        subclass::Signal,
    },
    graphene,
    template_callbacks,
};

use super::filter_panel::{
    FilterPanelDialog,
    FiltersList,
};

#[derive(Clone, Debug)]
pub struct SearchTypes {
    pub movie: bool,
    pub series: bool,
    pub boxset: bool,
    pub person: bool,
    pub music: bool,
    pub audio: bool,
    pub video: bool,
    pub episode: bool,
}

impl Default for SearchTypes {
    fn default() -> Self {
        Self {
            movie: true,
            series: true,
            boxset: true,
            person: true,
            music: true,
            audio: false,
            video: false,
            episode: false,
        }
    }
}

impl SearchTypes {
    pub fn to_api_types(&self) -> Vec<&'static str> {
        let mut types = Vec::new();
        if self.movie {
            types.push("Movie");
        }
        if self.series {
            types.push("Series");
        }
        if self.boxset {
            types.push("BoxSet");
        }
        if self.person {
            types.push("Person");
        }
        if self.music {
            types.push("MusicAlbum");
        }
        if self.audio {
            types.push("Audio");
        }
        if self.video {
            types.push("Video");
        }
        if self.episode {
            types.push("Episode");
        }
        types
    }
}

#[derive(Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub types: SearchTypes,
    pub filters: FiltersList,
}

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    pub(super) struct RootClickGuard {
        pub(super) root_widget: glib::WeakRef<gtk::Widget>,
        pub(super) gesture: gtk::GestureClick,
    }

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/search_bar.ui")]
    pub struct HeaderSearchBar {
        #[template_child]
        pub container: TemplateChild<gtk::Box>,
        #[template_child]
        pub searchentry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub controls_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub filter: TemplateChild<gtk::Button>,
        #[template_child]
        pub type_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub movie: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub series: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub boxset: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub person: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub music: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub audio: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub video: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub episode: TemplateChild<adw::SwitchRow>,

        pub filter_panel: RefCell<Option<FilterPanelDialog>>,
        pub initial_filters: RefCell<Option<FiltersList>>,
        pub(super) root_click_guard: RefCell<Option<RootClickGuard>>,
        pub has_focus: Cell<bool>,
        pub filter_dialog_open: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HeaderSearchBar {
        const NAME: &'static str = "HeaderSearchBar";
        type Type = super::HeaderSearchBar;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HeaderSearchBar {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.type_button.connect_active_notify(glib::clone!(
                #[weak]
                obj,
                move |btn| {
                    if !btn.is_active() && !obj.is_entry_focused() {
                        obj.clear_focus();
                    } else {
                        obj.update_controls_visibility();
                    }
                }
            ));

            obj.connect_root_notify(|obj| {
                obj.attach_root_click_dismiss();
            });
        }

        fn dispose(&self) {
            self.obj().detach_root_click_dismiss();
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("search-activated").build()])
        }
    }

    impl WidgetImpl for HeaderSearchBar {}
    impl BinImpl for HeaderSearchBar {}
}

glib::wrapper! {
    pub struct HeaderSearchBar(ObjectSubclass<imp::HeaderSearchBar>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HeaderSearchBar {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl HeaderSearchBar {
    pub fn new() -> Self {
        glib::Object::new()
    }

    fn is_entry_focused(&self) -> bool {
        let entry = &self.imp().searchentry;
        entry.is_focus() || entry.focus_child().is_some()
    }

    fn detach_root_click_dismiss(&self) {
        if let Some(guard) = self.imp().root_click_guard.borrow_mut().take()
            && let Some(root_widget) = guard.root_widget.upgrade()
        {
            root_widget.remove_controller(&guard.gesture);
        }
    }

    fn attach_root_click_dismiss(&self) {
        self.detach_root_click_dismiss();

        let Some(root) = self.root() else {
            return;
        };
        let root_widget: gtk::Widget = root.upcast();

        let gesture = gtk::GestureClick::new();
        gesture.set_button(0);
        gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
        gesture.connect_pressed(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |gesture, _, x, y| {
                let imp = obj.imp();
                if !obj.is_mapped()
                    || (!imp.has_focus.get() && !imp.controls_revealer.reveals_child())
                {
                    return;
                }
                if imp.filter_dialog_open.get() || imp.type_button.is_active() {
                    return;
                }
                let Some(root_w) = gesture.widget() else {
                    return;
                };
                let inside = root_w
                    .compute_point(&*imp.container, &graphene::Point::new(x as f32, y as f32))
                    .is_some_and(|p| imp.container.contains(p.x() as f64, p.y() as f64));
                if !inside {
                    obj.clear_focus();
                }
            }
        ));

        root_widget.add_controller(gesture.clone());
        *self.imp().root_click_guard.borrow_mut() = Some(imp::RootClickGuard {
            root_widget: root_widget.downgrade(),
            gesture,
        });
    }

    pub fn focus_entry(&self) {
        self.imp().searchentry.grab_focus();
    }

    pub fn clear_focus(&self) {
        let imp = self.imp();
        imp.has_focus.set(false);
        if imp.type_button.is_active() {
            imp.type_button.popdown();
        }
        if let Some(root) = self.root() {
            root.set_focus(gtk::Widget::NONE);
        }
        self.update_controls_visibility();
    }

    pub fn reset(&self) {
        let imp = self.imp();
        imp.searchentry.set_text("");
        imp.filter_panel.replace(None);
        imp.initial_filters.replace(None);
        imp.filter_dialog_open.set(false);
        imp.filter.remove_css_class("accent");
        self.clear_focus();
    }

    pub fn apply_query(&self, query: &SearchQuery) {
        let imp = self.imp();
        imp.searchentry.set_text(&query.text);
        imp.movie.set_active(query.types.movie);
        imp.series.set_active(query.types.series);
        imp.boxset.set_active(query.types.boxset);
        imp.person.set_active(query.types.person);
        imp.music.set_active(query.types.music);
        imp.audio.set_active(query.types.audio);
        imp.video.set_active(query.types.video);
        imp.episode.set_active(query.types.episode);
        imp.initial_filters.replace(Some(query.filters.clone()));
        self.update_filter_accent(&query.filters);
    }

    pub fn search_query(&self) -> SearchQuery {
        let imp = self.imp();
        let filters = imp
            .filter_panel
            .borrow()
            .as_ref()
            .map(FilterPanelDialog::filters_list)
            .or_else(|| imp.initial_filters.borrow().clone())
            .unwrap_or_default();

        self.update_filter_accent(&filters);

        SearchQuery {
            text: imp.searchentry.text().trim().to_string(),
            types: SearchTypes {
                movie: imp.movie.is_active(),
                series: imp.series.is_active(),
                boxset: imp.boxset.is_active(),
                person: imp.person.is_active(),
                music: imp.music.is_active(),
                audio: imp.audio.is_active(),
                video: imp.video.is_active(),
                episode: imp.episode.is_active(),
            },
            filters,
        }
    }

    fn update_filter_accent(&self, filters: &FiltersList) {
        if filters.is_empty() {
            self.imp().filter.remove_css_class("accent");
        } else {
            self.imp().filter.add_css_class("accent");
        }
    }

    fn update_controls_visibility(&self) {
        let imp = self.imp();
        let reveal =
            imp.has_focus.get() || imp.type_button.is_active() || imp.filter_dialog_open.get();
        imp.controls_revealer.set_reveal_child(reveal);
    }

    #[template_callback]
    fn on_focus_enter(&self) {
        self.imp().has_focus.set(true);
        self.update_controls_visibility();
    }

    #[template_callback]
    fn on_focus_leave(&self) {
        self.imp().has_focus.set(false);
        self.update_controls_visibility();
    }

    #[template_callback]
    fn on_search_activate(&self) {
        let text = self.imp().searchentry.text();
        if text.trim().len() < 2 {
            return;
        }
        self.emit_by_name::<()>("search-activated", &[]);
    }

    #[template_callback]
    fn on_stop_search(&self) {
        self.clear_focus();
    }

    #[template_callback]
    fn on_filter_clicked(&self, _btn: &gtk::Button) {
        let imp = self.imp();
        let dialog = {
            let mut slot = imp.filter_panel.borrow_mut();
            slot.get_or_insert_with(|| {
                let dialog = FilterPanelDialog::new();
                dialog.connect_applied(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    #[weak]
                    dialog,
                    move |_| {
                        obj.imp().initial_filters.replace(None);
                        let filters = dialog.filters_list();
                        obj.update_filter_accent(&filters);
                        dialog.close();
                        if obj.imp().searchentry.text().trim().len() >= 2 {
                            obj.emit_by_name::<()>("search-activated", &[]);
                        } else {
                            obj.focus_entry();
                        }
                    }
                ));
                dialog.connect_closed(glib::clone!(
                    #[weak(rename_to = obj)]
                    self,
                    move |_| {
                        obj.imp().filter_dialog_open.set(false);
                        if !obj.is_entry_focused() {
                            obj.clear_focus();
                        } else {
                            obj.update_controls_visibility();
                        }
                    }
                ));
                dialog
            })
            .clone()
        };

        imp.filter_dialog_open.set(true);
        self.update_controls_visibility();
        dialog.present(Some(self));
    }
}
