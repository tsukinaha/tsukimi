use std::collections::BTreeMap;

use adw::{
    prelude::*,
    subclass::prelude::*,
};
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
use crate::{
    client::structs::{
        MediaSource,
        SGTitem,
        SimpleListItem,
        SongWidgetView,
        Urls,
    },
    ui::{
        provider::{
            core_song::CoreSong,
            tu_item::TuItem,
        },
        widgets::{
            disc_box::DiscBox,
            fix::ScrolledWindowFixExt,
            horbu_scrolled::HorbuScrolled,
            hortu_scrolled::HortuScrolled,
            song_widget::SongWidget,
            tu_item::CardShape,
        },
    },
};

pub type MoreCallback = Box<dyn Fn(&gtk::Button) + 'static>;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectionSlot {
    Songs,
    Movies,
    Series,
    Episodes,
    Videos,
    MoreFromArtist,
    IncludedIn,
    AdditionalParts,
    Actors,
    Recommend,
    Links,
    Studios,
    Genres,
    Tags,
    MediaInfo,
}

mod imp {
    use std::{
        cell::{
            OnceCell,
            RefCell,
        },
        collections::BTreeMap,
    };

    use super::*;

    #[derive(Default)]
    pub struct ItemSections {
        pub container: OnceCell<gtk::Box>,
        pub slots: RefCell<BTreeMap<SectionSlot, gtk::Widget>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ItemSections {
        const NAME: &'static str = "ItemSections";
        type Type = super::ItemSections;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for ItemSections {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);

            let container = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .hexpand(true)
                .build();
            obj.set_child(Some(&container));
            let _ = self.container.set(container);
        }
    }

    impl WidgetImpl for ItemSections {}
    impl BinImpl for ItemSections {}
}

