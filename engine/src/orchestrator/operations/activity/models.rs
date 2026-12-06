//! Provider-neutral records exposed by the Operations facade.

pub(in crate::orchestrator) use crate::activity::{ActivityId, Scope};
use crate::{
    inventory::models::{RecoveryIssue, WriteStatus},
    models::{Id, ItemId, OperationAction},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Execute(OperationAction),
    Recover,
    RecoverItem(OperationAction),
    RecordConflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    LocalToRemote,
    RemoteToLocal,
}

/// A display label is an opaque activity ID, never a path, name or remote identifier.
#[derive(Debug)]
pub(crate) struct Execution {
    pub(crate) scope: Arc<Scope>,
    pub(crate) id: Option<Id>,
    pub(crate) item: Option<ItemId>,
    pub(crate) display_item: Option<ActivityId>,
    pub(crate) kind: Kind,
    pub(crate) direction: Option<Direction>,
}

impl Kind {
    pub(super) fn direction(self) -> Option<Direction> {
        use OperationAction::*;
        match self {
            Self::Execute(
                Upload
                | UpdateRemoteContent
                | CreateRemoteDirectory
                | RenameRemote
                | MoveRemote
                | TrashRemote,
            )
            | Self::RecoverItem(
                Upload
                | UpdateRemoteContent
                | CreateRemoteDirectory
                | RenameRemote
                | MoveRemote
                | TrashRemote,
            ) => Some(Direction::LocalToRemote),
            Self::Execute(
                Download
                | UpdateLocalContent
                | CreateLocalDirectory
                | CreateLocalShortcut
                | CreatePlaceholder
                | MigrateNativeReference
                | Materialize
                | RenameLocal
                | MoveLocal
                | RemoveLocal,
            )
            | Self::RecoverItem(
                Download
                | UpdateLocalContent
                | CreateLocalDirectory
                | CreateLocalShortcut
                | CreatePlaceholder
                | MigrateNativeReference
                | Materialize
                | RenameLocal
                | MoveLocal
                | RemoveLocal,
            ) => Some(Direction::RemoteToLocal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Receive,
    Acquire,
    Validate,
    Prepare,
    RecordIntent,
    Dispatch,
    VerifyEffect,
    PersistEffect,
    Confirm,
    ReadRecovery,
    Reconcile,
    Resume,
    Checkpoint,
    CheckpointTransfer,
    ReadLocal,
    WriteLocal,
    CheckIdentity,
    PrepareLocal,
    CopyLocal,
    CreateDirectory,
    PublishLocal,
    ReplaceLocal,
    MoveLocal,
    Checksum,
    VerifyContent,
    VerifyLocalScope,
    AcquireSession,
    ReadMetadata,
    ValidateVersion,
    CheckDestination,
    ResolveAncestors,
    PrepareUpload,
    Upload,
    DownloadHeaders,
    Download,
    ArchiveConflict,
    RecordConflict,
    VerifyArchive,
    Trash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    OperatorGate,
    Inventory,
    LocalIo,
    Authorization,
    Provider,
    Response,
    Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    NotApplied,
    Applied,
    Verified,
    Uncertain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Complete,
    Failed,
    Skipped,
    Cancelled,
    Unconfirmed,
    Inconclusive(RecoveryIssue),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    Waiting(Wait),
    Finished(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Algorithm {
    Sha256,
    Md5AndSha256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    Requests,
    Pages,
    Items,
    Ancestors,
    RecoveryRecords,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Bytes {
    pub(crate) total: Option<u64>,
    pub(crate) read: Option<u64>,
    pub(crate) received: Option<u64>,
    pub(crate) written: Option<u64>,
    pub(crate) submitted: Option<u64>,
    pub(crate) submitted_this_attempt: Option<u64>,
    pub(crate) confirmed: Option<u64>,
    pub(crate) hashed: Option<u64>,
    pub(crate) algorithm: Option<Algorithm>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Progress {
    Bytes(Bytes),
    Count {
        unit: Unit,
        completed: u64,
        total: Option<u64>,
    },
    Page {
        requests: u64,
        pages: u64,
        items: u64,
    },
}

impl Progress {
    pub(super) fn rate(self, started: Instant, updated: Instant) -> Option<u64> {
        let Self::Bytes(bytes) = self else {
            return None;
        };
        let bytes = bytes.received.or(bytes.submitted_this_attempt)?;
        let elapsed = updated.saturating_duration_since(started).as_secs_f64();
        (elapsed > 0.0).then(|| (bytes as f64 / elapsed) as u64)
    }
}

/// Latest state or terminal record. A child completing never completes its execution.
#[derive(Debug, Clone)]
pub(crate) struct Activity {
    pub(crate) id: ActivityId,
    pub(crate) parent: Option<ActivityId>,
    pub(crate) upstream_parent: Option<crate::activity::ActivityReference>,
    pub(crate) correlation: Option<crate::activity::CorrelationReference>,
    pub(crate) execution: Arc<Execution>,
    pub(crate) phase: Phase,
    pub(crate) state: State,
    pub(crate) progress: Option<Progress>,
    pub(crate) effect: Effect,
    pub(crate) effect_persisted: bool,
    pub(crate) receipt: Option<WriteStatus>,
    pub(crate) sequence: u64,
    pub(crate) started: Instant,
    pub(crate) phase_started: Instant,
    pub(crate) transition: u64,
    pub(crate) updated: Instant,
    pub(crate) last_wait: Option<(Wait, Duration)>,
    pub(super) trace: bool,
}

impl Activity {
    pub(crate) fn bytes_per_second(&self) -> Option<u64> {
        self.progress?.rate(self.phase_started, self.updated)
    }
}
