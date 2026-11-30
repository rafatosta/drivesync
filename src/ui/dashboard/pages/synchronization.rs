//! One account cursor follows the shared page. The global cursor belongs to the dashboard.
use crate::{
    application::Context,
    ui::dashboard::sync::{
        controller::SubscriptionTask,
        public::{AccountStatus, GlobalStatus},
    },
};
use adw::{gtk, prelude::*};
use drivesync_engine::{
    sync_view::{AccountView, Convergence, Lifecycle, Operational},
    Account,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(super) fn global(context: &Context) -> adw::PreferencesGroup {
    let card = GlobalStatus::new();
    let task = SubscriptionTask::default();
    let Some(engine) = context.engine.borrow().clone() else {
        card.widget.set_visible(false);
        return card.widget;
    };
    let mut cursor = engine.subscribe_synchronization_view();
    let update = card.updater();
    update(&cursor.current());
    let weak = card.widget.downgrade();
    // The widget owns the cancellation handle; the future only owns a weak widget reference.

    let task = Rc::new(task);
    task.set(gtk::glib::spawn_future_local(async move {
        while let Some(v) = cursor.changed().await {
            if weak.upgrade().is_none() {
                break;
            }
            update(&v);
        }
    }));
    card.widget.connect_destroy(move |_| task.abort());
    card.widget
}

#[derive(Clone)]
pub(super) struct SynchronizationView {
    pub widget: gtk::Box,
    pub problem_indicator: gtk::Button,
    card: AccountStatus,
    pub history: crate::ui::dashboard::sync::recent_activity::RecentActivityList,
    pub history_visible: Rc<Cell<bool>>,
    history_task: Rc<SubscriptionTask>,
    task: Rc<SubscriptionTask>,
    audit: Rc<SubscriptionTask>,
    detail: Rc<SubscriptionTask>,
    generation: Rc<Cell<u64>>,
    dialogs: Rc<RefCell<Vec<gtk::Window>>>,
    handler: Rc<RefCell<Option<gtk::glib::SignalHandlerId>>>,
}
impl SynchronizationView {
    pub fn new() -> Self {
        let card = AccountStatus::new();
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.append(&card.widget);
        widget.set_visible(false);
        Self {
            widget,
            problem_indicator: card.problem_indicator.clone(),
            card,
            history: crate::ui::dashboard::sync::recent_activity::RecentActivityList::new(),
            history_visible: Rc::default(),
            history_task: Rc::default(),
            task: Rc::default(),
            audit: Rc::default(),
            detail: Rc::default(),
            generation: Rc::default(),
            dialogs: Rc::default(),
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
        self.generation.set(self.generation.get().wrapping_add(1));
        self.history_task.abort();
        self.history.clear();
        self.task.abort();
        self.audit.abort();
        self.detail.abort();
        if let Some(id) = self.handler.take() {
            self.card.details.disconnect(id);
        }
        for dialog in self.dialogs.borrow_mut().drain(..) {
            dialog.close();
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
        let visible = self.history_visible.clone();
        let cached = Rc::new(RefCell::new(None::<Vec<drivesync_engine::RecentActivity>>));
        let history_cache = cached.clone();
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
                    if visible.get() {
                        let state = (history_cache.borrow().clone(), now / 60_000);
                        if rendered.as_ref() != Some(&state) {
                            history.show(state.0.as_deref(), now);
                            rendered = Some(state);
                        }
                    } else {
                        rendered = None;
                    }
                    gtk::glib::timeout_future_seconds(1).await;
                }
            }));
        self.handler
            .replace(Some(self.card.details.connect_clicked({
                let nav = navigation.downgrade();
                let dialogs = self.dialogs.clone();
                let engine = engine.clone();
                let account = account.clone();
                let detail = self.detail.clone();
                let generations = self.generation.clone();
                move |_| {
                    let (nav, dialogs, engine, account, generations) = (
                        nav.clone(),
                        dialogs.clone(),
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
                                    &dialogs,
                                );
                            }
                        }
                    }));
                }
            })));
        let initial = cursor.current();
        self.card.update(&initial);
        self.widget.set_visible(true);
        let card = self.card.clone();
        let widget = self.widget.downgrade();
        let generations = self.generation.clone();
        let audit = self.audit.clone();
        self.task.set(gtk::glib::spawn_future_local(async move {
            let mut view = initial;
            let mut previous_idle = None;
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
                let idle = audit_episode(&view);
                if !view.root.as_ref().is_some_and(|r| r.audit_in_progress) && idle != previous_idle
                {
                    previous_idle = idle;
                    if idle.is_some() {
                        let engine = engine.clone();
                        let account = account.id.clone();
                        audit.set(gtk::glib::spawn_future_local(async move {
                            // Keep the functional idle/no-issue admission check used by the existing dashboard.
                            if engine
                                .synchronization_status(account.clone())
                                .await
                                .is_ok_and(|s| {
                                    s.state == drivesync_engine::SynchronizationState::Idle
                                        && s.issue.is_none()
                                })
                            {
                                let _ = engine.synchronization_audit(account).await;
                            }
                        }));
                    }
                }
                let Some(next) = cursor.changed().await else {
                    card.problem_indicator.set_visible(false);
                    if let Some(widget) = widget.upgrade() {
                        widget.set_visible(false);
                    }
                    break;
                };
                if generation != generations.get() || widget.upgrade().is_none() {
                    break;
                }
                card.update(&next);
                view = next;
            }
        }));
    }
}
fn audit_episode(v: &AccountView) -> Option<u64> {
    let root = v.root.as_ref()?;
    (v.state.lifecycle == Lifecycle::Active
        && v.state.operational == Operational::Idle
        && v.state.available
        && !v.state.attention.required()
        && v.state.convergence != Convergence::Confirmed)
        .then_some(root.session)
}

#[cfg(test)]
mod tests;
