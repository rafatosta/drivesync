//! Snapshot retention and semantic publication control.
//!
//! The store keeps only the current snapshot. A new revision is assigned solely
//! when externally visible content changes, so internal Engine updates that do
//! not affect the contract never produce redundant signals.
use super::contract::{Content, Snapshot};
use adw::gtk::glib;
use std::{cell::RefCell, rc::Rc};

pub(crate) struct SnapshotStore {
    snapshot: Rc<RefCell<Snapshot>>,
    content: Content,
    revision: u64,
}

impl SnapshotStore {
    pub(crate) fn new(content: Content) -> Self {
        let revision = 1;
        let snapshot = Snapshot {
            revision,
            updated_at_ms: now_ms(),
            content: content.clone(),
        };
        Self {
            snapshot: Rc::new(RefCell::new(snapshot)),
            content,
            revision,
        }
    }

    /// Shared handle used by D-Bus property reads.
    pub(crate) fn handle(&self) -> Rc<RefCell<Snapshot>> {
        self.snapshot.clone()
    }

    pub(crate) fn current(&self) -> Snapshot {
        self.snapshot.borrow().clone()
    }

    /// Replaces the snapshot only when the contract content changed.
    pub(crate) fn replace(&mut self, content: Content) -> Option<Snapshot> {
        if content == self.content {
            return None;
        }
        self.revision = self.revision.saturating_add(1);
        self.content = content.clone();
        let snapshot = Snapshot {
            revision: self.revision,
            updated_at_ms: now_ms(),
            content,
        };
        *self.snapshot.borrow_mut() = snapshot.clone();
        Some(snapshot)
    }
}

/// UTC publication time in milliseconds since the Unix epoch.
pub(crate) fn now_ms() -> u64 {
    u64::try_from(glib::real_time())
        .unwrap_or(0)
        .checked_div(1_000)
        .unwrap_or(0)
}
