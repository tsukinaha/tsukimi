use std::{
    cell::{
        Cell,
        RefCell,
    },
    f32::consts::{
        FRAC_PI_2,
        TAU,
    },
};

use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::{
    glib,
    graphene,
    gsk,
};

use super::tu_item::PROGRESSBAR_ANIMATION_DURATION;

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::CircularProgressBin)]
    pub struct CircularProgressBin {
        #[property(
            get,
            set = Self::set_fraction,
            explicit_notify,
            minimum = 0.0,
            maximum = 1.0,
            default = 0.0
        )]
        pub fraction: Cell<f64>,
        #[property(
            get,
            set = Self::set_line_width,
            explicit_notify,
            minimum = 1.0,
            maximum = 12.0,
            default = 3.0
        )]
        pub line_width: Cell<f64>,
        #[property(
            get,
            set = Self::set_ring_gap,
            explicit_notify,
            minimum = 0.0,
            maximum = 12.0,
            default = 1.5
        )]
        pub ring_gap: Cell<f64>,
        #[property(
            get,
            set = Self::set_inset,
            explicit_notify,
            minimum = 0.0,
            maximum = 12.0,
            default = 0.0
        )]
        pub inset: Cell<f64>,
        #[property(get, set = Self::set_show_track, explicit_notify, default = false)]
        pub show_track: Cell<bool>,

        pub(super) animation: RefCell<Option<adw::TimedAnimation>>,
        pub(super) map_handler: RefCell<Option<glib::SignalHandlerId>>,
    }

    impl Default for CircularProgressBin {
        fn default() -> Self {
            Self {
                fraction: Cell::new(0.0),
                line_width: Cell::new(3.0),
                ring_gap: Cell::new(1.5),
                inset: Cell::new(0.0),
                show_track: Cell::new(false),
                animation: RefCell::new(None),
                map_handler: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CircularProgressBin {
        const NAME: &'static str = "CircularProgressBin";
        type Type = super::CircularProgressBin;
        type ParentType = adw::Bin;
    }

    #[glib::derived_properties]
    impl ObjectImpl for CircularProgressBin {
        fn dispose(&self) {
            self.obj().cancel_animation();
        }
    }

    impl WidgetImpl for CircularProgressBin {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let pad = self.ring_padding();
            let inner_for = if for_size >= 0 {
                (for_size - pad * 2).max(0)
            } else {
                -1
            };
            let (child_min, child_nat, _, _) = self
                .obj()
                .child()
                .map(|c| c.measure(orientation, inner_for))
                .unwrap_or((0, 0, -1, -1));
            (child_min + pad * 2, child_nat + pad * 2, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.obj().child() else {
                return;
            };
            let pad = self.ring_padding();
            let child_w = (width - pad * 2).max(0);
            let child_h = (height - pad * 2).max(0);
            let transform =
                gsk::Transform::new().translate(&graphene::Point::new(pad as f32, pad as f32));
            child.allocate(child_w, child_h, baseline, Some(transform));
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);

            let fraction = self.fraction.get().clamp(0.0, 1.0) as f32;
            let show_track = self.show_track.get();
            if fraction <= 0.001 && !show_track {
                return;
            }

            let obj = self.obj();
            let width = obj.width() as f32;
            let height = obj.height() as f32;
            let line_width = self.line_width.get() as f32;
            let inset = self.inset.get() as f32;
            let radius = width.min(height) * 0.5 - inset - line_width * 0.5;
            if radius <= 1.0 {
                return;
            }

            let cx = width * 0.5;
            let cy = height * 0.5;
            let center = graphene::Point::new(cx, cy);
            let accent = obj.color();

            if show_track {
                let track_builder = gsk::PathBuilder::new();
                track_builder.add_circle(&center, radius);
                let track_path = track_builder.to_path();
                let track_stroke = gsk::Stroke::new(line_width);
                let track_color =
                    gtk::gdk::RGBA::new(accent.red(), accent.green(), accent.blue(), 0.22);
                snapshot.append_stroke(&track_path, &track_stroke, &track_color);
            }

            if fraction <= 0.001 {
                return;
            }

            // Active clockwise progress arc starting from 12 o'clock (-PI/2).
            let arc_builder = gsk::PathBuilder::new();
            if fraction >= 0.9999 {
                arc_builder.add_circle(&center, radius);
            } else {
                let start_x = cx;
                let start_y = cy - radius;
                let end_angle = -FRAC_PI_2 + fraction * TAU;
                let end_x = cx + radius * end_angle.cos();
                let end_y = cy + radius * end_angle.sin();
                arc_builder.move_to(start_x, start_y);
                arc_builder.svg_arc_to(radius, radius, 0.0, fraction > 0.5, true, end_x, end_y);
            }
            let arc_path = arc_builder.to_path();
            let arc_stroke = gsk::Stroke::new(line_width);
            arc_stroke.set_line_cap(gsk::LineCap::Round);

            snapshot.append_stroke(&arc_path, &arc_stroke, &accent);
        }
    }

    impl BinImpl for CircularProgressBin {}

    impl CircularProgressBin {
        fn ring_padding(&self) -> i32 {
            (self.line_width.get() + self.ring_gap.get()).ceil() as i32
        }

        fn set_fraction(&self, fraction: f64) {
            let fraction = fraction.clamp(0.0, 1.0);
            if (self.fraction.get() - fraction).abs() <= f64::EPSILON {
                return;
            }
            self.fraction.set(fraction);
            let obj = self.obj();
            obj.notify_fraction();
            obj.queue_draw();
        }

        fn set_line_width(&self, line_width: f64) {
            let line_width = line_width.clamp(1.0, 12.0);
            if (self.line_width.get() - line_width).abs() <= f64::EPSILON {
                return;
            }
            self.line_width.set(line_width);
            let obj = self.obj();
            obj.notify_line_width();
            obj.queue_resize();
        }

        fn set_ring_gap(&self, ring_gap: f64) {
            let ring_gap = ring_gap.clamp(0.0, 12.0);
            if (self.ring_gap.get() - ring_gap).abs() <= f64::EPSILON {
                return;
            }
            self.ring_gap.set(ring_gap);
            let obj = self.obj();
            obj.notify_ring_gap();
            obj.queue_resize();
        }

        fn set_inset(&self, inset: f64) {
            let inset = inset.clamp(0.0, 12.0);
            if (self.inset.get() - inset).abs() <= f64::EPSILON {
                return;
            }
            self.inset.set(inset);
            let obj = self.obj();
            obj.notify_inset();
            obj.queue_draw();
        }

        fn set_show_track(&self, show_track: bool) {
            if self.show_track.replace(show_track) != show_track {
                let obj = self.obj();
                obj.notify_show_track();
                obj.queue_draw();
            }
        }
    }
}

glib::wrapper! {
    pub struct CircularProgressBin(ObjectSubclass<imp::CircularProgressBin>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for CircularProgressBin {
    fn default() -> Self {
        Self::new()
    }
}

impl CircularProgressBin {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn animate_to(&self, fraction: f64) {
        let target_fraction = fraction.clamp(0.0, 1.0);
        if target_fraction <= 0.0 {
            self.clear();
            return;
        }

        self.cancel_animation();

        if !self.settings().is_gtk_enable_animations() {
            self.set_fraction(target_fraction);
            return;
        }

        if self.is_mapped() {
            self.start_animation(target_fraction);
        } else {
            self.set_fraction(0.0);
            let id = self.connect_map(move |ring| {
                if let Some(id) = ring.imp().map_handler.borrow_mut().take() {
                    ring.disconnect(id);
                }
                ring.start_animation(target_fraction);
            });
            self.imp().map_handler.replace(Some(id));
        }
    }

    pub fn clear(&self) {
        self.cancel_animation();
        self.set_fraction(0.0);
    }

    fn cancel_animation(&self) {
        let imp = self.imp();
        if let Some(id) = imp.map_handler.borrow_mut().take() {
            self.disconnect(id);
        }
        if let Some(anim) = imp.animation.borrow_mut().take() {
            anim.pause();
        }
    }

    fn start_animation(&self, target_fraction: f64) {
        let target = adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = ring)]
            self,
            move |value| ring.set_fraction(value)
        ));

        let animation = adw::TimedAnimation::builder()
            .duration(PROGRESSBAR_ANIMATION_DURATION)
            .widget(self)
            .target(&target)
            .easing(adw::Easing::EaseOutQuart)
            .value_from(self.fraction())
            .value_to(target_fraction)
            .build();

        animation.play();
        self.imp().animation.replace(Some(animation));
    }
}
