use adw::prelude::*;
use chrono::{
    DateTime,
    Utc,
};
use gettextrs::gettext;
use gtk::{
    gio,
    glib,
};

use super::dt;
use crate::client::structs::{
    MediaSource,
    MediaStream,
};

const SPEC_GRID_COLUMNS: i32 = 3;
const MAX_ROW_LABEL_LINES: i32 = 3;

pub struct MediaInfoHandle {
    pub widget: gtk::Widget,
    source_ids: Vec<String>,
    dropdown: Option<gtk::DropDown>,
    body_stack: gtk::Stack,
}

impl MediaInfoHandle {
    pub fn select_source_id(&self, id: &str) {
        let Some(idx) = self.source_ids.iter().position(|s| s == id) else {
            return;
        };
        if let Some(dropdown) = &self.dropdown {
            dropdown.set_selected(idx as u32);
        } else {
            self.body_stack.set_visible_child_name(&idx.to_string());
        }
    }
}

#[derive(Clone)]
struct MediaSourceOption {
    full_name: String,
    meta_line: String,
}

pub fn build_media_info_section(
    media_sources: Vec<MediaSource>, date_created: Option<DateTime<Utc>>,
) -> MediaInfoHandle {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .hexpand(true)
        .halign(gtk::Align::Fill)
        .valign(gtk::Align::Start)
        .build();

    let heading = gtk::Label::builder()
        .label(gettext("MediaInfo"))
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .attributes(
            &gtk::pango::AttrList::from_string("0 4294967295 weight bold")
                .expect("Failed to create attribute list"),
        )
        .build();
    heading.add_css_class("title-4");
    content.append(&heading);

    let body_stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(160)
        .vhomogeneous(false)
        .hexpand(true)
        .build();

    let source_ids: Vec<String> = media_sources.iter().map(|s| s.id.clone()).collect();
    let created = dt(date_created);

    let dropdown = (media_sources.len() > 1).then(|| {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let items: Vec<glib::BoxedAnyObject> = media_sources
            .iter()
            .enumerate()
            .map(|(idx, source)| {
                let mut meta_parts = Vec::new();
                if let Some(container) = non_empty(source.container.as_deref()) {
                    meta_parts.push(container.to_uppercase());
                }
                if let Some(size) = source.size.filter(|&s| s > 0) {
                    meta_parts.push(bytefmt::format(size));
                }
                if let Some(bitrate) = source.bit_rate.filter(|&b| b > 0) {
                    meta_parts.push(format_bitrate(bitrate));
                }
                if !created.trim().is_empty() {
                    meta_parts.push(created.clone());
                }
                let full_name = non_empty(Some(&source.name))
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("#{}", idx + 1));
                glib::BoxedAnyObject::new(MediaSourceOption {
                    full_name,
                    meta_line: meta_parts.join("   "),
                })
            })
            .collect();
        store.extend_from_slice(&items);

        let button_factory = make_source_option_factory(None);
        let list_factory = make_source_option_factory(Some(52));

        let dropdown = gtk::DropDown::builder()
            .model(&store)
            .factory(&button_factory)
            .list_factory(&list_factory)
            .hexpand(true)
            .build();
        dropdown.add_css_class("media-info-version-dropdown");
        dropdown
    });

    for (idx, source) in media_sources.into_iter().enumerate() {
        let page_widget = build_source_page(source);
        body_stack.add_named(&page_widget, Some(&idx.to_string()));
    }

    if let Some(dropdown) = &dropdown {
        content.append(dropdown);
        dropdown.connect_selected_notify(glib::clone!(
            #[weak]
            body_stack,
            move |dd| {
                let idx = dd.selected();
                if idx != gtk::INVALID_LIST_POSITION {
                    body_stack.set_visible_child_name(&idx.to_string());
                }
            }
        ));
    }

    content.append(&body_stack);

    MediaInfoHandle {
        widget: content.upcast(),
        source_ids,
        dropdown,
        body_stack,
    }
}

