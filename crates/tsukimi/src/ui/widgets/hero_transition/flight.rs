use std::{
    cell::RefCell,
    f32::consts::PI,
};

use adw::prelude::*;
use gtk::{
    gdk::{
        self,
        RGBA,
    },
    glib,
    graphene::{
        Point,
        Rect,
    },
    gsk::{
        self,
        RoundedRect,
    },
    subclass::prelude::*,
};

use super::HeroTarget;
use crate::ui::widgets::{
    picture_loader::PictureLoader,
    tu_list_item::TuListItem,
};

pub const FLIGHT_DURATION_MS: u32 = 300;
pub const PAGE_CROSSFADE_DURATION_MS: u32 = 300;
/// Duration of the poster crossfade once the destination image has finished loading.
pub const ARTWORK_CROSSFADE_DURATION_MS: u32 = 220;
/// Subtle 2D mid-flight elevation scale (no 3D flip).
const LIFT_SCALE: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlightDirection {
    Push,
    Pop,
}

/// Source widget metadata captured when activating a card.
#[derive(Clone)]
pub struct HeroSource {
    /// Logical item ID used to validate recycled list/grid widgets on pop.
    pub item_id: String,
    /// Optional owning `TuListItem` (for resetting hover and validating recycling).
    pub list_item: Option<glib::WeakRef<TuListItem>>,
    /// The pure artwork container widget (e.g. `cover_frame`) whose bounds and visibility
    /// participate in the hero flight.
    pub cover_widget: glib::WeakRef<gtk::Widget>,
    /// Corner radius matching the cover's CSS `border-radius`.
    pub corner_radius: f32,
}

impl HeroSource {
    pub fn set_hidden(&self, hidden: bool) {
        if let Some(list_item) = self.list_item.as_ref().and_then(|w| w.upgrade()) {
            if hidden {
                list_item.reset_hover_for_hero();
            }
            // Only toggle opacity if this recycled widget still represents our item.
            if list_item.item().id() == self.item_id {
                list_item.set_hero_cover_hidden(hidden);
            }
            return;
        }
        if let Some(cover) = self.cover_widget.upgrade() {
            if hidden
                && let Some(carousel) = cover
                    .ancestor(crate::ui::widgets::resume_carousel::ResumeCarousel::static_type())
                    .and_downcast::<crate::ui::widgets::resume_carousel::ResumeCarousel>()
            {
                carousel.reset_hover_for_hero();
            }
            cover.set_opacity(if hidden { 0.0 } else { 1.0 });
        }
    }

    pub fn is_valid_for_pop(&self, visible_page: &adw::NavigationPage) -> bool {
        let Some(cover) = self.cover_widget.upgrade() else {
            return false;
        };
        if !cover.is_ancestor(visible_page) {
            return false;
        }
        if let Some(carousel) = cover
            .ancestor(crate::ui::widgets::resume_carousel::ResumeCarousel::static_type())
            .and_downcast::<crate::ui::widgets::resume_carousel::ResumeCarousel>()
            && carousel.active_item_id().as_deref() != Some(self.item_id.as_str())
        {
            return false;
        }
        if let Some(list_item) = self.list_item.as_ref().and_then(|w| w.upgrade())
            && list_item.item().id() != self.item_id
        {
            return false;
        }
        true
    }
}

/// A link between a source card and the pushed `NavigationPage` / `HeroTarget`.
#[derive(Clone)]
pub struct HeroLink {
    pub source: HeroSource,
    pub page: adw::NavigationPage,
    pub target: HeroTarget,
    /// Cached bounds and artwork of `target` from its last painted frame, so `Pop`
    /// launches accurately even after `AdwNavigationView` switches immediately for crossfade.
    pub last_target_rect: RefCell<Option<Rect>>,
    pub last_target_paintable: RefCell<Option<gdk::Paintable>>,
}

impl HeroLink {
    pub fn take_off(&self) {
        self.source.set_hidden(true);
        self.target.set_hero_hidden(true);
    }

