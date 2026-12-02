//! One account cursor follows the shared page.
use crate::{
    application::Context,
    ui::{
        components::folder_shortcuts::FolderShortcuts,
        dashboard::sync::{
            health::SyncHealthCard,
            health_adapter,
            public::{
                operations_adapter, ActivitiesTracker, SyncActivitiesGroup, SyncOperationsList,
            },
            recent_activity::RecentActivityEntry,
        },
    },
};
use adw::{gtk, prelude::*};
use drivesync_engine::{
    sync_view::{AccountView, ActivityKey, Outcome},
    Account, AccountId,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

fn update_problem_indicator(button: &gtk::Button, state: &drivesync_engine::sync_view::State) {
    button.set_visible(state.attention.has_problem());
}

/// Aborts a detached GLib future when its last UI owner is destroyed, even before realization.
#[derive(Default)]
pub(super) struct SubscriptionTask(RefCell<Option<gtk::glib::JoinHandle<()>>>);
impl SubscriptionTask {
    fn abort(&self) {
        if let Some(task) = self.0.borrow_mut().take() {
            task.abort();
        }
    }
    pub(super) fn set(&self, task: gtk::glib::JoinHandle<()>) {
        self.abort();
        *self.0.borrow_mut() = Some(task);
    }
}
impl Drop for SubscriptionTask {
    fn drop(&mut self) {
        if let Some(task) = self.0.get_mut().take() {
            task.abort();
        }
    }
}

fn recent_signature(view: &AccountView) -> Option<Vec<(ActivityKey, Outcome)>> {
    view.root.as_ref().map(|root| {
        root.recent
            .iter()
            .map(|result| (result.id, result.outcome))
            .collect()
    })
}

/// Latest global activity data consumed by the sidebar timer.
#[derive(Default)]
struct GlobalHistory {
    activities: Vec<RecentActivityEntry>,
    operations: Vec<operations_adapter::Operation>,
}

fn account_name(account: &Account) -> String {
    account
        .display_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .or(account
            .email
            .as_deref()
            .filter(|email| !email.trim().is_empty()))
        .unwrap_or(&account.provider_user_id)
        .to_owned()
}

#[derive(Clone)]
pub(super) struct SynchronizationView {
    pub widget: gtk::Box,
    pub problem_indicator: gtk::Button,
    operations: SyncOperationsList,
    health: SyncHealthCard,
    folder_shortcuts: FolderShortcuts,
    activities: SyncActivitiesGroup,
    activity_data: Rc<RefCell<ActivitiesTracker>>,
    global_activity_data: Rc<RefCell<ActivitiesTracker>>,
    pub history: crate::ui::dashboard::sync::recent_activity::RecentActivityList,
    pub history_visible: Rc<Cell<bool>>,
    history_task: Rc<SubscriptionTask>,
    global_task: Rc<SubscriptionTask>,
    task: Rc<SubscriptionTask>,
    detail: Rc<SubscriptionTask>,
    generation: Rc<Cell<u64>>,
    handler: Rc<RefCell<Option<gtk::glib::SignalHandlerId>>>,
    roster: Rc<RefCell<Vec<Account>>>,
    global: Rc<Cell<bool>>,
}
impl SynchronizationView {
    pub fn new(global_activity_data: Rc<RefCell<ActivitiesTracker>>) -> Self {
        let operations = SyncOperationsList::new();
        let problem_indicator = gtk::Button::builder()
            .icon_name("dialog-warning-symbolic")
            .css_classes(["flat", "warning"])
            .build();
        problem_indicator.set_widget_name("dashboard-sync-problems");
        problem_indicator.set_tooltip_text(Some(&gettextrs::gettext("Attention required")));
        problem_indicator.update_property(&[gtk::accessible::Property::Label(
            &gettextrs::gettext("Attention required"),
        )]);
        problem_indicator.set_visible(false);
        let health = SyncHealthCard::new();
        let folder_shortcuts = FolderShortcuts::new();
        let activities = SyncActivitiesGroup::new();
        health.connect_activated({
            let details = problem_indicator.downgrade();
            move |_| {
                if let Some(details) = details.upgrade() {
                    details.emit_clicked();
                }
            }
        });
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 24);
        widget.append(&health.widget);
        widget.append(&folder_shortcuts.widget);
        widget.append(&activities.widget);
        widget.append(&operations.widget);
        widget.set_visible(false);
        Self {
            widget,
            problem_indicator,
            operations,
            health,
            folder_shortcuts,
            activities,
            activity_data: Rc::default(),
            global_activity_data,
            history: crate::ui::dashboard::sync::recent_activity::RecentActivityList::new(),
            history_visible: Rc::default(),
            history_task: Rc::default(),
            global_task: Rc::default(),
            task: Rc::default(),
            detail: Rc::default(),
            generation: Rc::default(),
            handler: Rc::default(),
            roster: Rc::default(),
            global: Rc::default(),
        }
    }
    pub fn set_accounts(
        &self,
        context: &Context,
        navigation: &adw::NavigationView,
        accounts: &[Account],
    ) {
        *self.roster.borrow_mut() = accounts.to_vec();
        if self.global.get() {
            self.select(context, navigation, None);
        }
    }

    fn stop(&self) {
        self.problem_indicator.set_visible(false);
        self.operations.clear();
        self.generation.set(self.generation.get().wrapping_add(1));
        self.history_task.abort();
        self.global_task.abort();
        self.history.clear();
        self.task.abort();
        self.detail.abort();
        if let Some(id) = self.handler.take() {
            self.problem_indicator.disconnect(id);
        }
    }

    pub fn select(
        &self,
        context: &Context,
        navigation: &adw::NavigationView,
        account: Option<&Account>,
    ) {
        self.stop();
        self.folder_shortcuts.set_account(account);
        let Some(account) = account.cloned() else {
            self.global.set(true);
            self.widget.set_visible(false);
            self.show_global(context);
            return;
        };
        self.global.set(false);
        let Some(engine) = context.engine.borrow().clone() else {
            self.widget.set_visible(false);
            return;
        };
        let Some(mut cursor) = engine.subscribe_account_synchronization_view(&account.id) else {
            self.widget.set_visible(false);
            return;
        };
        let generation = self.generation.get();
        let history = self.history.clone();
        let task_history = self.history.clone();
        let visible = self.history_visible.clone();
        let history_visible = visible.clone();
        let task_visible = visible.clone();
        let cached = Rc::new(RefCell::new(None::<Vec<RecentActivityEntry>>));
        let history_cache = cached.clone();
        let active = Rc::new(RefCell::new(Vec::<operations_adapter::Operation>::new()));
        let history_active = active.clone();
        let generations = self.generation.clone();
        let weak = self.widget.downgrade();
        self.history_task
            .set(gtk::glib::spawn_future_local(async move {
                let mut rendered = None;
                loop {
                    if generation != generations.get() || weak.upgrade().is_none() {
                        break;
                    }
                    let now = gtk::glib::real_time() / 1000;
                    if history_visible.get() {
                        let state = (
                            history_cache.borrow().clone(),
                            history_active.borrow().clone(),
                            now / 60_000,
                        );
                        if rendered.as_ref() != Some(&state) {
                            history.show(state.0.as_deref(), &state.1, now);
                            rendered = Some(state);
                        }
                    } else {
                        rendered = None;
                    }
                    gtk::glib::timeout_future_seconds(1).await;
                }
            }));
        self.handler
            .replace(Some(self.problem_indicator.connect_clicked({
                let nav = navigation.downgrade();
                let engine = engine.clone();
                let account = account.clone();
                let detail = self.detail.clone();
                let generations = self.generation.clone();
                move |_| {
                    let (nav, engine, account, generations) = (
                        nav.clone(),
                        engine.clone(),
                        account.clone(),
                        generations.clone(),
                    );
                    detail.set(gtk::glib::spawn_future_local(async move {
                        let status = engine.synchronization_status(account.id.clone()).await.ok();
                        let Some(view) = engine.account_synchronization_view(&account.id) else {
                            return;
                        };
                        if generations.get() == generation {
                            if let Some(nav) = nav.upgrade() {
                                super::diagnostic::show(
                                    &nav,
                                    &engine,
                                    &account,
                                    (&view, status.as_ref()),
                                );
                            }
                        }
                    }));
                }
            })));
        let initial = cursor.current();
        update_problem_indicator(&self.problem_indicator, &initial.state);
        let initial_operations = operations_adapter::account(&initial, None);
        active.borrow_mut().clone_from(&initial_operations);
        self.operations.update(initial_operations);
        if visible.get() {
            let now = gtk::glib::real_time() / 1000;
            self.history
                .show(cached.borrow().as_deref(), &active.borrow(), now);
        }
        self.activity_data.borrow_mut().account(&initial);
        self.activities.update(
            &self
                .activity_data
                .borrow_mut()
                .supplement(&initial, &self.global_activity_data.borrow()),
        );
        self.health.update(health_adapter::account(&initial));
        self.widget.set_visible(true);
        let problem_indicator = self.problem_indicator.clone();
        let operations = self.operations.clone();
        let health = self.health.clone();
        let activities = self.activities.clone();
        let activity_data = self.activity_data.clone();
        let global_activity_data = self.global_activity_data.clone();
        let widget = self.widget.downgrade();
        let generations = self.generation.clone();
        self.task.set(gtk::glib::spawn_future_local(async move {
            let mut view = initial;
            let mut previous_recent = None;
            loop {
                let recent = view.root.as_ref().map(|root| {
                    root.recent
                        .iter()
                        .map(|result| (result.id, result.outcome))
                        .collect::<Vec<_>>()
                });
                if previous_recent.as_ref() != Some(&recent) {
                    previous_recent = Some(recent);
                    let entries = engine
                        .recent_synchronization_activity(account.id.clone(), 50)
                        .await
                        .ok()
                        .map(|entries| {
                            entries
                                .into_iter()
                                .map(RecentActivityEntry::account)
                                .collect()
                        });
                    if generation != generations.get() || widget.upgrade().is_none() {
                        break;
                    }
                    cached.replace(entries);
                }
                let Some(next) = cursor.changed().await else {
                    problem_indicator.set_visible(false);
                    operations.clear();
                    active.borrow_mut().clear();
                    if task_visible.get() {
                        let now = gtk::glib::real_time() / 1000;
                        task_history.show(cached.borrow().as_deref(), &active.borrow(), now);
                    }
                    if let Some(widget) = widget.upgrade() {
                        widget.set_visible(false);
                    }
                    break;
                };
                if generation != generations.get() || widget.upgrade().is_none() {
                    break;
                }
                update_problem_indicator(&problem_indicator, &next.state);
                let next_operations = operations_adapter::account(&next, None);
                active.borrow_mut().clone_from(&next_operations);
                operations.update(next_operations);
                if task_visible.get() {
                    let now = gtk::glib::real_time() / 1000;
                    task_history.show(cached.borrow().as_deref(), &active.borrow(), now);
                }
                activity_data.borrow_mut().account(&next);
                activities.update(
                    &activity_data
                        .borrow_mut()
                        .supplement(&next, &global_activity_data.borrow()),
                );
                health.update(health_adapter::account(&next));
                view = next;
            }
        }));
    }

    /// Presents active and durable operations from every account while Home is selected.
    fn show_global(&self, context: &Context) {
        let Some(engine) = context.engine.borrow().clone() else {
            return;
        };
        let mut cursor = engine.subscribe_synchronization_view();
        let initial = cursor.current();
        let generation = self.generation.get();
        let generations = self.generation.clone();
        let roster = self.roster.clone();
        let state = Rc::new(RefCell::new(GlobalHistory {
            activities: Vec::new(),
            operations: {
                let roster = roster.borrow();
                operations_adapter::global(&initial, &roster)
            },
        }));
        let visible = self.history_visible.clone();
        let history = self.history.clone();
        let weak = self.history.widget.downgrade();
        if visible.get() {
            let now = gtk::glib::real_time() / 1000;
            let state = state.borrow();
            history.show(Some(&state.activities), &state.operations, now);
        }
        self.history_task.set(gtk::glib::spawn_future_local({
            let shared = state.clone();
            let visible = visible.clone();
            let history = history.clone();
            let weak = weak.clone();
            let generations = generations.clone();
            async move {
                let mut rendered = None;
                loop {
                    if generation != generations.get() || weak.upgrade().is_none() {
                        break;
                    }
                    let now = gtk::glib::real_time() / 1000;
                    if visible.get() {
                        let current = {
                            let state = shared.borrow();
                            (
                                state.activities.clone(),
                                state.operations.clone(),
                                now / 60_000,
                            )
                        };
                        if rendered.as_ref() != Some(&current) {
                            let state = shared.borrow();
                            history.show(Some(&state.activities), &state.operations, now);
                            rendered = Some(current);
                        }
                    } else {
                        rendered = None;
                    }
                    gtk::glib::timeout_future_seconds(1).await;
                }
            }
        }));
        let weak = self.history.widget.downgrade();
        self.global_task
            .set(gtk::glib::spawn_future_local(async move {
                let mut view = initial;
                let mut cached = BTreeMap::<AccountId, Vec<RecentActivityEntry>>::new();
                let mut previous =
                    BTreeMap::<AccountId, Option<Vec<(ActivityKey, Outcome)>>>::new();
                loop {
                    let mut fetch = Vec::new();
                    previous.retain(|id, _| view.accounts.contains_key(id));
                    cached.retain(|id, _| view.accounts.contains_key(id));
                    for (id, account_view) in &view.accounts {
                        if id != &account_view.account {
                            continue;
                        }
                        let signature = recent_signature(account_view);
                        if previous.get(id) != Some(&signature) || !cached.contains_key(id) {
                            fetch.push(id.clone());
                        }
                        previous.insert(id.clone(), signature);
                    }
                    for id in fetch {
                        let entries = engine
                            .recent_synchronization_activity(id.clone(), 50)
                            .await
                            .ok();
                        if generation != generations.get() || weak.upgrade().is_none() {
                            return;
                        }
                        if let Some(entries) = entries {
                            let name = roster
                                .borrow()
                                .iter()
                                .find(|account| account.id == id)
                                .map(account_name)
                                .unwrap_or_else(|| id.0.clone());
                            cached.insert(
                                id.clone(),
                                entries
                                    .into_iter()
                                    .map(|activity| RecentActivityEntry {
                                        account: Some(id.clone()),
                                        account_name: Some(name.clone()),
                                        activity,
                                    })
                                    .collect(),
                            );
                        } else {
                            // Keep any previous history and avoid retrying an unavailable scope
                            // until its published results change.
                            cached.entry(id).or_default();
                        }
                    }
                    let mut activities: Vec<_> = cached.values().flatten().cloned().collect();
                    activities.sort_unstable_by(|left, right| {
                        right
                            .activity
                            .confirmed_at
                            .unix_millis
                            .cmp(&left.activity.confirmed_at.unix_millis)
                            .then_with(|| {
                                left.account
                                    .as_ref()
                                    .map(|id| &id.0)
                                    .cmp(&right.account.as_ref().map(|id| &id.0))
                            })
                            .then_with(|| left.activity.name.cmp(&right.activity.name))
                    });
                    activities.truncate(50);
                    let operations = {
                        let roster = roster.borrow();
                        operations_adapter::global(&view, &roster)
                    };
                    {
                        let mut state = state.borrow_mut();
                        state.activities = activities;
                        state.operations = operations;
                    }
                    let Some(next) = cursor.changed().await else {
                        let mut state = state.borrow_mut();
                        state.activities.clear();
                        state.operations.clear();
                        break;
                    };
                    if generation != generations.get() || weak.upgrade().is_none() {
                        break;
                    }
                    view = next;
                }
            }));
    }
}
#[cfg(test)]
mod tests;
