//! One account cursor follows the shared page.
use crate::{
    application::Context,
    ui::dashboard::sync::{
        health::SyncHealthCard,
        health_adapter,
        public::{operations_adapter, ActivitiesTracker, SyncActivitiesGroup, SyncOperationsList},
    },
};
use adw::{gtk, prelude::*};
use drivesync_engine::Account;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn update_problem_indicator(button: &gtk::Button, state: &drivesync_engine::sync_view::State) {
    button.set_visible(state.attention.has_problem());
}

fn active_operations(
    operations: &[operations_adapter::Operation],
) -> Vec<operations_adapter::Operation> {
    operations
        .iter()
        .filter(|operation| operation.data.active)
        .cloned()
        .collect()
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

#[derive(Clone)]
pub(super) struct SynchronizationView {
    pub widget: gtk::Box,
    pub problem_indicator: gtk::Button,
    operations: SyncOperationsList,
    health: SyncHealthCard,
    activities: SyncActivitiesGroup,
    activity_data: Rc<RefCell<ActivitiesTracker>>,
    global_activity_data: Rc<RefCell<ActivitiesTracker>>,
    pub history: crate::ui::dashboard::sync::recent_activity::RecentActivityList,
    pub history_visible: Rc<Cell<bool>>,
    history_task: Rc<SubscriptionTask>,
    task: Rc<SubscriptionTask>,
    detail: Rc<SubscriptionTask>,
    generation: Rc<Cell<u64>>,
    handler: Rc<RefCell<Option<gtk::glib::SignalHandlerId>>>,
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
        widget.append(&activities.widget);
        widget.append(&operations.widget);
        widget.set_visible(false);
        Self {
            widget,
            problem_indicator,
            operations,
            health,
            activities,
            activity_data: Rc::default(),
            global_activity_data,
            history: crate::ui::dashboard::sync::recent_activity::RecentActivityList::new(),
            history_visible: Rc::default(),
            history_task: Rc::default(),
            task: Rc::default(),
            detail: Rc::default(),
            generation: Rc::default(),
            handler: Rc::default(),
        }
    }
    pub fn select(
        &self,
        context: &Context,
        navigation: &adw::NavigationView,
        account: Option<&Account>,
    ) {
        self.problem_indicator.set_visible(false);
        self.operations.clear();
        self.generation.set(self.generation.get().wrapping_add(1));
        self.history_task.abort();
        self.history.clear();
        self.task.abort();
        self.detail.abort();
        if let Some(id) = self.handler.take() {
            self.problem_indicator.disconnect(id);
        }
        let Some((account, engine)) = account.cloned().zip(context.engine.borrow().clone()) else {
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
        let cached = Rc::new(RefCell::new(None::<Vec<drivesync_engine::RecentActivity>>));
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
        active
            .borrow_mut()
            .clone_from(&active_operations(&initial_operations));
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
                        .ok();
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
                active
                    .borrow_mut()
                    .clone_from(&active_operations(&next_operations));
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
}
#[cfg(test)]
mod tests;
