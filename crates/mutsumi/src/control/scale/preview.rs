use gtk::{
    CompositeTemplate,
    gdk,
    glib,
    prelude::*,
    subclass::prelude::*,
};

use super::MutsumiTilePaintable;
use crate::control::format_duration;

const DEFAULT_PREVIEW_WIDTH: f64 = 240.0;
const MIN_PREVIEW_WIDTH: f64 = 112.0;
const MIN_PREVIEW_HEIGHT: f64 = 80.0;
const MAX_PREVIEW_HEIGHT: f64 = 200.0;
const POPOVER_VERTICAL_OFFSET: i32 = -14;

mod imp {
    use std::cell::Cell;

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Default, CompositeTemplate)]
    #[template(resource = "/io/github/mutsumiuniverse/mutsumi/ui/scale_preview.ui")]
    pub struct MutsumiScalePreview {
        #[template_child]
        pub thumbnail_box: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub thumbnail_frame: TemplateChild<adw::Bin>,
        #[template_child]
        pub picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub spinner: TemplateChild<adw::Spinner>,
        #[template_child]
        pub chapter_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub time_label: TemplateChild<gtk::Label>,

        pub tile_paintable: MutsumiTilePaintable,
        pub has_dimensions: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MutsumiScalePreview {
        const NAME: &'static str = "MutsumiScalePreview";
        type Type = super::MutsumiScalePreview;
        type ParentType = gtk::Popover;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MutsumiScalePreview {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_offset(0, POPOVER_VERTICAL_OFFSET);
        }
    }

    impl WidgetImpl for MutsumiScalePreview {
        fn map(&self) {
            self.parent_map();
            self.set_empty_input_region();
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.set_empty_input_region();
        }
    }

    impl PopoverImpl for MutsumiScalePreview {}

    impl MutsumiScalePreview {
        fn set_empty_input_region(&self) {
            if let Some(surface) = self.obj().surface() {
                surface.set_input_region(Some(&gtk::cairo::Region::create()));
            }
        }
    }
}

glib::wrapper! {
    pub struct MutsumiScalePreview(ObjectSubclass<imp::MutsumiScalePreview>)
        @extends gtk::Widget, gtk::Popover,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native, gtk::ShortcutManager;
}

impl Default for MutsumiScalePreview {
    fn default() -> Self {
        Self::new()
    }
}

impl MutsumiScalePreview {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_time(&self, seconds: f64, chapter: Option<&str>) {
        let imp = self.imp();
        imp.time_label
            .set_text(&format_duration(seconds.max(0.0) as i64));

        match chapter.map(str::trim).filter(|title| !title.is_empty()) {
            Some(title) => {
                imp.chapter_label.set_text(title);
                imp.chapter_label.set_visible(true);
            }
            None => {
                imp.chapter_label.set_visible(false);
            }
        }
    }

    pub fn set_preview_dimensions(&self, width: u32, height: u32) {
        let imp = self.imp();
        let (display_w, display_h) = compute_display_size(width, height);
        imp.thumbnail_frame.set_size_request(display_w, display_h);
        imp.thumbnail_box.set_visible(true);
        imp.has_dimensions.set(true);
    }

    pub fn set_tile(&self, texture: &gdk::Texture, x: f32, y: f32, width: f32, height: f32) {
        let imp = self.imp();
        if !imp.has_dimensions.get() {
            self.set_preview_dimensions(
                width.round().max(0.0) as u32,
                height.round().max(0.0) as u32,
            );
        }
        imp.tile_paintable
            .set_tile(texture.clone(), x, y, width, height);
        if imp.picture.paintable().as_ref() != Some(imp.tile_paintable.upcast_ref()) {
            imp.picture.set_paintable(Some(&imp.tile_paintable));
        }
        imp.spinner.set_visible(false);
    }

    pub fn set_paintable(&self, paintable: Option<&impl IsA<gdk::Paintable>>) {
        let imp = self.imp();
        match paintable {
            Some(paintable) => {
                if !imp.has_dimensions.get() {
                    let w = paintable.intrinsic_width().max(0) as u32;
                    let h = paintable.intrinsic_height().max(0) as u32;
                    self.set_preview_dimensions(w, h);
                }
                imp.picture.set_paintable(Some(paintable));
                imp.spinner.set_visible(false);
            }
            None => {
                imp.picture.set_paintable(None::<&gdk::Paintable>);
            }
        }
    }

    pub fn set_loading(&self, loading: bool) {
        let imp = self.imp();
        if !imp.thumbnail_box.is_visible() {
            imp.spinner.set_visible(false);
            return;
        }
        if loading {
            imp.picture.set_paintable(None::<&gdk::Paintable>);
        }
        imp.spinner.set_visible(loading);
    }

    pub fn clear_preview(&self) {
        let imp = self.imp();
        imp.tile_paintable.clear();
        imp.picture.set_paintable(None::<&gdk::Paintable>);
        imp.spinner.set_visible(false);
        imp.thumbnail_box.set_visible(false);
        imp.has_dimensions.set(false);
    }
}

fn compute_display_size(width: u32, height: u32) -> (i32, i32) {
    if width == 0 || height == 0 {
        return (DEFAULT_PREVIEW_WIDTH as i32, 135);
    }

    let aspect = f64::from(width) / f64::from(height);
    let mut display_w = DEFAULT_PREVIEW_WIDTH;
    let mut display_h = display_w / aspect;

    if display_h > MAX_PREVIEW_HEIGHT {
        display_h = MAX_PREVIEW_HEIGHT;
        display_w = (display_h * aspect).clamp(MIN_PREVIEW_WIDTH, DEFAULT_PREVIEW_WIDTH);
    } else {
        display_h = display_h.clamp(MIN_PREVIEW_HEIGHT, MAX_PREVIEW_HEIGHT);
    }

    (display_w.round() as i32, display_h.round() as i32)
}
