//! Startup, D-Bus registration and cancellation of owned resources.
use super::contract::Snapshot;
use super::{
    contract, projection, subscription::run, DbusService, DesktopIntegration, Shared, SnapshotStore,
};
use crate::services::preferences::Preferences;
use adw::gtk::glib;
use drivesync_engine::{sync_view::EngineView, Account, Engine};
use std::{cell::RefCell, rc::Rc, sync::Arc};
impl DesktopIntegration {
    pub(super) fn start(engine: Engine, accounts: &[Account], application_id: &str) -> Self {
        super::files::attach_engine(engine.clone());
        let metadata = projection::metadata(accounts);
        let details_shared = Preferences::load().share_synchronization_details;
        // Subscribe before the first asynchronous step so no Engine publication is lost
        // between the initial projection and the D-Bus connection.
        let mut updates = engine.subscribe_synchronization_view();
        // Read and acknowledge the newest value. The same cursor is reconciled again
        // before object export and again after the name is acquired.
        let view = updates.current();
        let content = projection::project(&view, &metadata, details_shared);
        let store = SnapshotStore::new(content);
        let snapshot = store.handle();
        let shared = Rc::new(RefCell::new(Shared {
            store,
            roots: super::files::empty(),
            metadata,
            details_shared,
            dbus: None,
            view,
            metadata_request: 0,
            metadata_applied: 0,
            metadata_in_flight: false,
            metadata_examined: None,
            stopped: false,
        }));
        super::files::attach(&shared);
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
}

impl Drop for DesktopIntegration {
    fn drop(&mut self) {
        super::files::detach_engine();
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

/// Reconciles both sides of the asynchronous name acquisition using the same cursor.
pub(super) async fn initialize(
    shared: &Rc<RefCell<Shared>>,
    snapshot: Rc<RefCell<Snapshot>>,
    bus_name: String,
    mut current: impl FnMut() -> Arc<EngineView>,
) -> Result<bool, glib::Error> {
    let roots = shared.borrow().roots.clone();
    let service = DbusService::connect_with_roots(snapshot, roots, bus_name, || {
        shared.borrow_mut().apply_view(current());
    })
    .await?;
    // Reconcile again after asynchronous name acquisition. A consumer may observe
    // the pre-acquisition sample until this continuation runs.
    let needs_metadata = {
        let mut shared = shared.borrow_mut();
        let needs_metadata = shared.apply_view(current());
        shared.dbus = Some(service);
        if let Some(dbus) = &shared.dbus {
            use adw::prelude::*;
            dbus.emit_roots(&shared.roots.borrow().paths.to_variant());
            dbus.emit_root_states(&shared.roots.borrow().states.to_variant());
        }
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
    Ok(needs_metadata)
}
