//! Account preferences with local nicknames and completed folder choices.
use crate::{application::Context, services::configuration};
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, AccountId, ListAccountsRequest};
use gettextrs::gettext;
use std::{cell::RefCell, rc::Rc};

mod account;
mod folders;
use account::{account_actions, nickname_editor};
use folders::editor;

pub(super) fn build(
    context: &Context,
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    selected_account: Option<AccountId>,
) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    page.set_widget_name("preferences-accounts");
    let status = adw::PreferencesGroup::builder()
        .title(gettext("Connected accounts"))
        .description(gettext("Loading saved configuration…"))
        .build();
    status.set_header_suffix(Some(&crate::ui::components::main_menu::add_account_button()));
    page.add(&status);
    let Some(engine) = context.engine.borrow().clone() else {
        status.set_description(Some(&gettext(
            "The account service is unavailable. Try again.",
        )));
        return page;
    };
    let weak = page.downgrade();
    let context = context.clone();
    let navigation = navigation.downgrade();
    let toasts = toasts.downgrade();
    gtk::glib::spawn_future_local(async move {
        let accounts = engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await;
        let Some(page) = weak.upgrade() else {
            return;
        };
        match accounts {
            Ok(accounts) => {
                let count = accounts.accounts.len();
                status.set_description(Some(&gettext("Manage your accounts and sync folders.")));
                let mut requested_row = None;
                for account in accounts.accounts {
                    let row = adw::ActionRow::builder()
                        .title(account_label(&account))
                        .subtitle(account.email.as_deref().unwrap_or(""))
                        .use_markup(false)
                        .activatable(true)
                        .build();
                    row.set_widget_name("preferences-account-row");
                    row.add_prefix(&provider_icon(&account, 32));
                    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                    status.add(&row);
                    if selected_account.as_ref() == Some(&account.id) {
                        requested_row = Some(row.clone());
                    }
                    let account = Rc::new(RefCell::new(account));
                    row.connect_activated({
                        let engine = engine.clone();
                        let context = context.clone();
                        let navigation = navigation.clone();
                        let toasts = toasts.clone();
                        move |row| {
                            let selected = account.clone();
                            let account = selected.borrow().clone();
                            let (Some(nav), Some(toasts)) = (navigation.upgrade(), toasts.upgrade()) else {
                                return;
                            };
                            // Build only the selected account; popped pages are released by NavigationView.
                            let detail = adw::PreferencesPage::new();
                            let identity = adw::PreferencesGroup::new();
                            let heading = adw::ActionRow::builder()
                                .title(account_label(&account))
                                .subtitle(account.email.as_deref().unwrap_or(""))
                                .use_markup(false)
                                .build();
                            heading.add_prefix(&provider_icon(&account, 64));
                            identity.add(&heading);
                            detail.add(&identity);
                            let identification = adw::PreferencesGroup::builder()
                                .title(gettext("Identification")).build();
                            identification.add(&nickname_editor(
                                &engine,
                                &account,
                                row,
                                &heading,
                                selected,
                                context.desktop.clone(),
                            ));
                            detail.add(&identification);
                            let toolbar = adw::ToolbarView::new();
                            toolbar.add_top_bar(&adw::HeaderBar::new());
                            toolbar.set_content(Some(&detail));
                            let page = adw::NavigationPage::new(&toolbar, &gettext("Account settings"));
                            page.set_widget_name("preferences-account-settings");
                            nav.push(&page);
                            let engine = engine.clone();
                            let account = account.clone();
                            let context = context.clone();
                            let weak = detail.downgrade();
                            let nav = nav.downgrade();
                            gtk::glib::spawn_future_local(async move {
                                let result = configuration::load(&account.id).await;
                                let (Some(detail), Some(nav)) = (weak.upgrade(), nav.upgrade()) else { return; };
                                let incomplete = matches!(result, Ok(None));
                                match result {
                                    Ok(Some(value)) => detail.add(&editor(&engine, &account, value)),
                                    Ok(None) => (),
                                    Err(_) => toasts.add_toast(adw::Toast::new(&gettext("Saved configuration could not be read. Your account has been preserved."))),
                                }
                                detail.add(&account_actions(&context, &account, &nav, &toasts, incomplete));
                            });
                        }
                    });
                }
                let footer = adw::PreferencesGroup::builder()
                    .description(
                        gettextrs::ngettext(
                            "{} connected account",
                            "{} connected accounts",
                            count as u32,
                        )
                        .replace("{}", &count.to_string()),
                    )
                    .build();
                page.add(&footer);
                if let (Some(row), Some(nav)) = (requested_row, navigation.upgrade()) {
                    // A late roster response must not reopen preferences after Back.
                    if nav
                        .visible_page()
                        .is_some_and(|visible| page.is_ancestor(&visible))
                    {
                        adw::prelude::ActionRowExt::activate(&row);
                    }
                }
            }
            Err(e) => status.set_description(Some(&crate::core::error_messages::engine_error(&e))),
        }
    });
    page
}

fn account_label(account: &Account) -> &str {
    account
        .display_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .or(account.email.as_deref())
        .unwrap_or("DriveSync")
}

fn provider_icon(account: &Account, size: i32) -> gtk::Widget {
    if let Some(provider) = crate::services::setup::list_providers()
        .into_iter()
        .find(|p| p.id == account.provider)
    {
        crate::ui::components::svg_icon(provider.icon_svg, size).upcast()
    } else {
        gtk::Image::from_icon_name("cloud-symbolic").upcast()
    }
}
