use super::*;
use crate::{
    detectors::activity as d, models::OperationAction, orchestrator::operation_activity as o,
};

pub(super) fn operation(action: OperationAction) -> (ActionKind, Option<Direction>) {
    use ActionKind as A;
    use Direction::*;
    use OperationAction::*;
    match action {
        Upload | UpdateRemoteContent => (A::Upload, Some(ToRemote)),
        Download | UpdateLocalContent | Materialize => (A::Download, Some(ToLocal)),
        RenameRemote => (A::Rename, Some(ToRemote)),
        RenameLocal => (A::Rename, Some(ToLocal)),
        MoveRemote => (A::Move, Some(ToRemote)),
        MoveLocal => (A::Move, Some(ToLocal)),
        RestoreRemote => (A::UpdateInformation, Some(ToRemote)),
        TrashRemote => (A::Trash, Some(ToRemote)),
        RemoveLocal => (A::Trash, Some(ToLocal)),
        CreateLocalDirectory => (A::CreateFolder, Some(ToLocal)),
        CreateRemoteDirectory => (A::CreateFolder, Some(ToRemote)),
        CreateLocalShortcut | CreatePlaceholder | MigrateNativeReference => {
            (A::ProjectShortcut, Some(ToLocal))
        }
        RegisterIdentity | Adopt => (A::UpdateInformation, None),
        ConfirmBaseline => (A::Verify, None),
    }
}

pub(super) fn operation_step(phase: o::Phase) -> StepKind {
    use o::Phase::*;
    use StepKind as S;
    match phase {
        Receive | Prepare => S::Prepare,
        Acquire | AcquireSession => S::CheckAccess,
        Validate | ValidateVersion | VerifyLocalScope => S::CheckPreconditions,
        RecordIntent | PersistEffect | Checkpoint | CheckpointTransfer | RecordConflict => {
            S::Persist
        }
        Dispatch => S::Dispatch,
        WriteLocal | CopyLocal | CreateDirectory | ReplaceLocal | MoveLocal | ArchiveConflict
        | Trash => S::Apply,
        VerifyEffect | Confirm => S::Confirm,
        ReadRecovery | Reconcile => S::CheckPriorEffect,
        Resume => S::Recover,
        ReadLocal => S::ReadLocal,
        CheckIdentity => S::CheckIdentity,
        PrepareLocal | CheckDestination => S::CheckDestination,
        PublishLocal => S::Publish,
        Checksum => S::Hash,
        VerifyContent | VerifyArchive => S::VerifyIntegrity,
        ReadMetadata => S::ReadInformation,
        ResolveAncestors => S::ResolveParents,
        PrepareUpload | DownloadHeaders => S::PrepareTransfer,
        Upload | Download => S::Transfer,
    }
}

pub(super) fn op_state(state: o::State) -> ActivityState {
    use o::Wait::*;
    match state {
        o::State::Running => ActivityState::Running,
        o::State::Waiting(wait) => ActivityState::Waiting(match wait {
            OperatorGate => WaitReason::Ownership,
            Inventory => WaitReason::Resource,
            LocalIo => WaitReason::LocalIo,
            Authorization => WaitReason::Authorization,
            Provider => WaitReason::Provider,
            Response => WaitReason::Response,
            Retry => WaitReason::Retry,
        }),
        o::State::Finished(result) => ActivityState::Finished(match result {
            o::Outcome::Complete => Outcome::Completed,
            o::Outcome::Failed => Outcome::Failed,
            o::Outcome::Skipped => Outcome::Skipped,
            o::Outcome::Cancelled => Outcome::Interrupted,
            o::Outcome::Unconfirmed => Outcome::Unconfirmed,
            o::Outcome::Inconclusive(_) => Outcome::Inconclusive,
        }),
    }
}

