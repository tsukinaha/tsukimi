use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::glib;

const DEFAULT_CORNER_RADIUS: f32 = 12.0;

mod imp {
    use std::cell::Cell;

    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::HeroTarget)]
    pub struct HeroTarget {
        #[property(get, set, construct, default = DEFAULT_CORNER_RADIUS)]
        pub corner_radius: Cell<f32>,
        /// While a hero is in flight, `HeroStage` renders the flying artwork on top.
        pub hero_hidden: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HeroTarget {
        const NAME: &'static str = "HeroTarget";
        type Type = super::HeroTarget;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("hero-target");
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for HeroTarget {}

    impl WidgetImpl for HeroTarget {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if !self.hero_hidden.get() {
                self.parent_snapshot(snapshot);
                return;
            }

            // Keep the child's render node alive invisibly while in flight.
            snapshot.push_opacity(0.0);
            self.parent_snapshot(snapshot);
            snapshot.pop();
        }
    }

    impl BinImpl for HeroTarget {}
}

glib::wrapper! {
    /// Landing target on a pushed page (e.g., `ItemPage` poster) that a shared-element
    /// hero flies into and launches back from on pop.
    pub struct HeroTarget(ObjectSubclass<imp::HeroTarget>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HeroTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl HeroTarget {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub(crate) fn set_hero_hidden(&self, hidden: bool) {
        if self.imp().hero_hidden.replace(hidden) != hidden {
            self.queue_draw();
        }
    }
}
