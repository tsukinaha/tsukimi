use gtk::{
    gdk,
    glib,
    graphene,
    prelude::*,
    subclass::prelude::*,
};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TileRegion {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

mod imp {
    use std::cell::{
        Cell,
        RefCell,
    };

    use super::*;

    #[derive(Default)]
    pub struct MutsumiTilePaintable {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub region: Cell<TileRegion>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MutsumiTilePaintable {
        const NAME: &'static str = "MutsumiTilePaintable";
        type Type = super::MutsumiTilePaintable;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for MutsumiTilePaintable {}

    impl PaintableImpl for MutsumiTilePaintable {
        fn intrinsic_width(&self) -> i32 {
            if self.texture.borrow().is_none() {
                return 0;
            }
            self.region.get().width.round() as i32
        }

        fn intrinsic_height(&self) -> i32 {
            if self.texture.borrow().is_none() {
                return 0;
            }
            self.region.get().height.round() as i32
        }

        fn intrinsic_aspect_ratio(&self) -> f64 {
            if self.texture.borrow().is_none() {
                return 0.0;
            }
            let region = self.region.get();
            if region.width > 0.0 && region.height > 0.0 {
                f64::from(region.width) / f64::from(region.height)
            } else {
                0.0
            }
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let Some(texture) = self.texture.borrow().clone() else {
                return;
            };
            let region = self.region.get();
            if region.width <= 0.0 || region.height <= 0.0 || width <= 0.0 || height <= 0.0 {
                return;
            }

            let Some(snapshot) = snapshot.downcast_ref::<gtk::Snapshot>() else {
                return;
            };

            let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            let scale_x = width as f32 / region.width;
            let scale_y = height as f32 / region.height;
            let texture_rect = graphene::Rect::new(
                -region.x * scale_x,
                -region.y * scale_y,
                texture.width() as f32 * scale_x,
                texture.height() as f32 * scale_y,
            );

            snapshot.push_clip(&bounds);
            snapshot.append_texture(&texture, &texture_rect);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    /// A `gdk::Paintable` that renders a rectangular sub-region of a sprite-sheet
    /// `gdk::Texture` without copying pixel data on the CPU.
    pub struct MutsumiTilePaintable(ObjectSubclass<imp::MutsumiTilePaintable>)
        @implements gdk::Paintable;
}

impl Default for MutsumiTilePaintable {
    fn default() -> Self {
        Self::new()
    }
}

impl MutsumiTilePaintable {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_tile(&self, texture: gdk::Texture, x: f32, y: f32, width: f32, height: f32) {
        let imp = self.imp();
        let old_size = (self.intrinsic_width(), self.intrinsic_height());

        let tex_w = texture.width().max(0) as f32;
        let tex_h = texture.height().max(0) as f32;
        let clamped_x = x.clamp(0.0, tex_w);
        let clamped_y = y.clamp(0.0, tex_h);
        let clamped_w = width.clamp(0.0, (tex_w - clamped_x).max(0.0));
        let clamped_h = height.clamp(0.0, (tex_h - clamped_y).max(0.0));

        imp.texture.replace(Some(texture));
        imp.region.set(TileRegion {
            x: clamped_x,
            y: clamped_y,
            width: clamped_w,
            height: clamped_h,
        });

        let new_size = (self.intrinsic_width(), self.intrinsic_height());
        if old_size != new_size {
            self.invalidate_size();
        }
        self.invalidate_contents();
    }

    pub fn clear(&self) {
        let imp = self.imp();
        let had_texture = imp.texture.borrow_mut().take().is_some();
        imp.region.set(TileRegion::default());
        if had_texture {
            self.invalidate_size();
            self.invalidate_contents();
        }
    }
}
