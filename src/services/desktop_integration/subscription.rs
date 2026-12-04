//! The single Engine cursor and semantic snapshot publication.
use super::contract::Snapshot;
use super::{
    lifecycle::initialize, metadata::schedule_metadata_refresh, projection, MetadataTask, Shared,
};
use adw::gtk::glib;
use drivesync_engine::{
    sync_view::{EngineView, ViewSubscription},
    Engine,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};
impl Shared {
    /// Stores a newer Engine view and publishes the functional state before any
    /// optional metadata is refreshed.
    pub(super) fn apply_view(&mut self, view: Arc<EngineView>) -> bool {
        if self.stopped || view.revision < self.view.revision {
            return false;
        }
        if self.view.accounts.keys().ne(view.accounts.keys()) {
            self.metadata_examined = None;
        }
        self.view = view;
        self.retain_metadata();
        self.reproject();
        self.needs_metadata()
    }

    /// Rebuilds the in-memory snapshot regardless of bus availability. Signals are
    /// emitted only while the object is actually registered and owns its name.
    pub(super) fn reproject(&mut self) {
        self.publish_roots();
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

pub(super) async fn run(
    engine: Engine,
    shared: Rc<RefCell<Shared>>,
    snapshot: Rc<RefCell<Snapshot>>,
    mut updates: ViewSubscription<EngineView>,
    bus_name: String,
    metadata_task: MetadataTask,
) {
    let needs_metadata = match initialize(&shared, snapshot, bus_name, || updates.current()).await {
        Ok(needs_metadata) => needs_metadata,
        Err(_) => {
            glib::g_warning!(
                "DriveSync",
                "Desktop integration is unavailable on the session bus"
            );
            return;
        }
    };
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
