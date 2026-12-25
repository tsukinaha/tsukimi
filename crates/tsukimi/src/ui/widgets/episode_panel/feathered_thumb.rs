use std::cell::{
    Cell,
    RefCell,
};

use adw::{
    CallbackAnimationTarget,
    Easing,
    TimedAnimation,
    prelude::*,
};
use gtk::{
    gdk,
    glib,
    graphene,
    gsk,
    subclass::prelude::*,
};

const DEFAULT_WIDTH: i32 = 176;
const ZOOM_HOVERED: f64 = 1.06;
const ZOOM_DURATION_MS: u32 = 220;

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::FeatheredThumb)]
    pub struct FeatheredThumb {
        #[property(get, set = Self::set_child, explicit_notify, nullable)]
        pub child: RefCell<Option<gtk::Widget>>,
        #[property(get, set = Self::set_thumb_width, minimum = 0, default = DEFAULT_WIDTH)]
        pub thumb_width: Cell<i32>,
        pub zoom: Cell<f64>,
        pub zoomed: Cell<bool>,
        pub zoom_anim: RefCell<Option<TimedAnimation>>,
    }

    impl Default for FeatheredThumb {
        fn default() -> Self {
            Self {
                child: RefCell::new(None),
                thumb_width: Cell::new(DEFAULT_WIDTH),
                zoom: Cell::new(1.0),
                zoomed: Cell::new(false),
                zoom_anim: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FeatheredThumb {
        const NAME: &'static str = "EpisodeFeatheredThumb";
        type Type = super::FeatheredThumb;
        type ParentType = gtk::Widget;
    }

    #[glib::derived_properties]
    impl ObjectImpl for FeatheredThumb {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.set_can_target(false);
        }

        fn dispose(&self) {
            if let Some(anim) = self.zoom_anim.borrow_mut().take() {
                anim.pause();
            }
            if let Some(child) = self.child.borrow_mut().take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for FeatheredThumb {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if let Some(child) = self.child.borrow().as_ref() {
                let _ = child.measure(orientation, for_size);
            }
            match orientation {
                gtk::Orientation::Horizontal => {
                    let w = self.thumb_width.get();
                    (w, w, -1, -1)
                }
                _ => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.child.borrow().as_ref() {
                child.allocate(width, height, baseline, None);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            let w = obj.width() as f32;
            let h = obj.height() as f32;
            if w <= 1.0 || h <= 1.0 {
                return;
            }

            let bounds = graphene::Rect::new(0.0, 0.0, w, h);
            let source_snapshot = gtk::Snapshot::new();
            let zoom = self.zoom.get() as f32;
            if zoom > 1.001 {
                source_snapshot.push_clip(&bounds);
                source_snapshot.save();
                source_snapshot.translate(&graphene::Point::new(w * 0.5, h * 0.5));
                source_snapshot.scale(zoom, zoom);
                source_snapshot.translate(&graphene::Point::new(-w * 0.5, -h * 0.5));
                obj.snapshot_child(&child, &source_snapshot);
                source_snapshot.restore();
                source_snapshot.pop();
            } else {
                obj.snapshot_child(&child, &source_snapshot);
            }
            let Some(source_node) = source_snapshot.to_node() else {
                return;
            };

            // Horizontal GPU alpha feather dissolving the left edge seamlessly into the card
            let mask_snapshot = gtk::Snapshot::new();
            let stops = [
                gsk::ColorStop::new(0.00, gdk::RGBA::new(1.0, 1.0, 1.0, 0.00)),
                gsk::ColorStop::new(0.14, gdk::RGBA::new(1.0, 1.0, 1.0, 0.16)),
                gsk::ColorStop::new(0.30, gdk::RGBA::new(1.0, 1.0, 1.0, 0.58)),
                gsk::ColorStop::new(0.48, gdk::RGBA::new(1.0, 1.0, 1.0, 0.90)),
                gsk::ColorStop::new(0.64, gdk::RGBA::new(1.0, 1.0, 1.0, 1.00)),
                gsk::ColorStop::new(1.00, gdk::RGBA::new(1.0, 1.0, 1.0, 1.00)),
            ];
            mask_snapshot.append_linear_gradient(
                &bounds,
                &graphene::Point::new(0.0, 0.0),
                &graphene::Point::new(w, 0.0),
                &stops,
            );
            let Some(mask_node) = mask_snapshot.to_node() else {
                return;
            };

            snapshot.append_node(gsk::MaskNode::new(
                source_node,
                mask_node,
                gsk::MaskMode::Alpha,
            ));
        }
    }

    impl FeatheredThumb {
        fn set_child(&self, child: Option<&gtk::Widget>) {
            if self.child.borrow().as_ref() == child {
                return;
            }
            if let Some(old) = self.child.borrow_mut().take() {
                old.unparent();
            }
            if let Some(child) = child {
                child.set_parent(&*self.obj());
                self.child.replace(Some(child.clone()));
            }
            self.obj().notify_child();
        }

        fn set_thumb_width(&self, width: i32) {
            let width = width.max(0);
            if self.thumb_width.replace(width) != width {
                self.obj().queue_resize();
            }
        }
    }
}

glib::wrapper! {
    pub struct FeatheredThumb(ObjectSubclass<imp::FeatheredThumb>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FeatheredThumb {
    fn default() -> Self {
        Self::new()
    }
}

impl FeatheredThumb {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_zoomed(&self, zoomed: bool, animate: bool) {
        let imp = self.imp();
        if imp.zoomed.replace(zoomed) == zoomed && animate {
            return;
        }
        let target = if zoomed { ZOOM_HOVERED } else { 1.0 };

        if let Some(prev) = imp.zoom_anim.borrow_mut().take() {
            prev.pause();
        }

        if !animate {
            imp.zoom.set(target);
            self.queue_draw();
            return;
        }

        let from = imp.zoom.get();
        if (from - target).abs() < 0.001 {
            imp.zoom.set(target);
            self.queue_draw();
            return;
        }

        let cb_target = CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |val| {
                obj.imp().zoom.set(val);
                obj.queue_draw();
            }
        ));
        let anim = TimedAnimation::new(self, from, target, ZOOM_DURATION_MS, cb_target);
        anim.set_easing(Easing::EaseOutCubic);
        anim.play();
        *imp.zoom_anim.borrow_mut() = Some(anim);
    }
}
