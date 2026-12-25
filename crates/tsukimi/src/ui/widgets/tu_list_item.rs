use std::cell::RefCell;

use super::{
    song_widget::format_duration,
    tu_item::{
        CardOptions,
        CardShape,
        TuItemBasic,
        TuItemMenuPrelude,
        TuItemOverlay,
        TuItemOverlayPrelude,
        TuItemProgressbarAnimation,
    },
};
use crate::ui::provider::tu_item::{
    TuItem,
    item_type::*,
};
use adw::prelude::*;
use glib::Object;
use gtk::{
    gio,
    glib,
    glib::subclass::types::ObjectSubclassIsExt,
    template_callbacks,
};

pub mod imp {
    use std::cell::{
        Cell,
        RefCell,
    };

    use adw::{
        prelude::*,
        subclass::prelude::*,
    };
    use glib::subclass::InitializingObject;
    use gtk::{
        CompositeTemplate,
        PopoverMenu,
        gdk,
        glib,
        graphene,
        gsk,
    };

    use crate::ui::{
        SETTINGS,
        provider::tu_item::TuItem,
        widgets::{
            circular_progress_bin::CircularProgressBin,
            fixed_bin::FixedBin,
            hover_scale::HoverScale,
            picture_loader::PictureLoader,
            tu_item::TuItemAction,
        },
    };

    use super::CardOptions;

    pub struct BackdropNodeCache {
        node: gsk::RenderNode,
        /// Validity key: (width_px, height_px, is_dark, paintable_ptr)
        key: (i32, i32, bool, usize),
    }

    pub(super) struct DefaultTrueCell(Cell<bool>);

    impl Default for DefaultTrueCell {
        fn default() -> Self {
            Self(Cell::new(true))
        }
    }

    impl DefaultTrueCell {
        pub(super) fn get(&self) -> bool {
            self.0.get()
        }

        fn replace(&self, value: bool) -> bool {
            self.0.replace(value)
        }
    }

    // Object holding the state
    #[derive(CompositeTemplate, Default, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/listitem.ui")]
    #[properties(wrapper_type = super::TuListItem)]
    pub struct TuListItem {
        #[property(get, set = Self::set_item)]
        pub item: RefCell<TuItem>,
        pub card_options: Cell<CardOptions>,
        pub popover: RefCell<Option<PopoverMenu>>,
        #[template_child]
        pub card_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub integrated_title_slot: TemplateChild<gtk::Box>,
        #[template_child]
        pub separated_title_slot: TemplateChild<gtk::Box>,
        #[template_child]
        pub title_box: TemplateChild<gtk::Box>,
        pub(super) title_is_integrated: DefaultTrueCell,
        #[template_child]
        pub title: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle: TemplateChild<gtk::Label>,
        #[template_child]
        pub item_frame: TemplateChild<FixedBin>,
        #[template_child]
        pub cover_frame: TemplateChild<FixedBin>,
        #[template_child]
        pub overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub played_mark: TemplateChild<gtk::Button>,
        #[template_child]
        pub folder_mark: TemplateChild<gtk::Button>,
        #[template_child]
        pub play_progress: TemplateChild<CircularProgressBin>,
        #[template_child]
        pub direct_play_button: TemplateChild<gtk::Button>,

        #[template_child]
        pub hover_scale: TemplateChild<HoverScale>,

