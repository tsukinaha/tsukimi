use std::{
    borrow::Borrow,
    collections::HashMap,
    hash::{
        Hash,
        Hasher,
    },
    sync::Arc,
};

use super::*;
use pango::{
    Context,
    Layout,
};

const SCROLL_DURATION_MS: f32 = 10000.0;
const CENTER_DURATION_MS: f32 = 5000.0;
const RESET_DELTA_MS: f32 = 1000.0;
const SEEK_PREROLL_STEP_MS: f64 = 50.0;

const BAKE_BATCH_MIN: usize = 8;
const BAKE_MAX_WAIT_MS: f64 = 50.0;

const VISUAL_CACHE_MAX_ENTRIES: usize = 64;
const VISUAL_CACHE_MAX_ATLASES: usize = 6;
const VISUAL_CACHE_MAX_ATLAS_BYTES: usize = 16 * 1024 * 1024;
const VISUAL_CACHE_TTL_MS: f64 = 30_000.0;
const VISUAL_CACHE_PRUNE_INTERVAL_MS: f64 = 5_000.0;

struct CachedFont {
    context_family: Option<String>,
    font_desc: pango::FontDescription,
}

fn font_px_for(context: &Context, desc: &pango::FontDescription, font_size: f64) -> f64 {
    context
        .load_font(desc)
        .map(|font| font.describe_with_absolute_size().size() as f64 / pango::SCALE as f64)
        .unwrap_or(font_size * 96.0 / 72.0)
}

trait VisualCacheKeyRef {
    fn as_key(&self) -> (&str, Color);
}

#[derive(Clone)]
struct VisualCacheKey {
    text: Arc<str>,
    color: Color,
}

impl VisualCacheKeyRef for VisualCacheKey {
    fn as_key(&self) -> (&str, Color) {
        (&self.text, self.color)
    }
}

impl VisualCacheKeyRef for (&str, Color) {
    fn as_key(&self) -> (&str, Color) {
        (self.0, self.1)
    }
}

impl<'a> Borrow<dyn VisualCacheKeyRef + 'a> for VisualCacheKey {
    fn borrow(&self) -> &(dyn VisualCacheKeyRef + 'a) {
        self
    }
}

impl PartialEq for dyn VisualCacheKeyRef + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_key() == other.as_key()
    }
}

impl Eq for dyn VisualCacheKeyRef + '_ {}

impl Hash for dyn VisualCacheKeyRef + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl PartialEq for VisualCacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_key() == other.as_key()
    }
}

impl Eq for VisualCacheKey {}

impl Hash for VisualCacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

struct CachedVisual {
    text_width: f32,
    baked: Arc<Baked>,
    last_used_ms: f64,
}

#[derive(Default)]
struct VisualCache {
    entries: HashMap<VisualCacheKey, CachedVisual>,
    last_prune_ms: f64,
}

impl VisualCache {
    fn get(
        &mut self, text: &str, color: Color, scale: f64, now_ms: f64,
    ) -> Option<(f32, Arc<Baked>)> {
        let probe: &dyn VisualCacheKeyRef = &(text, color);
        let entry = self.entries.get_mut(probe)?;
        if entry.baked.scale() != scale {
            return None;
        }
        entry.last_used_ms = now_ms;
        Some((entry.text_width, entry.baked.clone()))
    }

