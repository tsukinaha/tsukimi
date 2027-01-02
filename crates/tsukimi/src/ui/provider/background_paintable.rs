use std::cell::{
    Cell,
    RefCell,
};

use gtk::{
    gdk,
    gdk_pixbuf,
    gio::File,
    glib,
    graphene,
    prelude::*,
    subclass::prelude::*,
};

use crate::utils::{
    spawn,
    spawn_tokio,
};

/// Working dimension for pre-blurred ambient background textures.
/// Upscaling a 192px pre-blurred texture with GPU bilinear filtering is visually
/// indistinguishable from a 40px full-resolution Gaussian blur at 20% opacity,
/// while eliminating 3 full-window GPU offscreen blur passes every frame.
const BLUR_WORK_MAX_DIM: i32 = 192;
const BLUR_RADIUS: usize = 6;
const BLUR_PASSES: usize = 3;

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize) {
    let win = (radius * 2 + 1) as u32;
    let max_x = w - 1;
    for y in 0..h {
        let row = y * w * 4;
        let mut sum = [0u32; 4];
        for i in -(radius as isize)..=(radius as isize) {
            let sx = i.clamp(0, max_x as isize) as usize;
            let idx = row + sx * 4;
            for c in 0..4 {
                sum[c] += src[idx + c] as u32;
            }
        }
        for x in 0..w {
            let out = row + x * 4;
            for c in 0..4 {
                dst[out + c] = (sum[c] / win) as u8;
            }
            let sub_x = x.saturating_sub(radius);
            let add_x = (x + radius + 1).min(max_x);
            let sub_idx = row + sub_x * 4;
            let add_idx = row + add_x * 4;
            for c in 0..4 {
                sum[c] = sum[c] + src[add_idx + c] as u32 - src[sub_idx + c] as u32;
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize) {
    let win = (radius * 2 + 1) as u32;
    let max_y = h - 1;
    let stride = w * 4;
    for x in 0..w {
        let col = x * 4;
        let mut sum = [0u32; 4];
        for i in -(radius as isize)..=(radius as isize) {
            let sy = i.clamp(0, max_y as isize) as usize;
            let idx = sy * stride + col;
            for c in 0..4 {
                sum[c] += src[idx + c] as u32;
            }
        }
        for y in 0..h {
            let out = y * stride + col;
            for c in 0..4 {
                dst[out + c] = (sum[c] / win) as u8;
            }
            let sub_y = y.saturating_sub(radius);
            let add_y = (y + radius + 1).min(max_y);
            let sub_idx = sub_y * stride + col;
            let add_idx = add_y * stride + col;
            for c in 0..4 {
                sum[c] = sum[c] + src[add_idx + c] as u32 - src[sub_idx + c] as u32;
            }
        }
    }
}

fn decode_blurred_rgba(path: &std::path::Path) -> Option<(i32, i32, Vec<u8>)> {
    let pixbuf =
        gdk_pixbuf::Pixbuf::from_file_at_scale(path, BLUR_WORK_MAX_DIM, BLUR_WORK_MAX_DIM, true)
            .ok()?;
    let w = pixbuf.width().max(1) as usize;
    let h = pixbuf.height().max(1) as usize;
    let n_channels = pixbuf.n_channels() as usize;
    if n_channels < 3 {
        return None;
    }
    let rowstride = pixbuf.rowstride() as usize;
    let pixels = unsafe { pixbuf.pixels() };

    let mut buf_a = vec![255u8; w * h * 4];
    for y in 0..h {
        let src_row = &pixels[y * rowstride..];
        let dst_row = &mut buf_a[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let s = x * n_channels;
            let d = x * 4;
            dst_row[d] = src_row[s];
            dst_row[d + 1] = src_row[s + 1];
            dst_row[d + 2] = src_row[s + 2];
            dst_row[d + 3] = if n_channels >= 4 { src_row[s + 3] } else { 255 };
        }
    }

    let mut buf_b = vec![0u8; w * h * 4];
    let radius = BLUR_RADIUS.min(w.min(h).saturating_sub(1));
    if radius > 0 {
        for _ in 0..BLUR_PASSES {
            box_blur_h(&buf_a, &mut buf_b, w, h, radius);
            box_blur_v(&buf_b, &mut buf_a, w, h, radius);
        }
    }

    Some((w as i32, h as i32, buf_a))
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct BackgroundPaintable {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub generation: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BackgroundPaintable {
        const NAME: &'static str = "BackgroundPaintable";
        type Type = super::BackgroundPaintable;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for BackgroundPaintable {}
    impl PaintableImpl for BackgroundPaintable {
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let Some(texture) = self.texture.borrow().clone() else {
                return;
            };
            let tw = texture.width() as f64;
            let th = texture.height() as f64;
            if tw <= 0.0 || th <= 0.0 {
                return;
            }

            let scale = (width / tw).max(height / th);
            let new_w = tw * scale;
            let new_h = th * scale;
            let dx = (width - new_w) * 0.5;
            let dy = (height - new_h) * 0.5;

            let rect = graphene::Rect::new(dx as f32, dy as f32, new_w as f32, new_h as f32);
            snapshot.append_texture(&texture, &rect);
        }
    }
}

glib::wrapper! {
    pub struct BackgroundPaintable(ObjectSubclass<imp::BackgroundPaintable>)
        @implements gdk::Paintable;
}

impl BackgroundPaintable {
    pub fn set_pic(&self, pic: File) {
        let imp = self.imp();
        let generation = imp.generation.get().wrapping_add(1);
        imp.generation.set(generation);

        let Some(path) = pic.path() else {
            return;
        };

        spawn(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            async move {
                let decoded = spawn_tokio(async move {
                    tokio::task::spawn_blocking(move || decode_blurred_rgba(&path))
                        .await
                        .ok()
                        .flatten()
                })
                .await;

                let imp = obj.imp();
                if imp.generation.get() != generation {
                    return;
                }
                let Some((w, h, rgba)) = decoded else {
                    return;
                };
                let texture = gdk::MemoryTexture::new(
                    w,
                    h,
                    gdk::MemoryFormat::R8g8b8a8,
                    &glib::Bytes::from_owned(rgba),
                    (w as usize) * 4,
                );
                imp.texture.replace(Some(texture.upcast()));
                obj.invalidate_contents();
            }
        ));
    }
}

impl Default for BackgroundPaintable {
    fn default() -> Self {
        glib::Object::new()
    }
}
