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

use super::media_info::{
    MediaInfoHandle,
    build_media_info_section,
};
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
}

mod bottom_split {
    use std::cell::RefCell;

    use gtk::{
        glib,
        graphene,
        gsk,
        prelude::*,
        subclass::prelude::*,
    };

    const RIGHT_FRACTION: f64 = 0.55;
    const COLUMN_GAP: i32 = 28;
    const STACK_GAP: i32 = 18;
    const STACK_BREAKPOINT_PX: i32 = 720;

    pub(super) fn compute_split_widths(
        total_w: i32, left_min: i32, right_min: i32,
    ) -> Option<(i32, i32)> {
        if total_w < STACK_BREAKPOINT_PX || left_min + COLUMN_GAP + right_min > total_w {
            return None;
        }
        let avail = (total_w - COLUMN_GAP).max(0);
        let max_right = (avail - left_min).max(right_min);
        let right_w = ((avail as f64 * RIGHT_FRACTION).round() as i32).clamp(right_min, max_right);
        let left_w = (avail - right_w).max(left_min);
        Some((left_w, right_w))
    }

    pub(super) fn solo_right_width(total_w: i32, right_min: i32) -> i32 {
        let total_w = total_w.max(0);
        let target = (total_w as f64 * RIGHT_FRACTION).round() as i32;
        target.max(right_min).min(total_w)
    }

    mod imp {
        use super::*;

        #[derive(Default)]
        pub struct BottomSplitBox {
            pub left: RefCell<Option<gtk::Widget>>,
            pub separator: RefCell<Option<gtk::Separator>>,
            pub right: RefCell<Option<gtk::Widget>>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for BottomSplitBox {
            const NAME: &'static str = "ItemBottomSplitBox";
            type Type = super::BottomSplitBox;
            type ParentType = gtk::Widget;
        }

        impl ObjectImpl for BottomSplitBox {
            fn dispose(&self) {
                if let Some(child) = self.left.borrow_mut().take() {
                    child.unparent();
                }
                if let Some(sep) = self.separator.borrow_mut().take() {
                    sep.unparent();
                }
                if let Some(child) = self.right.borrow_mut().take() {
                    child.unparent();
                }
            }
        }

        impl WidgetImpl for BottomSplitBox {
            fn focus(&self, direction: gtk::DirectionType) -> bool {
                let first = self
                    .left
                    .borrow()
                    .as_ref()
                    .filter(|w| w.is_visible())
                    .cloned();
                let second = self
                    .right
                    .borrow()
                    .as_ref()
                    .filter(|w| w.is_visible())
                    .cloned();
                first.is_some_and(|w| w.child_focus(direction))
                    || second.is_some_and(|w| w.child_focus(direction))
            }

            fn request_mode(&self) -> gtk::SizeRequestMode {
                gtk::SizeRequestMode::HeightForWidth
            }

            fn measure(
                &self, orientation: gtk::Orientation, for_size: i32,
            ) -> (i32, i32, i32, i32) {
                if !self.obj().is_visible() {
                    return (0, 0, -1, -1);
                }
                let left = self
                    .left
                    .borrow()
                    .as_ref()
                    .filter(|w| w.is_visible())
                    .cloned();
                let right = self
                    .right
                    .borrow()
                    .as_ref()
                    .filter(|w| w.is_visible())
                    .cloned();

                match (left, right) {
                    (None, None) => (0, 0, -1, -1),
                    (Some(only), None) => only.measure(orientation, for_size),
                    (None, Some(only)) => match orientation {
                        gtk::Orientation::Horizontal => only.measure(orientation, -1),
                        gtk::Orientation::Vertical => {
                            let w = if for_size > 0 {
                                let (min_w, _, _, _) =
                                    only.measure(gtk::Orientation::Horizontal, -1);
                                solo_right_width(for_size, min_w)
                            } else {
                                for_size
                            };
                            only.measure(gtk::Orientation::Vertical, w)
                        }
                        _ => (0, 0, -1, -1),
                    },
                    (Some(left), Some(right)) => match orientation {
                        gtk::Orientation::Horizontal => {
                            let (l_min, l_nat, _, _) =
                                left.measure(gtk::Orientation::Horizontal, -1);
                            let (r_min, r_nat, _, _) =
                                right.measure(gtk::Orientation::Horizontal, -1);
                            (l_min.max(r_min), l_nat + COLUMN_GAP + r_nat, -1, -1)
                        }
                        gtk::Orientation::Vertical => {
                            let (l_min_w, _, _, _) = left.measure(gtk::Orientation::Horizontal, -1);
                            let (r_min_w, _, _, _) =
                                right.measure(gtk::Orientation::Horizontal, -1);
                            if for_size > 0
                                && let Some((lw, rw)) =
                                    compute_split_widths(for_size, l_min_w, r_min_w)
                            {
                                let (lh_min, lh_nat, _, _) =
                                    left.measure(gtk::Orientation::Vertical, lw);
                                let (rh_min, rh_nat, _, _) =
                                    right.measure(gtk::Orientation::Vertical, rw);
                                (lh_min.max(rh_min), lh_nat.max(rh_nat), -1, -1)
                            } else {
                                let width = if for_size > 0 { for_size } else { -1 };
                                let (lh_min, lh_nat, _, _) =
                                    left.measure(gtk::Orientation::Vertical, width);
                                let (rh_min, rh_nat, _, _) =
                                    right.measure(gtk::Orientation::Vertical, width);
                                (
                                    lh_min + STACK_GAP + rh_min,
                                    lh_nat + STACK_GAP + rh_nat,
                                    -1,
                                    -1,
                                )
                            }
                        }
                        _ => (0, 0, -1, -1),
                    },
                }
            }

            fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
                let left = self
                    .left
                    .borrow()
                    .as_ref()
                    .filter(|w| w.is_visible())
                    .cloned();
                let right = self
                    .right
                    .borrow()
                    .as_ref()
                    .filter(|w| w.is_visible())
                    .cloned();

                let sep = self.separator.borrow().clone();
                match (left, right) {
                    (None, None) => {
                        if let Some(sep) = sep {
                            sep.set_child_visible(false);
                        }
                    }
                    (Some(only), None) => {
                        if let Some(sep) = sep {
                            sep.set_child_visible(false);
                        }
                        only.allocate(width, height, baseline, None);
                    }
                    (None, Some(only)) => {
                        if let Some(sep) = sep {
                            sep.set_child_visible(false);
                        }
                        let (min_w, _, _, _) = only.measure(gtk::Orientation::Horizontal, -1);
                        let rw = solo_right_width(width, min_w);
                        only.allocate(rw, height, baseline, None);
                    }
                    (Some(left), Some(right)) => {
                        let (l_min_w, _, _, _) = left.measure(gtk::Orientation::Horizontal, -1);
                        let (r_min_w, _, _, _) = right.measure(gtk::Orientation::Horizontal, -1);
                        if let Some((lw, rw)) = compute_split_widths(width, l_min_w, r_min_w) {
                            let (_, lh, _, _) = left.measure(gtk::Orientation::Vertical, lw);
                            let (_, rh, _, _) = right.measure(gtk::Orientation::Vertical, rw);
                            left.allocate(lw, lh.min(height).max(0), -1, None);
                            if let Some(sep) = sep {
                                let (sep_min_w, _, _, _) =
                                    sep.measure(gtk::Orientation::Horizontal, -1);
                                let sep_w = sep_min_w.max(1);
                                let sep_x = lw + (COLUMN_GAP - sep_w) / 2;
                                let sep_h = lh.max(rh).min(height).max(0);
                                sep.set_child_visible(true);
                                let sep_transform = gsk::Transform::new()
                                    .translate(&graphene::Point::new(sep_x as f32, 0.0));
                                sep.allocate(sep_w, sep_h, -1, Some(sep_transform));
                            }
                            let transform = gsk::Transform::new()
                                .translate(&graphene::Point::new((lw + COLUMN_GAP) as f32, 0.0));
                            right.allocate(rw, rh.min(height).max(0), -1, Some(transform));
                        } else {
                            if let Some(sep) = sep {
                                sep.set_child_visible(false);
                            }
                            let (lh_min, lh_nat, _, _) =
                                left.measure(gtk::Orientation::Vertical, width);
                            let (rh_min, rh_nat, _, _) =
                                right.measure(gtk::Orientation::Vertical, width);
                            let lh = lh_nat.max(lh_min).min(height);
                            left.allocate(width, lh, -1, None);
                            let y = lh + STACK_GAP;
                            let rh = rh_nat.max(rh_min).min((height - y).max(0));
                            let transform = gsk::Transform::new()
                                .translate(&graphene::Point::new(0.0, y as f32));
                            right.allocate(width, rh, -1, Some(transform));
                        }
                    }
                }
            }
        }
    }

    glib::wrapper! {
        pub struct BottomSplitBox(ObjectSubclass<imp::BottomSplitBox>)
            @extends gtk::Widget,
            @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
    }

    impl BottomSplitBox {
        pub fn new(left: &impl IsA<gtk::Widget>, right: &impl IsA<gtk::Widget>) -> Self {
            let obj: Self = glib::Object::new();
            let left = left.upcast_ref::<gtk::Widget>();
            let separator = gtk::Separator::new(gtk::Orientation::Vertical);
            separator.set_child_visible(false);
            let right = right.upcast_ref::<gtk::Widget>();
            left.set_parent(&obj);
            separator.set_parent(&obj);
            right.set_parent(&obj);
            *obj.imp().left.borrow_mut() = Some(left.clone());
            *obj.imp().separator.borrow_mut() = Some(separator);
            *obj.imp().right.borrow_mut() = Some(right.clone());
            obj
        }
    }
}

