//! Home composition and global subscription.
use crate::ui::dashboard::subscription::SubscriptionTask;
use crate::{
    application::Context,
    ui::dashboard::{
        components::{
            accounts_group::AccountsGroup, sync_activities_group::SyncActivitiesGroup,
            sync_operations_group::SyncOperationsGroup, sync_status_card::SyncStatusCard,
        },
        presentation::{
            activities::ActivitiesTracker,
            health::{self as health_adapter, models::SyncHealth},
            operations as operations_adapter,
        },
    },
};
use adw::{gtk, prelude::*};
use drivesync_engine::{sync_view::EngineView, Account, Engine, ListAccountsRequest};
use gettextrs::gettext;
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(in crate::ui::dashboard) struct Home {
    pub(in crate::ui::dashboard) widget: gtk::Box,
    pub(in crate::ui::dashboard) set_accounts: Rc<dyn Fn(Vec<Account>)>,
    pub(in crate::ui::dashboard) set_unavailable: Rc<dyn Fn()>,
}

pub(in crate::ui::dashboard) fn build(
    context: &Context,
    navigation: &adw::NavigationView,
    activity_data: Rc<RefCell<ActivitiesTracker>>,
    navigate: impl Fn(&str) + 'static,
) -> Home {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 24);
    content.set_widget_name("dashboard-home");
    let card = SyncStatusCard::new();
    card.update(SyncHealth::Checking);
    content.append(&card.widget);
    let activities = Rc::new(SyncActivitiesGroup::new());
    content.append(&activities.widget);
    let operations = Rc::new(SyncOperationsGroup::new());
    content.append(&operations.widget);
    let list = AccountsGroup::new(navigate);
    content.append(&list.widget);
    let roster = Rc::new(RefCell::new(None::<Vec<Account>>));
    let latest = Rc::new(RefCell::new(None::<Arc<EngineView>>));
    let update_list: Rc<dyn Fn(Vec<_>) -> bool> = Rc::new(list.weak_updater());
    let set_accounts: Rc<dyn Fn(Vec<Account>)> = Rc::new({
        let roster = roster.clone();
        let latest = latest.clone();
        let update_list = update_list.clone();
        let operations = operations.clone();
        move |accounts| {
            update_list(health_adapter::accounts(
                &accounts,
                latest.borrow().as_deref(),
            ));
            if let Some(view) = latest.borrow().as_deref() {
                operations.update(operations_adapter::global(view, &accounts));
            }
            *roster.borrow_mut() = Some(accounts);
        }
    });
    let set_unavailable: Rc<dyn Fn()> = Rc::new({
        let roster = roster.clone();
        let unavailable = list.weak_unavailable();
        move || {
            if roster.borrow().is_none() {
                unavailable();
            }
        }
    });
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
        let current = cursor.current();
        card.update(health_adapter::global(&current));
        activities.update(&activity_data.borrow_mut().global(&current));
        operations.update(operations_adapter::global(
            &current,
            roster.borrow().as_deref().unwrap_or(&[]),
        ));
        *latest.borrow_mut() = Some(current.clone());
        let mut ids: Vec<_> = current.accounts.keys().cloned().collect();
        let update = card.weak_updater();
        let navigation = navigation.downgrade();
        let task = Rc::new(SubscriptionTask::default());
        let weak_activities = Rc::downgrade(&activities);
        let weak_operations = Rc::downgrade(&operations);
        task.set(gtk::glib::spawn_future_local(async move {
            while let Some(view) = cursor.changed().await {
                if !update(health_adapter::global(&view)) {
                    return;
                }
                let Some(activities) = weak_activities.upgrade() else {
                    return;
                };
                activities.update(&activity_data.borrow_mut().global(&view));
                if let Some(operations) = weak_operations.upgrade() {
                    operations.update(operations_adapter::global(
                        &view,
                        roster.borrow().as_deref().unwrap_or(&[]),
                    ));
                }
                let next_ids: Vec<_> = view.accounts.keys().cloned().collect();
                if ids != next_ids {
                    ids = next_ids;
                    if let Some(navigation) = navigation.upgrade() {
                        let _ = navigation.activate_action("dashboard.refresh", None);
                    }
                }
                *latest.borrow_mut() = Some(view);
                if let Some(accounts) = roster.borrow().as_ref() {
                    if !update_list(health_adapter::accounts(
                        accounts,
                        latest.borrow().as_deref(),
                    )) {
                        return;
                    }
                }
            }
            update(SyncHealth::NeedsAttention);
            if let Some(activities) = weak_activities.upgrade() {
                activities.update(&Default::default());
            }
            if let Some(operations) = weak_operations.upgrade() {
                operations.clear();
            }
            *latest.borrow_mut() = None;
            if let Some(accounts) = roster.borrow().as_ref() {
                let mut unavailable = health_adapter::accounts(accounts, None);
                for account in &mut unavailable {
                    account.health = SyncHealth::NeedsAttention;
                }
                update_list(unavailable);
            }
        }));
        // The signal owns the task; the future itself only holds weak widget references.
        content.connect_visible_notify(move |_| {
            let _ = &task;
            let _ = &activities;
            let _ = &operations;
        });
    } else {
        card.widget.set_visible(false);
        operations.widget.set_visible(false);
        content.append(&gtk::Label::new(Some(&gettext(
            "Synchronization status is unavailable.",
        ))));
    }
    Home {
        widget: content,
        set_accounts,
        set_unavailable,
    }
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
                feedback.set_label(&crate::core::error_messages::engine_error(&error));
                return;
            }
        };
        let view = engine.synchronization_view();
        let mut count = 0;
        for account in result.accounts {
            if view.accounts.get(&account.id).is_none_or(|v| {
                !matches!(
                    health_adapter::account(v),
                    SyncHealth::Pending | SyncHealth::NeedsAttention
                )
            }) {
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
