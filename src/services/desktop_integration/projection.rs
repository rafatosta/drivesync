//! Conversion from public Engine views to the external contract.
//!
//! This module applies field selection, privacy rules and the shared functional health
//! classification. Engine convergence and action focus remain unchanged.
use super::contract::{
    AccountMeta, AccountSnapshot, ActionSnapshot, AttentionSnapshot, Content, ProgressSnapshot,
    StepSnapshot,
};
use crate::services::sync_health::{self, SyncHealth};
use drivesync_engine::{
    sync_view::{
        AccountView, Action, ActivityState, Attention, Convergence, Coverage, Direction,
        EngineView, Outcome, Progress, Step, Summary, Unit,
    },
    Account, AccountId, SynchronizationItem,
};
use std::collections::BTreeMap;

/// Extracts the metadata needed by the external projection from local account records.
pub(crate) fn metadata(accounts: &[Account]) -> BTreeMap<AccountId, AccountMeta> {
    accounts
        .iter()
        .map(|account| {
            (
                account.id.clone(),
                AccountMeta {
                    provider: account.provider.0.clone(),
                    display_name: account.display_name.clone(),
                },
            )
        })
        .collect()
}

/// Projects one immutable Engine-wide view into the public contract.
pub(crate) fn project(
    view: &EngineView,
    metadata: &BTreeMap<AccountId, AccountMeta>,
    details_shared: bool,
) -> Content {
    Content {
        state: summary_key(view.state.summary).to_owned(),
        health: health_key(sync_health::global(view)).to_owned(),
        progress: coverage_key(view.progress).to_owned(),
        accounts: view
            .accounts
            .iter()
            .map(|(id, account)| project_account(id, account, metadata.get(id), details_shared))
            .collect(),
        active_accounts: count(view.active_accounts),
        working_accounts: count(view.working_accounts),
        waiting_accounts: count(view.waiting_accounts),
        attention_accounts: count(view.attention_accounts),
        conflict_count: count(view.state.attention.conflicts),
        details_shared,
        featured: view
            .featured
            .as_ref()
            .map(|action| project_action(action, details_shared)),
    }
}

fn project_account(
    id: &AccountId,
    view: &AccountView,
    meta: Option<&AccountMeta>,
    details_shared: bool,
) -> AccountSnapshot {
    let configured = view.root.is_some();
    AccountSnapshot {
        id: id.0.clone(),
        label: meta.and_then(|meta| account_label(meta, details_shared)),
        provider: meta.map(|meta| meta.provider.clone()),
        configured,
        state: account_state(view, configured).to_owned(),
        health: health_key(sync_health::account(view)).to_owned(),
        convergence: convergence_key(view.state.convergence).to_owned(),
        featured: view
            .featured()
            .map(|action| project_action(action, details_shared)),
        actions: view
            .actions()
            .iter()
            .map(|action| project_action(action, details_shared))
            .collect(),
        attention: attention(&view.state.attention),
    }
}

fn project_action(action: &Action, details_shared: bool) -> ActionSnapshot {
    ActionSnapshot {
        id: action_id(action.id.parts()),
        kind: action.kind.key().to_owned(),
        direction: action.direction.map(direction_key).map(str::to_owned),
        file_name: details_shared
            .then(|| action.item.as_ref().and_then(item_name))
            .flatten(),
        state: activity_key(action.state).to_owned(),
        current_step: action.current_step().map(project_step),
        progress: project_progress(&action.progress, None),
    }
}

fn project_step(step: &Step) -> StepSnapshot {
    StepSnapshot {
        id: step_id(step.id.activity.parts(), step.id.transition),
        kind: step.kind.key().to_owned(),
        state: activity_key(step.state).to_owned(),
        progress: project_progress(&step.progress, step.bytes_per_second),
    }
}

pub(crate) fn project_progress(
    progress: &Progress,
    bytes_per_second: Option<u64>,
) -> ProgressSnapshot {
    let primary = progress.primary;
    ProgressSnapshot {
        kind: coverage_key(progress.coverage).to_owned(),
        unit: primary.map(|quantity| unit_key(quantity.unit).to_owned()),
        completed: primary.map(|quantity| quantity.processed),
        total: primary.and_then(|quantity| quantity.total),
        bytes_per_second,
    }
}