use bottom_split::BottomSplitBox;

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
        pub meta_slots: RefCell<BTreeMap<SectionSlot, gtk::Widget>>,
        pub footer_split: OnceCell<BottomSplitBox>,
        pub meta_col: OnceCell<gtk::Box>,
        pub media_col: OnceCell<adw::Bin>,
        pub media_info_handle: RefCell<Option<MediaInfoHandle>>,
        pub right_fade_boundary: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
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

            let meta_col = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(16)
                .hexpand(true)
                .valign(gtk::Align::Start)
                .visible(false)
                .build();
            let media_col = adw::Bin::builder()
                .hexpand(true)
                .valign(gtk::Align::Start)
                .visible(false)
                .build();
            let footer_split = BottomSplitBox::new(&meta_col, &media_col);
            footer_split.set_margin_start(30);
            footer_split.set_margin_end(30);
            footer_split.set_margin_top(14);
            footer_split.set_hexpand(true);
            footer_split.set_valign(gtk::Align::Start);
            footer_split.set_visible(false);

            container.append(&footer_split);
            obj.set_child(Some(&container));
            let _ = self.container.set(container);
            let _ = self.footer_split.set(footer_split);
            let _ = self.meta_col.set(meta_col);
            let _ = self.media_col.set(media_col);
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

    pub fn set_right_fade_boundary(&self, boundary: Option<&gtk::Widget>) {
        *self.imp().right_fade_boundary.borrow_mut() = boundary.map(|w| w.downgrade());
        for widget in self.imp().slots.borrow().values() {
            if let Some(hortu) = widget.downcast_ref::<HortuScrolled>() {
                hortu.set_right_fade_boundary(boundary);
            }
        }
    }

    fn container(&self) -> &gtk::Box {
        self.imp()
            .container
            .get()
            .expect("ItemSections container initialized in constructed")
    }

    fn meta_col(&self) -> &gtk::Box {
        self.imp()
            .meta_col
            .get()
            .expect("ItemSections meta_col initialized in constructed")
    }

    fn media_col(&self) -> &adw::Bin {
        self.imp()
            .media_col
            .get()
            .expect("ItemSections media_col initialized in constructed")
    }

    fn footer_split(&self) -> &BottomSplitBox {
        self.imp()
            .footer_split
            .get()
            .expect("ItemSections footer_split initialized in constructed")
    }

    fn sync_footer_visibility(&self) {
        let has_media = self.imp().media_info_handle.borrow().is_some();
        let has_meta = !self.imp().meta_slots.borrow().is_empty();
        self.media_col().set_visible(has_media);
        self.meta_col().set_visible(has_meta);
        self.footer_split().set_visible(has_media || has_meta);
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

    fn insert_meta_slot(&self, slot: SectionSlot, widget: gtk::Widget) {
        {
            let mut slots = self.imp().meta_slots.borrow_mut();
            if let Some(old) = slots.remove(&slot) {
                self.meta_col().remove(&old);
            }
            let prev = slots.range(..slot).next_back().map(|(_, w)| w.clone());
            self.meta_col().insert_child_after(&widget, prev.as_ref());
            slots.insert(slot, widget);
        }
        self.sync_footer_visibility();
    }

    fn remove_meta_slot(&self, slot: SectionSlot) {
        let removed = self.imp().meta_slots.borrow_mut().remove(&slot);
        if let Some(old) = removed {
            self.meta_col().remove(&old);
        }
        self.sync_footer_visibility();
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
            let boundary = self
                .imp()
                .right_fade_boundary
                .borrow()
                .as_ref()
                .and_then(|weak| weak.upgrade());
            hortu.set_right_fade_boundary(boundary.as_ref());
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
            self.remove_meta_slot(slot);
            return;
        }

        let existing = self
            .imp()
            .meta_slots
            .borrow()
            .get(&slot)
            .and_then(|w| w.downcast_ref::<HorbuScrolled>().cloned());

        let horbu = if let Some(horbu) = existing {
            horbu
        } else {
            let horbu = HorbuScrolled::new();
            horbu.set_title(title);
            self.insert_meta_slot(slot, horbu.clone().upcast());
            horbu
        };

        horbu.set_items(items, sgt_type);
    }

    pub fn set_links(&self, links: &[Urls]) {
        if links.is_empty() {
            self.remove_meta_slot(SectionSlot::Links);
            return;
        }

        let existing = self
            .imp()
            .meta_slots
            .borrow()
            .get(&SectionSlot::Links)
            .and_then(|w| w.downcast_ref::<HorbuScrolled>().cloned());

        let horbu = if let Some(horbu) = existing {
            horbu
        } else {
            let horbu = HorbuScrolled::new();
            horbu.set_title(gettext("Links"));
            self.insert_meta_slot(SectionSlot::Links, horbu.clone().upcast());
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
            self.imp().media_info_handle.replace(None);
            self.media_col().set_child(gtk::Widget::NONE);
            self.sync_footer_visibility();
            return;
        }

        let handle = build_media_info_section(media_sources, date_created);
        self.media_col().set_child(Some(&handle.widget));
        self.imp().media_info_handle.replace(Some(handle));
        self.sync_footer_visibility();
    }

    pub fn select_media_source(&self, source_id: &str) {
        if let Some(handle) = self.imp().media_info_handle.borrow().as_ref() {
            handle.select_source_id(source_id);
        }
    }
}