glib::wrapper! {
    pub struct ItemSections(ObjectSubclass<imp::ItemSections>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ItemSections {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemSections {
    pub fn new() -> Self {
        glib::Object::new()
    }

    fn container(&self) -> &gtk::Box {
        self.imp()
            .container
            .get()
            .expect("ItemSections container initialized in constructed")
    }

    fn insert_slot(&self, slot: SectionSlot, widget: gtk::Widget) {
        let mut slots = self.imp().slots.borrow_mut();
        if let Some(old) = slots.remove(&slot) {
            self.container().remove(&old);
        }
        let prev = slots.range(..slot).next_back().map(|(_, w)| w.clone());
        self.container().insert_child_after(&widget, prev.as_ref());
        slots.insert(slot, widget);
    }

    fn remove_slot(&self, slot: SectionSlot) {
        if let Some(old) = self.imp().slots.borrow_mut().remove(&slot) {
            self.container().remove(&old);
        }
    }

    pub fn set_hortu(
        &self, slot: SectionSlot, title: &str, card_shape: CardShape, items: Vec<SimpleListItem>,
        on_more: Option<MoreCallback>,
    ) {
        if items.is_empty() {
            self.remove_slot(slot);
            return;
        }

        let existing = self
            .imp()
            .slots
            .borrow()
            .get(&slot)
            .and_then(|w| w.downcast_ref::<HortuScrolled>().cloned());

        let hortu = if let Some(hortu) = existing {
            if hortu.title() != title {
                hortu.set_title(title);
            }
            hortu
        } else {
            let hortu = HortuScrolled::new();
            hortu.set_title(title);
            hortu.set_card_shape(card_shape);
            if let Some(cb) = on_more {
                hortu.set_moreview(true);
                hortu.connect_morebutton(cb);
            }
            self.insert_slot(slot, hortu.clone().upcast());
            hortu
        };

        hortu.set_items(items);
    }

    pub fn set_horbu_items(
        &self, slot: SectionSlot, title: &str, sgt_type: &str, items: &[SGTitem],
    ) {
        if items.is_empty() {
            self.remove_slot(slot);
            return;
        }

        let existing = self
            .imp()
            .slots
            .borrow()
            .get(&slot)
            .and_then(|w| w.downcast_ref::<HorbuScrolled>().cloned());

        let horbu = if let Some(horbu) = existing {
            horbu
        } else {
            let horbu = HorbuScrolled::new();
            horbu.set_title(title);
            self.insert_slot(slot, horbu.clone().upcast());
            horbu
        };

        horbu.set_items(items, sgt_type);
    }

    pub fn set_links(&self, links: &[Urls]) {
        if links.is_empty() {
            self.remove_slot(SectionSlot::Links);
            return;
        }

        let existing = self
            .imp()
            .slots
            .borrow()
            .get(&SectionSlot::Links)
            .and_then(|w| w.downcast_ref::<HorbuScrolled>().cloned());

        let horbu = if let Some(horbu) = existing {
            horbu
        } else {
            let horbu = HorbuScrolled::new();
            horbu.set_title(gettext("Links"));
            self.insert_slot(SectionSlot::Links, horbu.clone().upcast());
            horbu
        };

        horbu.set_links(links);
    }

    pub fn set_songs(
        &self, view_type: SongWidgetView, mut songs: Vec<SimpleListItem>,
        on_song_activated: impl Fn(SongWidget) + 'static,
    ) {
        if songs.is_empty() {
            self.remove_slot(SectionSlot::Songs);
            return;
        }

        if view_type == SongWidgetView::MusicAlbumItem {
            songs.sort_by_key(|song| song.index_number);
        }

        let on_song_activated = std::rc::Rc::new(on_song_activated);
        let mut disc_boxes: BTreeMap<u32, DiscBox> = BTreeMap::new();

        for song in songs {
            let item = TuItem::from_simple(song);
            let parent_index_number = if view_type == SongWidgetView::MusicAlbumItem {
                item.parent_index_number()
            } else {
                0
            };

            let disc_box = disc_boxes.entry(parent_index_number).or_insert_with(|| {
                let new_disc_box = DiscBox::new(view_type.to_owned());
                new_disc_box.set_disc(parent_index_number);
                let cb = on_song_activated.clone();
                new_disc_box.connect_closure(
                    "song-activated",
                    true,
                    glib::closure_local!(move |_: DiscBox, song_widget: SongWidget| {
                        cb(song_widget);
                    }),
                );
                new_disc_box
            });
            disc_box.add_song(item);
        }

        let listbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(28)
            .margin_start(30)
            .margin_end(30)
            .margin_top(12)
            .margin_bottom(12)
            .build();

        for disc_box in disc_boxes.values() {
            listbox.append(disc_box);
        }

        self.insert_slot(SectionSlot::Songs, listbox.upcast());
    }

    pub fn song_model(&self) -> gio::ListStore {
        let liststore = gio::ListStore::new::<CoreSong>();
        let Some(listbox) = self
            .imp()
            .slots
            .borrow()
            .get(&SectionSlot::Songs)
            .and_then(|w| w.downcast_ref::<gtk::Box>().cloned())
        else {
            return liststore;
        };

        for child in listbox.observe_children().into_iter().flatten() {
            let Ok(discbox) = child.downcast::<DiscBox>() else {
                continue;
            };
            for child in discbox
                .imp()
                .listbox
                .observe_children()
                .into_iter()
                .flatten()
            {
                let Ok(song_widget) = child.downcast::<SongWidget>() else {
                    continue;
                };
                liststore.append(&song_widget.coresong());
            }
        }
        liststore
    }

    pub fn first_core_song(&self) -> Option<CoreSong> {
        let listbox = self
            .imp()
            .slots
            .borrow()
            .get(&SectionSlot::Songs)
            .and_then(|w| w.downcast_ref::<gtk::Box>().cloned())?;
        let disc_box = listbox.first_child()?.downcast::<DiscBox>().ok()?;
        let song_widget = disc_box
            .imp()
            .listbox
            .first_child()?
            .downcast::<SongWidget>()
            .ok()?;
        Some(song_widget.coresong())
    }

    pub fn set_media_info(
        &self, media_sources: Vec<MediaSource>, date_created: Option<DateTime<Utc>>,
    ) {
        if media_sources.is_empty() {
            self.remove_slot(SectionSlot::MediaInfo);
            return;
        }

        let wrapper = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_start(18)
            .margin_end(18)
            .margin_top(12)
            .halign(gtk::Align::Fill)
            .valign(gtk::Align::Start)
            .build();

        let heading = gtk::Label::builder()
            .margin_start(12)
            .label(gettext("MediaInfo"))
            .halign(gtk::Align::Start)
            .attributes(
                &gtk::pango::AttrList::from_string("0 4294967295 weight bold")
                    .expect("Failed to create attribute list"),
            )
            .build();
        heading.add_css_class("title-4");
        wrapper.append(&heading);

        let mediainfobox = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();

        for mediasource in media_sources {
            let singlebox = gtk::Box::new(gtk::Orientation::Vertical, 5);
            let info = format!(
                "{}\n{} {} {}\n{}",
                mediasource.path.unwrap_or_default(),
                mediasource.container.unwrap_or_default().to_uppercase(),
                bytefmt::format(mediasource.size.unwrap_or_default()),
                dt(date_created),
                mediasource.name
            );
            let label = gtk::Label::builder()
                .label(&info)
                .halign(gtk::Align::Start)
                .margin_start(15)
                .valign(gtk::Align::Start)
                .margin_top(5)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            label.add_css_class("caption-heading");
            singlebox.append(&label);

            let streams: Vec<_> = mediasource
                .media_streams
                .into_iter()
                .filter(|s| s.stream_type != "Attachment")
                .collect();

            if !streams.is_empty() {
                let mediascrolled = gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Automatic)
                    .vscrollbar_policy(gtk::PolicyType::Never)
                    .margin_start(15)
                    .margin_end(15)
                    .overlay_scrolling(true)
                    .build();
                let mediascrolled = mediascrolled.fix();

                let mediabox = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .halign(gtk::Align::Start)
                    .spacing(5)
                    .build();

                for mediapart in streams {
                    let mediapartbox = gtk::Box::builder()
                        .orientation(gtk::Orientation::Vertical)
                        .spacing(0)
                        .width_request(300)
                        .build();
                    let icon = gtk::Image::builder().margin_end(5).build();
                    let icon_name = match mediapart.stream_type.as_str() {
                        "Video" => "video-x-generic-symbolic",
                        "Audio" => "audio-x-generic-symbolic",
                        "Subtitle" => "media-view-subtitles-symbolic",
                        _ => "text-x-generic-symbolic",
                    };
                    icon.set_icon_name(Some(icon_name));

                    let typebox = gtk::Box::builder()
                        .orientation(gtk::Orientation::Horizontal)
                        .spacing(5)
                        .build();
                    typebox.append(&icon);
                    let type_label = gtk::Label::builder()
                        .label(gettext(mediapart.stream_type))
                        .attributes(
                            &gtk::pango::AttrList::from_string("0 4294967295 weight bold")
                                .expect("Failed to create attribute list"),
                        )
                        .build();
                    typebox.append(&type_label);

                    let mut details = String::new();
                    if let Some(codec) = mediapart.codec {
                        details.push_str(&format!("{}: {}", gettext("Codec"), codec));
                    }
                    if let Some(language) = mediapart.display_language {
                        details.push_str(&format!("\n{}: {}", gettext("Language"), language));
                    }
                    if let Some(title) = mediapart.title {
                        details.push_str(&format!("\n{}: {}", gettext("Title"), title));
                    }
                    if let Some(bitrate) = mediapart.bit_rate {
                        details.push_str(&format!(
                            "\n{}: {}it/s",
                            gettext("Bitrate"),
                            bytefmt::format(bitrate)
                        ));
                    }
                    if let Some(bitdepth) = mediapart.bit_depth {
                        details.push_str(&format!("\n{}: {} bit", gettext("BitDepth"), bitdepth));
                    }
                    if let Some(samplerate) = mediapart.sample_rate {
                        details.push_str(&format!(
                            "\n{}: {} Hz",
                            gettext("SampleRate"),
                            samplerate
                        ));
                    }
                    if let Some(height) = mediapart.height {
                        details.push_str(&format!("\n{}: {}", gettext("Height"), height));
                    }
                    if let Some(width) = mediapart.width {
                        details.push_str(&format!("\n{}: {}", gettext("Width"), width));
                    }
                    if let Some(colorspace) = mediapart.color_space {
                        details.push_str(&format!("\n{}: {}", gettext("ColorSpace"), colorspace));
                    }
                    if let Some(displaytitle) = mediapart.display_title {
                        details.push_str(&format!(
                            "\n{}: {}",
                            gettext("DisplayTitle"),
                            displaytitle
                        ));
                    }
                    if let Some(channel) = mediapart.channels {
                        details.push_str(&format!("\n{}: {}", gettext("Channel"), channel));
                    }
                    if let Some(channellayout) = mediapart.channel_layout {
                        details.push_str(&format!(
                            "\n{}: {}",
                            gettext("ChannelLayout"),
                            channellayout
                        ));
                    }
                    if let Some(averageframerate) = mediapart.average_frame_rate {
                        details.push_str(&format!(
                            "\n{}: {}",
                            gettext("AverageFrameRate"),
                            averageframerate
                        ));
                    }
                    if let Some(pixelformat) = mediapart.pixel_format {
                        details.push_str(&format!("\n{}: {}", gettext("PixelFormat"), pixelformat));
                    }

                    let inscription = gtk::Inscription::builder()
                        .text(&details)
                        .min_lines(14)
                        .hexpand(true)
                        .margin_start(15)
                        .margin_end(15)
                        .yalign(0.0)
                        .build();
                    mediapartbox.append(&typebox);
                    mediapartbox.append(&inscription);
                    mediapartbox.add_css_class("card");
                    mediapartbox.add_css_class("sbackground");
                    mediabox.append(&mediapartbox);
                }

                mediascrolled.set_child(Some(&mediabox));
                singlebox.append(mediascrolled);
            }

            mediainfobox.append(&singlebox);
        }

        wrapper.append(&mediainfobox);
        self.insert_slot(SectionSlot::MediaInfo, wrapper.upcast());
    }
}
