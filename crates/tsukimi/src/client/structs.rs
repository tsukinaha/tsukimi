use chrono::{
    DateTime,
    Utc,
};
use derive_builder::Builder;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::HashMap,
    fmt,
};

#[derive(Serialize, Deserialize, Clone)]
pub struct Policy {
    #[serde(rename = "IsAdministrator")]
    pub is_administrator: bool,
}

// media info
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MediaStream {
    #[serde(rename = "DisplayTitle")]
    pub display_title: Option<String>,
    #[serde(rename = "Type")]
    pub stream_type: String,
    #[serde(rename = "DeliveryUrl")]
    pub delivery_url: Option<String>,
    #[serde(rename = "Language")]
    pub language: Option<String>,
    #[serde(rename = "IsExternal")]
    pub is_external: bool,
    #[serde(rename = "Title")]
    pub title: Option<String>,
    #[serde(rename = "DisplayLanguage")]
    pub display_language: Option<String>,
    #[serde(rename = "Codec")]
    pub codec: Option<String>,
    #[serde(rename = "BitRate")]
    pub bit_rate: Option<u64>,
    #[serde(rename = "BitDepth")]
    pub bit_depth: Option<u64>,
    #[serde(rename = "AverageFrameRate")]
    pub average_frame_rate: Option<f64>,
    #[serde(rename = "Height")]
    pub height: Option<u64>,
    #[serde(rename = "Width")]
    pub width: Option<u64>,
    #[serde(rename = "PixelFormat")]
    pub pixel_format: Option<String>,
    #[serde(rename = "ColorSpace")]
    pub color_space: Option<String>,
    #[serde(rename = "SampleRate")]
    pub sample_rate: Option<u64>,
    #[serde(rename = "Channels")]
    pub channels: Option<u64>,
    #[serde(rename = "ChannelLayout")]
    pub channel_layout: Option<String>,
    #[serde(rename = "Index")]
    pub index: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MediaSource {
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "Size")]
    pub size: Option<u64>,
    #[serde(rename = "Path")]
    pub path: Option<String>,
    #[serde(rename = "RunTimeTicks")]
    pub run_time_ticks: Option<u64>,
    #[serde(rename = "Bitrate")]
    pub bit_rate: Option<u64>,
    #[serde(rename = "Container")]
    pub container: Option<String>,
    #[serde(rename = "DirectStreamUrl")]
    pub direct_stream_url: Option<String>,
    #[serde(rename = "TranscodingUrl")]
    pub transcoding_url: Option<String>,
    #[serde(rename = "LiveStreamId")]
    pub live_stream_id: Option<String>,
    #[serde(rename = "MediaStreams")]
    pub media_streams: Vec<MediaStream>,
    #[serde(rename = "ItemId")]
    pub item_id: Option<String>,

    // jellyfin
    #[serde(rename = "ETag")]
    pub etag: Option<String>,
}