        pub backdrop_cache: RefCell<Option<BackdropNodeCache>>,
        pub is_dark: Cell<bool>,
        pub dark_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub text_display_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub card_style_handler: RefCell<Option<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TuListItem {
        const NAME: &'static str = "TuListItem";
        type Type = super::TuListItem;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            CircularProgressBin::ensure_type();
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for TuListItem {
        fn constructed(&self) {
            self.parent_constructed();

            let style_manager = adw::StyleManager::default();
            self.is_dark.set(style_manager.is_dark());
            let obj = self.obj();

            self.update_item_card_style();

            let dark_handler = style_manager.connect_dark_notify(glib::clone!(
                #[weak]
                obj,
                move |sm| {
                    obj.imp().is_dark.set(sm.is_dark());
                    obj.queue_draw();
                }
            ));
            self.dark_handler.replace(Some(dark_handler));

            self.hover_scale.set_underlay(glib::clone!(
                #[weak]
                obj,
                move |snapshot| {
                    obj.imp().draw_backdrop(snapshot);
                }
            ));

            obj.add_controller(obj.gesture_click());
            obj.set_has_tooltip(true);
            obj.connect_query_tooltip(|obj, _, _, _, tooltip| {
                let name = obj.item().name();
                if name.is_empty() {
                    return false;
                }
                tooltip.set_text(Some(&name));
                true
            });

            let text_display_handler = SETTINGS.connect_changed(
                Some("item-text-display"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |_, _| obj.update_title()
                ),
            );
            self.text_display_handler
                .replace(Some(text_display_handler));

            let card_style_handler = SETTINGS.connect_changed(
                Some("item-card-style"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |_, _| {
                        obj.imp().update_item_card_style();
                        obj.queue_draw();
                    }
                ),
            );
            self.card_style_handler.replace(Some(card_style_handler));
        }

        fn dispose(&self) {
            if let Some(id) = self.dark_handler.borrow_mut().take() {
                adw::StyleManager::default().disconnect(id);
            }
            if let Some(id) = self.text_display_handler.borrow_mut().take() {
                SETTINGS.disconnect(id);
            }
            if let Some(id) = self.card_style_handler.borrow_mut().take() {
                SETTINGS.disconnect(id);
            }
            if let Some(popover) = self.popover.borrow_mut().take() {
                popover.unparent();
            }
        }
    }

    impl WidgetImpl for TuListItem {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();
            if !obj.is_focusable() {
                return self.parent_focus(direction);
            }

            if obj.is_focus() {
                return match direction {
                    gtk::DirectionType::TabForward => self.parent_focus(direction),
                    _ => false,
                };
            }

            if obj.focus_child().is_some() {
                if self.parent_focus(direction) {
                    return true;
                }
                return match direction {
                    gtk::DirectionType::TabBackward => self.grab_focus_self(),
                    _ => false,
                };
            }

            match direction {
                gtk::DirectionType::TabBackward => {
                    if self.parent_focus(direction) {
                        true
                    } else {
                        self.grab_focus_self()
                    }
                }
                _ => self.grab_focus_self(),
            }
        }

        fn grab_focus(&self) -> bool {
            if self.obj().is_focusable() {
                self.grab_focus_self()
            } else {
                self.parent_grab_focus()
            }
        }
    }

    impl TuListItem {
        fn grab_focus_self(&self) -> bool {
            let obj = self.obj();
            if !obj.is_focusable() || !obj.can_focus() || !obj.is_sensitive() || !obj.is_mapped() {
                return false;
            }
            let Some(root) = obj.root() else {
                return false;
            };
            root.set_focus(Some(&*obj));
            true
        }

        fn update_item_card_style(&self) {
            let integrated = SETTINGS.item_card_style_is_integrated();

            if self.title_is_integrated.replace(integrated) != integrated {
                self.title_box.unparent();
                if integrated {
                    self.integrated_title_slot.append(&*self.title_box);
                } else {
                    self.separated_title_slot.append(&*self.title_box);
                }
            }

            if integrated {
                self.card_box.add_css_class("tu-list-item-card");
            } else {
                self.card_box.remove_css_class("tu-list-item-card");
            }
            self.update_cover_shadow(integrated);
            self.update_title_slot_visibility(integrated, self.title.get_visible());
        }

        fn update_cover_shadow(&self, integrated: bool) {
            if integrated {
                self.cover_frame.add_css_class("inbox");
            } else {
                self.cover_frame.remove_css_class("inbox");
            }
        }

        pub(super) fn update_title_slot_visibility(&self, integrated: bool, has_title: bool) {
            self.integrated_title_slot
                .set_visible(integrated && has_title);
            self.separated_title_slot
                .set_visible(!integrated && has_title);
        }

        fn draw_backdrop(&self, snapshot: &gtk::Snapshot) {
            if !self.title_is_integrated.get() || !self.title_box.is_visible() {
                return;
            }

            let Some((paintable, pic_bounds)) = self.compute_blur_info() else {
                return;
            };

            let hover_scale = self.hover_scale.get();
            let w = pic_bounds.width() as i32;
            let h = hover_scale.height();
            let key = (w, h, self.is_dark.get(), paintable.as_ptr() as usize);

            let stale = self
                .backdrop_cache
                .borrow()
                .as_ref()
                .is_none_or(|c| c.key != key);
            if stale {
                *self.backdrop_cache.borrow_mut() =
                    self.build_backdrop_node(&paintable, &pic_bounds, w as f32, h as f32);
            }

            if let Some(cache) = self.backdrop_cache.borrow().as_ref() {
                snapshot.append_node(&cache.node);
            }
        }

