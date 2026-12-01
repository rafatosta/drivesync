//! Read-only desktop integration over the Engine's public synchronization views.
//!
//! The service is an adapter: it subscribes once to the global Engine view, projects
//! the latest immutable sample into the versioned D-Bus contract and publishes only
//! semantic changes. It never starts workers, requests audits or queries providers.
mod contract;
mod dbus;
mod projection;
mod publisher;
#[cfg(test)]
mod tests;

use crate::services::preferences::Preferences;
use adw::gtk::glib;
use contract::{AccountMeta, Snapshot};
use dbus::DbusService;
use drivesync_engine::{
    sync_view::{EngineView, ViewSubscription},
    Account, AccountId, Engine, ListAccountsRequest,
};
use publisher::SnapshotStore;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

/// Shared application slot that keeps the service alive for the process lifetime.
pub(crate) type Slot = Rc<RefCell<Option<DesktopIntegration>>>;

type MetadataTask = Rc<RefCell<Option<glib::JoinHandle<()>>>>;

/// Process-local owner of the D-Bus subscription and its current snapshot.
pub(crate) struct DesktopIntegration {
    shared: Rc<RefCell<Shared>>,
    task: RefCell<Option<glib::JoinHandle<()>>>,
    metadata_task: MetadataTask,
}

struct Shared {
    store: SnapshotStore,
    metadata: BTreeMap<AccountId, AccountMeta>,
    details_shared: bool,
    dbus: Option<DbusService>,
    view: Arc<EngineView>,
    /// Sequence assigned when a metadata request starts.
    metadata_request: u64,
    /// Highest sequence whose result was applied. Older results are discarded.
    metadata_applied: u64,
    /// Coalesces the adapter's own roster refreshes; explicit refreshes may overlap.
    metadata_in_flight: bool,
    /// Set before teardown so late completions never publish again.
    stopped: bool,
}

