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

/// Process-local owner of the D-Bus subscription and its current snapshot.
pub(crate) struct DesktopIntegration {
    shared: Rc<RefCell<Shared>>,
    task: RefCell<Option<glib::JoinHandle<()>>>,
}

struct Shared {
    store: SnapshotStore,
    metadata: BTreeMap<AccountId, AccountMeta>,
    details_shared: bool,
    dbus: Option<DbusService>,
    view: Arc<EngineView>,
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
    let Ok(result) = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
    else {
        return;
    };
    if let Some(service) = slot.borrow().as_ref() {
        service.update_accounts(&result.accounts);
    }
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
        let updates = engine.subscribe_synchronization_view();
        let view = engine.synchronization_view();
        let content = projection::project(&view, &metadata, details_shared);
        let store = SnapshotStore::new(content);
        let snapshot = store.handle();
        let shared = Rc::new(RefCell::new(Shared {
            store,
            metadata,
            details_shared,
            dbus: None,
            view,
        }));
        let task = glib::spawn_future_local(run(
            engine,
            shared.clone(),
            snapshot,
            updates,
            contract::bus_name(application_id),
        ));
        Self {
            shared,
            task: RefCell::new(Some(task)),
        }
    }

    fn update_accounts(&self, accounts: &[Account]) {
        let mut shared = self.shared.borrow_mut();
        shared.metadata = projection::metadata(accounts);
        shared.reproject();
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
    fn reproject(&mut self) {
        // After losing the well-known name no client can reach this object; avoid
        // rebuilding snapshots until the process exits.
        if self.dbus.as_ref().is_some_and(|dbus| !dbus.is_owned()) {
            return;
        }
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
}

impl Drop for DesktopIntegration {
    fn drop(&mut self) {
        if let Some(task) = self.task.get_mut().take() {
            task.abort();
        }
        // The subscription and DbusService are released with the last Shared handle.
    }
}

async fn run(
    engine: Engine,
    shared: Rc<RefCell<Shared>>,
    snapshot: Rc<RefCell<Snapshot>>,
    mut updates: ViewSubscription<EngineView>,
    bus_name: String,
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
    let initial = shared.borrow().store.current();
    if service.emit(&initial).is_err() {
        glib::g_debug!(
            "DriveSync",
            "Desktop integration could not publish its initial snapshot"
        );
    }
    shared.borrow_mut().dbus = Some(service);

    // The value may have advanced while the bus connection was being established.
    apply(&engine, &shared, updates.current()).await;
    loop {
        let Some(view) = updates.changed().await else {
            break;
        };
        apply(&engine, &shared, view).await;
    }
}

/// Stores the newest view and republishes it, refreshing metadata on roster changes.
async fn apply(engine: &Engine, shared: &Rc<RefCell<Shared>>, view: Arc<EngineView>) {
    let roster_changed = {
        let mut shared = shared.borrow_mut();
        shared.view = view;
        shared
            .metadata
            .keys()
            .any(|id| !shared.view.accounts.contains_key(id))
            || shared
                .view
                .accounts
                .keys()
                .any(|id| !shared.metadata.contains_key(id))
    };
    if roster_changed {
        // Wait for local metadata so an added account is published once, complete.
        if let Ok(result) = engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
        {
            shared.borrow_mut().metadata = projection::metadata(&result.accounts);
        } else {
            let mut shared = shared.borrow_mut();
            let known = shared.view.accounts.keys().cloned().collect::<Vec<_>>();
            shared.metadata.retain(|id, _| known.contains(id));
        }
    }
    shared.borrow_mut().reproject();
}