        fn compute_blur_info(&self) -> Option<(gdk::Paintable, graphene::Rect)> {
            let hover_scale = self.hover_scale.get();
            let picture_loader = self.overlay.child()?.downcast::<PictureLoader>().ok()?;
            let paintable = picture_loader.imp().picture.paintable()?;
            let pic_bounds = picture_loader.compute_bounds(&hover_scale)?;

            Some((paintable, pic_bounds))
        }

        fn build_backdrop_node(
            &self, paintable: &gdk::Paintable, pic_bounds: &graphene::Rect, widget_w: f32,
            widget_h: f32,
        ) -> Option<BackdropNodeCache> {
            const CORNER_RADIUS: f32 = 10.0;
            const BLUR_RADIUS: f64 = 20.0;

            let pic_bottom = pic_bounds.y() + pic_bounds.height();
            let backdrop_y = pic_bottom - CORNER_RADIUS;
            let backdrop_h = widget_h - backdrop_y;

            if backdrop_h <= 0.0 {
                return None;
            }

            let backdrop_rect = graphene::Rect::new(0.0, backdrop_y, widget_w, backdrop_h);
            let rounded = gsk::RoundedRect::new(
                backdrop_rect,
                graphene::Size::new(0.0, 0.0),
                graphene::Size::new(0.0, 0.0),
                graphene::Size::new(CORNER_RADIUS, CORNER_RADIUS),
                graphene::Size::new(CORNER_RADIUS, CORNER_RADIUS),
            );

            let sub = gtk::Snapshot::new();
            sub.push_rounded_clip(&rounded);
            sub.push_blur(BLUR_RADIUS);

            let pic_w = pic_bounds.width();
            let pic_h = pic_bounds.height();
            let scale = if pic_w > 0.0 { widget_w / pic_w } else { 1.0 };
            let draw_y = widget_h - pic_h * scale;

            sub.save();
            sub.translate(&graphene::Point::new(0.0, draw_y));
            sub.scale(scale, scale);
            paintable.snapshot(
                sub.upcast_ref::<gdk::Snapshot>(),
                pic_w as f64,
                pic_h as f64,
            );
            sub.restore();
            sub.pop(); // blur

            let stops = if self.is_dark.get() {
                [
                    gsk::ColorStop::new(0.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.35)),
                    gsk::ColorStop::new(1.0, gdk::RGBA::new(0.0, 0.0, 0.0, 0.45)),
                ]
            } else {
                [
                    gsk::ColorStop::new(0.0, gdk::RGBA::new(1.0, 1.0, 1.0, 0.15)),
                    gsk::ColorStop::new(1.0, gdk::RGBA::new(1.0, 1.0, 1.0, 0.25)),
                ]
            };
            sub.append_linear_gradient(
                &backdrop_rect,
                &graphene::Point::new(0.0, backdrop_y),
                &graphene::Point::new(0.0, backdrop_y + backdrop_h),
                &stops,
            );
            sub.pop(); // rounded clip

            let node = sub.to_node()?;
            let key = (
                widget_w as i32,
                widget_h as i32,
                self.is_dark.get(),
                paintable.as_ptr() as usize,
            );
            Some(BackdropNodeCache { node, key })
        }
    }

    impl BinImpl for TuListItem {}

    impl TuListItem {
        pub fn set_item(&self, item: TuItem) {
            let obj = self.obj();
            self.cover_frame.set_opacity(1.0);
            self.item.replace(item);
            obj.refresh_item();
        }
    }
}

