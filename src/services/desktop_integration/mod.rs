//! Read-only desktop integration over the Engine's public synchronization views.
//!
//! The service is an adapter: it subscribes once to the global Engine view, projects
//! the latest immutable sample into the versioned D-Bus contract and publishes only
//! semantic changes. It never starts workers, requests audits or queries providers.
mod contract;
mod dbus;
mod files;
mod lifecycle;
pub(crate) use files::configured as configured_root;
mod metadata;
mod projection;
mod publisher;
mod subscription;
pub(crate) use metadata::refresh_accounts;
#[cfg(test)]
mod tests;

use adw::gtk::glib;
use contract::AccountMeta;
use dbus::DbusService;
use drivesync_engine::{sync_view::EngineView, Account, AccountId, Engine};
use publisher::SnapshotStore;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
};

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
    roots: files::Roots,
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
    /// Roster examined by the automatic refresh; reset only by a roster change.
    metadata_examined: Option<BTreeSet<AccountId>>,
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

/// Applies the persisted privacy choice immediately to the published snapshot.
pub(crate) fn set_share_details(slot: &Slot, value: bool) {
    if let Some(service) = slot.borrow().as_ref() {
        service.set_share_details(value);
    }
}

impl DesktopIntegration {
    fn set_share_details(&self, value: bool) {
        let mut shared = self.shared.borrow_mut();
        if shared.details_shared == value {
            return;
        }
        shared.details_shared = value;
        shared.reproject();
    }
}
