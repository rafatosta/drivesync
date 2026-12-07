//! Classification for duplicate-name diagnostics; resolution is owned by the Engine.
use drivesync_engine::{SynchronizationIssueKind, SynchronizationProjectionIssue};

pub(in crate::ui::dashboard) fn is_duplicate(kind: SynchronizationIssueKind) -> bool {
    kind == SynchronizationIssueKind::Unsupported(Some(
        SynchronizationProjectionIssue::NameCollision,
    ))
}
