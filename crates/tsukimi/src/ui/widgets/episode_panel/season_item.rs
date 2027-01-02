use std::{
    cell::Cell,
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
                CardShape,
                placeholder_icon_name,
                select_picture_source,
            },
        },
    },
};

mod imp {
    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/season_popover_item.ui")]
    pub struct SeasonPopoverItem {
        #[template_child]
        pub(super) root: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) cover_bin: TemplateChild<adw::Bin>,
        #[template_child]
        pub(super) title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) year_label: TemplateChild<gtk::Label>,

        pub(super) index: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SeasonPopoverItem {
        const NAME: &'static str = "SeasonPopoverItem";
        type Type = super::SeasonPopoverItem;
        type ParentType = adw::Bin;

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

    impl ObjectImpl for SeasonPopoverItem {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_cursor_from_name(Some("pointer"));
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("activated")
                        .param_types([u32::static_type()])
                        .build(),
                    Signal::builder("view-more")
                        .param_types([u32::static_type()])
                        .build(),
                ]
            })
        }
    }

    impl WidgetImpl for SeasonPopoverItem {}
    impl BinImpl for SeasonPopoverItem {}
}

glib::wrapper! {
    pub struct SeasonPopoverItem(ObjectSubclass<imp::SeasonPopoverItem>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SeasonPopoverItem {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl SeasonPopoverItem {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn for_season(index: u32, season: &SimpleListItem, selected: bool) -> Self {
        let obj = Self::new();
        obj.bind_season(index, season, selected);
        obj
    }

    pub fn bind_season(&self, index: u32, season: &SimpleListItem, selected: bool) {
        let imp = self.imp();
        imp.index.set(index);
        imp.title_label.set_text(&season.name);
        self.set_tooltip_text(Some(&season.name));

        if let Some(year) = season.production_year {
            imp.year_label.set_text(&year.to_string());
            imp.year_label.set_visible(true);
        } else {
            imp.year_label.set_visible(false);
        }

        let tu_item = TuItem::from_simple(season.clone());
        let opts = CardOptions {
            shape: CardShape::Portrait,
            ..Default::default()
        };
        let fallback_icon = placeholder_icon_name(&tu_item);
        if let Some(source) = select_picture_source(&tu_item, opts) {
            if let Some(loader) = imp.cover_bin.child().and_downcast::<PictureLoader>() {
                loader.set_fallback_icon_name(fallback_icon);
                loader.reload_source(source);
            } else {
                let loader = PictureLoader::new_for_source(source);
                loader.set_fallback_icon_name(fallback_icon);
                imp.cover_bin.set_child(Some(&loader));
            }
        } else if let Some(loader) = imp.cover_bin.child().and_downcast::<PictureLoader>() {
            loader.show_placeholder(fallback_icon);
        } else {
            let loader = PictureLoader::new_placeholder(fallback_icon);
            imp.cover_bin.set_child(Some(&loader));
        }

        self.set_selected(selected);
    }

    pub fn set_selected(&self, selected: bool) {
        let imp = self.imp();
        if selected {
            imp.root.add_css_class("is-selected");
        } else {
            imp.root.remove_css_class("is-selected");
        }
    }

    #[template_callback]
    fn on_item_clicked(&self, _n_press: i32, x: f64, y: f64, gesture: &gtk::GestureClick) {
        if !self.contains(x, y) {
            return;
        }
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let idx = self.imp().index.get();
        self.emit_by_name::<()>("activated", &[&idx]);
    }

    #[template_callback]
    fn on_more_clicked(&self) {
        let idx = self.imp().index.get();
        self.emit_by_name::<()>("view-more", &[&idx]);
    }

    pub fn connect_activated<F: Fn(&Self, u32) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "activated",
            false,
            glib::closure_local!(move |item: &Self, idx: u32| {
                f(item, idx);
            }),
        )
    }

    pub fn connect_view_more<F: Fn(&Self, u32) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "view-more",
            false,
            glib::closure_local!(move |item: &Self, idx: u32| {
                f(item, idx);
            }),
        )
    }
}
