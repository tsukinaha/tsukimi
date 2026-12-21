mod preview;
mod tile_paintable;

pub use preview::MutsumiScalePreview;
pub use tile_paintable::MutsumiTilePaintable;

use gtk::{
    gdk,
    glib,
    prelude::*,
    subclass::prelude::*,
};

use crate::{
    Chapter,
    ChapterList,
    MutsumiVideoPlayer,
};

const HOVER_HORIZONTAL_PADDING: f64 = 6.0;
const HOVER_VERTICAL_PADDING: f64 = 10.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ScaleCursor {
    #[default]
    Default,
    Pointer,
    Grabbing,
}

mod imp {
    use std::{
        cell::{
            Cell,
            RefCell,
        },
        sync::OnceLock,
    };

    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::MutsumiVideoScale)]
    pub struct MutsumiVideoScale {
        #[property(get, set = Self::set_player, explicit_notify, nullable)]
        pub player: glib::WeakRef<MutsumiVideoPlayer>,

        pub dragging: Cell<bool>,
        pub hovering: Cell<bool>,
        pub hover_time: Cell<Option<f64>>,
        pub(super) cursor: Cell<ScaleCursor>,
        pub chapters: RefCell<Vec<Chapter>>,
        pub preview: RefCell<Option<MutsumiScalePreview>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MutsumiVideoScale {
        const NAME: &'static str = "MutsumiVideoScale";
        type Type = super::MutsumiVideoScale;
        type ParentType = gtk::Scale;

        fn class_init(_klass: &mut Self::Class) {
            MutsumiScalePreview::ensure_type();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for MutsumiVideoScale {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    glib::subclass::Signal::builder("hover-time-changed")
                        .param_types([f64::static_type()])
                        .build(),
                    glib::subclass::Signal::builder("hover-ended").build(),
                    glib::subclass::Signal::builder("seek-finished")
                        .param_types([f64::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let preview = MutsumiScalePreview::new();
            preview.set_parent(&*obj);
            self.preview.replace(Some(preview));

            // Adding a fresh GestureClick does not reliably receive `released`
            // because GtkRange's built-in GestureClick claims the sequence.
            if let Some(gesture) = obj
                .observe_controllers()
                .into_iter()
                .filter_map(Result::ok)
                .find_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
            {
                gesture.connect_pressed(glib::clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, x, _| {
                        imp.dragging.set(true);
                        imp.sync_cursor();
                        imp.update_hover_at_x(x);
                    }
                ));

                gesture.connect_released(glib::clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_, _, _, _| {
                        imp.dragging.set(false);
                        imp.on_seek_finished(imp.obj().value());
                        if !imp.hovering.get() {
                            imp.hide_preview();
                        }
                        imp.sync_cursor();
                    }
                ));
            }

            let motion = gtk::EventControllerMotion::new();
            motion.connect_enter(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, x, y| {
                    imp.handle_pointer_move(x, y);
                }
            ));
            motion.connect_motion(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                move |_, x, y| {
                    imp.handle_pointer_move(x, y);
                }
            ));
            motion.connect_leave(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.hovering.set(false);
                    if !imp.dragging.get() {
                        imp.hide_preview();
                    }
                    imp.sync_cursor();
                }
            ));
            obj.add_controller(motion);

            obj.connect_value_changed(glib::clone!(
                #[weak(rename_to = imp)]
                self,
                move |scale| {
                    if imp.dragging.get() {
                        imp.update_hover_for_value(scale.value());
                    }
                }
            ));
        }

        fn dispose(&self) {
            if let Some(preview) = self.preview.take() {
                preview.unparent();
            }
        }
    }

    impl WidgetImpl for MutsumiVideoScale {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            if let Some(preview) = self.preview.borrow().as_ref() {
                preview.present();
            }
        }

        fn unmap(&self) {
            self.hovering.set(false);
            self.dragging.set(false);
            self.sync_cursor();
            self.hide_preview();
            self.parent_unmap();
        }
    }

    impl RangeImpl for MutsumiVideoScale {}
    impl ScaleImpl for MutsumiVideoScale {}

    impl MutsumiVideoScale {
        fn set_player(&self, player: Option<MutsumiVideoPlayer>) {
            if self.player.upgrade() == player {
                return;
            }
            self.player.set(player.as_ref());
            self.obj().notify_player();
        }

        fn on_seek_finished(&self, value: f64) {
            if let Some(player) = self.player.upgrade() {
                player.set_position(value);
            }
            self.obj().emit_by_name::<()>("seek-finished", &[&value]);
        }

        fn chapter_title_at(&self, time: f64) -> Option<String> {
            let chapters = self.chapters.borrow();
            chapters
                .iter()
                .rfind(|chapter| chapter.time <= time + 0.001)
                .map(|chapter| chapter.title.clone())
        }

        fn sync_cursor(&self) {
            let next = if self.dragging.get() {
                ScaleCursor::Grabbing
            } else if self.hovering.get() {
                ScaleCursor::Pointer
            } else {
                ScaleCursor::Default
            };

            if self.cursor.replace(next) == next {
                return;
            }

            let cursor = match next {
                ScaleCursor::Default => None,
                ScaleCursor::Pointer => gdk::Cursor::from_name("pointer", None),
                ScaleCursor::Grabbing => gdk::Cursor::from_name("grabbing", None),
            };
            self.obj().set_cursor(cursor.as_ref());
        }

        fn is_in_hover_zone(&self, x: f64, y: f64, range: gdk::Rectangle) -> bool {
            if range.width() <= 0 {
                return false;
            }
            let min_x = f64::from(range.x()) - HOVER_HORIZONTAL_PADDING;
            let max_x = f64::from(range.x() + range.width()) + HOVER_HORIZONTAL_PADDING;
            let min_y = f64::from(range.y()) - HOVER_VERTICAL_PADDING;
            let max_y = f64::from(range.y() + range.height()) + HOVER_VERTICAL_PADDING;
            x >= min_x && x <= max_x && y >= min_y && y <= max_y
        }

        fn handle_pointer_move(&self, x: f64, y: f64) {
            let range = self.obj().range_rect();
            let in_zone = self.is_in_hover_zone(x, y, range);
            self.hovering.set(in_zone);
            self.sync_cursor();

            if in_zone || self.dragging.get() {
                self.update_hover_at_x(x);
            } else {
                self.hide_preview();
            }
        }

        fn update_hover_at_x(&self, x: f64) {
            let obj = self.obj();
            let adj = obj.adjustment();
            let lower = adj.lower();
            let upper = adj.upper();
            if upper <= lower {
                self.hide_preview();
                return;
            }

            let range = obj.range_rect();
            if range.width() <= 0 {
                return;
            }

            let min_x = f64::from(range.x());
            let max_x = f64::from(range.x() + range.width());
            let clamped_x = x.clamp(min_x, max_x);
            let mut fraction = (clamped_x - min_x) / f64::from(range.width());
            if obj.is_inverted() {
                fraction = 1.0 - fraction;
            }
            let time = (lower + fraction * (upper - lower)).clamp(lower, upper);
            self.show_preview_at(clamped_x, range, time);
        }

        fn update_hover_for_value(&self, value: f64) {
            let obj = self.obj();
            let adj = obj.adjustment();
            let lower = adj.lower();
            let upper = adj.upper();
            if upper <= lower {
                self.hide_preview();
                return;
            }

            let range = obj.range_rect();
            if range.width() <= 0 {
                return;
            }

            let time = value.clamp(lower, upper);
            let mut fraction = (time - lower) / (upper - lower);
            if obj.is_inverted() {
                fraction = 1.0 - fraction;
            }
            let x = f64::from(range.x()) + fraction * f64::from(range.width());
            self.show_preview_at(x, range, time);
        }

        fn show_preview_at(&self, x: f64, range: gdk::Rectangle, time: f64) {
            let Some(preview) = self.preview.borrow().clone() else {
                return;
            };

            let chapter = self.chapter_title_at(time);
            preview.set_time(time, chapter.as_deref());

            let rect = gdk::Rectangle::new(x.round() as i32, range.y(), 1, range.height().max(1));
            preview.set_pointing_to(Some(&rect));

            let was_visible = preview.is_visible();
            if !was_visible {
                preview.popup();
            }

            let prev_time = self.hover_time.replace(Some(time));
            let time_changed = prev_time.is_none_or(|prev| (prev - time).abs() > 1e-3);
            if !was_visible || time_changed {
                self.obj()
                    .emit_by_name::<()>("hover-time-changed", &[&time]);
            }
        }

        pub fn hide_preview(&self) {
            let had_hover = self.hover_time.replace(None).is_some();
            let mut was_visible = false;
            if let Some(preview) = self.preview.borrow().as_ref()
                && preview.is_visible()
            {
                was_visible = true;
                preview.popdown();
            }
            if had_hover || was_visible {
                self.obj().emit_by_name::<()>("hover-ended", &[]);
            }
        }
    }
}