glib::wrapper! {
    pub struct TuListItem(ObjectSubclass<imp::TuListItem>)
        @extends adw::Bin, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl TuItemBasic for TuListItem {
    fn item(&self) -> TuItem {
        self.item()
    }
}

impl TuItemOverlayPrelude for TuListItem {
    fn overlay(&self) -> gtk::Overlay {
        self.imp().overlay.get()
    }

    fn card_options_ext(&self, item: &TuItem) -> CardOptions {
        CardOptions {
            shape: self.effective_card_shape(item),
            ..self.card_options()
        }
    }
}

impl TuItemMenuPrelude for TuListItem {
    fn popover(&self) -> &RefCell<Option<gtk::PopoverMenu>> {
        &self.imp().popover
    }
}

impl TuItemProgressbarAnimation for TuListItem {
    fn set_progress(&self, percentage: f64) {
        if percentage <= 0.0 {
            self.clear_progress();
            return;
        }
        self.imp()
            .play_progress
            .animate_to((percentage / 100.0).clamp(0.0, 1.0));
    }

    fn clear_progress(&self) {
        self.imp().play_progress.clear();
    }
}

impl Default for TuListItem {
    fn default() -> Self {
        Object::new()
    }
}

#[template_callbacks]
impl TuListItem {
    pub fn new(item: TuItem) -> Self {
        Object::builder().property("item", item).build()
    }

    pub fn set_card_options(&self, options: CardOptions) {
        self.imp().card_options.set(options);
    }

    pub fn hero_cover_widget(&self) -> gtk::Widget {
        self.imp().cover_frame.clone().upcast()
    }

    pub fn set_hero_cover_hidden(&self, hidden: bool) {
        self.imp()
            .cover_frame
            .set_opacity(if hidden { 0.0 } else { 1.0 });
    }

    pub fn reset_hover_for_hero(&self) {
        self.imp().hover_scale.reset_hover();
    }

    fn card_options(&self) -> CardOptions {
        self.imp().card_options.get()
    }

    fn update_title(&self) {
        let imp = self.imp();
        let item = self.item();
        let has_title = if let Some(title) = item.list_item_title() {
            imp.title.set_text(&title);
            imp.title.set_visible(true);
            if let Some(subtitle) = item.list_item_subtitle() {
                imp.subtitle.set_text(&subtitle);
                imp.subtitle.set_visible(true);
            } else {
                imp.subtitle.set_visible(false);
            }
            true
        } else {
            imp.title.set_visible(false);
            imp.subtitle.set_visible(false);
            false
        };

        imp.update_title_slot_visibility(imp.title_is_integrated.get(), has_title);
    }

    pub fn refresh_item(&self) {
        let imp = self.imp();
        let item = self.item();

        self.set_picture();

        let (w, h) = self.effective_card_shape(&item).size();

        //  - - - - - - - - - - - - - - -
        // |      |      |       |
        // |      |      |       |
        // | cover frame |       |
        // |      |      |       |
        // |      |      |       |
        //  - - - - - - -    item frame
        // |             |       |
        // |-item frame--|       |
        // |             |       |
        //  - - - - - - - - - - - - - - -
        imp.item_frame.set_fixed_size(w, 0);
        imp.cover_frame.set_fixed_size(w, h);

        if let Some(p) = item.fmt_percentage() {
            self.set_progress(p);
        } else {
            self.clear_progress();
        }

        imp.played_mark.set_visible(item.has_played_mark());

        imp.folder_mark.set_visible(item.has_folder_mark());

        imp.play_progress.set_visible(item.has_direct_play_mark());

        self.update_title();
    }

    pub fn unbind_item(&self) {
        let imp = self.imp();
        imp.cover_frame.set_opacity(1.0);
        imp.hover_scale.reset_hover();

        if let Some(child) = imp.overlay.child() {
            super::picture_loader::PictureLoader::reset_in(&child);
        }
    }

    fn effective_card_shape(&self, item: &TuItem) -> CardShape {
        match self.card_options().shape {
            CardShape::Auto => match item.item_type().as_str() {
                MOVIE | SERIES | BOX_SET | ACTOR | PERSON | DIRECTOR | WRITER | PRODUCER
                | GUEST_STAR | SEASON => CardShape::Portrait,
                VIDEO | MUSIC_VIDEO | ADULT_VIDEO | TV_CHANNEL | COLLECTION_FOLDER | EPISODE
                | USER_VIEW => CardShape::Backdrop,
                _ => CardShape::Square,
            },
            card_shape => card_shape,
        }
    }

    #[template_callback]
    fn on_play_query_tooltip(
        &self, _x: i32, _y: i32, _keyboard_mode: bool, tooltip: &gtk::Tooltip,
    ) -> bool {
        let item = self.item();
        let total_ticks = item.run_time_ticks();
        let pos_ticks = item.playback_position_ticks();

        if total_ticks > 0 {
            let total_secs = (total_ticks / 10_000_000) as i64;
            let pos_secs = if pos_ticks > 0 {
                (pos_ticks / 10_000_000) as i64
            } else if item.played_percentage() > 0.0 {
                ((total_secs as f64) * (item.played_percentage() / 100.0)).round() as i64
            } else {
                0
            }
            .clamp(0, total_secs);
            tooltip.set_text(Some(&format!(
                "{} / {}",
                format_duration(pos_secs),
                format_duration(total_secs)
            )));
            return true;
        }

        if pos_ticks > 0 {
            tooltip.set_text(Some(&format_duration((pos_ticks / 10_000_000) as i64)));
            return true;
        }

        false
    }

    #[template_callback]
    async fn on_play_clicked(&self) {
        let item = self.item();
        if !item.can_direct_play() {
            return;
        }
        item.play_video(self).await;
    }
}
