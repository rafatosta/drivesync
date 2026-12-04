//! Global recent-activity subscription while Home is selected.
use super::*;
use drivesync_engine::sync_view::{AccountView, ActivityKey, Outcome};
use std::collections::BTreeMap;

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

impl SynchronizationView {
    /// Presents active and durable operations from every account while Home is selected.
    pub(super) fn show_global(&self, context: &Context) {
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