glib::wrapper! {
    pub struct MutsumiVideoScale(ObjectSubclass<imp::MutsumiVideoScale>)
    @extends gtk::Widget, gtk::Scale, gtk::Range, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for MutsumiVideoScale {
    fn default() -> Self {
        Self::new()
    }
}

impl MutsumiVideoScale {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn is_dragging(&self) -> bool {
        self.imp().dragging.get()
    }

    pub fn hover_time(&self) -> Option<f64> {
        self.imp().hover_time.get()
    }

    pub fn set_cache_end_time(&self, end_time: i64) {
        self.set_fill_level(end_time as f64);
    }

    pub fn reset_scale(&self) {
        self.set_value(0.0);
        self.set_fill_level(0.0);
        self.clear_marks();
        self.imp().chapters.borrow_mut().clear();
        self.clear_preview();
        self.hide_preview();
    }

    pub fn set_chapter_list(&self, chapter_list: ChapterList) {
        self.clear_marks();

        let mut chapters: Vec<Chapter> = chapter_list.into_iter().collect();
        chapters.sort_by(|a, b| a.time.total_cmp(&b.time));
        for chapter in &chapters {
            self.add_mark(chapter.time, gtk::PositionType::Top, None);
        }
        self.imp().chapters.replace(chapters);
    }

    pub fn set_preview_dimensions(&self, width: u32, height: u32) {
        if let Some(preview) = self.imp().preview.borrow().as_ref() {
            preview.set_preview_dimensions(width, height);
        }
    }

    pub fn set_preview_tile(
        &self, texture: &gdk::Texture, x: f32, y: f32, width: f32, height: f32,
    ) {
        if let Some(preview) = self.imp().preview.borrow().as_ref() {
            preview.set_tile(texture, x, y, width, height);
        }
    }

    pub fn set_preview_paintable(&self, paintable: Option<&impl IsA<gdk::Paintable>>) {
        if let Some(preview) = self.imp().preview.borrow().as_ref() {
            preview.set_paintable(paintable);
        }
    }

    pub fn set_preview_loading(&self, loading: bool) {
        if let Some(preview) = self.imp().preview.borrow().as_ref() {
            preview.set_loading(loading);
        }
    }

    pub fn clear_preview(&self) {
        if let Some(preview) = self.imp().preview.borrow().as_ref() {
            preview.clear_preview();
        }
    }

    pub fn hide_preview(&self) {
        self.imp().hide_preview();
    }

    pub fn connect_hover_time_changed<F: Fn(&Self, f64) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "hover-time-changed",
            false,
            glib::closure_local!(move |obj: Self, time: f64| f(&obj, time)),
        )
    }

    pub fn connect_hover_ended<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "hover-ended",
            false,
            glib::closure_local!(move |obj: Self| f(&obj)),
        )
    }

    pub fn connect_seek_finished<F: Fn(&Self, f64) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "seek-finished",
            false,
            glib::closure_local!(move |obj: Self, value: f64| f(&obj, value)),
        )
    }
}
