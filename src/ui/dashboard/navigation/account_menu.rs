//! Account configuration and confirmed session removal.
use crate::application::{accounts::DisconnectEvent, Context};
use adw::{gtk, prelude::*};
use drivesync_engine::Account;
use gettextrs::gettext;
use gtk::{gio, glib};
use std::rc::Rc;

/// Captures the row's account identity, independently of sidebar selection.
pub(super) fn build(
    context: &Context,
    navigation: &glib::WeakRef<adw::NavigationView>,
    feedback: &glib::WeakRef<gtk::Label>,
    account: &Account,
) -> gtk::MenuButton {
    let menu = gio::Menu::new();
    for (label, action) in [
        (gettext("Account preferences"), "configure"),
        (gettext("Disconnect"), "sign-out"),
    ] {
        menu.append(Some(&label), Some(&format!("account-menu.{action}")));
    }
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("Account actions"))
        .valign(gtk::Align::Center)
        .menu_model(&menu)
        .css_classes(["flat"])
        .build();
    button.set_widget_name("sidebar-account-menu");
    let group = gio::SimpleActionGroup::new();
    let configure = gio::SimpleAction::new("configure", None);
    {
        let context = context.clone();
        let navigation = navigation.clone();
        let account = account.clone();
        configure.connect_activate(move |_, _| {
            if let (Some(nav), Some(toasts)) = (
                navigation.upgrade(),
                navigation.upgrade().and_then(|nav| {
                    nav.ancestor(adw::ToastOverlay::static_type())
                        .and_downcast::<adw::ToastOverlay>()
                }),
            ) {
                crate::ui::preferences::show_account(&context, &nav, &toasts, account.id.clone());
            }
        });
    }
    group.add_action(&configure);
    let action = gio::SimpleAction::new("sign-out", None);
    let weak_button = button.downgrade();
    let context = context.clone();
    let account = account.clone();
    let navigation = navigation.clone();
    let feedback = feedback.clone();
    action.connect_activate(move |_, _| {
        let Some(button) = weak_button.upgrade().filter(|button| button.is_sensitive()) else {
            return;
        };
        let Some(parent) = button.root().and_downcast::<gtk::Window>() else {
            return;
        };
        button.set_sensitive(false);
        let button = button.downgrade();
        let navigation = navigation.clone();
        let feedback = feedback.clone();
        let owner = context.clone();
        crate::application::accounts::disconnect(&context, &parent, &account, Rc::new(move |event| {
            if let Some(button) = button.upgrade() {
                button.set_sensitive(true);
            }
            match event {
                DisconnectEvent::Cancelled => (),
                DisconnectEvent::Failed(message) => {
                    if let Some(feedback) = feedback.upgrade() {
                        feedback.set_label(&message);
                    }
                }
                DisconnectEvent::Disconnected { draft_removed } => {
                    if let Some(nav) = navigation.upgrade() {
                        if let Some(toasts) = nav.ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>() {
                            if !draft_removed {
                                toasts.add_toast(adw::Toast::new(&gettext("Account disconnected. The saved setup draft could not be removed.")));
                            }
                            crate::application::navigation::reload_accounts(&owner, &nav, &toasts, None);
                        } else {
                            let _ = nav.activate_action("dashboard.refresh", None);
                        }
                    }
                }
            }
        }));
    });
    group.add_action(&action);
    button.insert_action_group("account-menu", Some(&group));
    button
}
