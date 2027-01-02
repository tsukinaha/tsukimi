use std::sync::Arc;

use crate::{
    Color,
    DanmakwRenderer,
};
use gtk::{
    gdk,
    graphene,
    gsk,
    prelude::*,
};

const SHADOW_ALPHA: f32 = 0.65;
const OUTLINE_ALPHA: f32 = 0.95;
const ATLAS_LIMIT: f32 = 4096.0;
const ATLAS_PADDING: f32 = 1.0;

fn ring_samples(outline_px: f32) -> usize {
    ((outline_px * std::f32::consts::TAU).ceil() as usize).clamp(8, 24)
}

pub struct Style {
    ring: Vec<graphene::Point>,
    outline: gdk::RGBA,
    shadow_offset: f32,
    shadow_radius: f32,
    shadow_color: gdk::RGBA,
}

pub struct Baked {
    atlas: gdk::Texture,
    slot: graphene::Point,
    dest: graphene::Rect,
    scale: f64,
}

impl Baked {
    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn atlas_id(&self) -> usize {
        self.atlas.as_ptr() as usize
    }

    pub fn atlas_bytes(&self) -> usize {
        (self.atlas.width().max(0) as usize)
            .saturating_mul(self.atlas.height().max(0) as usize)
            .saturating_mul(4)
    }
}

pub struct DanmakuVisual {
    node: Option<gsk::RenderNode>,
    baked: Option<Arc<Baked>>,
    cache_key: Option<(Arc<str>, Color)>,
    text_width: f32,
}

pub struct BakedCacheItem {
    pub text: Arc<str>,
    pub color: Color,
    pub text_width: f32,
    pub baked: Arc<Baked>,
}

impl DanmakuVisual {
    pub fn new(
        layout: &pango::Layout, outline_px: f64, shadow_offset: f64, color: Color,
    ) -> Option<Self> {
        let style = Style::new(outline_px, shadow_offset, 0.0);
        let text_width = layout.pixel_size().0 as f32;
        Self::new_with_style(&style, layout, color, text_width, None)
    }

    pub fn new_with_style(
        style: &Style, layout: &pango::Layout, color: Color, text_width: f32,
        cache_key: Option<(Arc<str>, Color)>,
    ) -> Option<Self> {
        let snapshot = gtk::Snapshot::new();
        style.append(&snapshot, layout, &color.into());
        Some(Self {
            node: Some(snapshot.to_node()?),
            baked: None,
            cache_key,
            text_width,
        })
    }

    pub fn from_baked(baked: Arc<Baked>, text_width: f32) -> Self {
        Self {
            node: None,
            baked: Some(baked),
            cache_key: None,
            text_width,
        }
    }

    pub fn needs_bake(&self, scale: f64) -> bool {
        self.node.is_some() && !self.baked.as_ref().is_some_and(|b| b.scale == scale)
    }

    fn slot_size(&self, scale: f32) -> Option<graphene::Rect> {
        let b = self.node.as_ref()?.bounds();
        let x = (b.x() * scale).floor();
        let y = (b.y() * scale).floor();
        Some(graphene::Rect::new(
            x,
            y,
            ((b.x() + b.width()) * scale).ceil() - x,
            ((b.y() + b.height()) * scale).ceil() - y,
        ))
    }

    fn append(&self, snapshot: &gtk::Snapshot, x: f32, y: f32, opacity: f64) {
        if opacity <= 0.0 {
            return;
        }

        let Some(baked) = &self.baked else {
            let Some(node) = &self.node else {
                return;
            };
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x, y));
            if opacity < 0.999 {
                snapshot.push_opacity(opacity);
                snapshot.append_node(node);
                snapshot.pop();
            } else {
                snapshot.append_node(node);
            }
            snapshot.restore();
            return;
        };

        let d = &baked.dest;
        let dest = graphene::Rect::new(x + d.x(), y + d.y(), d.width(), d.height());
        let s = baked.scale as f32;
        let atlas_rect = graphene::Rect::new(
            dest.x() - baked.slot.x(),
            dest.y() - baked.slot.y(),
            baked.atlas.width() as f32 / s,
            baked.atlas.height() as f32 / s,
        );

        snapshot.push_clip(&dest);
        if opacity < 0.999 {
            snapshot.push_opacity(opacity);
            snapshot.append_texture(&baked.atlas, &atlas_rect);
            snapshot.pop();
        } else {
            snapshot.append_texture(&baked.atlas, &atlas_rect);
        }
        snapshot.pop();
    }
}

pub fn bake_batch(
    renderer: &gsk::Renderer, scale: f64, visuals: &mut [&mut DanmakuVisual],
) -> Vec<BakedCacheItem> {
    let mut newly_cached = Vec::new();
    let mut rest = visuals;
    while !rest.is_empty() {
        let done = bake_one_atlas(renderer, scale, rest, &mut newly_cached);
        rest = &mut rest[done..];
    }
    newly_cached
}