    pub fn land(&self, direction: FlightDirection) {
        self.target.set_hero_hidden(false);
        if direction == FlightDirection::Pop {
            self.source.set_hidden(false);
        }
    }

    pub fn cache_target_state(&self, stage: &gtk::Widget) {
        if !self.target.is_mapped() {
            return;
        }
        let target_w = self.target.clone().upcast::<gtk::Widget>();
        *self.last_target_rect.borrow_mut() = target_w.compute_bounds(stage);
        if let Some(paintable) = find_picture_paintable(&target_w) {
            *self.last_target_paintable.borrow_mut() = Some(paintable);
        }
    }
}

/// Locates the `PictureLoader` inside any widget subtree.
fn find_picture_loader(root: &gtk::Widget) -> Option<PictureLoader> {
    if let Some(loader) = root.downcast_ref::<PictureLoader>() {
        return Some(loader.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Some(loader) = find_picture_loader(&c) {
            return Some(loader);
        }
        child = c.next_sibling();
    }
    None
}

/// Locates a direct `gtk::Picture` inside any widget subtree.
fn find_picture(root: &gtk::Widget) -> Option<gtk::Picture> {
    if let Some(picture) = root.downcast_ref::<gtk::Picture>() {
        return Some(picture.clone());
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Some(picture) = find_picture(&c) {
            return Some(picture);
        }
        child = c.next_sibling();
    }
    None
}

/// Locates the decoded `gdk::Paintable` inside any widget subtree containing a `PictureLoader`
/// or a direct `gtk::Picture`.
pub(super) fn find_picture_paintable(root: &gtk::Widget) -> Option<gdk::Paintable> {
    if let Some(loader) = find_picture_loader(root) {
        return loader.imp().picture.paintable();
    }
    find_picture(root)?.paintable()
}

/// Renders `paintable` with uniform `ContentFit::Cover` centered inside `(box_w, box_h)`
/// so morphing between mismatched aspect ratios (e.g. 16:9 -> 2:3) never stretches or squishes.
fn snapshot_paintable_cover(
    snapshot: &gtk::Snapshot, paintable: &gdk::Paintable, box_w: f32, box_h: f32,
) {
    let iw = paintable.intrinsic_width() as f32;
    let ih = paintable.intrinsic_height() as f32;

    if iw <= 0.0 || ih <= 0.0 {
        paintable.snapshot(snapshot, f64::from(box_w), f64::from(box_h));
        return;
    }

    let scale = (box_w / iw).max(box_h / ih);
    let draw_w = iw * scale;
    let draw_h = ih * scale;
    let offset_x = (box_w - draw_w) * 0.5;
    let offset_y = (box_h - draw_h) * 0.5;

    snapshot.save();
    snapshot.translate(&Point::new(offset_x, offset_y));
    paintable.snapshot(snapshot, f64::from(draw_w), f64::from(draw_h));
    snapshot.restore();
}

/// Captures a frozen snapshot of `widget` as a fallback when no decoded `PictureLoader`
/// paintable is available yet.
fn capture_widget_paintable(widget: &gtk::Widget) -> Option<gdk::Paintable> {
    if let Some(paintable) = find_picture_paintable(widget) {
        return Some(paintable);
    }
    let wp = gtk::WidgetPaintable::new(Some(widget));
    let img = wp.current_image();
    (img.intrinsic_width() > 0 && img.intrinsic_height() > 0).then_some(img)
}

/// A shared-element hero currently flying across `HeroStage`.
pub struct Flight {
    link: HeroLink,
    direction: FlightDirection,
    /// Frozen at take-off in `stage` coordinates.
    departure: Rect,
    departure_radius: f32,
    departure_paintable: gdk::Paintable,
    /// Tracked live so the hero follows its destination if layout refines or scrolls.
    arrival_widget: glib::WeakRef<gtk::Widget>,
    arrival_radius: f32,
    /// Locked once the arrival paintable finishes decoding so crossfade runs smoothly.
    arrival_paintable: RefCell<Option<gdk::Paintable>>,
}

impl Flight {
    pub fn new(link: &HeroLink, direction: FlightDirection, stage: &gtk::Widget) -> Option<Self> {
        let (from_widget, from_radius, to_widget, to_radius) = match direction {
            FlightDirection::Push => {
                let from = link.source.cover_widget.upgrade()?;
                let to = link.target.clone().upcast::<gtk::Widget>();
                (
                    from,
                    link.source.corner_radius,
                    to,
                    link.target.corner_radius(),
                )
            }
            FlightDirection::Pop => {
                let from = link.target.clone().upcast::<gtk::Widget>();
                let to = link.source.cover_widget.upgrade()?;
                (
                    from,
                    link.target.corner_radius(),
                    to,
                    link.source.corner_radius,
                )
            }
        };

        let departure = from_widget
            .compute_bounds(stage)
            .filter(|r| r.width() > 1.0 && r.height() > 1.0)
            .or_else(|| {
                (direction == FlightDirection::Pop)
                    .then(|| *link.last_target_rect.borrow())
                    .flatten()
                    .filter(|r| r.width() > 1.0 && r.height() > 1.0)
            })?;

        // Ensure the departure rect actually intersects the stage viewport.
        let stage_w = stage.width() as f32;
        let stage_h = stage.height() as f32;
        if departure.x() + departure.width() <= 0.0
            || departure.x() >= stage_w
            || departure.y() + departure.height() <= 0.0
            || departure.y() >= stage_h
        {
            return None;
        }

        let departure_paintable = capture_widget_paintable(&from_widget).or_else(|| {
            (direction == FlightDirection::Pop)
                .then(|| link.last_target_paintable.borrow().clone())
                .flatten()
        })?;

        Some(Self {
            link: link.clone(),
            direction,
            departure,
            departure_radius: from_radius,
            departure_paintable,
            arrival_widget: to_widget.downgrade(),
            arrival_radius: to_radius,
            arrival_paintable: RefCell::new(None),
        })
    }

    pub fn take_off(&self) {
        self.link.take_off();
    }

    pub fn land(&self, stage: &gtk::Widget) {
        self.reveal_arrival_immediately();
        self.link.land(self.direction);
        if self.direction == FlightDirection::Push {
            self.link.cache_target_state(stage);
        }
    }

    /// Returns `true` once the destination widget's `PictureLoader` has a decoded paintable
    /// (and latches it for crossfading).
    pub fn poll_arrival_ready(&self) -> bool {
        if self.arrival_paintable.borrow().is_some() {
            return true;
        }
        let Some(arrival_widget) = self.arrival_widget.upgrade() else {
            return false;
        };
        if let Some(paintable) = find_picture_paintable(&arrival_widget) {
            self.arrival_paintable.replace(Some(paintable));
            return true;
        }
        false
    }

    /// Returns `true` if the destination `PictureLoader` reported a load failure or the
    /// arrival widget disappeared.
    pub fn is_arrival_broken(&self) -> bool {
        let Some(arrival_widget) = self.arrival_widget.upgrade() else {
            return true;
        };
        find_picture_loader(&arrival_widget).is_some_and(|loader| loader.imp().broken.is_visible())
    }

    /// Returns `true` if departure and arrival point to the exact same `Paintable` instance.
    pub fn is_same_paintable(&self) -> bool {
        self.arrival_paintable
            .borrow()
            .as_ref()
            .is_some_and(|arr| arr.as_ptr() == self.departure_paintable.as_ptr())
    }

    /// Snaps the destination `PictureLoader`'s internal 500ms revealer to 100% opaque so
    /// revealing `HeroTarget` underneath produces zero opacity dip.
    pub fn reveal_arrival_immediately(&self) {
        if let Some(arrival_widget) = self.arrival_widget.upgrade()
            && let Some(loader) = find_picture_loader(&arrival_widget)
        {
            loader.reveal_immediately();
        }
    }

    /// Draws the hero at flight `progress` (`0.0..=1.0`) and artwork `crossfade` (`0.0..=1.0`).
    /// `crossfade` stays at `0.0` until the destination image is loaded and ready.
    pub fn snapshot(
        &self, stage: &gtk::Widget, snapshot: &gtk::Snapshot, progress: f64, crossfade: f64,
    ) {
        let progress = progress.clamp(0.0, 1.0);
        let travel = ease_out_cubic(progress as f32);
        let lift = (PI * progress as f32).sin().max(0.0);

        let arrival_widget = self.arrival_widget.upgrade();
        let arrival_rect = arrival_widget
            .as_ref()
            .and_then(|w| w.compute_bounds(stage))
            .filter(|r| r.width() > 1.0 && r.height() > 1.0)
            .unwrap_or(self.departure);

        let rect = self.departure.interpolate(&arrival_rect, f64::from(travel));
        let radius = self.departure_radius + (self.arrival_radius - self.departure_radius) * travel;

        let base_w = rect.width();
        let base_h = rect.height();
        if base_w <= 1.0 || base_h <= 1.0 {
            return;
        }

        // Pure 2D center-anchored lift scale (zero 3D perspective artifacts).
        let scale = 1.0 + LIFT_SCALE * lift;
        let draw_w = base_w * scale;
        let draw_h = base_h * scale;
        let draw_x = rect.x() - (draw_w - base_w) * 0.5;
        let draw_y = rect.y() - (draw_h - base_h) * 0.5;
        let draw_radius = radius * scale;

        let local_rect = Rect::new(0.0, 0.0, draw_w, draw_h);
        let outline = RoundedRect::from_rect(local_rect, draw_radius);

        snapshot.save();
        snapshot.translate(&Point::new(draw_x, draw_y));

        // Shadow matches `.item-poster` (`0 8px 28px rgba(0, 0, 0, 0.34)`) at rest on Push
        // so handing off to `HeroTarget` has zero shadow pop.
        let (rest_alpha, rest_y, rest_blur) = match self.direction {
            FlightDirection::Push => (
                0.20 + 0.14 * travel,
                6.0 + 2.0 * travel,
                14.0 + 14.0 * travel,
            ),
            FlightDirection::Pop => (
                0.34 - 0.14 * travel,
                8.0 - 2.0 * travel,
                28.0 - 14.0 * travel,
            ),
        };
        snapshot.append_outset_shadow(
            &outline,
            &RGBA::new(0.0, 0.0, 0.0, (rest_alpha + 0.10 * lift).min(0.45)),
            0.0,
            rest_y + 10.0 * lift,
            0.0,
            rest_blur + 12.0 * lift,
        );

        snapshot.push_rounded_clip(&outline);

        let fade = smoothstep(crossfade);
        let arrival_paintable = self.arrival_paintable.borrow();

        if fade <= 0.001 || arrival_paintable.is_none() {
            snapshot_paintable_cover(snapshot, &self.departure_paintable, draw_w, draw_h);
        } else if fade >= 0.999
            && let Some(ref arr) = *arrival_paintable
        {
            snapshot_paintable_cover(snapshot, arr, draw_w, draw_h);
        } else if let Some(ref arr) = *arrival_paintable {
            // True GPU crossfade between aspect-ratio-safe Cover layers.
            let dep_snap = gtk::Snapshot::new();
            snapshot_paintable_cover(&dep_snap, &self.departure_paintable, draw_w, draw_h);
            let arr_snap = gtk::Snapshot::new();
            snapshot_paintable_cover(&arr_snap, arr, draw_w, draw_h);

            match (dep_snap.to_node(), arr_snap.to_node()) {
                (Some(dep_node), Some(arr_node)) => {
                    snapshot.append_node(gsk::CrossFadeNode::new(dep_node, arr_node, fade as f32));
                }
                (Some(dep_node), None) => snapshot.append_node(dep_node),
                (None, Some(arr_node)) => snapshot.append_node(arr_node),
                (None, None) => {}
            }
        }

        snapshot.pop();
        snapshot.restore();
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

pub(super) fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
