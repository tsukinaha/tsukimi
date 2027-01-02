use std::{
    cell::{
        Cell,
        RefCell,
    },
    collections::VecDeque,
    sync::LazyLock,
    time::Duration,
};

use super::image_paintable::paintable_from_source;
use crate::{
    client::picture_source::PictureSource,
    utils::spawn,
};
use adw::{
    prelude::*,
    subclass::prelude::*,
};
use anyhow::Result;
use gtk::{
    CompositeTemplate,
    gdk,
    gio,
    glib,
};

const IMAGE_LOAD_DELAY: Duration = Duration::from_millis(80);
const MAX_APPLY_PER_TICK: usize = 4;
const APPLY_TICK_INTERVAL: Duration = Duration::from_millis(4);

static IMAGE_LOAD_SEMAPHORE: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| {
    tokio::sync::Semaphore::new(
        std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(4)
            .clamp(2, 4),
    )
});

struct PendingResult {
    loader: glib::WeakRef<PictureLoader>,
    load_token: LoadToken,
    paintable: Result<gdk::Paintable>,
}

thread_local! {
    static PENDING_RESULTS: RefCell<VecDeque<PendingResult>> = const { RefCell::new(VecDeque::new()) };
    static DRAIN_BUDGET: Cell<usize> = const { Cell::new(MAX_APPLY_PER_TICK) };
    static DRAIN_SCHEDULED: Cell<bool> = const { Cell::new(false) };
}

fn apply_pending_result(item: PendingResult) -> bool {
    let Some(obj) = item.loader.upgrade() else {
        return false;
    };
    if !item.load_token.is_current_for(&obj) {
        return false;
    }
    if let Ok(paintable) = item.paintable {
        obj.show_paintable(&paintable, &item.load_token);
    } else {
        obj.show_broken(&item.load_token);
    }
    true
}

fn schedule_drain_timer() {
    DRAIN_SCHEDULED.with(|scheduled| {
        if scheduled.replace(true) {
            return;
        }
        glib::timeout_add_local_once(APPLY_TICK_INTERVAL, move || {
            DRAIN_SCHEDULED.with(|s| s.set(false));
            DRAIN_BUDGET.with(|b| b.set(MAX_APPLY_PER_TICK));
            drain_pending_results();
        });
    });
}

fn drain_pending_results() {
    let mut applied = 0usize;
    let budget = DRAIN_BUDGET.with(Cell::get);

    while applied < budget {
        let next = PENDING_RESULTS.with(|queue| queue.borrow_mut().pop_front());
        let Some(item) = next else {
            break;
        };
        if apply_pending_result(item) {
            applied += 1;
        }
    }

    DRAIN_BUDGET.with(|b| b.set(budget.saturating_sub(applied)));

    let has_more = PENDING_RESULTS.with(|queue| !queue.borrow().is_empty());
    if has_more || applied > 0 {
        schedule_drain_timer();
    }
}

fn enqueue_result(
    loader: glib::WeakRef<PictureLoader>, load_token: LoadToken, paintable: Result<gdk::Paintable>,
) {
    PENDING_RESULTS.with(|queue| {
        queue.borrow_mut().push_back(PendingResult {
            loader,
            load_token,
            paintable,
        });
    });

    if DRAIN_BUDGET.with(Cell::get) > 0 {
        drain_pending_results();
    } else {
        schedule_drain_timer();
    }
}

#[derive(Clone)]
struct LoadToken {
    cancellable: gio::Cancellable,
    generation: u64,
}

impl LoadToken {
    fn is_cancelled(&self) -> bool {
        self.cancellable.is_cancelled()
    }

    fn is_current_for(&self, loader: &PictureLoader) -> bool {
        !self.is_cancelled() && loader.imp().generation.get() == self.generation
    }
}