fn make_source_option_factory(max_width_chars: Option<i32>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_bind(move |_, item| {
        let Some(list_item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(obj) = list_item.item().and_downcast::<glib::BoxedAnyObject>() else {
            return;
        };
        let opt = obj.borrow::<MediaSourceOption>();

        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .margin_top(2)
            .margin_bottom(2)
            .build();

        let title = gtk::Label::builder()
            .label(&opt.full_name)
            .tooltip_text(&opt.full_name)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        if let Some(chars) = max_width_chars {
            title.set_max_width_chars(chars);
        }
        row.append(&title);

        if !opt.meta_line.is_empty() {
            let subtitle = gtk::Label::builder()
                .label(&opt.meta_line)
                .halign(gtk::Align::Start)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            subtitle.add_css_class("caption");
            subtitle.add_css_class("dimmed");
            subtitle.add_css_class("numeric");
            row.append(&subtitle);
        }

        list_item.set_child(Some(&row));
    });
    factory
}

fn build_source_page(source: MediaSource) -> gtk::Box {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .hexpand(true)
        .build();

    let mut videos = Vec::new();
    let mut audios = Vec::new();
    let mut subtitles = Vec::new();
    let mut others = Vec::new();

    for stream in source.media_streams {
        match stream.stream_type.as_str() {
            "Attachment" => {}
            "Video" => videos.push(stream),
            "Audio" => audios.push(stream),
            "Subtitle" => subtitles.push(stream),
            _ => others.push(stream),
        }
    }

    if !videos.is_empty() || !audios.is_empty() || !subtitles.is_empty() || !others.is_empty() {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .hexpand(true)
            .build();
        list.add_css_class("boxed-list");

        for video in videos {
            list.append(&build_video_row(&video));
        }
        for audio in audios {
            list.append(&build_audio_row(&audio));
        }
        if !subtitles.is_empty() {
            list.append(&build_subtitles_row(&subtitles));
        }
        for other in others {
            list.append(&build_other_row(&other));
        }

        page.append(&list);
    }

    let footer_text = non_empty(source.path.as_deref()).or_else(|| non_empty(Some(&source.name)));

    if let Some(path_text) = footer_text {
        let footer = gtk::Label::builder()
            .label(path_text)
            .tooltip_text(path_text)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .margin_start(4)
            .margin_end(4)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .selectable(true)
            .build();
        footer.add_css_class("caption");
        footer.add_css_class("dimmed");
        page.append(&footer);
    }

    page
}

fn build_video_row(stream: &MediaStream) -> adw::ExpanderRow {
    let headline = non_empty(stream.display_title.as_deref());
    let title = match headline {
        Some(text) => format!("{}  {text}", gettext("Video")),
        None => gettext("Video"),
    };

    let mut summary = Vec::new();
    if let (Some(w), Some(h)) = (stream.width, stream.height) {
        summary.push(format!("{w} × {h}"));
    }
    if let Some(fps) = stream.average_frame_rate.filter(|&f| f > 0.0) {
        summary.push(format_frame_rate(fps));
    }
    if let Some(bitrate) = stream.bit_rate.filter(|&b| b > 0) {
        summary.push(format_bitrate(bitrate));
    }
    if let Some(depth) = stream.bit_depth.filter(|&d| d > 0) {
        summary.push(format!("{depth}-bit"));
    }

    let row = make_expander_row(&title, &summary.join("   "));
    row.add_prefix(&make_row_icon("video-symbolic"));
    if let Some(badge) = format_codec_badge(stream.codec.as_deref()) {
        row.add_suffix(&make_badge(&badge));
    }

    let mut specs: Vec<(String, String)> = Vec::new();
    if let Some(codec) = non_empty(stream.codec.as_deref()) {
        specs.push((gettext("Codec"), codec.to_string()));
    }
    if let (Some(w), Some(h)) = (stream.width, stream.height) {
        specs.push((
            format!("{} / {}", gettext("Width"), gettext("Height")),
            format!("{w} × {h}"),
        ));
    }
    if let Some(fps) = stream.average_frame_rate.filter(|&f| f > 0.0) {
        specs.push((gettext("AverageFrameRate"), format_frame_rate(fps)));
    }
    if let Some(bitrate) = stream.bit_rate.filter(|&b| b > 0) {
        specs.push((gettext("Bitrate"), format_bitrate(bitrate)));
    }
    if let Some(depth) = stream.bit_depth.filter(|&d| d > 0) {
        specs.push((gettext("BitDepth"), format!("{depth} bit")));
    }
    if let Some(cs) = non_empty(stream.color_space.as_deref()) {
        specs.push((gettext("ColorSpace"), cs.to_string()));
    }
    if let Some(pf) = non_empty(stream.pixel_format.as_deref()) {
        specs.push((gettext("PixelFormat"), pf.to_string()));
    }
    if let Some(t) = non_empty(stream.title.as_deref())
        && Some(t) != headline
    {
        specs.push((gettext("Title"), t.to_string()));
    }
    if let Some(dt) = headline {
        specs.push((gettext("DisplayTitle"), dt.to_string()));
    }

    if !specs.is_empty() {
        row.add_row(&make_spec_grid_row(&specs));
        row.set_expanded(true);
    }

    row
}

fn build_audio_row(stream: &MediaStream) -> adw::ExpanderRow {
    let mut title_parts = vec![gettext("Audio")];
    if let Some(t) = non_empty(stream.title.as_deref()) {
        title_parts.push(t.to_string());
    }
    if let Some(lang) = non_empty(stream.display_language.as_deref())
        && !title_parts
            .iter()
            .any(|p| p.eq_ignore_ascii_case(lang) || p.contains(lang))
    {
        title_parts.push(lang.to_string());
    }
    if title_parts.len() == 1
        && let Some(dt) = non_empty(stream.display_title.as_deref())
    {
        title_parts.push(dt.to_string());
    }

    let mut summary = Vec::new();
    if let Some(rate) = stream.sample_rate.filter(|&r| r > 0) {
        summary.push(format_sample_rate(rate));
    }
    if let Some(depth) = stream.bit_depth.filter(|&d| d > 0) {
        summary.push(format!("{depth}-bit"));
    }
    if let Some(ch) = format_channel_summary(stream.channels, stream.channel_layout.as_deref()) {
        summary.push(ch);
    }
    if let Some(bitrate) = stream.bit_rate.filter(|&b| b > 0) {
        summary.push(format_bitrate(bitrate));
    }

    let row = make_expander_row(&title_parts.join("  "), &summary.join("   "));
    row.add_prefix(&make_row_icon("music-note-symbolic"));
    if let Some(badge) = format_codec_badge(stream.codec.as_deref()) {
        row.add_suffix(&make_badge(&badge));
    }

    let mut specs: Vec<(String, String)> = Vec::new();
    if let Some(codec) = non_empty(stream.codec.as_deref()) {
        specs.push((gettext("Codec"), codec.to_string()));
    }
    if let Some(lang) = non_empty(stream.display_language.as_deref()) {
        specs.push((gettext("Language"), lang.to_string()));
    }
    if let Some(rate) = stream.sample_rate.filter(|&r| r > 0) {
        specs.push((gettext("SampleRate"), format_sample_rate(rate)));
    }
    if let Some(depth) = stream.bit_depth.filter(|&d| d > 0) {
        specs.push((gettext("BitDepth"), format!("{depth} bit")));
    }
    if let Some(channels_text) =
        format_channel_detail(stream.channels, stream.channel_layout.as_deref())
    {
        specs.push((gettext("Channel"), channels_text));
    }
    if let Some(bitrate) = stream.bit_rate.filter(|&b| b > 0) {
        specs.push((gettext("Bitrate"), format_bitrate(bitrate)));
    }
    if let Some(t) = non_empty(stream.title.as_deref()) {
        specs.push((gettext("Title"), t.to_string()));
    }
    if let Some(dt) = non_empty(stream.display_title.as_deref()) {
        specs.push((gettext("DisplayTitle"), dt.to_string()));
    }

    if !specs.is_empty() {
        row.add_row(&make_spec_grid_row(&specs));
        row.set_expanded(true);
    }

    row
}

fn build_subtitles_row(subtitles: &[MediaStream]) -> adw::ExpanderRow {
    let title = format!("{} ({})", gettext("Subtitle"), subtitles.len());
    let summary_names: Vec<String> = subtitles
        .iter()
        .filter_map(|s| {
            non_empty(s.display_title.as_deref())
                .or_else(|| non_empty(s.display_language.as_deref()))
                .or_else(|| non_empty(s.title.as_deref()))
                .map(ToOwned::to_owned)
        })
        .collect();
    let subtitle = summary_names.join(" / ");

    let mut codecs = Vec::new();
    for s in subtitles {
        if let Some(badge) = format_codec_badge(s.codec.as_deref())
            && !codecs.contains(&badge)
        {
            codecs.push(badge);
        }
    }

    let row = make_expander_row(&title, &subtitle);
    row.add_prefix(&make_row_icon("media-view-subtitles-symbolic"));
    if !codecs.is_empty() {
        let badge_text = if codecs.len() <= 2 {
            codecs.join(" / ")
        } else {
            format!("{} +{}", codecs[0], codecs.len() - 1)
        };
        row.add_suffix(&make_badge(&badge_text));
    }

    for sub in subtitles {
        let sub_title = non_empty(sub.display_title.as_deref())
            .or_else(|| non_empty(sub.display_language.as_deref()))
            .or_else(|| non_empty(sub.title.as_deref()))
            .unwrap_or("Subtitle");

        let mut meta_parts = Vec::new();
        if let Some(t) = non_empty(sub.title.as_deref())
            && t != sub_title
        {
            meta_parts.push(t.to_string());
        }
        if let Some(lang) = non_empty(sub.display_language.as_deref())
            && lang != sub_title
            && !sub_title.contains(lang)
        {
            meta_parts.push(lang.to_string());
        }

        let item_row = make_action_row(sub_title, &meta_parts.join("   "));
        item_row.add_css_class("media-info-detail-row");
        if let Some(badge) = format_codec_badge(sub.codec.as_deref()) {
            item_row.add_suffix(&make_badge(&badge));
        }
        row.add_row(&item_row);
    }

    row
}

fn build_other_row(stream: &MediaStream) -> adw::ExpanderRow {
    let title = gettext(&stream.stream_type);
    let subtitle = non_empty(stream.display_title.as_deref())
        .or_else(|| non_empty(stream.title.as_deref()))
        .unwrap_or_default();

    let row = make_expander_row(&title, subtitle);
    row.add_prefix(&make_row_icon("text-x-generic-symbolic"));
    if let Some(badge) = format_codec_badge(stream.codec.as_deref()) {
        row.add_suffix(&make_badge(&badge));
    }

    let mut specs: Vec<(String, String)> = Vec::new();
    if let Some(codec) = non_empty(stream.codec.as_deref()) {
        specs.push((gettext("Codec"), codec.to_string()));
    }
    if let Some(lang) = non_empty(stream.display_language.as_deref()) {
        specs.push((gettext("Language"), lang.to_string()));
    }
    if let Some(t) = non_empty(stream.title.as_deref()) {
        specs.push((gettext("Title"), t.to_string()));
    }
    if let Some(dt) = non_empty(stream.display_title.as_deref()) {
        specs.push((gettext("DisplayTitle"), dt.to_string()));
    }
    if !specs.is_empty() {
        row.add_row(&make_spec_grid_row(&specs));
    }

    row
}

fn make_expander_row(title: &str, subtitle: &str) -> adw::ExpanderRow {
    let row = adw::ExpanderRow::builder()
        .use_markup(false)
        .title_lines(MAX_ROW_LABEL_LINES)
        .subtitle_lines(MAX_ROW_LABEL_LINES)
        .build();
    row.set_title(title);
    if !subtitle.is_empty() {
        row.set_subtitle(subtitle);
    }
    row
}

fn make_action_row(title: &str, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title_lines(MAX_ROW_LABEL_LINES)
        .subtitle_lines(MAX_ROW_LABEL_LINES)
        .build();
    row.set_title(title);
    if !subtitle.is_empty() {
        row.set_subtitle(subtitle);
    }
    row
}

fn make_spec_grid_row(specs: &[(String, String)]) -> gtk::ListBoxRow {
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(16)
        .row_spacing(12)
        .margin_start(16)
        .margin_end(16)
        .margin_top(12)
        .margin_bottom(12)
        .hexpand(true)
        .build();

    for (idx, (key, value)) in specs.iter().enumerate() {
        let col = (idx as i32) % SPEC_GRID_COLUMNS;
        let row = (idx as i32) / SPEC_GRID_COLUMNS;

        let cell = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();

        let key_label = gtk::Label::builder()
            .label(key)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        key_label.add_css_class("media-info-spec-key");

        let val_label = gtk::Label::builder()
            .label(value)
            .tooltip_text(value)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .selectable(true)
            .build();
        val_label.add_css_class("media-info-spec-value");
        val_label.add_css_class("numeric");

        cell.append(&key_label);
        cell.append(&val_label);
        grid.attach(&cell, col, row, 1, 1);
    }

    let row = gtk::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .child(&grid)
        .build();
    row.add_css_class("media-info-spec-row");
    row
}

fn make_row_icon(icon_name: &str) -> gtk::Image {
    let icon = gtk::Image::builder()
        .icon_name(icon_name)
        .valign(gtk::Align::Center)
        .build();
    icon.add_css_class("dimmed");
    icon
}

fn make_badge(text: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .valign(gtk::Align::Center)
        .build();
    label.add_css_class("media-info-badge");
    label.add_css_class("numeric");
    label
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

fn format_bitrate(bps: u64) -> String {
    if bps >= 1_000_000 {
        format!("{:.2} Mbps", bps as f64 / 1_000_000.0)
    } else if bps >= 1_000 {
        format!("{} kbps", (bps as f64 / 1_000.0).round() as u64)
    } else {
        format!("{bps} bps")
    }
}

fn format_frame_rate(fps: f64) -> String {
    let rounded = (fps * 100.0).round() / 100.0;
    let formatted = format!("{rounded:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed} fps")
}

fn format_sample_rate(hz: u64) -> String {
    if hz >= 1_000 {
        let khz = hz as f64 / 1_000.0;
        let formatted = format!("{khz:.1}");
        let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
        format!("{trimmed} kHz")
    } else {
        format!("{hz} Hz")
    }
}

fn format_channel_summary(channels: Option<u64>, layout: Option<&str>) -> Option<String> {
    if let Some(layout) = non_empty(layout) {
        return Some(match layout.to_ascii_lowercase().as_str() {
            "mono" => "Mono".to_string(),
            "stereo" => "Stereo".to_string(),
            _ => layout.to_string(),
        });
    }
    channels.filter(|&c| c > 0).map(|c| match c {
        1 => "Mono".to_string(),
        2 => "Stereo".to_string(),
        n => format!("{n} ch"),
    })
}

fn format_channel_detail(channels: Option<u64>, layout: Option<&str>) -> Option<String> {
    match (channels.filter(|&c| c > 0), non_empty(layout)) {
        (Some(c), Some(l)) => Some(format!("{c} ({l})")),
        (Some(c), None) => Some(c.to_string()),
        (None, Some(l)) => Some(l.to_string()),
        (None, None) => None,
    }
}

fn format_codec_badge(codec: Option<&str>) -> Option<String> {
    let codec = non_empty(codec)?;
    Some(match codec.to_ascii_lowercase().as_str() {
        "subrip" => "SRT".to_string(),
        "hdmv_pgs_subtitle" | "pgssub" => "PGS".to_string(),
        "dvd_subtitle" | "dvdsub" => "VOBSUB".to_string(),
        "webvtt" => "VTT".to_string(),
        "mov_text" => "TX3G".to_string(),
        other => other.to_ascii_uppercase(),
    })
}
