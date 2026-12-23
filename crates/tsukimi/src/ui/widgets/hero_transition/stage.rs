use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::{
    gdk,
    glib,
    gsk,
};

use super::{
    HeroSource,
    HeroTarget,
    flight::{
        FLIGHT_DURATION_MS,
        Flight,
        FlightDirection,
        HeroLink,
        PAGE_CROSSFADE_DURATION_MS,
        smoothstep,
    },
};

/// Fraction of the hero flight over which the underlying pages crossfade cleanly.
const HERO_PAGE_CROSSFADE_PORTION: f64 = 0.55;

mod imp {
    use std::cell::{
        Cell,
        OnceCell,
        RefCell,
    };

    use super::*;

    #[derive(Default)]
    pub struct HeroStage {
        pub navigation_view: RefCell<Option<glib::WeakRef<adw::NavigationView>>>,
        pub nav_paintable: RefCell<Option<gtk::WidgetPaintable>>,
        pub pushed_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub popped_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub replaced_handler: RefCell<Option<glib::SignalHandlerId>>,
        /// Pages pushed with a hero link, bottom of stack first.
        pub links: RefCell<Vec<HeroLink>>,
        pub flight: RefCell<Option<Flight>>,
        /// Frozen snapshot of the departing page used for GPU crossfade transitions.
        pub departing_page: RefCell<Option<gdk::Paintable>>,
        pub hero_pushing: Cell<bool>,
        pub flight_animation: OnceCell<adw::TimedAnimation>,
        pub page_fade_animation: OnceCell<adw::TimedAnimation>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HeroStage {
        const NAME: &'static str = "HeroStage";
        type Type = super::HeroStage;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("hero-stage");
        }
    }

    impl ObjectImpl for HeroStage {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup_animations();
        }

        fn dispose(&self) {
            self.obj().disconnect_navigation_view();
            if let Some(anim) = self.flight_animation.get() {
                anim.skip();
            }
            if let Some(anim) = self.page_fade_animation.get() {
                anim.skip();
            }
            self.departing_page.borrow_mut().take();
            for link in self.links.borrow_mut().drain(..) {
                link.land(FlightDirection::Pop);
            }
        }
    }

    impl WidgetImpl for HeroStage {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().snapshot_stage(snapshot);
        }
    }

    impl BinImpl for HeroStage {}
}

