use derive_builder::Builder;
use gtk::{
    glib,
    prelude::*,
};

#[derive(Builder, Default, Clone, PartialEq, Debug)]
#[builder(default)]
pub struct DropdownList {
    pub line1: Option<String>,
    pub line2: Option<String>,
    pub sub_lang: Option<String>,
    pub index: Option<i64>,
    pub id: Option<String>,
}

pub fn factory<const UPBIND: bool>() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let list_item = item
            .downcast_ref::<gtk::ListItem>()
            .expect("Needs to be ListItem");
        let list_dropdown = crate::ui::widgets::list_dropdown::ListDropdown::new();
        list_item.set_child(Some(&list_dropdown));
    });
    factory.connect_bind(move |_, item| {
        let list_item = item
            .downcast_ref::<gtk::ListItem>()
            .expect("Needs to be ListItem");
        let Some(list_dropdown) = list_item
            .child()
            .and_downcast::<crate::ui::widgets::list_dropdown::ListDropdown>()
        else {
            return;
        };

        if let Some(entry) = list_item.item().and_downcast::<glib::BoxedAnyObject>() {
            let dl: std::cell::Ref<DropdownList> = entry.borrow();
            list_dropdown.set_label1(&dl.line1);
            list_dropdown.set_tooltip_text(dl.line1.as_deref());
            if !UPBIND {
                list_dropdown.set_label2(&dl.line2);
            }
        }
    });
    factory
}
