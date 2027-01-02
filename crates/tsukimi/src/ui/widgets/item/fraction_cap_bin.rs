use std::cell::{
    Cell,
    RefCell,
};

use gtk::{
    glib,
    prelude::*,
    subclass::prelude::*,
};

fn capped_width(total_width: i32, child_min_w: i32, child_nat_w: i32, fraction: f64) -> i32 {
    let total_width = total_width.max(0);
    let fraction = fraction.clamp(0.0, 1.0);
    let max_w = (total_width as f64 * fraction).round() as i32;
    child_nat_w.min(max_w).max(child_min_w).min(total_width)
}

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::FractionCapBin)]
    pub struct FractionCapBin {
        #[property(get, set = Self::set_child, explicit_notify, nullable)]
        pub child: RefCell<Option<gtk::Widget>>,
        #[property(get, set = Self::set_max_fraction, minimum = 0.0, maximum = 1.0, default = 1.0)]
        pub max_fraction: Cell<f64>,
    }

    impl Default for FractionCapBin {
        fn default() -> Self {
            Self {
                child: RefCell::new(None),
                max_fraction: Cell::new(1.0),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FractionCapBin {
        const NAME: &'static str = "FractionCapBin";
        type Type = super::FractionCapBin;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Buildable,);
    }

    #[glib::derived_properties]
    impl ObjectImpl for FractionCapBin {
        fn dispose(&self) {
            if let Some(child) = self.child.borrow_mut().take() {
                child.unparent();
            }
        }
    }

    impl BuildableImpl for FractionCapBin {
        fn add_child(&self, builder: &gtk::Builder, child: &glib::Object, type_: Option<&str>) {
            if let Some(widget) = child.downcast_ref::<gtk::Widget>() {
                self.set_child(Some(widget));
            } else {
                self.parent_add_child(builder, child, type_);
            }
        }
    }

    impl WidgetImpl for FractionCapBin {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            self.child
                .borrow()
                .as_ref()
                .is_some_and(|child| child.child_focus(direction))
        }

        fn grab_focus(&self) -> bool {
            self.child
                .borrow()
                .as_ref()
                .is_some_and(|child| child.grab_focus())
        }

        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.child.borrow().clone() else {
                return (0, 0, -1, -1);
            };
            if !self.obj().is_visible() {
                return (0, 0, -1, -1);
            }

            match orientation {
                gtk::Orientation::Horizontal => {
                    let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                    (min_w, nat_w, -1, -1)
                }
                gtk::Orientation::Vertical => {
                    let child_w = if for_size > 0 {
                        let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                        capped_width(for_size, min_w, nat_w, self.max_fraction.get())
                    } else {
                        for_size
                    };
                    child.measure(gtk::Orientation::Vertical, child_w)
                }
                _ => child.measure(orientation, for_size),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
            let child_w = capped_width(width, min_w, nat_w, self.max_fraction.get());
            child.allocate(child_w, height, baseline, None);
        }
    }

    impl FractionCapBin {
        fn set_child(&self, child: Option<&gtk::Widget>) {
            if self.child.borrow().as_ref() == child {
                return;
            }
            if let Some(old_child) = self.child.borrow_mut().take() {
                old_child.unparent();
            }
            if let Some(child) = child {
                child.set_parent(&*self.obj());
                self.child.replace(Some(child.clone()));
            }
            self.obj().notify_child();
            self.obj().queue_resize();
        }

        fn set_max_fraction(&self, value: f64) {
            let value = value.clamp(0.0, 1.0);
            if (self.max_fraction.get() - value).abs() > f64::EPSILON {
                self.max_fraction.set(value);
                self.obj().queue_resize();
            }
        }
    }
}

glib::wrapper! {
    pub struct FractionCapBin(ObjectSubclass<imp::FractionCapBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FractionCapBin {
    fn default() -> Self {
        Self::new()
    }
}

impl FractionCapBin {
    pub fn new() -> Self {
        glib::Object::new()
    }
}
