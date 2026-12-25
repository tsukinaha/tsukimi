use adw::{
    prelude::*,
    subclass::prelude::*,
};
use gtk::{
    CompositeTemplate,
    gdk,
    glib,
    template_callbacks,
};

use super::{
    account_add::imp::ActionType,
    window::Window,
};
use crate::{
    client::Account,
    ui::{
        models::SETTINGS,
        provider::account_item::AccountItem,
    },
    utils::spawn,
};

mod imp {
    use std::cell::OnceCell;

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, CompositeTemplate, glib::Properties)]
    #[template(resource = "/moe/tsuna/tsukimi/ui/server_action_row.ui")]
    #[properties(wrapper_type = super::ServerActionRow)]
    pub struct ServerActionRow {
        #[property(get, set, construct_only)]
        pub item: OnceCell<AccountItem>,
        #[template_child]
        pub activate_area: TemplateChild<gtk::Box>,
        #[template_child]
        pub drag_handle: TemplateChild<gtk::Image>,
        #[template_child]
        pub server_image: TemplateChild<gtk::Image>,
        #[template_child]
        pub title_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub subtitle_label: TemplateChild<gtk::Label>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ServerActionRow {
        const NAME: &'static str = "ServerActionRow";
        type Type = super::ServerActionRow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
            klass.set_accessible_role(gtk::AccessibleRole::ListItem);
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for ServerActionRow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            let item = obj.item();
            self.title_label.set_text(&item.servername());
            self.subtitle_label.set_text(&item.username());
            self.server_image.set_icon_name(Some(item.icon_name()));
            self.drag_handle.set_cursor_from_name(Some("grab"));
        }
    }

    impl WidgetImpl for ServerActionRow {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();
            if obj.is_focus() {
                if matches!(
                    direction,
                    gtk::DirectionType::TabBackward
                        | gtk::DirectionType::Up
                        | gtk::DirectionType::Left
                ) {
                    return false;
                }
                return obj
                    .child()
                    .is_some_and(|child| child.child_focus(direction));
            }

            if obj.focus_child().is_some() {
                if obj
                    .child()
                    .is_some_and(|child| child.child_focus(direction))
                {
                    return true;
                }
                if matches!(
                    direction,
                    gtk::DirectionType::TabBackward
                        | gtk::DirectionType::Up
                        | gtk::DirectionType::Left
                ) {
                    return self.grab_focus();
                }
                return false;
            }

            if matches!(
                direction,
                gtk::DirectionType::TabBackward | gtk::DirectionType::Up | gtk::DirectionType::Left
            ) {
                if obj
                    .child()
                    .is_some_and(|child| child.child_focus(direction))
                {
                    return true;
                }
                return self.grab_focus();
            }

            self.grab_focus()
        }

        fn grab_focus(&self) -> bool {
            let obj = self.obj();
            if let Some(root) = obj.root() {
                root.set_focus(Some(&*obj));
                return true;
            }
            false
        }
    }

    impl BinImpl for ServerActionRow {}
}

glib::wrapper! {
    pub struct ServerActionRow(ObjectSubclass<imp::ServerActionRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[template_callbacks]
impl ServerActionRow {
    pub fn new(account: Account) -> Self {
        glib::Object::builder()
            .property("item", AccountItem::from_simple(&account))
            .build()
    }

    fn activate_server(&self) {
        let account = self.item().account();
        let Some(window) = self.root().and_downcast::<Window>() else {
            return;
        };
        spawn(async move {
            window.switch_server(account).await;
        });
    }

    #[template_callback]
    fn on_row_clicked(&self, _n_press: i32, x: f64, y: f64, gesture: &gtk::GestureClick) {
        if !self.imp().activate_area.contains(x, y) {
            return;
        }
        gesture.set_state(gtk::EventSequenceState::Claimed);
        self.activate_server();
    }

    #[template_callback]
    fn on_key_pressed(&self, key: gdk::Key, _keycode: u32, _state: gdk::ModifierType) -> bool {
        if !self.is_focus() {
            return false;
        }
        if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space) {
            self.activate_server();
            return true;
        }
        false
    }

    #[template_callback]
    fn on_edit_clicked(&self) {
        let account = self.item().account();
        let account_window = crate::ui::widgets::account_add::AccountWindow::new();
        account_window
            .imp()
            .nav
            .set_title(&gettextrs::gettext("Edit Server"));
        account_window.set_action_type(ActionType::Edit);
        account_window
            .imp()
            .old_account
            .replace(Some(account.to_owned()));
        account_window
            .imp()
            .username_entry
            .set_text(&account.username);
        account_window
            .imp()
            .password_entry
            .set_text(&account.password);
        account_window
            .imp()
            .servername_entry
            .set_text(&account.servername);
        if let Ok(url) = account.url() {
            account_window.imp().server_entry.set_text(url.as_str());
        }
        account_window
            .imp()
            .server_type
            .set_selected(account.server_type.unwrap_or_default().index());
        account_window.present(self.root().as_ref());
    }

    #[template_callback]
    fn on_delete_clicked(&self) {
        let account = self.item().account();
        SETTINGS
            .remove_account(account)
            .expect("Failed to remove server");
        if let Some(window) = self.root().and_downcast::<Window>() {
            window.reload_servers();
        }
    }
}
