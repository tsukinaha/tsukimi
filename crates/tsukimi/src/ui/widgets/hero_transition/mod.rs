mod flight;
mod stage;
mod target;

pub use flight::HeroSource;
pub use stage::HeroStage;
pub use target::HeroTarget;

use gtk::prelude::*;

use crate::ui::widgets::{
    resume_carousel::ResumeCarousel,
    tu_list_item::TuListItem,
};

const TU_LIST_ITEM_CORNER_RADIUS: f32 = 10.0;
const RESUME_CAROUSEL_POSTER_CORNER_RADIUS: f32 = 12.0;

/// Attempts to locate the visual card artwork widget associated with an activation widget
/// (a `TuListItem` directly, an ancestor `TuListItem`, a `ResumeCarousel`, or a matching
/// visible row inside a `GtkGridView` / `GtkListView`).
pub fn find_hero_source(widget: &gtk::Widget, item_id: &str) -> Option<HeroSource> {
    if let Some(carousel) = widget
        .downcast_ref::<ResumeCarousel>()
        .cloned()
        .or_else(|| {
            widget
                .ancestor(ResumeCarousel::static_type())
                .and_downcast::<ResumeCarousel>()
        })
    {
        return source_from_resume_carousel(&carousel, item_id);
    }

    if let Some(list_item) = widget.downcast_ref::<TuListItem>().cloned().or_else(|| {
        widget
            .ancestor(TuListItem::static_type())
            .and_downcast::<TuListItem>()
    }) {
        return source_from_list_item(&list_item, item_id);
    }

    if widget.is::<gtk::GridView>() || widget.is::<gtk::ListView>() {
        let mut child = widget.first_child();
        while let Some(item_widget) = child {
            if let Some(inner) = item_widget.first_child()
                && let Some(list_item) = inner.downcast_ref::<TuListItem>()
                && list_item.is_mapped()
                && list_item.item().id() == item_id
            {
                return source_from_list_item(list_item, item_id);
            }
            child = item_widget.next_sibling();
        }
    }

    None
}

fn source_from_resume_carousel(carousel: &ResumeCarousel, item_id: &str) -> Option<HeroSource> {
    let cover = carousel.hero_cover_widget(item_id)?;
    Some(HeroSource {
        item_id: item_id.to_owned(),
        list_item: None,
        cover_widget: cover.downgrade(),
        corner_radius: RESUME_CAROUSEL_POSTER_CORNER_RADIUS,
    })
}

fn source_from_list_item(list_item: &TuListItem, item_id: &str) -> Option<HeroSource> {
    let cover = list_item.hero_cover_widget();
    if !cover.is_mapped() {
        return None;
    }
    Some(HeroSource {
        item_id: item_id.to_owned(),
        list_item: Some(list_item.downgrade()),
        cover_widget: cover.downgrade(),
        corner_radius: TU_LIST_ITEM_CORNER_RADIUS,
    })
}
