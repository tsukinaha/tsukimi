use std::cell::{
    Cell,
    RefCell,
};

use gtk::{
    gdk,
    glib,
    graphene,
    gsk,
    prelude::*,
    subclass::prelude::*,
};

const DEFAULT_FADE_HEIGHT: i32 = 360;

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::FadedBackdrop)]
    pub struct FadedBackdrop {
        #[property(get, set = Self::set_child, explicit_notify, nullable)]
        pub child: RefCell<Option<gtk::Widget>>,
        #[property(get, set = Self::set_fade_height, minimum = 0, default = DEFAULT_FADE_HEIGHT)]
        pub fade_height: Cell<i32>,
        pub anchor: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
        pub sync_scheduled: Cell<bool>,
    }

    impl Default for FadedBackdrop {
        fn default() -> Self {
            Self {
                child: RefCell::new(None),
                fade_height: Cell::new(DEFAULT_FADE_HEIGHT),
                anchor: RefCell::new(None),
                sync_scheduled: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FadedBackdrop {
        const NAME: &'static str = "FadedBackdrop";
        type Type = super::FadedBackdrop;
        type ParentType = gtk::Widget;
    }

    #[glib::derived_properties]
    impl ObjectImpl for FadedBackdrop {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.set_can_target(false);
        }

        fn dispose(&self) {
            if let Some(child) = self.child.borrow_mut().take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for FadedBackdrop {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if let Some(child) = self.child.borrow().as_ref() {
                let _ = child.measure(orientation, for_size);
            }
            match orientation {
                gtk::Orientation::Vertical => {
                    let h = self.fade_height.get();
                    (h, h, -1, -1)
                }
                _ => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, _height: i32, baseline: i32) {
            let fade_h = self.fade_height.get().max(1);
            if let Some(child) = self.child.borrow().as_ref() {
                child.allocate(width, fade_h, baseline, None);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            let w = obj.width() as f32;
            let allocated_h = child.height().max(1);
            if w <= 1.0 {
                return;
            }

            // Track anchor widget's top edge so the backdrop covers and dissolves right at it.
            let mut effective_h = allocated_h as f32;
            if let Some(anchor) = self.anchor.borrow().as_ref().and_then(|w| w.upgrade())
                && let Some(bounds) = anchor.compute_bounds(&*obj)
            {
                let target_h = (bounds.y().round() as i32).max(120);
                if (target_h - self.fade_height.get()).abs() >= 2
                    && !self.sync_scheduled.replace(true)
                {
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        obj,
                        move || {
                            obj.imp().sync_scheduled.set(false);
                            obj.set_fade_height(target_h);
                        }
                    ));
                }
                effective_h = target_h.min(allocated_h).max(1) as f32;
            }

            let source_snapshot = gtk::Snapshot::new();
            obj.snapshot_child(&child, &source_snapshot);
            let Some(source_node) = source_snapshot.to_node() else {
                return;
            };

            let mask_snapshot = gtk::Snapshot::new();
            let bounds = graphene::Rect::new(0.0, 0.0, w, effective_h);
            let stops = [
                gsk::ColorStop::new(0.00, gdk::RGBA::new(1.0, 1.0, 1.0, 0.95)),
                gsk::ColorStop::new(0.45, gdk::RGBA::new(1.0, 1.0, 1.0, 0.90)),
                gsk::ColorStop::new(0.68, gdk::RGBA::new(1.0, 1.0, 1.0, 0.62)),
                gsk::ColorStop::new(0.84, gdk::RGBA::new(1.0, 1.0, 1.0, 0.26)),
                gsk::ColorStop::new(0.94, gdk::RGBA::new(1.0, 1.0, 1.0, 0.06)),
                gsk::ColorStop::new(1.00, gdk::RGBA::new(1.0, 1.0, 1.0, 0.00)),
            ];
            mask_snapshot.append_linear_gradient(
                &bounds,
                &graphene::Point::new(0.0, 0.0),
                &graphene::Point::new(0.0, effective_h),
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

    impl FadedBackdrop {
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
        }

        fn set_fade_height(&self, height: i32) {
            let height = height.max(0);
            if self.fade_height.replace(height) != height {
                self.obj().queue_resize();
                self.obj().queue_draw();
            }
        }
    }
}

glib::wrapper! {
    pub struct FadedBackdrop(ObjectSubclass<imp::FadedBackdrop>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FadedBackdrop {
    fn default() -> Self {
        Self::new()
    }
}

impl FadedBackdrop {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_anchor(&self, widget: Option<&impl IsA<gtk::Widget>>) {
        let weak = widget.map(|w| w.upcast_ref::<gtk::Widget>().downgrade());
        self.imp().anchor.replace(weak);
        self.queue_draw();
    }
}