impl MediaSource {
    pub fn subtitle_stream(&self, index: i64) -> Option<&MediaStream> {
        self.media_streams
            .iter()
            .find(|stream| stream.stream_type == "Subtitle" && stream.index == index)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Media {
    #[serde(rename = "MediaSources")]
    pub media_sources: Vec<MediaSource>,
    #[serde(rename = "PlaySessionId")]
    pub play_session_id: Option<String>,
}

impl Media {
    pub fn media_source(&self, id: &str) -> Option<&MediaSource> {
        self.media_sources.iter().find(|source| source.id == id)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MediaSegmentList {
    #[serde(rename = "Items")]
    pub items: Vec<MediaSegment>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MediaSegment {
    #[serde(rename = "Type")]
    pub segment_type: MediaSegmentType,
    #[serde(rename = "StartTicks")]
    pub start_ticks: i64,
    #[serde(rename = "EndTicks")]
    pub end_ticks: i64,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaSegmentType {
    Unknown,
    Commercial,
    Preview,
    Recap,
    Outro,
    Intro,
    #[serde(other)]
    Other,
}

impl MediaSegment {
    pub fn start_seconds(&self) -> f64 {
        self.start_ticks as f64 / 10_000_000.0
    }

    pub fn end_seconds(&self) -> f64 {
        self.end_ticks as f64 / 10_000_000.0
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TrickplayInfo {
    #[serde(rename = "Width")]
    pub width: u32,
    #[serde(rename = "Height")]
    pub height: u32,
    #[serde(rename = "TileWidth")]
    pub tile_width: u32,
    #[serde(rename = "TileHeight")]
    pub tile_height: u32,
    #[serde(rename = "ThumbnailCount")]
    pub thumbnail_count: u32,
    #[serde(rename = "Interval")]
    pub interval: u32,
    #[serde(rename = "Bandwidth", default)]
    pub bandwidth: u32,
}

/// Nested Trickplay metadata map from Jellyfin's `BaseItemDto.Trickplay`:
/// `mediaSourceId -> thumbnailWidth -> TrickplayInfo`.
pub type TrickplayMap = HashMap<String, HashMap<String, TrickplayInfo>>;

#[derive(Deserialize, Debug, Clone, Default)]
pub struct ItemTrickplay {
    #[serde(rename = "Trickplay")]
    pub trickplay: Option<TrickplayMap>,
}

#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
pub struct EmbyThumbnailSet {
    #[serde(rename = "AspectRatio", default)]
    pub aspect_ratio: Option<f64>,
    #[serde(rename = "Thumbnails", default)]
    pub thumbnails: Vec<EmbyThumbnailInfo>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EmbyThumbnailInfo {
    #[serde(rename = "PositionTicks")]
    pub position_ticks: u64,
    #[serde(rename = "ImageTag", default)]
    pub image_tag: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LiveMedia {
    #[serde(rename = "MediaSources")]
    pub media_sources: Vec<LiveMediaSource>,
    #[serde(rename = "PlaySessionId")]
    pub play_session_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LiveMediaSource {
    #[serde(rename = "TranscodingUrl")]
    pub transcoding_url: Option<String>,
    #[serde(rename = "Id")]
    pub id: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ProviderIds {
    #[serde(rename = "Tmdb")]
    pub tmdb: Option<String>,
    #[serde(rename = "Imdb")]
    pub imdb: Option<String>,
    #[serde(rename = "Tvdb")]
    pub tvdb: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct People {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "Role")]
    pub role: Option<String>,
    #[serde(rename = "Type")]
    pub people_type: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ImageItem {
    #[serde(rename = "Filename")]
    pub filename: Option<String>,
    #[serde(rename = "Height")]
    pub height: Option<u32>,
    #[serde(rename = "Width")]
    pub width: Option<u32>,
    #[serde(rename = "ImageType")]
    pub image_type: String,
    #[serde(rename = "Size")]
    pub size: Option<u64>,
    #[serde(rename = "ImageIndex")]
    pub image_index: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SGTitem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Id")]
    pub id: IdType,
}

// in jellyfin, Studio/Genres/Tags Id is String.
#[derive(Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum IdType {
    String(String),
    Int(i32),
}

impl Default for IdType {
    fn default() -> Self {
        IdType::String(String::default())
    }
}

impl fmt::Display for IdType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdType::String(s) => write!(f, "{s}"),
            IdType::Int(i) => write!(f, "{i}"),
        }
    }
}

#[derive(Default, Hash, Eq, PartialEq, Clone, Copy, glib::Enum, Debug)]
#[repr(u32)]
#[enum_type(name = "SongWidgetView")]
pub enum SongWidgetView {
    #[default]
    MusicAlbumItem,
    PlaylistItem,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Urls {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Url")]
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Resume {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Type")]
    pub resume_type: String,
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "SeriesId")]
    pub series_id: Option<String>,
    #[serde(rename = "IndexNumber")]
    pub index_number: Option<u32>,
    #[serde(rename = "ParentIndexNumber")]
    pub parent_index_number: Option<u32>,
    #[serde(rename = "ParentThumbItemId")]
    pub parent_thumb_item_id: Option<String>,
    #[serde(rename = "SeriesName")]
    pub series_name: Option<String>,
    #[serde(rename = "UserData")]
    pub user_data: Option<UserData>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct UserData {
    #[serde(rename = "PlayedPercentage")]
    pub played_percentage: Option<f64>,
    #[serde(rename = "PlaybackPositionTicks")]
    pub playback_position_ticks: Option<u64>,
    #[serde(rename = "LastPlayedDate")]
    pub last_played_date: Option<DateTime<Utc>>,
    #[serde(rename = "Played")]
    pub played: bool,
    #[serde(rename = "UnplayedItemCount")]
    pub unplayed_item_count: Option<u32>,
    #[serde(rename = "IsFavorite")]
    pub is_favorite: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct View {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "CollectionType")]
    pub collection_type: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SimpleListItem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "UserData")]
    pub user_data: Option<UserData>,
    #[serde(rename = "ProductionYear")]
    pub production_year: Option<u32>,
    #[serde(rename = "IndexNumber")]
    pub index_number: Option<u32>,
    #[serde(rename = "ParentIndexNumber")]
    pub parent_index_number: Option<u32>,
    #[serde(rename = "SeriesName")]
    pub series_name: Option<String>,
    #[serde(rename = "SeasonName")]
    pub season_name: Option<String>,
    #[serde(rename = "ParentBackdropItemId")]
    pub parent_backdrop_item_id: Option<String>,
    #[serde(rename = "ParentBackdropImageTags")]
    pub parent_backdrop_image_tags: Option<Vec<String>>,
    #[serde(rename = "ParentLogoItemId")]
    pub parent_logo_item_id: Option<String>,
    #[serde(rename = "ParentLogoImageTag")]
    pub parent_logo_image_tag: Option<String>,
    #[serde(rename = "ParentThumbItemId")]
    pub parent_thumb_item_id: Option<String>,
    #[serde(rename = "ParentThumbImageTag")]
    pub parent_thumb_image_tag: Option<String>,
    #[serde(rename = "PlayedPercentage")]
    pub played_percentage: Option<f64>,
    #[serde(rename = "ImageUrl")]
    pub image_url: Option<String>,
    #[serde(rename = "ImageTags")]
    pub image_tags: Option<ImageTags>,
    #[serde(rename = "SeriesId")]
    pub series_id: Option<String>,
    #[serde(rename = "SeasonId")]
    pub season_id: Option<String>,
    #[serde(rename = "AlbumArtists")]
    pub album_artists: Option<Vec<View>>,
    #[serde(rename = "Artists")]
    pub artists: Option<Vec<String>>,
    #[serde(rename = "AlbumId")]
    pub album_id: Option<String>,
    #[serde(rename = "AlbumPrimaryImageTag")]
    pub album_primary_image_tag: Option<String>,
    #[serde(rename = "Role")]
    pub role: Option<String>,
    #[serde(rename = "RunTimeTicks")]
    pub run_time_ticks: Option<u64>,
    #[serde(rename = "PrimaryImageItemId")]
    pub primary_image_item_id: Option<String>,
    #[serde(rename = "PrimaryImageTag")]
    pub primary_image_tag: Option<String>,
    #[serde(rename = "ParentPrimaryImageItemId")]
    pub parent_primary_image_item_id: Option<String>,
    #[serde(rename = "ParentPrimaryImageTag")]
    pub parent_primary_image_tag: Option<String>,
    #[serde(rename = "SeriesPrimaryImageTag")]
    pub series_primary_image_tag: Option<String>,
    #[serde(rename = "SeriesThumbImageTag")]
    pub series_thumb_image_tag: Option<String>,
    #[serde(rename = "ChildCount")]
    pub child_count: Option<u32>,
    #[serde(rename = "BackdropImageTags")]
    pub backdrop_image_tags: Option<Vec<String>>,
    #[serde(rename = "PrimaryImageAspectRatio")]
    pub primary_image_aspect_ratio: Option<f64>,
    #[serde(rename = "CommunityRating")]
    pub community_rating: Option<f32>,
    #[serde(rename = "CollectionType")]
    pub collection_type: Option<String>,
    #[serde(rename = "Overview")]
    pub overview: Option<String>,
    #[serde(rename = "CurrentProgram")]
    pub current_program: Option<CurrentProgram>,
    #[serde(rename = "Status")]
    pub status: Option<String>,
    #[serde(rename = "EndDate")]
    pub end_date: Option<DateTime<Utc>>,
    #[serde(rename = "PremiereDate")]
    pub premiere_date: Option<DateTime<Utc>>,
    #[serde(rename = "Taglines")]
    pub taglines: Option<Vec<String>>,
    #[serde(rename = "DateCreated")]
    pub date_created: Option<DateTime<Utc>>,
    #[serde(rename = "Type")]
    pub item_type: String,
    #[serde(rename = "ExternalUrls")]
    pub external_urls: Option<Vec<Urls>>,
    #[serde(rename = "People")]
    pub people: Option<Vec<SimpleListItem>>,
    #[serde(rename = "Studios")]
    pub studios: Option<Vec<SGTitem>>,
    #[serde(rename = "GenreItems")]
    pub genres: Option<Vec<SGTitem>>,
    #[serde(rename = "TagItems")]
    pub tags: Option<Vec<SGTitem>>,
    #[serde(rename = "OfficialRating")]
    pub official_rating: Option<String>,
    #[serde(rename = "AlbumArtist")]
    pub album_artist: Option<String>,
    #[serde(rename = "MediaSources")]
    pub media_sources: Option<Vec<MediaSource>>,
    #[serde(rename = "PlaySessionId")]
    pub play_session_id: Option<String>,
    #[serde(rename = "OriginalTitle")]
    pub original_title: Option<String>,
    #[serde(rename = "SortName")]
    pub sort_name: Option<String>,
    #[serde(rename = "ProviderIds")]
    pub provider_ids: Option<ProviderIds>,
    #[serde(rename = "Path")]
    pub path: Option<String>,
    #[serde(rename = "Album")]
    pub album: Option<String>,
    #[serde(rename = "LockData")]
    pub lock_data: Option<bool>,
    #[serde(rename = "PartCount")]
    pub part_count: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct CurrentProgram {
    #[serde(rename = "Name")]
    pub name: Option<String>,
    #[serde(rename = "EndDate")]
    pub end_date: Option<DateTime<Utc>>,
    #[serde(rename = "StartDate")]
    pub start_date: Option<DateTime<Utc>>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ImageTags {
    #[serde(rename = "Primary")]
    pub primary: Option<String>,
    #[serde(rename = "Thumb")]
    pub thumb: Option<String>,
    #[serde(rename = "Banner")]
    pub banner: Option<String>,
    #[serde(rename = "Logo")]
    pub logo: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct List {
    #[serde(rename = "TotalRecordCount")]
    pub total_record_count: u32,
    #[serde(rename = "Items")]
    pub items: Vec<SimpleListItem>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ExternalIdInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "UrlFormatString")]
    pub url_format_string: Option<String>,
    #[serde(rename = "IsSupportedAsIdentifier")]
    pub is_supported_as_identifier: Option<bool>,
    #[serde(rename = "Website")]
    pub website: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct RemoteSearchInfo {
    #[serde(rename = "ItemId")]
    pub item_id: String,
    #[serde(rename = "SearchInfo")]
    pub search_info: SearchInfo,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SearchInfo {
    #[serde(rename = "Name")]
    pub name: Option<String>,
    #[serde(rename = "Year")]
    pub year: Option<u32>,
    #[serde(rename = "ProviderIds")]
    pub provider_ids: HashMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SearchProviderId {
    #[serde(rename = "MusicBrainzAlbum")]
    pub music_brainz_album: Option<String>,
    #[serde(rename = "MusicBrainzAlbumArtist")]
    pub music_brainz_album_artist: Option<String>,
    #[serde(rename = "MusicBrainzReleaseGroup")]
    pub music_brainz_release_group: Option<String>,
    #[serde(rename = "Tmdb")]
    pub tmdb: Option<String>,
    #[serde(rename = "Tvdb")]
    pub tvdb: Option<String>,
    #[serde(rename = "IMDB")]
    pub imdb: Option<String>,
    #[serde(rename = "Zap2It")]
    pub zap2it: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct RemoteSearchResult {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "ProductionYear")]
    pub production_year: Option<u32>,
    #[serde(rename = "ImageUrl")]
    pub image_url: Option<String>,
    #[serde(rename = "SearchProviderName")]
    pub search_provider_name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ServerInfo {
    #[serde(rename = "ServerName")]
    pub server_name: String,
    #[serde(rename = "Version")]
    pub version: String,
    #[serde(rename = "LocalAddress")]
    pub local_address: String,
    #[serde(rename = "WanAddress")]
    pub wan_address: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct PublicServerInfo {
    #[serde(rename = "ServerName")]
    pub server_name: String,
    #[serde(rename = "Version")]
    pub version: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ActivityLog {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Date")]
    pub date: DateTime<Utc>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ScheduledTask {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "State")]
    pub state: String,
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "LastExecutionResult")]
    pub last_execution_result: Option<LastExecutionResult>,
    #[serde(rename = "Description")]
    pub description: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct LastExecutionResult {
    #[serde(rename = "StartTimeUtc")]
    pub start_time_utc: DateTime<Utc>,
    #[serde(rename = "EndTimeUtc")]
    pub end_time_utc: DateTime<Utc>,
    #[serde(rename = "Status")]
    pub status: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct ActivityLogs {
    #[serde(rename = "Items")]
    pub item: Vec<ActivityLog>,
}

#[derive(Deserialize, Debug, Clone, Builder)]
pub struct Back {
    pub id: String,
    pub series_id: Option<String>,
    pub playsessionid: Option<String>,
    pub mediasourceid: String,
    pub livestreamid: Option<String>,
    pub playmethod: &'static str,
    pub tick: u64,
    pub start_tick: u64,
}

#[derive(Deserialize)]
pub struct LoginResponse {
    #[serde(rename = "User")]
    pub user: User,
    #[serde(rename = "AccessToken")]
    pub access_token: String,
}

#[derive(Deserialize)]
pub struct User {
    #[serde(rename = "Id")]
    pub id: String,
    #[serde(rename = "PrimaryImageTag")]
    pub primary_image_tag: Option<String>,
    #[serde(rename = "Policy")]
    pub policy: Policy,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ImageSearchResult {
    #[serde(rename = "Images")]
    pub images: Vec<ImageSearchResultItem>,
    #[serde(rename = "TotalRecordCount")]
    pub total_record_count: u32,
    #[serde(rename = "Providers")]
    pub providers: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ImageSearchResultItem {
    #[serde(rename = "ProviderName")]
    pub provider_name: String,
    #[serde(rename = "Url")]
    pub url: String,
    #[serde(rename = "ThumbnailUrl")]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "Height")]
    pub height: Option<u32>,
    #[serde(rename = "Width")]
    pub width: Option<u32>,
    #[serde(rename = "CommunityRating")]
    pub community_rating: Option<f32>,
    #[serde(rename = "Language")]
    pub language: Option<String>,
    #[serde(rename = "VoteCount")]
    pub vote_count: Option<u32>,
    #[serde(rename = "Type")]
    pub type_: String,
    #[serde(rename = "RatingType")]
    pub rating_type: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DeleteInfo {
    #[serde(rename = "Paths")]
    pub paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct MissingEpisodesList {
    #[serde(rename = "TotalRecordCount")]
    pub total_record_count: u32,
    #[serde(rename = "Items")]
    pub items: Vec<MissingEpisodesItem>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct MissingEpisodesItem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Overview")]
    pub overview: Option<String>,
    #[serde(rename = "IndexNumber")]
    pub index_number: Option<u32>,
    #[serde(rename = "ParentIndexNumber")]
    pub parent_index_number: Option<u32>,
    #[serde(rename = "PremiereDate")]
    pub premiere_date: Option<DateTime<Utc>>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct FilterList {
    #[serde(rename = "Items")]
    pub items: Vec<FilterItem>,
    #[serde(rename = "TotalRecordCount")]
    pub total_record_count: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct FilterItem {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Id")]
    pub id: Option<String>,
}

use adw::prelude::*;
use gtk::glib;

use super::jellyfin_client::JELLYFIN_CLIENT;
use crate::ui::widgets::{
    single_grid::SingleGrid,
    window::Window,
};

impl SGTitem {
    pub fn activate<T>(&self, widget: &T, list_type: String)
    where
        T: gtk::prelude::WidgetExt + glib::clone::Downgrade,
    {
        let page = SingleGrid::new();
        let id = self.id.to_string();
        let list_type_clone = list_type.to_owned();
        page.connect_sort_changed_tokio(move |sort_by, sort_order, filters_list| {
            let id = id.to_owned();
            let list_type_clone = list_type_clone.to_owned();
            async move {
                JELLYFIN_CLIENT
                    .get_inlist(
                        None,
                        0,
                        &list_type_clone,
                        &id,
                        &sort_order,
                        &sort_by,
                        &filters_list,
                    )
                    .await
            }
        });
        let id = self.id.to_string();
        let list_type = list_type.to_owned();
        page.connect_end_edge_overshot_tokio(move |sort_by, sort_order, n_items, filters_list| {
            let id = id.to_owned();
            let list_type = list_type.to_owned();
            async move {
                JELLYFIN_CLIENT
                    .get_inlist(
                        None,
                        n_items,
                        &list_type,
                        &id,
                        &sort_order,
                        &sort_by,
                        &filters_list,
                    )
                    .await
            }
        });
        push_page_with_tag(widget, page, &self.id.to_string(), &self.name.to_owned());
    }
}

pub fn push_page_with_tag<T, R>(widget: &R, page: T, tag: &str, name: &str)
where
    T: NavigationPageExt,
    R: gtk::prelude::WidgetExt + glib::clone::Downgrade,
{
    let binding = widget.root();
    let window = binding.and_downcast_ref::<Window>().unwrap();
    window.push_page(&page, tag, name);
}

#[cfg(test)]
mod playback_selection_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn media_source_selection_uses_id_after_response_is_reordered() {
        let mut media: Media = serde_json::from_value(json!({
            "MediaSources": [
                { "Id": "1080p", "MediaStreams": [] },
                { "Id": "2160p", "MediaStreams": [] }
            ]
        }))
        .unwrap();
        assert_eq!(media.media_source("2160p").unwrap().id, "2160p");
        media.media_sources.reverse();
        assert_eq!(media.media_source("2160p").unwrap().id, "2160p");
        assert!(media.media_source("missing").is_none());
    }

    #[test]
    fn subtitle_selection_uses_stream_index_and_rejects_other_stream_types() {
        let source: MediaSource = serde_json::from_value(json!({
            "Id": "source",
            "MediaStreams": [
                { "Type": "Video", "Index": 0, "IsExternal": false },
                { "Type": "Subtitle", "Index": 11, "IsExternal": true,
                  "DeliveryUrl": "/subtitle/11.srt" },
                { "Type": "Audio", "Index": 3, "IsExternal": false },
                { "Type": "Subtitle", "Index": 7, "IsExternal": false }
            ]
        }))
        .unwrap();
        assert_eq!(source.subtitle_stream(7).unwrap().index, 7);
        assert_eq!(
            source.subtitle_stream(11).unwrap().delivery_url.as_deref(),
            Some("/subtitle/11.srt")
        );
        assert!(source.subtitle_stream(1).is_none());
        assert!(source.subtitle_stream(3).is_none());
        assert!(source.subtitle_stream(0).is_none());
    }
}