    fn insert(&mut self, item: BakedCacheItem, now_ms: f64) {
        if self.entries.len() >= VISUAL_CACHE_MAX_ENTRIES {
            self.prune_expired(now_ms);
        }
        if self.entries.len() >= VISUAL_CACHE_MAX_ENTRIES
            && let Some(oldest_key) = self
                .entries
                .iter()
                .min_by(|a, b| a.1.last_used_ms.total_cmp(&b.1.last_used_ms))
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest_key);
        }
        self.entries.insert(
            VisualCacheKey {
                text: item.text,
                color: item.color,
            },
            CachedVisual {
                text_width: item.text_width,
                baked: item.baked,
                last_used_ms: now_ms,
            },
        );
        self.enforce_atlas_budget();
    }

    fn enforce_atlas_budget(&mut self) {
        loop {
            // (atlas_id, bytes, newest_used_ms)
            let mut atlases: Vec<(usize, usize, f64)> = Vec::new();
            let mut total_bytes = 0usize;

            for entry in self.entries.values() {
                let id = entry.baked.atlas_id();
                if let Some(slot) = atlases.iter_mut().find(|a| a.0 == id) {
                    slot.2 = slot.2.max(entry.last_used_ms);
                } else {
                    let bytes = entry.baked.atlas_bytes();
                    total_bytes = total_bytes.saturating_add(bytes);
                    atlases.push((id, bytes, entry.last_used_ms));
                }
            }

            if atlases.len() <= VISUAL_CACHE_MAX_ATLASES
                && total_bytes <= VISUAL_CACHE_MAX_ATLAS_BYTES
            {
                break;
            }
            if atlases.len() <= 1 {
                break;
            }

            let Some((victim_id, _, _)) = atlases.into_iter().min_by(|a, b| a.2.total_cmp(&b.2))
            else {
                break;
            };
            self.entries
                .retain(|_, entry| entry.baked.atlas_id() != victim_id);
        }
    }

    fn maybe_prune(&mut self, now_ms: f64) {
        if (now_ms - self.last_prune_ms).abs() < VISUAL_CACHE_PRUNE_INTERVAL_MS {
            return;
        }
        self.prune_expired(now_ms);
    }

    fn prune_expired(&mut self, now_ms: f64) {
        self.last_prune_ms = now_ms;
        self.entries
            .retain(|_, entry| (now_ms - entry.last_used_ms).abs() <= VISUAL_CACHE_TTL_MS);
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

struct CenterRowTracker {
    occupied: Vec<bool>,
    overlay_hint: usize,
}

impl CenterRowTracker {
    fn new(max_rows: usize) -> Self {
        Self {
            occupied: vec![false; max_rows],
            overlay_hint: 0,
        }
    }

    fn max_rows(&self) -> usize {
        self.occupied.len()
    }

    fn find_row(&mut self, allow_overlay: bool) -> Option<usize> {
        if let Some(row) = self.occupied.iter().position(|occ| !occ) {
            self.occupied[row] = true;
            return Some(row);
        }

        if allow_overlay && !self.occupied.is_empty() {
            let row = self.overlay_hint % self.occupied.len();
            self.overlay_hint = self.overlay_hint.wrapping_add(1);
            Some(row)
        } else {
            None
        }
    }

    fn release(&mut self, row: usize) {
        if let Some(occ) = self.occupied.get_mut(row) {
            *occ = false;
        }
    }

    fn resize(&mut self, size: usize) {
        self.occupied.resize(size, false);
    }

    fn clear(&mut self) {
        self.occupied.fill(false);
    }
}

pub struct DanmakwRenderer {
    pub danmaku_queue: DanmakuQueue,
    pub last_time: f64,

    pub paused: bool,

    pub scroll_danmaku: Vec<ScrollingDanmaku>,
    pub scroll_max_rows: usize,
    scroll_row_tails: Vec<Option<usize>>,

    pub top_center_danmaku: Vec<CenterDanmaku>,
    pub bottom_center_danmaku: Vec<CenterDanmaku>,

    pub line_height: f32,
    pub top_padding: f32,
    pub font_size: f64,
    pub font_name: Arc<str>,
    pub font_weight: pango::Weight,
    pub spacing_factor: f32,
    spacing: f32,
    pub outline_px: f64,
    pub shadow_offset: f64,
    pub shadow_radius: f64,
    pub opacity: f64,
    pub scale_factor: f64,

    pub gsk_renderer: Option<gtk::gsk::Renderer>,
    pub speed_factor: f64,
    pub screen_height: f32,
    intensity: Intensity,
    overlay_scroll_hint: usize,

    top_center_tracker: CenterRowTracker,
    bottom_center_tracker: CenterRowTracker,
    cached_font: Option<CachedFont>,
    cached_style: Option<Style>,
    scratch_layout: Option<Layout>,
    visual_cache: VisualCache,

    defer_visual: bool,
    defer_bake: bool,
    bake_deadline: Option<f64>,
}

impl Default for DanmakwRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl DanmakwRenderer {
    pub fn new() -> Self {
        let scroll_max_rows = 25;
        let font_size = 24.0_f64;
        let font_px_logical = font_size * (96.0 / 72.0);
        let spacing_factor = 1.5_f32;
        let line_height = font_px_logical as f32 * spacing_factor;
        let spacing = font_px_logical as f32;
        let top_padding = 10.0;

        Self {
            font_name: Arc::from(""),
            font_size,
            font_weight: pango::Weight::Normal,
            spacing_factor,
            spacing,
            outline_px: 1.0,
            shadow_offset: 1.0,
            shadow_radius: 0.0,
            opacity: 1.0,
            danmaku_queue: DanmakuQueue::new(),
            scroll_danmaku: Vec::new(),
            scroll_row_tails: vec![None; scroll_max_rows],
            top_center_danmaku: Vec::new(),
            bottom_center_danmaku: Vec::new(),
            scroll_max_rows,
            line_height,
            top_padding,
            scale_factor: 1.0,
            gsk_renderer: None,
            speed_factor: 1.0,
            top_center_tracker: CenterRowTracker::new(10),
            bottom_center_tracker: CenterRowTracker::new(10),
            paused: false,
            last_time: 0.0,
            screen_height: 0.0,
            intensity: Intensity::default(),
            overlay_scroll_hint: 0,
            cached_font: None,
            cached_style: None,
            scratch_layout: None,
            visual_cache: VisualCache::default(),
            defer_visual: false,
            defer_bake: false,
            bake_deadline: None,
        }
    }

    pub fn recompute_max_rows(&mut self) {
        if self.screen_height <= 0.0 || self.line_height <= 0.0 {
            return;
        }

        let total_rows = ((self.screen_height - self.top_padding) / self.line_height) as usize;
        let total_rows = total_rows.max(1);

        let scroll = ((total_rows as f32 * self.intensity.row_fraction()) as usize).max(1);
        let center = (scroll / 5).max(1);

        self.scroll_max_rows = scroll;
        self.scroll_row_tails.resize(scroll, None);
        self.top_center_tracker.resize(center);
        self.bottom_center_tracker.resize(center);
    }

    fn rebuild_scroll_row_tails(&mut self) {
        self.scroll_row_tails.fill(None);
        for (idx, d) in self.scroll_danmaku.iter().enumerate() {
            if let Some(slot) = self.scroll_row_tails.get_mut(d.row) {
                let replace = match *slot {
                    None => true,
                    Some(prev_idx) => d.x >= self.scroll_danmaku[prev_idx].x,
                };
                if replace {
                    *slot = Some(idx);
                }
            }
        }
    }

    fn effective_speed(&self) -> f32 {
        (self.speed_factor as f32).max(0.05)
    }

    fn has_any_free_scroll_edge(&self, width: f32) -> bool {
        if self.intensity.allows_overlay() {
            return true;
        }
        let spacing = self.spacing;
        for row in 0..self.scroll_max_rows {
            let Some(tail_idx) = self.scroll_row_tails.get(row).copied().flatten() else {
                return true;
            };
            let Some(last) = self.scroll_danmaku.get(tail_idx) else {
                return true;
            };
            if width > last.width + spacing + last.x {
                return true;
            }
        }
        false
    }

    fn scroll_row_is_free(
        &self, row: usize, width: f32, reach_edge_time: f32, spacing: f32, speed: f32,
    ) -> bool {
        let Some(tail_idx) = self.scroll_row_tails.get(row).copied().flatten() else {
            return true;
        };
        let Some(last) = self.scroll_danmaku.get(tail_idx) else {
            return true;
        };
        let leave_time = (last.x + last.width + spacing) / (last.velocity_x.abs() * speed);
        leave_time < reach_edge_time && width > last.width + spacing + last.x
    }

    fn find_scroll_row(
        &self, width: f32, reach_edge_time: f32, spacing: f32, speed: f32,
    ) -> Option<usize> {
        (0..self.scroll_max_rows)
            .find(|&row| self.scroll_row_is_free(row, width, reach_edge_time, spacing, speed))
    }

    fn pick_scroll_row(&mut self, width: f32, text_width: f32) -> Option<(usize, f32)> {
        if self.scroll_max_rows == 0 {
            return None;
        }
        let velocity_x = -(width + text_width) / SCROLL_DURATION_MS;
        let speed = self.effective_speed();
        let reach_edge_time = width / (velocity_x.abs() * speed);
        let spacing = self.spacing;

        let target_row =
            if let Some(row) = self.find_scroll_row(width, reach_edge_time, spacing, speed) {
                row
            } else if self.intensity.allows_overlay() {
                let row = self.overlay_scroll_hint % self.scroll_max_rows;
                self.overlay_scroll_hint = self.overlay_scroll_hint.wrapping_add(1);
                row
            } else {
                return None;
            };

        Some((target_row, velocity_x))
    }

    fn ensure_font_and_layout(&mut self, context: &Context) {
        let sys_desc = if self.font_name.is_empty() {
            context.font_description()
        } else {
            None
        };
        let sys_family = sys_desc.as_ref().and_then(|d| d.family());

        let font_stale = match &self.cached_font {
            None => true,
            Some(cached) => {
                self.font_name.is_empty()
                    && cached.context_family.as_deref() != sys_family.as_deref()
            }
        };

        if font_stale {
            let mut font_desc =
                sys_desc.unwrap_or_else(|| context.font_description().unwrap_or_default());
            if !self.font_name.is_empty() {
                font_desc.set_family(&self.font_name);
            }
            font_desc.set_weight(self.font_weight);
            font_desc.set_size((self.font_size * pango::SCALE as f64).round() as i32);

            let font_px = font_px_for(context, &font_desc, self.font_size);
            let line_height = font_px as f32 * self.spacing_factor;
            let spacing = font_px as f32;

            self.line_height = line_height;
            self.spacing = spacing;
            self.cached_font = Some(CachedFont {
                context_family: sys_family.map(|f| f.to_string()),
                font_desc,
            });
            self.visual_cache.clear();
            self.recompute_max_rows();

            if let Some(layout) = self.scratch_layout.as_ref()
                && let Some(cached) = self.cached_font.as_ref()
            {
                layout.set_font_description(Some(&cached.font_desc));
            }
        }

        let need_new_layout = self
            .scratch_layout
            .as_ref()
            .is_none_or(|layout| layout.context() != *context);
        if need_new_layout {
            let layout = Layout::new(context);
            if let Some(cached) = self.cached_font.as_ref() {
                layout.set_font_description(Some(&cached.font_desc));
            }
            self.scratch_layout = Some(layout);
        }
    }

    fn measure_text_width(&mut self, context: &Context, content: &str) -> f32 {
        self.ensure_font_and_layout(context);
        let layout = self.scratch_layout.as_ref().expect("initialized above");
        layout.set_text(content);
        layout.pixel_size().0 as f32
    }

    fn build_visual_from_scratch_layout(
        &mut self, content: &str, color: Color, text_width: f32,
    ) -> Option<DanmakuVisual> {
        if self.cached_style.is_none() {
            self.cached_style = Some(Style::new(
                self.outline_px,
                self.shadow_offset,
                self.shadow_radius,
            ));
        }
        let style = self.cached_style.as_ref().expect("initialized above");
        let layout = self.scratch_layout.as_ref().expect("initialized above");
        DanmakuVisual::new_with_style(
            style,
            layout,
            color,
            text_width,
            Some((Arc::from(content), color)),
        )
    }

    fn add_danmaku_ref(
        &mut self, context: &Context, screen_width: f32, content: &str, color: Color,
        mode: DanmakuMode, source_index: Option<usize>,
    ) -> bool {
        if content.is_empty() {
            return false;
        }

        self.ensure_font_and_layout(context);
        let now_ms = self.last_time;
        let scale = self.scale_factor;

        match mode {
            DanmakuMode::TopCenter => {
                let Some(target_row) = self
                    .top_center_tracker
                    .find_row(self.intensity.allows_overlay())
                else {
                    return false;
                };

                if self.defer_visual {
                    self.top_center_danmaku.push(CenterDanmaku {
                        visual: None,
                        source_index,
                        width: 0.0,
                        row: target_row,
                        remaining_time: CENTER_DURATION_MS,
                    });
                    return true;
                }

                let (text_width, visual) = if let Some((w, baked)) =
                    self.visual_cache.get(content, color, scale, now_ms)
                {
                    (w, DanmakuVisual::from_baked(baked, w))
                } else {
                    let w = self.measure_text_width(context, content);
                    let Some(v) = self.build_visual_from_scratch_layout(content, color, w) else {
                        self.top_center_tracker.release(target_row);
                        return false;
                    };
                    (w, v)
                };

                self.top_center_danmaku.push(CenterDanmaku {
                    visual: Some(visual),
                    source_index: None,
                    width: text_width,
                    row: target_row,
                    remaining_time: CENTER_DURATION_MS,
                });
                true
            }
            DanmakuMode::BottomCenter => {
                let Some(target_row) = self
                    .bottom_center_tracker
                    .find_row(self.intensity.allows_overlay())
                else {
                    return false;
                };

                if self.defer_visual {
                    self.bottom_center_danmaku.push(CenterDanmaku {
                        visual: None,
                        source_index,
                        width: 0.0,
                        row: target_row,
                        remaining_time: CENTER_DURATION_MS,
                    });
                    return true;
                }

                let (text_width, visual) = if let Some((w, baked)) =
                    self.visual_cache.get(content, color, scale, now_ms)
                {
                    (w, DanmakuVisual::from_baked(baked, w))
                } else {
                    let w = self.measure_text_width(context, content);
                    let Some(v) = self.build_visual_from_scratch_layout(content, color, w) else {
                        self.bottom_center_tracker.release(target_row);
                        return false;
                    };
                    (w, v)
                };

                self.bottom_center_danmaku.push(CenterDanmaku {
                    visual: Some(visual),
                    source_index: None,
                    width: text_width,
                    row: target_row,
                    remaining_time: CENTER_DURATION_MS,
                });
                true
            }
            DanmakuMode::Scroll => {
                if !self.has_any_free_scroll_edge(screen_width) {
                    return false;
                }

                let cached_hit = self.visual_cache.get(content, color, scale, now_ms);
                let text_width = match &cached_hit {
                    Some((w, _)) => *w,
                    None => self.measure_text_width(context, content),
                };

                let Some((target_row, velocity_x)) = self.pick_scroll_row(screen_width, text_width)
                else {
                    return false;
                };

                let visual = if self.defer_visual {
                    None
                } else if let Some((_, baked)) = cached_hit {
                    Some(DanmakuVisual::from_baked(baked, text_width))
                } else {
                    let Some(v) = self.build_visual_from_scratch_layout(content, color, text_width)
                    else {
                        return false;
                    };
                    Some(v)
                };

                let idx = self.scroll_danmaku.len();
                self.scroll_danmaku.push(ScrollingDanmaku {
                    visual,
                    source_index: if self.defer_visual {
                        source_index
                    } else {
                        None
                    },
                    x: screen_width,
                    row: target_row,
                    velocity_x,
                    width: text_width,
                });
                if let Some(slot) = self.scroll_row_tails.get_mut(target_row) {
                    *slot = Some(idx);
                }
                true
            }
        }
    }

    pub fn rebuild_visible_state_at(
        &mut self, context: &Context, screen_width: f32, time_milis: f64,
    ) {
        let scroll_duration =
            (SCROLL_DURATION_MS as f64 / self.speed_factor.max(0.1)).min(60_000.0);
        let preroll_ms = scroll_duration.max(CENTER_DURATION_MS as f64);
        let start_time = (time_milis - preroll_ms).max(0.0);

        self.clear_danmaku();
        self.danmaku_queue.reset_time(start_time);
        self.last_time = start_time;

        // Phase 1: simulate physics & row allocation without constructing RenderNodes.
        self.defer_visual = true;
        self.defer_bake = true;
        let mut simulated_time = start_time;
        while simulated_time + SEEK_PREROLL_STEP_MS < time_milis {
            simulated_time += SEEK_PREROLL_STEP_MS;
            self.update(context, screen_width, simulated_time);
        }
        self.update(context, screen_width, time_milis);
        self.defer_visual = false;
        self.defer_bake = false;

        // Phase 2: materialize visuals ONLY for surviving on-screen danmaku.
        self.materialize_deferred_visuals(context, time_milis);
        self.bake_pending(time_milis, true);
    }

    fn materialize_deferred_visuals(&mut self, context: &Context, now_ms: f64) {
        self.ensure_font_and_layout(context);
        let scale = self.scale_factor;
        let queue = std::mem::take(&mut self.danmaku_queue);

        let mut scroll = std::mem::take(&mut self.scroll_danmaku);
        for sd in &mut scroll {
            if sd.visual.is_none()
                && let Some(idx) = sd.source_index.take()
                && let Some(d) = queue.get(idx)
            {
                if let Some((_, baked)) = self.visual_cache.get(&d.content, d.color, scale, now_ms)
                {
                    sd.visual = Some(DanmakuVisual::from_baked(baked, sd.width));
                } else {
                    let w = self.measure_text_width(context, &d.content);
                    sd.width = w;
                    sd.visual = self.build_visual_from_scratch_layout(&d.content, d.color, w);
                }
            }
        }
        self.scroll_danmaku = scroll;

        let mut top = std::mem::take(&mut self.top_center_danmaku);
        for cd in &mut top {
            if cd.visual.is_none()
                && let Some(idx) = cd.source_index.take()
                && let Some(d) = queue.get(idx)
            {
                if let Some((w, baked)) = self.visual_cache.get(&d.content, d.color, scale, now_ms)
                {
                    cd.width = w;
                    cd.visual = Some(DanmakuVisual::from_baked(baked, w));
                } else {
                    let w = self.measure_text_width(context, &d.content);
                    cd.width = w;
                    cd.visual = self.build_visual_from_scratch_layout(&d.content, d.color, w);
                }
            }
        }
        self.top_center_danmaku = top;

        let mut bottom = std::mem::take(&mut self.bottom_center_danmaku);
        for cd in &mut bottom {
            if cd.visual.is_none()
                && let Some(idx) = cd.source_index.take()
                && let Some(d) = queue.get(idx)
            {
                if let Some((w, baked)) = self.visual_cache.get(&d.content, d.color, scale, now_ms)
                {
                    cd.width = w;
                    cd.visual = Some(DanmakuVisual::from_baked(baked, w));
                } else {
                    let w = self.measure_text_width(context, &d.content);
                    cd.width = w;
                    cd.visual = self.build_visual_from_scratch_layout(&d.content, d.color, w);
                }
            }
        }
        self.bottom_center_danmaku = bottom;

        self.danmaku_queue = queue;
    }

    fn bake_pending(&mut self, now: f64, force: bool) -> bool {
        if self.defer_bake || self.gsk_renderer.is_none() {
            return false;
        }
        let scale = self.scale_factor;

        let waiting = self
            .scroll_danmaku
            .iter()
            .filter(|d| d.visual.as_ref().is_some_and(|v| v.needs_bake(scale)))
            .count()
            + self
                .top_center_danmaku
                .iter()
                .filter(|d| d.visual.as_ref().is_some_and(|v| v.needs_bake(scale)))
                .count()
            + self
                .bottom_center_danmaku
                .iter()
                .filter(|d| d.visual.as_ref().is_some_and(|v| v.needs_bake(scale)))
                .count();

        if waiting == 0 {
            self.bake_deadline = None;
            return false;
        }
        let deadline = *self.bake_deadline.get_or_insert(now + BAKE_MAX_WAIT_MS);
        if !force && waiting < BAKE_BATCH_MIN && now < deadline {
            return false;
        }
        self.bake_deadline = None;

        let gsk_renderer = self.gsk_renderer.clone().expect("checked above");
        let (scroll, top, bottom) = (
            &mut self.scroll_danmaku,
            &mut self.top_center_danmaku,
            &mut self.bottom_center_danmaku,
        );
        let mut pending: Vec<&mut DanmakuVisual> = scroll
            .iter_mut()
            .filter_map(|d| d.visual.as_mut())
            .chain(top.iter_mut().filter_map(|d| d.visual.as_mut()))
            .chain(bottom.iter_mut().filter_map(|d| d.visual.as_mut()))
            .filter(|v| v.needs_bake(scale))
            .collect();

        if pending.is_empty() {
            return false;
        }

        let newly_cached = crate::bake_batch(&gsk_renderer, scale, &mut pending);
        for item in newly_cached {
            self.visual_cache.insert(item, now);
        }
        true
    }

    pub fn update(&mut self, context: &Context, screen_width: f32, time_milis: f64) -> bool {
        let delta_time = (time_milis - self.last_time) as f32;
        self.last_time = time_milis;

        if !self.defer_bake {
            self.visual_cache.maybe_prune(time_milis);
        }

        if delta_time.abs() > RESET_DELTA_MS {
            self.danmaku_queue.reset_time(time_milis);
            return false;
        }

        let had_scroll = !self.scroll_danmaku.is_empty();
        let mut changed = false;

        let mut danmaku_queue = std::mem::take(&mut self.danmaku_queue);
        let range = danmaku_queue.pop_to_time_range(time_milis);
        for idx in range {
            if let Some(d) = danmaku_queue.get(idx)
                && self.add_danmaku_ref(
                    context,
                    screen_width,
                    &d.content,
                    d.color,
                    d.mode,
                    Some(idx),
                )
            {
                changed = true;
            }
        }
        self.danmaku_queue = danmaku_queue;

        let speed = self.effective_speed();
        for text in self.scroll_danmaku.iter_mut() {
            text.x += text.velocity_x * delta_time * speed;
        }

        let before_scroll = self.scroll_danmaku.len();
        self.scroll_danmaku.retain(|text| text.x + text.width > 0.0);
        if self.scroll_danmaku.len() != before_scroll {
            self.rebuild_scroll_row_tails();
            changed = true;
        }

        let (top_danmaku, top_tracker) =
            (&mut self.top_center_danmaku, &mut self.top_center_tracker);
        let before_top = top_danmaku.len();
        for text in top_danmaku.iter_mut() {
            text.remaining_time -= delta_time;
        }
        top_danmaku.retain(|text| {
            if text.remaining_time <= 0.0 {
                top_tracker.release(text.row);
                false
            } else {
                true
            }
        });
        if top_danmaku.len() != before_top {
            changed = true;
        }

        let (bottom_danmaku, bottom_tracker) = (
            &mut self.bottom_center_danmaku,
            &mut self.bottom_center_tracker,
        );
        let before_bottom = bottom_danmaku.len();
        for text in bottom_danmaku.iter_mut() {
            text.remaining_time -= delta_time;
        }
        bottom_danmaku.retain(|text| {
            if text.remaining_time <= 0.0 {
                bottom_tracker.release(text.row);
                false
            } else {
                true
            }
        });
        if bottom_danmaku.len() != before_bottom {
            changed = true;
        }

        if self.bake_pending(time_milis, false) {
            changed = true;
        }

        had_scroll || !self.scroll_danmaku.is_empty() || changed
    }

    pub fn add_danmaku(&mut self, context: &Context, screen_width: f32, danmaku: Danmaku) {
        self.add_danmaku_ref(
            context,
            screen_width,
            &danmaku.content,
            danmaku.color,
            danmaku.mode,
            None,
        );
        self.bake_pending(self.last_time, false);
    }

    pub fn clear_danmaku(&mut self) {
        self.scroll_danmaku.clear();
        self.scroll_row_tails.fill(None);
        self.top_center_danmaku.clear();
        self.bottom_center_danmaku.clear();
        self.top_center_tracker.clear();
        self.bottom_center_tracker.clear();
        self.bake_deadline = None;
    }

    pub fn scrolled_top_y(&self, row: usize) -> f32 {
        self.top_padding + row as f32 * self.line_height
    }

    pub fn top_center_y(&self, row: usize) -> f32 {
        self.top_padding + row as f32 * self.line_height
    }

    pub fn bottom_center_y(&self, row: usize, screen_height: f32) -> f32 {
        screen_height - self.top_padding - (row + 1) as f32 * self.line_height
    }

    pub fn set_font_family(&mut self, family: &str) {
        self.font_name = Arc::from(family.trim());
        self.cached_font = None;
        self.visual_cache.clear();
    }

    pub fn set_font_size(&mut self, size: f64) {
        self.font_size = size;
        self.cached_font = None;
        self.visual_cache.clear();
    }

    pub fn set_font_weight_index(&mut self, index: u32) {
        self.font_weight = Self::pango_weight_from_index(index);
        self.cached_font = None;
        self.visual_cache.clear();
    }

    pub fn set_spacing_factor(&mut self, spacing_factor: f32) {
        self.spacing_factor = spacing_factor;
        self.cached_font = None;
    }

    pub fn set_outline_px(&mut self, outline_px: f64) {
        self.outline_px = outline_px;
        self.cached_style = None;
        self.visual_cache.clear();
    }

    pub fn set_shadow_offset(&mut self, shadow_offset: f64) {
        self.shadow_offset = shadow_offset;
        self.cached_style = None;
        self.visual_cache.clear();
    }

    pub fn set_shadow_radius(&mut self, shadow_radius: f64) {
        self.shadow_radius = shadow_radius.max(0.0);
        self.cached_style = None;
        self.visual_cache.clear();
    }

    pub fn set_scale_factor(&mut self, scale_factor: f64) {
        let scale_factor = scale_factor.max(0.5);
        if (self.scale_factor - scale_factor).abs() > f64::EPSILON {
            self.scale_factor = scale_factor;
            self.visual_cache.clear();
        }
    }

    fn pango_weight_from_index(index: u32) -> pango::Weight {
        match index {
            0 => pango::Weight::Thin,
            1 => pango::Weight::Ultralight,
            2 => pango::Weight::Light,
            3 => pango::Weight::Semilight,
            4 => pango::Weight::Book,
            5 => pango::Weight::Normal,
            6 => pango::Weight::Medium,
            7 => pango::Weight::Semibold,
            8 => pango::Weight::Bold,
            9 => pango::Weight::Ultrabold,
            10 => pango::Weight::Heavy,
            11 => pango::Weight::Ultraheavy,
            _ => pango::Weight::Normal,
        }
    }

    pub fn intensity(&self) -> Intensity {
        self.intensity
    }

    pub fn set_intensity(&mut self, intensity: Intensity) {
        self.intensity = intensity;
        self.recompute_max_rows();
    }

    pub fn top_center_max_rows(&self) -> usize {
        self.top_center_tracker.max_rows()
    }

    pub fn bottom_center_max_rows(&self) -> usize {
        self.bottom_center_tracker.max_rows()
    }
}
