use std::cell::{
    Cell,
    RefCell,
};

use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gettextrs::gettext;
use glib::subclass::InitializingObject;
use gtk::{
    CompositeTemplate,
    gio,
    glib,
    template_callbacks,
};

use super::SelectedVideoSubInfo;
use crate::{
    client::structs::{
        Media,
        MediaStream,
    },
    ui::{
        provider::dropdown_factory::{
            DropdownList,
            DropdownListBuilder,
            factory,
        },
        widgets::item_utils::{
            make_subtitle_version_choice,
            make_video_version_choice_from_filter,
            make_video_version_choice_from_matcher,
        },
    },
};

const MAX_WIDTH_FRACTION: f64 = 0.70;

type SourceChangedCallback = Box<dyn Fn(&str)>;

fn capped_selector_width(total_width: i32, child_min_w: i32, child_nat_w: i32) -> i32 {
    let total_width = total_width.max(0);
    let max_w = (total_width as f64 * MAX_WIDTH_FRACTION).round() as i32;
    child_nat_w.min(max_w).max(child_min_w).min(total_width)
}

pub(crate) fn subtitle_display_labels(stream: &MediaStream) -> (String, Option<String>) {
    fn non_empty(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|s| !s.is_empty())
    }
    let codec_label =
        non_empty(stream.codec.as_deref()).map(|codec| match codec.to_ascii_lowercase().as_str() {
            "subrip" => "SRT".to_string(),
            "hdmv_pgs_subtitle" | "pgssub" => "PGS".to_string(),
            "dvd_subtitle" | "dvdsub" => "VOBSUB".to_string(),
            "webvtt" => "VTT".to_string(),
            "mov_text" => "TX3G".to_string(),
            other => other.to_ascii_uppercase(),
        });
    let language = non_empty(stream.display_language.as_deref())
        .or_else(|| non_empty(stream.language.as_deref()));
    let title = non_empty(stream.title.as_deref());

    let line1 = if let Some(display_title) = non_empty(stream.display_title.as_deref()) {
        display_title.to_owned()
    } else if let Some(lang) = language {
        match codec_label.as_deref() {
            Some(codec) => format!("{lang} ({codec})"),
            None => lang.to_owned(),
        }
    } else if let Some(title) = title {
        title.to_owned()
    } else if let Some(codec) = codec_label {
        codec
    } else {
        format!("{} #{}", gettext("Subtitle"), stream.index)
    };

    let line2 = title.filter(|&t| t != line1).map(ToOwned::to_owned);

    (line1, line2)
}

fn sync_selector_row(
    count: u32, container: &gtk::Box, dropdown: &gtk::DropDown, single_label: &gtk::Label,
    single_text: Option<&str>,
) -> bool {
    match count {
        0 => {
            container.set_visible(false);
            container.set_hexpand(false);
            dropdown.set_visible(false);
            single_label.set_visible(false);
            false
        }
        1 => {
            let text = single_text.unwrap_or_default().trim();
            if text.is_empty() {
                container.set_visible(false);
                container.set_hexpand(false);
                dropdown.set_visible(false);
                single_label.set_visible(false);
                return false;
            }
            container.set_visible(true);
            container.set_hexpand(false);
            dropdown.set_visible(false);
            single_label.set_text(text);
            single_label.set_tooltip_text(Some(text));
            single_label.set_visible(true);
            true
        }
        _ => {
            container.set_visible(true);
            container.set_hexpand(true);
            dropdown.set_visible(true);
            single_label.set_visible(false);
            true
        }
    }
}

mod imp {
    use super::*;

    #[derive(CompositeTemplate, Default)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/item_playback_selectors.ui")]
    pub struct ItemPlaybackSelectors {
        #[template_child]
        pub dropdown_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub video_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub namedropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub video_single_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub subdropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub subtitle_single_label: TemplateChild<gtk::Label>,

