use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::{
        HashSet,
        VecDeque,
    },
    rc::Rc,
    sync::Arc,
};

use anyhow::{
    Result,
    bail,
};
use gtk::{
    gdk,
    glib,
};
use mutsumi::MutsumiVideoScale;
use tracing::{
    info,
    warn,
};

use crate::{
    client::{
        jellyfin_client::JELLYFIN_CLIENT,
        structs::{
            EmbyThumbnailInfo,
            TrickplayInfo,
            TrickplayMap,
        },
    },
    utils::{
        spawn,
        spawn_tokio,
    },
};

const TARGET_TRICKPLAY_WIDTH: u32 = 320;
const MAX_CACHED_SHEETS: usize = 8;
const MAX_CACHED_EMBY_FRAMES: usize = 32;
const BIF_MAGIC: [u8; 8] = [0x89, 0x42, 0x49, 0x46, 0x0D, 0x0A, 0x1A, 0x0A];
const BIF_HEADER_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileCoord {
    pub sheet_index: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrickplaySpec {
    pub item_id: String,
    pub media_source_id: String,
    pub info: TrickplayInfo,
}

impl TrickplaySpec {
    pub fn from_map(item_id: String, media_source_id: &str, map: &TrickplayMap) -> Option<Self> {
        let (resolved_source_id, resolutions) = find_media_source_entry(map, media_source_id)?;
        let info = select_best_resolution(resolutions)?;
        Some(Self {
            item_id,
            media_source_id: resolved_source_id,
            info,
        })
    }

    pub fn tile_for_time(&self, time_secs: f64) -> Option<TileCoord> {
        let info = &self.info;
        if info.width == 0
            || info.height == 0
            || info.tile_width == 0
            || info.tile_height == 0
            || info.interval == 0
            || info.thumbnail_count == 0
        {
            return None;
        }

        let tiles_per_sheet = info.tile_width.checked_mul(info.tile_height)?;
        let time_ms = (time_secs.max(0.0) * 1000.0).floor() as u64;
        let max_index = u64::from(info.thumbnail_count - 1);
        let thumb_index = (time_ms / u64::from(info.interval)).min(max_index) as u32;

        let sheet_index = thumb_index / tiles_per_sheet;
        let local_index = thumb_index % tiles_per_sheet;
        let col = local_index % info.tile_width;
        let row = local_index / info.tile_width;

        Some(TileCoord {
            sheet_index,
            x: col * info.width,
            y: row * info.height,
            width: info.width,
            height: info.height,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BifFrame {
    timestamp_ms: u64,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
pub struct BifArchive {
    data: Arc<Vec<u8>>,
    frames: Vec<BifFrame>,
}

impl BifArchive {
    pub fn parse(data: Vec<u8>) -> Result<Self> {
        if data.len() < BIF_HEADER_LEN {
            bail!("BIF file is too small ({} bytes)", data.len());
        }
        if data[..8] != BIF_MAGIC {
            bail!("Invalid BIF magic header");
        }

        let image_count = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
        if image_count == 0 {
            bail!("BIF archive contains no images");
        }

        let raw_multiplier = u32::from_le_bytes(data[16..20].try_into().unwrap());
        let multiplier = if raw_multiplier == 0 {
            1000
        } else {
            raw_multiplier
        };

        let index_entries = image_count
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("BIF image count overflow"))?;
        let index_bytes = index_entries
            .checked_mul(8)
            .ok_or_else(|| anyhow::anyhow!("BIF index size overflow"))?;
        let index_end = BIF_HEADER_LEN
            .checked_add(index_bytes)
            .ok_or_else(|| anyhow::anyhow!("BIF index offset overflow"))?;

        if data.len() < index_end {
            bail!("BIF index table is truncated");
        }

        let mut frames = Vec::with_capacity(image_count);
        for i in 0..image_count {
            let entry_pos = BIF_HEADER_LEN + i * 8;
            let next_pos = entry_pos + 8;

            let timestamp = u32::from_le_bytes(data[entry_pos..entry_pos + 4].try_into().unwrap());
            let start =
                u32::from_le_bytes(data[entry_pos + 4..entry_pos + 8].try_into().unwrap()) as usize;
            let end =
                u32::from_le_bytes(data[next_pos + 4..next_pos + 8].try_into().unwrap()) as usize;

            if start < index_end || end < start || end > data.len() {
                bail!("BIF frame {i} has invalid byte range {start}..{end}");
            }

            frames.push(BifFrame {
                timestamp_ms: u64::from(timestamp) * u64::from(multiplier),
                start,
                end,
            });
        }

        Ok(Self {
            data: Arc::new(data),
            frames,
        })
    }

    pub fn frame_index_for_time(&self, time_secs: f64) -> Option<u32> {
        if self.frames.is_empty() {
            return None;
        }
        let target_ms = (time_secs.max(0.0) * 1000.0).floor() as u64;
        let pos = self
            .frames
            .partition_point(|frame| frame.timestamp_ms <= target_ms);
        let idx = pos.saturating_sub(1).min(self.frames.len() - 1);
        u32::try_from(idx).ok()
    }

    pub fn frame_bytes(&self, index: u32) -> Option<&[u8]> {
        let frame = self.frames.get(index as usize)?;
        self.data.get(frame.start..frame.end)
    }
}

#[derive(Clone)]
enum EmbyBifState {
    Unloaded,
    Loading,
    Loaded(Arc<BifArchive>),
    Unavailable,
}

#[derive(Clone)]
struct EmbyPreviewSpec {
    item_id: String,
    media_source_id: String,
    thumbnails: Vec<EmbyThumbnailInfo>,
    bif: EmbyBifState,
}

impl EmbyPreviewSpec {
    fn thumbnail_index_for_time(&self, time_secs: f64) -> Option<u32> {
        if self.thumbnails.is_empty() {
            return None;
        }
        let target_ticks = (time_secs.max(0.0) * 10_000_000.0).floor() as u64;
        let pos = self
            .thumbnails
            .partition_point(|thumb| thumb.position_ticks <= target_ticks);
        let idx = pos.saturating_sub(1).min(self.thumbnails.len() - 1);
        u32::try_from(idx).ok()
    }
}

#[derive(Clone)]
enum PreviewBackend {
    Jellyfin(TrickplaySpec),
    Emby(EmbyPreviewSpec),
}

fn normalize_guid(id: &str) -> String {
    id.chars()
        .filter(|ch| *ch != '-')
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn find_media_source_entry<'a>(
    map: &'a TrickplayMap, media_source_id: &str,
) -> Option<(String, &'a std::collections::HashMap<String, TrickplayInfo>)> {
    if let Some(entry) = map.get(media_source_id) {
        return Some((media_source_id.to_owned(), entry));
    }

    let normalized_target = normalize_guid(media_source_id);
    if let Some((key, entry)) = map
        .iter()
        .find(|(key, _)| normalize_guid(key) == normalized_target)
    {
        return Some((key.clone(), entry));
    }

    if map.len() == 1 {
        let (key, entry) = map.iter().next()?;
        return Some((key.clone(), entry));
    }

    None
}

fn select_best_resolution(
    resolutions: &std::collections::HashMap<String, TrickplayInfo>,
) -> Option<TrickplayInfo> {
    let valid: Vec<&TrickplayInfo> = resolutions
        .values()
        .filter(|info| {
            info.width > 0
                && info.height > 0
                && info.tile_width > 0
                && info.tile_height > 0
                && info.interval > 0
                && info.thumbnail_count > 0
        })
        .collect();

    valid
        .iter()
        .filter(|info| info.width >= TARGET_TRICKPLAY_WIDTH)
        .min_by_key(|info| info.width)
        .or_else(|| valid.iter().max_by_key(|info| info.width))
        .copied()
        .cloned()
}

fn emby_dimensions_from_aspect(aspect_ratio: Option<f64>) -> (u32, u32) {
    let aspect = aspect_ratio
        .filter(|ratio| ratio.is_finite() && *ratio > 0.1 && *ratio < 10.0)
        .unwrap_or(16.0 / 9.0);
    let height = (f64::from(TARGET_TRICKPLAY_WIDTH) / aspect)
        .round()
        .max(1.0) as u32;
    (TARGET_TRICKPLAY_WIDTH, height)
}

#[derive(Default)]
struct TrickplayState {
    generation: Cell<u64>,
    backend: RefCell<Option<PreviewBackend>>,
    textures: RefCell<VecDeque<(u32, gdk::Texture)>>,
    in_flight: RefCell<HashSet<u32>>,
    failed: RefCell<HashSet<u32>>,
}

impl TrickplayState {
    fn bump_generation(&self) -> u64 {
        let next = self.generation.get().wrapping_add(1);
        self.generation.set(next);
        next
    }

    fn clear_cache(&self) {
        self.backend.replace(None);
        self.textures.borrow_mut().clear();
        self.in_flight.borrow_mut().clear();
        self.failed.borrow_mut().clear();
    }

    fn get_cached_texture(&self, key: u32) -> Option<gdk::Texture> {
        let mut textures = self.textures.borrow_mut();
        let pos = textures.iter().position(|(idx, _)| *idx == key)?;
        let (idx, texture) = textures.remove(pos)?;
        textures.push_front((idx, texture.clone()));
        Some(texture)
    }

    fn insert_cached_texture(&self, key: u32, texture: gdk::Texture, max_entries: usize) {
        let mut textures = self.textures.borrow_mut();
        if let Some(pos) = textures.iter().position(|(idx, _)| *idx == key) {
            textures.remove(pos);
        }
        textures.push_front((key, texture));
        while textures.len() > max_entries {
            textures.pop_back();
        }
    }
}

#[derive(Clone, Default)]
pub struct TrickplayController {
    state: Rc<TrickplayState>,
}

impl TrickplayController {
    pub fn reset(&self, scale: &MutsumiVideoScale) {
        self.state.bump_generation();
        self.state.clear_cache();
        scale.clear_preview();
    }

    pub fn load(&self, item_id: String, media_source_id: String, scale: &MutsumiVideoScale) {
        let generation = self.state.bump_generation();
        self.state.clear_cache();
        scale.clear_preview();

        if JELLYFIN_CLIENT.is_jellyfin() {
            self.load_jellyfin(generation, item_id, media_source_id, scale);
        } else {
            self.load_emby(generation, item_id, media_source_id, scale);
        }
    }

    fn load_jellyfin(
        &self, generation: u64, item_id: String, media_source_id: String, scale: &MutsumiVideoScale,
    ) {
        let controller = self.clone();
        let request_item_id = item_id.clone();

        spawn(glib::clone!(
            #[weak]
            scale,
            async move {
                let trickplay = spawn_tokio(async move {
                    JELLYFIN_CLIENT.get_item_trickplay(&request_item_id).await
                })
                .await;

                if controller.state.generation.get() != generation {
                    return;
                }

                let Ok(Some(map)) = trickplay else {
                    return;
                };

                let Some(spec) = TrickplaySpec::from_map(item_id, &media_source_id, &map) else {
                    return;
                };

                scale.set_preview_dimensions(spec.info.width, spec.info.height);
                controller
                    .state
                    .backend
                    .replace(Some(PreviewBackend::Jellyfin(spec)));

                if let Some(hover_time) = scale.hover_time() {
                    controller.request_preview(hover_time, &scale);
                }
            }
        ));
    }

    fn load_emby(
        &self, generation: u64, item_id: String, media_source_id: String, scale: &MutsumiVideoScale,
    ) {
        let controller = self.clone();
        let request_item_id = item_id.clone();
        let request_media_source_id = media_source_id.clone();

        spawn(glib::clone!(
            #[weak]
            scale,
            async move {
                let thumbnail_set = spawn_tokio(async move {
                    JELLYFIN_CLIENT
                        .get_emby_thumbnail_set(
                            &request_item_id,
                            Some(&request_media_source_id),
                            Some(TARGET_TRICKPLAY_WIDTH),
                        )
                        .await
                })
                .await;

                if controller.state.generation.get() != generation {
                    return;
                }

                let Ok(mut set) = thumbnail_set else {
                    return;
                };

                if set.thumbnails.is_empty() {
                    info!(
                        item_id = %item_id,
                        media_source_id = %media_source_id,
                        "Emby ThumbnailSet is empty; preview thumbnails unavailable"
                    );
                    return;
                }

                set.thumbnails.sort_by_key(|thumb| thumb.position_ticks);
                let (width, height) = emby_dimensions_from_aspect(set.aspect_ratio);
                scale.set_preview_dimensions(width, height);

                controller
                    .state
                    .backend
                    .replace(Some(PreviewBackend::Emby(EmbyPreviewSpec {
                        item_id,
                        media_source_id,
                        thumbnails: set.thumbnails,
                        bif: EmbyBifState::Unloaded,
                    })));

                if let Some(hover_time) = scale.hover_time() {
                    controller.request_preview(hover_time, &scale);
                }
            }
        ));
    }

    pub fn request_preview(&self, time_secs: f64, scale: &MutsumiVideoScale) {
        let Some(backend) = self.state.backend.borrow().clone() else {
            return;
        };

        match backend {
            PreviewBackend::Jellyfin(spec) => self.request_jellyfin_preview(spec, time_secs, scale),
            PreviewBackend::Emby(spec) => self.request_emby_preview(spec, time_secs, scale),
        }
    }

    fn request_jellyfin_preview(
        &self, spec: TrickplaySpec, time_secs: f64, scale: &MutsumiVideoScale,
    ) {
        let Some(coord) = spec.tile_for_time(time_secs) else {
            return;
        };

        if let Some(texture) = self.state.get_cached_texture(coord.sheet_index) {
            scale.set_preview_tile(
                &texture,
                coord.x as f32,
                coord.y as f32,
                coord.width as f32,
                coord.height as f32,
            );
            return;
        }

        if self.state.failed.borrow().contains(&coord.sheet_index) {
            scale.set_preview_loading(false);
            return;
        }

        scale.set_preview_loading(true);

        if !self.state.in_flight.borrow_mut().insert(coord.sheet_index) {
            return;
        }

        let generation = self.state.generation.get();
        let sheet_index = coord.sheet_index;
        let width = spec.info.width;
        let item_id = spec.item_id;
        let media_source_id = spec.media_source_id;
        let controller = self.clone();

        spawn(glib::clone!(
            #[weak]
            scale,
            async move {
                let result = spawn_tokio(async move {
                    let bytes = JELLYFIN_CLIENT
                        .get_trickplay_tile(&item_id, width, sheet_index, Some(&media_source_id))
                        .await?;
                    decode_texture(bytes).await
                })
                .await;

                if controller.state.generation.get() != generation {
                    return;
                }

                controller.state.in_flight.borrow_mut().remove(&sheet_index);

                match result {
                    Ok(texture) => {
                        controller.state.insert_cached_texture(
                            sheet_index,
                            texture.clone(),
                            MAX_CACHED_SHEETS,
                        );

                        if let Some(hover_time) = scale.hover_time()
                            && let Some(PreviewBackend::Jellyfin(spec)) =
                                controller.state.backend.borrow().as_ref()
                            && let Some(current) = spec.tile_for_time(hover_time)
                            && current.sheet_index == sheet_index
                        {
                            scale.set_preview_tile(
                                &texture,
                                current.x as f32,
                                current.y as f32,
                                current.width as f32,
                                current.height as f32,
                            );
                        }
                    }
                    Err(error) => {
                        warn!(
                            sheet_index,
                            "Failed to fetch or decode trickplay tile sheet: {error}"
                        );
                        controller.state.failed.borrow_mut().insert(sheet_index);

                        if let Some(hover_time) = scale.hover_time()
                            && let Some(PreviewBackend::Jellyfin(spec)) =
                                controller.state.backend.borrow().as_ref()
                            && let Some(current) = spec.tile_for_time(hover_time)
                            && current.sheet_index == sheet_index
                        {
                            scale.set_preview_loading(false);
                        }
                    }
                }
            }
        ));
    }

    fn request_emby_preview(
        &self, spec: EmbyPreviewSpec, time_secs: f64, scale: &MutsumiVideoScale,
    ) {
        match spec.bif {
            EmbyBifState::Unloaded => {
                self.start_emby_bif_download(spec.item_id, spec.media_source_id, scale);
            }
            EmbyBifState::Loading => {
                scale.set_preview_loading(true);
            }
            EmbyBifState::Loaded(archive) => {
                self.request_emby_bif_frame(archive, time_secs, scale);
            }
            EmbyBifState::Unavailable => {
                self.request_emby_fallback_frame(spec, time_secs, scale);
            }
        }
    }

    fn start_emby_bif_download(
        &self, item_id: String, media_source_id: String, scale: &MutsumiVideoScale,
    ) {
        {
            let mut backend = self.state.backend.borrow_mut();
            let Some(PreviewBackend::Emby(spec)) = backend.as_mut() else {
                return;
            };
            spec.bif = EmbyBifState::Loading;
        }
        scale.set_preview_loading(true);

        let generation = self.state.generation.get();
        let controller = self.clone();

        spawn(glib::clone!(
            #[weak]
            scale,
            async move {
                let bif_result = spawn_tokio(async move {
                    let bytes = match JELLYFIN_CLIENT
                        .get_emby_bif(
                            &item_id,
                            Some(&media_source_id),
                            Some(TARGET_TRICKPLAY_WIDTH),
                        )
                        .await
                    {
                        Ok(bytes) => bytes,
                        Err(_) => {
                            JELLYFIN_CLIENT
                                .get_emby_bif(&item_id, Some(&media_source_id), None)
                                .await?
                        }
                    };
                    tokio::task::spawn_blocking(move || BifArchive::parse(bytes))
                        .await
                        .map_err(|e| anyhow::anyhow!("BIF parse task failed: {e}"))?
                })
                .await;

                if controller.state.generation.get() != generation {
                    return;
                }

                {
                    let mut backend = controller.state.backend.borrow_mut();
                    let Some(PreviewBackend::Emby(spec)) = backend.as_mut() else {
                        return;
                    };
                    match bif_result {
                        Ok(archive) => {
                            spec.bif = EmbyBifState::Loaded(Arc::new(archive));
                        }
                        Err(_) => {
                            spec.bif = EmbyBifState::Unavailable;
                        }
                    }
                }

                if let Some(hover_time) = scale.hover_time() {
                    controller.request_preview(hover_time, &scale);
                }
            }
        ));
    }

    fn request_emby_bif_frame(
        &self, archive: Arc<BifArchive>, time_secs: f64, scale: &MutsumiVideoScale,
    ) {
        let Some(frame_index) = archive.frame_index_for_time(time_secs) else {
            return;
        };

        if let Some(texture) = self.state.get_cached_texture(frame_index) {
            scale.set_preview_paintable(Some(&texture));
            return;
        }

        if self.state.failed.borrow().contains(&frame_index) {
            scale.set_preview_loading(false);
            return;
        }

        if !self.state.in_flight.borrow_mut().insert(frame_index) {
            return;
        }

        let generation = self.state.generation.get();
        let controller = self.clone();

        spawn(glib::clone!(
            #[weak]
            scale,
            async move {
                let result = spawn_tokio(async move {
                    tokio::task::spawn_blocking(move || {
                        let Some(bytes) = archive.frame_bytes(frame_index) else {
                            bail!("BIF frame {frame_index} out of range");
                        };
                        Ok(gdk::Texture::from_bytes(&glib::Bytes::from(bytes))?)
                    })
                    .await
                    .map_err(|e| anyhow::anyhow!("BIF decode task failed: {e}"))?
                })
                .await;

                if controller.state.generation.get() != generation {
                    return;
                }

                controller.state.in_flight.borrow_mut().remove(&frame_index);

                match result {
                    Ok(texture) => {
                        controller.state.insert_cached_texture(
                            frame_index,
                            texture.clone(),
                            MAX_CACHED_EMBY_FRAMES,
                        );

                        if let Some(hover_time) = scale.hover_time()
                            && let Some(PreviewBackend::Emby(spec)) =
                                controller.state.backend.borrow().as_ref()
                            && let EmbyBifState::Loaded(archive) = &spec.bif
                            && archive.frame_index_for_time(hover_time) == Some(frame_index)
                        {
                            scale.set_preview_paintable(Some(&texture));
                        }
                    }
                    Err(error) => {
                        warn!(frame_index, "Failed to decode Emby BIF frame: {error}");
                        controller.state.failed.borrow_mut().insert(frame_index);
                        scale.set_preview_loading(false);
                    }
                }
            }
        ));
    }

    fn request_emby_fallback_frame(
        &self, spec: EmbyPreviewSpec, time_secs: f64, scale: &MutsumiVideoScale,
    ) {
        let Some(frame_index) = spec.thumbnail_index_for_time(time_secs) else {
            return;
        };

        if let Some(texture) = self.state.get_cached_texture(frame_index) {
            scale.set_preview_paintable(Some(&texture));
            return;
        }

        if self.state.failed.borrow().contains(&frame_index) {
            scale.set_preview_loading(false);
            return;
        }

        scale.set_preview_loading(true);

        if !self.state.in_flight.borrow_mut().insert(frame_index) {
            return;
        }

        let Some(entry) = spec.thumbnails.get(frame_index as usize).cloned() else {
            self.state.in_flight.borrow_mut().remove(&frame_index);
            return;
        };

        let generation = self.state.generation.get();
        let item_id = spec.item_id;
        let media_source_id = spec.media_source_id;
        let controller = self.clone();

        spawn(glib::clone!(
            #[weak]
            scale,
            async move {
                let result = spawn_tokio(async move {
                    let bytes = JELLYFIN_CLIENT
                        .get_emby_thumbnail_image(
                            &item_id,
                            Some(&media_source_id),
                            entry.position_ticks,
                            entry.image_tag.as_deref(),
                            TARGET_TRICKPLAY_WIDTH,
                        )
                        .await?;
                    decode_texture(bytes).await
                })
                .await;

                if controller.state.generation.get() != generation {
                    return;
                }

                controller.state.in_flight.borrow_mut().remove(&frame_index);

                match result {
                    Ok(texture) => {
                        controller.state.insert_cached_texture(
                            frame_index,
                            texture.clone(),
                            MAX_CACHED_EMBY_FRAMES,
                        );

                        if let Some(hover_time) = scale.hover_time()
                            && let Some(PreviewBackend::Emby(spec)) =
                                controller.state.backend.borrow().as_ref()
                            && spec.thumbnail_index_for_time(hover_time) == Some(frame_index)
                        {
                            scale.set_preview_paintable(Some(&texture));
                        }
                    }
                    Err(error) => {
                        warn!(
                            frame_index,
                            "Failed to fetch or decode Emby thumbnail frame: {error}"
                        );
                        controller.state.failed.borrow_mut().insert(frame_index);

                        if let Some(hover_time) = scale.hover_time()
                            && let Some(PreviewBackend::Emby(spec)) =
                                controller.state.backend.borrow().as_ref()
                            && spec.thumbnail_index_for_time(hover_time) == Some(frame_index)
                        {
                            scale.set_preview_loading(false);
                        }
                    }
                }
            }
        ));
    }
}

async fn decode_texture(bytes: Vec<u8>) -> Result<gdk::Texture> {
    tokio::task::spawn_blocking(move || gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)))
        .await
        .map_err(|e| anyhow::anyhow!("Thumbnail decode task failed: {e}"))?
        .map_err(Into::into)
}
