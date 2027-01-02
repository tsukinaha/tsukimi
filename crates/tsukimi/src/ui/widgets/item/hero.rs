use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::BTreeMap,
    rc::Rc,
};

use adw::prelude::*;
use gettextrs::gettext;
use gtk::{
    gdk,
    glib,
};

use super::playback_selectors::ItemPlaybackSelectors;
use crate::ui::{
    provider::tu_item::TuItem,
    widgets::{
        faded_backdrop::FadedBackdrop,
        fixed_bin::FixedBin,
        picture_loader::PictureLoader,
        tu_item::{
            CardOptions,
            placeholder_icon_name,
            select_picture_source,
        },
    },
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HeroInfoSlot {
    Tagline,
    EpisodeLine,
    MetaRow,
    Overview,
}

struct BackdropParts {
    faded: FadedBackdrop,
    revealer: gtk::Revealer,
    picture: gtk::Picture,
}

struct PlayButtonParts {
    button: gtk::Button,
    button_content: adw::ButtonContent,
    run_time_ticks: Rc<Cell<u64>>,
    position_ticks: Rc<Cell<u64>>,
}

/// Manages all dynamic, on-demand hero widgets for [`super::ItemPage`] so
/// unused controls (backdrop, ClearLogo, play button, video/subtitle selectors,
/// spinner, optional metadata lines) are never instantiated unless needed.
pub struct ItemHero {
    hero_overlay: gtk::Overlay,
    backdrop_bin: adw::Bin,
    hero_content_box: gtk::Box,
    hero_info_box: gtk::Box,
    title_row: gtk::Box,
    actions_row: gtk::Box,
    poster_frame: FixedBin,
    poster_bin: adw::Bin,

    backdrop: RefCell<Option<BackdropParts>>,
    backdrop_height: Cell<i32>,
    backdrop_scroll_offset: Cell<f64>,
    logo: RefCell<Option<adw::Clamp>>,
    spinner: RefCell<Option<adw::Spinner>>,
    info_slots: RefCell<BTreeMap<HeroInfoSlot, gtk::Widget>>,
    play_button: RefCell<Option<PlayButtonParts>>,
    playback_selectors: RefCell<Option<ItemPlaybackSelectors>>,
}

impl ItemHero {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hero_overlay: gtk::Overlay, backdrop_bin: adw::Bin, hero_content_box: gtk::Box,
        hero_info_box: gtk::Box, title_row: gtk::Box, actions_row: gtk::Box,
        poster_frame: FixedBin, poster_bin: adw::Bin,
    ) -> Self {
        Self {
            hero_overlay,
            backdrop_bin,
            hero_content_box,
            hero_info_box,
            title_row,
            actions_row,
            poster_frame,
            poster_bin,
            backdrop: RefCell::new(None),
            backdrop_height: Cell::new(360),
            backdrop_scroll_offset: Cell::new(0.0),
            logo: RefCell::new(None),
            spinner: RefCell::new(None),
            info_slots: RefCell::new(BTreeMap::new()),
            play_button: RefCell::new(None),
            playback_selectors: RefCell::new(None),
        }
    }

    pub fn set_poster_size(&self, width: i32, height: i32) {
        self.poster_frame.set_fixed_size(width, height);
    }

    pub fn set_poster(&self, item: &TuItem, options: CardOptions) {
        let fallback_icon = placeholder_icon_name(item);
        let Some(source) = select_picture_source(item, options) else {
            if let Some(loader) = self.poster_bin.child().and_downcast::<PictureLoader>() {
                loader.show_placeholder(fallback_icon);
            } else {
                let loader = PictureLoader::new_placeholder(fallback_icon);
                self.poster_bin.set_child(Some(&loader));
            }
            return;
        };
        if let Some(loader) = self.poster_bin.child().and_downcast::<PictureLoader>() {
            loader.set_fallback_icon_name(fallback_icon);
            loader.reload_source(source);
        } else {
            let loader = PictureLoader::new_for_source(source);
            loader.set_fallback_icon_name(fallback_icon);
            self.poster_bin.set_child(Some(&loader));
        }
    }

    pub fn has_backdrop(&self) -> bool {
        self.backdrop.borrow().is_some()
    }

    pub fn set_backdrop_paintable(&self, paintable: &gdk::Paintable) {
        let mut slot = self.backdrop.borrow_mut();
        let parts = slot.get_or_insert_with(|| {
            let picture = gtk::Picture::builder()
                .content_fit(gtk::ContentFit::Cover)
                .hexpand(true)
                .vexpand(true)
                .can_target(false)
                .build();
            let revealer = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::Crossfade)
                .transition_duration(500)
                .reveal_child(false)
                .child(&picture)
                .build();
            let faded = FadedBackdrop::new();
            faded.set_fade_height(self.backdrop_height.get());
            faded.set_scroll_offset(self.backdrop_scroll_offset.get());
            faded.set_valign(gtk::Align::Fill);
            faded.set_hexpand(true);
            faded.set_vexpand(true);
            faded.set_child(Some(revealer.upcast_ref::<gtk::Widget>()));

            self.backdrop_bin.set_child(Some(&faded));
            BackdropParts {
                faded,
                revealer,
                picture,
            }
        });

        parts.picture.set_paintable(Some(paintable));
        parts.revealer.set_reveal_child(true);
    }

    pub fn set_backdrop_height(&self, height: i32) {
        let height = height.max(120);
        if self.backdrop_height.replace(height) != height
            && let Some(parts) = self.backdrop.borrow().as_ref()
        {
            parts.faded.set_fade_height(height);
        }
    }

    pub fn set_backdrop_scroll_offset(&self, offset: f64) {
        let offset = offset.max(0.0);
        if (self.backdrop_scroll_offset.get() - offset).abs() > 0.25 {
            self.backdrop_scroll_offset.set(offset);
            if let Some(parts) = self.backdrop.borrow().as_ref() {
                parts.faded.set_scroll_offset(offset);
            }
        }
    }

    pub fn queue_backdrop_draw(&self) {
        if let Some(parts) = self.backdrop.borrow().as_ref() {
            parts.faded.queue_draw();
        }
    }

    pub fn set_logo(&self, logo_widget: Option<gtk::Widget>) {
        let mut slot = self.logo.borrow_mut();
        if let Some(old) = slot.take() {
            self.hero_overlay.remove_overlay(&old);
        }

        let Some(logo_widget) = logo_widget else {
            return;
        };

        let bin = adw::Bin::builder()
            .height_request(120)
            .child(&logo_widget)
            .build();
        bin.add_css_class("logo");
        bin.add_css_class("item-hero-logo");

        let clamp = adw::Clamp::builder()
            .maximum_size(360)
            .tightening_threshold(360)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(30)
            .margin_top(56)
            .can_target(false)
            .child(&bin)
            .build();

        self.hero_overlay.add_overlay(&clamp);
        *slot = Some(clamp);
    }

    pub fn set_loading(&self, loading: bool) {
        let mut slot = self.spinner.borrow_mut();
        if loading {
            if slot.is_none() {
                let spinner = adw::Spinner::new();
                self.title_row.append(&spinner);
                *slot = Some(spinner);
            }
        } else if let Some(spinner) = slot.take() {
            self.title_row.remove(&spinner);
        }
    }

    fn insert_info_slot(&self, slot: HeroInfoSlot, widget: gtk::Widget) {
        let mut slots = self.info_slots.borrow_mut();
        if let Some(old) = slots.remove(&slot) {
            self.hero_info_box.remove(&old);
        }
        let prev = slots
            .range(..slot)
            .next_back()
            .map(|(_, w)| w.clone())
            .unwrap_or_else(|| self.title_row.clone().upcast());
        self.hero_info_box.insert_child_after(&widget, Some(&prev));
        slots.insert(slot, widget);
    }

    fn remove_info_slot(&self, slot: HeroInfoSlot) {
        if let Some(old) = self.info_slots.borrow_mut().remove(&slot) {
            self.hero_info_box.remove(&old);
        }
    }

    pub fn set_tagline(&self, text: Option<&str>) {
        let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
            self.remove_info_slot(HeroInfoSlot::Tagline);
            return;
        };

        if let Some(label) = self
            .info_slots
            .borrow()
            .get(&HeroInfoSlot::Tagline)
            .and_then(|w| w.downcast_ref::<gtk::Label>().cloned())
        {
            label.set_text(text);
            return;
        }

        let label = gtk::Label::builder()
            .label(text)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        label.add_css_class("heading");
        label.add_css_class("dimmed");
        self.insert_info_slot(HeroInfoSlot::Tagline, label.upcast());
    }

    pub fn set_episode_line(&self, text: Option<&str>) {
        let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
            self.remove_info_slot(HeroInfoSlot::EpisodeLine);
            return;
        };

        if let Some(label) = self
            .info_slots
            .borrow()
            .get(&HeroInfoSlot::EpisodeLine)
            .and_then(|w| w.downcast_ref::<gtk::Label>().cloned())
        {
            label.set_text(text);
            return;
        }

        let label = gtk::Label::builder()
            .label(text)
            .halign(gtk::Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        label.add_css_class("title-4");
        self.insert_info_slot(HeroInfoSlot::EpisodeLine, label.upcast());
    }

    pub fn set_meta(
        &self, community_rating: Option<f32>, official_rating: Option<&str>, summary: &str,
    ) {
        let official_rating = official_rating.map(str::trim).filter(|s| !s.is_empty());
        let summary = summary.trim();

        if community_rating.is_none() && official_rating.is_none() && summary.is_empty() {
            self.remove_info_slot(HeroInfoSlot::MetaRow);
            return;
        }

        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .halign(gtk::Align::Start)
            .spacing(10)
            .build();

        if let Some(rating) = community_rating {
            let rating_box = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(4)
                .build();
            let star = gtk::Image::from_icon_name("starred-symbolic");
            let crating = gtk::Label::new(Some(&format!("{rating:.1}")));
            crating.add_css_class("heading");
            crating.add_css_class("numeric");
            rating_box.append(&star);
            rating_box.append(&crating);
            row.append(&rating_box);
        }

        if let Some(orating_text) = official_rating {
            let orating = gtk::Label::new(Some(orating_text));
            orating.add_css_class("caption-heading");
            orating.add_css_class("item-rating-badge");
            row.append(&orating);
        }

        if !summary.is_empty() {
            let line2 = gtk::Label::builder()
                .label(summary)
                .halign(gtk::Align::Start)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            line2.add_css_class("dimmed");
            line2.add_css_class("numeric");
            row.append(&line2);
        }

        self.insert_info_slot(HeroInfoSlot::MetaRow, row.upcast());
    }

    pub fn set_overview(&self, text: Option<&str>, max_lines: i32) {
        let Some(raw) = text.map(str::trim).filter(|t| !t.is_empty()) else {
            self.remove_info_slot(HeroInfoSlot::Overview);
            return;
        };
        let display = normalize_overview_single_paragraph(raw);
        if display.is_empty() {
            self.remove_info_slot(HeroInfoSlot::Overview);
            return;
        }

        if let Some(label) = self
            .info_slots
            .borrow()
            .get(&HeroInfoSlot::Overview)
            .and_then(|w| w.downcast_ref::<gtk::Label>().cloned())
        {
            label.set_text(&display);
            label.set_tooltip_text(Some(raw));
            label.set_lines(max_lines);
            return;
        }

        let attrs = gtk::pango::AttrList::new();
        attrs.insert(gtk::pango::AttrFloat::new_scale(0.95));

        let label = gtk::Label::builder()
            .label(&display)
            .tooltip_text(raw)
            .halign(gtk::Align::Fill)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(max_lines)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .attributes(&attrs)
            .build();
        label.add_css_class("dimmed");
        self.insert_info_slot(HeroInfoSlot::Overview, label.upcast());
    }

    pub fn ensure_play_button(&self, initial_sensitive: bool, on_click: impl Fn() + 'static) {
        let mut slot = self.play_button.borrow_mut();
        if slot.is_some() {
            return;
        }

        let button_content = adw::ButtonContent::builder()
            .icon_name("media-playback-start-symbolic")
            .label(gettext("Play"))
            .use_underline(true)
            .build();
        let finishes_at = gtk::Label::new(None);

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_child(&button_content);
        stack.add_child(&finishes_at);

        let button = gtk::Button::builder()
            .halign(gtk::Align::Start)
            .width_request(220)
            .height_request(46)
            .sensitive(initial_sensitive)
            .child(&stack)
            .build();
        button.add_css_class("suggested-action");
        button.add_css_class("pill");
        button.connect_clicked(move |_| on_click());

        let run_time_ticks = Rc::new(Cell::new(0u64));
        let position_ticks = Rc::new(Cell::new(0u64));

        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(glib::clone!(
            #[weak]
            stack,
            #[weak]
            finishes_at,
            #[strong]
            run_time_ticks,
            #[strong]
            position_ticks,
            move |_, _, _| {
                let total = run_time_ticks.get();
                let pos = position_ticks.get();
                if total == 0 || total <= pos {
                    return;
                }
                let Some(remaining_ns) = (total - pos)
                    .checked_mul(100)
                    .and_then(|ns| i64::try_from(ns).ok())
                else {
                    return;
                };
                let remaining_seconds = chrono::Duration::nanoseconds(remaining_ns).num_seconds();
                let target = chrono::Local::now() + chrono::Duration::seconds(remaining_seconds);
                finishes_at.set_text(
                    &gettext("Finishes at {time}")
                        .replace("{time}", &target.format("%H:%M").to_string()),
                );
                stack.set_visible_child(&finishes_at);
            }
        ));
        motion.connect_leave(glib::clone!(
            #[weak]
            stack,
            #[weak]
            button_content,
            move |_| {
                stack.set_visible_child(&button_content);
            }
        ));
        button.add_controller(motion);

        self.actions_row.prepend(&button);
        *slot = Some(PlayButtonParts {
            button,
            button_content,
            run_time_ticks,
            position_ticks,
        });
    }

    pub fn set_play_label(&self, label: &str) {
        if let Some(parts) = self.play_button.borrow().as_ref() {
            parts.button_content.set_label(label);
        }
    }

    pub fn set_play_sensitive(&self, sensitive: bool) {
        if let Some(parts) = self.play_button.borrow().as_ref() {
            parts.button.set_sensitive(sensitive);
        }
    }

    pub fn is_play_sensitive(&self) -> bool {
        self.play_button
            .borrow()
            .as_ref()
            .is_some_and(|parts| parts.button.is_sensitive())
    }

    pub fn set_finishes_at(&self, run_time_ticks: u64, position_ticks: u64) {
        if let Some(parts) = self.play_button.borrow().as_ref() {
            parts.run_time_ticks.set(run_time_ticks);
            parts.position_ticks.set(position_ticks);
        }
    }

    pub fn ensure_playback_selectors(&self) -> ItemPlaybackSelectors {
        let mut slot = self.playback_selectors.borrow_mut();
        slot.get_or_insert_with(|| {
            let selectors = ItemPlaybackSelectors::new();
            self.hero_content_box.append(&selectors);
            selectors
        })
        .clone()
    }

    pub fn playback_selectors(&self) -> Option<ItemPlaybackSelectors> {
        self.playback_selectors.borrow().clone()
    }
}

fn normalize_overview_single_paragraph(text: &str) -> String {
    text.split(['\r', '\n', '\u{2028}', '\u{2029}'])
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
