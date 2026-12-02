//! Account preferences with local nicknames and completed folder choices.
use super::account_label;
use crate::application::Context;
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, Engine};
use gettextrs::gettext;
use std::{cell::RefCell, rc::Rc};

/// Saves the local nickname independently of folder access or authorization checks.
pub(super) fn nickname_editor(
    engine: &Engine,
    account: &Account,
    summary: &adw::ActionRow,
    heading: &adw::ActionRow,
    selected: Rc<RefCell<Account>>,
    desktop: crate::services::desktop_integration::Slot,
) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(gettext("Account nickname (optional)"))
        .text(account.display_name.as_deref().unwrap_or(""))
        .show_apply_button(true)
        .build();
    row.set_widget_name("preferences-account-nickname");
    let engine = engine.clone();
    let id = account.id.clone();
    let summary = summary.downgrade();
    let heading = heading.downgrade();
    row.connect_apply(move |row| {
        let name = row.text().trim().to_owned();
        let name = if name.is_empty() { None } else { Some(name) };
        row.set_sensitive(false);
        let weak = row.downgrade();
        let engine = engine.clone();
        let id = id.clone();
        let selected = selected.clone();
        let summary = summary.clone();
        let heading = heading.clone();
        let desktop = desktop.clone();
        gtk::glib::spawn_future_local(async move {
            let result = crate::services::accounts::rename(&engine, id, name).await;
            if result.is_ok() {
                crate::services::desktop_integration::refresh_accounts(&desktop, &engine).await;
            }
            if let Ok(account) = &result {
                *selected.borrow_mut() = account.clone();
                for label in [summary.upgrade(), heading.upgrade()].into_iter().flatten() {
                    label.set_title(account_label(account));
                }
            }
            let Some(row) = weak.upgrade() else {
                return;
            };
            row.set_sensitive(true);
            match result {
                Ok(account) => {
                    row.set_text(account.display_name.as_deref().unwrap_or(""));
                    row.remove_css_class("error");
                    row.set_tooltip_text(None);
                }
                Err(error) => {
                    row.add_css_class("error");
                    row.set_tooltip_text(Some(&crate::core::error_messages::engine_error(&error)));
                }
            }
        });
    });
    row
}

/// Keeps authorization and local disconnection available beside each account.
pub(super) fn account_actions(
    context: &Context,
    account: &Account,
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    incomplete: bool,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Account management"))
        .build();
    if incomplete {
        let configure = adw::ActionRow::builder()
            .title(gettext("Configure folders"))
            .use_markup(false)
            .activatable(true)
            .build();
        configure.set_widget_name("preferences-configure-folders");
        configure.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        configure.connect_activated({
            let context = context.clone();
            let account = account.clone();
            let navigation = navigation.downgrade();
            let toasts = toasts.downgrade();
            move |_| {
                if let (Some(navigation), Some(toasts)) = (navigation.upgrade(), toasts.upgrade()) {
                    crate::ui::setup::show(&context, &navigation, &toasts, Some(account.clone()));
                }
            }
        });
        group.add(&configure);
    }
    let authorize = adw::ActionRow::builder()
        .activatable(true)
        .title(gettext("Sign in again"))
        .build();
    group.add(&authorize);
    let disconnect = adw::ActionRow::builder()
        .activatable(true)
        .title(gettext("Disconnect account…"))
        .build();
    disconnect.add_css_class("destructive-action");
    group.add(&disconnect);
    let owner = context.clone();
    let id = account.id.clone();
    let nav = navigation.downgrade();
    let overlay = toasts.downgrade();
    authorize.connect_activated(move |_| {
        if let (Some(nav), Some(toasts)) = (nav.upgrade(), overlay.upgrade()) {
            crate::ui::components::connection::show(&owner, &nav, &toasts, Some(id.clone()));
        }
    });
    let owner = context.clone();
    let account = account.clone();
    let nav = navigation.downgrade();
    let overlay = toasts.downgrade();
    disconnect.connect_activated(move |row| {
        let Some(nav_widget) = nav.upgrade() else {
            return;
        };
        let Some(parent) = nav_widget.root().and_downcast::<gtk::Window>() else {
            return;
        };
        row.set_sensitive(false);
        let row = row.downgrade();
        let nav = nav.clone();
        let overlay = overlay.clone();
        let context = owner.clone();
        crate::application::accounts::disconnect(
            &owner,
            &parent,
            &account,
            Rc::new(move |event| {
                if let Some(row) = row.upgrade() {
                    row.set_sensitive(true);
                }
                let (Some(nav), Some(toasts)) = (nav.upgrade(), overlay.upgrade()) else {
                    return;
                };
                use crate::application::accounts::DisconnectEvent;
                match event {
                    DisconnectEvent::Cancelled => (),
                    DisconnectEvent::Failed(message) => toasts.add_toast(adw::Toast::new(&message)),
                    DisconnectEvent::Disconnected { draft_removed } => {
                        if !draft_removed {
                            toasts.add_toast(adw::Toast::new(&gettext(
                                "Account disconnected. The saved setup draft could not be removed.",
                            )));
                        }
                        crate::application::navigation::reload_accounts(
                            &context, &nav, &toasts, None,
                        );
                    }
                }
            }),
        );
    });
    group
}
