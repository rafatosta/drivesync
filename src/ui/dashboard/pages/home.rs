//! Home composition and global subscription.
use super::synchronization::SubscriptionTask;
use crate::{
    application::Context,
    ui::dashboard::sync::{
        health::{SyncHealth, SyncHealthCard},
        health_adapter,
    },
};
use adw::{gtk, prelude::*};
use drivesync_engine::{Engine, ListAccountsRequest};
use gettextrs::gettext;
use std::rc::Rc;

pub(super) fn build(context: &Context, navigation: &adw::NavigationView) -> gtk::Box {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 24);
    content.set_widget_name("dashboard-home");
    let card = SyncHealthCard::new();
    card.update(SyncHealth::NeedsAttention);
    content.append(&card.widget);
    if let Some(engine) = context.engine.borrow().clone() {
        card.connect_activated({
            let navigation = navigation.downgrade();
            let engine = engine.clone();
            move |_| {
                if let Some(navigation) = navigation.upgrade() {
                    show_problems(&navigation, &engine);
                }
            }
        });
        let mut cursor = engine.subscribe_synchronization_view();
        card.update(health_adapter::global(&cursor.current()));
        let update = card.weak_updater();
        let task = Rc::new(SubscriptionTask::default());
        task.set(gtk::glib::spawn_future_local(async move {
            while let Some(view) = cursor.changed().await {
                if !update(health_adapter::global(&view)) {
                    return;
                }
            }
            update(SyncHealth::NeedsAttention);
        }));
        // The signal owns the task; the future itself only holds weak widget references.
        content.connect_visible_notify(move |_| {
            let _ = &task;
        });
    } else {
        card.widget.set_visible(false);
        content.append(&gtk::Label::new(Some(&gettext(
            "Synchronization status is unavailable.",
        ))));
    }
    content
}

fn show_problems(navigation: &adw::NavigationView, engine: &Engine) {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Synchronization problems"))
        .description(gettext(
            "Select an account to see its synchronization problems.",
        ))
        .build();
    let feedback = gtk::Label::new(Some(&gettext("Loading accounts…")));
    feedback.set_wrap(true);
    group.add(&feedback);
    page.add(&group);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let navigation_page = adw::NavigationPage::new(&toolbar, &gettext("Synchronization problems"));
    navigation.push(&navigation_page);
    let engine = engine.clone();
    let navigation = navigation.downgrade();
    let group = group.downgrade();
    let feedback = feedback.downgrade();
    let navigation_page = navigation_page.downgrade();
    gtk::glib::spawn_future_local(async move {
        let result = engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await;
        let (Some(group), Some(feedback)) = (group.upgrade(), feedback.upgrade()) else {
            return;
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                feedback.set_label(&crate::core::messages::engine_error(&error));
                return;
            }
        };
        let view = engine.synchronization_view();
        let mut count = 0;
        for account in result.accounts {
            if view
                .accounts
                .get(&account.id)
                .is_none_or(|v| health_adapter::account(v) == SyncHealth::Healthy)
            {
                continue;
            }
            count += 1;
            let title = account
                .display_name
                .as_deref()
                .or(account.email.as_deref())
                .unwrap_or(&account.provider_user_id);
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(account.email.as_deref().unwrap_or(""))
                .use_markup(false)
                .activatable(true)
                .build();
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            row.connect_activated({
                let navigation = navigation.clone();
                let navigation_page = navigation_page.clone();
                let engine = engine.clone();
                move |_| {
                    let navigation = navigation.clone();
                    let navigation_page = navigation_page.clone();
                    let engine = engine.clone();
                    let account = account.clone();
                    gtk::glib::spawn_future_local(async move {
                        let status = engine.synchronization_status(account.id.clone()).await.ok();
                        if let (Some(nav), Some(page), Some(view)) = (
                            navigation.upgrade(),
                            navigation_page.upgrade(),
                            engine.account_synchronization_view(&account.id),
                        ) {
                            if nav.visible_page().as_ref() != Some(&page) {
                                return;
                            }
                            super::diagnostic::show(
                                &nav,
                                &engine,
                                &account,
                                (&view, status.as_ref()),
                            );
                        }
                    });
                }
            });
            group.add(&row);
        }
        if count == 0 {
            feedback.set_label(&gettext("No account problems are currently available."));
        } else {
            group.remove(&feedback);
        }
    });
}
