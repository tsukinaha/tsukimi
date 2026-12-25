use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::{
    CompositeTemplate,
    glib,
};

mod imp {
    use std::{
        cell::Cell,
        marker::PhantomData,
    };

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/spinner_revealer.ui")]
    #[properties(wrapper_type = super::SpinnerRevealer)]
    pub struct SpinnerRevealer {
        #[template_child]
        pub revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub spinner_bin: TemplateChild<adw::Bin>,
        #[property(get = Self::reveal_child, set = Self::set_reveal_child, explicit_notify)]
        pub reveal_child: PhantomData<bool>,
        #[property(get, set = Self::set_top_edge, explicit_notify, default = false)]
        pub top_edge: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SpinnerRevealer {
        const NAME: &'static str = "SpinnerRevealer";
        type Type = super::SpinnerRevealer;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for SpinnerRevealer {}

    impl WidgetImpl for SpinnerRevealer {}
    impl BinImpl for SpinnerRevealer {}

    impl SpinnerRevealer {
        fn reveal_child(&self) -> bool {
            self.revealer.reveals_child()
        }

        fn set_reveal_child(&self, reveal: bool) {
            if self.revealer.reveals_child() == reveal {
                return;
            }
            self.revealer.set_reveal_child(reveal);
            self.obj().notify_reveal_child();
        }

        fn set_top_edge(&self, top_edge: bool) {
            if self.top_edge.replace(top_edge) == top_edge {
                return;
            }
            let obj = self.obj();
            if top_edge {
                obj.set_valign(gtk::Align::Start);
                self.revealer
                    .set_transition_type(gtk::RevealerTransitionType::SlideDown);
                self.spinner_bin.set_margin_top(56);
                self.spinner_bin.set_margin_bottom(0);
            } else {
                obj.set_valign(gtk::Align::End);
                self.revealer
                    .set_transition_type(gtk::RevealerTransitionType::SlideUp);
                self.spinner_bin.set_margin_top(0);
                self.spinner_bin.set_margin_bottom(50);
            }
            obj.notify_top_edge();
        }
    }
}

glib::wrapper! {
    pub struct SpinnerRevealer(ObjectSubclass<imp::SpinnerRevealer>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SpinnerRevealer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpinnerRevealer {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn reveal(&self, reveal: bool) {
        self.set_reveal_child(reveal);
    }
}
