//! Bounded, coalesced account metadata refreshes and stale-result guards.
use super::{projection, AccountMeta, DesktopIntegration, MetadataTask, Shared, Slot};
use adw::gtk::glib;
use drivesync_engine::{Account, AccountId, Engine, ListAccountsRequest};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
impl Shared {
    pub(super) fn retain_metadata(&mut self) {
        let view = &self.view;
        self.metadata.retain(|id, _| view.accounts.contains_key(id));
    }

    pub(super) fn needs_metadata(&self) -> bool {
        self.view
            .accounts
            .keys()
            .any(|id| !self.metadata.contains_key(id))
    }

    fn next_metadata_token(&mut self) -> Option<u64> {
        if self.stopped {
            return None;
        }
        self.metadata_request = self.metadata_request.saturating_add(1);
        Some(self.metadata_request)
    }

    /// Starts the adapter's own refresh unless one is already running.
    pub(super) fn begin_metadata_request(&mut self) -> Option<u64> {
        if self.metadata_in_flight || self.metadata_examined.as_ref() == Some(&self.roster()) {
            return None;
        }
        let token = self.next_metadata_token()?;
        self.metadata_in_flight = true;
        self.metadata_examined = Some(self.roster());
        Some(token)
    }

    /// Starts an explicit metadata probe. It may overlap the adapter's own refresh.
    pub(super) fn begin_metadata_probe(&mut self) -> Option<u64> {
        self.next_metadata_token()
    }

    pub(super) fn roster(&self) -> BTreeSet<AccountId> {
        self.view.accounts.keys().cloned().collect()
    }

    /// Only a response adding metadata with a coalesced roster change can ask for one
    /// follow-up. Missing optional metadata alone never schedules another query.
    pub(super) fn complete_metadata_request(
        &mut self,
        token: u64,
        metadata: Option<BTreeMap<AccountId, AccountMeta>>,
    ) -> bool {
        self.metadata_in_flight = false;
        let changed = self.metadata_examined.is_none();
        let before: BTreeSet<_> = self.metadata.keys().cloned().collect();
        self.complete_metadata(token, metadata);
        let progressed = self.metadata.keys().any(|id| !before.contains(id));
        let more = !self.stopped && progressed && changed && self.needs_metadata();
        if !more {
            self.metadata_examined = Some(self.roster());
        }
        more
    }

    pub(super) fn complete_metadata(
        &mut self,
        token: u64,
        metadata: Option<BTreeMap<AccountId, AccountMeta>>,
    ) {
        let Some(metadata) = metadata else {
            return;
        };
        if self.stopped || token <= self.metadata_applied {
            return;
        }
        self.metadata_applied = token;
        self.metadata = metadata;
        self.retain_metadata();
        self.reproject();
    }

    /// Applies authoritative local metadata supplied by an existing UI flow.
    pub(super) fn set_metadata(&mut self, accounts: &[Account]) {
        if self.stopped {
            return;
        }
        // Suppress any in-flight result that started before this authoritative update.
        let token = self
            .next_metadata_token()
            .expect("metadata token is unavailable only after teardown");
        self.metadata_applied = token;
        self.metadata = projection::metadata(accounts);
        self.retain_metadata();
        self.reproject();
    }
}

/// Refreshes optional account metadata without blocking the Engine subscription.
pub(super) fn schedule_metadata_refresh(
    engine: Engine,
    shared: Rc<RefCell<Shared>>,
    task: &MetadataTask,
) {
    if shared.borrow().stopped
        || !shared.borrow().needs_metadata()
        || shared.borrow().metadata_examined.as_ref() == Some(&shared.borrow().roster())
    {
        return;
    }
    if task.borrow().is_some() {
        return;
    }
    let slot = task.clone();
    let handle = glib::spawn_future_local(async move {
        refresh_metadata(&shared, || async {
            engine
                .list_accounts(ListAccountsRequest { provider: None })
                .await
                .ok()
                .map(|result| projection::metadata(&result.accounts))
        })
        .await;
        *slot.borrow_mut() = None;
    });
    *task.borrow_mut() = Some(handle);
}

/// Executes at most one complementary query, even if the roster keeps changing.
pub(super) async fn refresh_metadata<F, Fut>(shared: &Rc<RefCell<Shared>>, mut query: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<BTreeMap<AccountId, AccountMeta>>>,
{
    for _ in 0..2 {
        let Some(token) = shared.borrow_mut().begin_metadata_request() else {
            break;
        };
        let result = query().await;
        if !shared.borrow_mut().complete_metadata_request(token, result) {
            break;
        }
    }
    // Consume changes seen during the final query as well: later publications of
    // the same roster must not turn this bounded task into an unbounded sequence.
    let mut shared = shared.borrow_mut();
    shared.metadata_examined = Some(shared.roster());
}

/// Re-reads local account records after a change that does not alter the Engine view.
pub(crate) async fn refresh_accounts(slot: &Slot, engine: &Engine) {
    let Some(shared) = slot.borrow().as_ref().map(|service| service.shared.clone()) else {
        return;
    };
    let Some(token) = shared.borrow_mut().begin_metadata_probe() else {
        return;
    };
    let Ok(result) = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
    else {
        return;
    };
    shared
        .borrow_mut()
        .complete_metadata(token, Some(projection::metadata(&result.accounts)));
}

impl DesktopIntegration {
    pub(super) fn update_accounts(&self, accounts: &[Account]) {
        self.shared.borrow_mut().set_metadata(accounts);
    }
}