pub(super) fn op_progress(phase: o::Phase, progress: Option<o::Progress>) -> Progress {
    let quantity = |unit, processed, total| Quantity {
        unit,
        processed,
        total,
    };
    let counters = match progress {
        None => vec![],
        Some(o::Progress::Count {
            unit,
            completed,
            total,
        }) => vec![quantity(
            match unit {
                o::Unit::Requests => Unit::Requests,
                o::Unit::Pages => Unit::Pages,
                o::Unit::Items => Unit::Items,
                o::Unit::Ancestors => Unit::Ancestors,
                o::Unit::RecoveryRecords => Unit::RecoveryRecords,
            },
            completed,
            total,
        )],
        Some(o::Progress::Page {
            requests,
            pages,
            items,
        }) => vec![
            quantity(Unit::Requests, requests, None),
            quantity(Unit::Pages, pages, None),
            quantity(Unit::Items, items, None),
        ],
        Some(o::Progress::Bytes(b)) => [
            (Unit::BytesRead, b.read),
            (Unit::BytesReceived, b.received),
            (Unit::BytesWritten, b.written),
            (Unit::BytesSubmitted, b.submitted),
            (Unit::BytesSubmittedThisAttempt, b.submitted_this_attempt),
            (Unit::BytesConfirmed, b.confirmed),
            (Unit::BytesHashed, b.hashed),
        ]
        .into_iter()
        .filter_map(|(u, n)| Some(quantity(u, n?, b.total)))
        .collect(),
    };
    let mut progress = Progress::measured(counters);
    let preferred = match phase {
        o::Phase::Upload => Unit::BytesSubmitted,
        o::Phase::Download => Unit::BytesReceived,
        o::Phase::Checksum | o::Phase::VerifyContent => Unit::BytesHashed,
        _ => return progress,
    };
    if let Some(q) = progress.quantities.iter().find(|q| q.unit == preferred) {
        progress.primary = Some(*q);
    }
    progress
}

pub(super) fn detector_step(phase: d::Phase, remote: bool) -> StepKind {
    use d::Phase::*;
    use StepKind as S;
    match phase {
        Initialize | Prepare => S::Prepare,
        Observe | Traverse | Collect | ReadDirectory => {
            if remote {
                S::ReadRemote
            } else {
                S::ReadLocal
            }
        }
        Recover => S::Recover,
        Checksum => S::Hash,
        CompareSnapshots => S::Compare,
        BuildObservations | Contextualize | ReuseContext => S::Analyze,
        ValidateAccess => S::CheckAccess,
        Checkpoint | ReadMetadata | ReadInventory => S::ReadInformation,
        ReadChanges => S::ReadChanges,
        ValidateItems | VerifyKnown => S::CheckPreconditions,
        VerifyContent => S::VerifyIntegrity,
        ResolveAncestry => S::ResolveParents,
        ResolveIdentities => S::CheckIdentity,
        Audit => S::Confirm,
        Deliver => S::Deliver,
        Idle => S::AwaitResource,
    }
}

pub(super) fn detector_state(state: d::State) -> ActivityState {
    use d::Wait::*;
    match state {
        d::State::Running => ActivityState::Running,
        d::State::Waiting(reason) => ActivityState::Waiting(match reason {
            Worker | Context | Inventory | ObserverState => WaitReason::Resource,
            Ownership => WaitReason::Ownership,
            Authorization => WaitReason::Authorization,
            Provider => WaitReason::Provider,
            Continuation => WaitReason::Continuation,
            Queue => WaitReason::Queue,
            Refresh => WaitReason::NextObservation,
            Retry => WaitReason::Retry,
        }),
        d::State::Complete => ActivityState::Finished(Outcome::Completed),
        d::State::Failed => ActivityState::Finished(Outcome::Failed),
        d::State::Cancelled => ActivityState::Finished(Outcome::Interrupted),
    }
}

pub(super) fn detector_progress(details: &d::Details) -> Progress {
    use d::Unit as D;
    Progress::measured(
        details
            .progress
            .iter()
            .flatten()
            .map(|q| Quantity {
                unit: match q.unit {
                    D::Files => Unit::Files,
                    D::Observations => Unit::Observations,
                    D::EntriesVisited => Unit::EntriesVisited,
                    D::EntriesCompleted => Unit::EntriesCompleted,
                    D::Directories => Unit::Directories,
                    D::SnapshotItems => Unit::SnapshotItems,
                    D::ChecksumsReused => Unit::ChecksumsReused,
                    D::ItemsCompared => Unit::ItemsCompared,
                    D::PagesReceived => Unit::PagesReceived,
                    D::PagesRequested => Unit::PagesRequested,
                    D::ItemsCollected => Unit::ItemsCollected,
                    D::DirectoriesPending => Unit::DirectoriesPending,
                    D::Changes => Unit::Changes,
                    D::ItemsChecked => Unit::ItemsChecked,
                    D::Ancestors => Unit::Ancestors,
                    D::Records => Unit::Records,
                    D::Queries => Unit::Queries,
                    D::Bytes => Unit::Bytes,
                },
                processed: q.completed,
                total: q.total,
            })
            .collect(),
    )
}
