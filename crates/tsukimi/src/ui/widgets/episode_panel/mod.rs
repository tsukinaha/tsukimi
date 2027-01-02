pub mod feathered_thumb;
pub mod range_slider;
pub mod season_item;
pub mod wedge_card;
pub mod wedge_view;

use std::{
    cell::{
        Cell,
        OnceCell,
        RefCell,
    },
    sync::{
        OnceLock,
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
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
    template_callbacks,
};

pub use feathered_thumb::FeatheredThumb;
pub use range_slider::EpisodeRangeSlider;
pub use season_item::SeasonPopoverItem;
pub use wedge_card::EpisodeWedgeCard;
pub use wedge_view::EpisodeWedgeView;

use crate::client::structs::SimpleListItem;

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/episode_panel.ui")]
    pub struct EpisodePanel {
        #[template_child]
        pub(super) range_slider: TemplateChild<EpisodeRangeSlider>,
        #[template_child]
        pub(super) season_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub(super) season_popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub(super) season_list_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) wedge_view: TemplateChild<EpisodeWedgeView>,
        #[template_child]
        pub(super) empty_reset_btn: TemplateChild<gtk::Button>,

        pub(super) season_names: RefCell<Vec<String>>,
        pub(super) season_items: RefCell<Vec<SeasonPopoverItem>>,
        pub(super) selected_season: Cell<usize>,
        pub(super) all_episodes: RefCell<Vec<SimpleListItem>>,
        pub(super) selected_episode_id: RefCell<Option<String>>,
        pub(super) tint_class: OnceCell<String>,
        pub(super) tint_provider: OnceCell<gtk::CssProvider>,
        pub(super) tint_provider_added: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EpisodePanel {
        const NAME: &'static str = "EpisodePanel";
        type Type = super::EpisodePanel;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            EpisodeRangeSlider::ensure_type();
            EpisodeWedgeView::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for EpisodePanel {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            static NEXT_TINT_ID: AtomicU64 = AtomicU64::new(1);
            let tint_class = format!(
                "episode-panel-tint-{}",
                NEXT_TINT_ID.fetch_add(1, Ordering::Relaxed)
            );
            obj.add_css_class(&tint_class);
            let _ = self.tint_class.set(tint_class);

            self.range_slider.connect_range_changed(glib::clone!(
                #[weak]
                obj,
                move |_, _, _| {
                    obj.apply_filters(false);
                }
            ));

            self.wedge_view.connect_episode_activated(glib::clone!(
                #[weak]
                obj,
                move |_, id| {
                    *obj.imp().selected_episode_id.borrow_mut() = Some(id.to_string());
                    obj.emit_by_name::<()>("episode-activated", &[&id]);
                }
            ));

            self.wedge_view.connect_episode_play_requested(glib::clone!(
                #[weak]
                obj,
                move |_, id| {
                    *obj.imp().selected_episode_id.borrow_mut() = Some(id.to_string());
                    obj.emit_by_name::<()>("episode-play-requested", &[&id]);
                }
            ));
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("season-changed")
                        .param_types([u32::static_type()])
                        .build(),
                    Signal::builder("season-view-more")
                        .param_types([u32::static_type()])
                        .build(),
                    Signal::builder("episode-activated")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("episode-play-requested")
                        .param_types([String::static_type()])
                        .build(),
                ]
            })
        }

        fn dispose(&self) {
            if self.tint_provider_added.replace(false)
                && let Some(provider) = self.tint_provider.get()
                && let Some(display) = gtk::gdk::Display::default()
            {
                gtk::style_context_remove_provider_for_display(&display, provider);
            }
        }
    }

    impl WidgetImpl for EpisodePanel {}
    impl BinImpl for EpisodePanel {}
}