fn bake_one_atlas(
    renderer: &gsk::Renderer, scale: f64, visuals: &mut [&mut DanmakuVisual],
    newly_cached: &mut Vec<BakedCacheItem>,
) -> usize {
    let s = scale as f32;

    let mut placed: Vec<(usize, graphene::Rect, f32, f32)> = Vec::new();
    let (mut shelf_x, mut shelf_y, mut shelf_h) = (0.0f32, 0.0f32, 0.0f32);
    let (mut used_w, mut used_h) = (0.0f32, 0.0f32);
    let mut consumed = 0usize;

    for (idx, visual) in visuals.iter().enumerate() {
        let Some(src) = visual.slot_size(s) else {
            consumed = idx + 1;
            continue;
        };
        let padded_w = src.width() + ATLAS_PADDING;
        let padded_h = src.height() + ATLAS_PADDING;

        if !placed.is_empty() && shelf_x + src.width() > ATLAS_LIMIT {
            shelf_x = 0.0;
            shelf_y += shelf_h;
            shelf_h = 0.0;
        }

        if !placed.is_empty() && shelf_y + src.height() > ATLAS_LIMIT {
            break;
        }

        placed.push((idx, src, shelf_x, shelf_y));
        used_w = used_w.max(shelf_x + src.width());
        used_h = used_h.max(shelf_y + src.height());
        shelf_x += padded_w;
        shelf_h = shelf_h.max(padded_h);
        consumed = idx + 1;
    }

    if placed.is_empty() {
        return consumed.max(1);
    }

    let snapshot = gtk::Snapshot::new();
    snapshot.scale(s, s);
    for &(idx, src, ax, ay) in &placed {
        if let Some(node) = visuals[idx].node.as_ref() {
            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                (ax - src.x()) / s,
                (ay - src.y()) / s,
            ));
            snapshot.append_node(node);
            snapshot.restore();
        }
    }
    let Some(root) = snapshot.to_node() else {
        return consumed.max(1);
    };
    let atlas =
        renderer.render_texture(&root, Some(&graphene::Rect::new(0.0, 0.0, used_w, used_h)));

    for (idx, src, ax, ay) in placed {
        let visual = &mut visuals[idx];
        let baked = Arc::new(Baked {
            atlas: atlas.clone(),
            slot: graphene::Point::new(ax / s, ay / s),
            dest: graphene::Rect::new(src.x() / s, src.y() / s, src.width() / s, src.height() / s),
            scale,
        });
        if let Some((text, color)) = visual.cache_key.take() {
            newly_cached.push(BakedCacheItem {
                text,
                color,
                text_width: visual.text_width,
                baked: baked.clone(),
            });
        }
        visual.baked = Some(baked);
        // Free the original GSK render node (and Pango glyph runs) immediately after baking.
        visual.node = None;
    }
    consumed.max(1)
}

impl Style {
    pub fn new(outline_px: f64, shadow_offset: f64, shadow_radius: f64) -> Self {
        let outline_px = outline_px.max(0.0) as f32;
        let ring = if outline_px > 0.0 {
            let samples = ring_samples(outline_px);
            (0..samples)
                .map(|i| {
                    let angle = std::f32::consts::TAU * i as f32 / samples as f32;
                    graphene::Point::new(angle.cos() * outline_px, angle.sin() * outline_px)
                })
                .collect()
        } else {
            Vec::new()
        };

        Self {
            ring,
            outline: gdk::RGBA::new(0.0, 0.0, 0.0, OUTLINE_ALPHA),
            shadow_offset: shadow_offset as f32,
            shadow_radius: shadow_radius.max(0.0) as f32,
            shadow_color: gdk::RGBA::new(0.0, 0.0, 0.0, SHADOW_ALPHA),
        }
    }

    fn append(&self, snapshot: &gtk::Snapshot, layout: &pango::Layout, color: &gdk::RGBA) {
        if self.shadow_offset != 0.0 || self.shadow_radius > 0.0 {
            snapshot.save();
            if self.shadow_offset != 0.0 {
                snapshot.translate(&graphene::Point::new(
                    self.shadow_offset,
                    self.shadow_offset,
                ));
            }
            if self.shadow_radius > 0.0 {
                snapshot.push_blur(self.shadow_radius as f64);
                snapshot.append_layout(layout, &self.shadow_color);
                snapshot.pop();
            } else {
                snapshot.append_layout(layout, &self.shadow_color);
            }
            snapshot.restore();
        }

        if !self.ring.is_empty() {
            let outline = gtk::Snapshot::new();
            outline.append_layout(layout, &self.outline);
            if let Some(outline) = outline.to_node() {
                for offset in &self.ring {
                    snapshot.save();
                    snapshot.translate(offset);
                    snapshot.append_node(&outline);
                    snapshot.restore();
                }
            }
        }

        snapshot.append_layout(layout, color);
    }
}

pub trait DanmakwSnapshotExt {
    fn render_danmakw(&self, renderer: &mut DanmakwRenderer, width: f32, height: f32);
}

impl DanmakwSnapshotExt for gtk::Snapshot {
    fn render_danmakw(&self, renderer: &mut DanmakwRenderer, width: f32, height: f32) {
        if renderer.screen_height != height {
            renderer.screen_height = height;
            renderer.recompute_max_rows();
        }

        let opacity = renderer.opacity;
        if opacity <= 0.0 {
            return;
        }

        for sd in renderer.scroll_danmaku.iter() {
            if let Some(visual) = &sd.visual {
                visual.append(self, sd.x, renderer.scrolled_top_y(sd.row), opacity);
            }
        }

        for cd in renderer.top_center_danmaku.iter() {
            if let Some(visual) = &cd.visual {
                let x = (width - cd.width) / 2.0;
                visual.append(self, x, renderer.top_center_y(cd.row), opacity);
            }
        }

        for cd in renderer.bottom_center_danmaku.iter() {
            if let Some(visual) = &cd.visual {
                let x = (width - cd.width) / 2.0;
                visual.append(self, x, renderer.bottom_center_y(cd.row, height), opacity);
            }
        }
    }
}