glib::wrapper! {
    /// Hosts an [`adw::NavigationView`] and renders crossfade page transitions together
    /// with 2D shared-element hero flights on top.
    pub struct HeroStage(ObjectSubclass<imp::HeroStage>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HeroStage {
    fn default() -> Self {
        Self::new()
    }
}

impl HeroStage {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Binds this stage to the hosted `NavigationView`, switching page transitions to
    /// smooth GPU crossfades coordinated with shared-element hero flights.
    pub fn bind_navigation_view(&self, navigation_view: &adw::NavigationView) {
        self.disconnect_navigation_view();
        let imp = self.imp();

        // Replace AdwNavigationView's horizontal slide with HeroStage's crossfade so the
        // flying poster travels directly onto its target without sideways slide drift.
        navigation_view.set_animate_transitions(false);

        let pushed_id = navigation_view.connect_pushed(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| obj.on_page_pushed()
        ));
        let popped_id = navigation_view.connect_popped(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_, page| obj.on_page_popped(page)
        ));
        let replaced_id = navigation_view.connect_replaced(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| obj.on_stack_replaced()
        ));

        *imp.nav_paintable.borrow_mut() = Some(gtk::WidgetPaintable::new(Some(navigation_view)));
        *imp.navigation_view.borrow_mut() = Some(navigation_view.downgrade());
        *imp.pushed_handler.borrow_mut() = Some(pushed_id);
        *imp.popped_handler.borrow_mut() = Some(popped_id);
        *imp.replaced_handler.borrow_mut() = Some(replaced_id);
    }

    fn disconnect_navigation_view(&self) {
        let imp = self.imp();
        if let Some(nav) = imp
            .navigation_view
            .borrow_mut()
            .take()
            .and_then(|w| w.upgrade())
        {
            if let Some(id) = imp.pushed_handler.borrow_mut().take() {
                nav.disconnect(id);
            }
            if let Some(id) = imp.popped_handler.borrow_mut().take() {
                nav.disconnect(id);
            }
            if let Some(id) = imp.replaced_handler.borrow_mut().take() {
                nav.disconnect(id);
            }
        } else {
            imp.pushed_handler.borrow_mut().take();
            imp.popped_handler.borrow_mut().take();
            imp.replaced_handler.borrow_mut().take();
        }
        imp.nav_paintable.borrow_mut().take();
    }

    /// Pushes `page` onto `navigation_view` while crossfading pages and flying `source` onto `target`.
    pub fn push_with_hero(
        &self, navigation_view: &adw::NavigationView, source: HeroSource,
        page: &impl IsA<adw::NavigationPage>, target: &HeroTarget,
    ) {
        let imp = self.imp();
        if imp.navigation_view.borrow().is_none() {
            self.bind_navigation_view(navigation_view);
        }

        let departing = self.capture_departing_page();

        let link = HeroLink {
            source,
            page: page.clone().upcast(),
            target: target.clone(),
            last_target_rect: std::cell::RefCell::new(None),
            last_target_paintable: std::cell::RefCell::new(None),
        };

        let started = self.start_flight(&link, FlightDirection::Push, departing.clone());
        if started {
            imp.links.borrow_mut().push(link);
        } else {
            self.start_page_crossfade(departing);
        }

        imp.hero_pushing.set(true);
        navigation_view.push(page);
        imp.hero_pushing.set(false);
    }

    fn capture_departing_page(&self) -> Option<gdk::Paintable> {
        let img = self.imp().nav_paintable.borrow().as_ref()?.current_image();
        (img.intrinsic_width() > 0 && img.intrinsic_height() > 0).then_some(img)
    }

    fn setup_animations(&self) {
        let flight_target = adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| obj.queue_draw()
        ));
        let flight_anim =
            adw::TimedAnimation::new(self, 0.0, 1.0, FLIGHT_DURATION_MS, flight_target);
        flight_anim.set_easing(adw::Easing::Linear);
        flight_anim.connect_done(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| obj.finish_flight()
        ));
        let _ = self.imp().flight_animation.set(flight_anim);

        let fade_target = adw::CallbackAnimationTarget::new(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| obj.queue_draw()
        ));
        let fade_anim =
            adw::TimedAnimation::new(self, 0.0, 1.0, PAGE_CROSSFADE_DURATION_MS, fade_target);
        fade_anim.set_easing(adw::Easing::Linear);
        fade_anim.connect_done(glib::clone!(
            #[weak(rename_to = obj)]
            self,
            move |_| obj.finish_page_crossfade()
        ));
        let _ = self.imp().page_fade_animation.set(fade_anim);
    }

    fn start_flight(
        &self, link: &HeroLink, direction: FlightDirection, departing: Option<gdk::Paintable>,
    ) -> bool {
        let imp = self.imp();
        let Some(animation) = imp.flight_animation.get() else {
            return false;
        };

        if let Some(fade_anim) = imp.page_fade_animation.get() {
            fade_anim.skip();
        }
        animation.skip();

        if !self.settings().is_gtk_enable_animations() {
            link.land(direction);
            return false;
        }

        let Some(flight) = Flight::new(link, direction, self.upcast_ref()) else {
            link.land(direction);
            return false;
        };

        flight.take_off();
        imp.flight.replace(Some(flight));
        imp.departing_page.replace(departing);
        animation.reset();
        animation.play();
        true
    }

    fn start_page_crossfade(&self, departing: Option<gdk::Paintable>) {
        if !self.settings().is_gtk_enable_animations() {
            return;
        }
        let Some(departing) = departing else {
            return;
        };
        let imp = self.imp();
        if imp.flight.borrow().is_some() {
            return;
        }
        let Some(fade_anim) = imp.page_fade_animation.get() else {
            return;
        };
        fade_anim.skip();
        imp.departing_page.replace(Some(departing));
        fade_anim.reset();
        fade_anim.play();
    }

    fn finish_flight(&self) {
        let imp = self.imp();
        imp.departing_page.borrow_mut().take();
        let Some(flight) = imp.flight.take() else {
            return;
        };
        flight.land(self.upcast_ref());
        self.queue_draw();
    }

    fn finish_page_crossfade(&self) {
        self.imp().departing_page.borrow_mut().take();
        self.queue_draw();
    }

    fn snapshot_stage(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let has_flight = imp.flight.borrow().is_some();

        // Keep the top hero target's bounds & artwork fresh when resting so Pop launches
        // accurately even when AdwNavigationView switches immediately for crossfade.
        if !has_flight
            && imp.departing_page.borrow().is_none()
            && let Some(link) = imp.links.borrow().last()
        {
            link.cache_target_state(self.upcast_ref());
        }

        let fade_progress = if has_flight {
            imp.flight_animation
                .get()
                .map(|a| smoothstep(a.value() / HERO_PAGE_CROSSFADE_PORTION))
        } else if imp.departing_page.borrow().is_some() {
            imp.page_fade_animation.get().map(|a| smoothstep(a.value()))
        } else {
            None
        };

        if let Some(departing) = imp.departing_page.borrow().as_ref()
            && let Some(progress) = fade_progress
            && progress < 0.999
        {
            let w = self.width() as f64;
            let h = self.height() as f64;
            if w > 0.0 && h > 0.0 {
                let old_snap = gtk::Snapshot::new();
                departing.snapshot(&old_snap, w, h);

                let new_snap = gtk::Snapshot::new();
                imp.parent_snapshot(&new_snap);

                match (old_snap.to_node(), new_snap.to_node()) {
                    (Some(old_node), Some(new_node)) => {
                        snapshot.append_node(gsk::CrossFadeNode::new(
                            old_node,
                            new_node,
                            progress as f32,
                        ));
                    }
                    (None, Some(new_node)) => snapshot.append_node(new_node),
                    (Some(old_node), None) => snapshot.append_node(old_node),
                    (None, None) => {}
                }
            } else {
                imp.parent_snapshot(snapshot);
            }
        } else {
            imp.parent_snapshot(snapshot);
        }

        if let Some(flight) = imp.flight.borrow().as_ref()
            && let Some(animation) = imp.flight_animation.get()
        {
            flight.snapshot(self.upcast_ref(), snapshot, animation.value());
        }
    }

    fn on_page_pushed(&self) {
        if self.imp().hero_pushing.get() {
            return;
        }
        let departing = self.capture_departing_page();
        self.start_page_crossfade(departing);
    }

    fn on_page_popped(&self, page: &adw::NavigationPage) {
        let departing = self.capture_departing_page();
        let imp = self.imp();
        let link = {
            let mut links = imp.links.borrow_mut();
            let Some(index) = links.iter().position(|link| &link.page == page) else {
                drop(links);
                self.start_page_crossfade(departing);
                return;
            };
            links.remove(index)
        };

        let visible_page = imp
            .navigation_view
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
            .and_then(|nav| nav.visible_page());

        let can_fly_home = visible_page
            .as_ref()
            .is_some_and(|visible| link.source.is_valid_for_pop(visible));

        if !can_fly_home || !self.start_flight(&link, FlightDirection::Pop, departing.clone()) {
            link.land(FlightDirection::Pop);
            self.start_page_crossfade(departing);
        }
    }

    fn on_stack_replaced(&self) {
        let imp = self.imp();
        if let Some(animation) = imp.flight_animation.get() {
            animation.skip();
        }
        if let Some(fade_anim) = imp.page_fade_animation.get() {
            fade_anim.skip();
        }
        imp.departing_page.borrow_mut().take();
        for link in imp.links.borrow_mut().drain(..) {
            link.land(FlightDirection::Pop);
        }
    }
}
