//! One account projection per root revision, shared by account and global watch channels.
use super::{
    synchronization::{AccountSnapshot, SynchronizationSnapshots},
    *,
};
use crate::{orchestrator::OrchestratorHandle, sync_view::*};
use std::collections::BTreeMap;
use tokio::sync::watch;

struct Publications {
    inputs: SynchronizationSnapshots,
    startup_failures: BTreeMap<AccountId, crate::SynchronizationFailureDetail>,
    accounts: BTreeMap<AccountId, watch::Sender<Arc<AccountView>>>,
    global: watch::Sender<Arc<EngineView>>,
}

pub(super) struct Views(Mutex<Publications>);
impl Views {
    pub(super) fn new(accounts: Vec<Account>) -> Self {
        let accounts: BTreeMap<_, _> = accounts
            .into_iter()
            .map(|a| {
                let view = Arc::new(AccountView {
                    account: a.id.clone(),
                    revision: 0,
                    state: inactive(a.state == AccountState::Connected),
                    root: None,
                });
                (a.id, watch::channel(view).0)
            })
            .collect();
        let initial = compose(
            0,
            accounts
                .iter()
                .map(|(id, s)| (id.clone(), s.borrow().clone()))
                .collect(),
            None,
        );
        Self(Mutex::new(Publications {
            inputs: SynchronizationSnapshots {
                accounts: BTreeMap::new(),
            },
            accounts,
            startup_failures: BTreeMap::new(),
            global: watch::channel(Arc::new(initial)).0,
        }))
    }
    pub(super) fn register(&self, account: &Account) {
        let mut p = self.0.lock().unwrap();
        if let Some(s) = p.accounts.get(&account.id) {
            let view = s.borrow();
            if view.root.is_some()
                || view.state.available == (account.state == AccountState::Connected)
            {
                return;
            }
        }
        p.inactive(account.id.clone(), account.state == AccountState::Connected);
    }
    pub(super) fn failed(&self, id: &AccountId, error: &EngineError, root: &std::path::Path) {
        let mut p = self.0.lock().unwrap();
        p.startup_failures.insert(
            id.clone(),
            crate::SynchronizationFailureDetail {
                item: crate::SynchronizationItem {
                    local_path: Some(root.into()),
                    item_id: None,
                    remote_id: None,
                    display_name: None,
                },
                code: format!("{:?}", error.kind),
                message: format!("Session initialization: {}", error.message),
            },
        );
        if p.accounts.contains_key(id) {
            p.inputs.accounts.remove(id);
            p.inactive(id.clone(), false);
        }
    }
    pub(super) fn remove(&self, id: &AccountId) {
        let mut p = self.0.lock().unwrap();
        p.inputs.accounts.remove(id);
        p.startup_failures.remove(id);
        if p.accounts.remove(id).is_some() {
            p.publish_global();
        }
    }
    pub(super) fn bind(self: &Arc<Self>, worker: &OrchestratorHandle) {
        let views = Arc::downgrade(self);
        worker.coordinator.bind_publication(
            || {
                self.publish(
                    AccountSnapshot {
                        root: worker.snapshot(),
                    },
                    true,
                )
            },
            move |root| {
                if let Some(views) = views.upgrade() {
                    views.publish(AccountSnapshot { root }, false);
                }
            },
        );
    }
    pub(super) fn final_root(&self, worker: &OrchestratorHandle) {
        self.publish(
            AccountSnapshot {
                root: worker.snapshot(),
            },
            false,
        );
    }
    pub(super) fn publish(&self, input: AccountSnapshot, bind: bool) {
        let id = &input.root.scope.account;
        let snapshot = &input.root;
        let previous = {
            let p = self.0.lock().unwrap();
            if !bind && !p.accepts(&input) {
                return;
            }
            p.accounts
                .get(id)
                .and_then(|s| s.borrow().root.clone())
                .filter(|old| old.session == snapshot.session)
        };
        let root = Arc::new(project_root(snapshot, previous.as_deref()));
        let mut p = self.0.lock().unwrap();
        if !bind && !p.accepts(&input) {
            return;
        }
        p.startup_failures.remove(id);
        let revision = p.global.borrow().revision + 1;
        let view = AccountView {
            account: id.clone(),
            revision,
            state: root.state.clone(),
            root: Some(root),
        };
        p.inputs.accounts.insert(id.clone(), input);
        p.publish_account(view);
    }
    #[cfg(test)]
    pub(super) fn inputs(&self) -> SynchronizationSnapshots {
        self.0.lock().unwrap().inputs.clone()
    }
}
impl Publications {
    fn accepts(&self, input: &AccountSnapshot) -> bool {
        self.inputs
            .accounts
            .get(&input.root.scope.account)
            .is_some_and(|old| {
                old.root.session == input.root.session && old.root.revision < input.root.revision
            })
    }
    fn inactive(&mut self, account: AccountId, available: bool) {
        let revision = self.global.borrow().revision + 1;
        self.publish_account(AccountView {
            account,
            revision,
            state: inactive(available),
            root: None,
        });
    }
    fn publish_account(&mut self, view: AccountView) {
        let id = view.account.clone();
        let value = Arc::new(view);
        if let Some(sender) = self.accounts.get(&id) {
            sender.send_replace(value);
        } else {
            self.accounts.insert(id, watch::channel(value).0);
        }
        self.publish_global();
    }
    fn publish_global(&self) {
        let old = self.global.borrow().clone();
        let accounts = self
            .accounts
            .iter()
            .map(|(id, s)| (id.clone(), s.borrow().clone()))
            .collect();
        self.global.send_replace(Arc::new(compose(
            old.revision + 1,
            accounts,
            old.featured.as_ref().map(|a| a.id),
        )));
    }
}