glib::wrapper! {
    pub struct EpisodePanel(ObjectSubclass<imp::EpisodePanel>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for EpisodePanel {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl EpisodePanel {
    pub fn new() -> Self {
        glib::Object::new()
    }

    #[template_callback]
    fn on_panel_scroll(&self) -> glib::Propagation {
        glib::Propagation::Stop
    }

    #[template_callback]
    fn on_search_changed(&self) {
        self.apply_filters(false);
    }

    #[template_callback]
    fn on_reset_filters_clicked(&self) {
        self.reset_filters();
    }

    pub fn set_season_selector_visible(&self, visible: bool) {
        self.imp().season_button.set_visible(visible);
    }

    pub fn set_backdrop_tint(&self, r: u8, g: u8, b: u8) {
        let imp = self.imp();
        let Some(tint_class) = imp.tint_class.get() else {
            return;
        };
        let provider = imp.tint_provider.get_or_init(gtk::CssProvider::new);
        provider.load_from_string(&format!(
            ".{tint_class} {{ --episode-tint-color: rgb({r}, {g}, {b}); }}"
        ));
        if !imp.tint_provider_added.get()
            && let Some(display) = gtk::gdk::Display::default()
        {
            gtk::style_context_add_provider_for_display(
                &display,
                provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
            imp.tint_provider_added.set(true);
        }
    }

    pub fn set_seasons(&self, seasons: &[SimpleListItem], selected_index: Option<u32>) {
        let imp = self.imp();
        let selected = selected_index.map(|i| i as usize).unwrap_or(0);
        imp.selected_season.set(selected);
        imp.season_names
            .replace(seasons.iter().map(|s| s.name.clone()).collect());

        while let Some(child) = imp.season_list_box.last_child() {
            imp.season_list_box.remove(&child);
        }

        let mut items = Vec::with_capacity(seasons.len());
        for (idx, season) in seasons.iter().enumerate() {
            let item = SeasonPopoverItem::for_season(idx as u32, season, idx == selected);
            item.connect_activated(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |_, chosen| {
                    obj.imp().season_popover.popdown();
                    let changed = obj.imp().selected_season.get() != chosen as usize;
                    obj.update_selected_season_ui(chosen as usize);
                    if changed {
                        obj.emit_by_name::<()>("season-changed", &[&chosen]);
                    }
                }
            ));
            item.connect_view_more(glib::clone!(
                #[weak(rename_to = obj)]
                self,
                move |_, chosen| {
                    obj.imp().season_popover.popdown();
                    obj.emit_by_name::<()>("season-view-more", &[&chosen]);
                }
            ));
            imp.season_list_box.append(&item);
            items.push(item);
        }
        imp.season_items.replace(items);
        self.update_selected_season_ui(selected);
    }

    pub fn selected_season_index(&self) -> usize {
        self.imp().selected_season.get()
    }

    pub fn select_season_silently(&self, index: u32) {
        self.update_selected_season_ui(index as usize);
    }

    fn update_selected_season_ui(&self, index: usize) {
        let imp = self.imp();
        imp.selected_season.set(index);
        let label = imp
            .season_names
            .borrow()
            .get(index)
            .cloned()
            .unwrap_or_default();
        imp.season_button.set_label(&label);
        for (idx, item) in imp.season_items.borrow().iter().enumerate() {
            item.set_selected(idx == index);
        }
    }

    pub fn set_loading(&self) {
        self.imp().stack.set_visible_child_name("loading");
    }

    pub fn set_fallback(&self) {
        let imp = self.imp();
        imp.all_episodes.borrow_mut().clear();
        imp.empty_reset_btn.set_visible(false);
        imp.stack.set_visible_child_name("fallback");
    }

    pub fn set_episodes(
        &self, episodes: Vec<SimpleListItem>, selected_id: Option<&str>, season_changed: bool,
    ) {
        let imp = self.imp();
        *imp.selected_episode_id.borrow_mut() = selected_id.map(ToOwned::to_owned);

        let (min_ep, max_ep) = Self::episode_bounds(&episodes);
        imp.wedge_view.set_episode_bounds(min_ep, max_ep);
        imp.all_episodes.replace(episodes);

        if season_changed {
            if !imp.search_entry.text().is_empty() {
                imp.search_entry.set_text("");
            }
            imp.range_slider.set_bounds(min_ep, max_ep);
        } else {
            let (cur_min, cur_max) = imp.range_slider.bounds();
            if cur_min != min_ep || cur_max != max_ep {
                imp.range_slider.set_bounds(min_ep, max_ep);
            }
        }

        self.apply_filters(season_changed);

        if let Some(id) = selected_id {
            let target = id.to_string();
            let animate = !season_changed;
            imp.wedge_view.add_tick_callback(move |view, _| {
                view.scroll_to_episode(&target, animate);
                glib::ControlFlow::Break
            });
        }
    }

    pub fn set_selected_episode_id(&self, id: Option<&str>) {
        let imp = self.imp();
        *imp.selected_episode_id.borrow_mut() = id.map(ToOwned::to_owned);
        imp.wedge_view.set_selected_id(id, true);
    }

    fn reset_filters(&self) {
        let imp = self.imp();
        imp.search_entry.set_text("");
        imp.range_slider.reset_range();
        self.apply_filters(false);
    }

    fn episode_bounds(episodes: &[SimpleListItem]) -> (u32, u32) {
        if episodes.is_empty() {
            return (1, 1);
        }
        let mut min_ep = u32::MAX;
        let mut max_ep = 0u32;
        for (idx, ep) in episodes.iter().enumerate() {
            let n = ep.index_number.unwrap_or((idx + 1) as u32).max(1);
            min_ep = min_ep.min(n);
            max_ep = max_ep.max(n);
        }
        (min_ep.min(max_ep).max(1), max_ep.max(1))
    }

    fn apply_filters(&self, season_wave: bool) {
        let imp = self.imp();
        let all = imp.all_episodes.borrow();

        let (range_start, range_end) = imp.range_slider.range();
        let range_filtered = imp.range_slider.is_filtered();

        let query = imp.search_entry.text().trim().to_lowercase();

        let filtered: Vec<SimpleListItem> = all
            .iter()
            .enumerate()
            .filter(|(idx, ep)| {
                let num = ep.index_number.unwrap_or((idx + 1) as u32).max(1);
                if num < range_start || num > range_end {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                let ep_code = match (ep.parent_index_number, ep.index_number) {
                    (Some(s), Some(e)) => format!("s{s}e{e} e{e} {e}"),
                    (None, Some(e)) => format!("e{e} {e}"),
                    _ => String::new(),
                };
                ep.name.to_lowercase().contains(&query)
                    || ep_code.contains(&query)
                    || ep
                        .overview
                        .as_deref()
                        .is_some_and(|o| o.to_lowercase().contains(&query))
            })
            .map(|(_, ep)| ep.clone())
            .collect();

        let has_filters = range_filtered || !query.is_empty();
        imp.empty_reset_btn
            .set_visible(has_filters && filtered.is_empty());

        let is_empty = filtered.is_empty();
        let selected = imp.selected_episode_id.borrow().clone();
        imp.wedge_view.set_selected_id(selected.as_deref(), false);
        imp.wedge_view.set_episodes(filtered, season_wave);
        imp.stack
            .set_visible_child_name(if is_empty { "fallback" } else { "view" });
    }

    pub fn connect_season_changed<F: Fn(&Self, u32) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "season-changed",
            false,
            glib::closure_local!(move |panel: &Self, idx: u32| {
                f(panel, idx);
            }),
        )
    }

    pub fn connect_season_view_more<F: Fn(&Self, u32) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "season-view-more",
            false,
            glib::closure_local!(move |panel: &Self, idx: u32| {
                f(panel, idx);
            }),
        )
    }

    pub fn connect_episode_activated<F: Fn(&Self, &str) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "episode-activated",
            false,
            glib::closure_local!(move |panel: &Self, id: &str| {
                f(panel, id);
            }),
        )
    }

    pub fn connect_episode_play_requested<F: Fn(&Self, &str) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "episode-play-requested",
            false,
            glib::closure_local!(move |panel: &Self, id: &str| {
                f(panel, id);
            }),
        )
    }
}
