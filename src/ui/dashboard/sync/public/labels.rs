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
        Summary::Unavailable => "Please wait",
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