impl Engine {
    /// Latest initialization failure, or bounded execution failures from the current
    /// session. Initialization details clear only after successful admission or removal.
    pub fn synchronization_failure_details(
        &self,
        id: &AccountId,
    ) -> Vec<crate::SynchronizationFailureDetail> {
        let publications = self.inner.views.0.lock().unwrap();
        if let Some(failure) = publications.startup_failures.get(id) {
            return vec![failure.clone()];
        }
        let Some(account) = publications.inputs.accounts.get(id) else {
            return Vec::new();
        };
        account
            .root
            .results
            .iter()
            .filter_map(|record| {
                let dispatch = record.dispatch.as_ref()?;
                let failure = dispatch.failure.as_ref()?;
                // A rejected precondition before dispatch is a refresh wait, with no applied effect.
                if dispatch.outcome == Some(crate::orchestrator::DispatchStatus::Skipped)
                    && failure.code == "PreconditionFailed"
                {
                    return None;
                }
                Some(crate::SynchronizationFailureDetail {
                    item: dispatch.item.clone(),
                    code: failure.code.clone(),
                    message: failure.message.clone(),
                })
            })
            .collect()
    }

    /// Latest Engine-wide state, including accounts without a running scope.
    pub fn synchronization_view(&self) -> Arc<EngineView> {
        self.inner.views.0.lock().unwrap().global.borrow().clone()
    }
    /// Latest state for a known account. Removal makes it absent immediately.
    pub fn account_synchronization_view(&self, id: &AccountId) -> Option<Arc<AccountView>> {
        self.inner
            .views
            .0
            .lock()
            .unwrap()
            .accounts
            .get(id)
            .map(|s| s.borrow().clone())
    }
    /// Coalescing global notifications include roster changes.
    pub fn subscribe_synchronization_view(&self) -> ViewSubscription<EngineView> {
        ViewSubscription(self.inner.views.0.lock().unwrap().global.subscribe())
    }
    /// Survives worker replacement. Removing the account closes its publication channel.
    pub fn subscribe_account_synchronization_view(
        &self,
        id: &AccountId,
    ) -> Option<ViewSubscription<AccountView>> {
        Some(ViewSubscription(
            self.inner
                .views
                .0
                .lock()
                .unwrap()
                .accounts
                .get(id)?
                .subscribe(),
        ))
    }
}
