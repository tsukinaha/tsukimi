use std::{
    cell::{
        Cell,
        RefCell,
    },
    sync::OnceLock,
};

use gtk::{
    gdk,
    glib::{
        self,
        subclass::Signal,
    },
    graphene,
    gsk,
    prelude::*,
    subclass::prelude::*,
};

const DRAG_THRESHOLD_PX: f64 = 6.0;
const SWAP_HYSTERESIS_PX: f64 = 2.0;

// Critically-damped spring parameters for crisp, natural motion.
const POS_SPRING_STIFFNESS: f64 = 380.0;
const POS_SPRING_DAMPING: f64 = 39.0;

const LIFT_SPRING_STIFFNESS: f64 = 460.0;
const LIFT_SPRING_DAMPING: f64 = 42.0;

const AUTO_SCROLL_EDGE_PX: f64 = 64.0;
const AUTO_SCROLL_MAX_SPEED_PX_PER_SEC: f64 = 720.0;

#[derive(Debug)]
struct ChildEntry {
    widget: gtk::Widget,
    handle: Option<glib::WeakRef<gtk::Widget>>,
    slot_pos: f64,
    size: f64,
    visual_offset: f64,
    velocity: f64,
    lift: f64,
    lift_velocity: f64,
}

impl ChildEntry {
    fn new(widget: gtk::Widget) -> Self {
        Self {
            widget,
            handle: None,
            slot_pos: 0.0,
            size: 0.0,
            visual_offset: 0.0,
            velocity: 0.0,
            lift: 0.0,
            lift_velocity: 0.0,
        }
    }

    fn is_interactive_slot(&self) -> bool {
        self.widget.should_layout() && self.size > 1.0
    }
}

#[derive(Debug, Clone)]
struct DragSession {
    widget: gtk::Widget,
    initial_index: usize,
    current_index: usize,
    start_x: f64,
    start_y: f64,
    start_slot_pos: f64,
    last_drag_delta: f64,
    pending_scroll_shift: f64,
    active: bool,
}

fn step_spring(
    value: &mut f64, velocity: &mut f64, target: f64, stiffness: f64, damping: f64, dt: f64,
) {
    // Sub-step to guarantee numerical stability even on slow/stuttered frames.
    let substeps = ((dt / 0.008).ceil() as u32).clamp(1, 4);
    let sub_dt = dt / f64::from(substeps);
    for _ in 0..substeps {
        let accel = -stiffness * (*value - target) - damping * *velocity;
        *velocity += accel * sub_dt;
        *value += *velocity * sub_dt;
    }
}

