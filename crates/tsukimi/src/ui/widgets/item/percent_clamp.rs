use std::cell::RefCell;

use gtk::{
    glib,
    graphene,
    gsk,
    prelude::*,
    subclass::prelude::*,
};

const MIN_SIDE_FRACTION: f64 = 0.06;
const MAX_SIDE_FRACTION: f64 = 0.08;
const NARROW_WIDTH_PX: f64 = 900.0;
const WIDE_WIDTH_PX: f64 = 1800.0;
const INNER_INSET_PX: i32 = 30;

fn target_side_gap_px(total_width: i32) -> i32 {
    let w = total_width.max(0) as f64;
    let t = ((w - NARROW_WIDTH_PX) / (WIDE_WIDTH_PX - NARROW_WIDTH_PX)).clamp(0.0, 1.0);
    let fraction = MIN_SIDE_FRACTION + (MAX_SIDE_FRACTION - MIN_SIDE_FRACTION) * t;
    (w * fraction).round() as i32
}

fn clamp_side_margin(total_width: i32, child_min_width: i32) -> i32 {
    let desired = (target_side_gap_px(total_width) - INNER_INSET_PX).max(0);
    let max_margin = ((total_width - child_min_width) / 2).max(0);
    desired.min(max_margin)
}

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::PercentClamp)]
    pub struct PercentClamp {
        #[property(get, set = Self::set_child, explicit_notify, nullable)]
        pub child: RefCell<Option<gtk::Widget>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PercentClamp {
        const NAME: &'static str = "PercentClamp";
        type Type = super::PercentClamp;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Buildable,);
    }

    #[glib::derived_properties]
    impl ObjectImpl for PercentClamp {
        fn dispose(&self) {
            if let Some(child) = self.child.borrow_mut().take() {
                child.unparent();
            }
        }
    }

    impl BuildableImpl for PercentClamp {
        fn add_child(&self, builder: &gtk::Builder, child: &glib::Object, type_: Option<&str>) {
            if let Some(widget) = child.downcast_ref::<gtk::Widget>() {
                self.set_child(Some(widget));
            } else {
                self.parent_add_child(builder, child, type_);
            }
        }
    }

    impl WidgetImpl for PercentClamp {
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
            if !self.obj().is_visible() {
                return (0, 0, -1, -1);
            }
            let Some(child) = self.child.borrow().clone() else {
                return (0, 0, -1, -1);
            };

            match orientation {
                gtk::Orientation::Horizontal => {
                    let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                    (min_w, nat_w, -1, -1)
                }
                gtk::Orientation::Vertical => {
                    let inner_w = if for_size > 0 {
                        let (min_w, _, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                        let margin = clamp_side_margin(for_size, min_w);
                        (for_size - 2 * margin).max(min_w).min(for_size)
                    } else {
                        for_size
                    };
                    child.measure(gtk::Orientation::Vertical, inner_w)
                }
                _ => child.measure(orientation, for_size),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            let (min_w, _, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
            let margin = clamp_side_margin(width, min_w);
            let child_w = (width - 2 * margin).max(min_w).min(width);
            let x = ((width - child_w) / 2).max(0);
            let transform = gsk::Transform::new().translate(&graphene::Point::new(x as f32, 0.0));
            child.allocate(child_w, height, baseline, Some(transform));
        }
    }

    impl PercentClamp {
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
    }
}

glib::wrapper! {
    pub struct PercentClamp(ObjectSubclass<imp::PercentClamp>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PercentClamp {
    fn default() -> Self {
        Self::new()
    }
}

impl PercentClamp {
    pub fn new() -> Self {
        glib::Object::new()
    }
}