pub mod imp {
    use std::cell::{
        Cell,
        RefCell,
    };

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(CompositeTemplate, Default, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/picture_loader.ui")]
    #[properties(wrapper_type = super::PictureLoader)]
    pub struct PictureLoader {
        #[property(get, set)]
        pub id: RefCell<String>,
        pub imagetype: Cell<&'static str>,
        #[property(get, set)]
        pub tag: RefCell<String>,
        pub image_index: Cell<Option<u8>>,
        #[property(get, set, nullable)]
        pub url: RefCell<Option<String>>,
        #[template_child]
        pub revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub spinner: TemplateChild<adw::Spinner>,
        #[template_child]
        pub broken: TemplateChild<gtk::Box>,
        #[template_child]
        pub broken_icon: TemplateChild<gtk::Image>,
        pub cancellable: RefCell<Option<gio::Cancellable>>,
        pub generation: Cell<u64>,
        pub active_source: RefCell<Option<PictureSource>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PictureLoader {
        const NAME: &'static str = "PictureLoader";
        type Type = super::PictureLoader;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for PictureLoader {
        fn constructed(&self) {
            self.parent_constructed();
        }

        fn dispose(&self) {
            self.obj().cancel_current_request();
        }
    }

    impl WidgetImpl for PictureLoader {}
    impl BinImpl for PictureLoader {}
}

glib::wrapper! {
    pub struct PictureLoader(ObjectSubclass<imp::PictureLoader>)
        @extends gtk::Widget, adw::Bin, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl PictureLoader {
    pub fn new_placeholder(icon_name: &str) -> Self {
        let obj: Self = glib::Object::new();
        obj.show_placeholder(icon_name);
        obj
    }

    pub fn new_for_url(url: &str) -> Self {
        Self::new_for_source(PictureSource::Url {
            url: url.to_string(),
        })
    }

    pub(crate) fn new_for_source(source: PictureSource) -> Self {
        let obj: Self = match &source {
            PictureSource::Item {
                id,
                tag,
                image_type,
                image_index,
            } => {
                let obj: Self = glib::Object::builder()
                    .property("id", id)
                    .property("tag", tag)
                    .build();
                obj.imp().imagetype.set(*image_type);
                obj.imp().image_index.replace(*image_index);
                obj
            }
            PictureSource::Url { url } => glib::Object::builder()
                .property("id", "")
                .property("url", url)
                .build(),
            PictureSource::User { .. } => unreachable!(),
        };
        obj.load_source(source);
        obj
    }

    pub fn reload_for_url(&self, url: &str) {
        self.reload_source(PictureSource::Url {
            url: url.to_string(),
        });
    }

    pub fn reload_source(&self, source: PictureSource) {
        if self.imp().active_source.borrow().as_ref() == Some(&source) {
            return;
        }
        self.reset_view();
        match &source {
            PictureSource::Item {
                id,
                tag,
                image_type,
                image_index,
            } => {
                self.set_id(id.as_str());
                self.imp().imagetype.set(image_type);
                self.set_tag(tag.as_str());
                self.imp().image_index.replace(*image_index);
                self.set_url(None::<String>);
            }
            PictureSource::Url { url } => {
                self.set_id("");
                self.imp().image_index.replace(None);
                self.set_url(Some(url.as_str()));
            }
            PictureSource::User { .. } => unreachable!(),
        }
        self.load_source(source);
    }

    pub fn set_fallback_icon_name(&self, icon_name: &str) {
        self.imp().broken_icon.set_icon_name(Some(icon_name));
    }

    pub fn show_placeholder(&self, icon_name: &str) {
        self.imp().active_source.replace(None);
        self.cancel_current_request();
        let imp = self.imp();
        imp.picture.set_paintable(None::<&gdk::Paintable>);
        imp.broken_icon.set_icon_name(Some(icon_name));
        imp.spinner.set_visible(false);
        imp.broken.set_visible(true);
        imp.revealer.set_reveal_child(true);
    }

    pub fn reset(&self) {
        self.imp().active_source.replace(None);
        self.cancel_current_request();
        self.reset_view();
    }

    fn reset_view(&self) {
        let imp = self.imp();
        imp.revealer.set_reveal_child(false);
        imp.broken.set_visible(false);
        imp.spinner.set_visible(true);
        imp.picture.set_paintable(None::<&gdk::Paintable>);
    }

    pub fn reset_in(widget: &gtk::Widget) {
        if let Some(picture_loader) = widget.downcast_ref::<Self>() {
            picture_loader.reset();
            return;
        }

        if let Some(bin) = widget.downcast_ref::<adw::Bin>()
            && let Some(child) = bin.child()
        {
            Self::reset_in(&child);
        }
    }

    fn load_source(&self, source: PictureSource) {
        self.imp().active_source.replace(Some(source.clone()));
        let load_token = self.new_request();
        let weak_self = self.downgrade();
        spawn(async move {
            let delay = matches!(&source, PictureSource::Item { .. }).then_some(IMAGE_LOAD_DELAY);
            let paintable = paintable_from_source(
                source,
                delay,
                Some(load_token.cancellable.clone()),
                &IMAGE_LOAD_SEMAPHORE,
            )
            .await;
            enqueue_result(weak_self, load_token, paintable);
        });
    }

    fn new_request(&self) -> LoadToken {
        let generation = self.cancel_current_request();
        let cancellable = gio::Cancellable::new();
        self.imp().cancellable.replace(Some(cancellable.clone()));
        LoadToken {
            cancellable,
            generation,
        }
    }

    fn cancel_current_request(&self) -> u64 {
        if let Some(cancellable) = self.imp().cancellable.borrow_mut().take() {
            cancellable.cancel();
        }
        let generation = self.imp().generation.get().wrapping_add(1);
        self.imp().generation.set(generation);
        generation
    }

    fn show_paintable(&self, paintable: &gdk::Paintable, load_token: &LoadToken) {
        if !load_token.is_current_for(self) {
            return;
        }
        let imp = self.imp();
        imp.picture.set_paintable(Some(paintable));
        imp.spinner.set_visible(false);
        imp.revealer.set_reveal_child(true);
    }

    fn show_broken(&self, load_token: &LoadToken) {
        if !load_token.is_current_for(self) {
            return;
        }
        let imp = self.imp();
        imp.active_source.replace(None);
        imp.broken.set_visible(true);
        imp.spinner.set_visible(false);
        imp.revealer.set_reveal_child(true);
    }

    /// Snaps the internal crossfade revealer immediately to 100% visible once a paintable
    /// is loaded, avoiding a double-fade flash when handing off from a hero transition.
    pub fn reveal_immediately(&self) {
        let imp = self.imp();
        if imp.picture.paintable().is_some() && !imp.revealer.is_child_revealed() {
            let prev = imp.revealer.transition_duration();
            imp.revealer.set_transition_duration(0);
            imp.revealer.set_reveal_child(false);
            imp.revealer.set_reveal_child(true);
            imp.revealer.set_transition_duration(prev);
        }
    }
}