/// Computes the new index for `drag_index` given its current leading-edge `drag_pos`
/// and each active slot's `(entry_index, slot_pos, size)` in current order.
fn compute_swap_target(
    active_slots: &[(usize, f64, f64)], drag_entry_index: usize, drag_pos: f64, drag_size: f64,
) -> Option<usize> {
    let active_pos = active_slots
        .iter()
        .position(|(idx, _, _)| *idx == drag_entry_index)?;

    if active_pos > 0 {
        let (prev_idx, prev_pos, prev_size) = active_slots[active_pos - 1];
        if drag_pos < prev_pos + prev_size * 0.5 - SWAP_HYSTERESIS_PX {
            return Some(prev_idx);
        }
    }

    if active_pos + 1 < active_slots.len() {
        let (next_idx, next_pos, next_size) = active_slots[active_pos + 1];
        if drag_pos + drag_size > next_pos + next_size * 0.5 + SWAP_HYSTERESIS_PX {
            return Some(next_idx);
        }
    }

    None
}

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::ReorderBox)]
    pub struct ReorderBox {
        #[property(
            get,
            set = Self::set_orientation,
            explicit_notify,
            builder(gtk::Orientation::Vertical)
        )]
        pub orientation: Cell<gtk::Orientation>,
        #[property(get, set = Self::set_spacing, explicit_notify, default = 0)]
        pub spacing: Cell<i32>,
        #[property(get, set = Self::set_reorderable, explicit_notify, default = true)]
        pub reorderable: Cell<bool>,

        pub(super) entries: RefCell<Vec<ChildEntry>>,
        pub(super) drag: RefCell<Option<DragSession>>,
        pub(super) settling_widget: RefCell<Option<gtk::Widget>>,
        pub(super) tick_id: RefCell<Option<gtk::TickCallbackId>>,
        pub(super) last_frame_time: Cell<Option<i64>>,
    }

    impl Default for ReorderBox {
        fn default() -> Self {
            Self {
                orientation: Cell::new(gtk::Orientation::Vertical),
                spacing: Cell::new(0),
                reorderable: Cell::new(true),
                entries: RefCell::new(Vec::new()),
                drag: RefCell::new(None),
                settling_widget: RefCell::new(None),
                tick_id: RefCell::new(None),
                last_frame_time: Cell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ReorderBox {
        const NAME: &'static str = "ReorderBox";
        type Type = super::ReorderBox;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Buildable,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("reorder-box");
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for ReorderBox {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("reordered")
                        .param_types([u32::static_type(), u32::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let drag = gtk::GestureDrag::new();
            drag.set_button(gdk::BUTTON_PRIMARY);
            drag.set_propagation_phase(gtk::PropagationPhase::Capture);

            drag.connect_drag_begin(glib::clone!(
                #[weak]
                obj,
                move |gesture, start_x, start_y| {
                    obj.on_drag_begin(gesture, start_x, start_y);
                }
            ));
            drag.connect_drag_update(glib::clone!(
                #[weak]
                obj,
                move |gesture, offset_x, offset_y| {
                    obj.on_drag_update(gesture, offset_x, offset_y);
                }
            ));
            drag.connect_drag_end(glib::clone!(
                #[weak]
                obj,
                move |_, _, _| {
                    obj.finish_drag(true);
                }
            ));
            drag.connect_cancel(glib::clone!(
                #[weak]
                obj,
                move |_, _| {
                    obj.finish_drag(false);
                }
            ));

            obj.add_controller(drag);
        }

        fn dispose(&self) {
            if let Some(tick_id) = self.tick_id.borrow_mut().take() {
                tick_id.remove();
            }
            self.drag.borrow_mut().take();
            self.settling_widget.borrow_mut().take();
            for entry in self.entries.borrow_mut().drain(..) {
                entry.widget.unparent();
            }
        }
    }

    impl BuildableImpl for ReorderBox {
        fn add_child(&self, builder: &gtk::Builder, child: &glib::Object, type_: Option<&str>) {
            if let Ok(widget) = child.clone().downcast::<gtk::Widget>() {
                self.obj().append(&widget);
            } else {
                self.parent_add_child(builder, child, type_);
            }
        }
    }

    impl WidgetImpl for ReorderBox {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            match self.orientation.get() {
                gtk::Orientation::Vertical => gtk::SizeRequestMode::HeightForWidth,
                _ => gtk::SizeRequestMode::WidthForHeight,
            }
        }

        fn compute_expand(&self, hexpand: &mut bool, vexpand: &mut bool) {
            let mut h = false;
            let mut v = false;
            for entry in self.entries.borrow().iter() {
                if !entry.widget.should_layout() {
                    continue;
                }
                h |= entry.widget.compute_expand(gtk::Orientation::Horizontal);
                v |= entry.widget.compute_expand(gtk::Orientation::Vertical);
            }
            *hexpand = h;
            *vexpand = v;
        }

        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let entries = self.entries.borrow();
            let focus_child = self.obj().focus_child();
            let widgets: Vec<gtk::Widget> = entries
                .iter()
                .filter(|entry| entry.widget.should_layout())
                .map(|entry| entry.widget.clone())
                .collect();
            drop(entries);

            if widgets.is_empty() {
                return false;
            }

            if let Some(ref current) = focus_child
                && current.child_focus(direction)
            {
                return true;
            }

            let reverse = matches!(
                direction,
                gtk::DirectionType::TabBackward | gtk::DirectionType::Up | gtk::DirectionType::Left
            );

            let start = focus_child
                .as_ref()
                .and_then(|cur| widgets.iter().position(|w| w == cur));

            let candidates: Vec<gtk::Widget> = match (start, reverse) {
                (Some(idx), false) => widgets[idx + 1..].to_vec(),
                (Some(idx), true) => widgets[..idx].iter().rev().cloned().collect(),
                (None, false) => widgets,
                (None, true) => widgets.into_iter().rev().collect(),
            };

            for child in candidates {
                if child.child_focus(direction) {
                    return true;
                }
            }

            false
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let my_orientation = self.orientation.get();
            let spacing = self.spacing.get().max(0);
            let entries = self.entries.borrow();
            let visible: Vec<&ChildEntry> = entries
                .iter()
                .filter(|entry| entry.widget.should_layout())
                .collect();

            if visible.is_empty() {
                return (0, 0, -1, -1);
            }

            if orientation == my_orientation {
                let mut total_min = 0;
                let mut total_nat = 0;
                for (i, entry) in visible.iter().enumerate() {
                    let (c_min, c_nat, _, _) = entry.widget.measure(orientation, for_size);
                    total_min += c_min;
                    total_nat += c_nat;
                    if i > 0 {
                        total_min += spacing;
                        total_nat += spacing;
                    }
                }
                (total_min, total_nat, -1, -1)
            } else {
                let mut max_min = 0;
                let mut max_nat = 0;
                for entry in visible {
                    let (c_min, c_nat, _, _) = entry.widget.measure(orientation, -1);
                    max_min = max_min.max(c_min);
                    max_nat = max_nat.max(c_nat);
                }
                (max_min, max_nat, -1, -1)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let orientation = self.orientation.get();
            let spacing = self.spacing.get().max(0);
            let mut entries = self.entries.borrow_mut();

            let mut pos = 0;
            let mut first = true;
            for entry in entries.iter_mut() {
                if !entry.widget.should_layout() {
                    entry.slot_pos = f64::from(pos);
                    entry.size = 0.0;
                    continue;
                }

                if !first {
                    pos += spacing;
                }
                first = false;

                match orientation {
                    gtk::Orientation::Vertical => {
                        let (_, child_h, _, _) =
                            entry.widget.measure(gtk::Orientation::Vertical, width);
                        entry.slot_pos = f64::from(pos);
                        entry.size = f64::from(child_h);
                        let transform =
                            gsk::Transform::new().translate(&graphene::Point::new(0.0, pos as f32));
                        entry
                            .widget
                            .allocate(width, child_h, baseline, Some(transform));
                        pos += child_h;
                    }
                    _ => {
                        let (_, child_w, _, _) =
                            entry.widget.measure(gtk::Orientation::Horizontal, height);
                        entry.slot_pos = f64::from(pos);
                        entry.size = f64::from(child_w);
                        let transform =
                            gsk::Transform::new().translate(&graphene::Point::new(pos as f32, 0.0));
                        entry
                            .widget
                            .allocate(child_w, height, baseline, Some(transform));
                        pos += child_w;
                    }
                }
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let orientation = self.orientation.get();
            let obj = self.obj();
            let top_widget = self
                .drag
                .borrow()
                .as_ref()
                .filter(|d| d.active)
                .map(|d| d.widget.clone())
                .or_else(|| self.settling_widget.borrow().clone());

            let entries = self.entries.borrow();
            let mut top_entry: Option<(gtk::Widget, f64, f64)> = None;

            for entry in entries.iter() {
                if !entry.widget.should_layout() {
                    continue;
                }
                if top_widget.as_ref() == Some(&entry.widget) {
                    top_entry = Some((entry.widget.clone(), entry.visual_offset, entry.lift));
                    continue;
                }
                self.snapshot_entry(
                    &obj,
                    snapshot,
                    &entry.widget,
                    orientation,
                    entry.visual_offset,
                    entry.lift,
                );
            }
            drop(entries);

            if let Some((widget, offset, lift)) = top_entry {
                self.snapshot_entry(&obj, snapshot, &widget, orientation, offset, lift);
            }
        }
    }

    impl ReorderBox {
        fn snapshot_entry(
            &self, obj: &super::ReorderBox, snapshot: &gtk::Snapshot, widget: &gtk::Widget,
            orientation: gtk::Orientation, offset: f64, lift: f64,
        ) {
            let has_offset = offset.abs() > 0.01;
            let has_lift = lift > 0.001;

            if !has_offset && !has_lift {
                obj.snapshot_child(widget, snapshot);
                return;
            }

            let w = widget.width() as f32;
            let h = widget.height() as f32;
            let (dx, dy) = match orientation {
                gtk::Orientation::Vertical => (0.0_f32, offset as f32),
                _ => (offset as f32, 0.0_f32),
            };

            snapshot.save();
            snapshot.translate(&graphene::Point::new(dx, dy));

            if has_lift && w > 0.0 && h > 0.0 {
                let (wx, wy) = widget
                    .compute_point(obj, &graphene::Point::zero())
                    .map(|p| (p.x(), p.y()))
                    .unwrap_or((0.0, 0.0));

                let bounds = graphene::Rect::new(wx, wy, w, h);
                let rounded = gsk::RoundedRect::from_rect(bounds, 12.0);
                let shadow_alpha = (0.24 * lift) as f32;
                let shadow_color = gdk::RGBA::new(0.0, 0.0, 0.0, shadow_alpha);
                snapshot.append_outset_shadow(
                    &rounded,
                    &shadow_color,
                    0.0,
                    (8.0 * lift) as f32,
                    (1.0 * lift) as f32,
                    (20.0 * lift) as f32,
                );
            }

            obj.snapshot_child(widget, snapshot);
            snapshot.restore();
        }

        fn set_orientation(&self, orientation: gtk::Orientation) {
            if self.orientation.get() == orientation {
                return;
            }
            self.orientation.set(orientation);
            self.obj().notify_orientation();
            self.obj().queue_resize();
        }

        fn set_spacing(&self, spacing: i32) {
            if self.spacing.get() == spacing {
                return;
            }
            self.spacing.set(spacing);
            self.obj().notify_spacing();
            self.obj().queue_resize();
        }

        fn set_reorderable(&self, reorderable: bool) {
            if self.reorderable.get() == reorderable {
                return;
            }
            self.reorderable.set(reorderable);
            if !reorderable {
                self.obj().finish_drag(false);
            }
            self.obj().notify_reorderable();
        }
    }
}

glib::wrapper! {
    pub struct ReorderBox(ObjectSubclass<imp::ReorderBox>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ReorderBox {
    fn default() -> Self {
        Self::new()
    }
}

impl ReorderBox {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn append(&self, child: &impl IsA<gtk::Widget>) {
        let index = self.imp().entries.borrow().len();
        self.insert_at(child, index);
    }

    pub fn prepend(&self, child: &impl IsA<gtk::Widget>) {
        self.insert_at(child, 0);
    }

    pub fn insert_at(&self, child: &impl IsA<gtk::Widget>, index: usize) {
        let widget = child.as_ref().clone();
        let imp = self.imp();
        let mut entries = imp.entries.borrow_mut();

        if entries.iter().any(|entry| entry.widget == widget) {
            return;
        }

        let pos = index.min(entries.len());
        widget.set_parent(self);
        if pos == 0 {
            widget.insert_after(self, None::<&gtk::Widget>);
        } else {
            widget.insert_after(self, Some(&entries[pos - 1].widget));
        }

        entries.insert(pos, ChildEntry::new(widget));
        drop(entries);
        self.queue_resize();
    }

    pub fn remove(&self, child: &impl IsA<gtk::Widget>) {
        let widget = child.as_ref();
        let imp = self.imp();

        if imp
            .drag
            .borrow()
            .as_ref()
            .is_some_and(|d| d.widget == *widget)
        {
            self.finish_drag(false);
        }
        if imp.settling_widget.borrow().as_ref() == Some(widget) {
            imp.settling_widget.borrow_mut().take();
        }

        let mut entries = imp.entries.borrow_mut();
        if let Some(pos) = entries.iter().position(|entry| entry.widget == *widget) {
            let entry = entries.remove(pos);
            entry.widget.unparent();
            drop(entries);
            self.queue_resize();
        }
    }

    pub fn remove_all(&self) {
        self.finish_drag(false);
        let imp = self.imp();
        imp.settling_widget.borrow_mut().take();
        let drained: Vec<_> = imp.entries.borrow_mut().drain(..).collect();
        for entry in drained {
            entry.widget.unparent();
        }
        self.queue_resize();
    }

    pub fn children_widgets(&self) -> Vec<gtk::Widget> {
        self.imp()
            .entries
            .borrow()
            .iter()
            .map(|entry| entry.widget.clone())
            .collect()
    }

    pub fn index_of(&self, child: &impl IsA<gtk::Widget>) -> Option<usize> {
        let widget = child.as_ref();
        self.imp()
            .entries
            .borrow()
            .iter()
            .position(|entry| entry.widget == *widget)
    }

    /// Registers a descendant widget as the drag handle for `child`.
    /// When set, dragging `child` only starts when initiated inside `handle`.
    pub fn set_drag_handle(
        &self, child: &impl IsA<gtk::Widget>, handle: Option<&impl IsA<gtk::Widget>>,
    ) {
        let widget = child.as_ref();
        let mut entries = self.imp().entries.borrow_mut();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.widget == *widget) {
            entry.handle = handle.map(|h| h.as_ref().downgrade());
        }
    }

    /// Reorders children to match `ordered_children` (any unlisted children remain
    /// at the end in their existing relative order). When `animate` is true, children
    /// smoothly spring-glide from their previous visual positions into their new slots.
    pub fn set_order(&self, ordered_children: &[gtk::Widget], animate: bool) {
        let imp = self.imp();
        let mut entries = imp.entries.borrow_mut();
        if entries.len() <= 1 {
            return;
        }

        let old_positions: Vec<(gtk::Widget, f64)> = entries
            .iter()
            .map(|entry| (entry.widget.clone(), entry.slot_pos + entry.visual_offset))
            .collect();

        let mut new_entries = Vec::with_capacity(entries.len());
        for target in ordered_children {
            if let Some(pos) = entries.iter().position(|entry| entry.widget == *target) {
                new_entries.push(entries.remove(pos));
            }
        }
        new_entries.append(&mut entries);

        let order_changed = new_entries
            .iter()
            .zip(old_positions.iter())
            .any(|(entry, (old_w, _))| entry.widget != *old_w);

        *entries = new_entries;
        if !order_changed {
            return;
        }

        Self::sync_widget_sibling_order(self, &entries);
        Self::recompute_slot_positions(&mut entries, imp.spacing.get().max(0));

        let enable_anim = animate && self.animations_enabled();
        for entry in entries.iter_mut() {
            if enable_anim
                && entry.is_interactive_slot()
                && let Some((_, old_pos)) = old_positions.iter().find(|(w, _)| *w == entry.widget)
            {
                entry.visual_offset = *old_pos - entry.slot_pos;
            } else {
                entry.visual_offset = 0.0;
                entry.velocity = 0.0;
            }
        }

        drop(entries);
        self.queue_allocate();
        if enable_anim {
            self.ensure_tick_running();
        }
    }

    pub fn connect_reordered<F: Fn(&Self, u32, u32) + 'static>(
        &self, f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "reordered",
            false,
            glib::closure_local!(move |obj: Self, old_index: u32, new_index: u32| {
                f(&obj, old_index, new_index);
            }),
        )
    }

    fn animations_enabled(&self) -> bool {
        self.settings().is_gtk_enable_animations()
    }

    fn sync_widget_sibling_order(parent: &Self, entries: &[ChildEntry]) {
        let mut prev: Option<&gtk::Widget> = None;
        for entry in entries {
            entry.widget.insert_after(parent, prev);
            prev = Some(&entry.widget);
        }
    }

    fn recompute_slot_positions(entries: &mut [ChildEntry], spacing: i32) {
        let spacing = f64::from(spacing);
        let mut pos = 0.0;
        let mut first = true;
        for entry in entries.iter_mut() {
            if !entry.widget.should_layout() {
                entry.slot_pos = pos;
                continue;
            }
            if !first {
                pos += spacing;
            }
            first = false;
            entry.slot_pos = pos;
            pos += entry.size;
        }
    }

    fn is_inside_interactive_control(picked: &gtk::Widget, boundary: &gtk::Widget) -> bool {
        let mut cur = Some(picked.clone());
        while let Some(widget) = cur {
            if widget == *boundary {
                return false;
            }
            if widget.is::<gtk::Button>()
                || widget.is::<gtk::Switch>()
                || widget.is::<gtk::CheckButton>()
                || widget.is::<gtk::Editable>()
                || widget.is::<gtk::Scrollbar>()
            {
                return true;
            }
            cur = widget.parent();
        }
        false
    }

    fn point_in_widget(&self, target: &gtk::Widget, x: f64, y: f64) -> bool {
        if !target.should_layout() {
            return false;
        }
        let Some(local) = self.compute_point(target, &graphene::Point::new(x as f32, y as f32))
        else {
            return false;
        };
        local.x() >= 0.0
            && local.y() >= 0.0
            && local.x() <= target.width() as f32
            && local.y() <= target.height() as f32
    }

    fn on_drag_begin(&self, _gesture: &gtk::GestureDrag, start_x: f64, start_y: f64) {
        if !self.reorderable() {
            return;
        }

        let entries = self.imp().entries.borrow();
        let active_count = entries.iter().filter(|e| e.is_interactive_slot()).count();
        if active_count <= 1 {
            return;
        }

        let picked = self.pick(start_x, start_y, gtk::PickFlags::DEFAULT);

        let mut found: Option<(usize, gtk::Widget, f64)> = None;
        for (idx, entry) in entries.iter().enumerate() {
            if !entry.is_interactive_slot() {
                continue;
            }

            if let Some(handle_ref) = &entry.handle {
                let Some(handle) = handle_ref.upgrade() else {
                    continue;
                };
                if !self.point_in_widget(&handle, start_x, start_y) {
                    continue;
                }
                if let Some(ref picked) = picked
                    && Self::is_inside_interactive_control(picked, &handle)
                {
                    return;
                }
            } else {
                if !self.point_in_widget(&entry.widget, start_x, start_y) {
                    continue;
                }
                if let Some(ref picked) = picked
                    && Self::is_inside_interactive_control(picked, &entry.widget)
                {
                    return;
                }
            }

            found = Some((
                idx,
                entry.widget.clone(),
                entry.slot_pos + entry.visual_offset,
            ));
            break;
        }
        drop(entries);

        let Some((index, widget, start_slot_pos)) = found else {
            return;
        };

        self.imp().drag.replace(Some(DragSession {
            widget,
            initial_index: index,
            current_index: index,
            start_x,
            start_y,
            start_slot_pos,
            last_drag_delta: 0.0,
            pending_scroll_shift: 0.0,
            active: false,
        }));
    }

    fn on_drag_update(&self, gesture: &gtk::GestureDrag, offset_x: f64, offset_y: f64) {
        let imp = self.imp();
        let orientation = imp.orientation.get();
        let delta = match orientation {
            gtk::Orientation::Vertical => offset_y,
            _ => offset_x,
        };

        let mut drag_borrow = imp.drag.borrow_mut();
        let Some(session) = drag_borrow.as_mut() else {
            return;
        };

        if !session.active {
            if offset_x.hypot(offset_y) < DRAG_THRESHOLD_PX {
                return;
            }
            session.active = true;
            gesture.set_state(gtk::EventSequenceState::Claimed);
            session.widget.add_css_class("reordering-dragged");
            session.widget.add_css_class("accent");
            self.set_cursor_from_name(Some("grabbing"));
            imp.settling_widget.replace(Some(session.widget.clone()));
        }

        session.last_drag_delta = delta;
        session.pending_scroll_shift = 0.0;
        drop(drag_borrow);

        self.update_drag_position();
        self.ensure_tick_running();
    }

    fn update_drag_position(&self) {
        let imp = self.imp();
        let spacing = imp.spacing.get().max(0);
        let enable_anim = self.animations_enabled();

        let mut drag_borrow = imp.drag.borrow_mut();
        let Some(session) = drag_borrow.as_mut() else {
            return;
        };
        if !session.active {
            return;
        }

        let mut entries = imp.entries.borrow_mut();
        let Some(cur_idx) = entries
            .iter()
            .position(|entry| entry.widget == session.widget)
        else {
            return;
        };
        session.current_index = cur_idx;

        let total_span = entries
            .iter()
            .filter(|e| e.is_interactive_slot())
            .next_back()
            .map(|e| e.slot_pos + e.size)
            .unwrap_or(0.0);

        let drag_size = entries[cur_idx].size;
        let raw_drag_pos =
            session.start_slot_pos + session.last_drag_delta + session.pending_scroll_shift;
        let clamped_drag_pos = raw_drag_pos.clamp(-12.0, (total_span - drag_size).max(0.0) + 12.0);

        // Allow multiple consecutive swaps if pointer jumped rapidly across items.
        let mut swapped = false;
        loop {
            let active_slots: Vec<(usize, f64, f64)> = entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.is_interactive_slot())
                .map(|(i, e)| (i, e.slot_pos, e.size))
                .collect();

            let Some(target_idx) = compute_swap_target(
                &active_slots,
                session.current_index,
                clamped_drag_pos,
                drag_size,
            ) else {
                break;
            };
            swapped = true;

            let old_painted: Vec<f64> = entries
                .iter()
                .map(|e| e.slot_pos + e.visual_offset)
                .collect();

            let moved = entries.remove(session.current_index);
            let old_painted_moved = old_painted[session.current_index];
            let mut old_painted = old_painted;
            old_painted.remove(session.current_index);

            entries.insert(target_idx, moved);
            old_painted.insert(target_idx, old_painted_moved);
            session.current_index = target_idx;

            Self::recompute_slot_positions(&mut entries, spacing);

            for (i, entry) in entries.iter_mut().enumerate() {
                if i == session.current_index {
                    continue;
                }
                if enable_anim && entry.is_interactive_slot() {
                    entry.visual_offset = old_painted[i] - entry.slot_pos;
                } else {
                    entry.visual_offset = 0.0;
                    entry.velocity = 0.0;
                }
            }
        }

        let dragged = &mut entries[session.current_index];
        dragged.visual_offset = clamped_drag_pos - dragged.slot_pos;
        dragged.velocity = 0.0;

        drop(entries);
        drop(drag_borrow);
        if swapped {
            self.queue_allocate();
        }
        self.queue_draw();
    }

    fn finish_drag(&self, commit: bool) {
        let imp = self.imp();
        let Some(session) = imp.drag.borrow_mut().take() else {
            return;
        };

        self.set_cursor_from_name(None);
        session.widget.remove_css_class("reordering-dragged");
        session.widget.remove_css_class("accent");

        if !session.active {
            return;
        }

        let mut entries = imp.entries.borrow_mut();
        let enable_anim = self.animations_enabled();

        if !commit && session.current_index != session.initial_index {
            // Revert order if gesture was cancelled.
            let old_painted: Vec<f64> = entries
                .iter()
                .map(|e| e.slot_pos + e.visual_offset)
                .collect();

            if let Some(cur_idx) = entries.iter().position(|e| e.widget == session.widget) {
                let moved = entries.remove(cur_idx);
                let target = session.initial_index.min(entries.len());
                entries.insert(target, moved);

                let mut old_painted = old_painted;
                let moved_p = old_painted.remove(cur_idx);
                old_painted.insert(target, moved_p);

                Self::recompute_slot_positions(&mut entries, imp.spacing.get().max(0));
                for (i, entry) in entries.iter_mut().enumerate() {
                    if enable_anim && entry.is_interactive_slot() {
                        entry.visual_offset = old_painted[i] - entry.slot_pos;
                    } else {
                        entry.visual_offset = 0.0;
                        entry.velocity = 0.0;
                    }
                }
            }
        }

        Self::sync_widget_sibling_order(self, &entries);
        let final_index = entries
            .iter()
            .position(|e| e.widget == session.widget)
            .unwrap_or(session.current_index);

        if !enable_anim {
            for entry in entries.iter_mut() {
                entry.visual_offset = 0.0;
                entry.velocity = 0.0;
                entry.lift = 0.0;
                entry.lift_velocity = 0.0;
            }
            imp.settling_widget.borrow_mut().take();
        }
        drop(entries);

        self.queue_allocate();
        if enable_anim {
            self.ensure_tick_running();
        }

        if commit && final_index != session.initial_index {
            self.emit_by_name::<()>(
                "reordered",
                &[&(session.initial_index as u32), &(final_index as u32)],
            );
        }
    }

    fn ensure_tick_running(&self) {
        let imp = self.imp();
        if imp.tick_id.borrow().is_some() {
            return;
        }
        imp.last_frame_time.set(None);
        let tick_id =
            self.add_tick_callback(|widget, frame_clock| widget.on_animation_tick(frame_clock));
        imp.tick_id.replace(Some(tick_id));
    }

    fn step_auto_scroll(&self, dt: f64) -> bool {
        let imp = self.imp();
        let orientation = imp.orientation.get();
        let Some(scrolled) = self.ancestor(gtk::ScrolledWindow::static_type()) else {
            return false;
        };
        let Ok(scrolled) = scrolled.downcast::<gtk::ScrolledWindow>() else {
            return false;
        };

        let (pointer_x, pointer_y) = {
            let drag = imp.drag.borrow();
            let Some(session) = drag.as_ref().filter(|s| s.active) else {
                return false;
            };
            match orientation {
                gtk::Orientation::Vertical => (
                    session.start_x,
                    session.start_y + session.last_drag_delta + session.pending_scroll_shift,
                ),
                _ => (
                    session.start_x + session.last_drag_delta + session.pending_scroll_shift,
                    session.start_y,
                ),
            }
        };

        let Some(in_scrolled) = self.compute_point(
            &scrolled,
            &graphene::Point::new(pointer_x as f32, pointer_y as f32),
        ) else {
            return false;
        };

        let (coord, viewport_extent, adj) = match orientation {
            gtk::Orientation::Vertical => (
                f64::from(in_scrolled.y()),
                f64::from(scrolled.height()),
                scrolled.vadjustment(),
            ),
            _ => (
                f64::from(in_scrolled.x()),
                f64::from(scrolled.width()),
                scrolled.hadjustment(),
            ),
        };

        if viewport_extent <= AUTO_SCROLL_EDGE_PX * 2.0 {
            return false;
        }

        let speed_factor = if coord < AUTO_SCROLL_EDGE_PX {
            -((AUTO_SCROLL_EDGE_PX - coord) / AUTO_SCROLL_EDGE_PX).clamp(0.0, 1.0)
        } else if coord > viewport_extent - AUTO_SCROLL_EDGE_PX {
            ((coord - (viewport_extent - AUTO_SCROLL_EDGE_PX)) / AUTO_SCROLL_EDGE_PX)
                .clamp(0.0, 1.0)
        } else {
            0.0
        };

        if speed_factor.abs() < 0.01 {
            return false;
        }

        let old_val = adj.value();
        let max_val = (adj.upper() - adj.page_size()).max(adj.lower());
        let new_val = (old_val + speed_factor * AUTO_SCROLL_MAX_SPEED_PX_PER_SEC * dt)
            .clamp(adj.lower(), max_val);
        let applied = new_val - old_val;
        if applied.abs() < 0.01 {
            return false;
        }

        adj.set_value(new_val);
        if let Some(session) = imp.drag.borrow_mut().as_mut() {
            session.pending_scroll_shift += applied;
        }
        self.update_drag_position();
        true
    }

    fn on_animation_tick(&self, frame_clock: &gdk::FrameClock) -> glib::ControlFlow {
        let imp = self.imp();
        let now = frame_clock.frame_time();
        let dt = imp
            .last_frame_time
            .replace(Some(now))
            .map(|prev| ((now - prev) as f64 / 1_000_000.0).clamp(0.001, 0.05))
            .unwrap_or(1.0 / 60.0);

        let auto_scrolled = self.step_auto_scroll(dt);

        let dragged_widget = imp
            .drag
            .borrow()
            .as_ref()
            .filter(|s| s.active)
            .map(|s| s.widget.clone());

        let mut any_active = dragged_widget.is_some() || auto_scrolled;
        let mut entries = imp.entries.borrow_mut();

        for entry in entries.iter_mut() {
            let is_dragged = dragged_widget.as_ref() == Some(&entry.widget);

            let target_lift = if is_dragged { 1.0 } else { 0.0 };
            if (entry.lift - target_lift).abs() > 0.002 || entry.lift_velocity.abs() > 0.01 {
                step_spring(
                    &mut entry.lift,
                    &mut entry.lift_velocity,
                    target_lift,
                    LIFT_SPRING_STIFFNESS,
                    LIFT_SPRING_DAMPING,
                    dt,
                );
                entry.lift = entry.lift.clamp(0.0, 1.15);
                any_active = true;
            } else {
                entry.lift = target_lift;
                entry.lift_velocity = 0.0;
            }

            if !is_dragged {
                if entry.visual_offset.abs() > 0.25 || entry.velocity.abs() > 1.0 {
                    step_spring(
                        &mut entry.visual_offset,
                        &mut entry.velocity,
                        0.0,
                        POS_SPRING_STIFFNESS,
                        POS_SPRING_DAMPING,
                        dt,
                    );
                    any_active = true;
                } else {
                    entry.visual_offset = 0.0;
                    entry.velocity = 0.0;
                }
            }
        }
        drop(entries);

        self.queue_draw();

        if any_active {
            glib::ControlFlow::Continue
        } else {
            imp.settling_widget.borrow_mut().take();
            imp.tick_id.borrow_mut().take();
            imp.last_frame_time.set(None);
            glib::ControlFlow::Break
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_target_no_oscillation_for_unequal_heights() {
        // Prev height 400 at [0, 400], dragged height 50 at [408, 458] (spacing 8).
        let before = vec![(0, 0.0, 400.0), (1, 408.0, 50.0)];
        // Leading edge at 195 < 200 - 2 -> swaps UP to 0.
        assert_eq!(compute_swap_target(&before, 1, 195.0, 50.0), Some(0));

        // After swap: dragged at [0, 50], prev (now next) at [58, 458].
        let after = vec![(1, 0.0, 50.0), (0, 58.0, 400.0)];
        // At same drag_pos = 195: trailing edge = 245 <= 58 + 200 + 2 = 260 -> no swap back!
        assert_eq!(compute_swap_target(&after, 1, 195.0, 50.0), None);
        // Moving down past 260 (drag_pos = 212 -> trailing 262) -> swaps DOWN back to 0.
        assert_eq!(compute_swap_target(&after, 1, 212.0, 50.0), Some(0));
    }

    #[test]
    fn swap_target_tall_dragged_item_over_short_neighbor() {
        // Prev height 50 at [0, 50], dragged height 400 at [58, 458].
        let before = vec![(0, 0.0, 50.0), (1, 58.0, 400.0)];
        assert_eq!(compute_swap_target(&before, 1, 22.0, 400.0), Some(0));

        let after = vec![(1, 0.0, 400.0), (0, 408.0, 50.0)];
        // Trailing edge 422 <= 408 + 25 + 2 = 435 -> no oscillation.
        assert_eq!(compute_swap_target(&after, 1, 22.0, 400.0), None);
    }

    #[test]
    fn spring_converges_cleanly_to_target() {
        let mut val = 180.0;
        let mut vel = 0.0;
        for _ in 0..90 {
            step_spring(
                &mut val,
                &mut vel,
                0.0,
                POS_SPRING_STIFFNESS,
                POS_SPRING_DAMPING,
                1.0 / 60.0,
            );
        }
        assert!(val.abs() < 0.5, "expected convergence near 0, got {val}");
        assert!(vel.abs() < 1.0, "expected low velocity, got {vel}");
    }
}