fn attention(value: &Attention) -> AttentionSnapshot {
    AttentionSnapshot {
        conflicts: count(value.conflicts),
        failures: count(value.failures),
        pending: count(value.pending),
        intervention: value.intervention,
        unconfirmed_effects: value.unconfirmed_effects,
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Opaque action identity. Only the Engine's numeric activity identity is encoded.
pub(crate) fn action_id(parts: [u64; 5]) -> String {
    format!(
        "{:x}.{:x}.{:x}.{:x}.{:x}",
        parts[0], parts[1], parts[2], parts[3], parts[4]
    )
}

/// Step identity preserves the action occurrence and adds its phase transition.
pub(crate) fn step_id(parts: [u64; 5], transition: u64) -> String {
    format!("{}:{transition:x}", action_id(parts))
}

pub(crate) fn item_name(item: &SynchronizationItem) -> Option<String> {
    item.display_name
        .as_deref()
        .and_then(simple_name)
        .or_else(|| {
            let path = item.local_path.as_ref()?;
            simple_name(&path.file_name()?.to_string_lossy())
        })
}

/// Reduces an observed name to a single plain component without a path.
pub(crate) fn simple_name(value: &str) -> Option<String> {
    let name = value.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn account_label(meta: &AccountMeta, details_shared: bool) -> Option<String> {
    details_shared
        .then_some(meta.display_name.as_deref())
        .flatten()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
}

fn direction_key(direction: Direction) -> &'static str {
    match direction {
        Direction::ToLocal => "to-local",
        Direction::ToRemote => "to-remote",
    }
}

fn account_state(view: &AccountView, configured: bool) -> &'static str {
    if !configured && view.state.summary == Summary::NotStarted {
        "unconfigured"
    } else {
        summary_key(view.state.summary)
    }
}

/// Stable external names for the Engine's compact global and account classification.
pub(crate) fn summary_key(summary: Summary) -> &'static str {
    match summary {
        Summary::NotStarted => "unconfigured",
        Summary::Starting => "initializing",
        Summary::Synchronizing => "syncing",
        Summary::Checking => "checking",
        Summary::Waiting => "waiting",
        Summary::NeedsAttention => "attention",
        Summary::Synchronized => "synced",
        Summary::Unverified => "unverified",
        Summary::Stopping | Summary::Stopped => "stopped",
        Summary::Unavailable => "unavailable",
    }
}

/// Convergence is copied from the Engine; consumers must not recalculate it.
pub(crate) fn convergence_key(convergence: Convergence) -> &'static str {
    match convergence {
        Convergence::Unverified => "unverified",
        Convergence::Checking => "checking",
        Convergence::Confirmed => "confirmed",
        Convergence::Stale => "stale",
        Convergence::Pending => "pending",
        Convergence::CannotConfirm => "cannot-confirm",
    }
}

pub(crate) fn activity_key(state: ActivityState) -> &'static str {
    match state {
        ActivityState::Running => "running",
        ActivityState::Waiting(_) => "waiting",
        ActivityState::Finished(outcome) => outcome_key(outcome),
    }
}

fn outcome_key(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Completed => "completed",
        Outcome::Confirmed => "confirmed",
        Outcome::Failed => "failed",
        Outcome::Skipped => "skipped",
        Outcome::Interrupted => "interrupted",
        Outcome::Unconfirmed => "unconfirmed",
        Outcome::Inconclusive => "inconclusive",
    }
}

/// Progress coverage names. The measurement itself always comes from the Engine.
pub(crate) fn coverage_key(coverage: Coverage) -> &'static str {
    match coverage {
        Coverage::Unavailable => "unavailable",
        Coverage::Indeterminate => "indeterminate",
        Coverage::Partial => "partial",
        Coverage::Determined => "determined",
    }
}

/// Stable unit names for every unit currently produced by the Engine.
pub(crate) fn unit_key(unit: Unit) -> &'static str {
    match unit {
        Unit::Bytes => "bytes",
        Unit::BytesRead => "bytes-read",
        Unit::BytesReceived => "bytes-received",
        Unit::BytesWritten => "bytes-written",
        Unit::BytesSubmitted => "bytes-submitted",
        Unit::BytesSubmittedThisAttempt => "bytes-submitted-this-attempt",
        Unit::BytesConfirmed => "bytes-confirmed",
        Unit::BytesHashed => "bytes-hashed",
        Unit::Requests => "requests",
        Unit::Pages => "pages",
        Unit::Items => "items",
        Unit::Ancestors => "ancestors",
        Unit::RecoveryRecords => "recovery-records",
        Unit::Records => "records",
        Unit::Files => "files",
        Unit::Observations => "observations",
        Unit::EntriesVisited => "entries-visited",
        Unit::EntriesCompleted => "entries-completed",
        Unit::Directories => "directories",
        Unit::SnapshotItems => "snapshot-items",
        Unit::ChecksumsReused => "checksums-reused",
        Unit::ItemsCompared => "items-compared",
        Unit::PagesReceived => "pages-received",
        Unit::PagesRequested => "pages-requested",
        Unit::ItemsCollected => "items-collected",
        Unit::DirectoriesPending => "directories-pending",
        Unit::Changes => "changes",
        Unit::ItemsChecked => "items-checked",
        Unit::Queries => "queries",
        Unit::Analyses => "analyses",
        Unit::PlanOperations => "plan-operations",
    }
}

/// Stable functional health keys shared with the Home classification.
pub(crate) fn health_key(health: SyncHealth) -> &'static str {
    match health {
        SyncHealth::Healthy => "healthy",
        SyncHealth::Checking => "checking",
        SyncHealth::Pending => "pending",
        SyncHealth::NeedsAttention | SyncHealth::InitialSync => "needs-attention",
    }
}