/// Starts the service once per process and refreshes local account metadata afterwards.
pub(crate) fn attach(slot: &Slot, engine: &Engine, accounts: &[Account], application_id: &str) {
    if let Some(service) = slot.borrow().as_ref() {
        service.update_accounts(accounts);
        return;
    }
    let service = DesktopIntegration::start(engine.clone(), accounts, application_id);
    *slot.borrow_mut() = Some(service);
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

/// Applies the persisted privacy choice immediately to the published snapshot.
pub(crate) fn set_share_details(slot: &Slot, value: bool) {
    if let Some(service) = slot.borrow().as_ref() {
        service.set_share_details(value);
    }
}

impl DesktopIntegration {
    fn start(engine: Engine, accounts: &[Account], application_id: &str) -> Self {
        let metadata = projection::metadata(accounts);
        let details_shared = Preferences::load().share_synchronization_details;
        // Subscribe before the first asynchronous step so no Engine publication is lost
        // between the initial projection and the D-Bus connection.
        let mut updates = engine.subscribe_synchronization_view();
        // Read and acknowledge the newest value. The same cursor is reconciled again
        // after the name is acquired, before the service is exposed through the store.
        let view = updates.current();
        let content = projection::project(&view, &metadata, details_shared);
        let store = SnapshotStore::new(content);
        let snapshot = store.handle();
        let shared = Rc::new(RefCell::new(Shared {
            store,
            metadata,
            details_shared,
            dbus: None,
            view,
            metadata_request: 0,
            metadata_applied: 0,
            metadata_in_flight: false,
            stopped: false,
        }));
        let metadata_task = Rc::new(RefCell::new(None));
        let task = glib::spawn_future_local(run(
            engine,
            shared.clone(),
            snapshot,
            updates,
            contract::bus_name(application_id),
            metadata_task.clone(),
        ));
        Self {
            shared,
            task: RefCell::new(Some(task)),
            metadata_task,
        }
    }

    fn update_accounts(&self, accounts: &[Account]) {
        self.shared.borrow_mut().set_metadata(accounts);
    }

    fn set_share_details(&self, value: bool) {
        let mut shared = self.shared.borrow_mut();
        if shared.details_shared == value {
            return;
        }
        shared.details_shared = value;
        shared.reproject();
    }
}

impl Shared {
    /// Stores a newer Engine view and publishes the functional state before any
    /// optional metadata is refreshed.
    fn apply_view(&mut self, view: Arc<EngineView>) -> bool {
        if self.stopped || view.revision < self.view.revision {
            return false;
        }
        self.view = view;
        self.retain_metadata();
        self.reproject();
        self.needs_metadata()
    }

    /// Rebuilds the in-memory snapshot regardless of bus availability. Signals are
    /// emitted only while the object is actually registered and owns its name.
    fn reproject(&mut self) {
        let content = projection::project(&self.view, &self.metadata, self.details_shared);
        let Some(snapshot) = self.store.replace(content) else {
            return;
        };
        if let Some(dbus) = &self.dbus {
            if dbus.emit(&snapshot).is_err() {
                glib::g_debug!(
                    "DriveSync",
                    "Desktop integration could not publish a snapshot"
                );
            }
        }
    }

    fn retain_metadata(&mut self) {
        let view = &self.view;
        self.metadata.retain(|id, _| view.accounts.contains_key(id));
    }

    fn needs_metadata(&self) -> bool {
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
    fn begin_metadata_request(&mut self) -> Option<u64> {
        if self.metadata_in_flight {
            return None;
        }
        let token = self.next_metadata_token()?;
        self.metadata_in_flight = true;
        Some(token)
    }

    /// Starts an explicit metadata probe. It may overlap the adapter's own refresh.
    fn begin_metadata_probe(&mut self) -> Option<u64> {
        self.next_metadata_token()
    }

    /// Completes the adapter's own refresh. Returns whether requested accounts still
    /// lack metadata, so a single follow-up request can cover a coalesced change.
    fn complete_metadata_request(
        &mut self,
        token: u64,
        metadata: Option<BTreeMap<AccountId, AccountMeta>>,
    ) -> bool {
        self.metadata_in_flight = false;
        self.complete_metadata(token, metadata);
        !self.stopped && self.needs_metadata()
    }

    fn complete_metadata(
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
    fn set_metadata(&mut self, accounts: &[Account]) {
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

impl Drop for DesktopIntegration {
    fn drop(&mut self) {
        if let Some(task) = self.task.get_mut().take() {
            task.abort();
        }
        if let Some(task) = self.metadata_task.borrow_mut().take() {
            task.abort();
        }
        let service = {
            let mut shared = self.shared.borrow_mut();
            shared.stopped = true;
            shared.dbus.take()
        };
        // Non-blocking local cleanup; a private connection is closed by its Drop.
        drop(service);
    }
}

async fn run(
    engine: Engine,
    shared: Rc<RefCell<Shared>>,
    snapshot: Rc<RefCell<Snapshot>>,
    mut updates: ViewSubscription<EngineView>,
    bus_name: String,
    metadata_task: MetadataTask,
) {
    let service = match DbusService::connect(snapshot, bus_name).await {
        Ok(service) => service,
        Err(_) => {
            glib::g_warning!(
                "DriveSync",
                "Desktop integration is unavailable on the session bus"
            );
            return;
        }
    };

    // Reconcile the newest value before advertising the service. The acquisition above
    // is the only asynchronous step, so no Engine publication can be lost here.
    let needs_metadata = {
        let mut shared = shared.borrow_mut();
        let needs_metadata = shared.apply_view(updates.current());
        shared.dbus = Some(service);
        needs_metadata
    };
    let initial = shared.borrow().store.current();
    if let Some(dbus) = &shared.borrow().dbus {
        if dbus.emit(&initial).is_err() {
            glib::g_debug!(
                "DriveSync",
                "Desktop integration could not publish its initial snapshot"
            );
        }
    }
    if needs_metadata {
        schedule_metadata_refresh(engine.clone(), shared.clone(), &metadata_task);
    }

    loop {
        let Some(view) = updates.changed().await else {
            break;
        };
        let needs_metadata = shared.borrow_mut().apply_view(view);
        if needs_metadata {
            schedule_metadata_refresh(engine.clone(), shared.clone(), &metadata_task);
        }
    }
}

/// Refreshes optional account metadata without blocking the Engine subscription.
fn schedule_metadata_refresh(engine: Engine, shared: Rc<RefCell<Shared>>, task: &MetadataTask) {
    if shared.borrow().stopped || !shared.borrow().needs_metadata() {
        return;
    }
    if task.borrow().is_some() {
        return;
    }
    let slot = task.clone();
    let handle = glib::spawn_future_local(async move {
        loop {
            let Some(token) = shared.borrow_mut().begin_metadata_request() else {
                break;
            };
            let result = engine
                .list_accounts(ListAccountsRequest { provider: None })
                .await;
            let more = shared.borrow_mut().complete_metadata_request(
                token,
                result
                    .ok()
                    .map(|result| projection::metadata(&result.accounts)),
            );
            if !more {
                break;
            }
        }
        *slot.borrow_mut() = None;
    });
    *task.borrow_mut() = Some(handle);
}
