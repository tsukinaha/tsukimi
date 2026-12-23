use std::{
    cell::{
        Cell,
        RefCell,
    },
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

pub const FLIGHT_DURATION_MS: u32 = 400;
pub const PAGE_CROSSFADE_DURATION_MS: u32 = 300;
/// Subtle 2D mid-flight elevation scale (no 3D flip).
const LIFT_SCALE: f32 = 0.05;
/// Duration (in normalized flight progress) for crossfading departure -> arrival artwork.
const CROSSFADE_SPAN: f64 = 0.45;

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

/// Locates the decoded `gdk::Paintable` inside any widget subtree containing a `PictureLoader`.
pub(super) fn find_picture_paintable(root: &gtk::Widget) -> Option<gdk::Paintable> {
    if let Some(loader) = root.downcast_ref::<PictureLoader>() {
        return loader.imp().picture.paintable();
    }
    let mut child = root.first_child();
    while let Some(c) = child {
        if let Some(p) = find_picture_paintable(&c) {
            return Some(p);
        }
        child = c.next_sibling();
    }
    None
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
    /// Tracked live so the hero follows its destination if layout refines mid-flight.
    arrival_widget: glib::WeakRef<gtk::Widget>,
    arrival_radius: f32,
    /// Progress value at which the arrival paintable first became available, enabling
    /// a smooth crossfade with zero pop even if the poster finishes decoding mid-flight.
    arrival_ready_at: Cell<Option<f64>>,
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
            arrival_ready_at: Cell::new(None),
        })
    }

    pub fn take_off(&self) {
        self.link.take_off();
    }

    pub fn land(&self, stage: &gtk::Widget) {
        self.link.land(self.direction);
        if self.direction == FlightDirection::Push {
            self.link.cache_target_state(stage);
        }
    }

    /// Draws the flying shared-element poster at linear `progress` in `0.0..=1.0`.
    pub fn snapshot(&self, stage: &gtk::Widget, snapshot: &gtk::Snapshot, progress: f64) {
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

        // Soft elevation shadow peaking mid-flight and settling smoothly into `.item-poster`.
        snapshot.append_outset_shadow(
            &outline,
            &RGBA::new(0.0, 0.0, 0.0, 0.22 + 0.16 * lift),
            0.0,
            6.0 + 12.0 * lift,
            0.0,
            14.0 + 18.0 * lift,
        );

        snapshot.push_rounded_clip(&outline);

        let arrival_paintable = arrival_widget.as_ref().and_then(find_picture_paintable);
        let fade = if let Some(ref arr) = arrival_paintable
            && arr.as_ptr() != self.departure_paintable.as_ptr()
        {
            let start_p = match self.arrival_ready_at.get() {
                Some(p) => p,
                None => {
                    let p = progress.max(0.12);
                    self.arrival_ready_at.set(Some(p));
                    p
                }
            };
            let span = CROSSFADE_SPAN.min((1.0 - start_p).max(0.12));
            smoothstep(((progress - start_p) / span).clamp(0.0, 1.0))
        } else {
            0.0
        };

        if fade <= 0.001 {
            snapshot_paintable_cover(snapshot, &self.departure_paintable, draw_w, draw_h);
        } else if fade >= 0.999
            && let Some(ref arr) = arrival_paintable
        {
            snapshot_paintable_cover(snapshot, arr, draw_w, draw_h);
        } else if let Some(ref arr) = arrival_paintable {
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
