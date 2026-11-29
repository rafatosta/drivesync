use drivesync_engine::sync_view::*;
use gettextrs::gettext;
pub(super) fn summary(value: Summary) -> String {
    gettext(match value {
        Summary::NotStarted => "Synchronization not started",
        Summary::Starting => "Preparing synchronization",
        Summary::Synchronizing => "Synchronizing",
        Summary::Checking => "Checking for changes",
        Summary::Waiting => "Waiting",
        Summary::NeedsAttention => "Attention required",
        Summary::Synchronized => "Synchronized",
        Summary::Unverified => "Synchronization unverified",
        Summary::Stopping => "Stopping synchronization",
        Summary::Stopped => "Synchronization stopped",
        Summary::Unavailable => "Synchronization unavailable",
    })
}
pub(super) fn action(value: ActionKind) -> String {
    gettext(match value {
        ActionKind::Prepare => "Preparing synchronization",
        ActionKind::CheckLocal => "Checking local changes",
        ActionKind::CheckRemote => "Checking Drive changes",
        ActionKind::Analyze => "Analyzing changes",
        ActionKind::Download => "Downloading file",
        ActionKind::Upload => "Uploading file",
        ActionKind::CreateFolder => "Creating folder",
        ActionKind::Move => "Moving item",
        ActionKind::Rename => "Renaming item",
        ActionKind::Trash => "Moving item to trash",
        ActionKind::ProjectShortcut => "Creating shortcut",
        ActionKind::UpdateInformation => "Updating information",
        ActionKind::Verify => "Verifying changes",
        ActionKind::Recover => "Recovering synchronization",
        ActionKind::RecordConflict => "Recording conflict",
        ActionKind::ReadInformation => "Reading information",
        _ => "Synchronization activity",
    })
}
pub(super) fn stage(value: StepKind) -> String {
    gettext(match value {
        StepKind::Prepare => "Preparing",
        StepKind::ReadInformation => "Reading information",
        StepKind::ReadLocal => "Reading local files and folders",
        StepKind::ReadRemote => "Reading Drive files and folders",
        StepKind::ReadChanges => "Reading changes",
        StepKind::CheckAccess => "Checking access",
        StepKind::CheckIdentity => "Checking item identity",
        StepKind::CheckDestination => "Checking destination",
        StepKind::CheckPreconditions => "Checking requirements",
        StepKind::Analyze => "Analyzing changes",
        StepKind::PrepareTransfer => "Preparing transfer",
        StepKind::Transfer => "Transferring content",
        StepKind::Hash => "Calculating checksum",
        StepKind::VerifyIntegrity => "Verifying integrity",
        StepKind::Dispatch => "Starting operation",
        StepKind::UpdateStatus => "Updating status",
        StepKind::RequestObservation => "Requesting observation",
        StepKind::Apply => "Applying changes",
        StepKind::Publish => "Publishing changes",
        StepKind::Persist => "Recording changes",
        StepKind::Confirm => "Confirming changes",
        StepKind::CheckPriorEffect => "Checking previous operation",
        StepKind::Recover => "Recovering operation",
        StepKind::ResolveParents => "Locating parent folders",
        StepKind::AwaitConfirmation => "Waiting for confirmation",
        StepKind::AwaitResource => "Waiting for resource",
        StepKind::Compare => "Comparing items",
        StepKind::Deliver => "Delivering observations",
        StepKind::RollBack => "Reverting changes",
        _ => "Processing",
    })
}
pub(super) fn outcome(value: Outcome) -> String {
    gettext(match value {
        Outcome::Completed => "Completed",
        Outcome::Confirmed => "Confirmed",
        Outcome::Failed => "Failed",
        Outcome::Skipped => "Skipped",
        Outcome::Interrupted => "Interrupted",
        Outcome::Unconfirmed => "Awaiting confirmation",
        Outcome::Inconclusive => "Inconclusive",
    })
}
pub(super) fn convergence(value: Convergence) -> String {
    gettext(match value {
        Convergence::Unverified => "No confirmation available",
        Convergence::Stale => "Previous confirmation is out of date",
        Convergence::Pending => "Pending work",
        Convergence::Checking => "Verifying synchronization",
        Convergence::Confirmed => "No known pending changes",
        Convergence::CannotConfirm => "Unable to confirm synchronization",
    })
}
pub(super) fn unit(value: Unit) -> String {
    gettext(match value {
        Unit::Requests => "Requests",
        Unit::Pages => "Pages",
        Unit::Items => "Items",
        Unit::Ancestors => "Parent folders",
        Unit::RecoveryRecords => "Recovery records",
        Unit::Records => "Records",
        Unit::Files => "Files",
        Unit::Observations => "Observations",
        Unit::EntriesVisited => "Entries visited",
        Unit::EntriesCompleted => "Entries completed",
        Unit::Directories => "Folders",
        Unit::SnapshotItems => "Snapshot items",
        Unit::ChecksumsReused => "Checksums reused",
        Unit::ItemsCompared => "Items compared",
        Unit::PagesReceived => "Pages received",
        Unit::PagesRequested => "Pages requested",
        Unit::ItemsCollected => "Items collected",
        Unit::DirectoriesPending => "Pending folders",
        Unit::Changes => "Changes",
        Unit::ItemsChecked => "Items checked",
        Unit::Queries => "Queries",
        Unit::Analyses => "Analyses",
        Unit::PlanOperations => "Plan operations",
        Unit::BytesRead => "Read",
        Unit::BytesReceived => "Received",
        Unit::BytesWritten => "Written",
        Unit::BytesSubmitted => "Submitted",
        Unit::BytesSubmittedThisAttempt => "Submitted this attempt",
        Unit::BytesConfirmed => "Confirmed bytes",
        Unit::BytesHashed => "Hashed",
        _ => "Bytes",
    })
}
pub(super) fn wait(value: WaitReason) -> String {
    gettext(match value {
        WaitReason::Confirmation(reason) => {
            return crate::services::synchronization::wait_description(reason)
        }
        WaitReason::Resource => "Waiting for resource",
        WaitReason::Ownership => "Waiting for access to the folder",
        WaitReason::LocalIo => "Waiting for local storage",
        WaitReason::Authorization => "Waiting for authorization",
        WaitReason::Provider => "Waiting for Drive",
        WaitReason::Response => "Waiting for response",
        WaitReason::Retry => "Waiting to retry",
        WaitReason::Continuation => "Waiting for next page",
        WaitReason::Queue => "Waiting in queue",
        WaitReason::NextObservation => "Waiting for next observation",
        WaitReason::Verification => "Waiting for verification",
    })
}

pub(super) fn result(kind: ActionKind) -> String {
    gettext(match kind {
        ActionKind::Download => "File download",
        ActionKind::Upload => "File upload",
        ActionKind::Move => "Item move",
        ActionKind::Rename => "Item rename",
        ActionKind::Trash => "Move to trash",
        ActionKind::CreateFolder => "Folder creation",
        ActionKind::ProjectShortcut => "Shortcut creation",
        ActionKind::RecordConflict => "Conflict registration",
        ActionKind::Recover => "Synchronization recovery",
        _ => return action(kind),
    })
}