        pub videoselection: gtk::SingleSelection,
        pub subselection: gtk::SingleSelection,
        pub media_sources: RefCell<Vec<crate::client::structs::MediaSource>>,
        pub video_version_matcher: RefCell<Option<String>>,
        pub syncing_dropdowns: Cell<bool>,
        pub on_source_changed: RefCell<Option<SourceChangedCallback>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ItemPlaybackSelectors {
        const NAME: &'static str = "ItemPlaybackSelectors";
        type Type = super::ItemPlaybackSelectors;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ItemPlaybackSelectors {
        fn constructed(&self) {
            self.parent_constructed();

            let namedropdown = self.namedropdown.get();
            let subdropdown = self.subdropdown.get();
            namedropdown.set_factory(Some(&factory::<true>()));
            namedropdown.set_list_factory(Some(&factory::<false>()));
            subdropdown.set_factory(Some(&factory::<true>()));
            subdropdown.set_list_factory(Some(&factory::<false>()));
            namedropdown.set_model(Some(&self.videoselection));
            subdropdown.set_model(Some(&self.subselection));
        }

        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for ItemPlaybackSelectors {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            self.dropdown_box.child_focus(direction)
        }

        fn grab_focus(&self) -> bool {
            self.dropdown_box.grab_focus()
        }

        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if !self.obj().is_visible() {
                return (0, 0, -1, -1);
            }
            let child = self.dropdown_box.get();
            match orientation {
                gtk::Orientation::Horizontal => {
                    let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                    (min_w, nat_w, -1, -1)
                }
                gtk::Orientation::Vertical => {
                    let child_w = if for_size > 0 {
                        let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                        capped_selector_width(for_size, min_w, nat_w)
                    } else {
                        for_size
                    };
                    child.measure(gtk::Orientation::Vertical, child_w)
                }
                _ => child.measure(orientation, for_size),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let child = self.dropdown_box.get();
            let (min_w, nat_w, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
            let child_w = capped_selector_width(width, min_w, nat_w);
            child.allocate(child_w, height, baseline, None);
        }
    }
}

glib::wrapper! {
    pub struct ItemPlaybackSelectors(ObjectSubclass<imp::ItemPlaybackSelectors>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ItemPlaybackSelectors {
    fn default() -> Self {
        Self::new()
    }
}

#[template_callbacks]
impl ItemPlaybackSelectors {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_playback_info(&self, playbackinfo: &Media) {
        let imp = self.imp();
        let namedropdown = imp.namedropdown.get();
        let matcher = imp.video_version_matcher.borrow().to_owned();

        imp.media_sources
            .replace(playbackinfo.media_sources.to_owned());

        let vstore = gio::ListStore::new::<glib::BoxedAnyObject>();
        let mut v_dl = Vec::new();
        let mut objects = Vec::new();

        for (idx, media) in playbackinfo.media_sources.iter().enumerate() {
            let line2 = media
                .bit_rate
                .map(|bit_rate| format!("{:.2} Kbps", bit_rate as f64 / 1_000.0))
                .unwrap_or_default();
            let Ok(dl) = DropdownListBuilder::default()
                .line1(Some(media.name.to_owned()))
                .line2(Some(line2))
                .index(Some(idx as i64))
                .id(Some(media.id.to_owned()))
                .build()
            else {
                continue;
            };

            v_dl.push(dl.line1.to_owned().unwrap_or_default());
            objects.push(glib::BoxedAnyObject::new(dl));
        }

        let single_video_label = (v_dl.len() == 1).then(|| v_dl[0].clone());

        vstore.extend_from_slice(&objects);
        imp.syncing_dropdowns.set(true);
        imp.videoselection.set_model(Some(&vstore));

        if let Some(matcher) = matcher {
            if let Some(p) = make_video_version_choice_from_matcher(v_dl, &matcher) {
                namedropdown.set_selected(p as u32);
            }
        } else if let Some(p) = make_video_version_choice_from_filter(v_dl) {
            namedropdown.set_selected(p as u32);
        }
        imp.syncing_dropdowns.set(false);

        sync_selector_row(
            vstore.n_items(),
            &imp.video_box,
            &namedropdown,
            &imp.video_single_label,
            single_video_label.as_deref(),
        );

        self.on_video_source_selected();
    }

    pub fn selected_info(&self) -> Option<SelectedVideoSubInfo> {
        let imp = self.imp();
        let video_object = imp
            .namedropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()?;

        let sub_dl = imp
            .subdropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
            .map(|obj| obj.borrow::<DropdownList>().to_owned());

        let video_dl: std::cell::Ref<DropdownList> = video_object.borrow();
        let (sub_index, sub_lang) = sub_dl
            .map(|sub_dl| (sub_dl.index, sub_dl.sub_lang.to_owned().unwrap_or_default()))
            .unwrap_or_default();

        Some(SelectedVideoSubInfo {
            sub_index,
            video_index: video_dl.index.and_then(|i| usize::try_from(i).ok()),
            sub_lang,
            media_source_id: video_dl.id.to_owned().unwrap_or_default(),
        })
    }

    pub fn video_version_matcher(&self) -> Option<String> {
        self.imp().video_version_matcher.borrow().to_owned()
    }

    pub fn selected_source_id(&self) -> Option<String> {
        let entry = self
            .imp()
            .namedropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()?;
        let dl: std::cell::Ref<DropdownList> = entry.borrow();
        dl.id.to_owned()
    }

    pub fn connect_source_changed<F: Fn(&str) + 'static>(&self, f: F) {
        *self.imp().on_source_changed.borrow_mut() = Some(Box::new(f));
    }

    #[template_callback]
    fn on_video_source_selected_cb(&self) {
        if self.imp().syncing_dropdowns.get() {
            return;
        }
        self.on_video_source_selected();
    }

    fn on_video_source_selected(&self) {
        let imp = self.imp();
        let namedropdown = imp.namedropdown.get();
        let subdropdown = imp.subdropdown.get();

        let Some(entry) = namedropdown
            .selected_item()
            .and_downcast::<glib::BoxedAnyObject>()
        else {
            imp.subselection
                .set_model(Some(&gio::ListStore::new::<glib::BoxedAnyObject>()));
            sync_selector_row(
                0,
                &imp.subtitle_box,
                &subdropdown,
                &imp.subtitle_single_label,
                None,
            );
            self.set_visible(imp.video_box.is_visible());
            return;
        };

        let dl: std::cell::Ref<DropdownList> = entry.borrow();
        let selected = dl.id.as_deref();

        let sstore = gio::ListStore::new::<glib::BoxedAnyObject>();
        let mut objects = Vec::new();
        let mut single_subtitle_label = None;
        let mut subtitle_choice = None;

        for media in imp.media_sources.borrow().iter() {
            if selected.is_some_and(|id| id == media.id) {
                let mut lang_list = Vec::new();
                for stream in &media.media_streams {
                    if stream.stream_type == "Subtitle" {
                        let (line1, line2) = subtitle_display_labels(stream);
                        let Ok(sub_dl) = DropdownListBuilder::default()
                            .line1(Some(line1.clone()))
                            .line2(line2)
                            .sub_lang(stream.language.to_owned())
                            .index(Some(stream.index))
                            .build()
                        else {
                            continue;
                        };

                        lang_list.push((stream.index, line1));
                        objects.push(glib::BoxedAnyObject::new(sub_dl));
                    }
                }
                if lang_list.len() == 1 {
                    single_subtitle_label = Some(lang_list[0].1.clone());
                }
                subtitle_choice = make_subtitle_version_choice(lang_list);
                break;
            }
        }

        sstore.splice(0, 0, &objects);
        imp.subselection.set_model(Some(&sstore));

        if let Some(u) = subtitle_choice {
            subdropdown.set_selected(u.1 as u32);
        }

        let subtitle_visible = sync_selector_row(
            sstore.n_items(),
            &imp.subtitle_box,
            &subdropdown,
            &imp.subtitle_single_label,
            single_subtitle_label.as_deref(),
        );
        self.set_visible(imp.video_box.is_visible() || subtitle_visible);

        imp.video_version_matcher.replace(dl.line1.to_owned());
        if let Some(id) = selected
            && let Some(cb) = imp.on_source_changed.borrow().as_ref()
        {
            cb(id);
        }
    }
}
